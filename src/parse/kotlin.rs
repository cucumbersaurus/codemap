//! Kotlin. 이 문법의 마디에는 이름표가 거의 없어 자리와 종류로 가른다.
use super::java::QUIET;
use super::*;
use crate::model::flags;

const WORDS: [&str; 8] = ["true", "false", "null", "it", "field", "break", "continue", "this"];
/// 넘긴 블록을 원소마다 부르는 함수
const EACH: [&str; 14] = [
    "forEach", "forEachIndexed", "map", "mapIndexed", "mapNotNull", "filter", "flatMap", "fold", "reduce", "any", "all", "none", "associate", "repeat",
];

pub fn child<'t>(n: Node<'t>, kind: &str) -> Option<Node<'t>> {
    named(n).into_iter().find(|c| c.kind() == kind)
}

fn is_type(n: Node) -> bool {
    matches!(n.kind(), "user_type" | "nullable_type" | "function_type" | "parenthesized_type")
}

pub fn has_token(n: Node, t: &str) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|x| !x.is_named() && x.kind() == t)
}

/// `!!` 와 괄호를 벗긴다.
pub fn peel(mut n: Node) -> Node {
    while matches!(n.kind(), "unary_expression" | "parenthesized_expression") {
        let bang = n.kind() == "parenthesized_expression" || n.child(n.child_count().saturating_sub(1) as u32).is_some_and(|c| c.kind() == "!!");
        match n.named_child(0).filter(|_| bang) {
            Some(c) => n = c,
            None => break,
        }
    }
    n
}

/// 문법이 `!a.b()` 를 `(!a).b()` 로 읽으므로, 점 앞에서는 앞에 붙은 부호도 벗긴다.
pub fn owner(mut n: Node) -> Node {
    loop {
        n = peel(n);
        match n.named_child(0).filter(|_| n.kind() == "unary_expression") {
            Some(c) => n = c,
            None => return n,
        }
    }
}

impl<'a> Cx<'a> {
    pub fn kt_file(&mut self, root: Node, name: &str) {
        self.in_test = Self::jvm_test(name);
        self.out.entry = self.in_test || name.ends_with(".kts");
        for n in named(root) {
            match n.kind() {
                "package_header" => {
                    self.out.modules[0] = child(n, "qualified_identifier").map(|p| self.kt_path(p)).unwrap_or_default();
                }
                "import" => {
                    let Some(p) = child(n, "qualified_identifier") else { continue };
                    let alias = child(n, "identifier").map(|a| self.t(a));
                    self.jvm_import(self.kt_path(p), alias, self.t(n).trim_end().ends_with('*'), Self::line(n));
                }
                _ => self.kt_member(n, NONE, false),
            }
        }
        self.out.entry |= self.out.syms.iter().any(|s| s.name == "main" && s.kind == SymKind::Function);
    }

    fn kt_path(&self, n: Node) -> Vec<String> {
        named(n).into_iter().filter(|c| c.kind() == "identifier").map(|c| self.t(c).trim_matches('`').to_string()).collect()
    }

    fn kt_ty(&self, n: Node) -> Option<String> {
        base_type(self.t(n).trim_end_matches('?'))
    }

    /// 앞에 붙은 말. 애너테이션이 가리키는 것은 s 의 참조로 적는다.
    fn kt_mods(&mut self, n: Node, s: u32) -> u16 {
        let mut f = flags::PUB;
        for m in named(n).into_iter().filter(|m| m.kind() == "modifiers") {
            for w in self.t(m).split_whitespace() {
                match w {
                    "private" | "internal" | "protected" => f &= !flags::PUB,
                    "override" | "operator" | "expect" | "actual" => f |= flags::ENTRY,
                    _ => {}
                }
            }
            for a in named(m).into_iter().filter(|a| a.kind() == "annotation") {
                let name = self.t(a).trim_start_matches('@').split(['(', ' ', '\n']).next().unwrap_or("");
                if !QUIET.contains(&name) {
                    f |= flags::ENTRY;
                }
                self.under(s, |cx| {
                    if super::java::ROUTES.contains(&name) {
                        cx.signal(Sig::Input, "웹 요청", Self::line(a));
                    }
                    cx.kt_expr(a, 0);
                });
            }
        }
        f
    }

