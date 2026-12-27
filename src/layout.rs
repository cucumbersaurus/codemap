//! 노드 배치. 화면 좌표가 아니라 확대율 1의 평면 좌표를 만든다.
use crate::graph;
use crate::model::*;
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

pub const COL_W: f32 = 220.0;
pub const TITLE_H: f32 = 26.0;
pub const ROW_H: f32 = 15.0;
pub const PAD: f32 = 6.0;
const GAP: f32 = 26.0;
const DIR_PAD: f32 = 20.0;
const DIR_HEAD: f32 = 34.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Folder,
    Layered,
}

#[derive(Default)]
pub struct Layout {
    /// 숨긴 파일은 Rect::NOTHING
    pub nodes: Vec<Rect>,
    /// 노드 안의 행 순서. 파일의 심볼 범위와 같은 자리를 쓴다.
    pub rows: Vec<u32>,
    pub row_of: Vec<u32>,
    pub indent: Vec<u8>,
    pub cols: Vec<u32>,
    /// 폴더 상자. 배치에 따라 비어 있을 수 있다.
    pub dirs: Vec<(u32, Rect, u32)>,
    pub bounds: Rect2,
}

#[derive(Clone, Copy)]
pub struct Rect2(pub Rect);
impl Default for Rect2 {
    fn default() -> Self {
        Rect2(Rect::NOTHING)
    }
}

impl Layout {
    pub fn rows_per_col(&self, p: &Project, f: u32) -> u32 {
        let n = p.files[f as usize].syms().len() as u32;
        n.div_ceil(self.cols[f as usize].max(1)).max(1)
    }

    /// 노드 안에서 심볼 한 줄이 차지하는 자리
    pub fn row_rect(&self, p: &Project, s: u32) -> Rect {
        let f = p.symbols[s as usize].file;
        let per = self.rows_per_col(p, f);
        let r = self.row_of[s as usize];
        let o = self.nodes[f as usize].min;
        Rect::from_min_size(
            pos2(o.x + (r / per) as f32 * COL_W, o.y + TITLE_H + PAD * 0.5 + (r % per) as f32 * ROW_H),
            vec2(COL_W, ROW_H),
        )
    }

    pub fn move_node(&mut self, p: &Project, f: u32, d: Vec2) {
        self.nodes[f as usize] = self.nodes[f as usize].translate(d);
        if !self.dirs.is_empty() {
            self.fit_dirs(p);
        }
    }

    /// 폴더 상자를 안에 든 노드에 맞춘다.
    fn fit_dirs(&mut self, p: &Project) {
        let mut r = vec![Rect::NOTHING; p.dirs.len()];
        for (f, n) in self.nodes.iter().enumerate() {
            if n.is_positive() {
                let d = p.files[f].dir as usize;
                r[d] = r[d].union(*n);
            }
        }
        let depth = depths(p);
        let mut order: Vec<usize> = (0..p.dirs.len()).collect();
        order.sort_by_key(|&d| std::cmp::Reverse(depth[d]));
        for &d in &order {
            if !r[d].is_positive() {
                continue;
            }
            let b = Rect::from_min_max(
                r[d].min - vec2(DIR_PAD, DIR_HEAD),
                r[d].max + Vec2::splat(DIR_PAD),
            );
            r[d] = b;
            let up = p.dirs[d].parent;
            if up != NONE {
                r[up as usize] = r[up as usize].union(b);
            }
        }
        order.reverse();
        self.dirs = order
            .into_iter()
            .filter(|&d| r[d].is_positive())
            .map(|d| (d as u32, r[d], depth[d]))
            .collect();
    }
}

fn depths(p: &Project) -> Vec<u32> {
    // 부모는 항상 자식보다 앞에 만들어진다.
    let mut v = vec![0; p.dirs.len()];
    for (i, d) in p.dirs.iter().enumerate() {
        if d.parent != NONE {
            v[i] = v[d.parent as usize] + 1;
        }
    }
    v
}

