//! C, C++, CUDA: 캐시, 정렬, 벡터화, GPU 에서 새는 시간
use super::c::*;
use super::c_style::inexact;
use super::flow::Role;
use super::*;
use rustc_hash::FxHashSet;

const MATH: [&str; 18] = [
    "sqrt", "sqrtf", "sin", "sinf", "cos", "cosf", "tan", "tanf", "exp", "expf", "log", "logf", "log2", "log10", "atan2", "atan2f", "cbrt", "hypot",
];
/// 복사하면 원소를 모두 새로 할당하는 타입
const HEAVY: [&str; 10] = ["vector", "string", "map", "unordered_map", "set", "unordered_set", "deque", "list", "wstring", "function"];

fn op<'a>(ck: &Ck<'a>, n: Node<'a>) -> &'a str {
    field(n, "operator").map(|o| ck.t(o)).unwrap_or("")
}

fn is_loop(n: Node) -> bool {
    matches!(n.kind(), "for_statement" | "while_statement" | "do_statement" | "for_range_loop")
}

/// 배열이나 vector 의 원소 타입
fn elem<'a>(v: &Var<'a>) -> Option<&'a str> {
    let t = v.ty.trim_start_matches("const ").trim_start_matches("struct ").trim();
    let inner = t.split_once('<').filter(|x| matches!(tail(x.0), "vector" | "span" | "array")).map(|x| x.1.trim_end_matches('>').split(',').next().unwrap_or("").trim());
    inner.or((v.ptr || !v.dims.is_empty()).then_some(t))
}

impl<'a> Ck<'a> {
    fn index_of(&self, n: Node<'a>) -> Option<Node<'a>> {
        field(n, "index").or_else(|| field(n, "indices").and_then(|i| i.named_child(0)))
    }

    /// n 안에서 값이 바뀌는 이름들. 함수에 주소로 넘기거나 메서드를 부른 것도 바뀐 것으로 본다.
    fn changed(&self, n: Node<'a>) -> FxHashSet<&'a str> {
        let mut out = FxHashSet::default();
        fn root<'a>(ck: &Ck<'a>, mut n: Node<'a>) -> Option<&'a str> {
            for _ in 0..16 {
                n = strip(n);
                match n.kind() {
                    "identifier" => return Some(ck.t(n)),
                    "subscript_expression" | "field_expression" | "pointer_expression" => n = field(n, "argument")?,
                    _ => return None,
                }
            }
            None
        }
        visit(n, &mut |x| {
            match x.kind() {
                "assignment_expression" => out.extend(field(x, "left").and_then(|l| root(self, l))),
                "update_expression" => out.extend(field(x, "argument").and_then(|l| root(self, l))),
                "pointer_expression" if self.t(x).starts_with('&') => out.extend(root(self, x)),
                "declaration" | "for_range_loop" => {
                    for d in fields(x, "declarator") {
                        out.extend(decl_name(d).map(|i| self.t(i)));
                        // `for (auto& c : s)` 는 s 의 원소를 고친다.
                        if x.kind() == "for_range_loop" && d.kind() == "reference_declarator" && !self.t(x).split(':').next().unwrap_or("").contains("const") {
                            out.extend(field(x, "right").and_then(|r| root(self, r)));
                        }
                    }
                }
                "call_expression" => {
                    if let Some(f) = field(x, "function").filter(|f| f.kind() == "field_expression") {
                        // 묻기만 하는 멤버 함수는 바꾸지 않는다.
                        let ask = field(f, "field").is_some_and(|m| matches!(self.t(m), "size" | "length" | "empty" | "c_str" | "count" | "contains" | "find" | "substr" | "compare" | "capacity"));
                        if !ask {
                            out.extend(field(f, "argument").and_then(|l| root(self, l)));
                        }
                    }
                    // C++ 는 참조로 받아 바꿀 수도 있다.
                    let f = field(x, "function").map(|f| tail(self.t(f))).unwrap_or("");
                    if !MATH.contains(&f) && self.cpp() {
                        out.extend(args(x).into_iter().filter(|a| a.kind() == "identifier").map(|a| self.t(a)));
                    }
                }
                _ => {}
            }
            true
        });
        out
    }

    pub fn c_fast(&mut self, f: &CFn<'a>) {
        let before = self.raw[..f.node.start_byte()].rsplit([';', '}']).next().unwrap_or("");
        let head = &self.raw[f.node.start_byte()..f.body.start_byte()];
        let kernel = before.contains("__global__") || head.contains("__global__");
        let device = kernel || before.contains("__device__") || head.contains("__device__");
        if device {
            self.kernel(f, kernel);
        }
        self.c_copies(f);
        self.c_simd(f);
        if !device {
            self.c_threads(f);
        }
        self.c_loops(f, f.body, 0, device);
        if !device {
            self.gpu_host(f);
        }
    }

    fn c_loops(&mut self, f: &CFn<'a>, n: Node<'a>, depth: u8, device: bool) {
        if !is_loop(n) {
            for c in named(n) {
                if may_loop(self, c) {
                    self.c_loops(f, c, depth, device);
                }
            }
            return;
        }
        let depth = depth + 1;
        let Some(body) = field(n, "body") else { return };
        let mut inner = false;
        visit(body, &mut |x| {
            inner |= is_loop(x);
            !inner && may_loop(self, x)
        });
        self.c_loop_waste(f, n, body, depth);
        self.c_mutation(n, body);
        if !inner {
            // GPU 는 스레드 여럿이 나눠 셈하므로 CPU 벡터와 상관없다.
            if !device {
                self.vector(f, n, body, depth);
            }
            self.wide(f, n, body);
        }
        self.c_loops(f, body, depth, device);
    }

    /// 도는 동안 컨테이너가 바뀌어 반복자가 낡는가
    fn c_mutation(&mut self, n: Node<'a>, body: Node<'a>) {
        if !self.cpp() {
            return;
        }
        // (컨테이너, 반복자). 범위 for 는 반복자가 숨어 있다.
        let (what, it) = match n.kind() {
            "for_range_loop" => (field(n, "right").map(|r| self.t(r)).unwrap_or(""), ""),
            "for_statement" => {
                let init = field(n, "initializer").map(|i| self.t(i)).unwrap_or("");
                let Some((l, r)) = init.split_once('=') else { return };
                let Some(c) = r.trim().trim_end_matches(';').strip_suffix(".begin()") else { return };
                let it = l.trim().rsplit([' ', '*', '&']).next().unwrap_or("");
                // 머리에서 넘기지 않으면 본문이 알아서 넘긴다.
                if !field(n, "update").is_some_and(|u| self.t(u).contains(it)) {
                    return;
                }
                (c, it)
            }
            _ => return,
        };
        if what.is_empty() || !what.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '>')) {
            return;
        }
        let nodes = flat(body, |x| x.kind() != "lambda_expression");
        for (i, &(x, _)) in nodes.iter().enumerate().filter(|x| x.1.0.kind() == "call_expression") {
            let Some(m) = field(x, "function").and_then(|f| self.t(f).strip_prefix(what)).and_then(|m| m.strip_prefix('.').or(m.strip_prefix("->"))) else { continue };
            let stale = matches!(m, "erase" | "insert" | "push_back" | "emplace_back" | "clear" | "resize" | "pop_back") && (it.is_empty() || m != "erase" || args(x).iter().any(|a| self.t(*a) == it));
            if !stale {
                continue;
            }
            // 받아서 다시 쓰거나, 바꾸자마자 떠나면 괜찮다.
            let mut p = i;
            let mut again = false;
            while nodes[p].1 != usize::MAX && !matches!(nodes[p].0.kind(), "expression_statement" | "declaration") {
                again |= nodes[p].0.kind() == "assignment_expression";
                p = nodes[p].1;
            }
            let mut next = nodes[p].0.next_named_sibling();
            while let Some(y) = next.filter(|y| !matches!(y.kind(), "break_statement" | "return_statement" | "goto_statement")) {
                next = y.next_named_sibling();
            }
            if !again && next.is_none() {
                self.spot(IssueKind::LoopMutation, 3, line(x), format!("{what} 을 돌면서 {m}. 쓰던 반복자가 낡아 이미 옮겨진 메모리를 읽음"));
            }
        }
    }

