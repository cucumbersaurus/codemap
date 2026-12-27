//! Java
use super::c::short;
use super::jvm::{EACH, kid};
use super::walk::{Lang, St};
use super::*;

const CLASS: [&str; 4] = ["class_declaration", "enum_declaration", "record_declaration", "interface_declaration"];
const BOXED: [&str; 6] = ["Integer", "Long", "Short", "Double", "Float", "Byte"];
const TAINTED: [&str; 5] = ["@RequestParam", "@PathVariable", "@RequestBody", "@RequestHeader", "@QueryParam"];

fn is_loop(k: &str) -> bool {
    matches!(k, "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement")
}

impl<'a> Ck<'a> {
    pub fn java(&mut self, root: Node<'a>) {
        let lang = Lang {
            loops: |_, up, n| is_loop(up.kind()) && field(up, "body").is_some_and(|b| b.id() == n.id()),
            fun: |ck, n, st| match n.kind() {
                "method_declaration" | "constructor_declaration" => Some((field(n, "name").map_or("", |x| ck.t(x)), false)),
                "lambda_expression" => {
                    let call = st.up(0).filter(|u| u.kind() == "argument_list").and_then(|_| st.up(1)).and_then(|c| ck.jvm_call(c));
                    Some(("", call.is_some_and(|c| EACH.contains(&c.name) && !c.owner.is_empty())))
                }
                "class_body" => Some(("", false)),
                k if CLASS.contains(&k) => Some((field(n, "name").map_or("", |x| ck.t(x)), false)),
                _ => None,
            },
            visit: Ck::java_node,
        };
        self.tour(root, &lang);
    }

