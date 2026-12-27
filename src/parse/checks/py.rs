//! 파이썬: None, 나눠 쓰는 기본값, 웹 입력, 잠금
use super::c::{lock_name, short};
use super::flow::{Flow, Role};
use super::*;
use rustc_hash::FxHashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    List,
    Str,
    Dict,
    Array,
    Tensor,
    Frame,
}

pub struct PyFn<'a> {
    pub node: Node<'a>,
    pub body: Node<'a>,
    pub name: &'a str,
    /// 데코레이터들의 글
    pub deco: &'a str,
    pub params: Vec<(&'a str, &'a str)>,
    pub flow: Flow<'a>,
    pub types: FxHashMap<&'a str, Ty>,
    pub calls: Vec<(&'a str, u32, usize, u32)>,
}

const SLOW: [&str; 20] = [
    "time.sleep", "sleep", "requests.get", "requests.post", "requests.put", "requests.request", "httpx.get", "httpx.post", "urlopen", "urllib.request.urlopen",
    "subprocess.run", "subprocess.call", "subprocess.check_call", "subprocess.check_output", "os.system", "input", "urlretrieve", "socket.create_connection",
    "recv", "accept",
];

pub fn nested(n: Node) -> bool {
    matches!(n.kind(), "function_definition" | "class_definition" | "lambda")
}