    /// 돌 때마다 같은 답이 나오는 계산과, 커질수록 제곱으로 느려지는 모양
    fn c_loop_waste(&mut self, f: &CFn<'a>, n: Node<'a>, body: Node<'a>, depth: u8) {
        if let Some(c) = field(n, "condition") {
            visit(c, &mut |x| {
                if x.kind() == "call_expression" && field(x, "function").is_some_and(|f| self.t(f) == "strlen" || self.t(f) == "std::strlen") {
                    self.spot(IssueKind::Quadratic, 2, line(x), format!("한 바퀴마다 {} 으로 문자열을 처음부터 끝까지 읽음", self.t(x)));
                }
                true
            });
        }
        let mut changed = self.changed(body);
        for part in ["update", "condition", "declarator"] {
            if let Some(u) = field(n, part) {
                changed.extend(self.changed(u));
            }
        }
        if let Some(i) = field(n, "initializer") {
            changed.extend(self.changed(i));
        }
        if let Some(d) = field(n, "declarator").and_then(decl_name) {
            changed.insert(self.t(d));
        }
        let mut found: Vec<(IssueKind, u8, u32, String)> = vec![];
        visit(body, &mut |x| {
            // 안쪽 반복은 따로 본다.
            if is_loop(x) || matches!(x.kind(), "lambda_expression" | "if_statement") {
                return false;
            }
            let l = line(x);
            if x.kind() == "call_expression" {
                let Some(fun) = field(x, "function") else { return true };
                let (full, name) = (self.t(fun), tail(self.t(fun)));
                let list = args(x);
                if MATH.contains(&name) && fun.kind() != "field_expression" {
                    let mut names = vec![];
                    let mut other = false;
                    for a in &list {
                        visit(*a, &mut |y| {
                            match y.kind() {
                                "identifier" => names.push(self.t(y)),
                                "call_expression" | "subscript_expression" | "pointer_expression" => other = true,
                                _ => {}
                            }
                            true
                        });
                    }
                    let local = names.iter().all(|v| f.vars.contains_key(v) && !changed.contains(v));
                    if !other && !names.is_empty() && local {
                        found.push((IssueKind::LoopWaste, if depth >= 2 { 2 } else { 1 }, l, format!("{} 은 이 반복 내내 같은 값", short(self.t(x)))));
                    }
                }
                let to = list.first().map(|a| self.t(*a)).unwrap_or("");
                if name == "strcat" && !changed.contains(to) {
                    found.push((IssueKind::Quadratic, 2, l, format!("strcat 이 매번 {to} 의 끝을 처음부터 찾아감")));
                }
                if matches!(name, "erase" | "insert") && fun.kind() == "field_expression" {
                    let v = field(fun, "argument").map(|a| self.t(a)).unwrap_or("");
                    let front = to == format!("{v}.begin()") && list.len() <= 2;
                    if front && f.vars.get(v).is_none_or(|v| tail(v.ty) == "vector" || tail(v.ty) == "string") {
                        found.push((IssueKind::Quadratic, 2, l, format!("{v} 의 맨 앞을 {name} 할 때마다 나머지를 모두 한 칸씩 옮김")));
                    }
                }
                let _ = full;
            }
            if x.kind() == "assignment_expression" && op(self, x) == "=" {
                let (Some(a), Some(b)) = (field(x, "left"), field(x, "right").map(strip)) else { return true };
                let a = self.t(a);
                if b.kind() == "binary_expression" && op(self, b) == "+" && self.t(b).starts_with(&format!("{a} +")) && f.vars.get(a).is_some_and(|v| tail(v.ty) == "string") {
                    found.push((IssueKind::Quadratic, 2, l, format!("{a} = {a} + … 가 매번 문자열 전체를 새로 복사. += 는 뒤에 붙이기만 함")));
                }
            }
            if x.kind() == "identifier" && self.t(x) == "endl" || x.kind() == "qualified_identifier" && self.t(x) == "std::endl" {
                found.push((IssueKind::LoopWaste, if depth >= 2 { 2 } else { 1 }, l, "std::endl 이 줄마다 버퍼를 비움. '\\n' 이면 충분".into()));
                return false;
            }
            if x.kind() == "declaration" && field(x, "type").is_some_and(|t| self.t(t) == "std::regex") {
                found.push((IssueKind::LoopWaste, 2, l, "정규식을 바퀴마다 새로 컴파일".into()));
            }
            true
        });
        for (k, s, l, w) in found {
            self.spot(k, s, l, w);
        }
    }