fn measure(p: &Project, l: &mut Layout) -> Vec<Vec2> {
    order_rows(p, l);
    let mut sizes = Vec::with_capacity(p.files.len());
    for f in &p.files {
        let n = f.syms().len();
        let (cols, size) = if n > 0 {
            let cols = if n <= 30 { 1 } else { (n as f32 * ROW_H * 1.4 / COL_W).sqrt().ceil().max(2.0) as usize };
            let rows = n.div_ceil(cols);
            (cols, vec2(cols as f32 * COL_W, TITLE_H + PAD + rows as f32 * ROW_H))
        } else if f.kind == FileKind::Image && f.bundle == 0 {
            (1, vec2(COL_W, TITLE_H + 130.0))
        } else {
            (1, vec2(COL_W, TITLE_H + 22.0))
        };
        l.cols.push(cols as u32);
        sizes.push(size);
    }
    sizes
}

fn bounds(l: &Layout) -> Rect2 {
    let mut b = Rect::NOTHING;
    for n in l.nodes.iter().filter(|n| n.is_positive()) {
        b = b.union(*n);
    }
    for (_, r, _) in &l.dirs {
        b = b.union(*r);
    }
    Rect2(b)
}

pub fn build(p: &Project, visible: &dyn Fn(u32) -> bool, mode: Mode) -> Layout {
    let mut l = Layout::default();
    let sizes = measure(p, &mut l);
    l.nodes = vec![Rect::NOTHING; p.files.len()];
    let shown: Vec<u32> = (0..p.files.len() as u32).filter(|&f| visible(f)).collect();
    match mode {
        Mode::Folder => folder(p, &mut l, &sizes, &shown),
        Mode::Layered => layered(p, &mut l, &sizes, &shown),
    }
    l.bounds = bounds(&l);
    l
}

/// 한꺼번에 이보다 많이 생기거나 커지면 자리를 지키지 않고 새로 배치한다.
const MANY: usize = 300;

/// 이미 있던 노드는 제자리에 두고 달라진 것만 고친다. before 는 파일마다 앞서 있던 자리다.
/// 달라진 것이 너무 많으면 None
pub fn update(p: &Project, visible: &dyn Fn(u32) -> bool, before: &[Rect]) -> Option<Layout> {
    let mut l = Layout::default();
    let sizes = measure(p, &mut l);
    l.nodes = vec![Rect::NOTHING; p.files.len()];
    let mut kids: Vec<Vec<Slot>> = vec![vec![]; p.dirs.len()];
    let (mut odd, mut shown) = (0, 0);
    for f in (0..p.files.len() as u32).filter(|&f| visible(f)) {
        let i = f as usize;
        shown += 1;
        let old = before[i];
        let had = old.is_positive();
        let r = Rect::from_min_size(if had { old.min } else { Pos2::ZERO }, sizes[i]);
        let grew = had && (r.width() > old.width() + 0.5 || r.height() > old.height() + 0.5);
        odd += (!had || grew) as usize;
        kids[p.files[i].dir as usize].push(Slot { id: f, dir: false, r, was: old, had, grew });
    }
    if odd > MANY || odd * 2 > shown.max(8) {
        return None;
    }
    let depth = depths(p);
    let mut order: Vec<usize> = (0..p.dirs.len()).collect();
    order.sort_by_key(|&d| std::cmp::Reverse(depth[d]));
    let mut shift = vec![Vec2::ZERO; p.dirs.len()];
    for &d in &order {
        let mut k = std::mem::take(&mut kids[d]);
        if k.is_empty() {
            continue;
        }
        let old = k.iter().filter(|b| b.had).fold(Rect::NOTHING, |a, b| a.union(b.was));
        let start: Vec<Pos2> = k.iter().map(|b| b.r.min).collect();
        if !k.iter().any(|b| b.had) {
            let (at, _) = pack(&k.iter().map(|b| b.r.size()).collect::<Vec<_>>(), 1.5);
            for (b, at) in k.iter_mut().zip(at) {
                b.r = Rect::from_min_size(at, b.r.size());
            }
        } else {
            push_apart(&mut k);
            for i in 0..k.len() {
                if !k[i].had {
                    k[i].r = free_spot(&k, k[i].r.size());
                    k[i].had = true;
                }
            }
        }
        let mut all = Rect::NOTHING;
        for (b, s) in k.iter().zip(start) {
            all = all.union(b.r);
            if b.dir {
                shift[b.id as usize] += b.r.min - s;
            } else {
                l.nodes[b.id as usize] = b.r;
            }
        }
        let up = p.dirs[d].parent;
        if up != NONE {
            let had = old.is_positive();
            let frame = |r: Rect| Rect::from_min_max(r.min - vec2(DIR_PAD, DIR_HEAD), r.max + Vec2::splat(DIR_PAD));
            let grew = had && !old.expand(1.0).contains_rect(all);
            let was = if had { frame(old) } else { old };
            kids[up as usize].push(Slot { id: d as u32, dir: true, r: frame(all), was, had, grew });
        }
    }
    // 폴더가 밀린 만큼 안의 것도 옮긴다. 부모가 자식보다 앞에 있다.
    for d in 0..p.dirs.len() {
        if p.dirs[d].parent != NONE {
            let up = shift[p.dirs[d].parent as usize];
            shift[d] += up;
        }
    }
    for (f, r) in l.nodes.iter_mut().enumerate().filter(|x| x.1.is_positive()) {
        *r = r.translate(shift[p.files[f].dir as usize]);
    }
    l.fit_dirs(p);
    l.bounds = bounds(&l);
    Some(l)
}

