//! 앱 상태와 옆 패널.
use crate::analyze::human;
use crate::canvas::Camera;
use crate::changes::{self, Changes, Snapshot};
use crate::code::{CodeView, What};
use crate::diagnose;
use crate::layout::{self, COL_W, Layout, Mode, PAD, ROW_H, TITLE_H};
use crate::live::{Live, Msg};
use crate::macos;
use crate::model::*;
use crate::query::{self, Item};
use crate::settings::{self, CodeMode, Hide, Off, Settings};
use crate::theme;
use crate::thumbs::Thumbs;
use eframe::egui::{self, Align, Key, KeyboardShortcut, Modifiers, Panel, Pos2, Rect, RichText, ScrollArea, Vec2, vec2};
use rustc_hash::FxHashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sel {
    None,
    File(u32),
    Sym(u32),
}

impl From<Item> for Sel {
    fn from(i: Item) -> Sel {
        match i {
            Item::File(f) => Sel::File(f),
            Item::Sym(s) => Sel::Sym(s),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EdgeMode {
    All,
    Cycle,
    None,
}

/// 지금 강조하는 것이 무엇에서 왔는지
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    None,
    Sel,
    Issue(usize),
    Query,
    Changed,
}

/// 강조한 것이 고른 것과 어떤 사이인지
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rel {
    /// 진단이나 검색에 걸린 것
    Hit,
    /// 고른 것이 쓰는 것
    Out,
    /// 고른 것을 쓰는 것
    In,
    Both,
    /// 여러 단계 떨어진 이웃
    Far,
}

impl Rel {
    fn add(old: Option<Rel>, new: Rel) -> Rel {
        match old {
            Some(o) if o != new && o != Rel::Far => Rel::Both,
            _ => new,
        }
    }
}

/// 되돌아갈 수 있는 자리
#[derive(Clone)]
struct Place {
    sel: Sel,
    src: Focus,
    cam: Camera,
}

/// 다음 프레임에 화면을 옮길 곳. 옆 화면이 열리고 난 뒤의 크기에 맞추려고 미뤄 둔다.
#[derive(Clone, Copy)]
pub enum Aim {
    Sel(Sel),
    Focus,
    Dir(u32),
    /// 고른 것이 가려졌으면 보이게만 한다.
    Show(Sel),
}

pub struct Loaded {
    pub p: Project,
    pub layout: Layout,
    pub mode: Mode,
    pub cam: Camera,
    pub fly: Option<(Camera, Camera, f64)>,
    pub need_fit: bool,
    pub sel: Sel,
    pub menu: Sel,
    /// 오른쪽 클릭한 자리의 폴더
    pub menu_dir: Option<u32>,
    pub drag: Option<u32>,
    pub wheel_zoom: bool,
    pub edges: EdgeMode,
    pub isolate: bool,
    pub focus: Option<Vec<bool>>,
    pub focus_syms: FxHashMap<u32, Rel>,
    /// 파일마다 고른 것과의 사이. focus 가 있을 때만 뜻이 있다.
    pub rel: Vec<Rel>,
    pub cut: Vec<(u32, u32)>,
    /// 파일마다 걸린 진단의 가장 높은 단계
    pub severity: Vec<u8>,
    /// 변경을 견줄 기준점
    base: Snapshot,
    pub changes: Changes,
    /// 이 목표에서 먼저 볼 진단
    plan: Vec<usize>,
    pub src: Focus,
    hops: u32,
    hidden: [bool; FileKind::ALL.len()],
    /// 숨긴 폴더와 패턴
    pub hide: Hide,
    pub off: Vec<Off>,
    /// 걸린 파일이 모두 숨겨져 보이지 않는 진단
    mute: Vec<bool>,
    pub dir_kids: Vec<Vec<u32>>,
    /// 폴더마다 하위 폴더까지 든 파일 수
    pub dir_files: Vec<u32>,
    back: Vec<Place>,
    ahead: Vec<Place>,
    pub aim: Option<Aim>,
    pub last_view: Option<Rect>,
    /// ⌘ 를 누른 채 가리키는 선의 양 끝
    pub link: Option<(Sel, Sel)>,
    pub code: Option<CodeView>,
    /// 마지막으로 띄운 코드. 갱신 뒤에 스크롤을 지킬지 정한다.
    pub code_id: u64,
    pub code_at: Sel,
    kind_count: [u32; FileKind::ALL.len()],
    results: Vec<Item>,
}

impl Loaded {
    pub fn new(p: Project, hide: Hide) -> Loaded {
        let edges = if p.file_edges.len() > 4000 { EdgeMode::Cycle } else { EdgeMode::All };
        let mut l = Loaded {
            layout: Layout::default(),
            mode: Mode::Folder,
            cam: Camera { center: Pos2::ZERO, zoom: 1.0 },
            fly: None,
            need_fit: true,
            sel: Sel::None,
            menu: Sel::None,
            menu_dir: None,
            drag: None,
            wheel_zoom: false,
            edges,
            isolate: false,
            focus: None,
            focus_syms: Default::default(),
            rel: vec![],
            cut: vec![],
            severity: vec![],
            base: Snapshot::new(&p),
            changes: Changes { file: vec![false; p.files.len()], ..Default::default() },
            plan: vec![],
            src: Focus::None,
            hops: 1,
            hidden: Default::default(),
            hide,
            off: vec![],
            mute: vec![],
            dir_kids: vec![],
            dir_files: vec![],
            back: vec![],
            ahead: vec![],
            aim: None,
            last_view: None,
            link: None,
            code: None,
            code_id: 0,
            code_at: Sel::None,
            kind_count: Default::default(),
            results: vec![],
            p,
        };
        l.tally();
        l.relayout();
        l
    }

    /// 프로젝트나 목표가 바뀔 때마다 새로 세는 값
    fn tally(&mut self) {
        self.off = self.p.files.iter().map(|f| self.hide.test(&f.path, false)).collect();
        self.mute = self.p.issues.iter().map(|i| !i.files.is_empty() && i.files.iter().all(|&f| self.is_off(f))).collect();
        self.dir_kids = vec![vec![]; self.p.dirs.len()];
        self.dir_files = vec![0; self.p.dirs.len()];
        for f in &self.p.files {
            self.dir_files[f.dir as usize] += f.bundle.max(1);
        }
        // 부모가 자식보다 앞에 있다.
        for d in (0..self.p.dirs.len()).rev() {
            let up = self.p.dirs[d].parent;
            if up != NONE {
                self.dir_files[up as usize] += self.dir_files[d];
                self.dir_kids[up as usize].push(d as u32);
            }
        }
        for k in &mut self.dir_kids {
            k.sort_by(|a, b| self.p.dirs[*a as usize].path.cmp(&self.p.dirs[*b as usize].path));
        }
        self.severity = vec![0; self.p.files.len()];
        for i in &self.p.issues {
            for &f in &i.files {
                let s = &mut self.severity[f as usize];
                *s = (*s).max(self.p.sev(i));
            }
        }
        self.kind_count = Default::default();
        for f in &self.p.files {
            self.kind_count[f.kind as usize] += f.bundle.max(1);
        }
        self.plan = diagnose::plan(&self.p, self.p.goal, |i| !self.mute[i]);
    }

    pub fn is_off(&self, f: u32) -> bool {
        self.off[f as usize] != Off::No
    }

    /// 지금 목표에서의 단계. 숨긴 파일에만 걸린 진단은 0
    pub fn sev(&self, i: usize) -> u8 {
        if self.mute[i] { 0 } else { self.p.sev(&self.p.issues[i]) }
    }

    pub fn set_hide(&mut self, h: Hide) {
        self.hide = h;
        self.tally();
        self.code = None;
        let gone = match self.src {
            Focus::Issue(i) => self.mute[i],
            _ => self.file_of(self.sel).is_some_and(|f| self.is_off(f)),
        };
        if gone {
            self.clear_focus();
        }
        self.mark();
        self.relayout();
    }

    fn set_goal(&mut self, g: Goal) {
        self.p.goal = g;
        self.tally();
        if let Focus::Issue(i) = self.src {
            if self.sev(i) == 0 {
                self.clear_focus();
            }
        }
    }

    fn rebase(&mut self) {
        self.base = Snapshot::new(&self.p);
        self.changes = Changes { file: vec![false; self.p.files.len()], ..Default::default() };
        if self.src == Focus::Changed {
            self.clear_focus();
        }
    }

    /// 다시 분석한 결과로 갈아 끼운다. 보던 자리, 고른 것, 강조한 것, 노드 위치를 지킨다.
    /// 파일 번호가 어떻게 바뀌었는지 돌려준다.
    fn absorb(&mut self, mut p: Project) -> Vec<Option<u32>> {
        p.goal = self.p.goal;
        let at: FxHashMap<&str, u32> = p.files.iter().enumerate().map(|(i, f)| (&*f.path, i as u32)).collect();
        let to: Vec<Option<u32>> = self.p.files.iter().map(|f| at.get(&*f.path).copied()).collect();
        drop(at);
        let file = |f: u32| to[f as usize];
        let sym = |s: u32| {
            let y = &self.p.symbols[s as usize];
            let name = self.p.sym_label(s);
            let nth = (self.p.files[y.file as usize].sym_start..s).filter(|&t| self.p.sym_label(t) == name).count();
            let n = p.files[file(y.file)? as usize].syms();
            n.map(|t| t as u32).filter(|&t| p.sym_label(t) == name).nth(nth)
        };
        let sel = |s: Sel| match s {
            Sel::None => Sel::None,
            Sel::File(f) => file(f).map_or(Sel::None, Sel::File),
            // 이름이 바뀌었으면 그 파일이라도 고른 채로 둔다.
            Sel::Sym(y) => sym(y).map(Sel::Sym).or(file(self.p.symbols[y as usize].file).map(Sel::File)).unwrap_or(Sel::None),
        };
        let (new_sel, new_menu) = (sel(self.sel), sel(self.menu));
        let src = match self.src {
            Focus::Issue(i) => changes::follow(&self.p, i, &p).map_or(Focus::None, Focus::Issue),
            Focus::Sel if new_sel == Sel::None => Focus::None,
            s => s,
        };
        let drag = self.drag.and_then(file);
        let place = |q: &Place| {
            let to = sel(q.sel);
            // 진단은 이름으로 찾는다. 사라졌으면 자리만 남긴다.
            let src = match q.src {
                Focus::Issue(i) => {
                    let it = &self.p.issues[i];
                    p.issues.iter().position(|n| n.kind == it.kind && n.title == it.title).map_or(Focus::None, Focus::Issue)
                }
                Focus::Sel if to == Sel::None => Focus::None,
                s => s,
            };
            Place { sel: to, src, cam: q.cam }
        };
        let (back, ahead) = (self.back.iter().map(place).collect(), self.ahead.iter().map(place).collect());
        let mut before = vec![Rect::NOTHING; p.files.len()];
        for (f, t) in to.iter().enumerate() {
            if let Some(t) = t {
                before[*t as usize] = self.layout.nodes[f];
            }
        }
        // 새로 배치하더라도 보던 파일이 화면의 같은 자리에 남도록 기억해 둔다.
        let anchor = self
            .file_of(self.sel)
            .into_iter()
            .chain({
                let c = self.cam.center;
                let near = |f: &u32| self.layout.nodes[*f as usize].distance_sq_to_pos(c);
                (0..to.len() as u32).filter(|&f| to[f as usize].is_some() && self.layout.nodes[f as usize].is_positive()).min_by(|a, b| near(a).total_cmp(&near(b)))
            })
            .find_map(|f| Some((file(f)?, self.layout.nodes[f as usize])))
            .filter(|a| a.1.is_positive());
        let links = |p: &Project| p.file_edges.iter().map(|e| (e.from, e.to)).collect::<Vec<_>>();
        let same_shape = to.iter().enumerate().all(|(i, t)| *t == Some(i as u32)) && to.len() == p.files.len() && links(&self.p) == links(&p);

        let old = std::mem::replace(&mut self.p, p);
        // 큰 프로젝트에서는 메모리를 돌려주는 데도 시간이 걸린다.
        std::thread::spawn(move || {
            drop(old);
            macos::release_free_memory();
        });
        self.changes = self.base.diff(&self.p);
        self.tally();
        self.code = None;
        self.link = None;
        self.aim = None;
        (self.back, self.ahead) = (back, ahead);
        self.drag = drag;
        self.menu = new_menu;
        self.menu_dir = None;
        self.sel = new_sel;
        self.src = src;
        // 결과 목록의 번호는 이제 맞지 않는다. 부른 쪽에서 쿼리를 다시 돌린다.
        self.results.clear();
        self.mark();
        let keep = self.mode == Mode::Folder || same_shape;
        let l = if keep { layout::update(&self.p, &|f| self.shown(f), &before) } else { None };
        match l {
            Some(l) => self.layout = l,
            None => {
                let fit = self.need_fit;
                self.relayout();
                self.need_fit = fit;
                if let Some((f, was)) = anchor {
                    let now = self.layout.nodes[f as usize];
                    if now.is_positive() {
                        self.cam.center += now.min - was.min;
                    }
                } else {
                    self.need_fit = true;
                }
            }
        }
        to
    }

    pub fn shown(&self, f: u32) -> bool {
        !self.is_off(f)
            && !self.hidden[self.p.files[f as usize].kind as usize]
            && (!self.isolate || self.focus.as_ref().is_none_or(|v| v[f as usize]))
    }

    pub fn in_focus(&self, f: u32) -> bool {
        self.focus.as_ref().is_none_or(|v| v[f as usize])
    }

    pub fn file_of(&self, s: Sel) -> Option<u32> {
        match s {
            Sel::None => None,
            Sel::File(f) => Some(f),
            Sel::Sym(s) => Some(self.p.symbols[s as usize].file),
        }
    }

    /// 심볼 s 가 y 자신이거나 y 에 속하는가
    pub fn belongs(&self, s: u32, y: u32) -> bool {
        s != NONE && (s == y || self.p.symbols[s as usize].parent == y)
    }

    pub fn row_at(&self, f: u32, w: Pos2) -> Option<u32> {
        let o = self.layout.nodes[f as usize].min;
        let (x, y) = ((w.x - o.x) / COL_W, (w.y - o.y - TITLE_H - PAD * 0.5) / ROW_H);
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let per = self.layout.rows_per_col(&self.p, f);
        let n = &self.p.files[f as usize];
        if y as u32 >= per {
            return None;
        }
        self.layout.rows[n.syms()].get((x as u32 * per + y as u32) as usize).copied()
    }

    fn relayout(&mut self) {
        let l = layout::build(&self.p, &|f| self.shown(f), self.mode);
        self.layout = l;
        self.need_fit = true;
        self.fly = None;
    }

    pub fn select(&mut self, s: Sel) {
        if s == Sel::None {
            self.clear_focus();
            return;
        }
        self.sel = s;
        self.src = Focus::Sel;
        self.refocus();
    }

    pub fn clear_focus(&mut self) {
        self.sel = Sel::None;
        self.src = Focus::None;
        self.refocus();
    }

    /// 강조할 것을 다시 계산하고, 강조한 것만 보는 중이면 다시 배치한다.
    pub fn refocus(&mut self) {
        let was = self.isolate;
        self.mark();
        if was {
            self.relayout();
        }
    }

    fn mark(&mut self) {
        let mut on = vec![false; self.p.files.len()];
        let mut rel: Vec<Option<Rel>> = vec![None; self.p.files.len()];
        self.focus_syms.clear();
        self.cut.clear();
        match self.src {
            Focus::None => {
                self.focus = None;
                self.isolate = false;
                return;
            }
            Focus::Sel => match self.sel {
                Sel::None => {}
                Sel::File(f) => self.spread(f, &mut on, &mut rel),
                Sel::Sym(y) => {
                    let f = self.p.symbols[y as usize].file;
                    on[f as usize] = true;
                    for &i in &self.p.sym_adj[f as usize] {
                        let e = &self.p.edges[i as usize];
                        for (me, other, of, r) in [(e.from_sym, e.to_sym, e.to, Rel::Out), (e.to_sym, e.from_sym, e.from, Rel::In)] {
                            if !self.belongs(me, y) {
                                continue;
                            }
                            on[of as usize] = true;
                            if !self.belongs(other, y) {
                                rel[of as usize] = Some(Rel::add(rel[of as usize], r));
                                if other != NONE {
                                    let old = self.focus_syms.get(&other).copied();
                                    self.focus_syms.insert(other, Rel::add(old, r));
                                }
                            }
                        }
                    }
                }
            },
            Focus::Issue(i) => {
                let i = &self.p.issues[i];
                for &f in &i.files {
                    on[f as usize] = true;
                }
                self.focus_syms.extend(i.syms.iter().map(|&s| (s, Rel::Hit)));
                self.cut.clone_from(&i.cut);
            }
            Focus::Changed => {
                on.clone_from(&self.changes.file);
                self.focus_syms.extend(self.changes.syms.iter().map(|&s| (s, Rel::Hit)));
            }
            Focus::Query => {
                for r in &self.results {
                    match *r {
                        Item::File(f) => on[f as usize] = true,
                        Item::Sym(s) => {
                            on[self.p.symbols[s as usize].file as usize] = true;
                            self.focus_syms.insert(s, Rel::Hit);
                        }
                    }
                }
            }
        }
        self.rel = rel.into_iter().map(|r| r.unwrap_or(Rel::Hit)).collect();
        self.focus = Some(on);
    }

    /// f 에서 hops 단계 안에 있는 파일
    fn spread(&self, f: u32, on: &mut [bool], rel: &mut [Option<Rel>]) {
        on[f as usize] = true;
        let mut cur = vec![f];
        for hop in 0..self.hops {
            let mut next = vec![];
            for v in cur {
                for &i in &self.p.adj[v as usize] {
                    let e = &self.p.file_edges[i as usize];
                    let (o, r) = if e.from == v { (e.to, Rel::Out) } else { (e.from, Rel::In) };
                    if hop == 0 {
                        rel[o as usize] = Some(Rel::add(rel[o as usize], r));
                    }
                    if !std::mem::replace(&mut on[o as usize], true) {
                        if hop > 0 {
                            rel[o as usize] = Some(Rel::Far);
                        }
                        next.push(o);
                    }
                }
            }
            cur = next;
        }
    }

    fn fly_to(&mut self, ctx: &egui::Context, r: Rect, view: Vec2, max: f32) {
        if r.is_positive() {
            self.fly = Some((self.cam, Camera::fit(r, view, max), ctx.input(|i| i.time)));
            ctx.request_repaint();
        }
    }

    /// 미뤄 둔 이동을 지금 화면 크기에 맞춰 시작한다.
    pub fn take_aim(&mut self, ctx: &egui::Context, view: Vec2) {
        let row = |s: Sel, l: &Loaded| match s {
            Sel::None => Rect::NOTHING,
            Sel::File(f) => l.layout.nodes[f as usize],
            Sel::Sym(y) if l.layout.nodes[l.p.symbols[y as usize].file as usize].is_positive() => l.layout.row_rect(&l.p, y),
            Sel::Sym(_) => Rect::NOTHING,
        };
        match self.aim.take() {
            None => {}
            Some(Aim::Sel(s)) => {
                let pad = if matches!(s, Sel::Sym(_)) { vec2(260.0, 200.0) } else { vec2(120.0, 120.0) };
                let r = row(s, self);
                if r.is_positive() {
                    self.fly_to(ctx, r.expand2(pad), view, 1.3);
                }
            }
            Some(Aim::Focus) => {
                let mut b = Rect::NOTHING;
                if let Some(on) = &self.focus {
                    for (f, r) in self.layout.nodes.iter().enumerate() {
                        if on[f] && r.is_positive() {
                            b = b.union(*r);
                        }
                    }
                }
                self.fly_to(ctx, b, view, 1.0);
            }
            Some(Aim::Dir(d)) => {
                if let Some(x) = self.layout.dirs.iter().find(|x| x.0 == d) {
                    self.fly_to(ctx, x.1, view, 1.0);
                }
            }
            Some(Aim::Show(s)) => {
                let r = row(s, self);
                let seen = Rect::from_center_size(self.cam.center, (view - vec2(30.0, 30.0)) / self.cam.zoom);
                // 큰 노드는 눌린 곳이 이미 보이므로 폭이 다 들어올 때만 옮긴다.
                if r.is_positive() && r.width() < seen.width() && !(seen.left()..=seen.right()).contains(&r.right()) {
                    let to = Camera { center: self.cam.center + vec2(r.right() - seen.right(), 0.0), zoom: self.cam.zoom };
                    self.fly = Some((self.cam, to, ctx.input(|i| i.time)));
                    ctx.request_repaint();
                }
            }
        }
    }

    fn here(&self) -> Place {
        Place { sel: self.sel, src: self.src, cam: self.fly.map_or(self.cam, |f| f.1) }
    }

    /// 다른 것을 고르기 전에 지금 자리를 적어 둔다.
    pub fn leave(&mut self) {
        let h = self.here();
        self.ahead.clear();
        if self.back.last().is_none_or(|b| (b.sel, b.src) != (h.sel, h.src) || b.cam.center.distance(h.cam.center) > 1.0) {
            self.back.push(h);
            if self.back.len() > 100 {
                self.back.remove(0);
            }
        }
    }

    /// 자리를 적어 두고 s 를 골라 그리로 옮긴다.
    pub fn visit(&mut self, s: Sel) {
        self.leave();
        self.select(s);
        self.aim = Some(Aim::Sel(s));
    }

    pub fn can_travel(&self) -> (bool, bool) {
        (!self.back.is_empty(), !self.ahead.is_empty())
    }

    /// 이전 자리나 다음 자리로
    pub fn travel(&mut self, ctx: &egui::Context, back: bool) {
        let h = self.here();
        let Some(to) = (if back { self.back.pop() } else { self.ahead.pop() }) else { return };
        if back { self.ahead.push(h) } else { self.back.push(h) }
        self.sel = to.sel;
        self.src = to.src;
        self.need_fit = false;
        self.refocus();
        if !self.need_fit {
            self.aim = None;
            self.fly = Some((self.cam, to.cam, ctx.input(|i| i.time)));
        }
        ctx.request_repaint();
    }

    /// 코드 화면이 보일 것
    pub fn what(&self) -> Option<What> {
        match (self.src, self.sel) {
            (Focus::Issue(i), _) => Some(What::Issue(i)),
            (_, Sel::None) => None,
            (_, s) => Some(What::Sel(s)),
        }
    }

    pub fn name_of(&self, s: Sel) -> String {
        match s {
            Sel::None => String::new(),
            Sel::File(f) => self.p.files[f as usize].label().to_string(),
            Sel::Sym(y) => self.p.sym_label(y),
        }
    }

    pub fn describe(&self, s: Sel) -> String {
        match s {
            Sel::None => String::new(),
            Sel::File(f) => {
                let n = &self.p.files[f as usize];
                let mut t = format!("{}\n들어옴 {} · 나감 {}", n.path, n.fan_in, n.fan_out);
                if n.kind.is_code() {
                    t += &format!(" · {}줄 · 요소 {}개", n.loc, n.syms().len());
                } else {
                    t += &format!(" · {}", human(n.size));
                }
                t
            }
            Sel::Sym(s) => {
                let y = &self.p.symbols[s as usize];
                let mut t = format!("{} {}\n{}줄째부터 {}줄 · 들어옴 {} · 나감 {}", y.kind.label(), self.p.sym_label(s), y.line, y.lines(), y.fan_in, y.fan_out);
                if y.kind.is_fn() && !y.has(flags::DECL) {
                    t += &format!("\n인지 복잡도 {} · 중첩 {} · 인자 {}", y.cognitive, y.nesting, y.params);
                }
                t
            }
        }
    }

    fn item_label(&self, i: Item) -> String {
        match i {
            Item::File(f) => {
                let n = &self.p.files[f as usize];
                format!("{}   ←{} →{}", n.label(), n.fan_in, n.fan_out)
            }
            Item::Sym(s) => {
                let y = &self.p.symbols[s as usize];
                let cog = if y.cognitive > 0 { format!("  복잡도 {}", y.cognitive) } else { String::new() };
                format!("{} {}   {}:{}{}", y.kind.badge(), self.p.sym_label(s), self.p.files[y.file as usize].label(), y.line, cog)
            }
        }
    }

    pub fn open_in_editor(&self, s: Sel) {
        let Some(f) = self.file_of(s) else { return };
        let n = &self.p.files[f as usize];
        if n.bundle > 0 {
            return self.reveal(s);
        }
        let path = self.p.abs(f);
        let binary = crate::files::head(&path, 4096).map_or(true, |b| b.contains(&0));
        let how = open_as(&n.path, binary);
        if how == How::Show {
            return self.reveal(s);
        }
        let line = if let Sel::Sym(s) = s { self.p.symbols[s as usize].line } else { 1 };
        let mut cmd = std::process::Command::new("/usr/bin/open");
        if how == How::Text && Path::new("/Applications/Visual Studio Code.app").exists() {
            let esc: String = path
                .to_string_lossy()
                .bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect();
            cmd.arg(format!("vscode://file{esc}:{line}"));
        } else if how == How::Text {
            cmd.arg("-t").arg(path);
        } else {
            cmd.arg(path);
        }
        run_detached(cmd);
    }

    pub fn reveal(&self, s: Sel) {
        let Some(f) = self.file_of(s) else { return };
        let mut cmd = std::process::Command::new("/usr/bin/open");
        let path = self.p.abs(f);
        if self.p.files[f as usize].bundle > 0 {
            cmd.arg(path.parent().unwrap_or(&path));
        } else {
            cmd.arg("-R").arg(path);
        }
        run_detached(cmd);
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum How {
    /// 글 편집기로 연다.
    Text,
    /// 그 형식을 보는 앱으로 연다.
    View,
    /// Finder 에서 보이기만 한다.
    Show,
}

/// 남이 만든 폴더의 파일을 두 번 누르는 것만으로 무언가 실행되면 안 된다.
/// `open` 은 `.command` 나 앱, 설치 파일을 그대로 실행하므로 보기만 하는 형식을 정해 두고 나머지는 Finder 에 맡긴다.
fn open_as(name: &str, binary: bool) -> How {
    let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "ico" | "icns" | "psd" | "tga" | "pdf" => How::View,
        "wav" | "mp3" | "ogg" | "flac" | "m4a" | "aac" | "mid" | "mp4" | "mov" | "avi" | "mkv" | "webm" => How::View,
        _ if binary => How::Show,
        // html 과 svg 도 브라우저로 열면 안에 든 스크립트가 돌아 글로 연다.
        _ => How::Text,
    }
}

fn run_detached(mut c: std::process::Command) {
    // 시험이 아무 데나 눌러도 다른 앱이 뜨지 않게 한다.
    if cfg!(test) {
        return;
    }
    // 좀비 프로세스가 남지 않도록 끝날 때까지 다른 스레드에서 기다린다.
    if let Ok(mut ch) = c.spawn() {
        std::thread::spawn(move || ch.wait());
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Tab {
    Issues,
    Changes,
    Query,
    Folders,
}

/// 단축키 안내가 따라가는 포인터의 자리
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Zone {
    Canvas,
    Code,
    Other,
}

/// 명령줄로 받은 시작 상태. 화면을 파일로 저장해 확인할 때도 쓴다.
#[derive(Default, Clone)]
pub struct Boot {
    pub goal: Option<Goal>,
    pub root: Option<PathBuf>,
    pub query: Option<String>,
    pub issue: Option<usize>,
    pub select: Option<String>,
    pub zoom: Option<f32>,
    pub layered: bool,
    pub isolate: bool,
    pub shot: Option<PathBuf>,
    /// 파일 변경을 이만큼 반영한 뒤에 화면을 저장한다.
    pub after: u32,
    pub changes: bool,
    pub settings: bool,
    pub folders: bool,
}

pub struct App {
    pub loaded: Option<Loaded>,
    pub thumbs: Thumbs,
    pub view_size: Vec2,
    /// 처음 분석하는 중인 폴더
    pub job: Option<Live>,
    /// 화면에 있는 폴더를 지켜보는 작업
    live: Option<Live>,
    pub set: Settings,
    pub set_open: bool,
    /// 설정 창에서 고치는 중인 숨김 패턴
    pub hide_text: String,
    /// 지난 프레임의 화면 자리. 단축키 안내가 포인터 아래에 맞춰 바뀐다.
    pub canvas_rect: Rect,
    pub code_rect: Rect,
    /// 포인터가 있는 곳. 창 크기를 바꾸는 동안에는 바꾸지 않는다.
    pub zone: Zone,
    window: Rect,
    resizing: bool,
    /// 마지막으로 바뀐 것을 반영한 때와 걸린 시간
    synced: Option<(Instant, u128)>,
    error: Option<String>,
    recent: Vec<PathBuf>,
    pub tab: Tab,
    query: String,
    query_err: String,
    /// 숨겨서 뺀 결과 수
    query_off: usize,
    focus_search: bool,
    pub boot: Boot,
    settle: u32,
    updates: u32,
}

fn open_url(url: &str) {
    let mut cmd = std::process::Command::new("/usr/bin/open");
    cmd.arg(url);
    run_detached(cmd);
}

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const RELOAD: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::R);
const FIND: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
const PREFS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma);
const BACK: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::OpenBracket);
const AHEAD: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::CloseBracket);
const FIT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num0);

