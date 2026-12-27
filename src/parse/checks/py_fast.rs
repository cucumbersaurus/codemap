//! 파이썬: 반복문 안에 두면 느린 것과 GPU 를 놀리는 것
use super::c::short;
use super::py::*;
use super::*;
use rustc_hash::FxHashSet;

/// 같은 인자를 주면 같은 답이 나오고, 셀 만한 비용이 드는 함수
fn pure(full: &str) -> Option<bool> {
    let name = tail(full);
    let heavy = matches!(full, "sorted" | "sum" | "set" | "frozenset" | "max" | "min" | "re.compile")
        || ["np.linalg.", "numpy.linalg.", "torch.linalg."].iter().any(|p| full.starts_with(p));
    let np = full.starts_with("np.") || full.starts_with("numpy.") || full.starts_with("torch.");
    let calc = matches!(
        name,
        "sqrt" | "exp" | "log" | "log2" | "log10" | "sin" | "cos" | "tan" | "arange" | "linspace" | "eye" | "outer" | "dot" | "matmul" | "mean" | "std" | "var"
            | "sum" | "max" | "min" | "sort" | "argsort" | "unique" | "cumsum" | "cumprod" | "transpose" | "inverse" | "array" | "asarray" | "tensor" | "meshgrid"
            | "hanning" | "hamming" | "deg2rad" | "radians" | "norm" | "diag" | "prod" | "abs"
    );
    (heavy || (np && full.matches('.').count() == 1 && calc) || full.starts_with("math.")).then_some(heavy)
}

const MAKES: [&str; 8] = ["rand", "randn", "zeros", "ones", "full", "arange", "eye", "linspace"];

fn is_loop(n: Node) -> bool {
    matches!(n.kind(), "for_statement" | "while_statement")
}

impl<'a> Ck<'a> {
    /// 반복 안에서 값이 바뀌는 이름과 바뀐 횟수
    fn py_changed(&self, n: Node<'a>) -> FxHashMap<&'a str, u32> {
        let mut out: FxHashMap<&str, u32> = FxHashMap::default();
        fn root<'a>(ck: &Ck<'a>, mut n: Node<'a>) -> Option<&'a str> {
            for _ in 0..16 {
                n = match n.kind() {
                    "identifier" => return Some(ck.t(n)),
                    "attribute" => field(n, "object")?,
                    "subscript" => field(n, "value")?,
                    _ => return None,
                };
            }
            None
        }
        visit(n, &mut |x| {
            let mut hit = |s: Option<&'a str>| {
                if let Some(s) = s {
                    *out.entry(s).or_default() += 1;
                }
            };
            match x.kind() {
                "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" | "named_expression" => {
                    if let Some(l) = field(x, "left").or_else(|| field(x, "name")) {
                        if matches!(l.kind(), "identifier" | "attribute" | "subscript") {
                            hit(root(self, l));
                        } else {
                            visit(l, &mut |y| {
                                if y.kind() == "identifier" {
                                    hit(Some(self.t(y)));
                                }
                                true
                            });
                        }
                    }
                }
                "as_pattern_target" => hit(x.named_child(0).and_then(|y| root(self, y))),
                "call" => {
                    let Some(f) = field(x, "function") else { return true };
                    let full = self.t(f);
                    // 메서드는 주인을, 모르는 함수는 인자를 바꿀 수 있다.
                    let module = ["np", "numpy", "math", "torch", "re", "os", "F"].iter().any(|m| full.split('.').next() == Some(*m));
                    let reads = matches!(tail(full), "index" | "count" | "get" | "items" | "keys" | "values" | "copy" | "sum" | "mean" | "max" | "min" | "dot" | "startswith" | "endswith" | "join" | "split" | "strip" | "format");
                    if f.kind() == "attribute" && !module && !reads {
                        hit(root(self, f));
                    }
                    if pure(full).is_none() && !module && !matches!(full, "len" | "range" | "print" | "int" | "float" | "str" | "abs" | "enumerate" | "zip") {
                        for a in args(x) {
                            hit(root(self, a));
                        }
                    }
                }
                _ => {}
            }
            true
        });
        out
    }