    fn vector(&mut self, f: &CFn<'a>, n: Node<'a>, body: Node<'a>, depth: u8) {
        if n.kind() != "for_statement" {
            return;
        }
        let i = field(n, "update").and_then(|u| field(u, "argument").or_else(|| field(u, "left"))).map(|u| self.t(u)).unwrap_or("");
        let bound = field(n, "condition").and_then(|c| field(c, "right")).map(|b| self.t(b)).unwrap_or("");
        if i.is_empty() || int(bound).is_some_and(|n| n <= 16) {
            return;
        }
        let float = |t: &str| {
            let v = f.vars.get(t)?;
            let e = elem(v).unwrap_or(v.ty.trim_start_matches("const "));
            matches!(e, "float" | "double").then_some(e)
        };
        // 바로 앞에 벡터화를 맡기는 지시가 있는 반복은 뺀다.
        let above = self.src[..n.start_byte()].trim_end().rsplit('\n').next().unwrap_or("");
        let told = above.contains("simd") || above.contains("reduction") || above.contains("#pragma clang loop") || self.t(body).contains("_mm");
        let mut why: Vec<(u8, u32, String)> = vec![];
        let mut reads = 0;
        visit(body, &mut |x| {
            match x.kind() {
                "subscript_expression" => {
                    let ix = self.index_of(x).map(|i| self.t(i)).unwrap_or("");
                    reads += has_word(ix, i) as u32;
                }
                "assignment_expression" => {
                    let (Some(a), Some(b)) = (field(x, "left"), field(x, "right")) else { return true };
                    let (ta, tb, o) = (self.t(a), self.t(b), op(self, x));
                    // a[i] = a[i-1] + … 은 앞 바퀴가 끝나야 다음을 셀 수 있다.
                    if a.kind() == "subscript_expression" {
                        let base = field(a, "argument").map(|x| self.t(x)).unwrap_or("");
                        let here = self.index_of(a).map(|x| self.t(x)).unwrap_or("").replace(' ', "");
                        let mut dep = false;
                        visit(b, &mut |y| {
                            if y.kind() == "subscript_expression" && field(y, "argument").is_some_and(|z| self.t(z) == base) {
                                let there = self.index_of(y).map(|x| self.t(x)).unwrap_or("").replace(' ', "");
                                dep |= (here == i && there.strip_prefix(i).is_some_and(|r| r.starts_with('-')))
                                    || (there == i && here.strip_prefix(i).is_some_and(|r| r.starts_with('+')));
                            }
                            true
                        });
                        if dep {
                            why.push((2, line(x), format!("{base} 의 앞 칸 결과를 기다려야 해서 한 번에 여럿을 셀 수 없음")));
                        }
                    }
                    let sum = o == "+=" || (o == "=" && tb.starts_with(&format!("{ta} + ")));
                    let outside = f.vars.get(ta).is_some_and(|v| !v.ptr && v.dims.is_empty() && matches!(v.ty, "float" | "double"))
                        && !self.t(body).contains(&format!("float {ta}"))
                        && !self.t(body).contains(&format!("double {ta}"));
                    if sum && outside && has_word(tb, i) && tb.contains('[') && !told {
                        why.push((1, line(x), format!("실수 합 {ta} 은 더하는 순서를 지켜야 해서 기본 옵션으로는 벡터로 묶이지 않음")));
                    }
                }
                "binary_expression" if matches!(op(self, x), "*" | "+" | "-" | "/") => {
                    for (s, y) in [(field(x, "left"), field(x, "right")), (field(x, "right"), field(x, "left"))] {
                        let (Some(s), Some(y)) = (s.map(strip), y.map(strip)) else { continue };
                        let lit = self.t(s);
                        if s.kind() != "number_literal" || lit.ends_with(['f', 'F']) || !inexact(lit) {
                            continue;
                        }
                        let root = if y.kind() == "subscript_expression" { field(y, "argument") } else { Some(y) };
                        if root.is_some_and(|r| r.kind() == "identifier" && float(self.t(r)) == Some("float")) {
                            why.push((1, line(x), format!("float 값에 double 상수 {lit} 를 섞어 한 번에 셈하는 개수가 절반이 됨. {lit}f 로 쓰세요")));
                        }
                    }
                }
                _ => {}
            }
            true
        });
        if reads == 0 {
            return;
        }
        for (s, l, w) in why {
            self.spot(IssueKind::VectorBlock, if depth >= 3 { 2 } else { s }, l, w);
        }
    }

