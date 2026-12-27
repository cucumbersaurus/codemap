//! 구조 진단. 파일 하나만 봐서는 알 수 없는, 의존 관계와 호출 관계와 이력에서 드러나는 문제를 찾는다.
//! 항목마다의 이유, 고치는 방향, 근거 자료는 rules.rs 에 있다.
mod spots;

use crate::analyze::human;
use crate::graph;
use crate::history::History;
use crate::model::*;
use crate::parse::{self, Parsed, RawSym, Sig, Signal, Target};
use crate::resolve;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const MAX_PER_KIND: usize = 300;

// Mo, Cai, Kazman 외 (2019) 가 실험에 쓴 값
const COCHANGE: u32 = 2;
const INTERFACE: usize = 10;
const CROSSING: usize = 4;
// CISQ 가 CWE 문서에서 권고하는 값
const MAX_PARAMS: u8 = 7;
const MAX_INHERIT: usize = 7;
const MAX_CHILDREN: usize = 10;
const MAX_LOC: u32 = 1000;
// NASA/JPL 규칙 4
const MAX_FN_LINES: u32 = 60;
// 이 앱이 정한 값
const COMPLEX: u16 = 25;
/// 입력에서 위험한 호출까지 따라가는 최대 호출 수
const MAX_HOPS: usize = 6;
/// 리눅스 코딩 스타일: 24줄 화면 두 장, 지역 변수 10개, 들여쓰기 3단계
const SCREENS: u32 = 48;
const LOCALS: u8 = 10;
const NEST: u8 = 3;

/// 함수 사이의 확실한 호출
#[derive(Clone, Copy)]
struct Call {
    to: u32,
    loops: u8,
}

struct Diag<'a> {
    p: &'a mut Project,
    raw: Vec<&'a RawSym>,
    linked: &'a resolve::Linked,
    history: Option<&'a History>,
    issues: Vec<Issue>,
    /// 심볼마다의 신호. 파일 바로 아래에 있는 것은 뺀다.
    sigs: FxHashMap<u32, Vec<&'a Signal>>,
    calls: Vec<Vec<Call>>,
    callers: Vec<Vec<u32>>,
    /// 테스트에서 닿는 파일. 테스트가 없으면 비어 있다.
    tested: Vec<bool>,
}

pub fn run(p: &mut Project, parsed: &[Arc<Parsed>], linked: &resolve::Linked, history: Option<&History>) {
    let raw: Vec<&RawSym> = parsed.iter().flat_map(|p| p.syms.iter()).collect();
    let mut sigs: FxHashMap<u32, Vec<&Signal>> = FxHashMap::default();
    let mut base = 0;
    for f in parsed {
        for s in f.signals.iter().filter(|s| s.sym != NONE) {
            sigs.entry(base + s.sym).or_default().push(s);
        }
        base += f.syms.len() as u32;
    }
    let n = p.symbols.len();
    let mut d = Diag {
        p,
        raw,
        linked,
        history: history.filter(|h| h.commits > 0),
        issues: vec![],
        sigs,
        calls: vec![vec![]; n],
        callers: vec![vec![]; n],
        tested: vec![],
    };
    d.build_calls();
    d.metrics();
    d.input_to_danger();
    d.danger_spread();
    d.unsafe_leak();
    d.ownership();
    d.swallowed();
    d.shared_state();
    d.hot_cost();
    d.memory_order(parsed);
    d.spots(parsed);
    d.lock_order(parsed);
    d.handler_work(parsed);
    d.wide_struct(parsed);
    d.magic_numbers(parsed);
    d.repeated_switch(parsed);
    d.file_cycles();
    d.dir_cycles();
    d.type_cycles();
    d.recursion();
    d.co_change();
    d.inheritance();
    d.big_classes();
    d.big_files();
    d.complex_functions();
    d.fn_shape();
    d.no_doc();
    d.untested();
    d.clones();
    d.param_clumps();
    d.similar_classes();
    d.passthrough();
    d.dead_code(parsed);
    d.unused_resources();
    let mut issues = d.issues;
    let top = |i: &Issue| i.sev.into_iter().max().unwrap_or(0);
    issues.sort_by(|a, b| {
        (a.kind, top(b), b.score).cmp(&(b.kind, top(a), a.score)).then_with(|| a.title.cmp(&b.title)).then_with(|| a.files.cmp(&b.files))
    });
    let mut n: FxHashMap<IssueKind, usize> = FxHashMap::default();
    issues.retain(|i| {
        let c = n.entry(i.kind).or_default();
        *c += 1;
        *c <= MAX_PER_KIND
    });
    p.issues = issues;
}

/// 이 목표에서 먼저 손댈 것. 단계가 높고 영향받는 파일이 많은 것부터, 같은 항목은 둘까지만 고른다.
pub fn plan(p: &Project, goal: Goal, keep: impl Fn(usize) -> bool) -> Vec<usize> {
    let g = goal as usize;
    let mut v: Vec<(u64, usize)> = p
        .issues
        .iter()
        .enumerate()
        .filter(|(k, i)| i.sev[g] >= 2 && keep(*k))
        .map(|(k, i)| {
            let reach = i.files.iter().map(|&f| p.files[f as usize].impact).max().unwrap_or(0) as u64;
            let share = reach * 100 / p.shape.code.max(1) as u64;
            (i.sev[g] as u64 * 100 + share + (i.score.max(1) as f32).log2() as u64, k)
        })
        .collect();
    v.sort_by_key(|&(s, k)| (std::cmp::Reverse(s), k));
    let mut n: FxHashMap<IssueKind, u32> = FxHashMap::default();
    v.retain(|&(_, k)| {
        let c = n.entry(p.issues[k].kind).or_default();
        *c += 1;
        *c <= 2
    });
    v.into_iter().take(6).map(|x| x.1).collect()
}

fn danger(k: Sig) -> Option<(&'static str, u8)> {
    Some(match k {
        Sig::Exec => ("명령 실행", 3),
        Sig::Eval => ("코드 평가", 3),
        Sig::Deser => ("역직렬화", 3),
        Sig::Sql => ("문자열로 만든 SQL", 3),
        Sig::RawCopy => ("크기를 확인하지 않는 복사", 2),
        _ => return None,
    })
}

fn list(names: impl IntoIterator<Item = String>, max: usize) -> String {
    let v: Vec<String> = names.into_iter().collect();
    let more = v.len().saturating_sub(max);
    let s = v[..v.len() - more].join(", ");
    if more > 0 { format!("{s} 외 {more}개") } else { s }
}

impl<'a> Diag<'a> {
    fn fname(&self, f: u32) -> String {
        self.p.files[f as usize].label().to_string()
    }

    fn sym_at(&self, s: u32) -> String {
        let y = &self.p.symbols[s as usize];
        format!("{} ({}:{})", self.p.sym_label(s), self.fname(y.file), y.line)
    }

    fn files_of(&self, syms: &[u32]) -> Vec<u32> {
        let mut v: Vec<u32> = syms.iter().map(|&s| self.p.symbols[s as usize].file).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn testy(&self, s: u32) -> bool {
        self.p.symbols[s as usize].has(flags::TEST)
    }

    fn issue(&mut self, kind: IssueKind, sev: u8, score: u32, title: String, detail: String, files: Vec<u32>, syms: Vec<u32>) {
        self.issues.push(Issue { kind, sev: kind.sev(sev), score, title, detail, files, syms, lines: vec![], cut: vec![] });
    }

    /// 방금 만든 진단의 함수들에서 신호가 있는 줄을 적어 둔다.
    fn mark(&mut self, kinds: &[Sig]) {
        let it = self.issues.last_mut().unwrap();
        for s in &it.syms {
            let f = self.p.symbols[*s as usize].file;
            it.lines.extend(self.sigs.get(s).into_iter().flatten().filter(|x| kinds.contains(&x.kind)).map(|x| (f, x.line)));
        }
    }

    fn sig(&self, s: u32, k: Sig) -> Option<&'a Signal> {
        self.sigs.get(&s)?.iter().find(|x| x.kind == k).copied()
    }

    /// 신호 k 가 있는 함수들. 테스트는 뺀다.
    fn with(&self, k: Sig) -> Vec<u32> {
        let mut v: Vec<u32> = self.sigs.iter().filter(|(s, v)| !self.testy(**s) && v.iter().any(|x| x.kind == k)).map(|x| *x.0).collect();
        v.sort_unstable();
        v
    }

    fn build_calls(&mut self) {
        // 클래스를 부르면 생성자가 돈다.
        let mut init: FxHashMap<u32, u32> = FxHashMap::default();
        for (s, y) in self.p.symbols.iter().enumerate() {
            if y.parent != NONE && &*y.name == "__init__" {
                init.insert(y.parent, s as u32);
            }
        }
        for e in self.p.edges.iter().filter(|e| !e.inferred && e.kind == EdgeKind::Call && e.from_sym != NONE && e.to_sym != NONE) {
            let to = init.get(&e.to_sym).copied().unwrap_or(e.to_sym);
            let is_fn = |s: u32| self.p.symbols[s as usize].kind.is_fn();
            if is_fn(e.from_sym) && is_fn(to) {
                self.calls[e.from_sym as usize].push(Call { to, loops: e.loops });
                if e.from_sym != to {
                    self.callers[to as usize].push(e.from_sym);
                }
            }
        }
    }