/// 폴더 안에 놓인 파일이나 하위 폴더
#[derive(Clone, Copy)]
struct Slot {
    id: u32,
    dir: bool,
    r: Rect,
    /// 갱신 전의 자리
    was: Rect,
    had: bool,
    grew: bool,
}

fn hit(a: Rect, b: Rect) -> bool {
    let o = a.intersect(b);
    o.width() > 0.5 && o.height() > 0.5
}

/// 커진 것에 가린 이웃을 아래로 민다.
fn push_apart(k: &mut [Slot]) {
    let mut q: Vec<usize> = (0..k.len()).filter(|&i| k[i].had && k[i].grew).collect();
    let mut budget = 20_000;
    while let Some(i) = q.pop() {
        for j in 0..k.len() {
            if j == i || !k[j].had || !hit(k[i].r, k[j].r) || budget == 0 {
                continue;
            }
            budget -= 1;
            // 아래쪽에 있던 것이 내려간다.
            let (stay, go) = if k[j].r.min.y >= k[i].r.min.y { (i, j) } else { (j, i) };
            let dy = k[stay].r.max.y + GAP - k[go].r.min.y;
            k[go].r = k[go].r.translate(vec2(0.0, dy));
            q.push(go);
        }
    }
}

/// 이미 놓인 것과 겹치지 않으면서 폴더를 가장 덜 키우는 자리
fn free_spot(k: &[Slot], size: Vec2) -> Rect {
    let put: Vec<Rect> = k.iter().filter(|b| b.had).map(|b| b.r).collect();
    let all = put.iter().fold(Rect::NOTHING, |a, b| a.union(*b));
    let mut best = (f32::MAX, Rect::from_min_size(pos2(all.min.x, all.max.y + GAP), size));
    for r in put.iter().take(2000) {
        for at in [pos2(r.min.x, r.max.y + GAP), pos2(r.max.x + GAP, r.min.y)] {
            let c = Rect::from_min_size(at, size);
            let u = all.union(c);
            let cost = u.width() * u.height() - all.width() * all.height() + (at.y - all.min.y) * 0.1;
            if cost < best.0 && !put.iter().any(|o| hit(c.expand(GAP * 0.4), *o)) {
                best = (cost, c);
            }
        }
    }
    best.1
}