    /// 반복하며 구조체 배열의 필드 몇 개만 읽는가
    fn wide(&mut self, f: &CFn<'a>, n: Node<'a>, body: Node<'a>) {
        let mut by: FxHashMap<&str, (u32, FxHashSet<&str>)> = FxHashMap::default();
        let range = (n.kind() == "for_range_loop").then(|| Some((self.t(decl_name(field(n, "declarator")?)?), self.t(field(n, "right")?)))).flatten();
        let mut whole: FxHashSet<&str> = FxHashSet::default();
        let nodes = flat(body, |_| true);
        let mut math: FxHashSet<&str> = FxHashSet::default();
        // 조건에 맞는 것을 세거나 더하는 반복은 끝까지 훑는다. 하나를 찾아 떠나는 반복은 뺀다.
        let tally = nodes.iter().any(|(x, _)| matches!(x.kind(), "update_expression") || x.kind() == "assignment_expression" && op(self, *x) != "=")
            && !nodes.iter().any(|(x, _)| matches!(x.kind(), "break_statement" | "return_statement" | "goto_statement"));
        for (at, &(x, up)) in nodes.iter().enumerate() {
            let up = nodes.get(up).map(|p| p.0);
            // `a[i]->x` 는 포인터 배열이라 구조체가 이어져 있지 않다.
            if up.is_some_and(|p| p.kind() == "field_expression" && field(p, "operator").is_some_and(|o| self.t(o) == "->")) {
                continue;
            }
            let src = match x.kind() {
                "subscript_expression" => field(x, "argument").filter(|a| a.kind() == "identifier").map(|a| self.t(a)),
                "identifier" => range.filter(|r| r.0 == self.t(x)).map(|r| r.1),
                _ => None,
            };
            let Some(src) = src else { continue };
            match up.filter(|p| p.kind() == "field_expression").and_then(|p| field(p, "field")) {
                Some(fd) => {
                    let e = by.entry(src).or_insert((line(x), FxHashSet::default()));
                    e.1.insert(self.t(fd));
                    // 값을 셈에 쓰는 반복만 자료를 훑는 반복으로 본다.
                    let mut p = nodes[at].1;
                    for _ in 0..3 {
                        let Some(&(y, next)) = nodes.get(p) else { break };
                        let sum = y.kind() == "binary_expression" && (matches!(op(self, y), "+" | "-" | "*" | "/") || tally && matches!(op(self, y), "==" | "!=" | "<" | ">" | "<=" | ">=")) || y.kind() == "assignment_expression" && op(self, y) != "=";
                        if sum {
                            math.insert(src);
                        }
                        p = next;
                    }
                }
                None => {
                    whole.insert(src);
                }
            }
        }
        for (v, (l, fs)) in by {
            let ty = f.vars.get(v).and_then(elem).map(|t| t.trim_start_matches("struct ").trim().to_string());
            let Some(ty) = ty.filter(|t| math.contains(v) && !whole.contains(v) && t.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':')) else { continue };
            let mut fs: Vec<String> = fs.iter().map(|s| s.to_string()).collect();
            fs.sort_unstable();
            self.out.scans.push(Scan { sym: NONE, line: l, ty: tail(&ty).to_string(), fields: fs });
        }
    }

    fn c_copies(&mut self, f: &CFn<'a>) {
        if !self.cpp() {
            return;
        }
        for (name, v) in f.vars.iter().filter(|(_, v)| v.param && !v.ptr && !v.refr) {
            let t = tail(v.ty);
            let std = v.ty.trim_start_matches("const ").starts_with("std::") || self.src.contains("using namespace std");
            if !std || !HEAVY.contains(&t) || t == "function" {
                continue;
            }
            // 받아서 제 것으로 삼거나 고쳐 쓰는 함수는 값으로 받는 것이 맞다.
            // 생성자에서 필드로 옮기거나, 람다가 붙잡아 가져간다.
            let whole = self.t(f.node);
            let kept = whole.contains("[=") || whole.contains(&format!("{{{name}}}")) || whole.split('[').skip(1).any(|c| c.split(']').next().is_some_and(|c| c.len() < 80 && has_word(c, name)) && c.contains("](") && whole.contains("return ["));
            let own = kept || f.flow.evs.iter().any(|e| e.name == *name && (matches!(e.role, Role::Move) || (e.role == Role::Assign && e.note != "param")))
                || self.src[f.node.byte_range()].contains(&format!("({name})")) && f.body.start_byte() > f.node.start_byte() && self.t(f.node).contains(&format!("move({name})"))
                || self.changed(f.body).contains(name);
            if !own {
                self.spot(IssueKind::CopyCost, if t == "string" { 1 } else { 2 }, line(f.node), format!("인자 {name} 을 부를 때마다 통째로 복사: {}", short(v.ty)));
            }
        }
        visit(f.body, &mut |n| {
            if !may_loop(self, n) {
                return false;
            }
            if n.kind() == "for_range_loop" {
                let (Some(d), Some(r), Some(t)) = (field(n, "declarator"), field(n, "right"), field(n, "type")) else { return true };
                let by_value = d.kind() == "identifier";
                let ty = self.t(t).trim_start_matches("const ");
                let e = if ty == "auto" { f.vars.get(self.t(r)).and_then(|v| v.ty.split_once('<')).map(|x| x.1.trim_end_matches('>').trim()).unwrap_or("") } else { ty };
                // 맵의 원소는 열쇠와 값의 짝이라 어느 쪽이든 무거우면 무겁다.
                let map = ty == "auto" && f.vars.get(self.t(r)).is_some_and(|v| tail(v.ty).ends_with("map"));
                let heavy = HEAVY.contains(&tail(e.split(',').next().unwrap_or(""))) || map && e.split_once(',').is_some_and(|x| HEAVY.contains(&tail(x.1.trim())));
                if by_value && heavy && !field(n, "body").is_some_and(|b| self.changed(b).contains(self.t(d))) {
                    self.spot(IssueKind::CopyCost, 2, line(n), format!("돌 때마다 {} 하나를 복사. const auto& 로 받으면 됨", short(e)));
                }
            }
            true
        });
    }

    /// 32바이트에 맞춰야 하는 명령을 맞췄다는 표시 없이 쓰는가. 바이트 버퍼를 넓은 타입으로 읽는 C++ 형변환도 본다.
    fn c_simd(&mut self, f: &CFn<'a>) {
        let text = self.t(f.body);
        if !text.contains("_mm") && !text.contains("reinterpret_cast<") {
            return;
        }
        let aligned = ["alignas", "aligned_alloc", "_mm_malloc", "posix_memalign", "assume_aligned", "aligned(", "aligned_vector", "is_aligned", "align("].iter().any(|k| self.src.contains(k));
        visit(f.body, &mut |n| {
            if n.kind() != "call_expression" {
                return true;
            }
            let Some(fun) = field(n, "function").map(|x| self.t(x)) else { return true };
            if fun.starts_with("_mm") && !aligned {
                let kind = fun.split('_').filter(|s| !s.is_empty()).nth(1).unwrap_or("");
                if matches!(kind, "load" | "store" | "stream") && !matches!(fun.rsplit('_').next(), Some("ss" | "sd" | "ps1" | "pd1")) {
                    self.spot(IssueKind::Alignment, 2, line(n), format!("{fun} 은 정렬된 주소만 받는데 이 파일에 정렬을 맞추는 코드가 없음"));
                }
            }
            if let Some(t) = fun.strip_prefix("reinterpret_cast<").and_then(|t| t.strip_suffix('>')) {
                if let Some(a) = args(n).first() {
                    self.narrow_ptr(f, t, *a, line(n));
                }
            }
            true
        });
    }

    /// 스레드마다 한 칸씩 쓰는 배열은 칸이 달라도 같은 캐시 줄에 있다.
    fn c_threads(&mut self, f: &CFn<'a>) {
        let ids: Vec<&str> = f
            .flow
            .evs
            .iter()
            .filter(|e| e.role == Role::Assign && e.val.is_some_and(|v| self.t(v).contains("omp_get_thread_num()")))
            .map(|e| e.name)
            .chain(f.vars.iter().filter(|(k, v)| v.param && matches!(**k, "tid" | "thread_id" | "threadId" | "worker_id")).map(|x| *x.0))
            .collect();
        let mut spots = vec![];
        fn go<'a>(ck: &Ck<'a>, n: Node<'a>, loops: u8, ids: &[&str], out: &mut Vec<(u32, String)>) {
            let loops = loops + is_loop(n) as u8;
            let left = match n.kind() {
                "assignment_expression" => field(n, "left"),
                "update_expression" => field(n, "argument"),
                _ => None,
            };
            if let Some(mut l) = left.filter(|_| loops > 0) {
                if l.kind() == "field_expression" {
                    l = field(l, "argument").unwrap_or(l);
                }
                let ix = ck.index_of(l).map(|i| ck.t(i)).unwrap_or("");
                if l.kind() == "subscript_expression" && ids.contains(&ix) {
                    out.push((line(n), field(l, "argument").map(|a| ck.t(a).to_string()).unwrap_or_default()));
                }
            }
            for c in named(n) {
                go(ck, c, loops, ids, out);
            }
        }
        if !ids.is_empty() {
            go(self, f.body, 0, &ids, &mut spots);
        }
        // `for (t…) pool.emplace_back([&, t] { … sum[t] += … })`
        let text = self.t(f.body);
        if text.contains("](") || text.contains("] {") || text.contains("]{") {
            visit(f.body, &mut |n| {
                if n.kind() != "for_statement" {
                    return true;
                }
                let me = field(n, "initializer").and_then(|d| field(d, "declarator")).and_then(decl_name).map(|x| self.t(x));
                let (Some(me), Some(body)) = (me, field(n, "body")) else { return true };
                visit(body, &mut |c| {
                    let starts = c.kind() == "call_expression"
                        && field(c, "function").is_some_and(|f| matches!(tail(self.t(f)), "emplace_back" | "push_back" | "thread" | "jthread" | "async" | "submit" | "enqueue"));
                    if starts {
                        visit(c, &mut |x| {
                            if x.kind() == "lambda_expression" {
                                if let Some(b) = field(x, "body") {
                                    go(self, b, 0, &[me], &mut spots);
                                }
                            }
                            x.kind() != "lambda_expression"
                        });
                    }
                    !starts
                });
                true
            });
        }
        for (l, a) in spots {
            // 칸마다 캐시 줄 하나를 채우게 만든 타입은 괜찮다.
            let ty = f.vars.get(a.as_str()).and_then(elem).unwrap_or("");
            let padded = !ty.is_empty() && self.src.contains(&format!("alignas(64) {ty}")) || ty.to_lowercase().contains("pad") || ty.to_lowercase().contains("align");
            if !padded {
                self.spot(IssueKind::FalseSharing, 2, l, format!("스레드마다 {a} 의 이웃한 칸을 계속 씀. 칸은 달라도 캐시 줄은 하나"));
            }
        }
    }

    fn kernel(&mut self, f: &CFn<'a>, kernel: bool) {
        // threadIdx.x 에서 온 이름
        let mut xs: FxHashSet<&str> = FxHashSet::default();
        for e in f.flow.evs.iter().filter(|e| e.role == Role::Assign) {
            if e.val.is_some_and(|v| self.t(v).contains("threadIdx.x") || (v.kind() == "identifier" && xs.contains(self.t(v)))) {
                xs.insert(e.name);
            }
        }
        let src = self.src;
        let is_float = |n: Node<'a>| {
            let mut n = strip(n);
            // `x[i] * gain * 0.5` 의 왼쪽은 다시 곱셈이다.
            while n.kind() == "binary_expression" && field(n, "operator").is_some_and(|o| matches!(&src[o.byte_range()], "+" | "-" | "*" | "/")) {
                n = strip(field(n, "left").unwrap_or_else(|| n.child(0).unwrap()));
            }
            let r = if n.kind() == "subscript_expression" { field(n, "argument") } else { Some(n) };
            r.and_then(|r| f.vars.get(&src[r.byte_range()])).is_some_and(|v| elem(v).unwrap_or(v.ty).trim_start_matches("const ") == "float")
        };
        visit(f.body, &mut |n| {
            let l = line(n);
            match n.kind() {
                "binary_expression" => {
                    let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return true };
                    let o = op(self, n);
                    for (s, x) in [(a, b), (b, a)] {
                        let lit = self.t(s);
                        if s.kind() == "number_literal" && lit.contains('.') && !lit.ends_with(['f', 'F']) && is_float(x) {
                            self.spot(IssueKind::KernelCost, 2, l, format!("상수 {lit} 때문에 float 셈이 double 로 바뀜. {lit}f 로 쓰세요"));
                        }
                    }
                    let whole = |x: Node<'a>| f.vars.get(self.t(x)).is_some_and(|v| !v.ptr && !(v.konst && v.init.is_some()) && matches!(v.ty, "int" | "unsigned" | "unsigned int" | "size_t" | "uint32_t" | "long"));
                    let cell = strip(a).kind() == "subscript_expression"
                        && field(strip(a), "argument").and_then(|x| f.vars.get(self.t(x))).and_then(elem).is_some_and(|t| matches!(t.trim_start_matches("const "), "int" | "unsigned" | "unsigned int" | "uint32_t"));
                    if matches!(o, "%" | "/") && kernel && whole(b) && (whole(a) || cell || self.t(a).contains("Idx")) {
                        self.spot(IssueKind::KernelCost, 1, l, format!("정수 나눗셈은 느림: {}. 2의 거듭제곱이면 비트 연산으로 바꿀 수 있음", short(self.t(n))));
                    }
                }
                "subscript_expression" => {
                    let Some(ix) = self.index_of(n) else { return true };
                    let mut far = false;
                    visit(ix, &mut |x| {
                        if x.kind() == "binary_expression" && op(self, x) == "*" {
                            // `i * 3 + 1` 은 셋씩 붙은 값을 읽는 것이라 그리 멀지 않다.
                            let near = [field(x, "left"), field(x, "right")].into_iter().flatten().any(|s| int(self.t(strip(s))).is_some_and(|n| n <= 16));
                            for s in [field(x, "left"), field(x, "right")].into_iter().flatten().map(strip).filter(|_| !near) {
                                let t = self.t(s);
                                far |= t == "threadIdx.x" || xs.contains(t);
                            }
                        }
                        true
                    });
                    if far {
                        self.spot(IssueKind::KernelCost, 2, l, format!("이웃한 스레드가 먼 주소를 읽어 한 번에 묶이지 않음: {}", short(self.t(n))));
                    }
                }
                "field_expression" => {
                    let a = field(n, "argument").filter(|a| a.kind() == "subscript_expression").and_then(|a| field(a, "argument"));
                    let v = a.and_then(|a| f.vars.get(self.t(a)).map(|v| (self.t(a), v)));
                    // float3, float4 는 GPU 가 한 번에 읽는 타입이다.
                    if let Some((name, v)) = v.filter(|(_, v)| v.param && v.ptr && !v.ty.ends_with(['2', '3', '4']) && !matches!(v.ty, "float" | "int")) {
                        self.spot(IssueKind::KernelCost, 1, l, format!("구조체 배열 {name} 에서 필드 하나씩 읽음: {}. 필드마다 배열을 따로 두면 묶여서 읽힘", v.ty));
                    }
                }
                "call_expression" => {
                    let name = field(n, "function").map(|x| self.t(x)).unwrap_or("");
                    if matches!(name, "malloc" | "printf" | "free") {
                        self.spot(IssueKind::KernelCost, 2, l, format!("커널 안의 {name} 는 모든 스레드를 줄 세움"));
                    }
                }
                _ => {}
            }
            true
        });
    }

    fn gpu_host(&mut self, f: &CFn<'a>) {
        if !self.src.contains("cuda") {
            return;
        }
        let evs = &f.flow.evs;
        let mut spots = vec![];
        fn go<'a>(ck: &Ck<'a>, n: Node<'a>, loops: u8, out: &mut Vec<(u8, Node<'a>)>) {
            if n.kind() == "call_expression" {
                out.push((loops, n));
            }
            let body = is_loop(n).then(|| field(n, "body")).flatten().map(|b| b.id());
            for c in named(n) {
                go(ck, c, loops + (Some(c.id()) == body) as u8, out);
            }
        }
        go(self, f.body, 0, &mut spots);
        for (loops, n) in spots {
            let name = field(n, "function").map(|x| self.t(x)).unwrap_or("");
            let l = line(n);
            match name {
                "cudaMemcpy" if loops == 1 => self.spot(IssueKind::GpuHabit, 1, l, "반복마다 조금씩 옮김. 전송 한 번에 드는 준비 시간이 횟수만큼 쌓임"),
                "cudaMalloc" | "cudaFree" if loops >= 1 => self.spot(IssueKind::GpuHabit, 2, l, format!("반복마다 {name}. GPU 메모리를 잡고 놓을 때마다 앞의 일이 끝나길 기다림")),
                "cudaMemcpyAsync" => {
                    for a in args(n).iter().take(2) {
                        let v = self.t(*a);
                        let plain = evs.iter().any(|e| e.name == v && e.role == Role::Assign && e.val.is_some_and(|x| {
                            let t = self.t(strip(x));
                            let t = t.trim_start_matches("std::");
                            t.starts_with("malloc(") || t.starts_with("new ") || t.starts_with("calloc(")
                        }));
                        if plain {
                            self.spot(IssueKind::GpuHabit, 2, l, format!("{v} 이 고정 메모리(pinned)가 아니라서 비동기 복사가 동기로 바뀜"));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// 구조체의 자리 배치
    pub fn c_types(&mut self, root: Node<'a>) {
        let mut types: Vec<(Node, &'a str)> = vec![];
        let mut enums: FxHashSet<&str> = FxHashSet::default();
        visit(root, &mut |n| {
            match n.kind() {
                "struct_specifier" | "class_specifier" => {
                    if let (Some(_), Some(m)) = (field(n, "body"), field(n, "name")) {
                        types.push((n, tail(self.t(m))));
                    }
                }
                "enum_specifier" => {
                    if let Some(m) = field(n, "name") {
                        enums.insert(self.t(m));
                    }
                }
                "type_definition" => {
                    let (Some(t), Some(d)) = (field(n, "type"), field(n, "declarator")) else { return true };
                    if let Some(name) = decl_name(d).map(|x| self.t(x)) {
                        if t.kind() == "enum_specifier" {
                            enums.insert(name);
                        } else if t.kind() == "struct_specifier" && field(t, "body").is_some() && field(t, "name").is_none() {
                            types.push((t, name));
                        }
                    }
                }
                _ => {}
            }
            n.kind() != "compound_statement"
        });
        let packed = self.src.contains("#pragma pack");
        for (n, name) in types {
            self.c_layout(n, name, packed, &enums);
        }
    }

    fn c_layout(&mut self, n: Node<'a>, name: &'a str, packed: bool, enums: &FxHashSet<&str>) {
        let Some(body) = field(n, "body") else { return };
        let text = self.t(n);
        let head = &self.src[n.start_byte()..body.start_byte()];
        // (크기, 정렬)
        let mut parts: Option<Vec<(u32, u32)>> = Some(vec![]);
        let mut atomics: Vec<(&str, u32)> = vec![];
        let mut count = 0;
        let mut virt = false;
        let known = |ty: &str| -> Option<(u32, u32)> {
            let t = ty.trim_start_matches("const ").trim_start_matches("volatile ").trim_start_matches("std::").trim_start_matches("enum ").trim();
            let inner = t.strip_prefix("atomic<").and_then(|x| x.strip_suffix('>')).unwrap_or(t);
            let one = |n| Some((n, n));
            match inner.trim_start_matches("std::") {
                "bool" | "char" | "uint8_t" | "int8_t" | "unsigned char" | "signed char" | "byte" | "atomic_bool" => one(1),
                "short" | "uint16_t" | "int16_t" | "unsigned short" => one(2),
                "int" | "unsigned" | "unsigned int" | "float" | "uint32_t" | "int32_t" | "atomic_int" => one(4),
                "double" | "long" | "long long" | "unsigned long" | "unsigned long long" | "size_t" | "uint64_t" | "int64_t" | "ptrdiff_t" | "time_t" | "ssize_t" => one(8),
                "string" => Some((24, 8)),
                e if enums.contains(e) => one(4),
                e if e.starts_with("vector<") => Some((24, 8)),
                e if e.starts_with("unique_ptr<") => Some((8, 8)),
                e if e.starts_with("shared_ptr<") => Some((16, 8)),
                _ => None,
            }
        };
        for d in named(body) {
            virt |= self.t(d).starts_with("virtual") || self.t(d).contains(" override");
            if d.kind() != "field_declaration" {
                continue;
            }
            let t = self.t(d);
            if t.starts_with("static") || t.starts_with("friend") {
                continue;
            }
            let Some(ty) = field(d, "type").map(|t| self.t(t)) else { continue };
            for v in fields(d, "declarator") {
                if kind_in(v, "function_declarator") && !kind_in(v, "parenthesized_declarator") {
                    continue;
                }
                count += 1;
                if ty.contains("atomic") && !t.contains("alignas") {
                    atomics.push((decl_name(v).map(|x| self.t(x)).unwrap_or(""), line(d)));
                }
                let ptr = kind_in(v, "pointer_declarator") || kind_in(v, "reference_declarator") || kind_in(v, "function_declarator");
                let mut size = if ptr { Some((8, 8)) } else { known(ty) };
                if t.contains("alignas") || named(d).iter().any(|x| x.kind() == "bitfield_clause") {
                    size = None;
                }
                let mut c = Some(v);
                while let Some(x) = c {
                    if x.kind() == "array_declarator" {
                        let n = field(x, "size").and_then(|s| int(self.t(s)));
                        size = size.zip(n).map(|((s, a), n)| (s.saturating_mul(n.clamp(0, 1 << 20) as u32), a));
                    }
                    c = field(x, "declarator");
                }
                match (size, &mut parts) {
                    (Some(s), Some(p)) => p.push(s),
                    _ => parts = None,
                }
            }
        }
        // 이 파일에서 더하기처럼 읽고 고치는 것이 있어야 다툼이 된다.
        let busy = atomics.iter().any(|a| self.src.contains(&format!("{}.fetch_", a.0)) || self.src.contains(&format!("{}++", a.0)) || self.src.contains(&format!("{} +=", a.0)) || self.src.contains(&format!("++{}", a.0)));
        if atomics.len() >= 2 && busy && !head.contains("alignas") {
            let names: Vec<&str> = atomics.iter().map(|a| a.0).collect();
            self.spot(IssueKind::FalseSharing, 1, atomics[1].1, format!("{name} 안에 atomic {} 이 붙어 있어, 하나를 고치면 다른 것을 읽는 코어도 줄을 다시 받음", names.join(", ")));
        }
        let mut size = None;
        let base = named(n).iter().any(|c| c.kind() == "base_class_clause");
        if let Some(mut p) = parts.filter(|p| !p.is_empty() && !base) {
            let start: u32 = if virt { 8 } else { 0 };
            let place = |p: &[(u32, u32)]| {
                let (mut at, mut big) = (start, if virt { 8 } else { 1 });
                for &(s, a) in p {
                    at = at.next_multiple_of(a) + s;
                    big = big.max(a);
                }
                at.next_multiple_of(big)
            };
            let now = place(&p);
            size = Some(now);
            p.sort_by_key(|x| std::cmp::Reverse(x.1));
            let best = place(&p);
            let loose = packed || text.contains("packed") || head.contains("alignas") || text.contains("aligned(");
            if !loose && now - best >= 8 && (now - best) * 100 >= now * 12 {
                // 여럿을 늘어놓을 때만 캐시에 드는 개수가 달라진다.
                let many = [format!("vector<{name}>"), format!("vector<struct {name}>"), format!("* sizeof({name})"), format!("sizeof({name}) *"), format!("* sizeof(struct {name})")]
                    .iter()
                    .any(|k| self.src.contains(k.as_str()))
                    || self.src.match_indices(&format!("{name} ")).any(|(i, m)| {
                        let r = &self.src[i + m.len()..];
                        let w = r.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(0);
                        w > 0 && r[w..].starts_with('[')
                    });
                self.spot(
                    IssueKind::StructPadding,
                    if many { 2 } else { 1 },
                    line(n),
                    format!("{name}: {now}바이트 가운데 {}바이트가 빈자리. 큰 필드부터 적으면 {best}바이트", now - p.iter().map(|x| x.0).sum::<u32>() - start),
                );
            }
        }
        self.out.layouts.push(Layout { name: name.to_string(), fields: count, size });
    }
}