    fn mods(&self, n: Node<'a>) -> &'a str {
        kid(n, "modifiers").map_or("", |m| self.t(m))
    }

    fn java_node(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let l = line(n);
        match n.kind() {
            "import_declaration" if self.t(n).trim_end_matches([';', ' ']).ends_with(".*") && !self.t(n).starts_with("import static") => self.wild(n),
            "class_body" | "enum_body_declarations" => self.java_class(n, st),
            "method_declaration" | "constructor_declaration" => self.java_fun(n, st),
            "local_variable_declaration" => self.java_local(n, st),
            "resource" => {
                if let Some(x) = field(n, "name") {
                    st.declare(self.t(x), field(n, "type").map_or("", |t| self.t(t)), field(n, "value"), false);
                }
            }
            "enhanced_for_statement" => {
                if let (Some(x), Some(v), Some(b)) = (field(n, "name"), field(n, "value"), field(n, "body")) {
                    st.declare_each(self.t(x), field(n, "type").map_or("", |t| self.t(t)));
                    self.jvm_mutates(self.t(v), b, st);
                }
            }
            "for_statement" => {
                let (Some(c), Some(body)) = (field(n, "condition").filter(|c| c.kind() == "binary_expression"), field(n, "body")) else { return };
                let (i, end) = (field(c, "left").map_or("", |x| self.t(x)), field(c, "right").map_or("", |x| self.t(x)));
                let op = field(c, "operator").map_or("", |o| self.t(o));
                // `i += 2` 로 돌면 둘씩 묶은 것이다.
                if op == "<" && field(n, "update").is_some_and(|u| u.kind() == "update_expression") {
                    let xs = end.strip_suffix(".length").or_else(|| end.strip_suffix(".size()")).unwrap_or("");
                    self.jvm_next(xs, i, body);
                }
                if op != "<=" {
                    return;
                }
                let want = match (end.strip_suffix(".length"), end.strip_suffix(".size()")) {
                    (Some(a), _) => format!("{a}[{i}]"),
                    (_, Some(a)) => format!("{a}.get({i})"),
                    _ => return,
                };
                if let Some(p) = self.t(body).find(&want) {
                    self.spot(IssueKind::Bounds, 3, walk::line_at(self.src, body.start_byte() + p), format!("<= 로 돌아 마지막에 {want} 이 범위를 벗어남"));
                }
            }
            "method_invocation" | "object_creation_expression" => {
                if let Some(c) = self.jvm_call(n) {
                    let dropped = st.up(0).is_some_and(|u| u.kind() == "expression_statement");
                    self.jvm_calls(n, &c, st, dropped);
                    self.java_chain(n, &c, st);
                }
            }
            "field_access" => {
                if let Some(o) = field(n, "object").filter(|o| o.kind() == "method_invocation") {
                    self.java_null(o, line(n), st);
                }
            }
            "array_access" => {
                if let (Some(a), Some(i)) = (field(n, "array"), field(n, "index")) {
                    self.past_end(l, self.t(a), self.t(i));
                }
            }
            "update_expression" => {
                if let Some(x) = n.named_child(0) {
                    self.jvm_race(x, st, None);
                }
            }
            "binary_expression" => self.java_binary(n, st),
            "assignment_expression" => self.java_assign(n, st),
            "if_statement" => {
                if field(n, "consequence").is_some_and(|b| self.t(b) == ";") {
                    self.spot(IssueKind::OddCondition, 3, l, "if 바로 뒤의 ; 때문에 아래 문장이 조건과 관계없이 돎");
                }
                if let Some(c) = field(n, "condition") {
                    if let Some(a) = c.named_child(0).filter(|a| a.kind() == "assignment_expression" && field(*a, "right").is_some_and(|r| matches!(self.t(r), "true" | "false"))) {
                        self.spot(IssueKind::OddCondition, 3, l, format!("비교가 아니라 대입: {}", short(self.t(a))));
                    }
                    self.jvm_twice(n, self.t(c), st);
                }
            }
            "synchronized_statement" => {
                if let (Some(o), Some(b)) = (n.named_child(0).and_then(|p| p.named_child(0)), field(n, "body")) {
                    self.jvm_held(l, self.t(o), b, st);
                }
            }
            "finally_clause" => self.leaves_finally(n),
            "catch_clause" => {
                let t = kid(n, "catch_formal_parameter").and_then(|p| kid(p, "catch_type")).map_or("", |t| self.t(t));
                if t == "NullPointerException" {
                    self.spot(IssueKind::Swallowed, 2, l, "널을 확인하는 대신 NullPointerException 을 잡음");
                }
            }
            "switch_expression" => {
                let v: Vec<_> = field(n, "body")
                    .map(named)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|g| g.kind() == "switch_block_statement_group")
                    .map(|g| {
                        let (labels, body): (Vec<_>, Vec<_>) = named(g).into_iter().filter(|x| !x.kind().ends_with("comment")).partition(|x| x.kind() == "switch_label");
                        (labels.iter().flat_map(|x| named(*x)).map(|x| self.t(x)).collect(), body, g.start_byte())
                    })
                    .collect();
                if !v.is_empty() {
                    self.cases(l, &v, |ck, n| ck.java_leaves(n));
                }
            }
            "decimal_integer_literal" | "decimal_floating_point_literal" if st.fns.len() > 1 => {
                let table = st.ups.iter().rev().take(5).any(|u| matches!(u.kind(), "array_initializer" | "annotation" | "enum_constant" | "field_declaration"));
                let named = st.above("variable_declarator").and_then(|v| field(v, "name")).is_some_and(|x| constant(self.t(x)));
                if !table && !named {
                    self.number(self.t(n).trim_end_matches(['d', 'D']), l);
                }
            }
            _ => {}
        }
    }

    pub fn wild(&mut self, n: Node<'a>) {
        self.spot(IssueKind::WildImport, 1, line(n), format!("{}: 이름이 어디서 왔는지 이 파일만 보고는 알 수 없음", short(self.t(n))));
    }

    pub fn leaves_finally(&mut self, n: Node<'a>) {
        let mut at = None;
        visit(n, &mut |x| {
            if matches!(x.kind(), "return_statement" | "return_expression") {
                at = at.or(Some(line(x)));
            }
            !matches!(x.kind(), "lambda_expression" | "lambda_literal" | "class_body")
        });
        if let Some(l) = at {
            self.spot(IssueKind::Swallowed, 3, l, "finally 안의 return 이 나고 있던 예외를 지움");
        }
    }

