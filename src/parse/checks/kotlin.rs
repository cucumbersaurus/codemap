//! Kotlin. 널과 빠진 갈래는 컴파일러가 보므로 그 약속을 깨는 자리를 본다.
use super::c::short;
use super::jvm::{EACH, kid};
use super::walk::{Lang, St};
use super::*;

/// 넘긴 자리에서 바로 도는 함수. 안에 있는 코드는 바깥과 이어진다.
const INLINE: [&str; 11] = ["let", "run", "apply", "also", "with", "use", "withLock", "synchronized", "takeIf", "runCatching", "buildString"];

fn is_loop(k: &str) -> bool {
    matches!(k, "for_statement" | "while_statement" | "do_while_statement")
}

impl<'a> Ck<'a> {
    pub fn kotlin(&mut self, root: Node<'a>) {
        let lang = Lang {
            loops: |_, up, n| is_loop(up.kind()) && n.kind() == "block",
            fun: |ck, n, st| match n.kind() {
                "function_declaration" => Some((field(n, "name").map_or("", |x| ck.t(x)), false)),
                "class_declaration" | "object_declaration" => Some((field(n, "name").map_or("", |x| ck.t(x)), false)),
                "companion_object" | "anonymous_function" | "getter" | "setter" => Some(("", false)),
                "lambda_literal" => {
                    let call = st.ups.iter().rev().find(|u| u.kind() == "call_expression").and_then(|c| ck.jvm_call(*c));
                    match call {
                        Some(c) if EACH.contains(&c.name) => Some(("", true)),
                        Some(c) if INLINE.contains(&c.name) => None,
                        _ => Some(("", false)),
                    }
                }
                _ => None,
            },
            visit: Ck::kt_node,
        };
        self.tour(root, &lang);
    }