impl<'a> PyFn<'a> {
    /// `x`, `self.a.b`
    pub fn key(&self, ck: &Ck<'a>, n: Node<'a>) -> Option<&'a str> {
        let mut c = n;
        while c.kind() == "attribute" {
            c = field(c, "object")?;
        }
        (c.kind() == "identifier").then(|| ck.t(n))
    }

    fn lv(&mut self, ck: &Ck<'a>, n: Node<'a>, role: Role, br: u32, note: &'a str) {
        match n.kind() {
            "identifier" => self.flow.push(ck.t(n), role, line(n), br, note, None),
            "attribute" => {
                if let Some(k) = self.key(ck, n) {
                    self.flow.push(k, role, line(n), br, note, None);
                }
                if let (Some(o), Some(a)) = (field(n, "object"), field(n, "attribute")) {
                    self.lv(ck, o, Role::Deref, br, ck.t(a));
                }
            }
            "subscript" => {
                if let Some(o) = field(n, "value") {
                    self.lv(ck, o, Role::Deref, br, "[]");
                }
                for i in fields(n, "subscript") {
                    self.go(ck, i, br);
                }
            }
            "parenthesized_expression" => {
                if let Some(c) = n.named_child(0) {
                    self.lv(ck, c, role, br, note);
                }
            }
            _ => self.go(ck, n, br),
        }
    }

    fn cond(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        match n.kind() {
            "identifier" | "attribute" => self.lv(ck, n, Role::Check, br, "널"),
            "parenthesized_expression" | "not_operator" | "boolean_operator" => {
                for c in named(n) {
                    self.cond(ck, c, br);
                }
            }
            "comparison_operator" => {
                let t = ck.t(n);
                let note = if t.contains("None") { "널" } else { "비교" };
                for c in named(n) {
                    if self.key(ck, c).is_some() {
                        self.lv(ck, c, Role::Check, br, note);
                    } else {
                        self.go(ck, c, br);
                    }
                }
            }
            "named_expression" => {
                self.go(ck, n, br);
                if let Some(x) = field(n, "name") {
                    self.lv(ck, x, Role::Check, br, "널");
                }
            }
            _ => self.go(ck, n, br),
        }
    }

    fn all(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        for c in named(n) {
            self.go(ck, c, br);
        }
    }

    fn bind(&mut self, ck: &Ck<'a>, l: Node<'a>, br: u32, val: Option<Node<'a>>) {
        match l.kind() {
            "identifier" => {
                if let Some(t) = val.and_then(|v| ty_of(ck.t(v), v.kind())) {
                    self.types.insert(ck.t(l), t);
                }
                self.flow.push(ck.t(l), Role::Assign, line(l), br, "", val)
            }
            "attribute" => {
                if let Some(o) = field(l, "object") {
                    self.lv(ck, o, Role::Deref, br, "=");
                }
                if let Some(k) = self.key(ck, l) {
                    self.flow.push(k, Role::Assign, line(l), br, "", val);
                }
            }
            "subscript" => self.lv(ck, l, Role::Read, br, ""),
            _ => {
                for c in named(l) {
                    self.bind(ck, c, br, None);
                }
            }
        }
    }

    fn call(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        let Some(f) = field(n, "function") else { return };
        let full = ck.t(f);
        match f.kind() {
            "attribute" => {
                if let (Some(o), Some(a)) = (field(f, "object"), field(f, "attribute")) {
                    self.lv(ck, o, Role::Deref, br, ck.t(a));
                }
            }
            "identifier" => {}
            _ => self.go(ck, f, br),
        }
        let check = matches!(full, "isinstance" | "hasattr" | "callable" | "bool") || full.contains("assert") || full.contains("check");
        for a in args(n) {
            let a = if a.kind() == "keyword_argument" { field(a, "value").unwrap_or(a) } else { a };
            if self.key(ck, a).is_some() {
                self.lv(ck, a, if check { Role::Check } else { Role::Arg }, br, full);
            } else {
                self.go(ck, a, br);
            }
        }
        self.calls.push((full, line(n), self.flow.evs.len(), br));
    }

    fn go(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        match n.kind() {
            "comment" | "string" if named(n).iter().all(|c| c.kind() != "interpolation") => {}
            "identifier" | "attribute" | "subscript" => self.lv(ck, n, Role::Read, br, ""),
            "call" => self.call(ck, n, br),
            "assignment" => {
                let (Some(l), r) = (field(n, "left"), field(n, "right")) else { return };
                if let Some(r) = r {
                    self.go(ck, r, br);
                }
                self.bind(ck, l, br, r);
            }
            "augmented_assignment" => {
                if let (Some(l), Some(r)) = (field(n, "left"), field(n, "right")) {
                    self.go(ck, r, br);
                    self.lv(ck, l, Role::Read, br, "+=");
                }
            }
            "named_expression" => {
                if let (Some(l), Some(r)) = (field(n, "name"), field(n, "value")) {
                    self.go(ck, r, br);
                    self.bind(ck, l, br, Some(r));
                }
            }
            "if_statement" | "elif_clause" | "while_statement" => {
                let c = field(n, "condition");
                let guard = c.map(|c| ck.t(c)).unwrap_or("");
                if let Some(c) = c {
                    self.cond(ck, c, br);
                }
                let w = (n.kind() == "while_statement") as u8;
                self.flow.loops += w;
                for x in named(n) {
                    if Some(x.id()) == c.map(|c| c.id()) {
                        continue;
                    }
                    // elif 의 조건은 앞 조건이 거짓일 때만 본다.
                    let b = self.flow.branch(br, guard, false, false);
                    self.go(ck, x, b);
                }
                self.flow.loops -= w;
            }
            "conditional_expression" => {
                let v = named(n);
                if let [a, c, b] = v[..] {
                    self.cond(ck, c, br);
                    let (x, y) = (self.flow.branch(br, ck.t(c), false, false), self.flow.branch(br, ck.t(c), false, false));
                    self.go(ck, a, x);
                    self.go(ck, b, y);
                }
            }
            "assert_statement" | "comparison_operator" | "boolean_operator" | "not_operator" => {
                if n.kind() == "assert_statement" {
                    for c in named(n) {
                        self.cond(ck, c, br);
                    }
                } else {
                    self.cond(ck, n, br)
                }
            }
            "for_statement" => {
                if let Some(r) = field(n, "right") {
                    self.go(ck, r, br);
                }
                self.flow.loops += 1;
                let b = self.flow.branch(br, "", false, false);
                if let Some(l) = field(n, "left") {
                    self.bind(ck, l, b, None);
                }
                if let Some(x) = field(n, "body") {
                    self.go(ck, x, b);
                }
                self.flow.loops -= 1;
                if let Some(x) = field(n, "alternative") {
                    self.go(ck, x, br);
                }
            }
            "list_comprehension" | "set_comprehension" | "generator_expression" | "dictionary_comprehension" => {
                let b = self.flow.branch(br, "", false, false);
                for c in named(n).into_iter().filter(|c| c.kind() == "for_in_clause") {
                    if let Some(r) = field(c, "right") {
                        self.go(ck, r, b);
                    }
                    if let Some(l) = field(c, "left") {
                        self.bind(ck, l, b, None);
                    }
                }
                for c in named(n).into_iter().filter(|c| c.kind() == "if_clause") {
                    for x in named(c) {
                        self.cond(ck, x, b);
                    }
                }
                if let Some(x) = field(n, "body") {
                    self.go(ck, x, b);
                }
            }
            "except_clause" | "case_clause" | "else_clause" => {
                let b = self.flow.branch(br, "", false, false);
                self.all(ck, n, b);
            }
            "with_statement" => {
                let b = self.flow.branch(br, "", true, false);
                let mut items = vec![];
                visit(n, &mut |x| {
                    if x.kind() == "with_item" {
                        items.extend(field(x, "value"));
                    }
                    !matches!(x.kind(), "block" | "with_item")
                });
                for i in items {
                    self.go(ck, i, b);
                    let name = lock_name(ck.t(i)).to_lowercase();
                    if self.key(ck, i).is_some() && ["lock", "mutex"].iter().any(|k| name.contains(k)) {
                        self.flow.push(ck.t(i), Role::Lock, line(i), b, "raii", None);
                    }
                }
                if let Some(x) = field(n, "body") {
                    self.go(ck, x, b);
                }
            }
            "as_pattern" => {
                let v = n.named_child(0);
                if let Some(v) = v {
                    self.go(ck, v, br);
                }
                if let Some(a) = field(n, "alias") {
                    self.bind(ck, a.named_child(0).unwrap_or(a), br, v);
                }
            }
            "lambda" => {
                let b = self.flow.branch(br, "", false, true);
                if let Some(x) = field(n, "body") {
                    self.go(ck, x, b);
                }
            }
            // 안쪽 함수는 따로 본다.
            "function_definition" | "class_definition" | "decorated_definition" => {}
            "return_statement" | "raise_statement" => {
                self.all(ck, n, br);
                self.flow.push("", Role::Exit, line(n), br, ck.t(n), n.named_child(0));
            }
            _ => self.all(ck, n, br),
        }
    }
}