impl App {
    pub fn new(ctx: &egui::Context, boot: Boot) -> App {
        theme::install_fonts(ctx);
        let mut set = Settings::parse(&settings::read("settings.txt"));
        set.goal = boot.goal.unwrap_or(set.goal);
        let recent = settings::read("recent.txt").lines().map(PathBuf::from).filter(|p| p.is_dir()).collect();
        let mut a = App {
            loaded: None,
            thumbs: Thumbs::default(),
            view_size: vec2(800.0, 600.0),
            job: None,
            live: None,
            hide_text: set.hide.join("\n"),
            set,
            set_open: boot.settings,
            canvas_rect: Rect::NOTHING,
            code_rect: Rect::NOTHING,
            zone: Zone::Other,
            window: Rect::NOTHING,
            resizing: false,
            synced: None,
            error: None,
            recent,
            tab: Tab::Issues,
            query: String::new(),
            query_err: String::new(),
            query_off: 0,
            focus_search: false,
            boot,
            settle: 0,
            updates: 0,
        };
        if let Some(r) = a.boot.root.clone() {
            a.open(ctx, r);
        }
        a
    }

    fn open(&mut self, ctx: &egui::Context, root: PathBuf) {
        let root = root.canonicalize().unwrap_or(root);
        let ctx = ctx.clone();
        self.error = None;
        self.job = Some(Live::start(root, self.set.live, move || ctx.request_repaint()));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let gone = std::sync::mpsc::TryRecvError::Disconnected;
        let msg = self.job.as_ref().map(|j| j.rx.try_recv());
        match msg {
            None => {}
            Some(Ok(Msg::Opened(Ok(p)))) => {
                self.live = self.job.take();
                self.opened(ctx, p);
            }
            Some(Ok(Msg::Opened(Err(e)) | Msg::Failed(e))) => {
                self.job = None;
                self.error = Some(e);
            }
            Some(Err(e)) if e == gone => {
                self.job = None;
                self.error = Some("분석이 중단되었습니다".into());
            }
            Some(_) => ctx.request_repaint_after(std::time::Duration::from_millis(120)),
        }
        // 여러 번 쌓였으면 마지막 것만 그린다.
        let mut last = None;
        while let Some(Ok(m)) = self.live.as_ref().map(|l| l.rx.try_recv()) {
            match m {
                Msg::Updated(p) => last = Some(p),
                Msg::Opened(_) => {}
                Msg::Failed(e) => self.error = Some(e),
            }
        }
        if let Some(p) = last {
            self.updated(ctx, p);
        }
    }

