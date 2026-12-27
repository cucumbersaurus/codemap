//! 그래프 화면. 보이는 것만, 확대율에 맞는 자세함으로 그린다.
use crate::analyze::human;
use crate::app::{Aim, App, EdgeMode, Focus, Loaded, Rel, Sel};
use crate::layout::{COL_W, ROW_H, TITLE_H};
use crate::model::*;
use crate::theme::{self, Palette, alpha};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, MouseWheelSource, Painter, PointerButton, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Vec2, epaint::CubicBezierShape, pos2, vec2,
};

/// 한 프레임에 그리는 간선 수의 한도
const MAX_EDGES: usize = 12_000;
const MIN_ZOOM: f32 = 0.004;
const MAX_ZOOM: f32 = 4.0;

#[derive(Clone, Copy)]
pub struct Camera {
    pub center: Pos2,
    pub zoom: f32,
}

impl Camera {
    fn to_screen(self, view: Rect, p: Pos2) -> Pos2 {
        view.center() + (p - self.center) * self.zoom
    }
    fn rect(self, view: Rect, r: Rect) -> Rect {
        Rect::from_min_max(self.to_screen(view, r.min), self.to_screen(view, r.max))
    }
    fn to_world(self, view: Rect, p: Pos2) -> Pos2 {
        self.center + (p - view.center()) / self.zoom
    }
    pub fn fit(r: Rect, view: Vec2, max: f32) -> Camera {
        if !r.is_positive() {
            return Camera { center: Pos2::ZERO, zoom: 1.0 };
        }
        let z = ((view.x - 60.0) / r.width()).min((view.y - 60.0) / r.height());
        Camera { center: r.center(), zoom: z.clamp(MIN_ZOOM, max) }
    }
}

/// 확대율에 따라 글자를 몇 단계 크기로만 그려 글꼴 캐시가 불어나지 않게 한다.
fn font_px(world: f32, zoom: f32) -> f32 {
    let px = world * zoom;
    if px < 16.0 { (px * 2.0).floor() / 2.0 } else { (px / 2.0).floor() * 2.0 }
}