/// 메서드와 필드를 소속 클래스 바로 아래로 모은다.
fn order_rows(p: &Project, l: &mut Layout) {
    let n = p.symbols.len();
    l.row_of = vec![0; n];
    l.indent = vec![0; n];
    l.rows = Vec::with_capacity(n);
    let mut first = vec![NONE; n];
    let mut next = vec![NONE; n];
    for f in &p.files {
        let mut tops = vec![];
        for s in f.syms().rev() {
            let up = p.symbols[s].parent;
            if up == NONE || p.symbols[up as usize].file != p.symbols[s].file {
                tops.push(s as u32);
            } else {
                next[s] = std::mem::replace(&mut first[up as usize], s as u32);
            }
        }
        let start = l.rows.len();
        let mut stack: Vec<(u32, u8)> = tops.into_iter().map(|s| (s, 0)).collect();
        while let Some((s, d)) = stack.pop() {
            l.row_of[s as usize] = (l.rows.len() - start) as u32;
            l.indent[s as usize] = d;
            l.rows.push(s);
            let at = stack.len();
            let mut c = first[s as usize];
            while c != NONE {
                stack.push((c, d.saturating_add(1)));
                c = next[c as usize];
            }
            stack[at..].reverse();
        }
    }
}

/// 스카이라인 채우기. 가장 낮은 자리에 왼쪽부터 놓는다.
fn pack(sizes: &[Vec2], aspect: f32) -> (Vec<Pos2>, Vec2) {
    let area: f32 = sizes.iter().map(|s| (s.x + GAP) * (s.y + GAP)).sum();
    let widest = sizes.iter().map(|s| s.x).fold(0.0, f32::max) + GAP;
    let width = (area * aspect).sqrt().max(widest);
    let mut sky: Vec<(f32, f32, f32)> = vec![(0.0, 0.0, width)];
    let mut out = Vec::with_capacity(sizes.len());
    let mut bound = Vec2::ZERO;
    for s in sizes {
        let (w, h) = (s.x + GAP, s.y + GAP);
        let mut best = (f32::MAX, 0.0);
        for i in 0..sky.len() {
            let x = sky[i].0;
            if x + w > width + 0.5 {
                break;
            }
            let y = sky[i..].iter().take_while(|c| c.0 < x + w - 0.5).map(|c| c.1).fold(0.0, f32::max);
            if y < best.0 {
                best = (y, x);
            }
        }
        let (y, x) = best;
        out.push(pos2(x, y));
        bound = bound.max(vec2(x + s.x, y + s.y));
        let mut ns = Vec::with_capacity(sky.len() + 2);
        let end = x + w;
        let mut placed = false;
        for &(sx, sy, sw) in &sky {
            let se = sx + sw;
            if se <= x + 0.01 || sx >= end - 0.01 {
                if sx >= end - 0.01 && !placed {
                    ns.push((x, y + h, w));
                    placed = true;
                }
                ns.push((sx, sy, sw));
                continue;
            }
            if sx < x - 0.01 {
                ns.push((sx, sy, x - sx));
            }
            if !placed {
                ns.push((x, y + h, w));
                placed = true;
            }
            if se > end + 0.01 {
                ns.push((end, sy, se - end));
            }
        }
        sky = ns;
    }
    (out, bound)
}