    fn opened(&mut self, ctx: &egui::Context, mut p: Project) {
        self.synced = None;
        if self.loaded.as_ref().is_some_and(|l| l.p.root == p.root) {
            self.updated(ctx, p);
            return;
        }
        p.goal = self.set.goal;
        let root = p.root.clone();
        self.thumbs.clear();
        self.loaded = None;
        let hide = Hide::new(&self.set.hide, settings::hidden_of(&settings::read("hidden.txt"), &p.root));
        self.loaded = Some(Loaded::new(p, hide));
        self.recent.retain(|r| *r != root);
        self.recent.insert(0, root);
        self.recent.truncate(8);
        if self.boot.shot.is_none() {
            let s: Vec<_> = self.recent.iter().map(|p| p.to_string_lossy()).filter(|p| settings::listable(p)).collect();
            settings::write("recent.txt", &s.join("\n"));
        }
        self.run_query(ctx, false);
        self.apply_boot(ctx);
    }

    fn updated(&mut self, ctx: &egui::Context, p: Project) {
        let Some(l) = &mut self.loaded else { return };
        self.synced = Some((Instant::now(), p.stats.millis));
        self.updates += 1;
        let hash: Vec<u64> = l.p.files.iter().map(|f| f.hash).collect();
        let to = l.absorb(p);
        let new = &l.p.files;
        self.thumbs.renumber(|f| to.get(f as usize).copied().flatten().filter(|&t| new[t as usize].hash == hash[f as usize]));
        self.run_query(ctx, false);
        ctx.request_repaint();
    }