/// 고정폭 글꼴 기준으로 폭에 맞게 자른다. 한글은 두 칸으로 센다.
fn clip_text(s: &str, cells: usize) -> String {
    let w = |c: char| if (c as u32) >= 0x1100 { 2 } else { 1 };
    if s.chars().map(w).sum::<usize>() <= cells {
        return s.to_string();
    }
    let mut n = 0;
    let mut out = String::new();
    for c in s.chars() {
        n += w(c);
        if n + 1 > cells {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

#[derive(Clone, Copy)]
struct Curve {
    a: Pos2,
    b: Pos2,
    c1: Pos2,
    c2: Pos2,
}

/// 두 상자를 잇는 곡선. 상대가 있는 쪽 옆면에서 나간다.
fn curve(from: Rect, to: Rect, same: bool) -> Curve {
    if same {
        let (a, b) = (from.right_center(), to.right_center());
        if (from.left() - to.left()).abs() < 1.0 {
            let d = 14.0 + (a.y - b.y).abs() * 0.12;
            let d = d.min(from.width() * 0.4);
            // 노드 안에서 휘도록 오른쪽 끝에서 조금 들여 시작한다.
            let i = vec2(from.width() * 0.05, 0.0);
            return Curve { a: a - i, b: b - i, c1: a - i + vec2(-d, 0.0), c2: b - i + vec2(-d, 0.0) };
        }
    }
    let right = to.center().x >= from.center().x;
    let overlap = to.left() < from.right() && from.left() < to.right();
    let (a, b, da, db) = if overlap && !same {
        // 위아래로 겹친 노드는 같은 쪽 옆면끼리 잇는다.
        (from.right_center(), to.right_center(), 1.0, 1.0)
    } else if right {
        (from.right_center(), to.left_center(), 1.0, -1.0)
    } else {
        (from.left_center(), to.right_center(), -1.0, 1.0)
    };
    let d = ((a.x - b.x).abs() * 0.4).max((a.y - b.y).abs() * 0.15).max(20.0 * from.width() / COL_W);
    Curve { a, b, c1: a + vec2(d * da, 0.0), c2: b + vec2(d * db, 0.0) }
}

impl Curve {
    fn at(&self, t: f32) -> Pos2 {
        let u = 1.0 - t;
        let v = self.a.to_vec2() * (u * u * u) + self.c1.to_vec2() * (3.0 * u * u * t) + self.c2.to_vec2() * (3.0 * u * t * t) + self.b.to_vec2() * (t * t * t);
        v.to_pos2()
    }

    /// 점에서 곡선까지의 거리
    fn distance(&self, p: Pos2) -> f32 {
        let mut best = f32::MAX;
        let mut a = self.a;
        for i in 1..=24 {
            let b = self.at(i as f32 / 24.0);
            let d = b - a;
            let t = if d.length_sq() > 0.0 { ((p - a).dot(d) / d.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
            best = best.min((a + d * t).distance(p));
            a = b;
        }
        best
    }
}

/// 선의 양 끝
type Link = (Sel, Sel);

/// 심볼을 알면 심볼로, 모르면 파일로 잇는다.
fn ends(e: &Edge) -> Link {
    let end = |f, s| if s == NONE { Sel::File(f) } else { Sel::Sym(s) };
    (end(e.from, e.from_sym), end(e.to, e.to_sym))
}

/// 선에서 이만큼 안에 있으면 가리키는 것으로 본다.
const GRAB: f32 = 9.0;

struct Pen<'a> {
    p: &'a Painter,
    clip: Rect,
    left: usize,
    /// ⌘ 를 누르고 있을 때의 포인터
    aim: Option<Pos2>,
    /// 포인터에 가장 가까운 선
    near: Option<(f32, Link, Curve)>,
}

impl Pen<'_> {
    /// link 를 주면 ⌘클릭으로 따라갈 수 있는 선이 된다.
    fn edge(&mut self, c: Curve, w: f32, color: Color32, arrow: bool, link: Option<Link>) {
        let bb = Rect::from_points(&[c.a, c.b, c.c1, c.c2]);
        if self.left == 0 || !bb.intersects(self.clip) {
            return;
        }
        self.left -= 1;
        if let (Some(p), Some(l)) = (self.aim, link) {
            if bb.expand(GRAB).contains(p) {
                let d = c.distance(p);
                // 같은 거리면 나중에 그린, 위에 보이는 선이 이긴다.
                if d <= self.near.map_or(GRAB, |n| n.0) {
                    self.near = Some((d, l, c));
                }
            }
        }
        // 화면에서 짧으면 직선과 구별되지 않는다.
        if (c.a - c.b).length_sq() < 400.0 && (c.a - c.c1).length_sq() < 100.0 {
            self.p.line_segment([c.a, c.b], Stroke::new(w, color));
        } else {
            self.p.add(CubicBezierShape::from_points_stroke([c.a, c.c1, c.c2, c.b], false, Color32::TRANSPARENT, Stroke::new(w, color)));
        }
        if arrow {
            let d = (c.b - c.c2).normalized();
            let n = vec2(-d.y, d.x);
            let s = 4.0 + w * 2.0;
            self.p.add(Shape::convex_polygon(
                vec![c.b, c.b - d * s + n * s * 0.5, c.b - d * s - n * s * 0.5],
                color,
                Stroke::NONE,
            ));
        }
    }
}

impl App {
    pub fn canvas(&mut self, ui: &mut egui::Ui) {
        let view = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(view, Sense::click_and_drag());
        let dark = ui.visuals().dark_mode;
        let pal = if dark { &theme::DARK } else { &theme::LIGHT };
        let painter = ui.painter_at(view);
        painter.rect_filled(view, 0.0, pal.bg);
        self.view_size = view.size();
        let Some(l) = &mut self.loaded else { return };
        // 옆 화면이 열리고 닫혀도 보던 것이 제자리에 있게 한다.
        if let Some(was) = l.last_view.replace(view) {
            l.cam.center += (view.center() - was.center()) / l.cam.zoom;
            if let Some(f) = &mut l.fly {
                f.0.center += (view.center() - was.center()) / f.0.zoom;
            }
        }
        l.take_aim(ui.ctx(), view.size());
        if l.need_fit {
            l.cam = Camera::fit(l.layout.bounds.0, view.size(), 1.2);
            l.need_fit = false;
        }

        // 입력
        self.canvas_rect = view;
        let cmd = ui.input(|i| i.modifiers.command);
        let hover = resp.hover_pos();
        if let Some(at) = hover {
            let (mut zoom, mut pan) = (ui.input(|i| i.zoom_delta()), Vec2::ZERO);
            let wheel = ui.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { source: MouseWheelSource::Wheel, .. }))
            });
            let scroll = ui.input(|i| i.smooth_scroll_delta());
            if wheel {
                l.wheel_zoom = true;
            } else if ui.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { source: MouseWheelSource::Trackpad, .. }))
            }) {
                l.wheel_zoom = false;
            }
            // 마우스 휠은 확대, 트랙패드 두 손가락은 이동
            if l.wheel_zoom {
                zoom *= (scroll.y * 0.004).exp();
            } else {
                pan = scroll;
            }
            // 끝없이 큰 값과 0 이 곱해지면 NaN 이 되어 화면이 영영 사라진다.
            let zoom = if zoom.is_nan() { 1.0 } else { zoom.clamp(0.01, 100.0) };
            if zoom != 1.0 {
                let w = l.cam.to_world(view, at);
                l.cam.zoom = (l.cam.zoom * zoom).clamp(MIN_ZOOM, MAX_ZOOM);
                l.cam.center = w - (at - view.center()) / l.cam.zoom;
                l.fly = None;
            }
            if pan != Vec2::ZERO {
                l.cam.center -= pan / l.cam.zoom;
                l.fly = None;
            }
        }
        if let Some((from, to, t0)) = l.fly {
            let t = ((ui.input(|i| i.time) - t0) / 0.22).min(1.0) as f32;
            let k = 1.0 - (1.0 - t).powi(3);
            l.cam.zoom = from.zoom * (to.zoom / from.zoom).powf(k);
            l.cam.center = from.center + (to.center - from.center) * k;
            if t >= 1.0 {
                l.fly = None;
            } else {
                ui.ctx().request_repaint();
            }
        }

        let cam = l.cam;
        let z = cam.zoom;
        let world = Rect::from_min_max(cam.to_world(view, view.min), cam.to_world(view, view.max));
        let vis: Vec<u32> = (0..l.p.files.len() as u32)
            .filter(|&f| l.shown(f) && l.layout.nodes[f as usize].intersects(world))
            .collect();
        let detail = ROW_H * z >= 6.0;

        // 포인터 아래의 노드와 행
        let mut over = Sel::None;
        if let Some(at) = hover.or(resp.interact_pointer_pos()) {
            let w = cam.to_world(view, at);
            if let Some(&f) = vis.iter().find(|&&f| l.layout.nodes[f as usize].contains(w)) {
                over = Sel::File(f);
                if detail {
                    over = l.row_at(f, w).map(Sel::Sym).unwrap_or(over);
                }
            }
        }
        if resp.drag_started_by(PointerButton::Primary) {
            let start = ui.input(|i| i.pointer.press_origin()).map(|p| cam.to_world(view, p));
            l.drag = start.and_then(|w| vis.iter().copied().find(|&f| l.layout.nodes[f as usize].contains(w)));
        }
        if resp.dragged() {
            let d = resp.drag_delta() / z;
            match l.drag.filter(|_| resp.dragged_by(PointerButton::Primary)) {
                Some(f) => l.layout.move_node(&l.p, f, d),
                None => l.cam.center -= d,
            }
            l.fly = None;
        }
        if resp.drag_stopped() {
            l.drag = None;
        }
        let mut open = None;
        if resp.double_clicked() {
            open = Some(over);
        } else if resp.clicked() && !cmd {
            pick(l, over);
        }
        if resp.secondary_clicked() {
            l.menu = over;
            l.menu_dir = hover.map(|at| cam.to_world(view, at)).and_then(|w| l.layout.dirs.iter().rev().find(|d| d.1.contains(w))).map(|d| d.0);
            if over != Sel::None {
                pick(l, over);
            }
        }

        let hot = if over != Sel::None && !resp.dragged() && !cmd { over } else { Sel::None };
        draw_dirs(&painter, l, view, pal);
        let mut pen = Pen { p: &painter, clip: view, left: MAX_EDGES, aim: hover.filter(|_| cmd && !resp.dragged()), near: None };
        draw_edges(&mut pen, l, view, &vis, detail, pal);
        for &f in &vis {
            draw_node(ui, &painter, l, &mut self.thumbs, view, f, hot, pal, dark);
        }
        if detail {
            draw_inner(&mut pen, l, view, &vis, pal);
        }
        for s in [l.sel, hot] {
            draw_hot(&mut pen, l, view, s, detail, pal);
        }
        if l.sel == Sel::None || !l.cut.is_empty() {
            for &(a, b) in &l.cut {
                let (ra, rb) = (l.layout.nodes[a as usize], l.layout.nodes[b as usize]);
                if ra.is_positive() && rb.is_positive() {
                    pen.edge(curve(l.cam.rect(view, ra), l.cam.rect(view, rb), false), 2.5, pal.select, true, Some((Sel::File(a), Sel::File(b))));
                }
            }
        }
        let was = l.link;
        l.link = None;
        if let (Some((_, (a, b), c)), Some(at)) = (pen.near, pen.aim) {
            // 고른 것에서 나온 선이면 반대쪽으로, 아니면 포인터에서 먼 쪽으로 간다.
            let mine = |s: Sel| match (l.sel, s) {
                (Sel::None, _) => false,
                (Sel::File(f), s) => l.file_of(s) == Some(f),
                (Sel::Sym(y), Sel::Sym(s)) => l.belongs(s, y),
                _ => false,
            };
            let to_b = match (mine(a), mine(b)) {
                (true, false) => true,
                (false, true) => false,
                _ => at.distance(c.a) <= at.distance(c.b),
            };
            let link = if to_b { (a, b) } else { (b, a) };
            pen.aim = None;
            pen.edge(c, 3.5, pal.select, true, None);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let tip = format!("{}  →  {}\n클릭하면 {} 로 이동", l.name_of(a), l.name_of(b), l.name_of(link.1));
            resp.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(420.0);
                ui.label(tip);
            });
            l.link = Some(link);
            if resp.clicked() {
                l.visit(link.1);
                ui.ctx().request_repaint();
            }
        } else if resp.clicked() && cmd {
            pick(l, over);
        }
        if was != l.link {
            ui.ctx().request_repaint();
        }
        draw_dir_tags(&painter, l, view, pal);
        legend(&painter, view, l, vis.len(), pal);

        if hot != Sel::None && !resp.context_menu_opened() {
            let tip = l.describe(hot);
            resp.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(420.0);
                ui.label(tip);
            });
        }
        let menu = l.menu;
        let dir = match l.file_of(menu) {
            Some(f) => Some(l.p.files[f as usize].dir),
            None => l.menu_dir,
        }
        .filter(|&d| l.p.dirs[d as usize].parent != NONE);
        let dir_text = dir.map(|d| format!("폴더 숨기기: {}", l.p.dirs[d as usize].path));
        let mut act = None;
        resp.context_menu(|ui| {
            if menu == Sel::None {
                if ui.button("전체 보기").clicked() {
                    act = Some(Act::Fit);
                    ui.close();
                }
                if let Some(t) = &dir_text {
                    if ui.button(t).clicked() {
                        act = Some(Act::HideDir);
                        ui.close();
                    }
                }
                return;
            }
            for (t, a) in [
                ("편집기로 열기", Act::Open),
                ("Finder에서 보기", Act::Reveal),
                ("이웃만 보기", Act::Isolate),
                ("경로 복사", Act::Copy),
            ] {
                if ui.button(t).clicked() {
                    act = Some(a);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("이 파일 숨기기").clicked() {
                act = Some(Act::HideFile);
                ui.close();
            }
            if let Some(t) = &dir_text {
                if ui.button(t).clicked() {
                    act = Some(Act::HideDir);
                    ui.close();
                }
            }
        });
        let mut hide = None;
        match act {
            Some(Act::Fit) => l.need_fit = true,
            Some(Act::Open) => open = Some(menu),
            Some(Act::Reveal) => l.reveal(menu),
            Some(Act::Isolate) => {
                l.select(menu);
                l.isolate = true;
                l.refocus();
            }
            Some(Act::Copy) => {
                if let Some(f) = l.file_of(menu) {
                    ui.ctx().copy_text(l.p.abs(f).display().to_string());
                }
            }
            Some(Act::HideFile) => hide = l.file_of(menu).map(|f| l.p.files[f as usize].path.to_string()),
            Some(Act::HideDir) => hide = dir.map(|d| l.p.dirs[d as usize].path.to_string()),
            None => {}
        }
        if let Some(s) = open {
            l.open_in_editor(s);
        }
        if let Some(p) = hide {
            self.hide_path(&ui.ctx().clone(), &p);
        }
    }
}

