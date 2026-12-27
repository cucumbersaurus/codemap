//! 오른쪽 화면: 고른 것이나 경고의 코드, 그리고 그것과 이어진 것들.
use crate::app::{Aim, App, Focus, Loaded, Sel, palette, sev_color};
use crate::code::{self, CodeView, Row, What};
use crate::model::*;
use crate::settings::CodeMode;
use crate::theme::{self, alpha};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Label, Panel, Rect, RichText, ScrollArea, Sense, pos2, vec2};

impl App {
    /// 코드 화면이나 정보 칸 가운데 지금 필요한 것을 연다.
    pub fn right_side(&mut self, ui: &mut egui::Ui) {
        self.code_rect = Rect::NOTHING;
        let Some(what) = self.loaded.as_ref().and_then(|l| l.what()) else { return };
        let mode = self.code_mode().map_or(CodeMode::Off, |m| *m);
        if mode == CodeMode::Off {
            if self.loaded.as_ref().is_some_and(|l| l.sel != Sel::None) {
                Panel::right("right").default_size(330.0).size_range(240.0..=700.0).show(ui, |ui| self.inspector(ui, true));
            }
            return;
        }
        let full = ui.ctx().content_rect().width();
        let want = full * self.set.split;
        let r = Panel::right("code").default_size(want).size_range(260.0..=(full * 0.7).max(261.0)).show(ui, |ui| self.code_side(ui, what, mode));
        // 끌어서 바꾼 폭은 다음에 켤 때도 쓴다.
        let now = (r.response.rect.width() / full).clamp(0.15, 0.7);
        if (now - self.set.split).abs() > 0.01 && !ui.input(|i| i.pointer.any_down()) {
            self.set.split = now;
            self.save_settings();
        }
    }

    fn code_side(&mut self, ui: &mut egui::Ui, what: What, mode: CodeMode) {
        let Some(l) = &mut self.loaded else { return };
        if l.code.as_ref().is_none_or(|c| c.what != what || c.mode != mode) {
            l.code = Some(CodeView::load(&l.p, what, mode, &|f| l.off[f as usize] != crate::settings::Off::No));
        }
        ui.add_space(6.0);
        let (head, sub) = match what {
            What::Issue(i) => (l.p.issues[i].title.clone(), l.p.issues[i].kind.label().to_string()),
            What::Sel(s) => {
                let f = l.file_of(s).unwrap();
                let line = if let Sel::Sym(y) = s { format!(":{}", l.p.symbols[y as usize].line) } else { String::new() };
                (l.name_of(s), format!("{}{line}", l.p.files[f as usize].path))
            }
        };
        ui.add(Label::new(RichText::new(&head).heading().strong()).truncate()).on_hover_text(&head);
        ui.add(Label::new(RichText::new(&sub).weak()).truncate()).on_hover_text(&sub);
        let mut to = mode;
        ui.horizontal(|ui| {
            let part = if matches!(what, What::Issue(_)) { "관련 부분만" } else { "이 부분만" };
            if !matches!(what, What::Sel(Sel::File(_))) {
                ui.selectable_value(&mut to, CodeMode::Part, part);
                ui.selectable_value(&mut to, CodeMode::Whole, "파일 전체");
            }
            if let What::Sel(s) = what {
                if ui.button("편집기로 열기").clicked() {
                    l.open_in_editor(s);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("닫기").on_hover_text("C").clicked() {
                    to = CodeMode::Off;
                }
            });
        });
        ui.separator();
        if let What::Sel(_) = what {
            let h = ui.available_height();
            Panel::bottom("relations").resizable(true).default_size(h * 0.34).size_range(60.0..=(h * 0.8).max(61.0)).show(ui, |ui| self.inspector(ui, false));
        }
        self.code_rect = ui.available_rect_before_wrap();
        self.code_rows(ui);
        if to != mode {
            if let Some(m) = self.code_mode() {
                *m = to;
            }
            self.save_settings();
            ui.ctx().request_repaint();
        }
    }