    pub fn save_settings(&self) {
        if self.boot.shot.is_none() {
            settings::write("settings.txt", &self.set.text());
        }
    }

    /// 숨김 패턴이나 이 프로젝트에서 숨긴 폴더가 바뀌었을 때
    pub fn apply_hide(&mut self, ctx: &egui::Context, paths: Option<Vec<String>>) {
        if let Some(l) = &mut self.loaded {
            if let (Some(v), None) = (&paths, &self.boot.shot) {
                let t = settings::with_hidden(&settings::read("hidden.txt"), &l.p.root, v);
                settings::write("hidden.txt", &t);
            }
            let paths = paths.unwrap_or_else(|| std::mem::take(&mut l.hide.paths));
            l.set_hide(Hide::new(&self.set.hide, paths));
        }
        self.run_query(ctx, false);
    }

    /// 폴더나 파일 하나를 숨긴다.
    pub fn hide_path(&mut self, ctx: &egui::Context, path: &str) {
        let Some(l) = &self.loaded else { return };
        if path.is_empty() {
            return;
        }
        // 이미 숨긴 것이 이 폴더 안에 있으면 하나로 합친다.
        let mut v = l.hide.paths.clone();
        v.retain(|p| p != path && !p.strip_prefix(path).is_some_and(|r| r.starts_with('/')));
        v.push(path.to_string());
        self.apply_hide(ctx, Some(v));
    }

    /// 지금 보는 것에 쓰는 코드 화면 설정
    pub fn code_mode(&mut self) -> Option<&mut CodeMode> {
        Some(match self.loaded.as_ref()?.what()? {
            What::Issue(_) => &mut self.set.issue_code,
            What::Sel(_) => &mut self.set.sym_code,
        })
    }

    fn apply_boot(&mut self, ctx: &egui::Context) {
        let b = self.boot.clone();
        let Some(l) = &mut self.loaded else { return };
        if b.layered {
            l.mode = Mode::Layered;
            l.relayout();
        }
        l.isolate = b.isolate;
        if b.changes {
            self.tab = Tab::Changes;
        }
        if b.folders {
            self.tab = Tab::Folders;
        }
        if let Some(q) = b.query {
            self.query = q;
            self.tab = Tab::Query;
            self.run_query(ctx, true);
        }
        let Some(l) = &mut self.loaded else { return };
        if let Some(i) = b.issue.and_then(|i| l.plan.get(i).copied()) {
            l.src = Focus::Issue(i);
            l.refocus();
        }
        if let Some(s) = b.select {
            let sym = (0..l.p.symbols.len() as u32).find(|&i| l.p.sym_label(i) == s).map(Sel::Sym);
            let file = (0..l.p.files.len() as u32).find(|&f| l.p.files[f as usize].path.ends_with(&s)).map(Sel::File);
            if let Some(s) = sym.or(file) {
                l.select(s);
            }
        }
        if let Some(z) = b.zoom {
            let c = match l.sel {
                Sel::Sym(s) => l.layout.row_rect(&l.p, s).center(),
                Sel::File(f) => l.layout.nodes[f as usize].center(),
                Sel::None => l.layout.bounds.0.center(),
            };
            l.cam = Camera { center: c, zoom: z };
            l.need_fit = false;
            l.fly = None;
        }
    }

    fn run_query(&mut self, ctx: &egui::Context, focus: bool) {
        let Some(l) = &mut self.loaded else { return };
        self.query_err.clear();
        match query::parse(&self.query) {
            Ok(q) => {
                l.results = query::run(&l.p, &q);
                let all = l.results.len();
                let mut v = std::mem::take(&mut l.results);
                v.retain(|&i| l.file_of(i.into()).is_none_or(|f| !l.is_off(f)));
                self.query_off = all - v.len();
                l.results = v;
                if !focus && l.src == Focus::Query {
                    l.refocus();
                }
                if focus {
                    l.leave();
                    l.sel = Sel::None;
                    l.src = Focus::Query;
                    l.refocus();
                    l.aim = Some(Aim::Focus);
                    ctx.request_repaint();
                }
            }
            Err(e) => {
                l.results.clear();
                self.query_err = e;
                if l.src == Focus::Query {
                    l.clear_focus();
                }
            }
        }
    }