    pub fn py_fast(&mut self, f: &PyFn<'a>) {
        let jit = ["njit", "jit", "numba", "cython", "ti.kernel", "ti.func"].iter().any(|k| f.deco.contains(k));
        if jit {
            return;
        }
        let torch = self.src.contains("import torch") || self.src.contains("from torch");
        self.py_loops(f, f.body, 0, torch);
        if torch {
            self.py_torch(f);
        }
        let text = self.t(f.body);
        if !text.contains("axis=1") && !text.contains("vectorize") {
            return;
        }
        visit(f.body, &mut |n| {
            if n.kind() == "call" {
                let full = field(n, "function").map(|x| self.t(x)).unwrap_or("");
                let t = self.t(n);
                if tail(full) == "apply" && t.contains("axis=1") {
                    self.spot(IssueKind::PyScalar, 2, line(n), "apply(axis=1) 은 행마다 파이썬 함수를 부름. 열끼리 바로 셈하세요");
                }
                if matches!(full, "np.vectorize" | "numpy.vectorize") {
                    self.spot(IssueKind::PyScalar, 1, line(n), "np.vectorize 는 이름과 달리 안에서 파이썬 반복문을 돎");
                }
            }
            n.id() == f.body.id() || !matches!(n.kind(), "function_definition" | "class_definition")
        });
    }

    fn py_loops(&mut self, f: &PyFn<'a>, n: Node<'a>, depth: u8, torch: bool) {
        if matches!(n.kind(), "function_definition" | "class_definition" | "lambda") {
            return;
        }
        if !is_loop(n) {
            for c in named(n) {
                if may_loop(self, c) {
                    self.py_loops(f, c, depth, torch);
                }
            }
            return;
        }
        let depth = depth + 1;
        let Some(body) = field(n, "body") else { return };
        let mut inner = false;
        visit(body, &mut |x| {
            inner |= is_loop(x);
            !inner && !nested(x) && may_loop(self, x)
        });
        // 큰 반복을 파일 맨 바깥에 두면 변수마다 사전을 찾는다.
        // 파일이나 통신을 기다리는 반복은 변수 찾는 시간이 드러나지 않는다.
        let mut counting = false;
        visit(body, &mut |x| {
            counting |= x.kind() == "for_statement" && field(x, "right").is_some_and(|r| self.t(r).starts_with("range("));
            !counting && !nested(x) && may_loop(self, x)
        });
        if f.name.is_empty() && depth == 1 && counting && !self.name.starts_with("test") {
            self.spot(IssueKind::LoopWaste, 1, line(n), "함수 밖의 겹친 반복. 바깥 변수는 매번 사전에서 찾으므로 함수 안으로 옮기면 빨라짐");
        }
        let mut changed = self.py_changed(body);
        if let Some(l) = field(n, "left") {
            visit(l, &mut |x| {
                if x.kind() == "identifier" {
                    *changed.entry(self.t(x)).or_default() += 1;
                }
                true
            });
        }
        let small = field(n, "right").map(|r| self.t(r)).is_some_and(|r| {
            r.strip_prefix("range(").and_then(|x| x.strip_suffix(')')).and_then(int).is_some_and(|n| n <= 16)
        });
        self.py_growth(f, n, body, &changed);
        if !small {
            self.py_same(body, depth, &changed);
            if !inner {
                self.py_lookup(body, depth, &changed);
                self.py_elements(f, n, body, depth);
            }
        }
        if let Some(r) = field(n, "right").map(|r| self.t(r)).filter(|r| r.contains(".iterrows()")) {
            self.spot(IssueKind::PyScalar, 2, line(n), format!("{} 은 행마다 Series 를 새로 만듦. 열끼리 바로 셈하세요", short(r)));
        }
        self.py_loops(f, body, depth, torch);
    }