fn ty_of(t: &str, kind: &str) -> Option<Ty> {
    let f = t.split('(').next().unwrap_or("");
    Some(match kind {
        "list" | "list_comprehension" => Ty::List,
        "string" => Ty::Str,
        "dictionary" => Ty::Dict,
        "call" => match f {
            "list" | "sorted" => Ty::List,
            "str" => Ty::Str,
            "dict" => Ty::Dict,
            _ if f.ends_with(".split") || f.ends_with(".readlines") || f.ends_with(".splitlines") || f.ends_with(".tolist") => Ty::List,
            "np.random.default_rng" | "np.load" | "np.dtype" | "torch.device" | "torch.load" | "torch.cuda.is_available" => return None,
            _ if f.starts_with("np.") || f.starts_with("numpy.") => Ty::Array,
            "torch.tensor" | "torch.zeros" | "torch.ones" | "torch.rand" | "torch.randn" | "torch.empty" | "torch.full" | "torch.arange" | "torch.linspace"
            | "torch.zeros_like" | "torch.ones_like" | "torch.cat" | "torch.stack" => Ty::Tensor,
            _ if f.starts_with("pd.read_") || f == "pd.DataFrame" => Ty::Frame,
            _ => return None,
        },
        _ => return None,
    })
}

impl<'a> Ck<'a> {
    pub fn py(&mut self, root: Node<'a>) {
        let mut fns: Vec<(Node<'a>, &'a str)> = vec![];
        visit(root, &mut |n| {
            match n.kind() {
                "decorated_definition" => {
                    if let Some(d) = field(n, "definition").filter(|d| d.kind() == "function_definition") {
                        fns.push((d, &self.src[n.start_byte()..d.start_byte()]));
                    }
                }
                "function_definition" => fns.push((n, "")),
                _ => {}
            }
            // 함수는 문장 자리에만 온다.
            !matches!(n.kind(), "expression_statement" | "return_statement" | "import_statement" | "import_from_statement" | "parameters" | "comment" | "decorator" | "type")
        });
        // 데코레이터가 붙은 함수는 두 번 들어온다. 앞의 것을 남긴다.
        let mut seen = FxHashSet::default();
        fns.retain(|f| seen.insert(f.0.id()));
        for (n, deco) in fns {
            let Some(body) = field(n, "body") else { continue };
            let params = field(n, "parameters").map(named).unwrap_or_default().into_iter().filter_map(|p| self.py_param(p)).collect();
            let name = field(n, "name").map(|x| self.t(x)).unwrap_or("");
            let mut f = PyFn { node: n, body, name, deco, params, flow: Flow::new(), types: FxHashMap::default(), calls: vec![] };
            for i in 0..f.params.len() {
                let (p, t) = f.params[i];
                let ty = match t {
                    t if t.contains("ndarray") || t.contains("NDArray") => Some(Ty::Array),
                    t if t.ends_with("Tensor") => Some(Ty::Tensor),
                    t if t.ends_with("DataFrame") => Some(Ty::Frame),
                    t if t.starts_with("list") || t.starts_with("List") => Some(Ty::List),
                    _ => None,
                };
                f.types.extend(ty.map(|t| (p, t)));
                f.flow.push(p, Role::Assign, line(n), 0, "param", None);
            }
            self.py_nullable(&f);
            self.py_defaults(&f);
            self.py_web(&f);
            self.py_body(f);
        }
        let f = PyFn { node: root, body: root, name: "", deco: "", params: vec![], flow: Flow::new(), types: FxHashMap::default(), calls: vec![] };
        self.py_body(f);
        for n in named(root) {
            if n.kind() == "import_from_statement" && named(n).iter().any(|c| c.kind() == "wildcard_import") && !matches!(self.name, "__init__.py") && !self.name.ends_with("_pb2.py") {
                self.spot(IssueKind::WildImport, 1, line(n), format!("{}: 이름이 어디서 왔는지 이 파일만 보고는 알 수 없음", short(self.t(n))));
            }
        }
    }

    fn py_param(&self, p: Node<'a>) -> Option<(&'a str, &'a str)> {
        let ty = field(p, "type").map(|t| self.t(t)).unwrap_or("");
        let n = field(p, "name").or_else(|| if p.kind() == "identifier" { Some(p) } else { p.named_child(0) })?;
        (n.kind() == "identifier").then(|| (self.t(n), ty))
    }