/// 그래프에서 누른 것을 고른다.
fn pick(l: &mut Loaded, s: Sel) {
    if (s, Focus::Sel) != (l.sel, l.src) && (s != Sel::None || l.src != Focus::None) {
        l.leave();
    }
    l.select(s);
    if s != Sel::None {
        l.aim = Some(Aim::Show(s));
    }
}

#[derive(Clone, Copy)]
enum Act {
    Fit,
    Open,
    Reveal,
    Isolate,
    Copy,
    HideFile,
    HideDir,
}

fn draw_dirs(p: &Painter, l: &Loaded, view: Rect, pal: &Palette) {
    for &(d, r, depth) in &l.layout.dirs {
        let s = l.cam.rect(view, r);
        if !s.intersects(view) || s.width() < 3.0 {
            continue;
        }
        let round = CornerRadius::same((8.0 * l.cam.zoom).clamp(0.0, 10.0) as u8);
        let fill = if depth % 2 == 0 { pal.dir } else { pal.bg };
        p.rect(s, round, fill, Stroke::new(1.0, pal.dir_line), StrokeKind::Inside);
        let head = 34.0 * l.cam.zoom;
        if head >= 9.0 {
            let size = (17.0 * l.cam.zoom).clamp(9.0, 22.0);
            // 화면 밖으로 나간 폴더도 이름은 보이는 가장자리에 붙인다.
            let at = pos2(s.left().max(view.left()) + 8.0, s.top() + head * 0.5);
            let cells = ((s.right() - at.x) / (size * 0.55)) as usize;
            p.with_clip_rect(s.intersect(view)).text(at, Align2::LEFT_CENTER, clip_text(&dir_name(l, d), cells), FontId::proportional(size.round()), pal.dir_text);
        }
    }
}

