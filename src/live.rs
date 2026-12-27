//! 폴더를 지켜보다가 바뀐 파일만 다시 분석해 화면에 넘기는 작업 스레드.
//! 바뀐 것이 없으면 잠들어 있고, 폴더에는 아무것도 쓰지 않는다.
use crate::analyze::{Engine, Progress};
use crate::history;
use crate::macos;
use crate::model::Project;
use crate::watch::{self, Batch, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// 저장이 이어지는 동안은 기다렸다가 이만큼 조용해지면 반영한다.
const QUIET: Duration = Duration::from_millis(150);
/// 저장이 끝없이 이어져도 이보다 오래 미루지 않는다.
const LONGEST: Duration = Duration::from_millis(1000);
/// 갱신에 걸린 시간의 몇 배를 쉬는가. 큰 프로젝트에서도 CPU 를 다섯 중 하나보다 적게 쓴다.
const REST: u32 = 4;

enum Event {
    Files(Batch),
    Watch(bool),
    Stop,
}

pub enum Msg {
    Opened(Result<Project, String>),
    Updated(Project),
    Failed(String),
}

pub struct Live {
    pub root: PathBuf,
    pub progress: Arc<Progress>,
    pub rx: Receiver<Msg>,
    tx: Sender<Event>,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.tx.send(Event::Stop);
    }
}

impl Live {
    /// wake 는 화면에 보낼 것이 생길 때마다 불린다.
    pub fn start(root: PathBuf, on: bool, wake: impl Fn() + Send + 'static) -> Live {
        let progress = Arc::new(Progress::default());
        let (out, rx) = channel();
        let (tx, events) = channel();
        let live = Live { root: root.clone(), progress: progress.clone(), rx, tx: tx.clone() };
        std::thread::spawn(move || {
            let send = |m| {
                let _ = out.send(m);
                macos::release_free_memory();
                wake();
            };
            let run = std::panic::AssertUnwindSafe(|| {
                // 분석하는 동안 바뀐 것도 놓치지 않도록 시작한 시점부터의 알림을 받는다.
                let since = watch::now();
                match Engine::open(&root, &progress) {
                    Ok((e, p)) => {
                        send(Msg::Opened(Ok(p)));
                        serve(&root, e, on, since, &events, tx, &send);
                    }
                    Err(e) => send(Msg::Opened(Err(e))),
                }
            });
            if std::panic::catch_unwind(run).is_err() {
                send(Msg::Failed("분석 중 내부 오류가 났습니다. 다시 분석을 눌러 주세요.".into()));
            }
        });
        live
    }

    pub fn watch(&self, on: bool) {
        let _ = self.tx.send(Event::Watch(on));
    }
}

fn watcher(root: &Path, e: &Engine, since: u64, tx: &Sender<Event>) -> Option<Watcher> {
    let mut paths = vec![root.to_path_buf()];
    // 저장소 안의 한 폴더만 열었으면 커밋을 알 수 있게 .git 도 지켜본다.
    if let Some(g) = history::git_dir(root).filter(|g| g.is_dir() && !g.starts_with(root)) {
        paths.push(g);
    }
    let skip = watch::noisy(root, |d| e.knows_dir(d));
    let tx = tx.clone();
    Watcher::new(&paths, &skip, since, 0.1, move |b| {
        let _ = tx.send(Event::Files(b));
    })
}

fn serve(root: &Path, mut e: Engine, on: bool, since: u64, events: &Receiver<Event>, tx: Sender<Event>, send: &dyn Fn(Msg)) {
    macos::lower_priority();
    let trace = std::env::var_os("CODEMAP_TRACE").is_some();
    let mut w = if on { watcher(root, &e, since, &tx) } else { None };
    let mut ready = Instant::now();
    loop {
        let (mut paths, mut rescan) = match events.recv() {
            Ok(Event::Files(b)) => b,
            Ok(Event::Watch(true)) if w.is_none() => {
                // 꺼 둔 동안 바뀐 것은 전체를 훑어 찾는다. 바뀌지 않은 파일은 다시 읽지 않는다.
                w = watcher(root, &e, watch::now(), &tx);
                (vec![], true)
            }
            Ok(Event::Watch(true)) => continue,
            Ok(Event::Watch(false)) => {
                w = None;
                continue;
            }
            Ok(Event::Stop) | Err(_) => return,
        };
        let first = Instant::now();
        loop {
            let now = Instant::now();
            let until = (now + QUIET).min(first + LONGEST).max(ready);
            match events.recv_timeout(until.saturating_duration_since(now)) {
                Ok(Event::Files((p, r))) => {
                    paths.extend(p);
                    rescan |= r;
                    // 수만 개를 한꺼번에 바꾸면 하나씩 보는 것보다 훑는 편이 싸다.
                    if paths.len() > 20_000 {
                        paths.clear();
                        rescan = true;
                    }
                }
                Ok(Event::Watch(false)) => w = None,
                Ok(Event::Watch(true)) => {}
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
        let t = Instant::now();
        let p = e.update(&paths, rescan);
        let took = t.elapsed();
        ready = Instant::now() + took * REST;
        if trace {
            eprintln!("갱신 경로 {} 전체 {} 반영 {} {:.1}ms", paths.len(), rescan, p.is_some(), took.as_secs_f64() * 1000.0);
        }
        if let Some(p) = p {
            send(Msg::Updated(p));
        }
    }
}