    fn py_body(&mut self, mut f: PyFn<'a>) {
        let body = f.body;
        f.go(self, body, 0);
        self.py_none(&f);
        self.py_locks(&f);
        self.py_syntax(&f);
        self.py_fast(&f);
    }

    /// None 과 값을 섞어 돌려주는 함수
    fn py_nullable(&mut self, f: &PyFn<'a>) {
        let (mut none, mut value) = (false, false);
        let lazy = self.t(f.body).contains("yield");
        visit(f.body, &mut |n| {
            match n.kind() {
                "return_statement" => match n.named_child(0) {
                    Some(v) if v.kind() != "none" => value = true,
                    Some(_) => none = true,
                    None => none = true,
                },
                "yield" => none = false,
                _ => {}
            }
            !nested(n) && (lazy || !matches!(n.kind(), "expression_statement" | "return_statement" | "comment"))
        });
        if none && value {
            self.nullable.push(line(f.node));
        }
    }

    fn py_may_none(&self, f: &PyFn<'a>, v: Node<'a>) -> Option<(String, u8, Option<String>)> {
        if v.kind() != "call" {
            return None;
        }
        let fun = field(v, "function")?;
        let full = self.t(fun);
        let name = tail(full);
        let owner = full[..full.len() - name.len()].trim_end_matches('.').to_lowercase();
        let list = args(v);
        if matches!(name, "match" | "search" | "fullmatch") && (["re", "regex"].contains(&&*owner) || ["pattern", "regex", "_re"].iter().any(|k| owner.ends_with(k))) {
            return Some((format!("{name} 는 맞는 것이 없으면 None"), 2, None));
        }
        if list.len() == 1 && matches!(full, "os.environ.get" | "os.getenv" | "shutil.which") {
            return Some((format!("{full} 은 없으면 None"), 3, None));
        }
        if name == "get" && list.len() == 1 && list[0].kind() == "string" && fun.kind() == "attribute" {
            let key = self.t(list[0]).trim_matches(['"', '\'']);
            let http = ["request", "session", "client", "http", "api", "queue"].iter().any(|k| owner.contains(k)) || key.starts_with(['/', 'h']) && key.contains('/');
            return (!http).then(|| (format!("get({}) 은 없으면 None", self.t(list[0])), 2, None));
        }
        let plain = fun.kind() == "identifier" || owner == "self" || (fun.kind() == "attribute" && !owner.contains('(') && !f.types.contains_key(owner.as_str()));
        plain.then(|| (format!("{name} 은 None 을 돌려주기도 함"), 2, Some(name.to_string())))
    }

    fn py_none(&mut self, f: &PyFn<'a>) {
        let fl = &f.flow;
        for (i, e) in fl.evs.iter().enumerate().filter(|(_, e)| e.role == Role::Assign) {
            let Some((why, sev, need)) = e.val.and_then(|v| self.py_may_none(f, v)) else { continue };
            for (_, u) in fl.after(i, e.name) {
                if u.role == Role::Check {
                    break;
                }
                if u.role == Role::Deref {
                    if fl.dominates(e.branch, u.branch) {
                        self.spot(IssueKind::NullDeref, sev, u.line, format!("{} 이 None 인지 확인하지 않고 씀. {why}", e.name));
                        self.out.spots.last_mut().unwrap().need = need;
                    }
                    break;
                }
            }
        }
        // `re.match(..).group()` 처럼 이름 없이 바로 이어 쓰는 것
        let mut found = vec![];
        let nodes = flat(f.body, |n| n.id() == f.body.id() || !matches!(n.kind(), "function_definition" | "class_definition"));
        for &(n, up) in &nodes {
            let v = match n.kind() {
                "attribute" => field(n, "object"),
                "subscript" => field(n, "value"),
                _ => None,
            };
            if let Some((why, sev, need)) = v.and_then(|v| self.py_may_none(f, v)) {
                // `a().b if a() else …` 처럼 앞에서 같은 호출을 확인했다.
                let call = self.t(v.unwrap());
                let mut p = up;
                let mut asked = false;
                while let Some(&(y, next)) = nodes.get(p) {
                    asked |= match y.kind() {
                        "conditional_expression" | "boolean_operator" | "list_comprehension" | "generator_expression" | "dictionary_comprehension" => self.t(y).matches(call).count() > 1,
                        "if_statement" | "elif_clause" => field(y, "condition").is_some_and(|c| c.end_byte() <= n.start_byte() && self.t(c).contains(call)),
                        _ => false,
                    };
                    p = next;
                }
                if asked {
                    continue;
                }
                found.push((sev, line(n), format!("None 일 수 있는 결과에 바로 이어 씀. {why}"), need));
            }
        }
        for (sev, l, what, need) in found {
            self.spot(IssueKind::NullDeref, sev, l, what);
            self.out.spots.last_mut().unwrap().need = need;
        }
    }