fn folder(p: &Project, l: &mut Layout, sizes: &[Vec2], shown: &[u32]) {
    enum Child {
        File(u32),
        Dir(usize),
    }
    let mut kids: Vec<Vec<Child>> = p.dirs.iter().map(|_| vec![]).collect();
    for &f in shown {
        kids[p.files[f as usize].dir as usize].push(Child::File(f));
    }
    let depth = depths(p);
    let mut order: Vec<usize> = (0..p.dirs.len()).collect();
    order.sort_by_key(|&d| std::cmp::Reverse(depth[d]));
    let mut size = vec![Vec2::ZERO; p.dirs.len()];
    let mut place: Vec<Vec<(Child, Pos2)>> = p.dirs.iter().map(|_| vec![]).collect();
    for &d in &order {
        let mut k = std::mem::take(&mut kids[d]);
        if k.is_empty() {
            continue;
        }
        let sz = |c: &Child| match c {
            Child::File(f) => sizes[*f as usize],
            Child::Dir(d) => size[*d],
        };
        // 코드 파일, 하위 폴더, 리소스 순서로 큰 것부터 놓는다.
        k.sort_by(|a, b| {
            let rank = |c: &Child| match c {
                Child::File(f) if p.files[*f as usize].kind.is_code() => 0,
                Child::Dir(_) => 1,
                _ => 2,
            };
            rank(a).cmp(&rank(b)).then(sz(b).y.total_cmp(&sz(a).y))
        });
        let (pos, inner) = pack(&k.iter().map(sz).collect::<Vec<_>>(), 1.5);
        size[d] = inner + vec2(DIR_PAD * 2.0, DIR_HEAD + DIR_PAD);
        place[d] = k.into_iter().zip(pos).collect();
        if p.dirs[d].parent != NONE {
            kids[p.dirs[d].parent as usize].push(Child::Dir(d));
        }
    }
    let mut origin = vec![Pos2::ZERO; p.dirs.len()];
    for &d in order.iter().rev() {
        let o = origin[d] + vec2(DIR_PAD, DIR_HEAD);
        for (c, at) in &place[d] {
            let at = o + at.to_vec2();
            match c {
                Child::File(f) => l.nodes[*f as usize] = Rect::from_min_size(at, sizes[*f as usize]),
                Child::Dir(k) => origin[*k] = at,
            }
        }
    }
    l.fit_dirs(p);
}

