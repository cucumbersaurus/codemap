//! 오른쪽 코드 화면에 띄울 줄을 고르고 읽는다. 파일은 읽기만 한다.
use crate::app::Sel;
use crate::model::*;
use crate::settings::CodeMode;
use crate::syntax::{self, Class, State};
use rustc_hash::{FxHashMap, FxHashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;

/// 코드 화면이 무엇에 대한 것인지
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Sel(Sel),
    Issue(usize),
}

/// 한꺼번에 보일 조각 수
const MAX_PARTS: usize = 60;
/// 이보다 긴 함수는 짚을 줄이 있으면 그 둘레만 보인다.
const LONG: u32 = 60;
const NEAR: u32 = 4;
/// 한 파일에서 읽는 양
const MAX_BYTES: u64 = 2 << 20;
/// 이보다 긴 줄은 자른다.
pub const MAX_COLS: usize = 400;

/// 보일 조각. 줄 번호는 1부터 센다.
#[derive(Debug, PartialEq)]
pub struct Want {
    pub file: u32,
    pub sel: Sel,
    /// 비어 있으면 파일 전체
    pub ranges: Vec<(u32, u32)>,
    pub marks: Vec<u32>,
}

/// 겹치거나 맞닿은 구간을 합친다.
fn merge(mut v: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    v.sort_unstable();
    let mut out: Vec<(u32, u32)> = vec![];
    for (a, b) in v {
        match out.last_mut() {
            // 한 줄만 건너뛰는 것보다 그 줄을 보이는 편이 낫다.
            Some(l) if a <= l.1 + 2 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn around(l: u32, n: u32) -> (u32, u32) {
    (l.saturating_sub(n).max(1), l + n)
}

/// 보일 조각과, 너무 많아 뺀 조각 수
pub fn plan(p: &Project, what: What, mode: CodeMode, off: &dyn Fn(u32) -> bool) -> (Vec<Want>, usize) {
    let mut out = match what {
        What::Sel(Sel::None) => vec![],
        What::Sel(Sel::File(f)) => vec![Want { file: f, sel: Sel::File(f), ranges: vec![], marks: vec![] }],
        What::Sel(Sel::Sym(s)) => {
            let y = &p.symbols[s as usize];
            vec![Want { file: y.file, sel: Sel::Sym(s), ranges: vec![(y.line, y.end_line.max(y.line))], marks: vec![] }]
        }
        What::Issue(i) => {
            let it = &p.issues[i];
            let mut v = if it.syms.is_empty() { by_files(p, it) } else { by_syms(p, it) };
            v.retain(|w| !off(w.file));
            v
        }
    };
    if mode == CodeMode::Whole {
        // 조각마다가 아니라 파일마다 한 번씩 보인다.
        let mut at: FxHashMap<u32, usize> = FxHashMap::default();
        let mut all: Vec<Want> = vec![];
        for w in out {
            let k = *at.entry(w.file).or_insert_with(|| {
                all.push(Want { file: w.file, sel: w.sel, ranges: vec![], marks: vec![] });
                all.len() - 1
            });
            all[k].marks.extend(w.marks);
        }
        out = all;
    }
    let more = out.len().saturating_sub(MAX_PARTS);
    out.truncate(MAX_PARTS);
    (out, more)
}

fn by_syms(p: &Project, it: &Issue) -> Vec<Want> {
    let set: FxHashSet<u32> = it.syms.iter().copied().collect();
    let mut marks: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    for &(f, l) in &it.lines {
        marks.entry(f).or_default().push(l);
    }
    let mut uses = vec![];
    // 값만 걸린 진단은 그 값을 쓰는 곳이 요점이다.
    let values = it.syms.iter().all(|&s| !p.symbols[s as usize].kind.is_fn() && !p.symbols[s as usize].kind.is_type());
    for &f in &it.files {
        for &i in &p.sym_adj[f as usize] {
            let e = &p.edges[i as usize];
            // 클래스끼리의 순환은 그 메서드가 상대 클래스를 쓰는 줄에서 생긴다. 메서드가 클래스 밖에 정의될 수도 있다.
            if it.kind == IssueKind::TypeCycle {
                let owner = |s: u32| if s == NONE || set.contains(&s) { s } else { p.symbols[s as usize].parent };
                let (a, b) = (owner(e.from_sym), owner(e.to_sym));
                if e.from == f && a != b && set.contains(&a) && set.contains(&b) && e.kind != EdgeKind::Decl {
                    let y = &p.symbols[a as usize];
                    if y.file == e.from && (y.line..=y.end_line).contains(&e.line) {
                        marks.entry(e.from).or_default().push(e.line);
                    } else {
                        uses.push((e.from, e.line, e.from_sym));
                    }
                }
                continue;
            }
            if e.from_sym == NONE || e.from_sym == e.to_sym || !set.contains(&e.to_sym) || e.kind == EdgeKind::Decl {
                continue;
            }
            if set.contains(&e.from_sym) {
                marks.entry(e.from).or_default().push(e.line);
            } else if values {
                uses.push((e.from, e.line, e.from_sym));
            }
        }
    }
    let mut out: Vec<Want> = vec![];
    for &s in &it.syms {
        let y = &p.symbols[s as usize];
        let span = (y.line, y.end_line.max(y.line));
        // 이미 통째로 보이는 클래스 안의 것은 되풀이하지 않는다.
        if out.iter().any(|w| w.file == y.file && w.ranges.iter().any(|r| r.0 <= span.0 && span.1 <= r.1)) {
            continue;
        }
        let mut m: Vec<u32> = marks.get(&y.file).into_iter().flatten().copied().filter(|l| (span.0..=span.1).contains(l)).collect();
        m.sort_unstable();
        m.dedup();
        let ranges = if !y.kind.is_fn() && !y.kind.is_type() {
            m.push(y.line);
            vec![around(y.line, 2)]
        } else if y.lines() > LONG && (!m.is_empty() || it.kind == IssueKind::TypeCycle) {
            let mut v = vec![(span.0, span.0 + 2)];
            v.extend(m.iter().map(|&l| around(l, NEAR)).map(|(a, b)| (a.max(span.0), b.min(span.1))));
            merge(v)
        } else {
            vec![span]
        };
        out.push(Want { file: y.file, sel: Sel::Sym(s), ranges, marks: m });
    }
    uses.sort_unstable();
    uses.dedup();
    for g in uses.chunk_by(|a, b| a.0 == b.0 && a.2 == b.2) {
        let lines: Vec<u32> = g.iter().map(|x| x.1).collect();
        out.push(Want { file: g[0].0, sel: Sel::Sym(g[0].2), ranges: merge(lines.iter().map(|&l| around(l, 2)).collect()), marks: lines });
    }
    out
}

fn by_files(p: &Project, it: &Issue) -> Vec<Want> {
    let set: FxHashSet<u32> = it.files.iter().copied().collect();
    let hub = matches!(it.kind, IssueKind::UnstableInterface | IssueKind::Crossing).then(|| it.files[0]);
    let cut: FxHashSet<(u32, u32)> = it.cut.iter().copied().collect();
    let mut lines: FxHashMap<(bool, u32), Vec<u32>> = FxHashMap::default();
    for &(f, l) in &it.lines {
        lines.entry((false, f)).or_default().push(l);
    }
    for &f in &it.files {
        for &i in &p.sym_adj[f as usize] {
            let e = &p.edges[i as usize];
            let cycle = matches!(it.kind, IssueKind::FileCycle | IssueKind::DirCycle);
            let far = it.kind != IssueKind::DirCycle || p.files[e.from as usize].dir != p.files[e.to as usize].dir;
            if e.from != f || e.from == e.to || !set.contains(&e.to) || matches!(e.kind, EdgeKind::Mod | EdgeKind::Decl) || !far || cycle && e.inferred {
                continue;
            }
            if hub.is_none_or(|h| e.from == h || e.to == h) {
                lines.entry((!cut.contains(&(e.from, e.to)), e.from)).or_default().push(e.line);
            }
        }
    }
    // 끊을 후보를 맨 앞에 둔다.
    let mut out = vec![];
    for later in [false, true] {
        for &f in &it.files {
            let Some(mut m) = lines.remove(&(later, f)) else { continue };
            m.sort_unstable();
            m.dedup();
            out.push(Want { file: f, sel: Sel::File(f), ranges: merge(m.iter().map(|&l| around(l, 2)).collect()), marks: m });
        }
    }
    if out.is_empty() {
        // 서로 참조가 없는 파일들은 무엇이 들었는지라도 보인다.
        for &f in it.files.iter().take(8) {
            let tops = p.files[f as usize].syms().map(|s| &p.symbols[s]).filter(|y| y.kind.is_fn() || y.kind.is_type());
            let mut v: Vec<(u32, u32)> = tops.map(|y| (y.line, y.line)).collect();
            v.sort_unstable();
            v.dedup();
            if !v.is_empty() {
                out.push(Want { file: f, sel: Sel::File(f), ranges: v, marks: vec![] });
            }
        }
    }
    out
}

pub struct Doc {
    pub file: u32,
    kind: FileKind,
    text: String,
    lines: Vec<Range<u32>>,
    states: Vec<State>,
    pub cut_short: bool,
}

impl Doc {
    pub fn new(file: u32, kind: FileKind, text: String) -> Doc {
        let (mut lines, mut states) = (vec![], vec![]);
        let (mut at, mut st) = (0, State::Code);
        for l in text.split_inclusive('\n') {
            let body = l.trim_end_matches(['\n', '\r']);
            lines.push(at as u32..(at + body.len()) as u32);
            states.push(st);
            st = syntax::line(kind, body, st).1;
            at += l.len();
        }
        Doc { file, kind, text, lines, states, cut_short: false }
    }

    fn open(p: &Project, f: u32) -> Option<Doc> {
        let n = &p.files[f as usize];
        if n.bundle > 0 || !(n.kind.is_code() || matches!(n.kind, FileKind::Data | FileKind::Doc | FileKind::Other)) {
            return None;
        }
        let b = crate::files::head(&p.abs(f), MAX_BYTES).ok()?;
        if b.iter().take(4096).any(|&c| c == 0) {
            return None;
        }
        let mut d = Doc::new(f, n.kind, String::from_utf8_lossy(&b).into_owned());
        d.cut_short = b.len() as u64 == MAX_BYTES;
        Some(d)
    }

    pub fn len(&self) -> u32 {
        self.lines.len() as u32
    }

    pub fn line(&self, n: u32) -> &str {
        self.lines.get((n as usize).wrapping_sub(1)).map_or("", |r| &self.text[r.start as usize..r.end as usize])
    }

    pub fn spans(&self, n: u32) -> Vec<(Range<usize>, Class)> {
        let Some(&st) = self.states.get((n as usize).wrapping_sub(1)) else { return vec![] };
        // 한 줄이 수 메가바이트인 파일도 있다. 화면에 나올 만큼만 색을 정한다.
        let l = self.line(n);
        let end = l.char_indices().nth(MAX_COLS + 1).map_or(l.len(), |c| c.0);
        syntax::line(self.kind, &l[..end], st).0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Blank,
    Head(u32),
    /// 조각, 줄 번호
    Line(u32, u32),
    Skip(u32),
}

pub struct Part {
    pub doc: usize,
    pub sel: Sel,
    pub marks: FxHashSet<u32>,
}

pub struct CodeView {
    pub what: What,
    pub mode: CodeMode,
    /// 갱신 뒤에도 같은 것을 보고 있으면 같은 값
    pub id: u64,
    pub docs: Vec<Doc>,
    pub parts: Vec<Part>,
    pub rows: Vec<Row>,
    /// 가장 긴 줄의 글자 수
    pub cols: usize,
    pub more: usize,
}

impl CodeView {
    pub fn load(p: &Project, what: What, mode: CodeMode, off: &dyn Fn(u32) -> bool) -> CodeView {
        let (wants, more) = plan(p, what, mode, off);
        let mut h = rustc_hash::FxHasher::default();
        let mut name = |s: Sel| match s {
            Sel::None => {}
            Sel::File(f) => p.files[f as usize].path.hash(&mut h),
            Sel::Sym(s) => (&p.files[p.symbols[s as usize].file as usize].path, p.sym_label(s)).hash(&mut h),
        };
        match what {
            What::Sel(s) => name(s),
            What::Issue(i) => {
                let it = &p.issues[i];
                it.syms.iter().for_each(|&s| name(Sel::Sym(s)));
                it.files.iter().for_each(|&f| name(Sel::File(f)));
                it.kind.hash(&mut h);
            }
        }
        (mode as u8).hash(&mut h);
        let mut v = CodeView { what, mode, id: h.finish(), docs: vec![], parts: vec![], rows: vec![], cols: 0, more };
        let mut at: FxHashMap<u32, Option<usize>> = FxHashMap::default();
        for w in wants {
            let d = *at.entry(w.file).or_insert_with(|| {
                v.docs.push(Doc::open(p, w.file)?);
                Some(v.docs.len() - 1)
            });
            if let Some(d) = d {
                v.add(d, w);
            }
        }
        v
    }

    fn add(&mut self, doc: usize, w: Want) {
        let d = &self.docs[doc];
        let n = d.len();
        let k = self.parts.len() as u32;
        if k > 0 {
            self.rows.push(Row::Blank);
        }
        self.rows.push(Row::Head(k));
        let ranges = if w.ranges.is_empty() { vec![(1, n)] } else { w.ranges };
        let mut last = 0;
        for (a, b) in ranges {
            // 분석한 뒤에 파일이 짧아졌을 수 있다.
            let b = b.min(n);
            if a > b {
                continue;
            }
            if last > 0 && a > last + 1 {
                self.rows.push(Row::Skip(a - last - 1));
            }
            for l in a..=b {
                self.rows.push(Row::Line(k, l));
                self.cols = self.cols.max(d.line(l).chars().take(MAX_COLS).map(|c| if c == '\t' { 4 } else { 1 + (c as u32 >= 0x1100) as usize }).sum());
            }
            last = b;
        }
        self.parts.push(Part { doc, sel: w.sel, marks: w.marks.into_iter().collect() });
    }

    /// 처음 열 때 맨 위에 올 행. at 을 주면 그것이 있는 자리
    pub fn start(&self, p: &Project, at: Sel) -> usize {
        let line = |s: Sel| match s {
            Sel::Sym(s) => Some((p.symbols[s as usize].file, p.symbols[s as usize].line)),
            _ => None,
        };
        if at != Sel::None {
            if let Some(i) = self.rows.iter().position(|r| matches!(r, Row::Head(k) if self.parts[*k as usize].sel == at)) {
                if self.mode == CodeMode::Part {
                    return i;
                }
            }
            if let Some((f, l)) = line(at) {
                let hit = |r: &Row| matches!(r, Row::Line(k, n) if *n == l && self.docs[self.parts[*k as usize].doc].file == f);
                if let Some(i) = self.rows.iter().position(hit) {
                    return i.saturating_sub(3);
                }
            }
        }
        if self.mode == CodeMode::Whole {
            let mark = self.rows.iter().position(|r| matches!(r, Row::Line(k, n) if self.parts[*k as usize].marks.contains(n)));
            return mark.unwrap_or(0).saturating_sub(3);
        }
        0
    }
}

/// col 번째 글자에 걸친 이름
pub fn word_at(s: &str, col: usize) -> Option<&str> {
    let id = |c: char| c.is_alphanumeric() || c == '_';
    let at = s.char_indices().nth(col).filter(|x| id(x.1))?.0;
    let a = s[..at].char_indices().rev().take_while(|x| id(x.1)).last().map_or(at, |x| x.0);
    let b = s[at..].find(|c| !id(c)).map_or(s.len(), |n| at + n);
    Some(&s[a..b])
}

/// f 의 line 줄에 있는 이름이 가리키는 것. 같은 줄의 참조를 먼저 보고, 없으면 같은 함수나 파일에서 찾는다.
pub fn target(p: &Project, f: u32, line: u32, word: &str) -> Option<u32> {
    let near = |e: &Edge| {
        if e.line == line {
            return 0;
        }
        let inside = e.from_sym != NONE && {
            let y = &p.symbols[e.from_sym as usize];
            (y.line..=y.end_line).contains(&line)
        };
        if inside { 1 } else { 2 }
    };
    let edges = p.sym_adj[f as usize].iter().map(|&i| &p.edges[i as usize]);
    let hit = edges
        .filter(|e| e.from == f && e.to_sym != NONE && &*p.symbols[e.to_sym as usize].name == word)
        .min_by_key(|e| (near(e), e.inferred, e.to_sym))
        .map(|e| e.to_sym);
    hit.or_else(|| p.files[f as usize].syms().map(|s| s as u32).find(|&s| &*p.symbols[s as usize].name == word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_join_when_close() {
        assert_eq!(merge(vec![(10, 14), (1, 3), (6, 7), (13, 20), (30, 31)]), [(1, 3), (6, 7), (10, 20), (30, 31)]);
        assert_eq!(merge(vec![(5, 8), (1, 3)]), [(1, 8)]);
    }

    #[test]
    fn finds_the_word_under_the_pointer() {
        assert_eq!(word_at("x = 가나.step(y)", 5), Some("가나"));
        assert_eq!(word_at("x = 가나.step(y)", 7), Some("step"));
        assert_eq!(word_at("x = 가나.step(y)", 10), Some("step"));
        assert_eq!(word_at("x = 1", 1), None);
        assert_eq!(word_at("x", 9), None);
    }

    #[test]
    fn documents_count_lines_like_editors() {
        let d = Doc::new(0, FileKind::Python, "a = '''x\r\nb\n'''\n\nlast".into());
        assert_eq!(d.len(), 5);
        assert_eq!((d.line(1), d.line(4), d.line(5), d.line(99)), ("a = '''x", "", "last", ""));
        assert_eq!(d.spans(2), [(0..1, Class::Text)]);
    }
}