    fn save_png(&self, ctx: &egui::Context, path: PathBuf, quit: bool) {
        let c = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
            let [w, h] = img.resolution();
            let bytes: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
            let ok = std::fs::File::create(&path).ok().and_then(|f| {
                let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
                e.set_color(png::ColorType::Rgba);
                e.write_header().ok()?.write_image_data(&bytes).ok()
            });
            if ok.is_none() {
                eprintln!("PNG 를 저장하지 못했습니다: {}", path.display());
            }
            if quit {
                println!("메모리 {}", human(macos::memory_footprint()));
                c.send_viewport_cmd(egui::ViewportCommand::Close);
                c.request_repaint();
            }
        })));
    }

    fn pick_folder(&mut self, ctx: &egui::Context) {
        if cfg!(test) {
            return;
        }
        let mut d = rfd::FileDialog::new().set_title("코드 폴더 선택");
        if let Some(p) = self.recent.first().and_then(|r| r.parent()) {
            d = d.set_directory(p);
        }
        if let Some(p) = d.pick_folder() {
            self.open(ctx, p);
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if ui.button("폴더 열기").on_hover_text("⌘O").clicked() {
                self.pick_folder(&ctx);
            }
            if !self.recent.is_empty() {
                let mut pick = None;
                ui.menu_button("최근", |ui| {
                    for r in &self.recent {
                        if ui.button(r.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()).on_hover_text(r.display().to_string()).clicked() {
                            pick = Some(r.clone());
                            ui.close();
                        }
                    }
                });
                if let Some(p) = pick {
                    self.open(&ctx, p);
                }
            }
            if self.loaded.is_none() {
                if ui.button("설정").on_hover_text("⌘,").clicked() {
                    self.set_open = !self.set_open;
                }
            }
            let Some(l) = &mut self.loaded else { return };
            let can = l.can_travel();
            for (on, t, tip, back) in [(can.0, "◀", "이전 위치  ⌘[", true), (can.1, "▶", "다음 위치  ⌘]", false)] {
                if ui.add_enabled(on, egui::Button::new(t)).on_hover_text(tip).clicked() {
                    l.travel(&ctx, back);
                }
            }
            let mut reload = None;
            let mut watch = None;
            if ui.add_enabled(self.job.is_none(), egui::Button::new("다시 분석")).on_hover_text("⌘R").clicked() {
                reload = Some(l.p.root.clone());
            }
            let mut on = self.set.live;
            let tip = match self.synced {
                Some((t, ms)) => format!("파일이 저장되면 바뀐 것만 다시 분석합니다. 폴더에는 아무것도 쓰지 않습니다.\n마지막 반영: {}, {ms}ms", ago(t)),
                None => "파일이 저장되면 바뀐 것만 다시 분석합니다. 폴더에는 아무것도 쓰지 않습니다.".into(),
            };
            let dot = if on { RichText::new("● 실시간").color(palette(ui).fresh) } else { RichText::new("○ 실시간") };
            if ui.toggle_value(&mut on, dot).on_hover_text(tip).changed() {
                watch = Some(on);
            }
            ui.separator();
            let mut again = false;
            for (m, t, h) in [
                (Mode::Folder, "폴더별", "폴더 구조대로 묶어서 배치"),
                (Mode::Layered, "의존 순서", "쓰는 파일은 왼쪽, 쓰이는 파일은 오른쪽. 순환은 한 층에 모입니다."),
            ] {
                again |= ui.selectable_value(&mut l.mode, m, t).on_hover_text(h).clicked();
            }
            ui.separator();
            ui.label("선");
            for (m, t) in [(EdgeMode::All, "전체"), (EdgeMode::Cycle, "순환만"), (EdgeMode::None, "없음")] {
                ui.selectable_value(&mut l.edges, m, t);
            }
            ui.separator();
            ui.menu_button("표시할 파일", |ui| {
                ui.set_min_width(150.0);
                for k in FileKind::ALL {
                    let n = l.kind_count[k as usize];
                    if n > 0 {
                        let mut on = !l.hidden[k as usize];
                        if ui.checkbox(&mut on, format!("{} ({n})", k.label())).changed() {
                            l.hidden[k as usize] = !on;
                            again = true;
                        }
                    }
                }
            });
            if ui.button("전체 보기").on_hover_text("⌘0").clicked() {
                l.need_fit = true;
                l.fly = None;
            }
            if l.focus.is_some() {
                if ui.toggle_value(&mut l.isolate, "강조한 것만").on_hover_text("나머지를 숨기고 다시 배치합니다").changed() {
                    again = true;
                }
                if l.src == Focus::Sel && matches!(l.sel, Sel::File(_)) {
                    let r = ui.add(egui::Slider::new(&mut l.hops, 1..=5).text("단계")).on_hover_text("몇 단계 떨어진 이웃까지 강조할지");
                    if r.changed() {
                        l.refocus();
                    }
                }
                if ui.button("강조 해제").on_hover_text("Esc").clicked() {
                    l.clear_focus();
                }
            }
            if again {
                l.relayout();
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button("PNG").on_hover_text("지금 화면을 그림으로 저장").clicked() {
                    if let Some(p) = (!cfg!(test)).then(|| rfd::FileDialog::new().set_file_name("codemap.png").save_file()).flatten() {
                        self.save_png(&ctx, p, false);
                    }
                }
                if ui.button("설정").on_hover_text("⌘,").clicked() {
                    self.set_open = !self.set_open;
                }
            });
            if let Some(r) = reload {
                self.open(&ctx, r);
            }
            if let Some(on) = watch {
                self.set.live = on;
                for l in [&self.live, &self.job].into_iter().flatten() {
                    l.watch(on);
                }
                self.save_settings();
            }
        });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        let mut goal = self.set.goal;
        ui.horizontal(|ui| {
            ui.label(RichText::new("목표").weak());
            for (g, t) in [
                (Goal::Safe, "버그와 보안 문제가 적은 소프트웨어"),
                (Goal::Fast, "계산 성능이 중요한 소프트웨어"),
                (Goal::Maintain, "오래 고쳐 쓸 소프트웨어"),
            ] {
                ui.selectable_value(&mut goal, g, g.label()).on_hover_text(format!("{t}에 맞춰 진단 항목과 무게를 바꿉니다"));
            }
        });
        if goal != self.set.goal {
            self.set.goal = goal;
            if let Some(l) = &mut self.loaded {
                l.set_goal(goal);
            }
            let ctx = ui.ctx().clone();
            self.run_query(&ctx, false);
            self.save_settings();
        }
        ui.horizontal(|ui| {
            let l = self.loaded.as_ref();
            let n = l.map(|l| (0..l.p.issues.len()).filter(|&i| l.sev(i) >= 2).count()).unwrap_or(0);
            ui.selectable_value(&mut self.tab, Tab::Issues, format!("진단 {n}")).on_hover_text("주의 이상의 진단 수");
            let n = l.map(|l| l.changes.added.iter().chain(&l.changes.modified).filter(|&&f| !l.is_off(f)).count() + l.changes.removed.len()).unwrap_or(0);
            let t = RichText::new(format!("변경 {n}"));
            let t = if n > 0 { t.color(palette(ui).fresh) } else { t };
            ui.selectable_value(&mut self.tab, Tab::Changes, t).on_hover_text("기준점 이후 바뀐 파일 수");
            ui.selectable_value(&mut self.tab, Tab::Query, "검색·쿼리");
            let n = l.map(|l| (0..l.p.files.len()).filter(|&f| l.is_off(f as u32)).map(|f| l.p.files[f].bundle.max(1)).sum::<u32>()).unwrap_or(0);
            let t = if n > 0 { format!("폴더 -{n}") } else { "폴더".into() };
            ui.selectable_value(&mut self.tab, Tab::Folders, t).on_hover_text(format!("폴더를 골라 숨깁니다. 지금 숨긴 파일 {n}개"));
        });
        ui.separator();
        match self.tab {
            Tab::Issues => self.issues_tab(ui),
            Tab::Changes => self.changes_tab(ui),
            Tab::Query => self.query_tab(ui),
            Tab::Folders => self.folders_tab(ui),
        }
    }

    fn issues_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(l) = &mut self.loaded else { return };
        let st = &l.p.stats;
        if st.truncated {
            ui.colored_label(ui.visuals().warn_fg_color, "파일이 너무 많아 일부만 읽었습니다. 더 좁은 폴더를 열어 주세요.");
        }
        let mut act = Pick::default();
        let goal = l.p.goal;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            shape_table(ui, &l.p, None);
            let mut line = format!("파일 {}개 · 코드 {}개 · 요소 {}개", st.scanned, st.code_files, l.p.symbols.len());
            if st.parse_errors > 0 {
                line += &format!("\n문법을 일부 못 읽은 파일 {}개", st.parse_errors);
            }
            if st.partial > 0 {
                line += &format!("\n너무 커서 일부 검사를 건너뛴 파일 {}개", st.partial);
            }
            if st.unread > 0 {
                line += &format!("\n열지 못한 파일 {}개", st.unread);
            }
            if st.skipped_large > 0 {
                line += &format!("\n2MB 가 넘어 구조를 읽지 않은 파일 {}개", st.skipped_large);
            }
            ui.label(RichText::new(line).small().weak());
            if !l.plan.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("먼저 볼 것").strong()).on_hover_text("단계가 높고 영향받는 파일이 많은 진단");
                for &i in &l.plan {
                    issue_row(ui, l, i, true, &mut act);
                }
            }
            let mut group = "";
            for k in IssueKind::ALL.iter().filter(|k| k.shown(goal)) {
                if k.group() != group {
                    group = k.group();
                    ui.add_space(8.0);
                    ui.label(RichText::new(group).strong());
                }
                let mut list: Vec<usize> = (0..l.p.issues.len()).filter(|&i| l.p.issues[i].kind == *k && l.sev(i) > 0).collect();
                if list.is_empty() {
                    ui.label(RichText::new(format!("    {} 없음", k.label())).weak()).on_hover_text(k.rule().when);
                    continue;
                }
                list.sort_by_key(|&i| std::cmp::Reverse(l.sev(i)));
                let top = l.sev(list[0]);
                let more = if list.len() >= diagnose::MAX_PER_KIND { "+" } else { "" };
                let head = RichText::new(format!("{}  {}{more}", k.label(), list.len()));
                let head = if top >= 2 { head.color(sev_color(ui, top)) } else { head };
                let r = egui::CollapsingHeader::new(head).id_salt(k).show(ui, |ui| {
                    for i in list {
                        issue_row(ui, l, i, false, &mut act);
                    }
                });
                r.header_response.on_hover_text(k.rule().when);
            }
        });
        self.follow_pick(&ctx, act);
    }

    fn follow_pick(&mut self, ctx: &egui::Context, act: Pick) {
        let Some(l) = &mut self.loaded else { return };
        if act.issue.is_some() || act.jump.is_some() {
            l.leave();
            ctx.request_repaint();
        }
        if let Some(i) = act.issue {
            if l.src == Focus::Issue(i) {
                l.clear_focus();
            } else {
                l.sel = Sel::None;
                l.src = Focus::Issue(i);
                l.refocus();
                l.aim = Some(Aim::Focus);
            }
        }
        if let Some(s) = act.jump {
            // 진단을 보는 중이면 그 강조를 둔 채로 옮겨 간다.
            if matches!(l.src, Focus::Issue(_) | Focus::Changed) {
                l.sel = s;
            } else {
                l.select(s);
            }
            l.aim = Some(Aim::Sel(s));
        }
    }

    fn changes_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(l) = &mut self.loaded else { return };
        let mut act = Pick::default();
        let (mut rebase, mut show) = (false, false);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("기준점: {}", ago(l.base.at))).weak());
            rebase = ui.button("지금을 기준점으로").on_hover_text("지금 구조를 기억하고 여기서부터 바뀐 것을 보입니다").clicked();
            if l.changes.file.iter().any(|c| *c) {
                show = ui.selectable_label(l.src == Focus::Changed, "강조").on_hover_text("바뀐 파일을 그래프에서 강조").clicked();
            }
        });
        let c = &l.changes;
        let goal = l.p.goal as usize;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if c.is_empty() {
                ui.add_space(8.0);
                let t = if self.set.live { "기준점 이후 바뀐 것이 없습니다. 파일이 저장되면 여기에 나타납니다." } else { "실시간 갱신이 꺼져 있습니다. 위의 실시간을 켜면 저장할 때마다 반영합니다." };
                ui.label(RichText::new(t).weak());
                return;
            }
            shape_table(ui, &l.p, Some(&l.base.shape));
            let worse: Vec<usize> = c.moved.iter().filter(|(i, old)| !l.mute[*i] && l.p.issues[*i].sev[goal] > old[goal]).map(|x| x.0).collect();
            let better: Vec<usize> = c.moved.iter().filter(|(i, old)| !l.mute[*i] && l.p.issues[*i].sev[goal] < old[goal]).map(|x| x.0).collect();
            let mut fresh: Vec<usize> = c.fresh.iter().copied().filter(|&i| l.sev(i) > 0).collect();
            fresh.sort_by_key(|&i| std::cmp::Reverse(l.p.issues[i].sev[goal]));
            for (title, v) in [("새로 생긴 진단", fresh), ("심해진 진단", worse), ("가벼워진 진단", better)] {
                if v.is_empty() {
                    continue;
                }
                egui::CollapsingHeader::new(RichText::new(format!("{title}  {}", v.len())).strong()).id_salt(title).default_open(true).show(ui, |ui| {
                    for i in v {
                        issue_row(ui, l, i, true, &mut act);
                    }
                });
            }
            let solved: Vec<_> = c.solved.iter().filter(|s| s.1[goal] > 0).collect();
            if !solved.is_empty() {
                egui::CollapsingHeader::new(RichText::new(format!("사라진 진단  {}", solved.len())).strong()).id_salt("solved").default_open(true).show(ui, |ui| {
                    for (k, _, t) in solved {
                        let t = format!("{}: {t}", k.label());
                        ui.add(egui::Label::new(RichText::new(&t).color(palette(ui).fresh)).truncate()).on_hover_text(t);
                    }
                });
            }
            let seen = |v: &[u32]| v.iter().copied().filter(|&f| !l.is_off(f)).collect::<Vec<_>>();
            let off = c.modified.len() + c.added.len() - seen(&c.modified).len() - seen(&c.added).len();
            if off > 0 {
                ui.label(RichText::new(format!("숨긴 파일도 {off}개 바뀌었습니다")).small().weak());
            }
            for (title, v) in [("고친 파일", seen(&c.modified)), ("새 파일", seen(&c.added))] {
                if v.is_empty() {
                    continue;
                }
                egui::CollapsingHeader::new(RichText::new(format!("{title}  {}", v.len())).strong()).id_salt(title).default_open(true).show(ui, |ui| {
                    for &f in v.iter().take(200) {
                        let n = &l.p.files[f as usize];
                        let on = l.sel == Sel::File(f);
                        if ui.add(egui::Button::selectable(on, n.label()).truncate()).on_hover_text(&*n.path).clicked() {
                            act.jump = Some(Sel::File(f));
                        }
                        if title == "고친 파일" {
                            ui.indent(f, |ui| {
                                for s in n.syms().map(|s| s as u32).filter(|s| c.syms.contains(s)).take(20) {
                                    if ui.add(egui::Button::new(RichText::new(l.p.sym_label(s)).small()).frame(false).truncate()).clicked() {
                                        act.jump = Some(Sel::Sym(s));
                                    }
                                }
                            });
                        }
                    }
                    if v.len() > 200 {
                        ui.label(RichText::new(format!("외 {}개", v.len() - 200)).weak());
                    }
                });
            }
            if !c.removed.is_empty() {
                egui::CollapsingHeader::new(RichText::new(format!("지운 파일  {}", c.removed.len())).strong()).id_salt("removed").show(ui, |ui| {
                    for r in c.removed.iter().take(200) {
                        ui.label(RichText::new(&**r).small().weak());
                    }
                });
            }
        });
        if rebase {
            l.rebase();
        }
        if show {
            if l.src == Focus::Changed {
                l.clear_focus();
            } else {
                l.sel = Sel::None;
                l.src = Focus::Changed;
                l.refocus();
                l.aim = Some(Aim::Focus);
            }
        }
        self.follow_pick(&ctx, act);
    }

    fn query_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let r = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("이름 또는 in>5 is:cycle …").desired_width(f32::INFINITY));
        if std::mem::take(&mut self.focus_search) {
            r.request_focus();
        }
        if r.changed() {
            self.run_query(&ctx, false);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.run_query(&ctx, true);
        }
        let mut run = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (name, q, help) in query::PRESETS {
                if ui.selectable_label(self.query == *q, RichText::new(*name).small()).on_hover_text(format!("{help}\n{q}")).clicked() {
                    run = Some(q.to_string());
                }
            }
        });
        if let Some(q) = run {
            self.query = q;
            self.run_query(&ctx, true);
        }
        egui::CollapsingHeader::new(RichText::new("쿼리 문법").small()).show(ui, |ui| {
            ui.label(RichText::new(query::HELP).monospace().size(10.5));
        });
        if !self.query_err.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.query_err);
        }
        let mut all = false;
        let off = self.query_off;
        let Some(l) = &mut self.loaded else { return };
        if self.query.trim().is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("결과 {}개", l.results.len())).strong());
            if !l.results.is_empty() {
                all = ui.button("그래프에서 강조").on_hover_text("Enter").clicked();
            }
            if off > 0 {
                ui.label(RichText::new(format!("숨긴 {off}개 제외")).small().weak());
            }
        });
        let mut hit = None;
        let h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, l.results.len(), |ui, range| {
            for i in range {
                let it = l.results[i];
                let on = l.sel == Sel::from(it);
                let t = l.item_label(it);
                if ui.add(egui::Button::selectable(on, t).truncate()).on_hover_text(l.describe(it.into())).clicked() {
                    hit = Some(it);
                }
            }
        });
        if let Some(it) = hit {
            l.leave();
            if l.src == Focus::Query {
                l.sel = it.into();
            } else {
                l.select(it.into());
            }
            l.aim = Some(Aim::Sel(it.into()));
        }
        if all {
            self.run_query(&ctx, true);
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut pick = None;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.28);
            ui.label(RichText::new("CodeMap").size(26.0).strong());
            ui.label("C, C++, Rust, Python, TypeScript, Java, Kotlin 프로젝트의 의존 구조를 그립니다.");
            ui.add_space(14.0);
            if ui.button(RichText::new("폴더 열기").size(15.0)).clicked() {
                self.pick_folder(&ctx);
            }
            ui.label(RichText::new("폴더를 창에 끌어 놓아도 됩니다").small().weak());
            if !self.recent.is_empty() {
                ui.add_space(18.0);
                ui.label(RichText::new("최근에 연 폴더").weak());
                for r in &self.recent {
                    if ui.link(r.display().to_string()).clicked() {
                        pick = Some(r.clone());
                    }
                }
            }
        });
        if let Some(p) = pick {
            self.open(&ctx, p);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_shortcut(&OPEN)) {
            self.pick_folder(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&RELOAD)) && self.job.is_none() {
            if let Some(r) = self.loaded.as_ref().map(|l| l.p.root.clone()) {
                self.open(ctx, r);
            }
        }
        if ctx.input_mut(|i| i.consume_shortcut(&FIND)) {
            self.tab = Tab::Query;
            self.focus_search = true;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&PREFS)) {
            self.set_open = !self.set_open;
        }
        let fit = ctx.input_mut(|i| i.consume_shortcut(&FIT));
        let mouse = |b| ctx.input(|i| i.pointer.button_clicked(b));
        let back = ctx.input_mut(|i| i.consume_shortcut(&BACK)) || mouse(egui::PointerButton::Extra1);
        let ahead = ctx.input_mut(|i| i.consume_shortcut(&AHEAD)) || mouse(egui::PointerButton::Extra2);
        let typing = ctx.text_edit_focused();
        let key = |m: Modifiers, k: Key| !typing && ctx.input(|i| i.modifiers.matches_exact(m) && i.key_pressed(k));
        let mut esc = key(Modifiers::NONE, Key::Escape);
        if esc && std::mem::take(&mut self.set_open) {
            esc = false;
        }
        if !self.set_open {
            if key(Modifiers::NONE, Key::C) {
                if let Some(m) = self.code_mode() {
                    *m = if *m == CodeMode::Off { CodeMode::Part } else { CodeMode::Off };
                    self.save_settings();
                }
            }
            let (one, dir) = (key(Modifiers::NONE, Key::H), key(Modifiers::SHIFT, Key::H));
            if let Some((l, f)) = self.loaded.as_ref().filter(|_| one || dir).and_then(|l| Some((l, l.file_of(l.sel)?))) {
                let n = &l.p.files[f as usize];
                let path = if one { n.path.to_string() } else { l.p.dirs[n.dir as usize].path.to_string() };
                self.hide_path(ctx, &path);
            }
            if let Some(l) = self.loaded.as_mut().filter(|l| l.focus.is_some()) {
                if key(Modifiers::NONE, Key::F) {
                    l.aim = Some(if l.sel == Sel::None { Aim::Focus } else { Aim::Sel(l.sel) });
                }
                if key(Modifiers::NONE, Key::I) {
                    l.isolate = !l.isolate;
                    l.relayout();
                }
            }
        }
        if let Some(l) = &mut self.loaded {
            if fit {
                l.need_fit = true;
                l.fly = None;
            }
            if esc && l.src != Focus::None {
                l.leave();
                l.clear_focus();
            }
            if back != ahead {
                l.travel(ctx, back);
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(p) = dropped {
            let dir = if p.is_dir() { Some(p) } else { p.parent().map(Path::to_path_buf) };
            if let Some(d) = dir {
                self.open(ctx, d);
            }
        }
    }
}