    fn kt_type(&mut self, n: Node, parent: u32) {
        let Some(name) = field(n, "name").map(|x| self.t(x)) else { return };
        let body = named(n).into_iter().find(|c| matches!(c.kind(), "class_body" | "enum_class_body"));
        let mods = child(n, "modifiers").map(|m| self.t(m)).unwrap_or("");
        let kind = if has_token(n, "interface") {
            SymKind::Trait
        } else if mods.split_whitespace().any(|w| w == "enum") || body.is_some_and(|b| b.kind() == "enum_class_body") {
            SymKind::Enum
        } else {
            SymKind::Class
        };
        let s = self.sym(name, kind, parent, n);
        let f = self.kt_mods(n, s);
        self.out.syms[s as usize].flags |= f;
        let saved = std::mem::take(&mut self.locals);
        self.under(s, |cx| {
            if let Some(ps) = child(n, "primary_constructor").and_then(|c| child(c, "class_parameters")) {
                for p in named(ps).into_iter().filter(|p| p.kind() == "class_parameter") {
                    let (Some(x), t) = (child(p, "identifier"), named(p).into_iter().find(|c| is_type(*c))) else { continue };
                    let ty = t.and_then(|t| cx.kt_ty(t));
                    let mut at = s;
                    if has_token(p, "val") || has_token(p, "var") {
                        at = cx.sym(cx.t(x), SymKind::Field, s, p);
                        cx.out.syms[at as usize].ty = ty.clone();
                    }
                    // 기본값과 타입
                    for c in named(p).into_iter().filter(|c| c.id() != x.id() && c.kind() != "modifiers") {
                        cx.under(at, |cx| cx.kt_expr(c, 0));
                    }
                }
            }
            for d in child(n, "delegation_specifiers").map(named).unwrap_or_default() {
                for x in named(d) {
                    let t = if x.kind() == "user_type" { Some(x) } else { child(x, "user_type") };
                    if let Some(t) = t {
                        let b = cx.kt_ty(t);
                        cx.out.syms[s as usize].bases.extend(b);
                        if let Some(a) = child(t, "type_arguments") {
                            cx.kt_expr(a, 0);
                        }
                    }
                    for v in named(x).into_iter().filter(|v| x.kind() != "user_type" && !is_type(*v)) {
                        cx.kt_expr(v, 0);
                    }
                }
            }
            let single = n.kind() == "object_declaration";
            for m in body.map(named).unwrap_or_default() {
                cx.kt_member(m, s, single);
            }
        });
        self.locals = saved;
    }

    /// single 이면 하나뿐인 object 의 속이다. 거기 있는 var 는 전역 변수와 같다.
    fn kt_member(&mut self, n: Node, class: u32, single: bool) {
        match n.kind() {
            "class_declaration" | "object_declaration" => self.kt_type(n, class),
            "companion_object" => {
                for m in child(n, "class_body").map(named).unwrap_or_default() {
                    self.kt_member(m, class, true);
                }
            }
            "function_declaration" | "secondary_constructor" => self.kt_function(n, class),
            "property_declaration" => {
                let kind = if class == NONE { SymKind::Variable } else { SymKind::Field };
                let vars: Vec<Node> = match child(n, "multi_variable_declaration") {
                    Some(m) => named(m),
                    None => child(n, "variable_declaration").into_iter().collect(),
                };
                let value = self.kt_value(n);
                let mut first = NONE;
                for v in vars {
                    let Some(x) = child(v, "identifier") else { continue };
                    let s = self.sym(self.t(x).trim_matches('`'), kind, class, n);
                    let t = named(v).into_iter().find(|c| is_type(*c));
                    let text = t.or(value).map(|t| self.t(t)).unwrap_or("");
                    let mut f = self.kt_mods(n, s) & !flags::ENTRY | self.jvm_type_signal(text);
                    if single && has_token(n, "var") {
                        f |= flags::STATIC;
                    }
                    let ty = t.and_then(|t| self.kt_ty(t)).or_else(|| value.and_then(|v| self.kt_ctor(v)));
                    let sym = &mut self.out.syms[s as usize];
                    sym.flags |= f;
                    sym.ty = ty;
                    if first == NONE {
                        first = s;
                    }
                }
                let at = if first == NONE { class } else { first };
                let saved = std::mem::take(&mut self.locals);
                self.under(at, |cx| {
                    for c in named(n).into_iter().filter(|c| c.kind() != "modifiers") {
                        cx.kt_locals(c, true, 0);
                        // 이 이름은 지역 이름이 아니라 방금 만든 심볼이다.
                        cx.locals.retain(|_, _| c.kind() != "variable_declaration");
                        cx.kt_expr(c, 0);
                    }
                });
                self.locals = saved;
            }
            "type_alias" => {
                let Some(x) = field(n, "type") else { return };
                let s = self.sym(self.t(x), SymKind::Alias, class, n);
                if let Some(t) = named(n).into_iter().find(|c| is_type(*c)) {
                    self.out.syms[s as usize].ty = self.kt_ty(t);
                    self.under(s, |cx| cx.kt_expr(t, 0));
                }
            }
            "enum_entry" => {
                for c in named(n).into_iter().skip(1) {
                    self.under(class, |cx| cx.kt_expr(c, 0));
                }
            }
            c if c.ends_with("comment") => {}
            _ => {
                let saved = std::mem::take(&mut self.locals);
                self.under(class, |cx| {
                    cx.kt_locals(n, true, 0);
                    cx.kt_expr(n, 0);
                });
                self.locals = saved;
            }
        }
    }

