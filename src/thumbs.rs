//! 이미지 축소판. 화면에 보일 때만 따로 도는 스레드에서 읽고, 오래 안 쓰면 버린다.
use crate::macos;
use crate::model::Project;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use rustc_hash::FxHashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

/// 긴 변 192픽셀이면 장당 최대 147KB, 모두 합쳐 24MB 안쪽이다.
const SIZE: i64 = 192;
const KEEP: usize = 160;

type Done = (u64, u32, Option<(usize, usize, Vec<u8>)>);

enum State {
    Loading,
    Ready(Option<TextureHandle>),
}

#[derive(Default)]
pub struct Thumbs {
    map: FxHashMap<u32, (State, u64)>,
    frame: u64,
    generation: u64,
    io: Option<(Sender<(u64, u32, PathBuf)>, Receiver<Done>)>,
}

impl Thumbs {
    pub fn clear(&mut self) {
        self.map.clear();
        self.generation += 1;
    }

    /// 파일 번호가 바뀐 뒤 그림을 새 번호로 옮긴다. to 가 None 을 주면 버린다.
    pub fn renumber(&mut self, to: impl Fn(u32) -> Option<u32>) {
        self.generation += 1;
        self.map = std::mem::take(&mut self.map)
            .into_iter()
            .filter(|(_, v)| matches!(v.0, State::Ready(_)))
            .filter_map(|(k, v)| Some((to(k)?, v)))
            .collect();
    }

    /// 프레임마다 한 번: 다 읽은 그림을 올리고 넘치는 것을 버린다.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        if let Some((_, rx)) = &self.io {
            while let Ok((g, f, img)) = rx.try_recv() {
                if g != self.generation {
                    continue;
                }
                let tex = img.map(|(w, h, px)| {
                    ctx.load_texture("thumb", ColorImage::from_rgba_premultiplied([w, h], &px), TextureOptions::LINEAR)
                });
                self.map.insert(f, (State::Ready(tex), self.frame));
            }
        }
        if self.map.len() > KEEP {
            let mut age: Vec<(u64, u32)> = self
                .map
                .iter()
                .filter(|(_, v)| matches!(v.0, State::Ready(_)) && v.1 + 1 < self.frame)
                .map(|(k, v)| (v.1, *k))
                .collect();
            age.sort_unstable();
            for (_, k) in age.into_iter().take(self.map.len() - KEEP) {
                self.map.remove(&k);
            }
        }
    }

    /// None 이면 읽는 중, Some(None) 이면 읽을 수 없는 형식
    pub fn get(&mut self, ctx: &egui::Context, p: &Project, f: u32) -> Option<Option<TextureHandle>> {
        let frame = self.frame;
        if let Some((s, used)) = self.map.get_mut(&f) {
            *used = frame;
            return match s {
                State::Loading => None,
                State::Ready(t) => Some(t.clone()),
            };
        }
        // 한꺼번에 많이 보이면 한도까지만 읽는다.
        if self.map.len() >= KEEP * 2 {
            return None;
        }
        let (tx, _) = self.io.get_or_insert_with(|| {
            let (tx, jobs) = channel::<(u64, u32, PathBuf)>();
            let (done, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for (g, f, path) in jobs {
                    let img = macos::thumbnail(&path, SIZE);
                    if done.send((g, f, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
            (tx, rx)
        });
        let _ = tx.send((self.generation, f, p.abs(f)));
        self.map.insert(f, (State::Loading, frame));
        None
    }
}