impl Loaded {
    pub fn sym_line(&self, s: u32) -> u32 {
        if s == NONE { 1 } else { self.p.symbols[s as usize].line }
    }
}

/// 목록에서 누른 것
#[derive(Default)]
struct Pick {
    issue: Option<usize>,
    jump: Option<Sel>,
}

fn ago(t: Instant) -> String {
    match t.elapsed().as_secs() {
        0..5 => "방금".into(),
        s @ 5..60 => format!("{s}초 전"),
        s @ 60..3600 => format!("{}분 전", s / 60),
        s => format!("{}시간 전", s / 3600),
    }
}

/// 구조 지표. base 를 주면 기준점과 견준다.
fn shape_table(ui: &mut egui::Ui, p: &Project, base: Option<&Shape>) {
    let s = &p.shape;
    if s.code == 0 {
        return;
    }
    let pct = |v: f32| format!("{:.1}%", v * 100.0);
    let cover = |s: &Shape| s.tested.map(|t| t as f32 / s.code.max(1) as f32);
    // (이름, 지금, 기준점, 커지면 나쁜가, 글, 설명)
    let rows = [
        ("변경 전파", s.propagation, base.map(|b| b.propagation), true, pct(s.propagation), "파일 하나를 고칠 때 직접 또는 건너서 영향이 닿을 수 있는 코드 파일의 평균 비율"),
        ("가장 큰 순환", s.core as f32, base.map(|b| b.core as f32), true, if s.core == 0 { "없음".into() } else { format!("파일 {}개", s.core) }, "서로 물려 있어 따로 떼어 이해하거나 시험할 수 없는 파일 묶음"),
        ("의존 깊이", s.depth as f32, base.map(|b| b.depth as f32), true, format!("{}단계", s.depth), "의존을 따라 내려가는 가장 긴 길. 순환 묶음은 한 단계로 셉니다."),
        ("테스트가 닿는 파일", cover(s).unwrap_or(0.0), base.and_then(cover), false, cover(s).map_or("테스트 없음".into(), pct), "테스트에서 호출이나 참조로 이어지는 코드 파일의 비율. 줄 단위 커버리지가 아닙니다."),
    ];
    egui::Grid::new("shape").num_columns(2).spacing(vec2(14.0, 2.0)).show(ui, |ui| {
        for (name, now, old, bad_up, text, tip) in rows {
            ui.label(RichText::new(name).small().weak()).on_hover_text(tip);
            let old = old.filter(|o| (o - now).abs() > 0.0005);
            let text = match old {
                Some(o) if now < 1.0 && o <= 1.0 => format!("{text}  (기준점 {})", pct(o)),
                Some(o) => format!("{text}  (기준점 {o})"),
                None => text,
            };
            let t = RichText::new(text).small();
            let t = match old {
                Some(o) if (now > o) == bad_up => t.color(palette(ui).cycle),
                Some(_) => t.color(palette(ui).fresh),
                None => t,
            };
            ui.label(t).on_hover_text(tip);
            ui.end_row();
        }
    });
}

/// 진단 한 줄. 고른 것이면 이유와 고치는 방향까지 펼친다.
fn issue_row(ui: &mut egui::Ui, l: &Loaded, i: usize, named: bool, act: &mut Pick) {
    let it = &l.p.issues[i];
    let on = l.src == Focus::Issue(i);
    let title = if named { format!("{}: {}", it.kind.label(), it.title) } else { it.title.clone() };
    let color = if on { ui.visuals().strong_text_color() } else { sev_color(ui, l.sev(i)) };
    if ui.add(egui::Button::selectable(on, RichText::new(&title).color(color)).truncate()).on_hover_text(&title).clicked() {
        act.issue = Some(i);
    }
    if !on {
        return;
    }
    let r = it.kind.rule();
    ui.push_id((i, named), |ui| ui.indent("more", |ui| {
        ui.label(RichText::new(&it.detail).small());
        for (h, t) in [("왜 문제인가", r.why), ("고치는 방향", r.fix), ("경고 기준", r.when)] {
            ui.label(RichText::new(h).small().strong());
            ui.label(RichText::new(t).small());
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("근거").small().strong());
            for (name, url) in r.sources {
                if url.is_empty() {
                    ui.label(RichText::new(*name).small().weak());
                } else if ui.link(RichText::new(*name).small()).on_hover_text(*url).clicked() {
                    open_url(url);
                }
            }
        });
        let items: Vec<Sel> = if it.syms.is_empty() {
            it.files.iter().map(|&f| Sel::File(f)).collect()
        } else {
            it.syms.iter().map(|&s| Sel::Sym(s)).collect()
        };
        for &s in items.iter().take(40) {
            let t = match s {
                Sel::Sym(y) => format!("{}  {}:{}", l.p.sym_label(y), l.p.files[l.p.symbols[y as usize].file as usize].label(), l.p.symbols[y as usize].line),
                _ => l.p.files[l.file_of(s).unwrap() as usize].label().to_string(),
            };
            if ui.add(egui::Button::new(RichText::new(t).small()).frame(false).truncate()).clicked() {
                act.jump = Some(s);
            }
        }
        if items.len() > 40 {
            ui.label(RichText::new(format!("외 {}개", items.len() - 40)).small().weak());
        }
    }));
}

pub fn palette(ui: &egui::Ui) -> &'static theme::Palette {
    if ui.visuals().dark_mode { &theme::DARK } else { &theme::LIGHT }
}

pub fn sev_color(ui: &egui::Ui, s: u8) -> egui::Color32 {
    let pal = palette(ui);
    match s {
        3 => pal.cycle,
        2 => pal.outgoing,
        _ => ui.visuals().text_color(),
    }
}

impl App {
    /// 창 가장자리를 끄는 동안에는 포인터가 화면 안팎을 오가므로, 그때마다 안내가 바뀌지 않게 앞의 자리를 지킨다.
    fn track_zone(&mut self, ctx: &egui::Context, start: bool) {
        let window = ctx.content_rect();
        if start {
            self.resizing = std::mem::replace(&mut self.window, window) != window;
        }
        let Some(at) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        if self.resizing || !window.shrink(8.0).contains(at) {
            return;
        }
        self.zone = if self.code_rect.contains(at) {
            Zone::Code
        } else if self.canvas_rect.contains(at) {
            Zone::Canvas
        } else {
            Zone::Other
        };
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.thumbs.tick(&ctx);
        self.shortcuts(&ctx);

        Panel::top("top").show(ui, |ui| {
            ui.add_space(3.0);
            self.top_bar(ui);
            ui.add_space(3.0);
        });
        self.track_zone(&ctx, true);
        let hints = self.set.hints.then(|| self.hint_bar(ui));
        if self.loaded.is_some() {
            Panel::left("left").default_size(320.0).size_range(240.0..=560.0).show(ui, |ui| self.left_panel(ui));
            self.right_side(ui);
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if self.loaded.is_some() {
                self.canvas(ui);
            } else if self.job.is_none() {
                self.welcome(ui);
            }
            let r = ui.max_rect();
            if let Some(j) = &self.job {
                let (d, t) = (j.progress.done.load(Ordering::Relaxed), j.progress.total.load(Ordering::Relaxed));
                let name = j.root.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
                let msg = if t == 0 {
                    format!("{name}: 파일 찾는 중")
                } else if d < t {
                    format!("{name}: 코드 읽는 중 {d}/{t}")
                } else {
                    format!("{name}: 관계 잇는 중")
                };
                let at = Rect::from_center_size(r.center(), vec2(320.0, 44.0));
                ui.painter().rect_filled(at, 8.0, ui.visuals().window_fill);
                ui.painter().text(at.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(14.0), ui.visuals().strong_text_color());
            }
            if let Some(e) = &self.error {
                ui.painter().text(r.center_top() + vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, e, egui::FontId::proportional(14.0), ui.visuals().error_fg_color);
            }
        });