    fn code_rows(&mut self, ui: &mut egui::Ui) {
        let size = self.set.code_font;
        let Some(l) = &mut self.loaded else { return };
        let Some(v) = &l.code else { return };
        if v.rows.is_empty() {
            ui.add_space(8.0);
            let t = match v.what {
                What::Issue(_) if v.mode == CodeMode::Part => "짚어 보일 줄이 없습니다. 코드가 아닌 파일이거나, 서로 참조하지 않는 파일에 대한 경고입니다.",
                _ => "글로 보일 수 없는 파일입니다.",
            };
            ui.label(RichText::new(t).weak());
            return;
        }
        let dark = ui.visuals().dark_mode;
        let pal = palette(ui);
        let font = FontId::monospace(size);
        let (cw, fh) = ui.fonts_mut(|f| (f.glyph_width(&font, '0'), f.row_height(&font)));
        let rh = (fh + 3.0).round();
        let last = v.docs.iter().map(|d| d.len()).max().unwrap_or(1);
        let gutter = (last.max(100).ilog10() + 2) as f32 * cw + 8.0;
        // 새로 연 것이거나, 같은 진단에서 다른 것을 골랐을 때만 그 자리로 옮긴다.
        let fresh = l.code_id != v.id;
        let moved = l.code_at != l.sel;
        let mut area = ScrollArea::both().id_salt(v.id).auto_shrink(false);
        if fresh || moved && l.sel != Sel::None {
            area = area.vertical_scroll_offset(v.start(&l.p, l.sel) as f32 * rh);
        }
        if fresh {
            area = area.horizontal_scroll_offset(0.0);
        }
        (l.code_id, l.code_at) = (v.id, l.sel);
        let l: &Loaded = l;
        let cmd = ui.input(|i| i.modifiers.command);
        let mut go = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        if v.more > 0 {
            ui.label(RichText::new(format!("너무 많아 {}곳은 뺐습니다", v.more)).small().weak());
        }
        area.show_rows(ui, rh, v.rows.len(), |ui, range| {
            let wide = (gutter + v.cols as f32 * cw + 24.0).max(ui.available_width());
            ui.set_min_width(wide);
            let left = ui.clip_rect().left();
            for i in range {
                let (r, _) = ui.allocate_exact_size(vec2(wide, rh), Sense::hover());
                let band = Rect::from_min_max(pos2(left, r.top()), pos2(r.right(), r.bottom()));
                match v.rows[i] {
                    Row::Blank => {}
                    Row::Skip(n) => {
                        ui.painter().text(pos2(r.left() + gutter, r.center().y), Align2::LEFT_CENTER, format!("⋯ {n}줄"), FontId::proportional(size - 1.0), pal.weak);
                    }
                    Row::Head(k) => {
                        let part = &v.parts[k as usize];
                        let on = part.sel == l.sel && matches!(v.what, What::Issue(_));
                        ui.painter().rect_filled(band, 0.0, if on { alpha(pal.select, 0.35) } else { pal.node });
                        let d = &v.docs[part.doc];
                        let path = &l.p.files[d.file as usize].path;
                        let t = match part.sel {
                            Sel::Sym(s) => format!("{}   {path}:{}", l.p.sym_label(s), l.p.symbols[s as usize].line),
                            _ => path.to_string(),
                        };
                        let t = if d.cut_short { format!("{t}   (앞의 2MB 만)") } else { t };
                        ui.painter().text(pos2(left + 6.0, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(size), pal.text);
                        let head = ui.interact(band, ui.scope_id().with(("head", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                        if head.on_hover_text("그래프에서 이 위치로").clicked() {
                            go = Some(part.sel);
                        }
                    }
                    Row::Line(k, n) => {
                        let part = &v.parts[k as usize];
                        let d = &v.docs[part.doc];
                        let mut num = pal.weak;
                        if part.marks.contains(&n) {
                            ui.painter().rect_filled(band, 0.0, alpha(pal.select, 0.16));
                            ui.painter().rect_filled(Rect::from_min_size(band.min, vec2(3.0, rh)), 0.0, pal.select);
                            num = pal.text;
                        } else if v.mode == CodeMode::Whole {
                            // 파일 전체에서는 고른 것의 범위를 옆줄로 보인다.
                            if let What::Sel(Sel::Sym(s)) = v.what {
                                let y = &l.p.symbols[s as usize];
                                if (y.line..=y.end_line).contains(&n) {
                                    ui.painter().rect_filled(Rect::from_min_size(band.min, vec2(3.0, rh)), 0.0, pal.select);
                                }
                            }
                        }
                        ui.painter().text(pos2(r.left() + gutter - cw, r.center().y), Align2::RIGHT_CENTER, n.to_string(), font.clone(), num);
                        if d.line(n).is_empty() {
                            continue;
                        }
                        let (job, shown) = line_job(d, n, &font, dark);
                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                        let at = Rect::from_min_size(pos2(r.left() + gutter, r.top() + 1.0), galley.size().max(vec2(1.0, 1.0)));
                        // 줄 높이가 글에 따라 달라지지 않게 자리를 차지하지 않는 칸에 그린다.
                        let mut cell = ui.new_child(egui::UiBuilder::new().id_salt(i).max_rect(at));
                        let resp = cell.add(Label::new(galley.clone()).selectable(!cmd).sense(Sense::click()).extend());
                        if let Some(p) = resp.hover_pos().filter(|_| cmd) {
                            let col = galley.cursor_from_pos(p - at.min);
                            // 커서는 글자 사이를 가리키므로 글자의 앞쪽으로 맞춘다.
                            let before = galley.pos_from_cursor(col).left() > p.x - at.left();
                            let col = usize::from(col.index).saturating_sub(before as usize);
                            let hit = code::word_at(&shown, col).and_then(|w| code::target(&l.p, d.file, n, w));
                            if let Some(s) = hit {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                if resp.clicked() {
                                    go = Some(Sel::Sym(s));
                                }
                                resp.on_hover_text(l.describe(Sel::Sym(s)));
                            }
                        }
                    }
                }
            }
        });
        if let (Some(s), Some(l)) = (go, &mut self.loaded) {
            if matches!(l.src, Focus::Issue(_)) && l.code.as_ref().is_some_and(|c| c.parts.iter().any(|p| p.sel == s)) {
                l.leave();
                l.sel = s;
                l.aim = Some(Aim::Sel(s));
            } else {
                l.visit(s);
            }
            ui.ctx().request_repaint();
        }
    }

    /// 고른 것의 수치와 이어진 것들. head 면 이름과 버튼까지 보인다.
    fn inspector(&mut self, ui: &mut egui::Ui, head: bool) {
        let Some(l) = &mut self.loaded else { return };
        let sel = l.sel;
        let Some(f) = l.file_of(sel) else { return };
        let mut go = None;
        let mut open = false;
        ui.add_space(6.0);
        let n = &l.p.files[f as usize];
        if head {
            match sel {
                Sel::Sym(s) => {
                    ui.label(RichText::new(l.p.sym_label(s)).heading().strong());
                    if ui.link(format!("{}:{}", n.path, l.p.symbols[s as usize].line)).clicked() {
                        go = Some(Sel::File(f));
                    }
                }
                _ => {
                    ui.label(RichText::new(n.label()).heading().strong());
                    ui.label(RichText::new(&*n.path).weak());
                }
            }
        }
        let d = l.describe(sel);
        let facts = d.split_once('\n').map(|x| x.1).unwrap_or("");
        if head {
            ui.label(facts);
        } else {
            ui.label(RichText::new(facts.replace('\n', " · ")).small().weak());
        }
        if head {
            ui.horizontal(|ui| {
                open = ui.button("코드 보기").on_hover_text("C").clicked();
                if ui.button("편집기로 열기").clicked() {
                    l.open_in_editor(sel);
                }
                if ui.button("Finder").clicked() {
                    l.reveal(sel);
                }
                if ui.button("위치로").on_hover_text("F").clicked() {
                    l.aim = Some(Aim::Sel(sel));
                }
            });
            ui.separator();
        }
        let pal = palette(ui);
        ScrollArea::vertical().id_salt("facts").auto_shrink(false).show(ui, |ui| {
            let related: Vec<usize> = (0..l.p.issues.len())
                .filter(|&i| l.sev(i) > 0)
                .filter(|&i| match sel {
                    Sel::Sym(s) => l.p.issues[i].syms.contains(&s),
                    _ => l.p.issues[i].files.contains(&f),
                })
                .collect();
            if !related.is_empty() {
                egui::CollapsingHeader::new(format!("진단 {}", related.len())).id_salt("rel").default_open(true).show(ui, |ui| {
                    for &i in related.iter().take(12) {
                        let it = &l.p.issues[i];
                        ui.colored_label(sev_color(ui, l.sev(i)), format!("{}: {}", it.kind.label(), it.title)).on_hover_text(&it.detail);
                    }
                    if related.len() > 12 {
                        ui.label(RichText::new(format!("외 {}건", related.len() - 12)).weak());
                    }
                });
            }
            let (out, inc) = links(l, sel, f);
            for (title, list, color) in [("이것이 쓰는 것", out, pal.outgoing), ("이것을 쓰는 것", inc, pal.incoming)] {
                egui::CollapsingHeader::new(RichText::new(format!("{title} {}", list.len())).color(color)).id_salt(title).default_open(true).show(ui, |ui| {
                    for (s, t) in list.iter().take(200) {
                        if ui.add(egui::Button::new(RichText::new(t).small()).frame(false).truncate()).on_hover_text(t).clicked() {
                            go = Some(*s);
                        }
                    }
                    if list.len() > 200 {
                        ui.label(RichText::new(format!("외 {}개", list.len() - 200)).weak());
                    }
                });
            }
        });
        if let Some(s) = go {
            l.visit(s);
            ui.ctx().request_repaint();
        }
        if open {
            if let Some(m) = self.code_mode() {
                *m = CodeMode::Part;
            }
            self.save_settings();
        }
    }
}

type Links = Vec<(Sel, String)>;

/// 고른 것이 쓰는 것과 고른 것을 쓰는 것. 파일은 파일끼리, 심볼은 심볼끼리 묶는다.
fn links(l: &Loaded, sel: Sel, f: u32) -> (Links, Links) {
    let (mut out, mut inc): (Links, Links) = (vec![], vec![]);
    let hidden = |f: u32| if l.is_off(f) { " · 숨김" } else { "" };
    if let Sel::Sym(y) = sel {
        for &i in &l.p.sym_adj[f as usize] {
            let e = &l.p.edges[i as usize];
            let (a, b) = (l.belongs(e.from_sym, y), l.belongs(e.to_sym, y));
            if a == b {
                continue;
            }
            let (os, of) = if a { (e.to_sym, e.to) } else { (e.from_sym, e.from) };
            let label = if os == NONE { "(파일)".into() } else { l.p.sym_label(os) };
            let guess = if e.inferred { " · 추정" } else { "" };
            let line = if a { l.sym_line(os) } else { e.line };
            let t = format!("{label}  {}:{line} · {}{guess}{}", l.p.files[of as usize].label(), e.kind.label(), hidden(of));
            let s = if os == NONE { Sel::File(of) } else { Sel::Sym(os) };
            if a { out.push((s, t)) } else { inc.push((s, t)) }
        }
        return (out, inc);
    }
    for &i in &l.p.adj[f as usize] {
        let e = &l.p.file_edges[i as usize];
        let o = if e.from == f { e.to } else { e.from };
        let cyc = if e.in_cycle { " · 순환" } else { "" };
        let t = format!("{} · {} {}{cyc}{}", l.p.files[o as usize].label(), e.kind.label(), e.weight, hidden(o));
        if e.from == f { out.push((Sel::File(o), t)) } else { inc.push((Sel::File(o), t)) }
    }
    (out, inc)
}

/// 한 줄의 글과 색. 탭을 풀어 쓴 글도 함께 돌려준다.
fn line_job(d: &code::Doc, n: u32, font: &FontId, dark: bool) -> (LayoutJob, String) {
    let s = d.line(n);
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut left = code::MAX_COLS;
    for (r, c) in d.spans(n) {
        let t: String = s[r].chars().take(left).collect();
        left -= t.chars().count();
        job.append(&t.replace('\t', "    "), 0.0, TextFormat::simple(font.clone(), theme::code_color(c, dark)));
        if left == 0 {
            job.append(" …", 0.0, TextFormat::simple(font.clone(), Color32::GRAY));
            break;
        }
    }
    let t = job.text.clone();
    (job, t)
}