fn dir_name(l: &Loaded, d: u32) -> String {
    let path = &*l.p.dirs[d as usize].path;
    if path.is_empty() {
        l.p.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        path.rsplit('/').next().unwrap_or(path).to_string()
    }
}

/// 멀리서 볼 때는 큰 폴더의 이름을 노드 위에 얹는다.
fn draw_dir_tags(p: &Painter, l: &Loaded, view: Rect, pal: &Palette) {
    if 34.0 * l.cam.zoom >= 9.0 {
        return;
    }
    let mut used: Vec<Rect> = vec![];
    for &(d, r, depth) in &l.layout.dirs {
        let s = l.cam.rect(view, r);
        if depth == 0 || !s.intersects(view) || s.width() < 70.0 || s.height() < 34.0 {
            continue;
        }
        let g = p.layout_no_wrap(dir_name(l, d), FontId::proportional(12.0), pal.text);
        let at = Rect::from_min_size(pos2(s.left().max(view.left()) + 3.0, s.top().max(view.top()) + 3.0), g.size() + vec2(8.0, 2.0));
        if at.width() > s.width() || used.iter().any(|u| u.intersects(at)) {
            continue;
        }
        used.push(at);
        p.rect_filled(at, 3.0, alpha(pal.bg, 0.85));
        p.galley(at.min + vec2(4.0, 1.0), g, pal.text);
    }
}