        self.settings_window(&ctx);
        self.track_zone(&ctx, false);
        // 이번 프레임에 고른 것에 맞춰 안내가 달라지면 한 번 더 그린다.
        if hints.is_some_and(|h| h != self.hints(&ctx)) {
            ctx.request_repaint();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.draw(ui);
        // 화면을 파일로 저장하고 끝내는 확인용 실행
        if self.boot.shot.is_some() && self.job.is_none() && self.updates >= self.boot.after {
            self.settle += 1;
            if self.settle == 30 {
                println!("프레임 {:.1}ms", frame.info().cpu_usage.unwrap_or(0.0) * 1000.0);
                if let Some(p) = self.boot.shot.clone() {
                    self.save_png(&ctx, p, true);
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, PointerButton, RawInput, Shape as Drawn, pos2};

    #[test]
    fn double_click_never_runs_a_file() {
        for f in ["run.command", "x.terminal", "a.sh", "tool", "Makefile", "x.html", "x.svg", "a.webloc", "x.inetloc", "b.workflow", "a.py", "x.jar", "a.png.command"] {
            assert_eq!(open_as(f, false), How::Text, "{f}");
            assert_eq!(open_as(f, true), How::Show, "{f}");
        }
        for f in ["a.dmg", "a.pkg", "a.jar", "Tool"] {
            assert_eq!(open_as(f, true), How::Show, "{f}");
        }
        assert_eq!(open_as("A.PNG", true), How::View);
        assert_eq!(open_as("a.pdf", true), How::View);
    }

    struct Bench {
        ctx: egui::Context,
        app: App,
        dir: PathBuf,
        time: f64,
        mods: Modifiers,
        size: Vec2,
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const FILES: &[(&str, &str)] = &[
        ("a.py", "import b\nimport torch\ndef step(x):\n    return b.g(x).item()\ndef main(d):\n    for e in range(99):\n        for x in d:\n            step(x)\n"),
        ("b.py", "import a\ndef g(x):\n    return a.step(x)\ndef other():\n    pass\n"),
        ("c.py", "def alone():\n\n\n    pass\n\n    return 77\n"),
    ];

    fn bench(name: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("codemap-ui-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (p, t) in FILES {
            std::fs::write(dir.join(p), t).unwrap();
        }
        let ctx = egui::Context::default();
        // shot 이 있으면 설정을 파일에 남기지 않는다.
        let boot = Boot { goal: Some(Goal::Maintain), shot: Some("unused".into()), ..Default::default() };
        let mut app = App::new(&ctx, boot);
        app.loaded = Some(Loaded::new(crate::analyze::run(&dir, &Default::default()).unwrap(), Hide::default()));
        Bench { ctx, app, dir, time: 0.0, mods: Modifiers::NONE, size: vec2(1200.0, 1600.0) }
    }

    impl Bench {
        fn frame(&mut self, mut events: Vec<Event>) -> Vec<(String, Rect)> {
            events.insert(0, Event::ModifiersChanged(self.mods));
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let out = self.ctx.run_ui(input, |ui| app.draw(ui));
            let mut found = vec![];
            fn walk(s: &Drawn, out: &mut Vec<(String, Rect)>) {
                match s {
                    Drawn::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    Drawn::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut found));
            found
        }

        #[track_caller]
        fn click(&mut self, text: &str) {
            // 접힌 목록이 펼쳐지는 동안 자리가 움직이므로 잠깐 기다린다.
            for _ in 0..5 {
                self.frame(vec![]);
            }
            let all = self.frame(vec![]);
            let Some((_, r)) = all.iter().find(|t| t.0 == text).or_else(|| all.iter().find(|t| t.0.starts_with(text) && t.1.left() < 420.0)) else {
                panic!("'{text}' 이 화면에 없음: {:?}", all.iter().map(|t| &t.0).collect::<Vec<_>>());
            };
            self.click_at(pos2(r.left() + 4.0, r.center().y));
        }

        fn click_at(&mut self, at: Pos2) {
            let modifiers = self.mods;
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.rest();
        }

        /// 움직임이 끝날 때까지
        fn rest(&mut self) {
            for _ in 0..6 {
                self.frame(vec![]);
            }
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.mods = modifiers;
            self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
            self.mods = Modifiers::NONE;
            self.rest();
        }

        fn l(&self) -> &Loaded {
            self.app.loaded.as_ref().unwrap()
        }

        fn sym(&self, name: &str) -> u32 {
            (0..self.l().p.symbols.len() as u32).find(|&s| self.l().p.sym_label(s) == name).unwrap()
        }

        /// 그래프에서 심볼이 그려진 자리
        fn row(&self, name: &str) -> Pos2 {
            let l = self.l();
            let p = l.layout.row_rect(&l.p, self.sym(name)).left_center() + vec2(40.0, 0.0);
            self.app.canvas_rect.center() + (p - l.cam.center) * l.cam.zoom
        }

        fn has(&mut self, text: &str) -> bool {
            self.frame(vec![]).iter().any(|t| t.0.contains(text))
        }
    }

    /// 어떤 폴더든 두 배치 모두로 그려 본다: CODEMAP_DIR=<폴더> cargo test -- --ignored draws_any
    #[test]
    #[ignore]
    fn draws_any_folder() {
        let dir = std::env::var("CODEMAP_DIR").expect("CODEMAP_DIR");
        let mut b = bench("any");
        let t = Instant::now();
        let p = crate::analyze::run(Path::new(&dir), &Default::default()).unwrap();
        let read = t.elapsed();
        let ctx = b.ctx.clone();
        b.app.opened(&ctx, p);
        b.rest();
        b.key(Key::L, Modifiers::NONE);
        b.click_at(pos2(700.0, 700.0));
        for i in 0..20 {
            let l = b.app.loaded.as_mut().unwrap();
            l.select(Sel::File((i * 97 % l.p.files.len()) as u32));
            b.frame(vec![]);
        }
        println!("{dir}: 읽기 {read:?}, 모두 {:?}", t.elapsed());
    }

    /// 아무 데나 누르고 치고 끌고, 그 사이에 프로젝트가 바뀌어도 죽지 않아야 한다.
    #[test]
    fn random_use_does_not_crash() {
        // MONKEY=<횟수> 로 더 오래 돌려 볼 수 있다.
        let rounds: u64 = std::env::var("MONKEY").ok().and_then(|n| n.parse().ok()).unwrap_or(2);
        for seed in 0..rounds {
            let mut r = crate::tests::Rng(seed * 7919 + 1);
            let mut b = bench(&format!("monkey{seed}"));
            let ctx = b.ctx.clone();
            for step in 0..400 {
                b.time += 0.2;
                b.mods = [Modifiers::NONE, Modifiers::NONE, Modifiers::NONE, Modifiers::COMMAND, Modifiers::SHIFT][r.below(5)];
                let at = pos2(r.below(b.size.x as usize) as f32, r.below(b.size.y as usize) as f32);
                match r.below(12) {
                    0..=4 => b.click_at(at),
                    5 => {
                        let to = pos2(r.below(1200) as f32, r.below(800) as f32);
                        let m = b.mods;
                        let press = |p, pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: m };
                        b.frame(vec![Event::PointerMoved(at), press(at, true)]);
                        b.frame(vec![Event::PointerMoved(to)]);
                        b.frame(vec![press(to, false)]);
                    }
                    6 => {
                        let modifiers = b.mods;
                        let d = [1e9, -1e9, 50.0, -50.0, 0.0][r.below(5)];
                        b.frame(vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(d, d), phase: egui::TouchPhase::Move, modifiers, source: egui::MouseWheelSource::Unknown }]);
                    }
                    7 => {
                        b.frame(vec![Event::PointerMoved(at), Event::Zoom([0.0, 1e-6, 0.5, 3.0, 1e6][r.below(5)])]);
                    }
                    8 => {
                        let k = [Key::Escape, Key::Enter, Key::F, Key::L, Key::Num0, Key::OpenBracket, Key::CloseBracket, Key::Comma, Key::ArrowDown, Key::Tab, Key::Backspace, Key::R, Key::S, Key::Space, Key::H][r.below(15)];
                        let m = b.mods;
                        b.key(k, m);
                    }
                    9 => {
                        b.frame(vec![Event::Text(["is:hub", "가", "in>", "-", "a or ", "**/", "[", "\u{0}"][r.below(8)].into())]);
                    }
                    10 => {
                        b.size = [vec2(1200.0, 1600.0), vec2(300.0, 200.0), vec2(1.0, 1.0), vec2(3000.0, 700.0)][r.below(4)];
                        b.frame(vec![]);
                    }
                    _ => {
                        let f = b.dir.join(["a.py", "b.py", "c.py", "n/d.py"][r.below(4)]);
                        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                        if r.below(3) == 0 {
                            let _ = std::fs::remove_file(&f);
                        } else {
                            std::fs::write(&f, format!("import b\ndef f{step}(x):\n    return b.g(x)\n").repeat(r.below(4))).unwrap();
                        }
                        // 반만 알린다. 나머지 반은 화면이 디스크보다 뒤처진 상태다.
                        if r.below(2) == 0 {
                            let p = crate::analyze::run(&b.dir, &Default::default()).unwrap();
                            if b.app.loaded.is_some() {
                                b.app.updated(&ctx, p);
                            } else {
                                b.app.opened(&ctx, p);
                            }
                        }
                    }
                }
                b.mods = Modifiers::NONE;
                if let Some(l) = &b.app.loaded {
                    assert!(l.cam.zoom.is_finite() && l.cam.zoom > 0.0 && l.cam.center.x.is_finite(), "{seed} {step} {:?}", l.cam.zoom);
                }
            }
        }
    }

    #[test]
    fn goal_buttons_switch_findings() {
        let mut b = bench("goal");
        assert!(!b.has("반복 안쪽의 비싼 작업"));
        b.click("고성능 컴퓨팅");
        assert_eq!(b.app.set.goal, Goal::Fast);
        assert!(b.has("반복 안쪽의 비싼 작업"));
        b.click("반복 안쪽의 비싼 작업: step");
        assert!(matches!(b.app.loaded.as_ref().unwrap().src, Focus::Issue(_)));
        assert!(b.has("고치는 방향") && b.has("PyTorch"));
        // 이 목표에서 안 보이는 진단을 강조한 채로 남기지 않는다.
        b.click("안정성·보안");
        assert!(b.app.loaded.as_ref().unwrap().focus.is_none());
        assert!(b.has("외부 입력이 위험한 호출에 닿음"));
    }

    #[test]
    fn update_keeps_the_view() {
        let mut b = bench("keep");
        b.frame(vec![]);
        let ctx = b.ctx.clone();
        let find = |l: &Loaded, n: &str| (0..l.p.symbols.len() as u32).find(|&s| l.p.sym_label(s) == n).unwrap();
        let l = b.app.loaded.as_mut().unwrap();
        let s = find(l, "g");
        l.select(Sel::Sym(s));
        let cam = Camera { center: pos2(123.0, 45.0), zoom: 0.7 };
        l.cam = cam;
        let place = |l: &Loaded, n: &str| l.layout.nodes[l.p.files.iter().position(|f| &*f.path == n).unwrap()].min;
        let old = place(l, "c.py");
        // 앞에 파일이 끼어들어 번호가 모두 밀린다.
        std::fs::write(b.dir.join("a0.py"), "def new():\n    pass\n").unwrap();
        std::fs::write(b.dir.join("b.py"), "import a\ndef before():\n    pass\ndef g(x):\n    return a.step(x)\n").unwrap();
        let p = crate::analyze::run(&b.dir, &Default::default()).unwrap();
        b.app.updated(&ctx, p);
        let l = b.app.loaded.as_ref().unwrap();
        assert!(l.sel == Sel::Sym(find(l, "g")));
        assert_eq!((l.cam.center, l.cam.zoom), (cam.center, cam.zoom));
        assert_eq!(place(l, "c.py"), old);
        assert_eq!(l.changes.syms.iter().map(|&s| l.p.sym_label(s)).collect::<std::collections::HashSet<_>>(), ["new", "before"].map(String::from).into_iter().collect());
        // 보던 진단도 따라간다.
        let i = l.p.issues.iter().position(|i| i.kind == IssueKind::FileCycle).unwrap();
        let l = b.app.loaded.as_mut().unwrap();
        l.sel = Sel::None;
        l.src = Focus::Issue(i);
        l.refocus();
        std::fs::remove_file(b.dir.join("a0.py")).unwrap();
        let p = crate::analyze::run(&b.dir, &Default::default()).unwrap();
        b.app.updated(&ctx, p);
        let l = b.app.loaded.as_ref().unwrap();
        assert!(matches!(l.src, Focus::Issue(i) if l.p.issues[i].kind == IssueKind::FileCycle));
        b.click("변경 1");
        assert!(b.has("고친 파일"));
        b.click("지금을 기준점으로");
        assert!(b.has("변경 0") && b.has("바뀐 것이 없습니다"));
    }

    #[test]
    fn click_opens_code_and_tells_relations_apart() {
        let mut b = bench("code");
        b.rest();
        b.click_at(b.row("g"));
        let (g, step, other) = (b.sym("g"), b.sym("step"), b.sym("other"));
        assert!(b.l().sel == Sel::Sym(g));
        // step 은 g 를 부르고, g 도 step 을 부른다.
        assert_eq!(b.l().focus_syms.get(&step), Some(&Rel::Both));
        assert_eq!(b.l().focus_syms.get(&other), None);
        assert!(b.has("return a.step(x)") && !b.has("def other"));
        // 눌렀던 것은 코드 화면이 열린 뒤에도 보인다.
        assert!(b.app.canvas_rect.contains(b.row("g")));
        b.click("파일 전체");
        assert_eq!(b.app.set.sym_code, CodeMode::Whole);
        assert!(b.has("def other"));
        b.click_at(b.row("main"));
        assert_eq!(b.l().focus_syms.get(&b.sym("step")), Some(&Rel::Out));
        b.click_at(b.row("step"));
        assert_eq!(b.l().focus_syms.get(&b.sym("main")), Some(&Rel::In));
        b.key(Key::C, Modifiers::NONE);
        assert_eq!(b.app.set.sym_code, CodeMode::Off);
        assert!(b.l().sel != Sel::None && !b.has("def step"));
        b.key(Key::C, Modifiers::NONE);
        assert!(b.has("def step"));
    }

    #[test]
    fn code_lines_keep_an_even_pitch() {
        let mut b = bench("pitch");
        b.rest();
        b.click_at(b.row("alone"));
        let (area, all) = (b.app.code_rect, b.frame(vec![]));
        let y = |t: &str| all.iter().find(|x| x.0 == t && area.contains(x.1.center())).unwrap_or_else(|| panic!("{t}")).1.center().y;
        let step = y("2") - y("1");
        assert!(step > 10.0);
        for n in 2..=6 {
            assert!((y(&n.to_string()) - y("1") - step * (n - 1) as f32).abs() < 0.6, "{n}");
        }
        // 글도 자기 번호 옆에 있다.
        assert!((y("    return 77") - y("6")).abs() < 2.0);
    }

    #[test]
    fn warning_shows_only_the_lines_that_matter() {
        let mut b = bench("lines");
        b.click("파일 순환:");
        assert!(matches!(b.l().src, Focus::Issue(_)));
        assert!(b.has("import b") && b.has("import a"));
        let v = b.l().code.as_ref().unwrap();
        assert_eq!(v.parts.len(), 2);
        assert!(v.parts.iter().all(|p| !p.marks.is_empty()));
        // 코드 조각의 제목을 누르면 그래프가 그 파일로 간다.
        b.click("a.py");
        b.app.set.issue_code = CodeMode::Off;
        b.rest();
        assert!(b.app.code_rect == Rect::NOTHING);
    }

    #[test]
    fn command_click_follows_a_line_and_comes_back() {
        let mut b = bench("follow");
        b.rest();
        b.click_at(b.row("main"));
        let (main, step) = (b.sym("main"), b.sym("step"));
        // ⌘ 를 누르고 main 에서 나온 선을 찾는다.
        b.mods = Modifiers::COMMAND;
        let r = b.app.canvas_rect;
        let mut at = None;
        'find: for y in (0..r.height() as i32).step_by(6) {
            for x in (0..r.width() as i32).step_by(6) {
                let p = r.min + vec2(x as f32, y as f32);
                b.frame(vec![Event::PointerMoved(p)]);
                if b.l().link == Some((Sel::Sym(main), Sel::Sym(step))) {
                    at = Some(p);
                    break 'find;
                }
            }
        }
        let at = at.expect("선을 찾지 못함");
        assert!(b.app.hints(&b.ctx).first().unwrap().1.starts_with("step"));
        b.click_at(at);
        b.mods = Modifiers::NONE;
        assert!(b.l().sel == Sel::Sym(step));
        assert!(b.app.canvas_rect.contains(b.row("step")));
        b.key(Key::OpenBracket, Modifiers::COMMAND);
        assert!(b.l().sel == Sel::Sym(main));
        assert_eq!(b.l().can_travel(), (true, true));
        b.key(Key::CloseBracket, Modifiers::COMMAND);
        assert!(b.l().sel == Sel::Sym(step));
        // 갱신으로 번호가 밀려도 돌아갈 곳을 기억한다.
        std::fs::write(b.dir.join("a.py"), format!("def zero():\n    pass\n{}", FILES[0].1)).unwrap();
        let (ctx, p) = (b.ctx.clone(), crate::analyze::run(&b.dir, &Default::default()).unwrap());
        b.app.updated(&ctx, p);
        b.key(Key::OpenBracket, Modifiers::COMMAND);
        assert!(b.l().sel == Sel::Sym(b.sym("main")));
    }

