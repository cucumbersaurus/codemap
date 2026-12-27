//! 파일을 읽을 때 찾아 둔 결함을 진단으로 바꾸고, 여러 파일을 봐야 드러나는 것(잠금 순서, 되풀이된 갈래)을 마저 찾는다.
use super::*;

/// 파일마다의 재료를 전체 번호로 바꿔 훑는다.
struct Part<'a> {
    file: u32,
    base: u32,
    facts: &'a parse::Facts,
}

impl Part<'_> {
    fn sym(&self, s: u32) -> u32 {
        if s == NONE { NONE } else { self.base + s }
    }
}

impl<'a> Diag<'a> {
    fn parts<'b>(&self, parsed: &'b [Arc<Parsed>]) -> Vec<Part<'b>> {
        let mut at: FxHashMap<u32, u32> = FxHashMap::default();
        let mut bare: Vec<u32> = vec![];
        for (f, n) in self.p.files.iter().enumerate() {
            if n.syms().len() > 0 {
                at.insert(n.sym_start, f as u32);
            } else if n.kind.is_code() {
                bare.push(f as u32);
            }
        }
        // 심볼이 없는 코드 파일은 순서대로 짝을 맞춘다.
        let mut bare = bare.into_iter();
        let mut base = 0;
        let mut out = vec![];
        for p in parsed {
            let first = base;
            base += p.syms.len() as u32;
            let file = if p.syms.is_empty() {
                if p.loc == 0 && p.facts.spots.is_empty() {
                    None
                } else {
                    bare.by_ref().find(|&f| self.p.files[f as usize].loc == p.loc)
                }
            } else {
                at.get(&first).copied()
            };
            if let Some(file) = file.filter(|&f| !self.p.files[f as usize].test) {
                out.push(Part { file, base: first, facts: &p.facts });
            }
        }
        out
    }

    /// s 가 부르는 이름 name 의 함수. 확실한 호출이 없으면 이름만으로 추정한 것도 본다.
    fn callee(&self, s: u32, name: &str) -> Vec<u32> {
        let f = self.p.symbols[s as usize].file;
        let mut out: Vec<u32> = self.p.sym_adj[f as usize]
            .iter()
            .map(|&i| &self.p.edges[i as usize])
            .filter(|e| e.from_sym == s && e.to_sym != NONE && e.kind == EdgeKind::Call && !e.inferred && *self.p.symbols[e.to_sym as usize].name == *name)
            .map(|e| e.to_sym)
            .collect();
        // 헤더의 선언으로 이어졌으면 본문을 찾는다.
        for t in out.clone() {
            if self.p.symbols[t as usize].has(flags::DECL) {
                let g = self.p.symbols[t as usize].file;
                out.extend(self.p.sym_adj[g as usize].iter().map(|&i| &self.p.edges[i as usize]).filter(|e| e.kind == EdgeKind::Decl && e.from_sym == t).map(|e| e.to_sym));
                out.extend(self.p.sym_adj[g as usize].iter().map(|&i| &self.p.edges[i as usize]).filter(|e| e.kind == EdgeKind::Decl && e.to_sym == t).map(|e| e.from_sym));
            }
        }
        out.retain(|&t| t != NONE);
        out
    }

    pub(super) fn spots(&mut self, parsed: &[Arc<Parsed>]) {
        // (항목, 파일, 함수) 마다 하나로 묶는다.
        let mut by: BTreeMap<(IssueKind, u32, u32), Vec<&parse::Spot>> = BTreeMap::new();
        let mut makers: FxHashMap<(IssueKind, u32, u32), Vec<u32>> = FxHashMap::default();
        for p in self.parts(parsed) {
            for x in &p.facts.spots {
                let s = p.sym(x.sym);
                if s != NONE && self.testy(s) {
                    continue;
                }
                // 빌드할 때만 도는 코드는 멈추는 것이 곧 알리는 것이다.
                let path = &self.p.files[p.file as usize].path;
                if x.kind == IssueKind::PanicPath && path.split('/').any(|d| matches!(d, "build" | "build.rs" | "benches" | "examples")) {
                    continue;
                }
                let key = (x.kind, p.file, if x.kind.by_file() { NONE } else { s });
                if let Some(name) = &x.need {
                    if s == NONE {
                        continue;
                    }
                    let want = if x.need_async { flags::ASYNC } else { flags::NULLABLE };
                    let from: Vec<u32> = self.callee(s, name).into_iter().filter(|&t| self.p.symbols[t as usize].has(want)).collect();
                    if from.is_empty() {
                        continue;
                    }
                    makers.entry(key).or_default().extend(from);
                }
                by.entry(key).or_default().push(x);
            }
        }
        for ((kind, file, s), mut v) in by {
            v.sort_by_key(|x| x.line);
            let sev = v.iter().map(|x| x.sev).max().unwrap_or(1);
            let worst = v.iter().find(|x| x.sev == sev).unwrap();
            let mut detail = list_lines(v.iter().map(|x| format!("{}줄: {}", x.line, x.what)), 10);
            let mut syms: Vec<u32> = vec![];
            let mut files = vec![file];
            let title = if s == NONE {
                format!("{}: {}", self.fname(file), if v.len() > 1 { format!("{}곳", v.len()) } else { worst.what.clone() })
            } else {
                syms.push(s);
                format!("{}: {}", self.sym_at(s), worst.what)
            };
            if let Some(mut m) = makers.remove(&(kind, file, s)) {
                m.sort_unstable();
                m.dedup();
                let what = if v.iter().any(|x| x.need_async) { "async 함수" } else { "널이나 None 을 돌려주는 쪽" };
                detail += &format!("\n{what}: {}", list(m.iter().map(|&t| self.sym_at(t)), 4));
                files.extend(self.files_of(&m).into_iter().filter(|f| *f != file));
                syms.extend(m);
            }
            let used = if s == NONE { 0 } else { self.p.symbols[s as usize].fan_in };
            let lines = v.iter().map(|x| (file, x.line)).collect();
            self.issue(kind, sev, v.len() as u32 * 4 + used.min(40), title, detail, files, syms);
            self.issues.last_mut().unwrap().lines = lines;
        }
    }

    /// 두 함수가 같은 잠금 둘을 반대 순서로 잡거나, 쥔 잠금을 부른 함수에서 다시 잡는다.
    pub(super) fn lock_order(&mut self, parsed: &[Arc<Parsed>]) {
        let parts = self.parts(parsed);
        let again: FxHashSet<&str> = parts.iter().flat_map(|p| p.facts.reentrant.iter().map(|s| s.as_str())).collect();
        // 흔한 이름은 클래스나 파일이 다르면 다른 잠금이다.
        let id = |me: &Self, s: u32, name: &str| -> String {
            let c = me.class_of(s);
            let own = if c != NONE { format!("{}.", me.p.symbols[c as usize].name) } else { String::new() };
            let common = matches!(name.trim_matches('_').trim_start_matches("m_"), "lock" | "mutex" | "mtx" | "mu" | "m" | "guard" | "inner" | "state");
            if common && own.is_empty() { format!("{}:{name}", me.fname(me.p.symbols[s as usize].file)) } else if common { format!("{own}{name}") } else { name.to_string() }
        };
        // 함수마다 스스로 잡는 잠금
        let mut takes: FxHashMap<u32, Vec<(String, u32)>> = FxHashMap::default();
        for p in &parts {
            for h in p.facts.held.iter().filter(|h| h.sym != NONE) {
                takes.entry(p.sym(h.sym)).or_default().push((id(self, p.sym(h.sym), &h.lock), h.line));
                if !h.call {
                    takes.entry(p.sym(h.sym)).or_default().push((id(self, p.sym(h.sym), &h.what), h.line));
                }
            }
        }
        for p in &parts {
            for &(s, line, ref name) in &p.facts.locks {
                if s != NONE {
                    takes.entry(p.sym(s)).or_default().push((id(self, p.sym(s), name), line));
                }
            }
        }
        // (쥔 것, 이어서 잡는 것) → (함수, 줄, 거친 함수들)
        let mut order: BTreeMap<(String, String), Vec<(u32, u32, Vec<u32>)>> = BTreeMap::new();
        for p in &parts {
            for h in p.facts.held.iter().filter(|h| h.sym != NONE) {
                let s = p.sym(h.sym);
                if self.testy(s) {
                    continue;
                }
                let a = id(self, s, &h.lock);
                if !h.call {
                    order.entry((a, id(self, s, &h.what))).or_default().push((s, h.line, vec![]));
                    continue;
                }
                let mut seen: FxHashSet<u32> = FxHashSet::default();
                let mut q: Vec<(u32, Vec<u32>)> = self.callee(s, &h.what).into_iter().map(|t| (t, vec![t])).collect();
                while let Some((t, path)) = q.pop() {
                    if !seen.insert(t) || path.len() > 3 {
                        continue;
                    }
                    for (b, _) in takes.get(&t).into_iter().flatten() {
                        order.entry((a.clone(), b.clone())).or_default().push((s, h.line, path.clone()));
                    }
                    for c in &self.calls[t as usize] {
                        let mut path = path.clone();
                        path.push(c.to);
                        q.push((c.to, path));
                    }
                }
            }
        }
        let bare = |s: &str| s.rsplit(['.', ':']).next().unwrap_or(s).to_string();
        let say = |me: &Self, (s, l, path): &(u32, u32, Vec<u32>), a: &str, b: &str| {
            let via = if path.is_empty() { String::new() } else { format!(" → {}", path.iter().map(|&t| me.p.sym_label(t)).collect::<Vec<_>>().join(" → ")) };
            format!("{}{via} ({l}줄): {a} 을 쥐고 {b} 을 잡음", me.sym_at(*s))
        };
        let mut out = vec![];
        for ((a, b), here) in &order {
            if a == b {
                // 같은 줄에서 잡은 것이 되돌아온 것은 재귀 잠금이 아니면 멈춘다.
                let through: Vec<_> = here.iter().filter(|h| !h.2.is_empty()).collect();
                if let Some(h) = through.first().filter(|_| !again.contains(&*bare(a))) {
                    out.push((format!("{}: 쥔 잠금 {} 을 다시 잡음", self.sym_at(h.0), bare(a)), say(self, h, a, b), vec![(*h).clone()], 3));
                }
            } else if let Some(there) = order.get(&(b.clone(), a.clone())).filter(|_| a < b) {
                let (x, y) = (&here[0], &there[0]);
                if x.0 == y.0 && x.1 == y.1 {
                    continue;
                }
                out.push((format!("{} 과 {} 을 반대 순서로 잡음", bare(a), bare(b)), format!("{}\n{}", say(self, x, a, b), say(self, y, b, a)), vec![x.clone(), y.clone()], 3));
            }
        }
        for (title, detail, at, sev) in out {
            let mut syms: Vec<u32> = vec![];
            for h in &at {
                syms.push(h.0);
                syms.extend(&h.2);
            }
            let mut seen = FxHashSet::default();
            syms.retain(|s| seen.insert(*s));
            let lines = at.iter().map(|h| (self.p.symbols[h.0 as usize].file, h.1)).collect();
            let files = self.files_of(&syms);
            self.issue(IssueKind::LockOrder, sev, 50, title, detail, files, syms);
            self.issues.last_mut().unwrap().lines = lines;
        }
    }

    pub(super) fn handler_work(&mut self, parsed: &[Arc<Parsed>]) {
        let parts = self.parts(parsed);
        let named: FxHashSet<(u32, &str)> = parts.iter().flat_map(|p| p.facts.handlers.iter().map(|h| (p.file, h.as_str()))).collect();
        let mut starts: Vec<u32> = self.thread_entries().into_iter().filter(|e| e.1).map(|e| e.0).collect();
        starts.extend((0..self.p.symbols.len() as u32).filter(|&s| {
            let y = &self.p.symbols[s as usize];
            y.kind.is_fn() && !y.has(flags::DECL) && named.contains(&(y.file, &*y.name))
        }));
        starts.sort_unstable();
        starts.dedup();
        let bad = |s: u32| {
            self.sigs.get(&s).into_iter().flatten().copied().find_map(|x| {
                let what = match x.kind {
                    Sig::Alloc => "메모리 할당",
                    Sig::Log | Sig::Io => "출력",
                    Sig::Lock if x.what != "__disable_irq" && !x.what.contains("Interrupts") && !x.what.contains("CRITICAL") => "잠금",
                    Sig::Sleep => "기다림",
                    _ => return None,
                };
                Some((what, x))
            })
        };
        let mut out = vec![];
        for h in starts.into_iter().filter(|&s| !self.testy(s)) {
            for path in self.call_path(h, 3, |s| bad(s).is_some()).into_iter().take(1) {
                let end = *path.last().unwrap();
                let (what, x) = bad(end).unwrap();
                out.push((h, path, what, x.what.clone(), x.line));
            }
        }
        for (h, path, what, call, line) in out {
            let title = format!("{}: {what} ({call})", self.sym_at(h));
            let detail = path.iter().map(|&s| self.sym_at(s)).collect::<Vec<_>>().join("\n→ ") + &format!("  ← {call} {line}줄");
            let at = self.p.symbols[*path.last().unwrap() as usize].file;
            let files = self.files_of(&path);
            self.issue(IssueKind::HandlerWork, 3, 20, title, detail, files, path);
            self.issues.last_mut().unwrap().lines = vec![(at, line)];
        }
    }

    /// 구조체의 크기는 정의한 파일에서, 읽는 필드는 도는 파일에서 온다.
    pub(super) fn wide_struct(&mut self, parsed: &[Arc<Parsed>]) {
        let parts = self.parts(parsed);
        let mut of: FxHashMap<&str, Vec<&parse::Layout>> = FxHashMap::default();
        for l in parts.iter().flat_map(|p| &p.facts.layouts) {
            of.entry(&l.name).or_default().push(l);
        }
        for p in &parts {
            for x in p.facts.scans.iter().filter(|x| x.sym != NONE && x.fields.len() <= 2) {
                // 같은 이름의 구조체가 여럿이면 어느 것인지 알 수 없다.
                let Some([l]) = of.get(x.ty.as_str()).map(|v| &v[..]) else { continue };
                let big = l.size.is_some_and(|s| s > 64) || (l.size.is_none() && l.fields >= 12);
                let s = p.sym(x.sym);
                if !big || self.testy(s) {
                    continue;
                }
                let size = l.size.map_or(format!("필드 {}개", l.fields), |s| format!("{s}바이트"));
                let title = format!("{}: {} ({size}) 에서 {} 만 읽음", self.sym_at(s), x.ty, x.fields.join(", "));
                let detail = format!("{}줄의 반복이 {} 배열을 돌며 필드 {}개 가운데 {}개만 씁니다.", x.line, x.ty, l.fields, x.fields.len());
                self.issue(IssueKind::WideStruct, 2, l.size.unwrap_or(l.fields * 8), title, detail, vec![p.file], vec![s]);
                self.issues.last_mut().unwrap().lines = vec![(p.file, x.line)];
            }
        }
    }

    pub(super) fn magic_numbers(&mut self, parsed: &[Arc<Parsed>]) {
        let mut by: BTreeMap<&str, Vec<(u32, u32, u32)>> = BTreeMap::new();
        for p in self.parts(parsed) {
            for (v, s, l) in p.facts.numbers.iter().filter(|x| x.1 != NONE) {
                if !self.testy(p.sym(*s)) {
                    by.entry(v).or_default().push((p.file, p.sym(*s), *l));
                }
            }
        }
        for (v, at) in by {
            let mut syms: Vec<u32> = at.iter().map(|x| x.1).collect();
            syms.sort_unstable();
            syms.dedup();
            let files = self.files_of(&syms);
            if files.len() < 2 || syms.len() < 3 {
                continue;
            }
            let title = format!("{v}: 파일 {}개, 함수 {}개", files.len(), syms.len());
            let detail = list(at.iter().map(|x| format!("{} {}줄", self.p.sym_label(x.1), x.2)), 10);
            self.issue(IssueKind::MagicNumber, if files.len() >= 4 { 2 } else { 1 }, at.len() as u32, title, detail, files, syms);
            self.issues.last_mut().unwrap().lines = at.iter().map(|x| (x.0, x.2)).collect();
        }
    }

    pub(super) fn repeated_switch(&mut self, parsed: &[Arc<Parsed>]) {
        let mut all: Vec<(u32, u32, u32, FxHashSet<&str>)> = vec![];
        for p in self.parts(parsed) {
            for (s, l, labels) in &p.facts.switches {
                // 숫자나 글자 하나는 종류의 이름이 아니다.
                let set: FxHashSet<&str> = labels.iter().map(|x| x.as_str()).filter(|x| x.len() > 1 && x.starts_with(|c: char| c.is_alphabetic() || c == '_')).collect();
                if set.len() >= 3 && *s != NONE && !self.testy(p.sym(*s)) {
                    all.push((p.file, p.sym(*s), *l, set));
                }
            }
        }
        all.truncate(1500);
        let mut done = vec![false; all.len()];
        for i in 0..all.len() {
            if done[i] {
                continue;
            }
            let like: Vec<usize> = (i..all.len())
                .filter(|&j| {
                    let both = all[i].3.intersection(&all[j].3).count();
                    !done[j] && both * 10 >= all[i].3.union(&all[j].3).count() * 7
                })
                .collect();
            let mut syms: Vec<u32> = like.iter().map(|&j| all[j].1).collect();
            syms.dedup();
            if syms.len() < 3 {
                continue;
            }
            like.iter().for_each(|&j| done[j] = true);
            let mut names: Vec<String> = all[i].3.iter().map(|s| s.to_string()).collect();
            names.sort_unstable();
            let files = self.files_of(&syms);
            let title = format!("{}: 함수 {}개", list(names.iter().cloned(), 3), syms.len());
            let detail = format!("갈래: {}\n{}", list(names, 8), list(like.iter().map(|&j| format!("{} {}줄", self.p.sym_label(all[j].1), all[j].2)), 10));
            let lines = like.iter().map(|&j| (all[j].0, all[j].2)).collect();
            self.issue(IssueKind::RepeatedSwitch, if syms.len() >= 5 || files.len() >= 3 { 2 } else { 1 }, syms.len() as u32, title, detail, files, syms);
            self.issues.last_mut().unwrap().lines = lines;
        }
    }

    pub(super) fn fn_shape(&mut self) {
        let hard: FxHashSet<u32> = self.issues.iter().filter(|i| i.kind == IssueKind::ComplexFn && i.sev[2] >= 2).flat_map(|i| i.syms.iter().copied()).collect();
        for s in 0..self.p.symbols.len() as u32 {
            let y = &self.p.symbols[s as usize];
            if !y.kind.is_fn() || y.has(flags::DECL) || self.testy(s) || hard.contains(&s) {
                continue;
            }
            let locals = self.raw[s as usize].locals.saturating_sub(y.params);
            let mut why = vec![];
            if y.lines() > SCREENS {
                why.push(format!("{}줄 (화면 두 장은 {SCREENS}줄)", y.lines()));
            }
            if locals > LOCALS {
                why.push(format!("지역 변수 {locals}개"));
            }
            if y.nesting > NEST {
                why.push(format!("중첩 {}단계", y.nesting));
            }
            if why.len() >= 2 {
                let (file, score) = (y.file, y.lines() + locals as u32 * 3);
                self.issue(IssueKind::FnShape, why.len() as u8 - 1, score, self.sym_at(s), why.join(", "), vec![file], vec![s]);
            }
        }
    }

    pub(super) fn no_doc(&mut self) {
        let mut users: FxHashMap<u32, FxHashSet<u32>> = FxHashMap::default();
        for e in self.p.edges.iter().filter(|e| e.to_sym != NONE && e.kind == EdgeKind::Call && e.from != e.to && !self.p.files[e.from as usize].test) {
            users.entry(e.to_sym).or_default().insert(e.from);
        }
        // 선언에 붙은 설명은 본문에도 붙은 것으로 본다.
        let mut told: FxHashSet<u32> = FxHashSet::default();
        for e in self.p.edges.iter().filter(|e| e.kind == EdgeKind::Decl && e.from_sym != NONE && e.to_sym != NONE) {
            for (a, b) in [(e.from_sym, e.to_sym), (e.to_sym, e.from_sym)] {
                if self.p.symbols[a as usize].has(flags::DOC) {
                    told.insert(b);
                }
            }
        }
        let mut v: Vec<(u32, usize)> = users.into_iter().map(|(s, u)| (s, u.len())).filter(|x| x.1 >= 5).collect();
        v.sort_unstable();
        for (s, n) in v {
            let y = &self.p.symbols[s as usize];
            let plain = y.has(flags::DOC | flags::TEST | flags::DECL) || told.contains(&s);
            if !y.kind.is_fn() || plain || (y.params < 3 && y.lines() < 30) {
                continue;
            }
            let detail = format!("인자 {}개, {}줄. 파일 {n}개에서 부르는데 설명이 없습니다.", y.params, y.lines());
            let file = y.file;
            self.issue(IssueKind::NoDoc, 1, n as u32, self.sym_at(s), detail, vec![file], vec![s]);
        }
    }
}

fn list_lines(v: impl IntoIterator<Item = String>, max: usize) -> String {
    let v: Vec<String> = v.into_iter().collect();
    let more = v.len().saturating_sub(max);
    v[..v.len() - more].join("\n") + &if more > 0 { format!("\n외 {more}곳") } else { String::new() }
}
