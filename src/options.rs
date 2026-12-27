//! 설정 창, 폴더 숨기기 목록, 아래쪽 단축키 띠.
use crate::app::{Aim, App, Focus, Loaded, Sel, Tab, Zone, palette};
use crate::model::NONE;
use crate::settings::{BUNDLES, CodeMode, Hide, Off};
use eframe::egui::{self, Align2, FontId, Panel, RichText, ScrollArea, Sense, StrokeKind, collapsing_header::CollapsingState, pos2, vec2};

/// (누를 것, 하는 일)
type Hint = (String, String);

/// 폴더 목록에서 누른 것
enum Do {
    Hide(u32),
    Show(String),
    Look(u32),
}

impl App {
    pub fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.set_open {
            return;
        }
        let mut open = true;
        let (mut save, mut hide) = (false, false);
        egui::Window::new("설정").open(&mut open).collapsible(false).resizable(false).default_width(430.0).pivot(Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            let s = &mut self.set;
            ui.label(RichText::new("코드 화면").strong());
            egui::Grid::new("code").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                for (t, part, m) in [("함수나 클래스를 누르면", "그 부분만", &mut s.sym_code), ("경고를 누르면", "관련 부분만", &mut s.issue_code)] {
                    ui.label(t);
                    ui.horizontal(|ui| {
                        for (k, t) in CodeMode::ALL.into_iter().zip([part, "파일 전체", "열지 않음"]) {
                            save |= ui.selectable_value(m, k, t).changed();
                        }
                    });
                    ui.end_row();
                }
                ui.label("코드 글자 크기");
                save |= ui.add(egui::Slider::new(&mut s.code_font, 8.0..=20.0).step_by(0.5)).changed();
                ui.end_row();
            });
            ui.add_space(10.0);
            ui.label(RichText::new("숨길 파일").strong()).on_hover_text("모든 프로젝트에 적용합니다");
            hide |= bundles(ui, s);
            ui.label(RichText::new("이름 패턴. 한 줄에 하나씩, .gitignore 와 같은 문법입니다.").small().weak());
            let r = ui.add(egui::TextEdit::multiline(&mut self.hide_text).code_editor().desired_rows(6).desired_width(f32::INFINITY).hint_text("*.log\nexperiments/\n!keep.log"));
            // 글자마다 다시 배치하지 않도록 다 쓰고 나서 반영한다.
            if r.lost_focus() {
                let v: Vec<String> = self.hide_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                if v != s.hide {
                    s.hide = v;
                    hide = true;
                }
            }
            let bad = Hide::bad(&s.hide).join(", ");
            if !bad.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, format!("읽을 수 없는 패턴: {bad}"));
            }
            ui.label(RichText::new("한 프로젝트의 폴더 하나만 숨기려면 왼쪽의 폴더 탭을 쓰세요. 숨긴 파일도 분석에는 들어가므로 경고의 정확도는 그대로입니다.").small().weak());
            ui.add_space(10.0);
            ui.label(RichText::new("화면").strong());
            save |= ui.checkbox(&mut s.hints, "아래쪽에 단축키 안내 보이기").changed();
        });
        // 닫기 버튼을 누르면 쓰던 패턴도 반영한다.
        if hide {
            self.hide_changed(ctx);
        } else if save {
            self.save_settings();
        }
        self.set_open &= open;
    }

    fn hide_changed(&mut self, ctx: &egui::Context) {
        self.hide_text = self.set.hide.join("\n");
        self.save_settings();
        self.apply_hide(ctx, None);
    }

    pub fn folders_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let changed = bundles(ui, &mut self.set);
        if ui.button("이름 패턴 고치기").on_hover_text("⌘,").clicked() {
            self.set_open = true;
        }
        let mut act = None;
        let Some(l) = &self.loaded else { return };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if !l.hide.paths.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("이 프로젝트에서 숨긴 것").strong());
                for p in &l.hide.paths {
                    ui.horizontal(|ui| {
                        if ui.small_button("다시 보기").clicked() {
                            act = Some(Do::Show(p.clone()));
                        }
                        ui.add(egui::Label::new(p).truncate()).on_hover_text(p);
                    });
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("폴더").strong()).on_hover_text("체크를 끄면 숨기고, 이름을 누르면 그 폴더로 이동합니다");
            folder(ui, l, 0, &mut act);
        });
        match act {
            Some(Do::Hide(d)) => {
                let path = l.p.dirs[d as usize].path.to_string();
                self.hide_path(&ctx, &path);
            }
            Some(Do::Show(p)) => {
                let v = l.hide.paths.iter().filter(|x| **x != p).cloned().collect();
                self.apply_hide(&ctx, Some(v));
            }
            Some(Do::Look(d)) => {
                let l = self.loaded.as_mut().unwrap();
                l.leave();
                l.aim = Some(Aim::Dir(d));
                ctx.request_repaint();
            }
            None => {}
        }
        if changed {
            self.hide_changed(&ctx);
        }
    }

    /// 지금 자리에서 쓸 수 있는 조작. 자주 쓰는 것부터 적는다.
    pub fn hints(&self, ctx: &egui::Context) -> Vec<Hint> {
        let mut v: Vec<Hint> = vec![];
        let mut add = |k: &str, t: &str| v.push((k.into(), t.into()));
        if self.set_open {
            add("Esc", "설정 닫기");
            return v;
        }
        let Some(l) = &self.loaded else {
            add("⌘O", "폴더 열기");
            add("폴더 끌어 놓기", "열기");
            add("⌘,", "설정");
            return v;
        };
        if ctx.text_edit_focused() {
            if self.tab == Tab::Query {
                add("Enter", "결과를 그래프에서 강조");
            }
            add("Esc", "입력 마치기");
            return v;
        }
        let cmd = ctx.input(|i| i.modifiers.command);
        let (back, ahead) = l.can_travel();
        let picked = l.src != Focus::None;
        let code = match l.what() {
            Some(crate::code::What::Issue(_)) => self.set.issue_code,
            _ => self.set.sym_code,
        };
        let code = if code == CodeMode::Off { "코드 열기" } else { "코드 닫기" };
        if self.zone == Zone::Code {
            add("⌘클릭", "이름의 정의로 이동");
            add("끌기", "글 고르기");
            add("⌘C", "복사");
        } else if self.zone == Zone::Canvas {
            match l.link {
                Some((_, to)) if cmd => add("클릭", &format!("{} 로 이동", l.name_of(to))),
                _ if cmd => add("선에 대고 클릭", "이어진 곳으로 이동"),
                _ if picked => add("⌘클릭", "선을 따라 이동"),
                _ => add("클릭", "고르고 코드 보기"),
            }
        }
        if back {
            add("⌘[", "이전 위치");
        }
        if ahead {
            add("⌘]", "다음 위치");
        }
        if picked {
            add("C", code);
            add("F", "고른 곳으로");
            add("Esc", "강조 해제");
            add("I", if l.isolate { "모두 보기" } else { "강조한 것만" });
            if l.sel != Sel::None {
                add("H", "파일 숨기기");
                add("⇧H", "폴더 숨기기");
            }
        }
        if self.zone == Zone::Canvas {
            if l.wheel_zoom {
                add("휠", "확대");
                add("끌기", "화면 이동");
            } else {
                add("두 손가락", "화면 이동");
                add("벌리기", "확대");
            }
            if !picked && !cmd {
                add("⌘클릭", "선을 따라 이동");
            }
            add("두 번 클릭", "편집기로 열기");
            add("오른쪽 클릭", "메뉴");
        }
        add("⌘F", "검색");
        add("⌘0", "전체 보기");
        add("⌘,", "설정");
        add("⌘R", "다시 분석");
        add("⌘O", "폴더 열기");
        v
    }

    /// 창 맨 아래의 띠. 자리가 모자라면 덜 중요한 뒤쪽부터 뺀다.
    pub fn hint_bar(&self, ui: &mut egui::Ui) -> Vec<Hint> {
        let hints = self.hints(ui.ctx());
        Panel::bottom("hints").resizable(false).exact_size(24.0).show(ui, |ui| {
            let pal = palette(ui);
            let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let p = ui.painter();
            // 화면 픽셀에 한 번만 맞추고 나머지는 거기서 잰다. 따로 반올림하면 창 높이가 바뀔 때 글자와 테두리가 어긋나 떨린다.
            let px = ui.ctx().pixels_per_point();
            let snap = |v: f32| (v * px).round() / px;
            let (mut x, mid, end) = (snap(area.left() + 4.0), snap(area.center().y), area.right());
            for (k, t) in &hints {
                let key = p.layout_no_wrap(k.clone(), FontId::proportional(11.0), pal.text);
                let what = p.layout_no_wrap(t.clone(), FontId::proportional(11.5), pal.weak);
                let wide = snap(key.size().x.max(9.0) + 10.0);
                let cap = egui::Rect::from_min_size(pos2(x, mid - 9.0), vec2(wide, 18.0));
                let next = snap(cap.right() + 5.0 + what.size().x);
                if next > end {
                    break;
                }
                p.rect(cap, 3.5, pal.node, egui::Stroke::new(1.0, pal.node_line), StrokeKind::Inside);
                p.galley(pos2(snap(cap.center().x - key.size().x * 0.5), mid - snap(key.size().y * 0.5)), key, pal.text);
                p.galley(pos2(cap.right() + 5.0, mid - snap(what.size().y * 0.5)), what, pal.weak);
                x = next + 14.0;
            }
        });
        hints
    }
}