    fn metrics(&mut self) {
        // 코드 파일만 앞으로 모아 번호를 다시 매긴다.
        let code: Vec<u32> = (0..self.p.files.len() as u32).filter(|&f| self.p.files[f as usize].kind.is_code()).collect();
        let at: FxHashMap<u32, u32> = code.iter().enumerate().map(|(i, &f)| (f, i as u32)).collect();
        let n = code.len();
        let (mut out, mut inc) = (vec![vec![]; n], vec![vec![]; n]);
        for e in self.p.file_edges.iter().filter(|e| e.strong) {
            if let (Some(&a), Some(&b)) = (at.get(&e.from), at.get(&e.to)) {
                out[a as usize].push(b);
                inc[b as usize].push(a);
            }
        }
        let (down, depth) = graph::reach(n, &out);
        let (up, _) = graph::reach(n, &inc);
        for (i, &f) in code.iter().enumerate() {
            self.p.files[f as usize].impact = up[i] - 1;
        }
        // 테스트에서 호출이나 참조로 닿는 함수
        let mut seen: FxHashSet<u32> = (0..self.p.symbols.len() as u32).filter(|&s| self.testy(s)).collect();
        let tested = (!seen.is_empty()).then(|| {
            let mut next: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
            for e in self.p.edges.iter().filter(|e| e.from_sym != NONE && e.to_sym != NONE) {
                next.entry(e.from_sym).or_default().push(e.to_sym);
            }
            // 클래스를 쓰면 그 메서드도 닿은 것으로 본다.
            for (s, y) in self.p.symbols.iter().enumerate().filter(|(_, y)| y.parent != NONE) {
                next.entry(y.parent).or_default().push(s as u32);
            }
            let mut q: Vec<u32> = seen.iter().copied().collect();
            while let Some(s) = q.pop() {
                for &t in next.get(&s).into_iter().flatten() {
                    if seen.insert(t) {
                        q.push(t);
                    }
                }
            }
            let mut hit = vec![false; self.p.files.len()];
            for &s in &seen {
                if !self.testy(s) {
                    hit[self.p.symbols[s as usize].file as usize] = true;
                }
            }
            hit
        });
        let core = graph::sccs(n, &out).iter().map(|c| c.len()).max().unwrap_or(0) as u32;
        self.p.shape = Shape {
            propagation: if n == 0 { 0.0 } else { (down.iter().map(|&x| x as f64).sum::<f64>() / (n * n) as f64) as f32 },
            core,
            depth: depth.iter().copied().max().unwrap_or(0),
            code: n as u32,
            tested: tested.as_ref().map(|h| h.iter().filter(|x| **x).count() as u32),
            commits: self.history.map(|h| h.commits).unwrap_or(0),
        };
        if let Some(hit) = tested {
            self.tested = hit;
        }
    }

    /// from 에서 호출을 따라 goal 을 만족하는 함수까지의 가장 짧은 길
    fn call_path(&self, from: u32, max: usize, goal: impl Fn(u32) -> bool) -> Vec<Vec<u32>> {
        let mut prev: FxHashMap<u32, u32> = FxHashMap::default();
        let mut level = vec![from];
        let mut out = vec![];
        prev.insert(from, NONE);
        for _ in 0..=max {
            let mut next = vec![];
            for v in level {
                if goal(v) {
                    let mut path = vec![v];
                    while prev[path.last().unwrap()] != NONE {
                        path.push(prev[path.last().unwrap()]);
                    }
                    path.reverse();
                    out.push(path);
                }
                for c in &self.calls[v as usize] {
                    if !self.testy(c.to) && !prev.contains_key(&c.to) {
                        prev.insert(c.to, v);
                        next.push(c.to);
                    }
                }
            }
            level = next;
        }
        out
    }

    fn input_to_danger(&mut self) {
        let is_sink = |s: u32| self.sigs.get(&s).is_some_and(|v| v.iter().any(|x| danger(x.kind).is_some()));
        // 받은 값을 돌려주는 함수라면 부른 쪽에서 위험한 호출로 이어질 수 있다.
        let mut best: BTreeMap<u32, (Vec<u32>, u32, &str)> = BTreeMap::new();
        for src in self.with(Sig::Input) {
            let what = &*self.sig(src, Sig::Input).unwrap().what;
            let mut starts = vec![src];
            starts.extend(self.callers[src as usize].iter().copied().filter(|&c| !self.testy(c)));
            // 자기 터미널에서 받은 값은 남이 보낸 값보다 덜 위험하고, 대개 그 자리에서 쓰인다.
            let local = matches!(what, "표준 입력" | "줄 입력");
            if local {
                starts.truncate(1);
            }
            for st in starts {
                for path in self.call_path(st, MAX_HOPS, is_sink) {
                    let sink = *path.last().unwrap();
                    if best.get(&sink).is_none_or(|b| path.len() < b.0.len()) {
                        best.insert(sink, (path, src, what));
                    }
                }
            }
        }
        for (sink, (path, src, what)) in best {
            let mut found: Vec<(&str, u8, &Signal)> =
                self.sigs[&sink].iter().filter_map(|x| danger(x.kind).map(|(n, s)| (n, s, *x))).collect();
            found.sort_by_key(|f| std::cmp::Reverse(f.1));
            let (name, sev, x) = found[0];
            // `scanf("%s", …)` 처럼 받는 호출이 곧 위험한 호출이면 버퍼 항목이 그 줄에서 말한다.
            if x.kind == Sig::RawCopy && self.sigs.get(&sink).into_iter().flatten().any(|i| i.kind == Sig::Input && i.line == x.line) {
                continue;
            }
            let sev = if matches!(what, "표준 입력" | "줄 입력") { sev.min(2) } else { sev };
            let mut steps: Vec<String> = path.iter().map(|&s| self.sym_at(s)).collect();
            if path[0] != src {
                steps.insert(0, format!("{} 가 {what} 을 읽어 돌려줌", self.sym_at(src)));
            } else {
                steps[0] += &format!("  ← {what}");
            }
            let end = steps.len() - 1;
            steps[end] += &format!("  ← {} {}줄", x.what, x.line);
            let mut syms = path;
            if !syms.contains(&src) {
                syms.insert(0, src);
            }
            let title = format!("{what} → {name}: {}", self.sym_at(sink));
            let hops = syms.len() as u32;
            self.issue(IssueKind::InputToDanger, if hops > 4 { sev - 1 } else { sev }, 100 - hops, title, steps.join("\n→ "), self.files_of(&syms), syms);
            self.mark(&[Sig::Input, Sig::Exec, Sig::Eval, Sig::Deser, Sig::Sql, Sig::RawCopy]);
        }
    }

    fn danger_spread(&mut self) {
        let mut groups: Vec<(&str, u8, Vec<Sig>)> = vec![];
        for k in [Sig::Exec, Sig::Eval, Sig::Deser, Sig::Sql, Sig::RawCopy] {
            groups.push((danger(k).unwrap().0, 2, vec![k]));
        }
        groups.push(("unsafe", 2, vec![Sig::Unsafe]));
        for (name, sev, kinds) in groups {
            let syms: Vec<u32> = kinds.iter().flat_map(|&k| self.with(k)).collect();
            let files = self.files_of(&syms);
            if files.len() < 3 {
                continue;
            }
            let detail = list(
                files.iter().map(|&f| {
                    let n = syms.iter().filter(|&&s| self.p.symbols[s as usize].file == f).count();
                    format!("{} (함수 {n}개)", self.fname(f))
                }),
                12,
            );
            // 몇 곳만으로도 검토할 가치가 있지만 많이 흩어졌을 때 더 무겁다.
            let sev = if files.len() >= 8 { sev + 1 } else { sev };
            self.issue(IssueKind::DangerSpread, sev, files.len() as u32, format!("{name}: 파일 {}개에서 직접", files.len()), detail, files, syms);
            self.mark(&kinds);
        }
    }

    fn unsafe_leak(&mut self) {
        let mut by: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for s in self.with(Sig::Unsafe) {
            let c = self.class_of(s);
            if c != NONE {
                by.entry(c).or_default().push(s);
            }
        }
        let mut open: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        for (s, y) in self.p.symbols.iter().enumerate() {
            if y.kind == SymKind::Field && y.parent != NONE && y.has(flags::PUB) && y.has(flags::RAW) {
                open.entry(y.parent).or_default().push(s as u32);
            }
        }
        // unsafe 메서드가 실제로 읽는 필드만 센다.
        let mut uses: FxHashSet<(u32, u32)> = FxHashSet::default();
        for e in self.p.edges.iter().filter(|e| e.from_sym != NONE && e.to_sym != NONE) {
            uses.insert((e.from_sym, e.to_sym));
        }
        for (c, methods) in by {
            let Some(f) = open.get(&c) else { continue };
            let bad: Vec<u32> = f.iter().copied().filter(|&f| methods.iter().any(|&m| uses.contains(&(m, f)))).collect();
            if bad.is_empty() {
                continue;
            }
            let detail = format!(
                "공개된 필드: {}\nunsafe 를 쓰는 메서드: {}",
                list(bad.iter().map(|&s| self.p.symbols[s as usize].name.to_string()), 8),
                list(methods.iter().map(|&s| self.p.symbols[s as usize].name.to_string()), 8)
            );
            let mut syms = vec![c];
            syms.extend(&bad);
            syms.extend(&methods);
            let title = self.sym_at(c);
            self.issue(IssueKind::UnsafeLeak, 2, (bad.len() * methods.len()) as u32, title, detail, self.files_of(&syms), syms);
            self.mark(&[Sig::Unsafe]);
        }
    }