    /// 넣은 값의 꼴로 짐작한 타입
    fn kt_guess(&self, v: Node<'a>) -> &'a str {
        if v.kind() == "string_literal" {
            return "String";
        }
        let Some(c) = self.jvm_call(v) else { return "" };
        match c.name {
            "listOf" | "emptyList" => "List",
            "mutableListOf" | "arrayListOf" | "toMutableList" | "ArrayList" => "MutableList",
            n if c.owner.is_empty() && n.starts_with(char::is_uppercase) => n,
            _ => "",
        }
    }

    fn kt_node(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let l = line(n);
        match n.kind() {
            "import" if self.t(n).trim_end().ends_with(".*") => self.wild(n),
            "class_body" => {
                let mut names = vec![];
                for m in named(n) {
                    match m.kind() {
                        "property_declaration" => self.kt_prop(m, st, true),
                        "function_declaration" => names.push((field(m, "name").map_or("", |x| self.t(x)), field(m, "name").map_or(line(m), line))),
                        _ => {}
                    }
                }
                self.jvm_equals(&names);
            }
            "class_parameter" | "parameter" => {
                let v = named(n);
                let Some(x) = v.iter().find(|x| x.kind() == "identifier") else { return };
                let ty = v.iter().find(|t| t.kind().ends_with("_type")).map_or("", |t| self.t(*t));
                st.declare(self.t(*x), ty, None, false);
                let f = st.fns.last_mut().unwrap();
                f.vars.get_mut(self.t(*x)).unwrap().depth = 0;
                let mods = st.up(0).map_or("", |u| self.t(u));
                let web = ["@RequestParam", "@PathVariable", "@RequestBody", "@RequestHeader"];
                if ty.starts_with("String") && web.iter().any(|a| mods.contains(a)) && self.src[..n.start_byte()].trim_end().ends_with(|c: char| c != ',' && c != '(') {
                    st.fns.last_mut().unwrap().taint.insert(self.t(*x));
                }
            }
            "function_declaration" => {
                let empty = kid(n, "function_body").is_some_and(|b| b.named_child(0).is_some_and(|b| self.t(b) == "Unit" || b.kind() == "block" && named(b).iter().all(|c| c.kind().ends_with("comment"))));
                if st.fun().name == "checkServerTrusted" && empty {
                    self.spot(IssueKind::WeakSecurity, 3, l, "checkServerTrusted 가 비어 있어 아무 인증서나 믿음");
                }
            }
            "property_declaration" if st.up(0).is_none_or(|u| u.kind() != "class_body") => self.kt_prop(n, st, false),
            "unary_expression" if self.t(n).ends_with("!!") => self.kt_sure(n, st),
            "index_expression" => {
                if let [a, i] = named(n)[..] {
                    self.past_end(l, self.t(a), self.t(i));
                }
            }
            // `++` 는 단항식과 같은 이름의 마디로 읽힌다.
            "unary_expression" | "postfix_expression" | "prefix_expression" if self.t(n).ends_with("++") || self.t(n).ends_with("--") => {
                if let Some(x) = n.named_child(0) {
                    self.jvm_race(x, st, None);
                }
            }
            "for_statement" => self.kt_for(n, st),
            "call_expression" => {
                // `f(1) { }` 의 안쪽 호출은 바깥에서 함께 봤다.
                if st.up(0).is_some_and(|u| u.kind() == "call_expression" && u.start_byte() == n.start_byte()) {
                    return;
                }
                let Some(c) = self.jvm_call(n) else { return };
                self.jvm_calls(n, &c, st, self.kt_dropped(n, st));
                self.kt_call(n, &c, st);
            }
            "binary_expression" => self.odd_compare(n, field(n, "operator").map_or("", |o| self.t(o))),
            "assignment" => {
                let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return };
                let (ta, tb) = (self.t(a), self.t(b));
                let op = field(n, "operator").map_or("", |o| self.t(o));
                if op.len() == 2 {
                    self.jvm_race(a, st, None);
                }
                let Some((ty, mutable)) = st.outer(ta).map(|v| (v.ty, v.mutable)) else { return };
                let grows = op == "+=" || tb.starts_with(&format!("{ta} + "));
                if ty == "String" && grows {
                    self.spot(IssueKind::Quadratic, 2, l, format!("한 바퀴마다 글 {ta} 전체를 새로 복사함. buildString 을 쓰세요"));
                } else if mutable && (ty == "List" || ty.starts_with("List<")) && grows {
                    self.spot(IssueKind::Quadratic, 2, l, format!("{ta} 는 바꿀 수 없는 목록이라 한 바퀴마다 전체를 새로 복사함"));
                }
            }
            "if_expression" => {
                if let Some(c) = field(n, "condition") {
                    self.jvm_twice(n, self.t(c), st);
                }
            }
            "finally_block" => self.leaves_finally(n),
            "catch_block" if kid(n, "user_type").is_some_and(|t| self.t(t) == "NullPointerException") => {
                self.spot(IssueKind::Swallowed, 2, l, "널을 확인하는 대신 NullPointerException 을 잡음")
            }
            "number_literal" | "float_literal" if st.fns.len() > 1 => {
                let table = st.ups.iter().rev().take(5).any(|u| matches!(u.kind(), "annotation" | "enum_entry" | "class_parameter" | "collection_literal"));
                // `Color(0xFF…)`, `16.dp` 처럼 값을 늘어놓는 자리
                let own = st.above("property_declaration").is_some_and(|p| {
                    let t = self.t(p);
                    t.contains("const val") || kid(p, "variable_declaration").and_then(|v| v.named_child(0)).is_some_and(|x| constant(self.t(x)))
                });
                if !table && !own {
                    self.number(self.t(n), l);
                }
            }
            _ => {}
        }
    }

