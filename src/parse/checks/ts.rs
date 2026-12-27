//! TypeScript, JavaScript, JSX
use super::c::short;
use super::walk::{Lang, St};
use super::*;

const EACH: [&str; 10] = ["forEach", "map", "filter", "reduce", "some", "every", "flatMap", "find", "findIndex", "reduceRight"];
/// 요청에서 온 값
const WEB: [&str; 10] = ["location.search", "location.hash", "req.query", "req.params", "req.body", "request.query", "request.params", "request.body", "ctx.query", "ctx.params"];

fn is_fn(n: Node) -> bool {
    matches!(n.kind(), "arrow_function" | "function_expression" | "generator_function" | "function_declaration" | "generator_function_declaration" | "method_definition")
}

fn is_loop(k: &str) -> bool {
    matches!(k, "for_statement" | "for_in_statement" | "while_statement" | "do_statement")
}

/// `a.b(…)` 의 (a, b)
fn callee<'a>(ck: &Ck<'a>, n: Node<'a>) -> Option<(Option<Node<'a>>, &'a str)> {
    let f = field(n, "function")?;
    match f.kind() {
        "identifier" => Some((None, ck.t(f))),
        "member_expression" => Some((field(f, "object"), ck.t(field(f, "property")?))),
        _ => None,
    }
}

fn token(n: Node, t: &str) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|x| !x.is_named() && x.kind() == t)
}

fn literal(n: Node) -> bool {
    matches!(n.kind(), "string" | "number" | "true" | "false" | "null" | "undefined") || (n.kind() == "template_string" && !named(n).iter().any(|c| c.kind() == "template_substitution"))
}

/// 함수 이름. 이름을 붙여 담은 화살표 함수는 그 이름을 쓴다.
fn fn_name<'a>(ck: &Ck<'a>, n: Node<'a>, up: Option<Node<'a>>) -> &'a str {
    field(n, "name").or_else(|| up.filter(|u| matches!(u.kind(), "variable_declarator" | "public_field_definition")).and_then(|u| field(u, "name"))).map(|x| ck.t(x)).unwrap_or("")
}

impl<'a> Ck<'a> {
    pub fn ts(&mut self, root: Node<'a>) {
        let lang = Lang {
            loops: |_, up, n| is_loop(up.kind()) && field(up, "body").is_some_and(|b| b.id() == n.id()),
            fun: |ck, n, st| {
                if !is_fn(n) {
                    return None;
                }
                let call = st.up(0).filter(|u| u.kind() == "arguments").and_then(|_| st.up(1));
                let each = call.and_then(|c| callee(ck, c)).is_some_and(|(o, f)| o.is_some() && EACH.contains(&f));
                Some((fn_name(ck, n, st.up(0)), each))
            },
            visit: Ck::ts_node,
        };
        self.tour(root, &lang);
    }