/// 쓰는 쪽을 왼쪽, 쓰이는 쪽을 오른쪽에 둔다. 순환 그룹은 한 층에 모은다.
fn layered(p: &Project, l: &mut Layout, sizes: &[Vec2], shown: &[u32]) {
    let n = p.files.len();
    let mut vis = vec![false; n];
    for &f in shown {
        vis[f as usize] = true;
    }
    let mut adj = vec![vec![]; n];
    let mut linked = vec![false; n];
    for e in &p.file_edges {
        if vis[e.from as usize] && vis[e.to as usize] {
            adj[e.from as usize].push(e.to);
            linked[e.from as usize] = true;
            linked[e.to as usize] = true;
        }
    }
    let mut comp: Vec<u32> = (0..n as u32).collect();
    for g in graph::sccs(n, &adj) {
        for &f in &g {
            comp[f as usize] = g[0];
        }
    }
    let mut cadj = vec![vec![]; n];
    let mut indeg = vec![0u32; n];
    for f in 0..n {
        for &t in &adj[f] {
            let (a, b) = (comp[f], comp[t as usize]);
            if a != b {
                cadj[a as usize].push(b);
                indeg[b as usize] += 1;
            }
        }
    }
    let mut rank = vec![0usize; n];
    let mut q: Vec<u32> = (0..n as u32).filter(|&i| indeg[i as usize] == 0).collect();
    while let Some(v) = q.pop() {
        for &w in &cadj[v as usize] {
            rank[w as usize] = rank[w as usize].max(rank[v as usize] + 1);
            indeg[w as usize] -= 1;
            if indeg[w as usize] == 0 {
                q.push(w);
            }
        }
    }
    let mut layers: Vec<Vec<u32>> = vec![];
    for &f in shown.iter().filter(|&&f| linked[f as usize]) {
        let r = rank[comp[f as usize] as usize];
        if layers.len() <= r {
            layers.resize(r + 1, vec![]);
        }
        layers[r].push(f);
    }
    // 이웃의 평균 위치로 정렬해 선이 덜 엇갈리게 한다.
    let mut pos = vec![0.0f32; n];
    let set = |layer: &[u32], pos: &mut Vec<f32>| {
        for (i, &f) in layer.iter().enumerate() {
            pos[f as usize] = (i as f32 + 0.5) / layer.len() as f32;
        }
    };
    for y in &layers {
        set(y, &mut pos);
    }
    for _ in 0..6 {
        for y in layers.iter_mut() {
            let mut group: rustc_hash::FxHashMap<u32, (f32, f32)> = Default::default();
            for &f in y.iter() {
                for &e in &p.adj[f as usize] {
                    let e = &p.file_edges[e as usize];
                    let o = if e.from == f { e.to } else { e.from };
                    if vis[o as usize] && comp[o as usize] != comp[f as usize] {
                        let g = group.entry(comp[f as usize]).or_default();
                        g.0 += pos[o as usize];
                        g.1 += 1.0;
                    }
                }
            }
            let key = |f: &u32| {
                let g = group.get(&comp[*f as usize]).copied().unwrap_or_default();
                if g.1 > 0.0 { g.0 / g.1 } else { pos[*f as usize] }
            };
            let mut keyed: Vec<(f32, u32, u32)> = y.iter().map(|f| (key(f), comp[*f as usize], *f)).collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
            *y = keyed.into_iter().map(|k| k.2).collect();
            set(y, &mut pos);
        }
    }
    let area: f32 = shown.iter().map(|&f| (sizes[f as usize].x + 90.0) * (sizes[f as usize].y + GAP)).sum();
    let limit = (area / 1.6).sqrt().max(900.0);
    let mut x = 0.0;
    let mut bottom = 0.0f32;
    for y in &layers {
        let total: f32 = y.iter().map(|&f| sizes[f as usize].y + GAP).sum();
        let ncol = (total / limit).ceil().max(1.0);
        let per = total / ncol;
        let (mut cy, mut cw) = (0.0, 0.0f32);
        for &f in y {
            let s = sizes[f as usize];
            if cy > 0.0 && cy + s.y * 0.5 > per {
                x += cw + 40.0;
                cy = 0.0;
                cw = 0.0;
            }
            l.nodes[f as usize] = Rect::from_min_size(pos2(x, cy), s);
            cy += s.y + GAP;
            cw = cw.max(s.x);
            bottom = bottom.max(cy);
        }
        x += cw + 150.0;
    }
    // 아무것과도 이어지지 않은 파일은 아래에 따로 모은다.
    let rest: Vec<u32> = shown.iter().copied().filter(|&f| !linked[f as usize]).collect();
    let rs: Vec<Vec2> = rest.iter().map(|&f| sizes[f as usize]).collect();
    if !rs.is_empty() {
        let (at, _) = pack(&rs, 4.0);
        for (i, &f) in rest.iter().enumerate() {
            l.nodes[f as usize] = Rect::from_min_size(at[i] + vec2(0.0, bottom + 120.0), rs[i]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_boxes_do_not_overlap() {
        let sizes: Vec<Vec2> = (0..200)
            .map(|i| vec2(50.0 + (i * 37 % 200) as f32, 20.0 + (i * 53 % 300) as f32))
            .collect();
        let (pos, bound) = pack(&sizes, 1.5);
        let r: Vec<Rect> = pos.iter().zip(&sizes).map(|(p, s)| Rect::from_min_size(*p, *s)).collect();
        for (i, a) in r.iter().enumerate() {
            assert!(a.max.x <= bound.x + 0.1 && a.max.y <= bound.y + 0.1);
            for b in &r[i + 1..] {
                let o = a.intersect(*b);
                assert!(o.width() <= 0.0 || o.height() <= 0.0, "{a:?} {b:?}");
            }
        }
    }
}