    #[test]
    fn hints_hold_still_while_the_window_is_resized() {
        let mut b = bench("resize");
        b.rest();
        let strip = |b: &mut Bench, all: Vec<(String, Rect)>| {
            let bottom = b.size.y;
            all.into_iter().filter(|t| t.1.center().y > bottom - 24.0).map(|(t, r)| (t, r.left(), bottom - r.center().y)).collect::<Vec<_>>()
        };
        b.ctx.set_pixels_per_point(2.0);
        b.frame(vec![Event::PointerMoved(pos2(800.0, 500.0))]);
        for corner in [vec2(1.0, 0.5), vec2(1.0, 0.0), vec2(0.5, 1.0)] {
            // 창 가장자리를 잡고 조금씩 끈다. 포인터는 창보다 앞서거나 뒤처진다.
            let grab = |b: &Bench, slip: f32| Event::PointerMoved((b.size * corner + Vec2::splat(slip)).to_pos2());
            let e = grab(&b, -3.0);
            let first = b.frame(vec![e]);
            let first = strip(&mut b, first);
            assert!(first.len() > 6);
            for i in 0..60 {
                b.size += vec2(if corner.x == 1.0 { 1.5 } else { 0.0 }, if corner.y == 1.0 { 0.5 } else { 0.0 });
                let e = grab(&b, [-4.0, 2.0, -1.0, 5.0][i % 4]);
                let now = b.frame(vec![e]);
                let now = strip(&mut b, now);
                for (x, y) in first.iter().zip(&now) {
                    assert!(x.0 == y.0 && x.1 == y.1 && (x.2 - y.2).abs() < 0.01, "{corner:?} {i}: {x:?} → {y:?}");
                }
            }
            b.time += 1.0;
        }
    }

    #[test]
    fn hiding_folders_mutes_their_findings() {
        let mut b = bench("hide");
        std::fs::create_dir_all(b.dir.join("old")).unwrap();
        for f in ["x", "y"] {
            let o = if f == "x" { "y" } else { "x" };
            std::fs::write(b.dir.join(format!("old/{f}.py")), format!("from old import {o}\ndef f{f}():\n    return {o}.f{o}()\n")).unwrap();
        }
        let (ctx, p) = (b.ctx.clone(), crate::analyze::run(&b.dir, &Default::default()).unwrap());
        b.app.updated(&ctx, p);
        b.rest();
        let cycles = |b: &Bench| (0..b.l().p.issues.len()).filter(|&i| b.l().p.issues[i].kind == IssueKind::FileCycle && b.l().sev(i) > 0).count();
        assert_eq!(cycles(&b), 2);
        b.click_at(b.row("fx"));
        b.key(Key::H, Modifiers::SHIFT);
        assert_eq!(b.l().hide.paths, ["old"]);
        assert_eq!(cycles(&b), 1);
        assert!(b.l().sel == Sel::None);
        assert!(b.l().p.files.iter().enumerate().all(|(f, n)| b.l().shown(f as u32) != n.path.starts_with("old/")));
        // 갱신해도 숨긴 채로 남는다.
        let p = crate::analyze::run(&b.dir, &Default::default()).unwrap();
        b.app.updated(&ctx, p);
        assert_eq!(cycles(&b), 1);
        b.click("폴더 -2");
        b.click("다시 보기");
        assert_eq!(cycles(&b), 2);
        // 이름 패턴
        b.app.set.hide = vec!["c.py".into()];
        b.app.apply_hide(&ctx, None);
        b.rest();
        assert!(b.has("폴더 -1"));
    }

    #[test]
    fn settings_window_changes_what_opens() {
        let mut b = bench("settings");
        b.key(Key::Comma, Modifiers::COMMAND);
        assert!(b.has("경고를 누르면"));
        b.click("로그와 실행 결과 숨기기");
        assert!(b.app.set.hide.contains(&"*.log".to_string()) && b.app.hide_text.contains("*.log"));
        b.key(Key::Escape, Modifiers::NONE);
        assert!(!b.app.set_open && !b.has("경고를 누르면"));
    }
}