    fn kt_prop(&mut self, n: Node<'a>, st: &mut St<'a>, member: bool) {
        let v = named(n);
        let value = v.last().copied().filter(|x| !matches!(x.kind(), "variable_declaration" | "multi_variable_declaration" | "modifiers" | "getter" | "setter" | "property_delegate"));
        let mods = kid(n, "modifiers").map_or("", |m| self.t(m));
        let Some(d) = kid(n, "variable_declaration") else { return };
        let Some(x) = d.named_child(0) else { return };
        let name = self.t(x);
        let ty = named(d).into_iter().find(|t| t.kind().ends_with("_type")).map(|t| self.t(t)).or(value.map(|v| self.kt_guess(v))).unwrap_or("");
        let ty = if mods.contains("Volatile") { "volatile " } else { ty };
        let t = self.t(n);
        let mutable = t.strip_prefix(mods).unwrap_or(t).trim_start().starts_with("var");
        st.declare(name, ty, value, mutable);
        let shared = !st.fns.iter().any(|f| f.node.kind() == "class_declaration") || st.fun().node.kind() == "companion_object";
        if (member && shared || st.fns.len() == 1) && matches!(ty, "SimpleDateFormat" | "Calendar") {
            self.spot(IssueKind::ThreadShared, 2, line(n), format!("{ty} 는 여러 스레드가 함께 쓰면 안 되는데 하나를 나눠 씀"));
        }
        let Some(v) = value.filter(|_| !member) else { return };
        if self.jvm_tainted(v, st) {
            st.fns.last_mut().unwrap().taint.insert(name);
        }
        // `열기 ?: return` 의 왼쪽
        let open = if v.kind() == "binary_expression" && field(v, "operator").is_some_and(|o| self.t(o) == "?:") { field(v, "left").unwrap_or(v) } else { v };
        self.jvm_open(name, open, st);
        self.jvm_pool(name, v, st);
        // `copy()` 는 안에 든 목록까지 복사하지 않는다.
        if let Some(c) = self.jvm_call(v).filter(|c| c.name == "copy" && c.args.is_empty() && !c.owner.is_empty()) {
            self.shared_inside(name, c.owner, st);
        }
        // 파일 맨 위의 객체를 다른 이름으로 받아 고치는 것
        if v.kind() == "identifier" && st.global(self.t(v)).is_some_and(|g| g.val.is_some_and(|x| x.kind() == "call_expression")) {
            self.shared_alias(name, self.t(v), st);
        }
        // 자바 함수가 돌려준 널은 컴파일러가 막지 못한다.
        if let Some(c) = self.jvm_call(v).filter(|_| ty.is_empty()) {
            let end = st.up(0).map_or(n.end_byte(), |u| u.end_byte());
            if let Some(l) = self.first_deref(n.end_byte(), end, name) {
                self.spot(IssueKind::NullDeref, 2, l, format!("{name} 이 널인지 확인하지 않고 씀. 자바 함수 {} 는 널을 돌려주기도 함", c.name));
                self.out.spots.last_mut().unwrap().need = Some(c.name.to_string());
            }
        }
    }

    /// 값으로 쓰이지 않는 문장인가. 갈래의 마지막 줄은 그 갈래의 값이다.
    fn kt_dropped(&self, n: Node<'a>, st: &St<'a>) -> bool {
        let Some(b) = st.up(0).filter(|u| u.kind() == "block") else { return false };
        let last = named(b).last().is_some_and(|x| x.id() == n.id());
        !last || st.up(1).is_some_and(|u| u.kind() == "function_body" || is_loop(u.kind())) || st.up(2).is_some_and(|u| u.kind() == "block")
    }

    /// `!!` 는 널이면 그 자리에서 멈춘다.
    fn kt_sure(&mut self, n: Node<'a>, st: &St<'a>) {
        let Some(x) = field(n, "argument").or_else(|| n.named_child(0)) else { return };
        let t = self.t(x);
        // 바로 앞에서 확인한 값을 컴파일러가 따라가지 못해 붙인 것
        let asked = st.ups.iter().any(|u| match u.kind() {
            "if_expression" | "while_statement" => field(*u, "condition").is_some_and(|c| self.t(c).contains(&format!("{t} != null"))),
            "binary_expression" => field(*u, "left").is_some_and(|c| c.end_byte() <= n.start_byte() && self.t(c).contains(&format!("{t} != null"))),
            _ => false,
        });
        if asked {
            return;
        }
        let call = self.jvm_call(x).map_or("", |c| c.name);
        let miss = x.kind() == "index_expression" || matches!(call, "find" | "firstOrNull" | "lastOrNull" | "maxOrNull" | "minOrNull" | "getOrNull" | "get" | "toIntOrNull" | "singleOrNull" | "maxByOrNull" | "minByOrNull" | "listFiles" | "readLine" | "getParameter");
        self.spot(IssueKind::NullDeref, if miss { 2 } else { 1 }, line(n), format!("널이면 바로 멈추는 !! 를 씀: {}", short(self.t(n))));
    }