    /// 돌 때마다 같은 답이 나오는 계산
    fn py_same(&mut self, body: Node<'a>, depth: u8, changed: &FxHashMap<&'a str, u32>) {
        let mut found = vec![];
        let nodes = flat(body, |x| !nested(x) && !is_loop(x) && !matches!(x.kind(), "if_statement" | "try_statement" | "conditional_expression" | "list_comprehension" | "generator_expression"));
        for &(x, up) in &nodes {
            if x.kind() != "call" {
                continue;
            }
            let full = field(x, "function").map(|y| self.t(y)).unwrap_or("");
            let Some(heavy) = pure(full) else { continue };
            // 원소가 몇 개뿐인 작은 배열과 숫자 둘의 비교는 거의 들지 않는다.
            let v = args(x);
            let tiny = v.is_empty() || match tail(full) {
                "array" | "asarray" | "tensor" => v.first().is_none_or(|a| matches!(a.kind(), "list" | "tuple") && a.named_child_count() <= 8),
                "arange" | "linspace" | "eye" => v.iter().all(|a| int(self.t(*a)).is_some_and(|n| n <= 256)),
                "max" | "min" => v.len() >= 2,
                _ => false,
            };
            if tiny {
                continue;
            }
            let (mut fixed, mut any) = (true, false);
            for a in args(x) {
                let a = if a.kind() == "keyword_argument" { field(a, "value").unwrap_or(a) } else { a };
                visit(a, &mut |y| {
                    match y.kind() {
                        "identifier" => {
                            any = true;
                            fixed &= !changed.contains_key(self.t(y));
                        }
                        "attribute" => {
                            // `cfg.n` 은 cfg 만 본다.
                            let mut c = y;
                            while c.kind() == "attribute" {
                                match field(c, "object") {
                                    Some(o) => c = o,
                                    None => break,
                                }
                            }
                            if c.kind() == "identifier" {
                                any = true;
                                fixed &= !changed.contains_key(self.t(c));
                                return false;
                            }
                        }
                        "call" => fixed &= field(y, "function").is_some_and(|g| pure(self.t(g)).is_some() || self.t(g) == "len"),
                        _ => {}
                    }
                    true
                });
            }
            // 새 배열을 받아 고쳐 쓰는 것이면 바퀴마다 새로 있어야 한다.
            let target = nodes.get(up).filter(|p| p.0.kind() == "assignment").and_then(|p| field(p.0, "left")).map(|l| self.t(l));
            let reused = full != "re.compile" && target.is_some_and(|t| changed.get(t).is_some_and(|c| *c > 1));
            let literal = !any && (heavy || matches!(tail(full), "array" | "tensor" | "arange" | "linspace" | "eye"));
            if fixed && (any || literal) && !reused {
                let more = nodes.get(up).is_some_and(|p| p.0.kind() == "argument_list") && found.iter().any(|(l, _, _): &(u32, u8, String)| *l == line(x));
                if !more {
                    found.push((line(x), if depth >= 2 || (heavy && full != "re.compile") { 2 } else { 1 }, format!("{} 은 이 반복 내내 같은 값. 반복 앞에서 한 번만 셈하세요", short(self.t(x)))));
                }
            }
        }
        for (l, s, w) in found {
            self.spot(IssueKind::LoopWaste, s, l, w);
        }
    }

    /// 겹친 반복에서 되풀이해 찾는 긴 이름
    fn py_lookup(&mut self, body: Node<'a>, depth: u8, changed: &FxHashMap<&'a str, u32>) {
        if depth < 2 {
            return;
        }
        let mut seen: FxHashMap<&str, (u32, u32)> = FxHashMap::default();
        let nodes = flat(body, |x| !nested(x));
        for &(x, up) in nodes.iter().filter(|x| x.0.kind() == "attribute") {
            let called = nodes.get(up).is_some_and(|p| p.0.kind() == "call" && field(p.0, "function").is_some_and(|f| f.id() == x.id()));
            let inside = nodes.get(up).is_some_and(|p| p.0.kind() == "attribute");
            let t = self.t(x);
            let root = t.split('.').next().unwrap_or("");
            if called || inside || t.matches('.').count() < 2 || t.contains(['(', '[', '\n']) || changed.contains_key(root) {
                continue;
            }
            let e = seen.entry(t).or_insert((0, line(x)));
            e.0 += 1;
        }
        for (t, (n, l)) in seen {
            if n >= 3 {
                self.spot(IssueKind::LoopWaste, 1, l, format!("{t} 을 바퀴마다 {n}번 찾음. 반복 앞에서 지역 변수에 담아 두세요"));
            }
        }
    }