    fn ownership(&mut self) {
        let (a, f) = (self.with(Sig::Alloc), self.with(Sig::Free));
        let free_files: FxHashSet<u32> = self.files_of(&f).into_iter().collect();
        for (file, syms) in self.per_file(a) {
            if free_files.contains(&file) {
                continue;
            }
            // 소멸자가 헤더와 짝인 소스에 있는 경우
            let stem = |f: u32| self.p.files[f as usize].path.rsplit_once('.').map(|x| x.0.to_string());
            if free_files.iter().any(|&g| stem(g) == stem(file)) {
                continue;
            }
            let c = syms.iter().any(|&s| self.sig(s, Sig::Alloc).is_some_and(|x| x.what != "new"));
            // 혼자 돌고 끝나는 프로그램은 끝날 때 함께 정리된다.
            let tool = self.p.files[file as usize].entry && self.p.files[file as usize].fan_in == 0;
            let near: Vec<u32> = self.p.adj[file as usize]
                .iter()
                .map(|&e| &self.p.file_edges[e as usize])
                .map(|e| if e.from == file { e.to } else { e.from })
                .filter(|g| free_files.contains(g))
                .collect();
            let detail = format!(
                "할당하는 함수: {}\n{}",
                list(syms.iter().map(|&s| self.sym_at(s)), 8),
                if near.is_empty() {
                    "이어진 파일 어디에도 해제하는 코드가 없습니다.".to_string()
                } else {
                    format!("해제는 다른 파일에서 합니다: {}", list(near.iter().map(|&f| self.fname(f)), 6))
                }
            );
            let title = format!("{}: 할당 {}곳", self.fname(file), syms.len());
            let mut files = vec![file];
            files.extend(near);
            self.issue(IssueKind::Ownership, if c && !tool { 2 } else { 1 }, syms.len() as u32, title, detail, files, syms);
            self.mark(&[Sig::Alloc]);
        }
    }

    fn swallowed(&mut self) {
        for (f, syms) in self.per_file(self.with(Sig::Swallow)) {
            let reach = syms.iter().map(|&s| self.p.symbols[s as usize].fan_in).max().unwrap_or(0);
            let detail = list(
                syms.iter().map(|&s| {
                    let x = self.sig(s, Sig::Swallow).unwrap();
                    format!("{} {}줄 {} (부르는 곳 {})", self.p.sym_label(s), x.line, x.what, self.p.symbols[s as usize].fan_in)
                }),
                10,
            );
            let title = format!("{}: {}", self.fname(f), list(syms.iter().map(|&s| self.p.sym_label(s)), 3));
            self.issue(IssueKind::Swallowed, if reach >= 5 || syms.len() >= 5 { 2 } else { 1 }, reach + syms.len() as u32, title, detail, vec![f], syms);
            self.mark(&[Sig::Swallow]);
        }
    }

    /// 전역 변수마다 (쓰는 함수, 읽거나 쓰는 함수)
    fn globals(&self) -> BTreeMap<u32, (Vec<u32>, Vec<u32>)> {
        let mut m: BTreeMap<u32, (Vec<u32>, Vec<u32>)> = BTreeMap::new();
        for e in &self.p.edges {
            if e.to_sym == NONE || e.from_sym == NONE || e.kind == EdgeKind::Decl || self.testy(e.from_sym) {
                continue;
            }
            let y = &self.p.symbols[e.to_sym as usize];
            // 매크로 때문에 필드를 전역으로 잘못 읽는 일이 있다.
            // 자바의 바뀔 수 있는 정적 필드와 코틀린 object 의 var 는 전역 변수와 같다.
            let global = y.kind == SymKind::Variable || (y.kind == SymKind::Field && y.has(flags::STATIC) && self.p.files[y.file as usize].kind.is_jvm());
            if !global || y.name.starts_with("m_") || !self.p.symbols[e.from_sym as usize].kind.is_fn() {
                continue;
            }
            let g = m.entry(e.to_sym).or_default();
            g.1.push(e.from_sym);
            let writes = |s: &&Signal| s.kind == Sig::Write && *s.what == *y.name;
            if self.sigs.get(&e.from_sym).is_some_and(|v| v.iter().any(|s| writes(&s))) {
                g.0.push(e.from_sym);
            }
        }
        m.retain(|_, (w, r)| {
            for v in [w, r] {
                v.sort_unstable();
                v.dedup();
            }
            true
        });
        m.retain(|_, (w, _)| !w.is_empty());
        m
    }