fn draw_edges(pen: &mut Pen, l: &Loaded, view: Rect, vis: &[u32], detail: bool, pal: &Palette) {
    if l.edges == EdgeMode::None {
        return;
    }
    let dim = if l.focus.is_some() { 0.10 } else { 1.0 };
    // 간선이 많을수록 흐리게 해서 겹쳐도 구조가 보이게 한다.
    let base = (900.0 / l.p.file_edges.len().max(1) as f32).sqrt().clamp(0.16, 0.6);
    if detail && l.edges == EdgeMode::All {
        let mut seen = rustc_hash::FxHashSet::default();
        for &f in vis {
            for &i in &l.p.sym_adj[f as usize] {
                let e = &l.p.edges[i as usize];
                if e.from == e.to || !seen.insert(i) || !l.shown(e.from) || !l.shown(e.to) {
                    continue;
                }
                let on = l.in_focus(e.from) && l.in_focus(e.to);
                let a = if on { 0.45 } else { 0.07 };
                let c = curve(anchor(l, view, e.from, e.from_sym), anchor(l, view, e.to, e.to_sym), false);
                pen.edge(c, 1.0, alpha(pal.edge, if e.inferred { a * 0.5 } else { a }), false, on.then(|| ends(e)));
            }
        }
    } else if l.edges == EdgeMode::All {
        for e in l.p.file_edges.iter().filter(|e| !e.in_cycle) {
            if !l.shown(e.from) || !l.shown(e.to) {
                continue;
            }
            let on = l.in_focus(e.from) && l.in_focus(e.to);
            let k = if on { 1.0 } else { dim };
            let c = curve(node_rect(l, view, e.from), node_rect(l, view, e.to), false);
            let w = (0.8 + (e.weight as f32).ln() * 0.25).min(2.6);
            pen.edge(c, w, alpha(pal.edge, base * k * if e.strong { 1.0 } else { 0.55 }), false, on.then_some((Sel::File(e.from), Sel::File(e.to))));
        }
    }
    for e in l.p.file_edges.iter().filter(|e| e.in_cycle) {
        if !l.shown(e.from) || !l.shown(e.to) {
            continue;
        }
        let on = l.in_focus(e.from) && l.in_focus(e.to);
        let k = if on { 1.0 } else { dim };
        let c = curve(node_rect(l, view, e.from), node_rect(l, view, e.to), false);
        pen.edge(c, 1.2, alpha(pal.cycle, (base * 1.4).min(0.8) * k), false, on.then_some((Sel::File(e.from), Sel::File(e.to))));
    }
}