    fn py_defaults(&mut self, f: &PyFn<'a>) {
        for p in field(f.node, "parameters").map(named).unwrap_or_default() {
            let (Some(name), Some(v)) = (field(p, "name"), field(p, "value")) else { continue };
            let t = self.t(v);
            let shared = matches!(v.kind(), "list" | "dictionary" | "set") || matches!(t, "list()" | "dict()" | "set()" | "defaultdict(list)");
            if !shared {
                continue;
            }
            let name = self.t(name);
            // 일부러 값을 남겨 두는 캐시
            if name.starts_with('_') || name.contains("cache") || name.contains("memo") {
                continue;
            }
            let mut kept = None;
            visit(f.body, &mut |n| {
                let hit = match n.kind() {
                    "call" => field(n, "function").is_some_and(|x| {
                        self.t(x).strip_prefix(name).is_some_and(|r| matches!(r, ".append" | ".extend" | ".add" | ".update" | ".insert" | ".pop" | ".setdefault" | ".remove" | ".clear"))
                    }),
                    "assignment" => {
                        field(n, "left").is_some_and(|l| l.kind() == "subscript" && self.t(l).starts_with(&format!("{name}[")))
                            || (field(n, "right").is_some_and(|r| self.t(r) == name) && field(n, "left").is_some_and(|l| l.kind() == "attribute"))
                    }
                    "augmented_assignment" => field(n, "left").is_some_and(|l| self.t(l) == name),
                    "return_statement" => n.named_child(0).is_some_and(|r| self.t(r) == name),
                    _ => false,
                };
                if hit {
                    kept = kept.or(Some(line(n)));
                }
                true
            });
            // 읽기만 하면 아직은 괜찮다.
            if let Some(at) = kept {
                self.spot(IssueKind::SharedDefault, 3, line(p), format!("기본값 {name}={t} 은 모든 호출이 나눠 쓰는데 {at}줄에서 바꾸거나 밖에 넘김"));
            }
        }
    }

    fn py_locks(&mut self, f: &PyFn<'a>) {
        let fl = &f.flow;
        for (i, a) in fl.evs.iter().enumerate().filter(|(_, e)| e.role == Role::Lock) {
            let id = lock_name(a.name);
            self.out.locks.push((NONE, a.line, id.clone()));
            for b in fl.evs[i + 1..].iter().filter(|e| e.role == Role::Lock && fl.inside(a.branch, e.branch)) {
                self.out.held.push(Held { sym: NONE, line: b.line, lock: id.clone(), call: false, what: lock_name(b.name) });
            }
            for &(name, l, _, br) in f.calls.iter().filter(|c| c.2 > i && fl.inside(a.branch, c.3) && !fl.in_lambda(c.3)) {
                let _ = br;
                if SLOW.contains(&name) || (name.contains('.') && matches!(tail(name), "recv" | "accept" | "sendall" | "urlopen")) {
                    self.spot(IssueKind::LockHeld, 2, l, format!("{}줄에서 잡은 {id} 을 쥔 채 {name} 를 부름", a.line));
                } else {
                    self.out.held.push(Held { sym: NONE, line: l, lock: id.clone(), call: true, what: tail(name).to_string() });
                }
            }
        }
        let again: Vec<String> = fl.evs.iter().filter(|e| e.role == Role::Assign && e.val.is_some_and(|v| self.t(v).ends_with("RLock()"))).map(|e| lock_name(e.name)).collect();
        self.out.reentrant.extend(again);
        // 예외가 나면 풀리지 않는 잠금
        for &(name, l, _, _) in &f.calls {
            let Some(o) = name.strip_suffix(".acquire") else { continue };
            let t = self.t(f.body);
            let safe = t.contains("finally") && t.contains(&format!("{o}.release()"));
            if !safe && t.contains(&format!("{o}.release()")) {
                self.spot(IssueKind::LeakPath, 2, l, format!("{o} 을 잡고 푸는 사이에 예외가 나면 풀리지 않음. with {o}: 를 쓰세요"));
            }
        }
    }