    /// `val x: T = 값` 의 값
    fn kt_value(&self, n: Node<'a>) -> Option<Node<'a>> {
        named(n).into_iter().find(|c| !matches!(c.kind(), "modifiers" | "variable_declaration" | "multi_variable_declaration" | "property_delegate" | "getter" | "setter" | "type_constraints" | "type_parameters") && !is_type(*c) && !c.kind().ends_with("comment"))
    }

    fn kt_ctor(&self, v: Node) -> Option<String> {
        let v = peel(v);
        match v.kind() {
            "call_expression" => {
                let f = v.named_child(0).filter(|f| f.kind() == "identifier")?;
                let name = self.t(f);
                name.starts_with(|c: char| c.is_uppercase()).then(|| name.to_string())
            }
            "as_expression" => self.kt_ty(field(v, "right")?),
            _ => None,
        }
    }

    fn kt_function(&mut self, n: Node, class: u32) {
        let id = field(n, "name");
        let name = id.map(|x| self.t(x).trim_matches('`')).unwrap_or("constructor");
        let kind = if class == NONE { SymKind::Function } else { SymKind::Method };
        let s = self.sym(name, kind, class, n);
        let mut f = self.kt_mods(n, s);
        // `fun Foo.bar()` 는 Foo 의 메서드처럼 불린다.
        let recv = named(n).into_iter().find(|c| is_type(*c)).filter(|t| id.is_some_and(|x| t.start_byte() < x.start_byte()));
        if let Some(t) = recv {
            self.out.syms[s as usize].owner = self.kt_ty(t);
        }
        if name == "main" && class == NONE {
            f |= flags::ENTRY;
        }
        let prev = std::mem::replace(&mut self.cur, s);
        let saved = std::mem::take(&mut self.locals);
        let mut params = vec![];
        for p in child(n, "function_value_parameters").map(named).unwrap_or_default().into_iter().filter(|p| p.kind() == "parameter") {
            let Some(x) = child(p, "identifier") else { continue };
            let ty = named(p).into_iter().find(|c| is_type(*c)).and_then(|t| self.kt_ty(t));
            self.locals.insert(self.t(x).to_string(), ty);
            params.push(self.t(x).to_string());
        }
        let body = named(n).into_iter().find(|c| matches!(c.kind(), "function_body" | "block"));
        match body {
            Some(b) => {
                let own = self.kt_locals(b, false, 0);
                self.body_metrics(s, b);
                self.out.syms[s as usize].locals = (own + params.len() as u32).min(255) as u8;
                if f & flags::ENTRY == 0 && self.kt_forwards(b, &params) {
                    f |= flags::PASSTHROUGH;
                }
            }
            None => f |= if id.is_some() { flags::DECL } else { 0 },
        }
        for c in named(n).into_iter().filter(|c| c.kind() != "modifiers" && Some(c.id()) != id.map(|x| x.id())) {
            self.kt_expr(c, 0);
        }
        let sym = &mut self.out.syms[s as usize];
        sym.flags |= f;
        sym.param_names = params;
        self.locals = saved;
        self.cur = prev;
    }

    fn kt_forwards(&self, body: Node, params: &[String]) -> bool {
        let mut n = body;
        for _ in 0..4 {
            if !matches!(n.kind(), "function_body" | "block" | "return_expression") {
                break;
            }
            let v = named(n);
            let [one] = v[..] else { return false };
            n = one;
        }
        if n.kind() != "call_expression" || self.t(n).starts_with("super") || named(n).iter().any(|c| c.kind() == "annotated_lambda") {
            return false;
        }
        let args: Vec<&str> = child(n, "value_arguments").map(named).unwrap_or_default().into_iter().map(|a| self.t(a)).collect();
        is_forwarding(params, &args)
    }

    fn kt_locals(&mut self, n: Node, nested: bool, depth: u32) -> u32 {
        if depth > MAX_DEPTH {
            return 0;
        }
        let mut own = 0;
        match n.kind() {
            "property_declaration" => {
                own += !nested as u32;
                if let Some(v) = child(n, "variable_declaration") {
                    let ty = named(v).into_iter().find(|c| is_type(*c)).and_then(|t| self.kt_ty(t)).or_else(|| self.kt_value_type(n));
                    if let Some(x) = child(v, "identifier") {
                        self.locals.insert(self.t(x).to_string(), ty);
                    }
                }
            }
            "variable_declaration" | "parameter" | "catch_block" => {
                if let Some(x) = child(n, "identifier") {
                    let ty = named(n).into_iter().find(|c| is_type(*c)).and_then(|t| self.kt_ty(t));
                    let e = self.locals.entry(self.t(x).to_string()).or_insert(None);
                    if e.is_none() {
                        *e = ty;
                    }
                }
            }
            _ => {}
        }
        let deeper = nested || matches!(n.kind(), "lambda_literal" | "object_literal" | "function_declaration");
        for c in named(n) {
            own += self.kt_locals(c, deeper, depth + 1);
        }
        own
    }

    fn kt_value_type(&self, n: Node) -> Option<String> {
        named(n).into_iter().rev().find(|c| matches!(c.kind(), "call_expression" | "as_expression" | "unary_expression")).and_then(|v| self.kt_ctor(v))
    }

    fn kt_expr(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let line = Self::line(n);
        match n.kind() {
            "line_comment" | "block_comment" | "label" | "labeled_expression" | "type_parameters" => {}
            "identifier" => {
                let t = self.t(n);
                if !WORDS.contains(&t) {
                    self.name_ref(t.trim_matches('`'), EdgeKind::Use, line);
                }
            }
            "user_type" => {
                let segs: Vec<&str> = named(n).into_iter().filter(|c| c.kind() == "identifier").map(|c| self.t(c)).collect();
                if let [one] = segs[..] { self.name_ref(one, EdgeKind::Use, line) } else { self.chain_ref(&segs, false, false, line) }
                if let Some(a) = child(n, "type_arguments") {
                    self.kt_expr(a, depth + 1);
                }
            }
            "navigation_expression" => self.kt_chain(n, false, depth),
            "call_expression" => {
                let v = named(n);
                let Some(&f) = v.first() else { return };
                // `f(1) { … }` 는 호출이 두 겹으로 나온다.
                let inner = if f.kind() == "call_expression" { f.named_child(0).unwrap_or(f) } else { f };
                let full = self.t(inner);
                let name = full.rsplit(['.', '?']).next().unwrap_or(full);
                if f.kind() != "call_expression" {
                    let args: Vec<Node> = child(n, "value_arguments").map(named).unwrap_or_default();
                    let owner = full[..full.len() - name.len()].trim_end_matches(['.', '?', '!']);
                    if inner.kind() == "identifier" {
                        self.jvm_new_signal(name, &args, line);
                        if name == "println" {
                            self.signal(Sig::Log, name, line);
                        }
                    }
                    self.jvm_call_signal(name, owner, &args, line);
                }
                if name == "thread" && !full.contains('.') {
                    let v = v[1..].iter().map(|a| self.idents(*a)).collect::<Vec<_>>().join(" ");
                    if !v.is_empty() {
                        self.signal(Sig::Spawn, &v, line);
                    }
                }
                if matches!(name, "withLock" | "synchronized") && v.last().is_some_and(|a| a.kind() == "annotated_lambda") {
                    self.signal(Sig::Lock, name, line);
                }
                match f.kind() {
                    "identifier" => self.name_ref(self.t(f), EdgeKind::Call, line),
                    "navigation_expression" => {
                        self.kt_chain(f, true, depth);
                        if matches!(name, "add" | "put" | "remove" | "clear" | "addAll" | "putAll") {
                            if let Some(o) = f.named_child(0) {
                                self.write_signal(o);
                            }
                        }
                    }
                    _ => self.kt_expr(f, depth + 1),
                }
                for a in v.into_iter().skip(1) {
                    let l = (EACH.contains(&name) && a.kind() == "annotated_lambda") as u8;
                    self.loops = self.loops.saturating_add(l);
                    self.kt_expr(a, depth + 1);
                    self.loops = self.loops.saturating_sub(l);
                }
            }
            // `이름 = 값`
            "value_argument" if has_token(n, "=") => {
                for c in named(n).into_iter().skip(1) {
                    self.kt_expr(c, depth + 1);
                }
            }
            "variable_declaration" | "parameter" => {
                for c in named(n).into_iter().filter(|c| c.kind() != "identifier") {
                    self.kt_expr(c, depth + 1);
                }
            }
            "callable_reference" => {
                let v = named(n);
                match v[..] {
                    [m] => self.name_ref(self.t(m), EdgeKind::Call, line),
                    [o, m] => {
                        let root = self.t(o);
                        if matches!(root, "this" | "super") {
                            self.push_ref(Target::Member(Recv::SelfTy, self.t(m).into()), EdgeKind::Call, line);
                        } else if o.kind() == "user_type" {
                            self.chain_ref(&[root, self.t(m)], false, true, line);
                        } else {
                            self.kt_expr(o, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
            "infix_expression" => {
                let v = named(n);
                for (i, c) in v.into_iter().enumerate() {
                    if i == 1 && c.kind() == "identifier" { self.name_ref(self.t(c), EdgeKind::Call, line) } else { self.kt_expr(c, depth + 1) }
                }
            }
            "string_literal" | "multiline_string_literal" => {
                let v = named(n);
                if !v.iter().any(|c| c.kind() == "interpolation") {
                    self.string(self.t(n).trim_matches('"'), line);
                }
                for c in v.into_iter().filter(|c| c.kind() == "interpolation") {
                    self.kt_expr(c, depth + 1);
                }
            }
            _ => {
                let label = field(n, "label").map(|l| l.id());
                // 함수 안에 적은 함수와 이름 없는 object 의 이름은 참조가 아니다.
                let own = if matches!(n.kind(), "function_declaration" | "class_declaration" | "object_declaration") { field(n, "name").map(|x| x.id()) } else { None };
                match n.kind() {
                    "assignment" => {
                        if let Some(l) = field(n, "left") {
                            self.write_signal(l);
                        }
                    }
                    "unary_expression" if has_token(n, "++") || has_token(n, "--") => {
                        if let Some(l) = n.named_child(0) {
                            self.write_signal(l);
                        }
                    }
                    "catch_block" => {
                        let name = child(n, "identifier").map(|x| self.t(x)).unwrap_or("");
                        let block = child(n, "block").is_some_and(|b| silent(self.src, b));
                        if block && !name.starts_with("ignore") && !name.starts_with("expected") && name != "_" {
                            self.signal(Sig::Swallow, "catch", line);
                        }
                    }
                    _ => {}
                }
                let mut c = n.walk();
                for ch in n.named_children(&mut c) {
                    if Some(ch.id()) == label || Some(ch.id()) == own {
                        continue;
                    }
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.kt_expr(ch, depth + 1);
                    self.loops = self.loops.saturating_sub(body);
                }
            }
        }
    }

    fn kt_chain(&mut self, n: Node, call: bool, depth: u32) {
        let line = Self::line(n);
        let mut segs: Vec<&str> = vec![];
        let mut cur = n;
        while cur.kind() == "navigation_expression" {
            segs.extend(cur.named_child(1).map(|x| self.t(x)));
            match cur.named_child(0) {
                Some(o) => cur = owner(o),
                None => return,
            }
        }
        if segs.is_empty() {
            return;
        }
        match cur.kind() {
            "identifier" if !WORDS.contains(&self.t(cur)) => {
                segs.push(self.t(cur));
                segs.reverse();
                self.chain_ref(&segs, false, call, line);
            }
            "this_expression" => {
                segs.push("this");
                segs.reverse();
                self.chain_ref(&segs, true, call, line);
            }
            _ => {
                let sup = cur.kind() == "super_expression";
                let recv = if sup {
                    Recv::SelfTy
                } else {
                    self.kt_ctor(cur).filter(|_| segs.len() == 1).map_or(Recv::Unknown, Recv::Type)
                };
                self.push_ref(Target::Member(recv, segs[0].to_string()), if call { EdgeKind::Call } else { EdgeKind::Use }, line);
                if !sup {
                    self.kt_expr(cur, depth + 1);
                }
            }
        }
    }
}