fn node_rect(l: &Loaded, view: Rect, f: u32) -> Rect {
    l.cam.rect(view, l.layout.nodes[f as usize])
}

fn anchor(l: &Loaded, view: Rect, f: u32, s: u32) -> Rect {
    if s != NONE {
        return l.cam.rect(view, l.layout.row_rect(&l.p, s));
    }
    let n = l.layout.nodes[f as usize];
    l.cam.rect(view, Rect::from_min_size(n.min, vec2(n.width(), TITLE_H)))
}

/// 같은 파일 안의 요소끼리 잇는 선
fn draw_inner(pen: &mut Pen, l: &Loaded, view: Rect, vis: &[u32], pal: &Palette) {
    if l.edges == EdgeMode::None {
        return;
    }
    for &f in vis {
        let a = if l.in_focus(f) { 0.42 } else { 0.08 };
        for &i in &l.p.sym_adj[f as usize] {
            let e = &l.p.edges[i as usize];
            if e.from == e.to && e.from_sym != NONE && e.to_sym != NONE {
                let c = curve(anchor(l, view, f, e.from_sym), anchor(l, view, f, e.to_sym), true);
                pen.edge(c, 1.0, alpha(pal.inner, a), false, l.in_focus(f).then(|| ends(e)));
            }
        }
    }
}