    /// 자랄수록 한 바퀴가 비싸지는 모양
    fn py_growth(&mut self, f: &PyFn<'a>, whole: Node<'a>, body: Node<'a>, changed: &FxHashMap<&'a str, u32>) {
        let mut found: Vec<(u8, u32, String)> = vec![];
        visit(body, &mut |x| {
            // 안쪽 반복은 따로 온다.
            if nested(x) || is_loop(x) {
                return false;
            }
            let l = line(x);
            let ty = |n: Node<'a>| f.types.get(self.t(n)).copied();
            match x.kind() {
                "augmented_assignment" => {
                    let (Some(a), Some(b)) = (field(x, "left"), field(x, "right")) else { return true };
                    let text = matches!(b.kind(), "string" | "concatenated_string") || (b.kind() == "binary_operator" && named(b).iter().any(|s| s.kind() == "string"));
                    if a.kind() == "identifier" && ty(a) == Some(Ty::Str) && text {
                        found.push((2, l, format!("{} 에 문자열을 덧붙일 때마다 전체를 새로 복사. 목록에 모아 ''.join() 하세요", self.t(a))));
                    }
                }
                "assignment" => {
                    let (Some(a), Some(b)) = (field(x, "left"), field(x, "right")) else { return true };
                    let ta = self.t(a);
                    let full = field(b, "function").map(|y| self.t(y)).unwrap_or("");
                    let grow = matches!(full, "np.append" | "np.concatenate" | "np.vstack" | "np.hstack" | "np.stack" | "torch.cat" | "torch.vstack" | "torch.hstack" | "pd.concat" | "np.insert")
                        || (tail(full) == "append" && ty(a) == Some(Ty::Frame));
                    // 통째로 이어 붙여야 자란다. `cat([x[:, :k], new])` 처럼 일부만 넣는 것은 크기가 그대로일 수 있다.
                    let uses = args(b).first().is_some_and(|&v| self.t(v) == ta || (matches!(v.kind(), "list" | "tuple") && named(v).iter().any(|y| self.t(*y) == ta)));
                    let own = uses || full == format!("{ta}.append");
                    if grow && own {
                        found.push((3, l, format!("{full} 이 매번 {ta} 전체를 새로 복사. 목록에 모아 반복 뒤에 한 번만 합치세요")));
                    }
                    if b.kind() == "binary_operator" && ty(a) == Some(Ty::List) && self.t(b).starts_with(&format!("{ta} + ")) {
                        found.push((2, l, format!("{ta} = {ta} + … 가 매번 목록 전체를 복사. append 나 extend 를 쓰세요")));
                    }
                }
                "call" => {
                    let full = field(x, "function").map(|y| self.t(y)).unwrap_or("");
                    let v = args(x);
                    let first = v.first().map(|a| self.t(*a)).unwrap_or("");
                    for (m, n) in [(".pop", 1), (".insert", 2)] {
                        let o = full.strip_suffix(m).unwrap_or("");
                        // 앞에서 빼며 끝까지 도는 줄(queue)이면 길어질 수 있다. 가끔 하나 빼는 것은 가볍게 알린다.
                        let queue = whole.kind() == "while_statement" && field(whole, "condition").is_some_and(|c| has_word(self.t(c), o));
                        if first == "0" && v.len() == n && !o.is_empty() && !matches!(f.types.get(o), Some(Ty::Dict | Ty::Frame)) {
                            found.push((if queue { 2 } else { 1 }, l, format!("{full}(0…) 은 나머지를 모두 한 칸씩 옮김. collections.deque 를 쓰세요")));
                        }
                    }
                }
                "comparison_operator" => {
                    let v = named(x);
                    let [a, b] = v[..] else { return true };
                    let o = self.src[a.end_byte()..b.start_byte()].trim();
                    if matches!(o, "in" | "not in") && a.kind() != "string" && b.kind() == "identifier" && ty(b) == Some(Ty::List) {
                        // 반복 밖에서 정해진 짧은 목록은 괜찮다.
                        let literal = f.flow.evs.iter().any(|e| e.name == self.t(b) && e.val.is_some_and(|v| v.kind() == "list" && v.named_child_count() > 0));
                        let grows = changed.contains_key(self.t(b));
                        if !literal || grows {
                            found.push((if grows { 2 } else { 1 }, l, format!("목록 {} 에 있는지 볼 때마다 처음부터 훑음. set 을 함께 두세요", self.t(b))));
                        }
                    }
                }
                _ => {}
            }
            true
        });
        for (s, l, w) in found {
            self.spot(IssueKind::Quadratic, s, l, w);
        }
    }

    /// 배열 원소를 인터프리터가 하나씩 셈한다. 두 첨자로 도는 것은 메모리 순서 항목에서 본다.
    fn py_elements(&mut self, f: &PyFn<'a>, n: Node<'a>, body: Node<'a>, depth: u8) {
        let Some(i) = field(n, "left").filter(|l| l.kind() == "identifier").map(|l| self.t(l)) else { return };
        if !field(n, "right").is_some_and(|r| self.t(r).starts_with("range(")) || depth > 1 {
            return;
        }
        let mut hit: Option<(u32, &str, Ty)> = None;
        let nodes = flat(body, |x| !nested(x));
        for (at, &(x, up)) in nodes.iter().enumerate() {
            let _ = at;
            if x.kind() != "subscript" {
                continue;
            }
            let (Some(v), Some(ix)) = (field(x, "value"), field(x, "subscript")) else { continue };
            let Some(t) = f.types.get(self.t(v)).copied().filter(|t| matches!(t, Ty::Array | Ty::Tensor)) else { continue };
            // 원소끼리 바로 셈하는 자리만 본다. 행 하나를 꺼내 함수에 넘기는 것은 괜찮다.
            let math = nodes.get(up).is_some_and(|p| matches!(p.0.kind(), "binary_operator" | "augmented_assignment"))
                // `min(x[i], 0.5)` 도 원소 하나를 셈하는 것이다.
                || nodes.get(up).is_some_and(|p| {
                    p.0.kind() == "argument_list"
                        && nodes.get(p.1).and_then(|c| field(c.0, "function")).is_some_and(|f| matches!(self.t(f), "min" | "max" | "abs") || self.t(f).starts_with("math."))
                });
            if math && ix.kind() != "slice" && has_word(self.t(ix), i) {
                hit = hit.or(Some((line(x), self.t(v), t)));
            }
        }
        if let Some((l, v, t)) = hit {
            let more = if t == Ty::Tensor { " 텐서는 원소마다 객체를 새로 만들어 더 느림" } else { "" };
            self.spot(IssueKind::PyScalar, 2, l, format!("{v} 의 원소를 파이썬이 하나씩 셈함. 배열 전체로 한 번에 셈하거나 @njit 을 붙이세요.{more}"));
        }
    }