    fn java_leaves(&self, n: Node<'a>) -> bool {
        match n.kind() {
            "break_statement" | "return_statement" | "continue_statement" | "throw_statement" | "yield_statement" => true,
            "block" | "synchronized_statement" => {
                let b = field(n, "body").unwrap_or(n);
                named(b).into_iter().rfind(|c| !c.kind().ends_with("comment")).is_some_and(|c| self.java_leaves(c))
            }
            "if_statement" => field(n, "consequence").is_some_and(|c| self.java_leaves(c)) && field(n, "alternative").is_some_and(|c| self.java_leaves(c)),
            "while_statement" => field(n, "condition").is_some_and(|c| self.t(c).contains("true")),
            "try_statement" | "try_with_resources_statement" => {
                let done = |c: Option<Node<'a>>| c.is_some_and(|c| self.java_leaves(c));
                done(field(n, "body")) && named(n).into_iter().filter(|c| c.kind() == "catch_clause").all(|c| done(field(c, "body")))
            }
            "expression_statement" => self.t(n).starts_with("System.exit("),
            _ => false,
        }
    }

    fn java_class(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let mut names = vec![];
        for m in named(n) {
            match m.kind() {
                "field_declaration" => {
                    let (mods, ty) = (self.mods(m), field(m, "type").map_or("", |t| self.t(t)));
                    let is = |w| has_word(mods, w);
                    for d in named(m).into_iter().filter(|d| d.kind() == "variable_declarator") {
                        let Some(x) = field(d, "name") else { continue };
                        // volatile 인 필드는 타입 앞에 적어 둔다.
                        let ty = if is("volatile") { "volatile " } else { ty };
                        st.declare(self.t(x), ty, field(d, "value"), !is("final"));
                        if is("static") && matches!(ty, "SimpleDateFormat" | "DateFormat" | "Calendar") {
                            self.spot(IssueKind::ThreadShared, 2, line(d), format!("{ty} 는 여러 스레드가 함께 쓰면 안 되는데 static 으로 나눠 씀"));
                        }
                    }
                }
                "method_declaration" => {
                    let name = field(m, "name").map_or("", |x| self.t(x));
                    let one = field(m, "parameters").map_or(0, |p| p.named_child_count());
                    if name != "equals" || one == 1 {
                        names.push((name, field(m, "name").map_or(line(m), line)));
                    }
                }
                _ => {}
            }
        }
        self.jvm_equals(&names);
    }

    fn java_fun(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let l = line(n);
        let mut flags = vec![];
        for p in field(n, "parameters").map(named).unwrap_or_default() {
            let (Some(x), ty) = (field(p, "name"), field(p, "type").map_or("", |t| self.t(t))) else { continue };
            st.declare(self.t(x), ty, None, true);
            let f = st.fns.last_mut().unwrap();
            f.vars.get_mut(self.t(x)).unwrap().depth = 0;
            // 수로 받은 값은 경로나 주소가 될 수 없다.
            if ty == "String" && TAINTED.iter().any(|a| self.mods(p).contains(a)) {
                f.taint.insert(self.t(x));
            }
            if ty == "boolean" {
                flags.push(self.t(x));
            }
        }
        if flags.len() >= 3 && !self.mods(n).contains("@Override") {
            self.spot(IssueKind::BoolParams, if flags.len() >= 4 { 2 } else { 1 }, l, format!("참거짓 인자 {}개: {}", flags.len(), flags.join(", ")));
        }
        let Some(body) = field(n, "body") else { return };
        let name = st.fun().name;
        if name == "checkServerTrusted" && named(body).iter().all(|c| c.kind().ends_with("comment")) {
            self.spot(IssueKind::WeakSecurity, 3, l, "checkServerTrusted 가 비어 있어 아무 인증서나 믿음");
        }
        if has_word(self.mods(n), "synchronized") {
            let id = if has_word(self.mods(n), "static") { "class" } else { "this" };
            self.jvm_held(l, id, body, st);
        }
        let (mut none, mut value) = (false, false);
        visit(body, &mut |x| {
            if x.kind() == "return_statement" {
                match x.named_child(0) {
                    Some(v) if v.kind() == "null_literal" => none = true,
                    Some(_) => value = true,
                    None => {}
                }
            }
            !matches!(x.kind(), "lambda_expression" | "class_body")
        });
        if none && value {
            self.nullable.push(l);
        }
    }