    fn kt_for(&mut self, n: Node<'a>, st: &mut St<'a>) {
        let v = named(n);
        let Some(body) = v.iter().find(|x| x.kind() == "block").copied() else { return };
        let Some(over) = v.iter().find(|x| !matches!(x.kind(), "variable_declaration" | "multi_variable_declaration" | "block" | "annotation")).copied() else { return };
        let i = kid(n, "variable_declaration").and_then(|d| d.named_child(0)).map_or("", |x| self.t(x));
        if !i.is_empty() {
            st.declare_each(i, "");
        }
        let t = self.t(over);
        // `0..xs.size` 는 끝을 품는다.
        if let Some(a) = t.split_once("..").filter(|r| !r.1.starts_with('<')).and_then(|r| r.1.trim().strip_suffix(".size").or_else(|| r.1.trim().strip_suffix(".length"))) {
            if let Some(p) = self.t(body).find(&format!("{a}[{i}]")) {
                self.spot(IssueKind::Bounds, 3, walk::line_at(self.src, body.start_byte() + p), format!("{t} 는 끝을 품어 마지막에 {a}[{i}] 이 범위를 벗어남"));
            }
        }
        let xs = t.strip_prefix("0 until ").or_else(|| t.strip_prefix("0..<")).and_then(|r| r.trim().strip_suffix(".size").or_else(|| r.trim().strip_suffix(".length"))).or_else(|| t.strip_suffix(".indices"));
        self.jvm_next(xs.unwrap_or(""), i, body);
        self.jvm_mutates(t, body, st);
    }

    /// `val c = x.copy(); c.tags.add(…)` 는 x 의 목록도 바꾼다.
    fn shared_inside(&mut self, name: &str, from: &str, st: &St<'a>) {
        let mut at = None;
        visit(st.fun().node, &mut |x| {
            if x.kind() == "call_expression" && at.is_none() {
                if let Some(c) = self.jvm_call(x).filter(|c| c.owner.starts_with(&format!("{name}.")) && matches!(c.name, "add" | "addAll" | "put" | "putAll" | "remove" | "clear" | "removeAll")) {
                    at = Some((line(x), c.owner));
                }
            }
            true
        });
        if let Some((l, o)) = at {
            self.spot(IssueKind::SharedDefault, 2, l, format!("copy 는 겉만 복사해 {o} 는 {from} 의 것과 같은 하나임"));
        }
    }

    fn kt_call(&mut self, n: Node<'a>, c: &jvm::Call<'a>, st: &St<'a>) {
        let l = line(n);
        let body = c.args.last().copied().filter(|b| b.kind() == "lambda_literal");
        match c.name {
            "launch" | "async" | "produce" if c.owner == "GlobalScope" => self.spot(IssueKind::LeakPath, 2, l, "GlobalScope 에서 띄운 일은 화면이나 서비스가 끝나도 멈추지 않음"),
            "forEach" => {
                if let Some(b) = body {
                    self.jvm_mutates(c.owner, b, st);
                }
            }
            "synchronized" if c.owner.is_empty() && c.args.len() == 2 => {
                if let Some(b) = body {
                    self.jvm_held(l, self.t(c.args[0]), b, st);
                }
            }
            "withLock" => {
                if let Some(b) = body {
                    self.jvm_held(l, c.owner, b, st);
                }
            }
            "toLong" if c.args.is_empty() => {
                // `(a * b).toLong()` 은 이미 넘친 뒤에 넓힌다.
                let inner = c.at.map(|a| if a.kind() == "parenthesized_expression" { a.named_child(0).unwrap_or(a) } else { a });
                let mul = inner.filter(|b| b.kind() == "binary_expression" && field(*b, "operator").is_some_and(|o| self.t(o) == "*"));
                let int = |x: Option<Node<'a>>| x.is_some_and(|x| st.var(self.t(x)).is_some_and(|v| v.ty == "Int") || x.kind() == "number_literal" && !self.t(x).ends_with('L'));
                if mul.is_some_and(|b| int(field(b, "left")) && int(field(b, "right"))) {
                    self.spot(IssueKind::SizeMath, 2, l, format!("Int 로 곱한 뒤 넓혀 이미 넘쳤을 수 있음: {}", short(self.t(n))));
                }
            }
            _ => {}
        }
    }
}