    fn py_syntax(&mut self, f: &PyFn<'a>) {
        let secret_ctx = |names: &[&str]| names.iter().any(|s| text::secret_name(s));
        let nodes = flat(f.body, |n| n.id() == f.body.id() || !matches!(n.kind(), "function_definition" | "class_definition"));
        for (at, &(n, _)) in nodes.iter().enumerate() {
            let l = line(n);
            let up = |mut i: usize, k: &str| -> Option<Node<'a>> {
                for _ in 0..8 {
                    i = nodes.get(i)?.1;
                    let x = nodes.get(i)?.0;
                    if x.kind() == k {
                        return Some(x);
                    }
                }
                None
            };
            match n.kind() {
                "comparison_operator" => {
                    let t = self.t(n);
                    let v = named(n);
                    let [a, b] = v[..] else { continue };
                    let o = self.src[a.end_byte()..b.start_byte()].trim();
                    if matches!(o, "is" | "is not") && [a, b].iter().any(|x| matches!(x.kind(), "string" | "integer" | "float" | "list" | "tuple")) {
                        self.spot(IssueKind::OddCondition, 3, l, format!("{o} 는 값이 아니라 같은 객체인지 봄: {}", short(t)));
                    }
                    if matches!(o, "==" | "!=") {
                        for (s, x) in [(a, b), (b, a)] {
                            if s.kind() == "float" && c_style::inexact(self.t(s)) && x.kind() != "float" {
                                self.spot(IssueKind::OddCondition, 2, l, format!("반올림이 섞이는 실수를 {o} 로 비교: {}", short(t)));
                            }
                        }
                    }
                    // x == x 는 NaN 인지 보는 흔한 방법이다.
                    if !matches!(o, "==" | "!=") && self.t(a) == self.t(b) && !self.t(a).contains('(') {
                        self.spot(IssueKind::OddCondition, 2, l, format!("양쪽이 같은 식: {}", short(t)));
                    }
                }
                "assert_statement" => {
                    let first = n.named_child(0);
                    if first.is_some_and(|x| x.kind() == "tuple" && x.named_child_count() >= 2) {
                        self.spot(IssueKind::OddCondition, 3, l, "괄호로 묶은 assert 는 튜플이라 늘 참. 아무것도 확인하지 않음");
                    }
                }
                "finally_clause" => {
                    visit(n, &mut |x| {
                        if x.kind() == "return_statement" {
                            self.spot(IssueKind::OddCondition, 2, line(x), "finally 안의 return 이 올라가던 예외를 지움");
                        }
                        !nested(x)
                    });
                }
                "for_statement" => self.py_mutation(n),
                "match_statement" => {
                    let mut labels = vec![];
                    visit(n, &mut |x| {
                        if x.kind() == "case_pattern" {
                            labels.push(self.t(x).trim_matches(['"', '\'']).to_string());
                            return false;
                        }
                        x.id() == n.id() || x.kind() != "match_statement"
                    });
                    labels.retain(|l| l != "_");
                    self.out.switches.push((NONE, l, labels));
                }
                "if_statement" => {
                    // `if kind == "a": … elif kind == "b": …`
                    let mut labels = vec![];
                    let mut on = None;
                    let conds = std::iter::once(n).chain(fields(n, "alternative")).filter_map(|x| field(x, "condition"));
                    for c in conds {
                        let v = named(c);
                        let [a, b] = v[..] else { continue };
                        let eq = c.kind() == "comparison_operator" && self.src[a.end_byte()..b.start_byte()].trim() == "==";
                        if eq && on.is_none_or(|o| o == self.t(a)) && matches!(b.kind(), "string" | "attribute") {
                            on = Some(self.t(a));
                            labels.push(tail(self.t(b).trim_matches(['"', '\''])).to_string());
                        }
                    }
                    self.out.switches.push((NONE, l, labels));
                }
                "integer" | "float" => {
                    let table = ["list", "tuple", "dictionary", "set", "subscript", "slice"].iter().any(|k| up(at, k).is_some());
                    if !f.name.is_empty() && !table {
                        self.number(self.t(n), l);
                    }
                }
                "expression_statement" => {
                    let Some(c) = n.named_child(0).filter(|c| c.kind() == "call") else { continue };
                    let name = field(c, "function").map(|x| self.t(x)).unwrap_or("");
                    if name == "subprocess.run" && !self.t(c).contains("check=") {
                        self.spot(IssueKind::IgnoredResult, 1, l, "subprocess.run 이 실패해도 그대로 지나감. check=True 를 주면 예외가 남");
                    }
                }
                "call" => {
                    let full = field(n, "function").map(|x| self.t(x)).unwrap_or("");
                    let name = tail(full);
                    let t = self.t(n);
                    let target = up(at, "assignment").and_then(|a| field(a, "left")).map(|x| self.t(x)).unwrap_or("");
                    let near = [f.name, tail(target)];
                    if full.starts_with("random.") && matches!(name, "choice" | "choices" | "randint" | "random" | "getrandbits" | "sample" | "randrange") && secret_ctx(&near) {
                        self.spot(IssueKind::WeakSecurity, 3, l, format!("{full} 은 다음 값을 짐작할 수 있음. secrets 모듈을 쓰세요"));
                    }
                    let hash = matches!(full, "hashlib.md5" | "hashlib.sha1") && !t.contains("usedforsecurity=False");
                    if hash && (secret_ctx(&near) || ["password", "passwd", "secret", "token"].iter().any(|k| t.to_lowercase().contains(k))) {
                        self.spot(IssueKind::WeakSecurity, 3, l, format!("비밀값을 {full} 로 바꿈. 너무 빨라서 되짚어 찾기 쉬움"));
                    }
                    if t.contains("verify=False") && (full.starts_with("requests.") || full.starts_with("httpx.") || full.contains("session") || full.contains("client")) && !args(n).iter().all(|a| !self.t(*a).starts_with("verify")) {
                        self.spot(IssueKind::WeakSecurity, 3, l, "인증서를 확인하지 않아 중간에서 가로채도 모름");
                    }
                    if full == "ssl._create_unverified_context" {
                        self.spot(IssueKind::WeakSecurity, 3, l, "인증서를 확인하지 않는 연결을 만듦");
                    }
                    if name == "run" && args(n).iter().any(|a| self.t(*a).replace(' ', "") == "debug=True") && self.src.contains("lask") {
                        self.spot(IssueKind::WeakSecurity, 2, l, "디버그 모드는 웹에서 아무 코드나 돌릴 수 있는 창을 염");
                    }
                    if full == "tempfile.mktemp" {
                        self.spot(IssueKind::WeakSecurity, 2, l, "mktemp 는 이름을 짓고 여는 사이에 다른 프로그램이 끼어들 수 있음");
                    }
                    if name == "extractall" && self.src.contains("tarfile") && !t.contains("filter") {
                        let owner = full.trim_end_matches(".extractall");
                        let zip = f.flow.evs.iter().any(|e| e.name == owner && e.val.is_some_and(|v| self.t(v).contains("ZipFile")));
                        if !zip {
                            self.spot(IssueKind::WebTaint, 2, l, "압축 파일 안의 ../ 경로가 폴더 밖에 파일을 쓸 수 있음. filter='data' 를 주세요 (3.14 부터는 기본값)");
                        }
                    }
                }
                "attribute" if self.t(n).ends_with("MODE_ECB") => {
                    self.spot(IssueKind::WeakSecurity, 3, l, "ECB 방식은 같은 내용이 같은 암호문이 되어 무늬가 남음");
                }
                _ => {}
            }
        }
        // 반복 변수를 나중에 읽는 lambda
        for &(n, _) in nodes.iter().filter(|x| x.0.kind() == "for_statement") {
            let (Some(v), Some(b)) = (field(n, "left"), field(n, "body")) else { continue };
            let mut vars = vec![];
            visit(v, &mut |x| {
                if x.kind() == "identifier" {
                    vars.push(self.t(x));
                }
                true
            });
            let inner = flat(b, |_| true);
            for (i, &(x, _)) in inner.iter().enumerate().filter(|(_, x)| x.0.kind() == "lambda") {
                let params = field(x, "parameters").map(|p| self.t(p)).unwrap_or("");
                let body = field(x, "body").map(|p| self.t(p)).unwrap_or("");
                let Some(v) = vars.iter().find(|v| has_word(body, v) && !has_word(params, v)) else { continue };
                // 나중에 불리도록 간직하는 자리에 놓인 것만 본다.
                let mut p = inner[i].1;
                let kept = loop {
                    let Some(&(y, next)) = inner.get(p) else { break false };
                    match y.kind() {
                        "argument_list" | "keyword_argument" | "parenthesized_expression" | "list" | "dictionary" | "pair" | "tuple" => p = next,
                        "assignment" => break field(y, "left").is_some_and(|l| l.kind() == "subscript"),
                        "call" => {
                            let f = field(y, "function").map(|f| tail(self.t(f))).unwrap_or("");
                            break matches!(f, "append" | "connect" | "Thread" | "submit" | "Timer" | "after" | "bind" | "add_command" | "Button" | "register" | "add_callback" | "partial");
                        }
                        _ => break false,
                    }
                };
                if kept {
                    self.spot(IssueKind::SharedDefault, 2, line(x), format!("lambda 가 {v} 를 나중에 읽어 모두 마지막 값을 씀. lambda {v}={v}: … 로 붙잡으세요"));
                }
            }
        }
    }

    /// 돌고 있는 목록을 그 안에서 바꾼다.
    fn py_mutation(&mut self, n: Node<'a>) {
        let (Some(r), Some(b)) = (field(n, "right"), field(n, "body")) else { return };
        let src = self.t(r);
        let base = src.strip_suffix(".items()").or(src.strip_suffix(".keys()")).or(src.strip_suffix(".values()")).unwrap_or(src);
        if !base.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')) {
            return;
        }
        let nodes = flat(b, |x| !nested(x));
        for (i, &(x, _)) in nodes.iter().enumerate() {
            let hit = match x.kind() {
                "call" => field(x, "function").is_some_and(|f| {
                    self.t(f).strip_prefix(base).is_some_and(|m| matches!(m, ".remove" | ".pop" | ".append" | ".insert" | ".clear" | ".popitem" | ".add" | ".discard" | ".extend"))
                }),
                "delete_statement" => self.t(x).trim_start_matches("del").trim().strip_prefix(base).is_some_and(|r| r.starts_with('[') && r.matches('[').count() == 1),
                _ => false,
            };
            if !hit {
                continue;
            }
            // 바꾸자마자 빠져나가면 괜찮다.
            let mut p = i;
            while nodes.get(p).is_some_and(|y| !matches!(y.0.kind(), "expression_statement" | "delete_statement" | "assignment")) && nodes[p].1 != usize::MAX {
                p = nodes[p].1;
            }
            let after = nodes[p].0.next_named_sibling().or_else(|| nodes.get(nodes[p].1).and_then(|q| q.0.next_named_sibling()));
            let mut next = nodes[p].0.next_named_sibling();
            while let Some(y) = next.filter(|y| !matches!(y.kind(), "break_statement" | "return_statement" | "raise_statement")) {
                next = y.next_named_sibling();
            }
            let _ = after;
            if next.is_none() {
                self.spot(IssueKind::LoopMutation, 3, line(x), format!("{base} 을 돌면서 그 안에서 바꿈. 원소를 건너뛰거나 예외가 남"));
            }
        }
    }

    /// 웹 요청에서 온 값이 파일, 주소, 화면으로 그대로 가는가
    fn py_web(&mut self, f: &PyFn<'a>) {
        if !self.src.contains("request") && !f.deco.contains('.') {
            return;
        }
        let web = [".route(", ".get(", ".post(", ".put(", ".delete(", ".patch("].iter().any(|k| f.deco.contains(k));
        let mut bad: FxHashSet<&str> = FxHashSet::default();
        if web {
            bad.extend(f.params.iter().filter(|p| p.0 != "self" && p.0 != "request" && matches!(p.1, "" | "str")).filter(|p| !["int", "float", "uuid"].iter().any(|k| f.deco.contains(&format!("<{k}:{}>", p.0)))).map(|p| p.0));
        }
        let from = |t: &str| ["args", "form", "values", "json", "get_json", "files", "cookies", "headers", "GET", "POST", "query_params", "data"].iter().any(|k| t.contains(&format!("request.{k}")));
        let clean = |t: &str| ["int(", "float(", "secure_filename(", "escape(", "quote(", "UUID(", "basename(", ".isalnum()", "bool("].iter().any(|k| t.contains(k));
        let flat = flat(f.body, |n| n.id() == f.body.id() || !matches!(n.kind(), "function_definition" | "class_definition"));
        let body = self.t(f.body);
        for (i, &(n, _)) in flat.iter().enumerate() {
            let dirty = |n: Node<'a>, bad: &FxHashSet<&str>| {
                let t = self.t(n);
                !clean(t) && (from(t) || bad.iter().any(|b| {
                    let mut hit = false;
                    visit(n, &mut |x| {
                        hit |= x.kind() == "identifier" && self.t(x) == *b;
                        !hit
                    });
                    hit
                }))
            };
            match n.kind() {
                "assignment" => {
                    let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { continue };
                    if a.kind() == "identifier" {
                        if dirty(b, &bad) { bad.insert(self.t(a)) } else { bad.remove(self.t(a)) };
                    }
                }
                "return_statement" if web => {
                    let Some(v) = n.named_child(0) else { continue };
                    let html = matches!(v.kind(), "string" | "binary_operator" | "concatenated_string") && self.t(v).contains('<');
                    if html && dirty(v, &bad) {
                        self.spot(IssueKind::WebTaint, 3, line(n), "요청에서 온 값을 HTML 에 그대로 끼워 넣음 (XSS). 템플릿이나 escape 를 거치세요");
                    }
                }
                "call" => {
                    let full = field(n, "function").map(|x| self.t(x)).unwrap_or("");
                    let Some(&a) = args(n).first() else { continue };
                    let _ = i;
                    // 허용 목록이나 폴더 안인지 확인했으면 넘어간다.
                    let gated = bad.iter().any(|b| {
                        body.contains(&format!("{b} in ")) || body.contains(&format!("{b} not in ")) || body.contains(&format!("{b}.startswith("))
                            || body.contains(&format!("{b}.is_relative_to("))
                    }) || body.contains("commonpath(");
                    if gated || !dirty(a, &bad) {
                        continue;
                    }
                    let why = match full {
                        "open" | "send_file" | "FileResponse" | "os.remove" | "os.unlink" | "shutil.rmtree" | "os.listdir" => "요청에서 온 값이 파일 경로가 됨. ../ 로 폴더 밖을 가리킬 수 있음",
                        "render_template_string" => "요청에서 온 값을 템플릿으로 돌림. 서버에서 코드가 돌 수 있음",
                        "Markup" | "mark_safe" | "HTMLResponse" => "요청에서 온 값을 HTML 로 그대로 내보냄 (XSS)",
                        _ if matches!(tail(full), "get" | "post" | "urlopen" | "request") && ["requests", "httpx", "urllib"].iter().any(|k| full.starts_with(k)) => {
                            "요청에서 온 주소로 서버가 접속함 (SSRF). 내부망이 드러날 수 있음"
                        }
                        "redirect" => "요청에서 온 주소로 보냄. 가짜 사이트로 이어질 수 있음",
                        _ => continue,
                    };
                    self.spot(IssueKind::WebTaint, if full == "redirect" { 2 } else { 3 }, line(n), why);
                }
                _ => {}
            }
        }
    }
}