    fn ts_node(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let l = line(n);
        if is_fn(n) {
            self.ts_fun(n, st);
        }
        match n.kind() {
            "variable_declarator" => self.ts_var(n, st),
            "call_expression" => self.ts_call(n, st),
            "new_expression" => self.ts_new(n, st),
            "member_expression" => self.ts_direct(n, st),
            "subscript_expression" => {
                self.ts_direct(n, st);
                // `a[a.length] = x` 는 뒤에 붙이는 옛 방법이다.
                let set = st.up(0).is_some_and(|u| u.kind() == "assignment_expression" && field(u, "left").is_some_and(|x| x.id() == n.id()));
                if let (Some(a), Some(i), false) = (field(n, "object"), field(n, "index"), set) {
                    self.past_end(l, self.t(a), self.t(i));
                }
            }
            "non_null_expression" => {
                let v = n.named_child(0).filter(|c| c.kind() == "call_expression").and_then(|c| callee(self, c).map(|x| (c, x)));
                // `const m = xs.find(…); m!.name`
                let x = n.named_child(0).filter(|c| c.kind() == "identifier" && st.up(0).is_some_and(|u| u.kind() == "member_expression"));
                if let Some((why, _, None)) = x.and_then(|x| st.var(self.t(x))).and_then(|v| v.val).and_then(|v| self.ts_may_null(v)) {
                    self.spot(IssueKind::NullDeref, 1, l, format!("{} 가 있다고 ! 로 우김. {why}", self.t(x.unwrap())));
                }
                if let Some((c, (Some(_), f))) = v {
                    let fun = args(c).first().is_some_and(|a| is_fn(*a));
                    if f == "match" || (f == "find" && fun) {
                        self.spot(IssueKind::NullDeref, 1, l, format!("{f} 는 없으면 {} 인데 ! 로 있다고 우김", if f == "match" { "null" } else { "undefined" }));
                    }
                }
            }
            "binary_expression" => {
                // `{list.length && <ul/>}` 는 비었을 때 0 을 그린다.
                if st.up(0).is_some_and(|u| u.kind() == "jsx_expression") && field(n, "operator").is_some_and(|o| self.t(o) == "&&") {
                    if let Some(a) = field(n, "left").filter(|a| a.kind() == "member_expression" && matches!(tail(self.t(*a)), "length" | "size")) {
                        self.spot(IssueKind::OddCondition, 2, l, format!("비어 있으면 화면에 0 이 그려짐: {} && …", self.t(a)));
                    }
                }
                self.ts_binary(n)
            }
            "if_statement" => {
                if field(n, "consequence").is_some_and(|b| b.kind() == "empty_statement") {
                    self.spot(IssueKind::OddCondition, 3, l, "if 바로 뒤의 ; 때문에 아래 문장이 조건과 관계없이 돎");
                }
                // `if (m = f())` 는 결과를 받아 보려는 것이고, `if (a = 1)` 은 거의 언제나 오타다.
                if let Some(a) = field(n, "condition").and_then(|c| c.named_child(0)).filter(|a| a.kind() == "assignment_expression") {
                    if field(a, "right").is_some_and(|r| literal(r) || matches!(r.kind(), "identifier" | "member_expression")) {
                        self.spot(IssueKind::OddCondition, 3, l, format!("비교가 아니라 대입: {}", short(self.t(a))));
                    }
                }
            }
            "switch_statement" => {
                let v: Vec<_> = field(n, "body")
                    .map(named)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| matches!(c.kind(), "switch_case" | "switch_default"))
                    .map(|c| {
                        let label = field(c, "value");
                        let body = named(c).into_iter().filter(|x| Some(x.id()) != label.map(|l| l.id()) && x.kind() != "comment").collect();
                        (label.map(|l| self.t(l)).into_iter().collect(), body, c.start_byte())
                    })
                    .collect();
                self.cases(l, &v, |ck, n| ck.ts_leaves(n));
            }
            "assignment_expression" => self.ts_assign(n, st),
            "jsx_attribute" => {
                let name = n.named_child(0).map(|x| self.t(x)).unwrap_or("");
                if name == "dangerouslySetInnerHTML" {
                    let mut v = None;
                    visit(n, &mut |x| {
                        if x.kind() == "pair" && field(x, "key").is_some_and(|k| self.t(k) == "__html") {
                            v = v.or(field(x, "value"));
                        }
                        true
                    });
                    if let Some(v) = v {
                        self.ts_html(v, st, "dangerouslySetInnerHTML");
                    }
                }
            }
            "pair" => {
                let (Some(k), Some(v)) = (field(n, "key"), field(n, "value")) else { return };
                if self.t(k).trim_matches(['"', '\'']) == "rejectUnauthorized" && self.t(v) == "false" {
                    self.spot(IssueKind::WeakSecurity, 3, l, "rejectUnauthorized: false 로 인증서를 확인하지 않음");
                }
            }
            // 이름 없는 처리기 안의 것은 붙일 요소가 없어 신호로 남지 않는다.
            "catch_clause" if field(n, "body").is_some_and(|b| silent(self.src, b)) && Self::ts_nameless(st) => {
                self.spot(IssueKind::Swallowed, 1, l, "잡은 오류를 버림")
            }
            "for_in_statement" => self.ts_for_of(n, st),
            "for_statement" => self.ts_for(n),
            "expression_statement" => self.ts_dropped(n, st),
            "comment" => {
                let t = self.t(n);
                for w in ["@ts-ignore", "@ts-nocheck"] {
                    if let Some((_, why)) = t.split_once(w) {
                        let why = why.split("기대:").next().unwrap_or("").trim_matches(|c: char| !c.is_alphanumeric());
                        if why.chars().count() < 3 {
                            self.spot(IssueKind::DebtNote, 1, l, format!("{w}: 까닭 없이 타입 검사를 끔"));
                        }
                    }
                }
            }
            "number" if st.fns.len() > 1 => {
                let table = st.ups.iter().rev().take(5).any(|u| matches!(u.kind(), "array" | "object" | "enum_body" | "jsx_attribute" | "subscript_expression" | "literal_type"));
                let named = st.above("variable_declarator").and_then(|v| field(v, "name")).is_some_and(|x| constant(self.t(x)));
                if !table && !named {
                    self.number(self.t(n), l);
                }
            }
            _ => {}
        }
    }

    fn ts_leaves(&self, n: Node<'a>) -> bool {
        match n.kind() {
            "break_statement" | "return_statement" | "continue_statement" | "throw_statement" => true,
            "statement_block" => named(n).into_iter().rfind(|c| c.kind() != "comment").is_some_and(|c| self.ts_leaves(c)),
            "if_statement" => {
                let alt = field(n, "alternative").and_then(|a| a.named_child(0));
                field(n, "consequence").is_some_and(|c| self.ts_leaves(c)) && alt.is_some_and(|a| self.ts_leaves(a))
            }
            "try_statement" => {
                let done = |c: Option<Node<'a>>| c.is_some_and(|c| self.ts_leaves(c));
                done(field(n, "body")) && field(n, "handler").is_none_or(|h| done(field(h, "body"))) || field(n, "finalizer").is_some_and(|f| done(field(f, "body")))
            }
            // `assertNever(x)`, `process.exit(1)`
            "expression_statement" => {
                let f = tail(self.t(n).split('(').next().unwrap_or(""));
                matches!(f, "exit" | "fail" | "unreachable") || f.to_ascii_lowercase().contains("never")
            }
            _ => false,
        }
    }

    fn ts_fun(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let (Some(body), l) = (field(n, "body"), line(n)) else { return };
        let mut flags = vec![];
        for p in field(n, "parameters").map(named).unwrap_or_default() {
            let Some(x) = field(p, "pattern").filter(|x| x.kind() == "identifier") else { continue };
            let ty = field(p, "type").map(|t| self.t(t).trim_start_matches(':').trim()).unwrap_or("");
            st.declare(self.t(x), ty, None, false);
            st.fns.last_mut().unwrap().vars.get_mut(self.t(x)).unwrap().depth = 0;
            if ty == "boolean" || field(p, "value").is_some_and(|v| matches!(self.t(v), "true" | "false")) {
                flags.push(self.t(x));
            }
        }
        if flags.len() >= 3 {
            self.spot(IssueKind::BoolParams, if flags.len() >= 4 { 2 } else { 1 }, l, format!("참거짓 인자 {}개: {}", flags.len(), flags.join(", ")));
        }
        // 값과 null 을 섞어 돌려주는 함수
        if body.kind() == "statement_block" {
            let (mut none, mut value) = (false, false);
            visit(body, &mut |x| {
                if x.kind() == "return_statement" {
                    match x.named_child(0).filter(|c| c.kind() != "comment") {
                        Some(v) if matches!(self.t(v), "null" | "undefined") => none = true,
                        Some(_) => value = true,
                        None => none = true,
                    }
                }
                x.id() == body.id() || !is_fn(x)
            });
            // async 함수의 널은 Promise 안에 있어 바로 따라갈 수 없다.
            if none && value && !token(n, "async") && !fn_name(self, n, st.up(0)).is_empty() {
                self.nullable.push(l);
            }
        }
    }

    /// 없을 수 있는 값을 만드는 호출: (까닭, 단계, 이 이름의 함수가 정말 null 을 돌려줄 때만)
    fn ts_may_null(&self, v: Node<'a>) -> Option<(String, u8, Option<String>)> {
        // 데이터베이스에서 하나를 찾는 것은 기다려서 받는다.
        let v = match v.named_child(0) {
            Some(c) if v.kind() == "await_expression" && callee(self, c).is_some_and(|(_, f)| matches!(f, "findOne" | "findUnique" | "findFirst" | "findById" | "findByPk")) => c,
            _ => v,
        };
        if v.kind() != "call_expression" {
            return None;
        }
        let (o, f) = callee(self, v)?;
        let a = args(v);
        let owner = o.map(|o| self.t(o)).unwrap_or("");
        match f {
            "match" if o.is_some() && a.len() == 1 && matches!(a[0].kind(), "regex" | "identifier") => Some(("match 는 맞는 것이 없으면 null".into(), 2, None)),
            "exec" if a.len() == 1 && (o.is_some_and(|o| o.kind() == "regex") || ["re", "regex", "pattern"].iter().any(|k| owner.to_lowercase().ends_with(k))) => {
                Some(("exec 는 맞는 것이 없으면 null".into(), 2, None))
            }
            // jQuery 의 find("a") 는 빈 묶음을 돌려준다.
            // 상수 표에서 꺼내는 것은 대개 있는 것을 안다.
            "find" if constant(tail(owner)) => None,
            "find" if o.is_some() && a.first().is_some_and(|a| is_fn(*a)) => Some(("find 는 찾지 못하면 undefined".into(), 2, None)),
            "findOne" | "findUnique" | "findFirst" | "findById" | "findByPk" if o.is_some() => Some((format!("{f} 는 찾지 못하면 null"), 2, None)),
            "querySelector" | "getElementById" | "closest" if o.is_some() && a.len() == 1 && !owner.contains('$') => Some((format!("{f} 는 없으면 null"), 1, None)),
            _ if o.is_none() || o.is_some_and(|o| matches!(o.kind(), "this" | "identifier" | "member_expression")) => Some((format!("{f} 는 null 을 돌려주기도 함"), 2, Some(f.to_string()))),
            _ => None,
        }
    }

    /// 브라우저 시험 도구가 화면 안에서 돌리는 코드. 없으면 시험이 멈추는 것이 맞다.
    fn ts_page(&self, st: &St<'a>) -> bool {
        st.ups.iter().any(|u| u.kind() == "call_expression" && callee(self, *u).is_some_and(|(o, f)| o.is_some() && matches!(f, "evaluate" | "waitForFunction" | "$eval" | "$$eval" | "evaluateHandle")))
    }

    /// `s.match(re)[1]` 처럼 이름 없이 바로 이어 쓰는 것
    fn ts_direct(&mut self, n: Node<'a>, st: &St<'a>) {
        let Some(o) = field(n, "object") else { return };
        if named(n).iter().any(|c| c.kind() == "optional_chain") || self.ts_page(st) {
            return;
        }
        let Some((why, sev, need)) = self.ts_may_null(o) else { return };
        let call = self.t(o);
        // 앞에서 같은 호출을 확인했다.
        let asked = st.ups.iter().any(|u| match u.kind() {
            "if_statement" | "ternary_expression" => field(*u, "condition").is_some_and(|c| self.t(c).contains(call)),
            "binary_expression" => field(*u, "left").is_some_and(|c| c.end_byte() <= n.start_byte() && self.t(c).contains(call)),
            _ => false,
        });
        if !asked {
            self.spot(IssueKind::NullDeref, sev, line(n), format!("{why}: {}", short(call)));
            self.out.spots.last_mut().unwrap().need = need;
        }
    }

    fn ts_var(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let (Some(x), v) = (field(n, "name"), field(n, "value")) else { return };
        let ty = field(n, "type").map(|t| self.t(t).trim_start_matches(':').trim()).unwrap_or("");
        let web = v.is_some_and(|v| self.ts_tainted(v, st));
        if x.kind() != "identifier" {
            if web {
                visit(x, &mut |c| {
                    if matches!(c.kind(), "identifier" | "shorthand_property_identifier_pattern") {
                        st.fns.last_mut().unwrap().taint.insert(&self.src[c.byte_range()]);
                    }
                    true
                });
            }
            return;
        }
        let name = self.t(x);
        let konst = st.up(0).is_some_and(|u| self.t(u).starts_with("const"));
        st.declare(name, ty, v, !konst);
        if web {
            st.fns.last_mut().unwrap().taint.insert(name);
        }
        if let Some(g) = v.filter(|v| v.kind() == "identifier" && st.global(self.t(*v)).is_some_and(|g| g.val.is_some_and(|x| matches!(x.kind(), "object" | "array" | "new_expression")))) {
            self.shared_alias(name, self.t(g), st);
        }
        if let Some(v) = v {
            self.ts_acquire(n, name, v, st);
            self.ts_maybe(n, name, v, st);
        }
        let Some((why, sev, need)) = v.and_then(|v| self.ts_may_null(v)).filter(|_| !self.ts_page(st)) else { return };
        // 선언을 담은 블록이 끝날 때까지 본다.
        let end = st.up(1).map_or(n.end_byte(), |u| u.end_byte());
        if let Some(l) = self.first_deref(n.end_byte(), end, name) {
            self.spot(IssueKind::NullDeref, sev, l, format!("{name} 이 있는지 확인하지 않고 씀. {why}"));
            self.out.spots.last_mut().unwrap().need = need;
        }
    }

    /// `const c = await pool.connect()` 를 finally 밖에서 돌려준다.
    fn ts_acquire(&mut self, n: Node<'a>, name: &'a str, v: Node<'a>, st: &St<'a>) {
        let call = if v.kind() == "await_expression" { v.named_child(0).unwrap_or(v) } else { v };
        if st.fns.len() < 2 || !callee(self, call).is_some_and(|(o, f)| o.is_some() && matches!(f, "connect" | "getConnection" | "acquire" | "open")) {
            return;
        }
        let (mut free, mut safe) = (false, false);
        let gives = |t: &str| [".release()", ".close()", ".end()"].iter().any(|f| t.contains(&format!("{name}{f}")));
        visit(st.fun().node, &mut |x| {
            if x.kind() == "finally_clause" {
                safe |= gives(self.t(x));
            }
            free |= x.kind() == "expression_statement" && gives(self.t(x));
            true
        });
        if free && !safe {
            self.spot(IssueKind::LeakPath, 2, line(n), format!("{name} 을 돌려주기 전에 예외가 나거나 먼저 떠나면 쥔 채 남음. finally 에서 돌려주세요"));
        }
    }

    /// `x?.a` 로 없을 수 있다고 해 놓고 바로 뒤에서 `x.b` 로 따라간다.
    fn ts_maybe(&mut self, n: Node<'a>, name: &'a str, v: Node<'a>, st: &St<'a>) {
        let end = st.up(1).map_or(n.end_byte(), |u| u.end_byte());
        let soft = v.kind() == "member_expression" && named(v).iter().any(|c| c.kind() == "optional_chain");
        let from = if soft {
            Some(n.end_byte())
        } else {
            // 처음 나오는 자리가 `x?.a ?? 기본값` 인가
            let s = &self.src[n.end_byte()..end];
            s.find(name).filter(|i| s[i + name.len()..].starts_with("?.") && !s[..*i].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))).and_then(|i| {
                let l = &s[s[..i].rfind('\n').map_or(0, |p| p + 1)..];
                let l = l.lines().next().unwrap_or("");
                (l.contains("??") && !l.contains("if (") && !l.contains("&&")).then_some(n.end_byte() + i + name.len())
            })
        };
        // 같은 줄에서는 `x?.a ? x.b : …` 나 `x?.a.find(v => x.b)` 처럼 앞의 ?. 가 지켜 준다.
        let next = from.and_then(|f| self.first_deref(f, end, name).filter(|l| *l > super::walk::line_at(self.src, f)));
        if let Some(l) = next {
            self.spot(IssueKind::NullDeref, 2, l, format!("{name} 이 없을 수 있다고 ?. 로 다뤄 놓고 여기서는 확인하지 않음"));
        }
    }

    fn ts_tainted(&self, v: Node<'a>, st: &St<'a>) -> bool {
        let t = self.t(v);
        // 수로 바꾸거나 정해진 모양인지 확인한 값
        let clean = ["Number(", "parseInt(", "parseFloat(", "encodeURIComponent(", "basename(", ".parse(", "safeParse(", "sanitize", "escape"];
        if is_fn(v) || clean.iter().any(|c| t.contains(c)) {
            return false;
        }
        if WEB.iter().any(|w| t.contains(w)) {
            return true;
        }
        let mut hit = false;
        visit(v, &mut |x| {
            hit |= x.kind() == "identifier" && st.tainted(self.t(x));
            !hit && !is_fn(x)
        });
        hit
    }

    fn ts_html(&mut self, v: Node<'a>, st: &St<'a>, via: &str) {
        let t = self.t(v);
        let low = t.to_ascii_lowercase();
        let safe = ["sanitize", "purify", "escape", "highlight", "katex", "t("].iter().any(|k| low.contains(k));
        let mut fixed = literal(v) || constant(tail(t));
        // 바로 앞에서 상수나 거른 값을 담았다.
        if let Some(x) = (v.kind() == "identifier").then(|| st.var(t)).flatten().and_then(|x| x.val) {
            let y = self.t(x).to_ascii_lowercase();
            fixed |= literal(x) || ["sanitize", "purify", "escape"].iter().any(|k| y.contains(k));
        }
        // 값이 섞이지 않은 글만 이어 붙인 것
        if v.kind() == "binary_expression" {
            let mut only = true;
            visit(v, &mut |x| {
                only &= !matches!(x.kind(), "identifier" | "call_expression");
                only
            });
            fixed |= only;
        }
        if !safe && !fixed {
            let sev = if self.ts_tainted(v, st) { 3 } else { 2 };
            self.spot(IssueKind::WebTaint, sev, line(v), format!("{via} 에 거르지 않은 값을 넣음: {}", short(t)));
        }
    }

    fn ts_binary(&mut self, n: Node<'a>) {
        let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return };
        let o = field(n, "operator").map(|o| self.t(o)).unwrap_or("");
        let l = line(n);
        self.odd_compare(n, o);
        let eq = matches!(o, "==" | "!=" | "===" | "!==");
        for (x, y) in [(a, b), (b, a)] {
            if eq && matches!(x.kind(), "array" | "object") {
                self.spot(IssueKind::OddCondition, 3, l, format!("새로 만든 것과는 늘 다름: {}", short(self.t(n))));
            }
            if eq && x.kind() == "unary_expression" && self.t(x).starts_with("typeof") && y.kind() == "string" {
                let v = self.t(y).trim_matches(['"', '\'']);
                if !matches!(v, "undefined" | "object" | "boolean" | "number" | "string" | "function" | "symbol" | "bigint") {
                    self.spot(IssueKind::OddCondition, 3, l, format!("typeof 는 \"{v}\" 를 돌려주지 않음"));
                }
            }
        }
        if matches!(o, "in" | "instanceof") && a.kind() == "unary_expression" && self.t(a).starts_with('!') {
            self.spot(IssueKind::OddCondition, 3, l, format!("! 가 {o} 보다 먼저 묶임: {}", short(self.t(n))));
        }
    }

    fn ts_assign(&mut self, n: Node<'a>, st: &St<'a>) {
        let (Some(a), Some(b), l) = (field(n, "left"), field(n, "right"), line(n)) else { return };
        let (ta, tb) = (self.t(a), self.t(b));
        if a.kind() == "member_expression" && matches!(tail(ta), "innerHTML" | "outerHTML") {
            self.ts_html(b, st, tail(ta));
        }
        if (ta.ends_with("location.href") || matches!(ta, "location" | "window.location")) && self.ts_tainted(b, st) && !self.checked_in(st, &[".startsWith(", ".origin", ".includes(", ".has("]) {
            self.spot(IssueKind::WebTaint, 2, l, "주소창에서 온 값으로 넘겨 보냄. javascript: 주소면 코드가 돎");
        }
        if ta.ends_with("NODE_TLS_REJECT_UNAUTHORIZED") && tb.contains('0') {
            self.spot(IssueKind::WeakSecurity, 3, l, "모든 연결에서 인증서 확인을 끔");
        }
        if st.outer(ta).is_some() {
            let copy = (b.kind() == "array" || tb.contains("[")) && named(b).iter().any(|c| c.kind() == "spread_element" && c.named_child(0).is_some_and(|x| self.t(x) == ta)) && matches!(b.kind(), "array" | "object");
            if copy || tb.starts_with(&format!("{ta}.concat(")) {
                self.spot(IssueKind::Quadratic, 2, l, format!("한 바퀴마다 {ta} 전체를 새로 복사함"));
            }
        }
    }

    fn ts_new(&mut self, n: Node<'a>, st: &St<'a>) {
        let name = field(n, "constructor").map(|c| self.t(c)).unwrap_or("");
        let (a, l) = (args(n), line(n));
        if name == "RegExp" && st.depth() > 0 && a.first().is_some_and(|a| literal(*a)) {
            self.spot(IssueKind::LoopWaste, 1, l, "같은 정규식을 한 바퀴마다 새로 만듦");
        }
        if name == "Promise" && a.first().is_some_and(|a| is_fn(*a) && token(*a, "async")) {
            self.spot(IssueKind::IgnoredResult, 2, l, "new Promise 에 async 함수를 넘기면 안에서 난 오류가 사라짐");
        }
    }

    fn ts_array(&self, st: &St<'a>, name: &str) -> bool {
        st.var(name).is_some_and(|v| {
            let made = v.val.is_some_and(|x| match x.kind() {
                "array" => named(x).is_empty() || named(x).len() > 12,
                "call_expression" => callee(self, x).is_some_and(|(o, f)| (o.is_some() && matches!(f, "map" | "filter" | "split" | "slice" | "concat" | "flatMap")) || self.t(x).starts_with("Object.keys(")),
                _ => false,
            });
            v.ty.ends_with("[]") || v.ty.starts_with("Array<") || (v.ty.is_empty() && made)
        })
    }

    fn ts_call(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let (Some((o, f)), l) = (callee(self, n), line(n)) else { return };
        let a = args(n);
        let owner = o.map(|o| self.t(o)).unwrap_or("");
        let first = a.first().copied();
        let web = |ck: &Self| first.is_some_and(|x| ck.ts_tainted(x, st));
        let is_async = first.is_some_and(|x| is_fn(x) && token(x, "async"));
        match f {
            "fill" if first.is_some_and(|x| matches!(x.kind(), "array" | "object" | "new_expression")) && owner.contains("Array") => {
                self.spot(IssueKind::SharedDefault, 3, l, format!("모든 칸이 같은 {} 하나를 가리킴", short(self.t(a[0]))))
            }
            "map" if first.is_some_and(|x| self.t(x) == "parseInt") => self.spot(IssueKind::OddCondition, 3, l, "parseInt 가 둘째 인자로 받은 순번을 진법으로 읽음"),
            "forEach" if o.is_some() && is_async => self.spot(IssueKind::IgnoredResult, 2, l, "forEach 는 async 함수를 기다리지 않아 오류와 끝나는 때를 알 수 없음"),
            "forEach" if o.is_some_and(|o| o.kind() == "identifier") && first.is_some_and(is_fn) => self.ts_mutates(owner, a[0]),
            "filter" | "some" | "every" | "find" if o.is_some() && is_async => self.spot(IssueKind::OddCondition, 3, l, format!("async 함수는 늘 Promise 를 돌려주므로 {f} 의 답이 늘 참임")),
            "sort" | "toSorted" if a.is_empty() && o.is_some() => {
                let nums = |x: Node<'a>| x.kind() == "array" && named(x).len() > 1 && named(x).iter().all(|c| c.kind() == "number");
                let known = st.var(owner).is_some_and(|v| matches!(v.ty, "number[]" | "Array<number>") || v.val.is_some_and(nums));
                if known || o.is_some_and(nums) {
                    self.spot(IssueKind::OddCondition, 3, l, "sort 는 견주는 함수가 없으면 수도 글자로 바꿔 10 을 9 앞에 놓음");
                }
            }
            "parse" if owner == "JSON" && first.is_some_and(|x| self.t(x).starts_with("JSON.stringify(")) => {
                if st.depth() > 0 {
                    self.spot(IssueKind::LoopWaste, 2, l, "한 바퀴마다 글로 바꿨다가 다시 읽어 복사함");
                } else {
                    self.spot(IssueKind::CopyCost, 1, l, "글로 바꿨다가 다시 읽어 복사함. structuredClone 이 이 일을 함");
                }
            }
            "querySelector" | "getElementById" | "querySelectorAll" if owner == "document" && st.depth() > 0 && first.is_some_and(literal) => {
                self.spot(IssueKind::LoopWaste, 1, l, format!("같은 요소를 한 바퀴마다 다시 찾음: {}", short(self.t(n))))
            }
            "includes" | "indexOf" if o.is_some_and(|o| o.kind() == "identifier") && st.outer(owner).is_some() && self.ts_array(st, owner) && self.t(st.fun().node).contains(&format!("{owner}.push(")) && !st.up(1).is_some_and(|u| self.t(u).starts_with(&format!("{owner}.splice("))) => {
                self.spot(IssueKind::Quadratic, 1, l, format!("한 바퀴마다 배열 {owner} 을 처음부터 훑음"))
            }
            "shift" if a.is_empty() && st.outer(owner).is_some() && self.ts_array(st, owner) => {
                self.spot(IssueKind::Quadratic, 1, l, format!("{owner}.shift() 는 남은 원소를 모두 한 칸씩 옮김"))
            }
            "reduce" => {
                let Some(cb) = first.filter(|x| is_fn(*x)) else { return };
                let acc = field(cb, "parameters").and_then(|p| p.named_child(0)).map(|p| self.t(p).split(':').next().unwrap_or("").trim()).unwrap_or("");
                let mut hit = false;
                visit(cb, &mut |x| {
                    hit |= x.kind() == "spread_element" && x.named_child(0).is_some_and(|y| self.t(y) == acc) && !acc.is_empty();
                    !hit
                });
                if hit && !owner.contains("process.argv") {
                    self.spot(IssueKind::Quadratic, 2, l, format!("reduce 가 한 바퀴마다 {acc} 전체를 새로 복사함"));
                }
            }
            "insertAdjacentHTML" => {
                if let Some(v) = a.get(1) {
                    self.ts_html(*v, st, f);
                }
            }
            "write" | "writeln" if owner == "document" => {
                if let Some(v) = first {
                    self.ts_html(v, st, "document.write");
                }
            }
            "random" if owner == "Math" && self.secretive(st) => self.spot(IssueKind::WeakSecurity, 3, l, "비밀값을 짐작할 수 있는 Math.random 으로 만듦"),
            "createHash" if first.is_some_and(|x| matches!(self.t(x).trim_matches(['"', '\'']), "md5" | "sha1")) && st.ups.iter().rev().take(6).any(|u| u.kind() != "statement_block" && self.t(*u).to_lowercase().contains("passw")) => {
                self.spot(IssueKind::WeakSecurity, 3, l, format!("비밀번호에 빠른 해시 {} 를 씀", self.t(a[0])))
            }
            "createCipher" => self.spot(IssueKind::WeakSecurity, 3, l, "createCipher 는 열쇠를 약하게 만들고 지금은 없어진 함수"),
            "createCipheriv" if first.is_some_and(|x| self.t(x).to_lowercase().contains("ecb") || self.t(x).to_lowercase().contains("'des")) => {
                self.spot(IssueKind::WeakSecurity, 3, l, format!("약한 암호 방식 {}", self.t(a[0])))
            }
            "readFile" | "readFileSync" | "createReadStream" | "unlink" | "unlinkSync" | "writeFile" | "writeFileSync" | "sendFile" | "download" if web(self) => {
                // root 를 주면 그 폴더 밖으로 나가지 못한다.
                let root = a.get(1).is_some_and(|x| self.t(*x).contains("root"));
                if !root && !self.checked_in(st, &[".startsWith(", "basename(", ".includes(", ".has("]) {
                    self.spot(IssueKind::WebTaint, 3, l, format!("요청에서 온 값을 확인 없이 경로로 씀: {}", short(self.t(a[0]))));
                }
            }
            "fetch" | "get" | "post" | "request" if o.is_none() && f == "fetch" || matches!(owner, "axios" | "http" | "https" | "got") => {
                // 앞이 정해진 주소면 접속할 곳은 바뀌지 않는다.
                let own = first.is_some_and(|x| !self.t(x).trim_start_matches(['`', '"', '\'']).starts_with(['h', '/']) || x.kind() == "identifier");
                if own && web(self) && !self.checked_in(st, &[".includes(", ".has(", ".hostname", ".startsWith("]) {
                    self.spot(IssueKind::WebTaint, 3, l, format!("요청에서 온 주소로 접속함: {}", short(self.t(a[0]))));
                }
            }
            "redirect" if a.last().is_some_and(|x| self.ts_tainted(*x, st)) && !self.checked_in(st, &[".startsWith(", ".includes(", ".has("]) => {
                self.spot(IssueKind::WebTaint, 2, l, "요청에서 온 주소로 넘겨 보냄")
            }
            "send" | "end" | "write" if matches!(owner, "res" | "response") || owner.starts_with("res.") => {
                if first.is_some_and(|x| matches!(x.kind(), "template_string" | "binary_expression") && self.t(x).contains('<')) && web(self) {
                    self.spot(IssueKind::WebTaint, 3, l, format!("요청에서 온 값을 HTML 에 그대로 넣음: {}", short(self.t(a[0]))));
                }
            }
            // 새로 만든 함수는 붙인 함수와 다른 것이라 떼어지지 않는다.
            "removeEventListener" if a.get(1).is_some_and(|x| is_fn(*x)) => {
                self.spot(IssueKind::LeakPath, 2, l, "그 자리에서 만든 함수를 넘겨 붙인 것이 떼어지지 않고 쌓임")
            }
            // `const [xs, setXs] = useState(…)` 의 xs 를 그 자리에서 고친다.
            "push" | "unshift" | "splice" | "sort" | "reverse" if o.is_some_and(|o| o.kind() == "identifier") && self.src.contains("react") => {
                let mut c = owner.chars();
                let set = format!("[{owner}, set{}{}]", c.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), c.as_str());
                if st.fns.iter().any(|x| self.t(x.node).contains(&set)) && st.fns[1..].iter().all(|x| !x.vars.contains_key(owner)) {
                    self.spot(IssueKind::SharedDefault, 2, l, format!("화면 상태 {owner} 를 그 자리에서 고쳐 바뀐 것을 알아채지 못함. 새 배열을 만들어 넘기세요"));
                }
            }
            "catch" if first.filter(|x| is_fn(*x)).and_then(|x| field(x, "body")).is_some_and(|b| b.kind() == "statement_block" && silent(self.src, b)) && Self::ts_nameless(st) => {
                let at = field(n, "function").and_then(|f| field(f, "property")).map_or(l, line);
                self.spot(IssueKind::Swallowed, 1, at, "실패한 약속의 오류를 버림")
            }
            "useEffect" | "useLayoutEffect" => self.ts_effect(n, first),
            _ => {}
        }
        if self.src.contains("react") {
            self.ts_hook(n, f, st);
        }
        if EACH.contains(&f) && o.is_some() {
            if let Some(b) = first.filter(|x| is_fn(*x)).and_then(|x| field(x, "body")) {
                self.ts_thrash(b);
            }
        }
    }

    /// 훅은 늘 같은 순서로 불려야 한다.
    fn ts_hook(&mut self, n: Node<'a>, f: &str, st: &St<'a>) {
        let hook = |s: &str| s.strip_prefix("use").is_some_and(|r| r.starts_with(|c: char| c.is_uppercase()));
        let own = tail(st.fun().name);
        if !hook(f) || !(hook(own) || own.starts_with(|c: char| c.is_uppercase())) {
            return;
        }
        let mut below = n;
        for u in st.ups.iter().rev() {
            if is_fn(*u) {
                break;
            }
            let cond = field(*u, "condition").or_else(|| field(*u, "value")).is_some_and(|c| c.id() == below.id());
            let split = match u.kind() {
                "if_statement" | "ternary_expression" | "switch_statement" => !cond,
                "binary_expression" => field(*u, "operator").is_some_and(|o| matches!(self.t(o), "&&" | "||" | "??")) && field(*u, "right").is_some_and(|r| r.id() == below.id()),
                k => is_loop(k),
            };
            if split {
                return self.spot(IssueKind::OddCondition, 3, line(n), format!("{f} 를 조건이나 반복 안에서 불러 훅의 순서가 어긋남"));
            }
            below = *u;
        }
    }

    /// 붙이기만 하고 떼지 않는 useEffect
    fn ts_effect(&mut self, n: Node<'a>, first: Option<Node<'a>>) {
        let Some(b) = first.filter(|x| is_fn(*x)).and_then(|x| field(x, "body")).filter(|b| b.kind() == "statement_block") else { return };
        let (mut gets, mut undo) = (None, false);
        visit(b, &mut |x| {
            match x.kind() {
                "return_statement" => undo |= x.named_child_count() > 0,
                "call_expression" => {
                    if let Some((_, f)) = callee(self, x) {
                        let t = self.t(x);
                        if matches!(f, "addEventListener" | "setInterval" | "subscribe") && !t.contains("signal") && !t.contains("once") {
                            gets = gets.or(Some((line(x), f)));
                        }
                    }
                }
                _ => {}
            }
            !is_fn(x)
        });
        let _ = n;
        if let Some((l, f)) = gets.filter(|_| !undo) {
            self.spot(IssueKind::LeakPath, 2, l, format!("{f} 로 붙인 것을 떼는 함수를 돌려주지 않아 화면이 바뀔 때마다 쌓임"));
        }
    }

    /// 크기를 읽고 모양을 바꾸는 일이 번갈아 나오면 매번 배치를 다시 셈한다.
    fn ts_thrash(&mut self, body: Node<'a>) {
        let t = self.t(body);
        let Some(r) = ["offsetWidth", "offsetHeight", "offsetTop", "clientWidth", "clientHeight", "scrollHeight", "getBoundingClientRect"].iter().find(|r| t.contains(**r)) else {
            return;
        };
        let mut at = None;
        visit(body, &mut |x| {
            if x.kind() == "assignment_expression" && field(x, "left").is_some_and(|a| self.t(a).contains(".style.")) {
                at = at.or(Some(line(x)));
            }
            true
        });
        if let Some(l) = at {
            self.spot(IssueKind::LoopWaste, 2, l, format!("{r} 을 읽고 모양을 바꾸기를 되풀이해 한 바퀴마다 배치를 다시 셈함"));
        }
    }

    /// 이름 있는 것 어디에도 들지 않은 자리인가
    fn ts_nameless(st: &St<'a>) -> bool {
        st.fns.len() > 1 && st.fns[1..].iter().all(|f| f.name.is_empty()) && !st.ups.iter().any(|u| matches!(u.kind(), "variable_declarator" | "class_body"))
    }

    fn ts_for_of(&mut self, n: Node<'a>, st: &St<'a>) {
        let (Some(r), Some(body), Some(o)) = (field(n, "right"), field(n, "body"), field(n, "operator")) else { return };
        self.ts_thrash(body);
        let name = self.t(r);
        if self.t(o) == "in" {
            if r.kind() == "identifier" && self.ts_array(st, name) {
                self.spot(IssueKind::OddCondition, 2, line(n), format!("for…in 은 배열 {name} 의 값이 아니라 글자로 된 순번을 돎"));
            }
            return;
        }
        if r.kind() != "identifier" {
            return;
        }
        self.ts_mutates(name, body);
    }

    fn ts_mutates(&mut self, name: &str, body: Node<'a>) {
        let mut hits = vec![];
        let nodes = flat(body, |x| x.id() == body.id() || !is_fn(x));
        for &(x, up) in &nodes {
            if x.kind() != "call_expression" || callee(self, x).is_none_or(|(o, f)| o.is_none_or(|o| self.t(o) != name) || !matches!(f, "splice" | "shift" | "unshift" | "push" | "pop")) {
                continue;
            }
            // 바꾸자마자 떠나면 괜찮다.
            let block = nodes.get(up).and_then(|p| nodes.get(p.1)).map(|p| p.0);
            let gone = block.is_some_and(|b| named(b).iter().any(|s| s.start_byte() > x.start_byte() && matches!(s.kind(), "break_statement" | "return_statement")));
            if !gone && !self.ts_queue(body, name) {
                hits.push(line(x));
            }
        }
        for l in hits {
            self.spot(IssueKind::LoopMutation, 2, l, format!("돌고 있는 배열 {name} 을 바꿔 원소를 건너뛰거나 끝나지 않음"));
        }
    }

    /// 도는 동안 뒤에 붙이기만 하는 것은 할 일 목록으로 일부러 쓰는 방법이다.
    fn ts_queue(&self, body: Node<'a>, name: &str) -> bool {
        let t = self.t(body);
        t.contains(&format!("{name}.push(")) && !["splice", "shift", "unshift", "pop"].iter().any(|f| t.contains(&format!("{name}.{f}(")))
    }

    fn ts_for(&mut self, n: Node<'a>) {
        let Some(body) = field(n, "body") else { return };
        self.ts_thrash(body);
        if let Some(c) = field(n, "condition").filter(|c| c.kind() == "binary_expression") {
            let (i, end) = (field(c, "left").map(|x| self.t(x)).unwrap_or(""), field(c, "right").map(|x| self.t(x)).unwrap_or(""));
            if let Some(a) = end.strip_suffix(".length").filter(|_| field(c, "operator").is_some_and(|o| self.t(o) == "<=")) {
                let want = format!("{a}[{i}]");
                if let Some(p) = self.t(body).find(&want) {
                    let l = walk::line_at(self.src, body.start_byte() + p);
                    self.spot(IssueKind::Bounds, 2, l, format!("<= 로 돌아 마지막에 {want} 이 undefined"));
                }
            }
        }
        // `var` 로 만든 순번은 모든 바퀴가 하나를 나눠 쓴다.
        let Some(v) = field(n, "initializer").filter(|i| i.kind() == "variable_declaration").and_then(|i| i.named_child(0)).and_then(|d| field(d, "name")).map(|x| self.t(x)) else { return };
        let mut hits = vec![];
        visit(body, &mut |x| {
            if x.kind() == "call_expression" && callee(self, x).is_some_and(|(_, f)| matches!(f, "setTimeout" | "setInterval" | "addEventListener" | "then" | "on" | "push" | "requestAnimationFrame")) {
                for a in args(x).into_iter().filter(|a| is_fn(*a)) {
                    if has_word(self.t(a), v) {
                        hits.push(line(x));
                    }
                }
            }
            true
        });
        for l in hits {
            self.spot(IssueKind::SharedDefault, 3, l, format!("var {v} 는 하나뿐이라 나중에 도는 함수가 모두 마지막 값을 봄"));
        }
    }

    /// 결과를 버린 호출
    fn ts_dropped(&mut self, n: Node<'a>, st: &St<'a>) {
        let Some(c) = n.named_child(0).filter(|c| c.kind() == "call_expression") else { return };
        let Some((o, f)) = callee(self, c) else { return };
        let l = line(n);
        if matches!(f, "trim" | "trimEnd" | "trimStart" | "toUpperCase" | "toLowerCase" | "replaceAll" | "padStart" | "padEnd") && o.is_some() {
            return self.spot(IssueKind::IgnoredResult, 3, l, format!("{f} 는 새 글을 돌려줄 뿐 원래 글을 바꾸지 않음"));
        }
        // 같은 파일에서 기다리던 것을 여기서만 기다리지 않음
        let whole = self.t(field(c, "function").unwrap_or(c));
        if o.is_some() && token(st.fun().node, "async") && !whole.contains('\n') && self.src.contains(&format!("await {whole}(")) {
            return self.spot(IssueKind::IgnoredResult, 2, l, format!("다른 곳에서는 기다리는 {} 를 기다리지 않아 실패해도 아무도 모름", short(whole)));
        }
        // 이 프로젝트의 async 함수를 기다리지도 잡지도 않음
        if o.is_none_or(|o| self.t(o) == "this" || o.kind() == "identifier") && st.fns.len() > 1 {
            self.spot(IssueKind::IgnoredResult, 2, l, format!("async 함수 {f} 를 기다리지 않아 실패해도 아무도 모름"));
            let s = self.out.spots.last_mut().unwrap();
            s.need = Some(f.to_string());
            s.need_async = true;
        }
    }
}