    fn java_local(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let ty = field(n, "type").map_or("", |t| self.t(t));
        for d in named(n).into_iter().filter(|d| d.kind() == "variable_declarator") {
            let (Some(x), v) = (field(d, "name"), field(d, "value")) else { continue };
            let name = self.t(x);
            st.declare(name, ty, v, true);
            let Some(v) = v else { continue };
            if self.jvm_tainted(v, st) {
                st.fns.last_mut().unwrap().taint.insert(name);
            }
            self.jvm_open(name, v, st);
            self.jvm_pool(name, v, st);
            // 널을 기본 타입에 담으면 그 자리에서 죽는다.
            if matches!(ty, "int" | "long" | "double" | "float" | "boolean") {
                if let Some((why, need)) = self.java_may_null(v, st).filter(|x| x.1.is_none()) {
                    self.spot(IssueKind::NullDeref, 2, line(d), format!("널이 {ty} 로 바뀌며 죽음. {why}"));
                    self.out.spots.last_mut().unwrap().need = need;
                }
            }
            if ty == "long" {
                self.java_wide(v, st);
            }
            // 널을 돌려주기도 하는 함수의 결과를 확인 없이 씀
            if let Some((why, need)) = self.java_may_null(v, st) {
                let end = st.up(0).map_or(n.end_byte(), |u| u.end_byte());
                if let Some(l) = self.first_deref(n.end_byte(), end, name) {
                    self.spot(IssueKind::NullDeref, 2, l, format!("{name} 이 널인지 확인하지 않고 씀. {why}"));
                    self.out.spots.last_mut().unwrap().need = need;
                }
            }
        }
    }

    /// `long n = a * b` 는 int 로 곱한 뒤에 넓힌다.
    fn java_wide(&mut self, v: Node<'a>, st: &St<'a>) {
        let v = strip(v);
        if v.kind() != "binary_expression" || field(v, "operator").is_none_or(|o| self.t(o) != "*") {
            return;
        }
        let (mut all, mut lits, mut value) = (true, true, 1i64);
        visit(v, &mut |x| {
            match x.kind() {
                "binary_expression" => all &= field(x, "operator").is_some_and(|o| self.t(o) == "*"),
                "parenthesized_expression" => {}
                "decimal_integer_literal" => match self.t(x).replace('_', "").parse::<i64>() {
                    Ok(i) => value = value.saturating_mul(i),
                    Err(_) => all = false,
                },
                "identifier" => {
                    lits = false;
                    all &= st.var(self.t(x)).is_some_and(|v| v.ty == "int");
                }
                _ => all = false,
            }
            all
        });
        if all && lits && value > i32::MAX as i64 {
            self.spot(IssueKind::SizeMath, 3, line(v), format!("{} 는 int 로 곱해 넘친 값이 들어감", short(self.t(v))));
        } else if all && !lits {
            self.spot(IssueKind::SizeMath, 1, line(v), format!("{} 를 int 로 곱한 뒤 long 에 넣어 이미 넘쳤을 수 있음", short(self.t(v))));
        }
    }

    /// 널일 수 있는 결과: (까닭, 이 이름의 함수가 정말 널을 돌려줄 때만)
    fn java_may_null(&self, v: Node<'a>, st: &St<'a>) -> Option<(String, Option<String>)> {
        let c = self.jvm_call(v).filter(|_| v.kind() == "method_invocation")?;
        let ty = st.var(c.owner.trim_start_matches("this.")).map_or("", |v| v.ty.split('<').next().unwrap_or(""));
        if c.name == "get" && c.args.len() == 1 && ty.ends_with("Map") {
            // 넣은 것을 바로 꺼내거나 열쇠를 돌며 꺼내는 것은 있는 것이 분명하다.
            let known = ["containsKey(", "putIfAbsent(", "keySet()", ".put(", "computeIfAbsent("].iter().any(|w| self.t(st.fun().node).contains(&format!("{}.{w}", c.owner)));
            let fixed = c.args[0].kind() == "field_access" || constant(tail(self.t(c.args[0])));
            return (!known && !fixed).then(|| (format!("{}.get 은 없는 열쇠에 널을 돌려줌", c.owner), None));
        }
        if c.name == "readLine" || c.name == "getResourceAsStream" || (c.name == "listFiles" && ty == "File") {
            return Some((format!("{} 은 {} 널을 돌려줌", c.name, if c.name == "readLine" { "끝에 닿으면" } else { "읽지 못하면" }), None));
        }
        Some((format!("{} 는 널을 돌려주기도 함", c.name), Some(c.name.to_string())))
    }