    /// 다른 스레드나 인터럽트에서 시작하는 함수
    fn thread_entries(&self) -> Vec<(u32, bool)> {
        let mut out = vec![];
        for s in [self.with(Sig::Spawn), self.with(Sig::Submit)].concat() {
            let names: FxHashSet<&str> =
                self.sigs[&s].iter().filter(|x| matches!(x.kind, Sig::Spawn | Sig::Submit)).flat_map(|x| x.what.split(' ')).collect();
            let f = self.p.symbols[s as usize].file;
            for &i in &self.p.sym_adj[f as usize] {
                let e = &self.p.edges[i as usize];
                if e.from_sym == s && e.to_sym != NONE && !e.inferred {
                    let y = &self.p.symbols[e.to_sym as usize];
                    if y.kind.is_fn() && names.contains(&*y.name) {
                        out.push((e.to_sym, false));
                    }
                }
            }
        }
        for (s, y) in self.p.symbols.iter().enumerate() {
            let isr = y.name.ends_with("_IRQHandler") || &*y.name == "ISR";
            if isr && y.kind.is_fn() && !y.has(flags::DECL) && self.p.files[y.file as usize].kind.is_c_family() {
                out.push((s as u32, true));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn shared_state(&mut self) {
        let globals = self.globals();
        let entries = self.thread_entries();
        let mut on_thread: FxHashMap<u32, (u32, bool)> = FxHashMap::default();
        for &(e, isr) in &entries {
            let mut q = vec![e];
            while let Some(s) = q.pop() {
                if let std::collections::hash_map::Entry::Vacant(v) = on_thread.entry(s) {
                    v.insert((e, isr));
                    q.extend(self.calls[s as usize].iter().map(|c| c.to));
                }
            }
        }
        let safe_type = |g: u32| {
            let t = self.raw[g as usize].ty.as_deref().unwrap_or("").to_lowercase();
            self.p.symbols[g as usize].has(flags::SYNC) || ["atomic", "mutex", "lock", "event", "queue", "semaphore", "local", "condition"].iter().any(|k| t.contains(k))
        };
        let mut shared: Vec<(u32, Vec<u32>, Vec<u32>, u8)> = vec![];
        for (&g, (w, r)) in &globals {
            if safe_type(g) {
                continue;
            }
            let locked = |s: u32| self.sig(s, Sig::Lock).is_some();
            let (a, b): (Vec<u32>, Vec<u32>) = r.iter().copied().partition(|s| on_thread.contains_key(s));
            let writes_inside = w.iter().any(|s| on_thread.contains_key(s));
            let writes_outside = w.iter().any(|s| !on_thread.contains_key(s));
            if a.is_empty() || b.is_empty() || !(writes_inside || writes_outside) {
                continue;
            }
            // 스레드를 띄우기 전에 한 번 채우는 것은 흔하고 안전하다.
            if !writes_inside && w.iter().all(|&s| self.sig(s, Sig::Spawn).is_some() || &*self.p.symbols[s as usize].name == "main") {
                continue;
            }
            if a.iter().chain(&b).all(|&s| locked(s)) {
                continue;
            }
            // 한쪽만 쓰면 값이 늦게 보이는 정도지만, 양쪽이 쓰면 서로 덮어쓴다.
            shared.push((g, a, b, if writes_inside && writes_outside { 3 } else { 2 }));
        }
        for (g, a, b, sev) in shared {
            let (entry, isr) = on_thread[&a[0]];
            let lock = |s: u32| if self.sig(s, Sig::Lock).is_some() { " 잠금 있음" } else { "" };
            let show = |v: &[u32]| list(v.iter().map(|&s| format!("{}{}", self.sym_at(s), lock(s))), 5);
            let detail = format!(
                "{} 에서 도는 쪽: {}\n그 밖에서: {}",
                if isr { format!("인터럽트 {}", self.p.sym_label(entry)) } else { format!("스레드 {}", self.p.sym_label(entry)) },
                show(&a),
                show(&b)
            );
            let py = self.p.files[self.p.symbols[g as usize].file as usize].kind == FileKind::Python;
            let mut syms = vec![g];
            syms.extend(&a);
            syms.extend(&b);
            let title = self.sym_at(g);
            self.issue(IssueKind::ThreadShared, if isr || py { 2 } else { sev }, (a.len() + b.len()) as u32, title, detail, self.files_of(&syms), syms);
        }
        // 전역을 바꾸는 함수가 여럿인 것은 변수를 정의한 파일마다 묶는다.
        let mut by: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (&g, (w, _)) in &globals {
            let home = self.p.symbols[g as usize].file;
            if w.len() >= 2 || w.iter().any(|&s| self.p.symbols[s as usize].file != home) {
                by.entry(home).or_default().push(g);
            }
        }
        for (f, mut gs) in by {
            gs.sort_by_key(|g| std::cmp::Reverse(globals[g].0.len()));
            let writers: FxHashSet<u32> = gs.iter().flat_map(|g| globals[g].0.iter().copied()).collect();
            let far: FxHashSet<u32> = writers.iter().map(|&s| self.p.symbols[s as usize].file).filter(|&x| x != f).collect();
            let sev = if far.len() >= 2 {
                3
            } else if !far.is_empty() || writers.len() >= 5 {
                2
            } else {
                1
            };
            let detail = gs
                .iter()
                .take(8)
                .map(|g| format!("{} ← {}", self.p.sym_label(*g), list(globals[g].0.iter().map(|&s| self.sym_at(s)), 4)))
                .collect::<Vec<_>>()
                .join("\n");
            let title = format!("{}: 전역 {}개를 함수 {}개가 바꿈", self.fname(f), gs.len(), writers.len());
            let mut files = vec![f];
            files.extend(&far);
            files[1..].sort_unstable();
            let score = (writers.len() * (1 + far.len())) as u32;
            self.issue(IssueKind::GlobalState, sev, score, title, detail, files, gs);
        }
    }

    /// 부르는 쪽의 반복문까지 더한 반복 깊이와, 그 깊이를 만든 호출자
    fn heat(&self) -> (Vec<u8>, Vec<u32>) {
        let n = self.calls.len();
        let adj: Vec<Vec<u32>> = self.calls.iter().map(|v| v.iter().map(|c| c.to).collect()).collect();
        let comps = graph::components(n, &adj);
        let mut of = vec![0u32; n];
        for (i, c) in comps.iter().enumerate() {
            for &v in c {
                of[v as usize] = i as u32;
            }
        }
        let (mut heat, mut via) = (vec![0u8; n], vec![NONE; n]);
        // 부르는 쪽부터 본다. 서로 부르는 묶음 안에서는 더하지 않는다.
        for c in comps.iter().rev() {
            let top = c.iter().copied().max_by_key(|&v| heat[v as usize]).unwrap();
            for &v in c {
                if heat[v as usize] < heat[top as usize] {
                    heat[v as usize] = heat[top as usize];
                    via[v as usize] = via[top as usize];
                }
            }
            for &v in c {
                if self.testy(v) {
                    continue;
                }
                for call in &self.calls[v as usize] {
                    let h = heat[v as usize].saturating_add(call.loops).min(6);
                    if of[call.to as usize] != of[v as usize] && h > heat[call.to as usize] {
                        heat[call.to as usize] = h;
                        via[call.to as usize] = v;
                    }
                }
            }
        }
        (heat, via)
    }

    fn hot_cost(&mut self) {
        let (heat, via) = self.heat();
        let mut fns: Vec<u32> = self.sigs.keys().copied().filter(|&s| !self.testy(s) && self.p.symbols[s as usize].kind.is_fn()).collect();
        fns.sort_unstable();
        for s in fns {
            let py = self.p.files[self.p.symbols[s as usize].file as usize].kind == FileKind::Python;
            let mut found: Vec<(u8, u8, &str, &Signal)> = vec![];
            for x in &self.sigs[&s] {
                let d = heat[s as usize].saturating_add(x.loops);
                // (이름, 경고를 시작하는 깊이, 우선 확인으로 올리는 깊이)
                // 한 번이 비싼 것일수록 얕은 반복에서부터 알린다.
                let (name, from, high) = match x.kind {
                    Sig::GpuSync => ("GPU 동기화", 2, 3),
                    Sig::Io => ("입출력", 3, 4),
                    Sig::Lock => ("잠금", 3, 5),
                    Sig::Spawn => ("스레드 생성", 1, 2),
                    Sig::Alloc => ("할당", 2, 3),
                    Sig::Temp => ("임시 할당", 3, if py { 4 } else { 5 }),
                    Sig::Log if !py => ("출력", 4, u8::MAX),
                    _ => continue,
                };
                if d >= from {
                    found.push((d, if d >= high { 3 } else { 2 }, name, x));
                }
            }
            if found.is_empty() {
                continue;
            }
            found.sort_by_key(|f| std::cmp::Reverse((f.1, f.0, f.3.count)));
            let mut path = vec![s];
            while via[*path.last().unwrap() as usize] != NONE && path.len() < 6 {
                path.push(via[*path.last().unwrap() as usize]);
            }
            path.reverse();
            let mut detail = found
                .iter()
                .take(8)
                .map(|(d, _, n, x)| {
                    let what = if x.kind == Sig::Spawn { "" } else { &*x.what };
                    format!("반복 깊이 {d}: {n} {what} ×{} ({}줄)", x.count, x.line)
                })
                .collect::<Vec<_>>()
                .join("\n");
            if path.len() > 1 {
                detail += &format!("\n부르는 길: {}", path.iter().map(|&s| self.p.sym_label(s)).collect::<Vec<_>>().join(" → "));
            }
            let at = self.p.symbols[s as usize].file;
            let lines = found.iter().map(|f| (at, f.3.line)).collect();
            let score = found.iter().map(|f| (f.0 as u32).pow(2) * f.3.count.min(20)).sum();
            let title = format!("{}: {}", self.sym_at(s), found[0].2);
            self.issue(IssueKind::HotCost, found[0].1, score, title, detail, self.files_of(&path), path);
            self.issues.last_mut().unwrap().lines = lines;
        }
    }

    fn memory_order(&mut self, parsed: &[Arc<Parsed>]) {
        for (k, sev, name) in [(Sig::Stride, 2, "첨자 순서가 뒤집힘"), (Sig::PyElem, 2, "파이썬 반복문이 원소를 하나씩 접근")] {
            for s in self.with(k) {
                let v: Vec<&Signal> = self.sigs[&s].iter().filter(|x| x.kind == k).copied().collect();
                let n: u32 = v.iter().map(|x| x.count).sum();
                let deep = v.iter().map(|x| x.loops).max().unwrap_or(0);
                let detail = format!(
                    "{name}, {n}곳, 반복 깊이 {deep}\n{}",
                    list(v.iter().map(|x| format!("{}줄 {}", x.line, x.what)), 6)
                );
                let title = format!("{}: {name}", self.sym_at(s));
                let file = self.p.symbols[s as usize].file;
                self.issue(IssueKind::MemoryOrder, sev, n * deep as u32, title, detail, vec![file], vec![s]);
                self.mark(&[k]);
            }
        }
        // 필드처럼 함수 밖에서 쓰는 것도 있으므로 파일 단위로 센다.
        let mut out = vec![];
        let mut base = 0;
        let mut at: FxHashMap<u32, u32> = FxHashMap::default();
        for (f, n) in self.p.files.iter().enumerate() {
            if n.syms().len() > 0 {
                at.insert(n.sym_start, f as u32);
            }
        }
        for p in parsed {
            let first = base;
            base += p.syms.len() as u32;
            let v: Vec<&Signal> = p.signals.iter().filter(|x| x.kind == Sig::Scatter).collect();
            let Some(&f) = at.get(&first).filter(|_| !v.is_empty()) else { continue };
            if self.p.files[f as usize].test {
                continue;
            }
            let mut by: BTreeMap<&str, u32> = BTreeMap::new();
            for x in &v {
                *by.entry(&x.what).or_default() += x.count;
            }
            let n: u32 = by.values().sum();
            let hot = v.iter().any(|x| x.loops > 0);
            let syms: Vec<u32> = v.iter().filter(|x| x.sym != NONE).map(|x| first + x.sym).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            // 한두 번 쓰는 작은 표는 배치를 따질 일이 아니다.
            if n < 8 && !hot {
                continue;
            }
            let kinds = list(by.iter().map(|(k, n)| format!("{k} ×{n}")), 6);
            out.push((f, n, hot, kinds, syms));
        }
        for (f, n, hot, kinds, syms) in out {
            let title = format!("{}: {kinds}", self.fname(f));
            let detail = list(syms.iter().map(|&s| self.sym_at(s)), 10);
            self.issue(IssueKind::PointerLayout, if n >= 8 || hot { 2 } else { 1 }, n, title, detail, vec![f], syms);
            self.mark(&[Sig::Scatter]);
        }
    }

    fn recursion(&mut self) {
        let adj: Vec<Vec<u32>> =
            self.calls.iter().enumerate().map(|(s, v)| if self.testy(s as u32) { vec![] } else { v.iter().map(|c| c.to).collect() }).collect();
        for comp in graph::sccs(adj.len(), &adj) {
            let title = format!("함수 {}개가 돌아가며 부름: {}", comp.len(), list(comp.iter().map(|&s| self.p.sym_label(s)), 3));
            let start = comp[0];
            let back = adj[start as usize].iter().filter(|t| comp.contains(t)).find_map(|&t| graph::path(t, start, &adj, Some(&comp)));
            let detail = match back {
                Some(p) => format!("{} → {}", self.sym_at(start), p.iter().map(|&s| self.sym_at(s)).collect::<Vec<_>>().join(" → ")),
                None => list(comp.iter().map(|&s| self.sym_at(s)), 8),
            };
            self.issue(IssueKind::Recursion, 2, comp.len() as u32, title, detail, self.files_of(&comp), comp);
        }
        let own: Vec<u32> = (0..adj.len() as u32).filter(|&s| adj[s as usize].contains(&s)).collect();
        for (f, syms) in self.per_file(own) {
            let title = format!("{}: 자기를 부르는 함수 {}개", self.fname(f), syms.len());
            let detail = list(syms.iter().map(|&s| self.sym_at(s)), 12);
            self.issue(IssueKind::Recursion, 1, syms.len() as u32, title, detail, vec![f], syms);
        }
    }

    /// 이력에서 드러나는 결합과, 이력이 없을 때의 대신할 기준
    fn co_change(&mut self) {
        let n = self.p.files.len();
        let mut near: Vec<FxHashSet<u32>> = vec![FxHashSet::default(); n];
        let (mut inc, mut out) = (vec![FxHashSet::default(); n], vec![FxHashSet::default(); n]);
        for e in &self.p.file_edges {
            near[e.from as usize].insert(e.to);
            near[e.to as usize].insert(e.from);
            if e.strong {
                out[e.from as usize].insert(e.to);
                inc[e.to as usize].insert(e.from);
            }
        }
        let code = |f: u32| self.p.files[f as usize].kind.is_code() && !self.p.files[f as usize].test;
        let mut pair: Vec<FxHashMap<u32, u32>> = vec![FxHashMap::default(); n];
        let mut found = vec![];
        if let Some(h) = self.history {
            let ix: FxHashMap<&str, u32> = self.p.files.iter().enumerate().map(|(i, f)| (&*f.path, i as u32)).collect();
            for ((a, b), &c) in &h.pairs {
                let (Some(&x), Some(&y)) = (ix.get(&**a), ix.get(&**b)) else { continue };
                pair[x as usize].insert(y, c);
                pair[y as usize].insert(x, c);
                let least = h.changes.get(a).min(h.changes.get(b)).copied().unwrap_or(0);
                let linked = near[x as usize].contains(&y) || !near[x as usize].is_disjoint(&near[y as usize]) && c < 8;
                if code(x) && code(y) && c >= 4 && c * 2 >= least && !linked {
                    found.push((x, y, c, least));
                }
            }
        }
        found.sort_unstable();
        // 여러 쌍이 한 파일에 모이면 한 건으로 본다.
        let mut u = graph::Union::new(n);
        for &(x, y, ..) in &found {
            u.join(x, y);
        }
        for g in u.groups() {
            let v: Vec<_> = found.iter().filter(|f| g.binary_search(&f.0).is_ok()).collect();
            let top = v.iter().map(|f| f.2).max().unwrap_or(0);
            let detail = list(v.iter().map(|&&(x, y, c, l)| format!("{} ↔ {}: {l}번 가운데 {c}번 함께", self.fname(x), self.fname(y))), 8).replace("함께, ", "함께\n");
            let title = format!("참조 없이 함께 바뀜: {}", list(g.iter().map(|&f| self.fname(f)), 3));
            self.issue(IssueKind::HiddenCoupling, if top >= 8 { 3 } else { 2 }, top * v.len() as u32, title, detail, g, vec![]);
        }
        for f in 0..n as u32 {
            if !self.p.files[f as usize].kind.is_code() {
                continue;
            }
            let i = f as usize;
            let often = |s: &FxHashSet<u32>| s.iter().filter(|g| pair[i].get(g).is_some_and(|&c| c > COCHANGE)).count();
            let (up, down) = (often(&inc[i]), often(&out[i]));
            let name = self.fname(f);
            if inc[i].len() > INTERFACE && up > INTERFACE {
                let changes = self.history.and_then(|h| h.changes.get(&self.p.files[i].path)).copied().unwrap_or(0);
                let mut with: Vec<u32> = inc[i].iter().copied().filter(|g| pair[i].get(g).is_some_and(|&c| c > COCHANGE)).collect();
                with.sort_by_key(|g| (std::cmp::Reverse(pair[i][g]), *g));
                let detail = format!(
                    "{changes}번 바뀌었고, 기대는 파일 {}개 가운데 {up}개가 자주 함께 바뀌었습니다.\n{}",
                    inc[i].len(),
                    list(with.iter().map(|g| format!("{} {}번", self.fname(*g), pair[i][g])), 8)
                );
                let mut files = vec![f];
                files.extend(with);
                self.issue(IssueKind::UnstableInterface, 3, up as u32 * changes, format!("{name} (기대는 파일 {})", inc[i].len()), detail, files, vec![]);
            }
            let by_history = up > CROSSING && down > CROSSING;
            let by_shape = self.history.is_none() && inc[i].len() >= 8 && out[i].len() >= 8;
            if by_history || by_shape {
                let detail = if by_history {
                    format!("쓰는 쪽 {}개 중 {up}개, 쓰이는 쪽 {}개 중 {down}개가 이 파일과 자주 함께 바뀌었습니다.", inc[i].len(), out[i].len())
                } else {
                    format!("{}개 파일이 이 파일을 쓰고, 이 파일은 {}개 파일을 씁니다.", inc[i].len(), out[i].len())
                };
                let detail = format!("{detail}\n고치면 직접 또는 건너서 {}개 파일에 닿습니다.", self.p.files[i].impact);
                let mut files = vec![f];
                let mut rest: Vec<u32> = inc[i].union(&out[i]).copied().collect();
                rest.sort_unstable();
                files.extend(rest);
                let title = format!("{name} (들어옴 {}, 나감 {})", inc[i].len(), out[i].len());
                self.issue(IssueKind::Crossing, if by_history { 3 } else { 2 }, (inc[i].len() * out[i].len()) as u32, title, detail, files, vec![]);
            }
        }
    }

    fn inheritance(&mut self) {
        let mut kids: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (&c, bs) in &self.linked.bases {
            for &b in bs {
                if !self.testy(c) {
                    kids.entry(b).or_default().push(c);
                }
            }
        }
        for v in kids.values_mut() {
            v.sort_unstable();
        }
        let mut knows: FxHashMap<u32, Vec<(u32, u32)>> = FxHashMap::default();
        for e in self.p.edges.iter().filter(|e| !e.inferred && !matches!(e.kind, EdgeKind::Decl | EdgeKind::Inherit)) {
            let (a, b) = (self.class_of(e.from_sym), self.class_of(e.to_sym));
            if a != NONE && b != NONE && a != b && kids.get(&a).is_some_and(|k| k.binary_search(&b).is_ok()) {
                knows.entry(a).or_default().push((b, e.from_sym));
            }
        }
        for (&c, k) in &kids {
            let name = self.p.sym_label(c);
            if let Some(v) = knows.get(&c) {
                let mut known: Vec<u32> = v.iter().map(|x| x.0).collect();
                known.sort_unstable();
                known.dedup();
                let detail = list(v.iter().map(|&(b, s)| format!("{} 에서 {} 를 참조", self.sym_at(s), self.p.sym_label(b))), 6);
                let mut syms = vec![c];
                syms.extend(&known);
                let files = self.files_of(&syms);
                self.issue(IssueKind::Inheritance, if files.len() > 1 { 3 } else { 2 }, 50 + known.len() as u32, format!("부모 {name} 가 자식 {}개를 앎", known.len()), detail, files, syms);
            }
            // 봉인한 클래스 안에 갈래를 모두 적은 것은 enum 과 같다.
            let sealed = k.iter().all(|&s| self.p.symbols[s as usize].parent == c);
            // 트레이트나 순수 인터페이스는 구현이 많은 것이 정상이다.
            if k.len() > MAX_CHILDREN && !sealed && self.p.symbols[c as usize].kind != SymKind::Trait {
                let detail = list(k.iter().map(|&s| self.p.sym_label(s)), 12);
                let mut syms = vec![c];
                syms.extend(k);
                self.issue(IssueKind::Inheritance, 1, k.len() as u32, format!("{name} 의 직접 자식 {}개", k.len()), detail, self.files_of(&syms), syms);
            }
        }
        for &c in self.linked.bases.keys().collect::<std::collections::BTreeSet<_>>() {
            let mut chain = vec![c];
            while let Some(b) = self.linked.bases.get(chain.last().unwrap()).and_then(|b| b.first()).filter(|b| !chain.contains(b)) {
                chain.push(*b);
            }
            if chain.len() > MAX_INHERIT + 1 && !kids.contains_key(&c) {
                let title = format!("{} 까지 상속 {}단계", self.p.sym_label(c), chain.len() - 1);
                let detail = chain.iter().map(|&s| self.p.sym_label(s)).collect::<Vec<_>>().join(" → ");
                self.issue(IssueKind::Inheritance, 2, chain.len() as u32, title, detail, self.files_of(&chain), chain);
            }
        }
    }

    fn big_classes(&mut self) {
        // 같은 클래스 안의 요소끼리 이어진 것
        let mut links: FxHashMap<u32, Vec<(u32, u32)>> = FxHashMap::default();
        for e in &self.p.edges {
            if e.from_sym == NONE || e.to_sym == NONE || e.from_sym == e.to_sym {
                continue;
            }
            let c = self.class_of(e.from_sym);
            if c != NONE && c != e.from_sym && c != e.to_sym && c == self.class_of(e.to_sym) {
                links.entry(c).or_default().push((e.from_sym, e.to_sym));
            }
        }
        let mut members: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for s in 0..self.p.symbols.len() as u32 {
            let y = &self.p.symbols[s as usize];
            // 정의가 따로 있는 선언은 세지 않는다.
            if y.kind == SymKind::Method && !self.testy(s) && !(y.has(flags::DECL) && y.fan_in == 0) {
                let c = self.class_of(s);
                if c != NONE && self.p.symbols[c as usize].kind != SymKind::Trait {
                    members.entry(c).or_default().push(s);
                }
            }
        }
        for (c, m) in members {
            let own = self.p.symbols[c as usize].name.to_string();
            // 생성자는 모든 필드를 만지므로 묶음을 나누는 데 쓰지 않는다.
            let m: Vec<u32> = m
                .into_iter()
                .filter(|&s| {
                    let n = &*self.p.symbols[s as usize].name;
                    !n.starts_with("__") && !n.starts_with('~') && n != own && n != "new" && n != "default" && !n.starts_with("operator")
                })
                .collect();
            let names: FxHashSet<&str> = m.iter().map(|&s| &*self.p.symbols[s as usize].name).collect();
            if names.len() < 8 {
                continue;
            }
            // 트레이트를 여러 개 구현한 타입은 원래 묶음이 나뉜다.
            let entry = m.iter().filter(|&&s| self.p.symbols[s as usize].has(flags::ENTRY)).count();
            let rust = self.p.files[self.p.symbols[c as usize].file as usize].kind == FileKind::Rust;
            let groups = if rust && entry * 2 > m.len() { vec![] } else { self.split(&m, links.get(&c).map(|v| &v[..]).unwrap_or(&[]), (m.len() / 8).max(3)) };
            let count = names.len();
            if groups.len() < 2 && count < 25 {
                continue;
            }
            let mut detail = format!("메서드 {count}개");
            for (i, g) in groups.iter().enumerate().take(5) {
                detail += &format!("\n묶음 {}: {}", i + 1, list(g.iter().map(|&s| self.p.symbols[s as usize].name.to_string()), 8));
            }
            let sev = if groups.len() >= 2 && count >= 15 { 3 } else { 2 };
            let title = if groups.len() >= 2 { format!("{}: 따로 노는 묶음 {}개", self.sym_at(c), groups.len()) } else { self.sym_at(c) };
            let mut syms = vec![c];
            syms.extend(groups.iter().skip(1).flatten());
            self.issue(IssueKind::BigClass, sev, (count * groups.len().max(1)) as u32, title, detail, self.files_of(&[c]), syms);
        }
    }

    /// 서로 이어지지 않은 묶음. min 개보다 작은 것은 뺀다.
    fn split(&self, items: &[u32], links: &[(u32, u32)], min: usize) -> Vec<Vec<u32>> {
        let mut ix: FxHashMap<u32, u32> = items.iter().enumerate().map(|(i, &s)| (s, i as u32)).collect();
        // 필드처럼 묶음에 들지 않지만 다리가 되는 것
        for &(a, b) in links {
            for s in [a, b] {
                let n = ix.len() as u32;
                let y = &self.p.symbols[s as usize];
                if y.kind == SymKind::Field || y.kind == SymKind::Variable {
                    ix.entry(s).or_insert(n);
                }
            }
        }
        let mut u = graph::Union::new(ix.len());
        for (a, b) in links {
            if let (Some(&a), Some(&b)) = (ix.get(a), ix.get(b)) {
                u.join(a, b);
            }
        }
        let mut out: Vec<Vec<u32>> = u
            .groups()
            .into_iter()
            .map(|g| g.into_iter().filter(|&i| (i as usize) < items.len()).map(|i| items[i as usize]).collect::<Vec<_>>())
            .filter(|g| g.len() >= min)
            .collect();
        out.sort_by_key(|g| std::cmp::Reverse(g.len()));
        out
    }

    fn big_files(&mut self) {
        for f in 0..self.p.files.len() as u32 {
            let n = &self.p.files[f as usize];
            if !n.kind.is_code() || n.loc <= MAX_LOC || n.test {
                continue;
            }
            let tops: Vec<u32> = n
                .syms()
                .map(|s| s as u32)
                .filter(|&s| {
                    let y = &self.p.symbols[s as usize];
                    y.parent == NONE && (y.kind.is_fn() || y.kind.is_type()) && !y.has(flags::DECL)
                })
                .collect();
            let top_of = |s: u32| if s == NONE { NONE } else if self.p.symbols[s as usize].parent == NONE { s } else { self.p.symbols[s as usize].parent };
            let mut links: Vec<(u32, u32)> = self.p.sym_adj[f as usize]
                .iter()
                .map(|&i| &self.p.edges[i as usize])
                .filter(|e| e.from == f && e.to == f)
                .map(|e| (top_of(e.from_sym), top_of(e.to_sym)))
                .filter(|(a, b)| *a != NONE && *b != NONE && a != b)
                .collect();
            links.sort_unstable();
            links.dedup();
            // 기록 함수처럼 모두가 쓰는 것은 묶음을 잇는 다리로 치지 않는다.
            let mut used: FxHashMap<u32, usize> = FxHashMap::default();
            for l in &links {
                *used.entry(l.1).or_default() += 1;
            }
            let common = (tops.len() / 8).max(4);
            links.retain(|l| used[&l.1] <= common);
            let groups: Vec<Vec<u32>> = self
                .split(&tops, &links, 3)
                .into_iter()
                .filter(|g| g.iter().map(|&s| self.p.symbols[s as usize].lines()).sum::<u32>() >= 100)
                .collect();
            let (loc, impact) = (n.loc, n.impact);
            let mut detail = format!("코드 {loc}줄, 함수와 타입 {}개, 기대는 파일 {impact}개", tops.len());
            if groups.len() >= 2 {
                for (i, g) in groups.iter().enumerate().take(5) {
                    let lines: u32 = g.iter().map(|&s| self.p.symbols[s as usize].lines()).sum();
                    detail += &format!("\n묶음 {} ({lines}줄): {}", i + 1, list(g.iter().map(|&s| self.p.sym_label(s)), 6));
                }
            }
            let title = format!("{} ({loc}줄{})", self.fname(f), if groups.len() >= 2 { format!(", 따로 노는 묶음 {}개", groups.len()) } else { String::new() });
            let sev = if groups.len() >= 2 && loc >= 2 * MAX_LOC { 3 } else { 2 };
            let syms = if groups.len() >= 2 { groups[1..].concat() } else { vec![] };
            self.issue(IssueKind::BigFile, sev, loc, title, detail, vec![f], syms);
        }
    }

    fn complex_functions(&mut self) {
        for s in 0..self.p.symbols.len() as u32 {
            let y = &self.p.symbols[s as usize];
            if !y.kind.is_fn() || y.has(flags::DECL) || self.testy(s) {
                continue;
            }
            let mut why = vec![];
            let mut sev = 0;
            if y.cognitive >= COMPLEX {
                why.push(format!("인지 복잡도 {}", y.cognitive));
                sev = if y.cognitive >= 60 { 3 } else { 2 };
            }
            if y.params > MAX_PARAMS {
                why.push(format!("인자 {}개", y.params));
                sev = sev.max(1);
            }
            let long = y.lines() > MAX_FN_LINES;
            if long {
                why.push(format!("{}줄", y.lines()));
            }
            if sev == 0 && !long {
                continue;
            }
            if y.nesting >= 6 {
                why.push(format!("중첩 {}단계", y.nesting));
            }
            let (score, file) = (y.cognitive as u32 * 4 + y.lines(), y.file);
            self.issues.push(Issue {
                kind: IssueKind::ComplexFn,
                // 길기만 한 함수는 안정성 목표에서만 알린다.
                sev: [sev.max(long as u8), 0, sev],
                score,
                title: self.sym_at(s),
                detail: why.join(", "),
                files: vec![file],
                syms: vec![s],
                lines: vec![],
                cut: vec![],
            });
        }
    }

    fn untested(&mut self) {
        if self.tested.is_empty() {
            return;
        }
        for f in 0..self.p.files.len() as u32 {
            let n = &self.p.files[f as usize];
            let fns = n.syms().filter(|&s| self.p.symbols[s].kind.is_fn() && !self.p.symbols[s].has(flags::DECL | flags::TEST)).count();
            if !n.kind.is_code() || n.test || self.tested[f as usize] || n.impact < 10 || fns == 0 {
                continue;
            }
            let (impact, loc) = (n.impact, n.loc);
            let title = format!("{} (기대는 파일 {impact}개)", self.fname(f));
            let detail = format!("코드 {loc}줄, 함수 {fns}개. 테스트에서 이어지는 호출이 없습니다.");
            self.issue(IssueKind::Untested, if impact >= 30 { 3 } else { 2 }, impact, title, detail, vec![f], vec![]);
        }
    }

    fn file_cycles(&mut self) {
        let n = self.p.files.len();
        let mut adj = vec![vec![]; n];
        let mut es = vec![];
        for e in self.p.file_edges.iter().filter(|e| e.strong) {
            adj[e.from as usize].push(e.to);
            es.push((e.from, e.to, e.weight));
        }
        let mut id = 0;
        for comp in graph::sccs(n, &adj) {
            let stem = |f: u32| {
                let p = &*self.p.files[f as usize].path;
                p.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or_default()
            };
            let c_pair = self.p.files[comp[0] as usize].kind.is_c_family()
                && comp.iter().all(|&f| stem(f).rsplit('/').next() == stem(comp[0]).rsplit('/').next());
            // foo.h 와 foo.c 는 한 모듈이다.
            if c_pair {
                continue;
            }
            for &f in &comp {
                self.p.files[f as usize].cycle = id;
            }
            id += 1;
            let cut = graph::feedback(&comp, &es);
            let mut detail = String::new();
            if let Some(&(a, b, _)) = cut.first() {
                if let Some(path) = graph::path(b, a, &adj, Some(&comp)) {
                    let s: Vec<String> = path.iter().map(|&f| self.fname(f)).collect();
                    detail = format!("{} → {} → …", self.fname(a), s.join(" → "));
                }
                detail += &format!(
                    "\n끊을 후보: {}",
                    list(cut.iter().map(|c| format!("{} → {} (참조 {})", self.fname(c.0), self.fname(c.1), c.2)), 4)
                );
            }
            // 자바는 한 패키지의 클래스들이 서로를 아는 것이 보통이다.
            let first = &self.p.files[comp[0] as usize];
            let near = first.kind.is_jvm() && comp.iter().all(|&f| self.p.files[f as usize].dir == first.dir);
            let rust = first.kind == FileKind::Rust || near;
            // 타입만 주고받는 import 는 실행할 때 사라진다.
            let erased = first.kind.is_script() && {
                let mut real: FxHashMap<(u32, u32), bool> = FxHashMap::default();
                for e in self.p.edges.iter().filter(|e| e.from != e.to && e.from_sym != NONE && e.to_sym != NONE && self.p.files[e.from as usize].cycle == id - 1) {
                    let y = &self.p.symbols[e.to_sym as usize];
                    let k = if y.parent == NONE { y.kind } else { self.p.symbols[y.parent as usize].kind };
                    *real.entry((e.from, e.to)).or_default() |= !matches!(k, SymKind::Trait | SymKind::Alias);
                }
                let mut left = vec![vec![]; n];
                for &(a, b, _) in es.iter().filter(|e| real.get(&(e.0, e.1)).copied().unwrap_or(true)) {
                    left[a as usize].push(b);
                }
                !graph::sccs(n, &left).iter().any(|c| c.iter().any(|f| comp.contains(f)))
            };
            if erased {
                detail += "\n타입만 오가는 순환이라 실행 순서에는 문제가 없습니다.";
            }
            self.issues.push(Issue {
                kind: IssueKind::FileCycle,
                // Rust 는 크레이트 안의 모듈 순환을 허용하고 흔히 쓴다.
                sev: IssueKind::FileCycle.sev(if erased { 1 } else if rust { 2 } else { 3 }),
                score: comp.len() as u32,
                title: format!("파일 {}개가 순환: {}", comp.len(), list(comp.iter().map(|&f| self.fname(f)), 3)),
                detail,
                files: comp,
                syms: vec![],
                lines: vec![],
                cut: cut.iter().map(|c| (c.0, c.1)).collect(),
            });
        }
        let p = &mut *self.p;
        for e in &mut p.file_edges {
            let (a, b) = (p.files[e.from as usize].cycle, p.files[e.to as usize].cycle);
            e.in_cycle = e.strong && a != NONE && a == b;
        }
    }

    fn dir_cycles(&mut self) {
        let mut w: FxHashMap<(u32, u32), u32> = FxHashMap::default();
        for e in self.p.file_edges.iter().filter(|e| e.strong) {
            let (a, b) = (self.p.files[e.from as usize].dir, self.p.files[e.to as usize].dir);
            if a != b {
                *w.entry((a, b)).or_default() += e.weight;
            }
        }
        let n = self.p.dirs.len();
        let mut adj = vec![vec![]; n];
        let mut es: Vec<_> = w.into_iter().map(|((a, b), w)| (a, b, w)).collect();
        es.sort_unstable();
        for &(a, b, _) in &es {
            adj[a as usize].push(b);
        }
        for comp in graph::sccs(n, &adj) {
            let name = |d: u32| {
                let s = &*self.p.dirs[d as usize].path;
                if s.is_empty() { "(루트)".to_string() } else { s.to_string() }
            };
            // 부모 폴더와 자식 폴더 사이의 왕복은 흔하므로 가볍게 본다.
            let nested = comp.iter().all(|&d| {
                let top = &*self.p.dirs[comp[0] as usize].path;
                self.p.dirs[d as usize].path.starts_with(top)
            });
            let cut = graph::feedback(&comp, &es);
            let cut_set: FxHashSet<(u32, u32)> = cut.iter().map(|c| (c.0, c.1)).collect();
            let inside: FxHashSet<u32> = comp.iter().copied().collect();
            let mut files = vec![];
            let mut cut_files = vec![];
            for e in self.p.file_edges.iter().filter(|e| e.strong) {
                let (a, b) = (self.p.files[e.from as usize].dir, self.p.files[e.to as usize].dir);
                if a != b && inside.contains(&a) && inside.contains(&b) {
                    files.extend([e.from, e.to]);
                    if cut_set.contains(&(a, b)) {
                        cut_files.push((e.from, e.to));
                    }
                }
            }
            files.sort_unstable();
            files.dedup();
            let detail = format!(
                "끊을 후보: {}\n관련 파일 간선 {}개",
                list(cut.iter().map(|c| format!("{} → {} (참조 {})", name(c.0), name(c.1), c.2)), 4),
                cut_files.len()
            );
            self.issues.push(Issue {
                kind: IssueKind::DirCycle,
                sev: IssueKind::DirCycle.sev(if nested { 1 } else { 2 }),
                score: comp.len() as u32,
                title: format!("폴더 {}개가 순환: {}", comp.len(), list(comp.iter().map(|&d| name(d)), 3)),
                detail,
                files,
                syms: vec![],
                lines: vec![],
                cut: cut_files,
            });
        }
    }

    /// 심볼이 속한 가장 가까운 타입
    fn class_of(&self, s: u32) -> u32 {
        if s == NONE {
            return NONE;
        }
        let y = &self.p.symbols[s as usize];
        if y.kind.is_type() {
            s
        } else if y.parent != NONE {
            y.parent
        } else {
            self.linked.owners.get(&s).copied().unwrap_or(NONE)
        }
    }

    fn type_cycles(&mut self) {
        let n = self.p.symbols.len();
        let mut w: FxHashMap<(u32, u32), u32> = FxHashMap::default();
        for e in self.p.edges.iter().filter(|e| !e.inferred && e.kind != EdgeKind::Decl) {
            let (a, b) = (self.class_of(e.from_sym), self.class_of(e.to_sym));
            if a != NONE && b != NONE && a != b {
                *w.entry((a, b)).or_default() += e.count;
            }
        }
        let mut adj = vec![vec![]; n];
        let mut es: Vec<_> = w.into_iter().map(|((a, b), w)| (a, b, w)).collect();
        es.sort_unstable();
        for &(a, b, _) in &es {
            adj[a as usize].push(b);
        }
        for comp in graph::sccs(n, &adj) {
            let cut = graph::feedback(&comp, &es);
            let files = self.files_of(&comp);
            self.issues.push(Issue {
                kind: IssueKind::TypeCycle,
                sev: IssueKind::TypeCycle.sev(if files.len() > 1 { 2 } else { 1 }),
                score: comp.len() as u32,
                title: format!("타입 {}개가 서로 의존: {}", comp.len(), list(comp.iter().map(|&s| self.p.sym_label(s)), 3)),
                detail: format!(
                    "끊을 후보: {}",
                    list(cut.iter().map(|c| format!("{} → {} (참조 {})", self.p.sym_label(c.0), self.p.sym_label(c.1), c.2)), 4)
                ),
                files,
                syms: comp,
                lines: vec![],
                cut: vec![],
            });
        }
    }

    /// 타입마다 (메서드 이름, 필드 수)
    fn class_members(&self) -> FxHashMap<u32, (Vec<&str>, u32)> {
        let mut m: FxHashMap<u32, (Vec<&str>, u32)> = FxHashMap::default();
        for s in 0..self.p.symbols.len() as u32 {
            let y = &self.p.symbols[s as usize];
            let c = if y.kind.is_type() { NONE } else { self.class_of(s) };
            if c == NONE {
                continue;
            }
            let e = m.entry(c).or_default();
            match y.kind {
                SymKind::Method => e.0.push(&y.name),
                SymKind::Field => e.1 += 1,
                _ => {}
            }
        }
        for (v, _) in m.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        m
    }

    fn clones(&mut self) {
        const BANDS: usize = 6;
        let cand: Vec<u32> = (0..self.raw.len() as u32)
            .filter(|&s| !self.testy(s) && self.raw[s as usize].shape.is_some())
            .collect();
        let shape = |i: u32| self.raw[cand[i as usize] as usize].shape.as_ref().unwrap();
        let mut u = graph::Union::new(cand.len());
        let mut exact: FxHashMap<u64, u32> = FxHashMap::default();
        for i in 0..cand.len() as u32 {
            if shape(i).tokens >= 50 {
                match exact.get(&shape(i).hash) {
                    Some(&j) => u.join(i, j),
                    None => {
                        exact.insert(shape(i).hash, i);
                    }
                }
            }
        }
        let rows = parse::MINHASH / BANDS;
        for b in 0..BANDS {
            let mut buckets: FxHashMap<&[u32], Vec<u32>> = FxHashMap::default();
            for i in 0..cand.len() as u32 {
                if shape(i).tokens >= 80 {
                    buckets.entry(&shape(i).min[b * rows..(b + 1) * rows]).or_default().push(i);
                }
            }
            for v in buckets.values() {
                for (k, &i) in v.iter().enumerate() {
                    // 같은 칸에 아주 많이 모이면 가까운 것끼리만 견준다.
                    for &j in v[k + 1..].iter().take(40) {
                        if u.find(i) == u.find(j) {
                            continue;
                        }
                        let (a, c) = (shape(i), shape(j));
                        let (lo, hi) = (a.tokens.min(c.tokens), a.tokens.max(c.tokens));
                        let same = a.min.iter().zip(&c.min).filter(|(x, y)| x == y).count();
                        if lo * 5 >= hi * 4 && same * 5 >= parse::MINHASH * 4 {
                            u.join(i, j);
                        }
                    }
                }
            }
        }
        // 같은 파일들 사이에 겹치는 함수가 여럿이면 파일 복사로 보고 한 건으로 묶는다.
        let mut by_files: FxHashMap<Vec<u32>, Vec<(Vec<u32>, u32)>> = FxHashMap::default();
        for g in u.groups() {
            let tokens = g.iter().map(|&i| shape(i).tokens).max().unwrap_or(0);
            let syms: Vec<u32> = g.iter().map(|&i| cand[i as usize]).collect();
            by_files.entry(self.files_of(&syms)).or_default().push((syms, tokens));
        }
        for (files, groups) in by_files {
            if files.len() > 1 && groups.len() >= 3 {
                let tokens: u32 = groups.iter().map(|g| g.1 * (g.0.len() as u32 - 1)).sum();
                self.issues.push(Issue {
                    kind: IssueKind::CloneFn,
                    sev: IssueKind::CloneFn.sev(3),
                    score: tokens,
                    title: format!("{}: 같은 함수 {}종류", list(files.iter().map(|&f| self.fname(f)), 3), groups.len()),
                    detail: format!(
                        "파일 사이에 복사된 함수: {}",
                        list(groups.iter().map(|g| self.p.sym_label(g.0[0])), 8)
                    ),
                    files,
                    syms: groups.into_iter().flat_map(|g| g.0).collect(),
                    lines: vec![],
                    cut: vec![],
                });
                continue;
            }
            for (syms, tokens) in groups {
                let n = syms.len() as u32;
                self.issues.push(Issue {
                    kind: IssueKind::CloneFn,
                    sev: IssueKind::CloneFn.sev(if tokens >= 150 || n >= 4 { 2 } else { 1 }),
                    score: tokens * (n - 1),
                    title: format!("함수 {}개의 구조가 같음: {}", n, list(syms.iter().map(|&s| self.p.sym_label(s)), 3)),
                    detail: format!(
                        "{}",
                        list(syms.iter().map(|&s| self.sym_at(s)), 8)
                    ),
                    files: files.clone(),
                    syms,
                    lines: vec![],
                    cut: vec![],
                });
            }
        }
    }

    fn param_clumps(&mut self) {
        let mut combos: FxHashMap<[&str; 4], Vec<u32>> = FxHashMap::default();
        for (s, r) in self.raw.iter().enumerate() {
            if !r.kind.is_fn() || self.testy(s as u32) || r.flags & flags::DECL != 0 {
                continue;
            }
            let mut n: Vec<&str> = r
                .param_names
                .iter()
                .map(|p| p.as_str())
                .filter(|p| !(p.len() == 2 && p.as_bytes()[1].is_ascii_digit()))
                .filter(|p| !p.is_empty() && *p != "args" && *p != "kwargs" && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
                .collect();
            n.sort_unstable();
            n.dedup();
            if n.len() < 4 || n.len() > 12 {
                continue;
            }
            for a in 0..n.len() {
                for b in a + 1..n.len() {
                    for c in b + 1..n.len() {
                        for d in c + 1..n.len() {
                            combos.entry([n[a], n[b], n[c], n[d]]).or_default().push(s as u32);
                        }
                    }
                }
            }
        }
        let mut sets: FxHashMap<Vec<u32>, FxHashSet<&str>> = FxHashMap::default();
        for (k, v) in combos {
            // 이름이 같은 함수끼리는 재정의일 가능성이 크다.
            let names: FxHashSet<&str> = v.iter().map(|&s| &*self.p.symbols[s as usize].name).collect();
            if v.len() >= 3 && names.len() >= 2 {
                sets.entry(v).or_default().extend(k);
            }
        }
        let mut sets: Vec<_> = sets.into_iter().collect();
        sets.sort_by_key(|(f, n)| (std::cmp::Reverse(f.len() * n.len()), f.clone()));
        let mut covered: FxHashSet<u32> = FxHashSet::default();
        for (syms, names) in sets {
            if syms.iter().filter(|s| covered.contains(s)).count() * 2 > syms.len() {
                continue;
            }
            covered.extend(&syms);
            let mut names: Vec<&str> = names.into_iter().collect();
            names.sort_unstable();
            self.issues.push(Issue {
                kind: IssueKind::ParamClump,
                sev: IssueKind::ParamClump.sev(if syms.len() >= 5 { 2 } else { 1 }),
                score: (syms.len() * names.len()) as u32,
                title: format!("인자 {}개가 함수 {}개에 함께 나옴", names.len(), syms.len()),
                detail: format!(
                    "{}\n{}",
                    names.join(", "),
                    list(syms.iter().map(|&s| self.sym_at(s)), 8)
                ),
                files: self.files_of(&syms),
                syms,
                lines: vec![],
                cut: vec![],
            });
        }
    }

    fn similar_classes(&mut self) {
        let members = self.class_members();
        let mut classes: Vec<(u32, Vec<&str>)> = members
            .into_iter()
            .map(|(c, (m, _))| {
                let own = self.p.symbols[c as usize].name.to_string();
                (c, m.into_iter().filter(|n| !n.starts_with("__") && !n.starts_with('~') && !n.starts_with("operator") && *n != own && *n != "new").collect())
            })
            .filter(|(c, m): &(u32, Vec<&str>)| m.len() >= 3 && !self.testy(*c))
            .collect();
        classes.sort_unstable();
        let mut index: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for (i, (_, m)) in classes.iter().enumerate() {
            for n in m {
                index.entry(n).or_default().push(i);
            }
        }
        let mut shared: FxHashMap<(usize, usize), usize> = FxHashMap::default();
        for v in index.values().filter(|v| v.len() <= 60) {
            for (k, &a) in v.iter().enumerate() {
                for &b in &v[k + 1..] {
                    *shared.entry((a, b)).or_default() += 1;
                }
            }
        }
        let bases = |c: u32| self.linked.bases.get(&c).map(|v| &v[..]).unwrap_or(&[]);
        let mut u = graph::Union::new(classes.len());
        for (&(a, b), &n) in &shared {
            let (ca, cb) = (classes[a].0, classes[b].0);
            let related = bases(ca).contains(&cb)
                || bases(cb).contains(&ca)
                || bases(ca).iter().any(|x| bases(cb).contains(x))
                // 라이브러리의 같은 부모를 상속해 이름이 겹치는 경우 (forward, on_event 등)
                || self.raw[ca as usize].bases.iter().any(|x| self.raw[cb as usize].bases.contains(x));
            let total = classes[a].1.len() + classes[b].1.len() - n;
            if n >= 3 && n * 2 >= total && !related {
                u.join(a as u32, b as u32);
            }
        }
        let mut out = vec![];
        for g in u.groups() {
            let syms: Vec<u32> = g.iter().map(|&i| classes[i as usize].0).collect();
            let mut common = classes[g[0] as usize].1.clone();
            for &i in &g[1..] {
                common.retain(|n| classes[i as usize].1.contains(n));
            }
            out.push(Issue {
                kind: IssueKind::SimilarClass,
                sev: IssueKind::SimilarClass.sev(if g.len() >= 3 { 2 } else { 1 }),
                score: (g.len() * common.len().max(1)) as u32,
                title: format!("닮은 클래스 {}개: {}", g.len(), list(syms.iter().map(|&s| self.p.sym_label(s)), 3)),
                detail: format!(
                    "공통 메서드: {}",
                    if common.is_empty() { "(쌍마다 다름)".into() } else { list(common.iter().map(|s| s.to_string()), 8) }
                ),
                files: self.files_of(&syms),
                syms,
                lines: vec![],
                cut: vec![],
            });
        }
        self.issues.extend(out);
    }

    fn per_file(&self, syms: Vec<u32>) -> Vec<(u32, Vec<u32>)> {
        let mut m: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
        for s in syms {
            m.entry(self.p.symbols[s as usize].file).or_default().push(s);
        }
        m.into_iter().collect()
    }

    fn passthrough(&mut self) {
        let v = (0..self.p.symbols.len() as u32)
            .filter(|&s| {
                let y = &self.p.symbols[s as usize];
                y.has(flags::PASSTHROUGH) && !y.has(flags::ENTRY | flags::TEST)
            })
            .collect();
        for (f, syms) in self.per_file(v) {
            self.issues.push(Issue {
                kind: IssueKind::Passthrough,
                sev: IssueKind::Passthrough.sev(1),
                score: syms.len() as u32,
                title: format!("{}: {}", self.fname(f), list(syms.iter().map(|&s| self.p.sym_label(s)), 3)),
                detail: list(syms.iter().map(|&s| self.sym_at(s)), 12),
                files: vec![f],
                syms,
                lines: vec![],
                cut: vec![],
            });
        }
    }

    fn dead_code(&mut self, parsed: &[Arc<Parsed>]) {
        let mut used: FxHashSet<&str> = FxHashSet::default();
        for p in parsed {
            for r in &p.refs {
                match &r.target {
                    Target::Name(n) | Target::Member(_, n) => {
                        used.insert(n);
                    }
                    Target::Path(v) => used.extend(v.iter().map(|s| s.as_str())),
                }
            }
            used.extend(p.words.iter().map(|s| s.as_str()));
            for i in &p.imports {
                used.extend(i.item.iter().map(|s| s.as_str()));
                used.extend(i.path.iter().map(|s| s.as_str()));
            }
            for s in &p.syms {
                used.extend(s.bases.iter().filter_map(|b| b.rsplit("::").next()));
            }
        }
        // 밖에서 온 클래스를 물려받으면 그쪽이 이름으로 부를 수 있다.
        let open = |mut c: u32| {
            for _ in 0..8 {
                let known = self.linked.bases.get(&c);
                if self.raw[c as usize].bases.len() > known.map_or(0, |b| b.len()) {
                    return true;
                }
                match known.and_then(|b| b.first()) {
                    Some(&b) => c = b,
                    None => return false,
                }
            }
            false
        };
        let mains: FxHashSet<u32> = self.p.symbols.iter().filter(|y| &*y.name == "main" && y.parent != NONE).map(|y| y.parent).collect();
        let v = (0..self.p.symbols.len() as u32)
            .filter(|&s| {
                let y = &self.p.symbols[s as usize];
                let r = self.raw[s as usize];
                let kind = self.p.files[y.file as usize].kind;
                // 앱의 시작점이나 화면 클래스는 설정 파일에 적은 이름으로 불린다.
                let hooked = (kind.is_script() || kind.is_jvm()) && y.parent != NONE && open(y.parent) || kind.is_jvm() && y.kind.is_type() && (open(s) || mains.contains(&s));
                let rust_pub = y.has(flags::PUB) && self.p.files[y.file as usize].kind == FileKind::Rust;
                (y.kind.is_fn() || y.kind.is_type() || (y.kind == SymKind::Variable && y.parent == NONE))
                    && !y.has(flags::ENTRY | flags::TEST | flags::DECL)
                    && !rust_pub
                    && !hooked
                    && !y.name.starts_with('(')
                    // 자바와 코틀린의 native 함수는 이 이름으로 이어진다.
                    && !y.name.starts_with("Java_")
                    // import 도 export 도 없는 스크립트의 함수는 HTML 이 부를 수 있다.
                    && !(kind == FileKind::Js && !y.has(flags::PUB) && y.parent == NONE && parsed[y.file as usize].imports.is_empty())
                    && y.fan_in == 0
                    && !used.contains(&*y.name)
                    && !r.aliases.iter().any(|a| used.contains(a.as_str()))
            })
            .collect();
        for (f, syms) in self.per_file(v) {
            let lines: u32 = syms.iter().map(|&s| self.p.symbols[s as usize].lines()).sum();
            self.issues.push(Issue {
                kind: IssueKind::DeadCode,
                sev: IssueKind::DeadCode.sev(1),
                score: lines,
                title: format!("{}: {}", self.fname(f), list(syms.iter().map(|&s| self.p.sym_label(s)), 3)),
                detail: format!(
                    "{}개, 약 {}줄",
                    syms.len(),
                    lines
                ),
                files: vec![f],
                syms,
                lines: vec![],
                cut: vec![],
            });
        }
    }

    fn unused_resources(&mut self) {
        let mut by: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
        for (i, f) in self.p.files.iter().enumerate() {
            if matches!(f.kind, FileKind::Image | FileKind::Media) && f.fan_in == 0 {
                by.entry(f.dir).or_default().push(i as u32);
            }
        }
        for (d, files) in by {
            let count: u32 = files.iter().map(|&f| self.p.files[f as usize].bundle.max(1)).sum();
            let size: u64 = files.iter().map(|&f| self.p.files[f as usize].size).sum();
            let dir = &*self.p.dirs[d as usize].path;
            self.issues.push(Issue {
                kind: IssueKind::UnusedResource,
                sev: IssueKind::UnusedResource.sev(1),
                score: (size >> 10).min(u32::MAX as u64) as u32,
                title: format!("{}: {}개, {}", if dir.is_empty() { "(루트)" } else { dir }, count, human(size)),
                detail: list(files.iter().map(|&f| self.fname(f)), 12),
                files,
                syms: vec![],
                lines: vec![],
                cut: vec![],
            });
        }
    }
}