fn bundles(ui: &mut egui::Ui, s: &mut crate::settings::Settings) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        for (name, b) in BUNDLES {
            let mut on = s.has_bundle(b);
            if ui.checkbox(&mut on, format!("{name} 숨기기")).on_hover_text(b.join("  ")).changed() {
                s.set_bundle(b, on);
                changed = true;
            }
        }
    });
    changed
}

fn folder(ui: &mut egui::Ui, l: &Loaded, d: u32, act: &mut Option<Do>) {
    let dir = &l.p.dirs[d as usize];
    let root = dir.parent == NONE;
    let name = if root { l.p.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { dir.path.rsplit('/').next().unwrap_or("").to_string() };
    let off = l.hide.test(&dir.path, true);
    let mine = l.hide.paths.iter().any(|p| **p == *dir.path);
    let row = |ui: &mut egui::Ui, act: &mut Option<Do>| {
        if !root {
            let mut on = off == Off::No;
            // 위 폴더나 패턴 때문에 숨은 것은 여기서 켤 수 없다.
            let r = ui.add_enabled(on || mine, egui::Checkbox::without_text(&mut on));
            let r = r.on_disabled_hover_text(if off == Off::Rule { "이름 패턴에 걸려 숨겨졌습니다" } else { "위 폴더가 숨겨져 있습니다" });
            if r.changed() {
                *act = Some(if on { Do::Show(dir.path.to_string()) } else { Do::Hide(d) });
            }
        }
        let t = RichText::new(format!("{name}  {}", l.dir_files[d as usize]));
        let t = if off == Off::No { t } else { t.weak() };
        if ui.add(egui::Button::new(t).frame(false).truncate()).on_hover_text(&*dir.path).clicked() && off == Off::No {
            *act = Some(Do::Look(d));
        }
    };
    let kids = &l.dir_kids[d as usize];
    if kids.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().indent);
            row(ui, act);
        });
        return;
    }
    let id = ui.make_persistent_id(("dir", &dir.path));
    CollapsingState::load_with_default_open(ui.ctx(), id, root).show_header(ui, |ui| row(ui, act)).body(|ui| {
        for &k in kids {
            folder(ui, l, k, act);
        }
    });
}