    fn java_null(&mut self, o: Node<'a>, l: u32, st: &St<'a>) {
        let call = self.t(o);
        let asked = st.ups.iter().any(|u| match u.kind() {
            "if_statement" | "ternary_expression" | "while_statement" => field(*u, "condition").is_some_and(|c| c.end_byte() <= o.start_byte() && self.t(c).contains(call)),
            "binary_expression" => field(*u, "left").is_some_and(|c| c.end_byte() <= o.start_byte() && self.t(c).contains(call)),
            _ => false,
        });
        if let Some((why, need)) = self.java_may_null(o, st).filter(|_| !asked) {
            self.spot(IssueKind::NullDeref, 2, l, format!("{why}: {}", short(call)));
            self.out.spots.last_mut().unwrap().need = need;
        }
    }

    /// 앞 호출의 결과에 바로 이어 부르는 것
    fn java_chain(&mut self, n: Node<'a>, c: &jvm::Call<'a>, st: &St<'a>) {
        let Some(o) = c.at else { return };
        let l = line(n);
        if matches!(c.name, "get" | "getAsInt" | "getAsDouble" | "getAsLong") && c.args.is_empty() {
            let last = self.jvm_call(o).map_or("", |c| c.name);
            let found = matches!(last, "findFirst" | "findAny" | "max" | "min" | "reduce" | "findById") && !c.owner.starts_with("Math.");
            let opt = st.var(c.owner).is_some_and(|v| v.ty.starts_with("Optional"));
            let body = self.t(st.fun().node);
            let asked = [".isPresent", ".isEmpty"].iter().any(|w| body.contains(&format!("{}{w}", c.owner)));
            if found || (opt && !asked) {
                self.spot(IssueKind::NullDeref, 2, l, format!("비어 있을 수 있는 Optional 을 확인 없이 꺼냄: {}", short(self.t(n))));
            }
            return;
        }
        if o.kind() == "method_invocation" {
            self.java_null(o, l, st);
        }
    }

    fn java_binary(&mut self, n: Node<'a>, st: &St<'a>) {
        let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return };
        let o = field(n, "operator").map_or("", |o| self.t(o));
        self.odd_compare(n, o);
        if !matches!(o, "==" | "!=") {
            return;
        }
        let l = line(n);
        let ty = |x: Node<'a>| st.var(self.t(x).trim_start_matches("this.")).map_or("", |v| v.ty);
        let text = |x: Node<'a>| x.kind() == "string_literal" || ty(x) == "String";
        // equals 안에서 먼저 같은 것인지 보는 것은 흔한 지름길이다.
        let quick = self.t(st.fun().node).contains(&format!("{}.equals({})", self.t(a), self.t(b)));
        if a.kind() == "string_literal" && b.kind() != "null_literal" || b.kind() == "string_literal" && a.kind() != "null_literal" || text(a) && text(b) && !quick {
            self.spot(IssueKind::OddCondition, 3, l, format!("글의 내용이 아니라 같은 객체인지를 견줌: {}", short(self.t(n))));
        } else if BOXED.contains(&ty(a)) && BOXED.contains(&ty(b)) && !quick {
            self.spot(IssueKind::OddCondition, 3, l, format!("{} 는 127 을 넘으면 같은 수여도 다르다고 나옴: {}", ty(a), short(self.t(n))));
        }
    }

    fn java_assign(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return };
        let (ta, tb, l) = (self.t(a), self.t(b), line(n));
        if a.kind() == "identifier" && self.jvm_tainted(b, st) {
            st.fns.last_mut().unwrap().taint.insert(ta);
        }
        let op = field(n, "operator").map_or("", |o| self.t(o));
        if op.len() == 2 {
            self.jvm_race(a, st, None);
        }
        let Some(ty) = st.outer(ta).map(|v| v.ty) else { return };
        if ty == "String" && (op == "+=" || tb.starts_with(&format!("{ta} + "))) {
            self.spot(IssueKind::Quadratic, 2, l, format!("한 바퀴마다 글 {ta} 전체를 새로 복사함. StringBuilder 를 쓰세요"));
        } else if BOXED.contains(&ty) && op.len() == 2 {
            self.spot(IssueKind::LoopWaste, 2, l, format!("{ta} 가 {ty} 라서 한 바퀴마다 객체를 새로 만듦"));
        }
    }
}