    fn py_torch(&mut self, f: &PyFn<'a>) {
        let body = self.t(f.body);
        let quiet = ["no_grad", "inference_mode"].iter().any(|k| body.contains(k) || f.deco.contains(k));
        let mut loops: Vec<(Node<'a>, u8)> = vec![];
        fn go<'a>(n: Node<'a>, d: u8, top: usize, out: &mut Vec<(Node<'a>, u8)>) {
            if n.id() != top && matches!(n.kind(), "function_definition" | "class_definition") {
                return;
            }
            out.push((n, d));
            let b = is_loop(n).then(|| field(n, "body")).flatten().map(|b| b.id());
            for c in named(n) {
                go(c, d + (Some(c.id()) == b) as u8, top, out);
            }
        }
        go(f.body, 0, f.body.id(), &mut loops);
        let losses: FxHashSet<&str> = loops
            .iter()
            .filter(|x| x.0.kind() == "call")
            .filter_map(|x| field(x.0, "function").and_then(|g| self.t(g).strip_suffix(".backward")))
            .collect();
        for (n, d) in loops {
            let l = line(n);
            match n.kind() {
                "call" => {
                    let full = field(n, "function").map(|x| self.t(x)).unwrap_or("");
                    let t = self.t(n);
                    if matches!(tail(full), "cuda" | "to") {
                        let src = full.strip_prefix("torch.").and_then(|r| r.split('(').next()).unwrap_or("");
                        if MAKES.contains(&src) && (t.contains("cuda") || t.contains("device")) {
                            self.spot(IssueKind::GpuHabit, if d > 0 { 2 } else { 1 }, l, format!("torch.{src} 를 CPU 에서 만들어 GPU 로 옮김. device= 로 처음부터 GPU 에 만드세요"));
                        }
                    }
                    if tail(full) == "DataLoader" && !t.contains("num_workers") && !t.contains("**") {
                        let gpu = self.src.contains("cuda");
                        self.spot(IssueKind::GpuHabit, if gpu { 2 } else { 1 }, l, "DataLoader 에 num_workers 가 없어 학습이 데이터를 읽는 동안 멈춤");
                    }
                    if full == "torch.cuda.empty_cache" && d > 0 {
                        self.spot(IssueKind::GpuHabit, 1, l, "반복마다 empty_cache. 다음 할당이 느려짐. 조각난 메모리(OOM) 때문에 넣은 것이 아니라면 빼세요");
                    }
                    if let Some(m) = full.strip_suffix(".eval") {
                        let runs = f.calls.iter().any(|c| c.1 >= l && c.0.strip_prefix(m).is_some_and(|r| matches!(r, "" | ".generate" | ".forward")));
                        if !quiet && runs && !m.contains('(') && losses.is_empty() {
                            self.spot(IssueKind::GpuHabit, 2, l, format!("{m} 을 평가하면서 기울기를 위한 값을 모두 간직함. torch.no_grad() 로 감싸세요"));
                        }
                    }
                }
                "augmented_assignment" if d > 0 => {
                    let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { continue };
                    let (ta, tb) = (self.t(a), self.t(b));
                    let graph = has_word(tb, "loss") && losses.contains("loss") && !["item()", "detach()", "float(", ".data"].iter().any(|k| tb.contains(k));
                    if graph && !losses.contains(ta) {
                        self.spot(IssueKind::GpuHabit, 3, l, format!("{ta} 에 loss 를 그대로 더해 바퀴마다 계산 그래프가 쌓임. loss.detach() 를 더하세요"));
                    }
                }
                _ => {}
            }
        }
    }
}