/// 고른 노드나 행에서 나가고 들어오는 선을 위에 겹쳐 그린다.
fn draw_hot(pen: &mut Pen, l: &Loaded, view: Rect, s: Sel, detail: bool, pal: &Palette) {
    let Some(f) = l.file_of(s) else { return };
    if !l.shown(f) {
        return;
    }
    if let (Sel::File(_), false) = (s, detail) {
        for &i in &l.p.adj[f as usize] {
            let e = &l.p.file_edges[i as usize];
            if l.shown(e.from) && l.shown(e.to) {
                let color = if e.from == f { pal.outgoing } else { pal.incoming };
                pen.edge(curve(node_rect(l, view, e.from), node_rect(l, view, e.to), false), 1.6, color, true, Some((Sel::File(e.from), Sel::File(e.to))));
            }
        }
        return;
    }
    for &i in &l.p.sym_adj[f as usize] {
        let e = &l.p.edges[i as usize];
        let (from, to) = match s {
            Sel::Sym(y) => (l.belongs(e.from_sym, y), l.belongs(e.to_sym, y)),
            _ => (e.from == f && e.to != f, e.to == f && e.from != f),
        };
        if from == to || !l.shown(e.from) || !l.shown(e.to) {
            continue;
        }
        let color = if from { pal.outgoing } else { pal.incoming };
        let c = curve(anchor(l, view, e.from, e.from_sym), anchor(l, view, e.to, e.to_sym), e.from == e.to);
        pen.edge(c, 1.5, alpha(color, if e.inferred { 0.5 } else { 0.95 }), true, Some(ends(e)));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_node(
    ui: &egui::Ui,
    p: &Painter,
    l: &Loaded,
    thumbs: &mut crate::thumbs::Thumbs,
    view: Rect,
    f: u32,
    hot: Sel,
    pal: &Palette,
    dark: bool,
) {
    let n = &l.p.files[f as usize];
    let z = l.cam.zoom;
    let r = node_rect(l, view, f);
    let k = if l.in_focus(f) { 1.0 } else { 0.22 };
    let color = theme::kind_color(n.kind);
    let selected = l.file_of(l.sel) == Some(f);
    let hovered = l.file_of(hot) == Some(f);
    let line = if selected {
        Stroke::new(3.0, pal.select)
    } else if l.focus.is_some() && k == 1.0 {
        // 고른 것과 이어진 것은 선과 같은 색으로 둘러 구별한다.
        let r = l.rel[f as usize];
        Stroke::new(if r == Rel::Hit { 2.0 } else { 1.8 }, rel_color(r, pal))
    } else if n.cycle != NONE {
        Stroke::new(1.0, alpha(pal.cycle, 0.8 * k))
    } else if hovered {
        Stroke::new(1.5, pal.text)
    } else {
        Stroke::new(1.0, alpha(pal.node_line, k))
    };
    // 아주 멀리서는 색 상자만 그린다.
    if r.height() < 7.0 || r.width() < 14.0 {
        p.rect_filled(r, 0.0, alpha(color, k));
        if selected || (l.focus.is_some() && k == 1.0) {
            p.rect_stroke(r.expand(1.0), 0.0, line, StrokeKind::Outside);
        }
        if l.changes.file[f as usize] {
            p.rect_stroke(r.expand(1.0), 0.0, Stroke::new(1.5, pal.fresh), StrokeKind::Outside);
        }
        return;
    }
    let round = CornerRadius::same((5.0 * z).clamp(1.0, 6.0) as u8);
    let named = r.width() > 34.0 && r.height() > 12.0 && (k == 1.0 || l.focus.is_none());
    // 멀리서도 이름을 읽을 수 있게 제목 띠는 글자 높이보다 얇아지지 않는다.
    let head = if named { (TITLE_H * z).max(13.0) } else { TITLE_H * z };
    let title = Rect::from_min_max(r.min, pos2(r.right(), (r.top() + head).min(r.bottom())));
    p.rect_filled(r, round, if k == 1.0 { pal.node } else { alpha(pal.node, 0.6) });
    p.rect_filled(title, CornerRadius { sw: 0, se: 0, ..round }, alpha(color, k));

    let fs = font_px(13.0, z);
    if fs >= 6.0 || named {
        let size = fs.max(10.0_f32.min(head * 0.8));
        let pad = (7.0 * z).max(3.0);
        let cells = ((title.width() - pad * 2.0) / (size * 0.54)) as usize;
        let name = if n.bundle > 0 { format!("{} × {}", n.label(), n.bundle) } else { n.label().to_string() };
        p.with_clip_rect(title.intersect(view)).text(
            title.left_center() + vec2(pad, 0.0),
            Align2::LEFT_CENTER,
            clip_text(&name, cells),
            FontId::proportional(size),
            alpha(Color32::WHITE, k),
        );
    }

    let body = Rect::from_min_max(title.left_bottom(), r.max);
    if n.kind == FileKind::Image && n.bundle == 0 {
        if r.width() > 40.0 {
            let area = body.shrink(5.0 * z);
            match thumbs.get(ui.ctx(), &l.p, f) {
                Some(Some(t)) => {
                    let s = t.resolution_vec2();
                    let k2 = (area.width() / s.x).min(area.height() / s.y);
                    let at = Rect::from_center_size(area.center(), s * k2);
                    p.image(t.id(), at, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), alpha(Color32::WHITE, k));
                }
                Some(None) if fs >= 6.0 => {
                    p.text(area.center(), Align2::CENTER_CENTER, "미리보기 없음", FontId::proportional(fs), alpha(pal.weak, k));
                }
                _ => {}
            }
        }
    } else if n.syms().is_empty() {
        if fs >= 6.0 {
            let t = if n.kind.is_code() { format!("{} · {}줄", n.kind.label(), n.loc) } else { format!("{} · {}", n.kind.label(), human(n.size)) };
            p.with_clip_rect(body.intersect(view)).text(
                body.left_center() + vec2(7.0 * z, 0.0),
                Align2::LEFT_CENTER,
                t,
                FontId::proportional(font_px(11.0, z)),
                alpha(pal.weak, k),
            );
        }
    } else {
        draw_rows(p, l, view, body, f, hot, pal, dark, k);
    }
    p.rect_stroke(r, round, line, StrokeKind::Inside);
    if l.changes.file[f as usize] {
        p.rect_stroke(r.expand(2.0), round, Stroke::new(2.0, alpha(pal.fresh, k.max(0.5))), StrokeKind::Outside);
    }
    if l.severity[f as usize] >= 3 && fs >= 5.0 {
        p.circle_filled(title.right_center() - vec2(10.0 * z, 0.0), 3.5 * z.max(0.6), alpha(pal.cycle, k));
        p.circle_stroke(title.right_center() - vec2(10.0 * z, 0.0), 3.5 * z.max(0.6), Stroke::new(1.0, Color32::WHITE));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rows(p: &Painter, l: &Loaded, view: Rect, body: Rect, f: u32, hot: Sel, pal: &Palette, dark: bool, k: f32) {
    let z = l.cam.zoom;
    let rh = ROW_H * z;
    if rh < 2.2 {
        return;
    }
    let n = &l.p.files[f as usize];
    let fs = font_px(11.0, z);
    let p = p.with_clip_rect(view.intersect(body));
    for &s in &l.layout.rows[n.syms()] {
        let r = l.cam.rect(view, l.layout.row_rect(&l.p, s));
        if r.center().y < body.top() || r.bottom() < view.top() || r.top() > view.bottom() || r.right() < view.left() || r.left() > view.right() {
            continue;
        }
        let y = &l.p.symbols[s as usize];
        let x = r.left() + (8.0 + 11.0 * l.layout.indent[s as usize].min(6) as f32) * z;
        let chosen = l.sel == Sel::Sym(s);
        if chosen {
            // 고른 것만 색을 꽉 채우고 글자를 어둡게 한다.
            p.rect_filled(r, 0.0, pal.select);
        } else if let Some(&rel) = l.focus_syms.get(&s) {
            let c = rel_color(rel, pal);
            p.rect_filled(r, 0.0, alpha(c, 0.26));
            p.rect_filled(Rect::from_min_size(r.min, vec2((3.0 * z).max(1.5), r.height())), 0.0, c);
        } else if matches!(l.sel, Sel::Sym(y) if y != s && l.belongs(s, y)) {
            p.rect_filled(r, 0.0, alpha(pal.select, 0.12));
        } else if hot == Sel::Sym(s) {
            p.rect_filled(r, 0.0, alpha(pal.text, 0.12));
        }
        if l.changes.syms.contains(&s) {
            let bar = Rect::from_min_size(r.min, vec2((3.0 * z).max(1.5), r.height()));
            p.rect_filled(bar, 0.0, alpha(pal.fresh, k));
        }
        let ink = Color32::from_rgb(28, 24, 8);
        let color = if chosen { ink } else { theme::sym_color(y.kind, dark) };
        if fs < 6.0 {
            // 글자를 읽을 수 없는 거리에서는 이름 길이만큼의 막대로 대신한다.
            let w = (y.name.chars().count() as f32 * 6.0 * z).min(r.right() - x - 4.0 * z);
            let bar = Rect::from_min_size(pos2(x, r.top() + rh * 0.3), vec2(w.max(1.0), (rh * 0.4).max(1.0)));
            p.rect_filled(bar, 0.0, alpha(color, 0.55 * k));
            continue;
        }
        let cw = fs * 0.62;
        p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, y.kind.badge(), FontId::monospace(fs), alpha(color, k));
        let tx = x + 12.0 * z;
        // 줄 끝에는 복잡한 함수의 점수를 적는다.
        let mut right = r.right() - 5.0 * z;
        if y.cognitive >= 25 {
            let t = y.cognitive.to_string();
            p.text(pos2(right, r.center().y), Align2::RIGHT_CENTER, &t, FontId::monospace(fs), alpha(pal.cycle, k));
            right -= (t.len() as f32 + 1.0) * cw;
        }
        let cells = ((right - tx) / cw).max(1.0) as usize;
        let tc = if chosen {
            ink
        } else if y.has(flags::DECL) || y.kind == SymKind::Field { pal.weak } else { pal.text };
        p.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, clip_text(&y.name, cells), FontId::monospace(fs), alpha(tc, k));
    }
}

fn rel_color(r: Rel, pal: &Palette) -> Color32 {
    match r {
        Rel::Hit => pal.select,
        Rel::Out => pal.outgoing,
        Rel::In => pal.incoming,
        Rel::Both => pal.both,
        Rel::Far => pal.weak,
    }
}

fn legend(p: &Painter, view: Rect, l: &Loaded, seen: usize, pal: &Palette) {
    let y = view.bottom() - 14.0;
    let font = FontId::proportional(11.0);
    let status = p.text(pos2(view.right() - 12.0, y), Align2::RIGHT_CENTER, format!("{:.0}% · 화면에 {}개", l.cam.zoom * 100.0, seen), font.clone(), pal.weak);
    let mut x = view.left() + 12.0;
    let picked = l.src == Focus::Sel;
    for (c, t, on) in [
        (pal.select, "고른 것", picked),
        (pal.outgoing, "이것이 쓰는 것", picked),
        (pal.incoming, "이것을 쓰는 것", picked),
        (pal.both, "서로 쓰는 것", picked),
        (pal.cycle, "순환", true),
        (pal.fresh, "바뀐 것", true),
        (pal.inner, "파일 안", true),
    ] {
        if !on {
            continue;
        }
        let g = p.layout_no_wrap(t.to_string(), font.clone(), pal.weak);
        let end = x + 21.0 + g.size().x;
        // 좁으면 뒤쪽부터 뺀다.
        if end > status.left() - 12.0 {
            break;
        }
        p.line_segment([pos2(x, y), pos2(x + 16.0, y)], Stroke::new(2.0, c));
        p.galley(pos2(x + 21.0, y - g.size().y * 0.5), g, pal.weak);
        x = end + 14.0;
    }
}
