//! Java
use super::*;
use crate::model::flags;

/// 컴파일러에게만 하는 말이라 밖에서 부른다는 뜻이 아닌 애너테이션
pub const QUIET: [&str; 14] = [
    "Deprecated", "SuppressWarnings", "Nullable", "NonNull", "NotNull", "Nonnull", "SafeVarargs", "FunctionalInterface", "Getter", "Setter", "Data",
    "ThreadSafe", "GuardedBy", "JvmStatic",
];
/// 요청에서 값을 받는 메서드
pub const ROUTES: [&str; 10] = [
    "GetMapping", "PostMapping", "PutMapping", "DeleteMapping", "PatchMapping", "RequestMapping", "Path", "MessageMapping", "KafkaListener", "RabbitListener",
];

fn kids<'t>(n: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    named(n).into_iter().filter(|c| c.kind() == kind).collect()
}

/// 자바와 코틀린이 함께 쓰는 자리
impl<'a> Cx<'a> {
    pub fn jvm_import(&mut self, path: Vec<String>, alias: Option<&str>, glob: bool, line: u32) {
        self.out.imports.push(RawImport {
            kind: ImportKind::Jvm,
            path,
            item: None,
            alias: alias.map(str::to_string),
            glob,
            level: 0,
            module: 0,
            line,
        });
    }

    pub fn jvm_test(name: &str) -> bool {
        let s = name.split('.').next().unwrap_or("");
        s.ends_with("Test") || s.ends_with("Tests") || s.ends_with("IT") || s.ends_with("Spec")
    }

    /// 자바와 코틀린에서 뜻이 같은 호출
    pub fn jvm_call_signal(&mut self, name: &str, owner: &str, args: &[Node], line: u32) {
        let text = args.iter().map(|a| self.t(*a)).collect::<Vec<_>>().join(", ");
        let low = owner.to_lowercase();
        let first = args.first().map(|a| self.t(*a)).unwrap_or("");
        // 글과 이름을 이어 붙인 것인가
        let built = first.contains('"') && (first.contains("\" +") || first.contains("+ \"") || first.contains("\"+") || first.contains('$') || first.contains("String.format") || first.contains(".formatted("));
        match (owner, name) {
            ("System.out" | "System.err", "println" | "print" | "printf") => self.signal(Sig::Log, name, line),
            ("Thread" | "TimeUnit.SECONDS" | "TimeUnit.MILLISECONDS", "sleep") => self.signal(Sig::Sleep, "sleep", line),
            ("Files", "readAllBytes" | "readString" | "readAllLines" | "write" | "writeString" | "lines" | "copy" | "newBufferedReader") => self.signal(Sig::Io, name, line),
            (_, "getParameter" | "getQueryString" | "getHeader") if low.contains("req") => self.signal(Sig::Input, "웹 요청", line),
            (_, "readObject" | "readUnshared") if args.is_empty() => self.signal(Sig::Deser, name, line),
            (_, "exec") if owner.contains("Runtime") || low.contains("runtime") => {
                // 상수로 적은 명령은 밖에서 바꿀 수 없다.
                if !(first.starts_with('"') && !built) {
                    self.signal(Sig::Exec, "Runtime.exec", line);
                }
            }
            (_, "eval") if low.contains("engine") => self.signal(Sig::Eval, name, line),
            (_, "executeQuery" | "executeUpdate" | "execute" | "prepareStatement" | "createQuery" | "createNativeQuery" | "rawQuery" | "execSQL" | "queryForObject" | "queryForList") if built => {
                let up = text.to_uppercase();
                if ["SELECT ", "INSERT ", "UPDATE ", "DELETE ", "DROP ", "FROM "].iter().any(|k| up.contains(k)) {
                    self.signal(Sig::Sql, name, line);
                }
            }
            (_, "lock" | "lockInterruptibly") if args.is_empty() && low.contains("lock") => self.signal(Sig::Lock, ".lock()", line),
            (_, "debug" | "info" | "trace") if matches!(&*low, "log" | "logger" | "timber") => self.signal(Sig::Log, name, line),
            (_, "submit" | "execute") if ["exec", "pool", "service", "worker"].iter().any(|k| low.contains(k)) => {
                let v = args.iter().map(|a| self.idents(*a)).collect::<Vec<_>>().join(" ");
                self.signal(Sig::Submit, &v, line);
            }
            _ => {}
        }
    }

    pub fn jvm_new_signal(&mut self, ty: &str, args: &[Node], line: u32) {
        match ty.split('<').next().unwrap_or(ty) {
            "Thread" | "Timer" => {
                let v = args.iter().map(|a| self.idents(*a)).collect::<Vec<_>>().join(" ");
                self.signal(Sig::Spawn, &v, line);
            }
            "ProcessBuilder" if args.iter().any(|a| matches!(self.t(*a), "\"sh\"" | "\"bash\"" | "\"cmd\"" | "\"cmd.exe\"" | "\"/bin/sh\"")) => {
                self.signal(Sig::Exec, "ProcessBuilder", line)
            }
            t @ ("FileInputStream" | "FileOutputStream" | "FileReader" | "FileWriter" | "RandomAccessFile" | "Socket") => self.signal(Sig::Io, t, line),
            "LinkedList" => self.signal(Sig::Scatter, "LinkedList", line),
            _ => {}
        }
    }

    pub fn jvm_type_signal(&mut self, text: &str) -> u16 {
        let head = text.split('<').next().unwrap_or(text);
        let head = head.rsplit('.').next().unwrap_or(head);
        let sync = head.starts_with("Atomic") || head.starts_with("Concurrent") || head.starts_with("CopyOnWrite") || head.ends_with("Lock") || matches!(head, "ThreadLocal" | "LongAdder" | "Semaphore" | "CountDownLatch");
        if sync { flags::SYNC } else { 0 }
    }
}

impl<'a> Cx<'a> {
    pub fn java_file(&mut self, root: Node, name: &str) {
        self.in_test = Self::jvm_test(name);
        self.out.entry = self.in_test || matches!(name, "package-info.java" | "module-info.java");
        for n in named(root) {
            match n.kind() {
                "package_declaration" => {
                    let p = named(n).into_iter().rfind(|c| matches!(c.kind(), "scoped_identifier" | "identifier"));
                    self.out.modules[0] = p.map(|p| self.t(p).split('.').map(|s| s.trim().to_string()).collect()).unwrap_or_default();
                }
                "import_declaration" => {
                    let Some(p) = n.named_child(0) else { continue };
                    let glob = !kids(n, "asterisk").is_empty();
                    self.jvm_import(self.t(p).split('.').map(|s| s.trim().to_string()).collect(), None, glob, Self::line(n));
                }
                _ => self.java_member(n, NONE),
            }
        }
        self.out.entry |= self.out.syms.iter().any(|s| s.name == "main" && s.flags & flags::ENTRY != 0);
    }

    /// 접근 제한과 애너테이션
    fn java_mods(&mut self, n: Node, s: u32) -> u16 {
        let mut f = 0;
        for m in kids(n, "modifiers") {
            let t = self.t(m);
            if t.split_whitespace().any(|w| w == "public") {
                f |= flags::PUB;
            }
            for a in named(m).into_iter().filter(|a| a.kind().ends_with("annotation")) {
                let name = field(a, "name").map(|x| self.t(x)).unwrap_or("");
                if !QUIET.contains(&name) {
                    f |= flags::ENTRY;
                }
                self.under(s, |cx| {
                    if ROUTES.contains(&name) {
                        cx.signal(Sig::Input, "웹 요청", Self::line(a));
                    }
                    cx.java_expr(a, 0);
                });
            }
        }
        f
    }

    fn java_type(&mut self, n: Node, parent: u32) {
        let Some(name) = field(n, "name") else { return };
        let kind = match n.kind() {
            "interface_declaration" | "annotation_type_declaration" => SymKind::Trait,
            "enum_declaration" => SymKind::Enum,
            _ => SymKind::Class,
        };
        let s = self.sym(self.t(name), kind, parent, n);
        let f = self.java_mods(n, s);
        self.out.syms[s as usize].flags |= f;
        self.under(s, |cx| {
            let mut bases = vec![];
            for h in named(n).into_iter().filter(|c| matches!(c.kind(), "superclass" | "super_interfaces" | "extends_interfaces")) {
                for t in named(h) {
                    if t.kind() == "type_list" { bases.extend(named(t)) } else { bases.push(t) }
                }
            }
            for b in bases {
                let t = base_type(cx.t(b));
                cx.out.syms[s as usize].bases.extend(t);
                // `Base<Item>` 의 Item 도 쓰는 것이다.
                for a in kids(b, "type_arguments") {
                    cx.java_expr(a, 0);
                }
            }
            if n.kind() == "record_declaration" {
                for p in field(n, "parameters").map(named).unwrap_or_default() {
                    if let (Some(x), Some(t)) = (field(p, "name"), field(p, "type")) {
                        let i = cx.sym(cx.t(x), SymKind::Field, s, p);
                        cx.out.syms[i as usize].ty = base_type(cx.t(t));
                        cx.under(i, |cx| cx.java_expr(t, 0));
                    }
                }
            }
            for m in field(n, "body").map(named).unwrap_or_default() {
                cx.java_member(m, s);
            }
        });
    }

    fn java_member(&mut self, n: Node, class: u32) {
        match n.kind() {
            "class_declaration" | "interface_declaration" | "enum_declaration" | "record_declaration" | "annotation_type_declaration" => self.java_type(n, class),
            "enum_body_declarations" => named(n).into_iter().for_each(|m| self.java_member(m, class)),
            "field_declaration" | "constant_declaration" => {
                let mods = kids(n, "modifiers").first().map(|m| self.t(*m)).unwrap_or("");
                let word = |w: &str| mods.split_whitespace().any(|x| x == w);
                // 바뀔 수 있는 정적 필드는 전역 변수와 같다.
                let global = word("static") && !word("final");
                let ty = field(n, "type");
                for d in fields(n, "declarator") {
                    let Some(x) = field(d, "name") else { continue };
                    let kind = if class == NONE { SymKind::Variable } else { SymKind::Field };
                    let s = self.sym(self.t(x), kind, class, n);
                    let f = self.java_mods(n, s) & !flags::ENTRY;
                    let text = ty.map(|t| self.t(t)).unwrap_or("");
                    let f = f | self.jvm_type_signal(text) | if global { flags::STATIC } else { 0 };
                    let sym = &mut self.out.syms[s as usize];
                    sym.flags |= f;
                    sym.ty = base_type(text);
                    self.under(s, |cx| {
                        if let Some(t) = ty {
                            cx.java_expr(t, 0);
                        }
                        if let Some(v) = field(d, "value") {
                            cx.java_locals(v, 0);
                            cx.java_expr(v, 0);
                            cx.locals.clear();
                        }
                    });
                }
            }
            "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => self.java_function(n, class),
            "line_comment" | "block_comment" => {}
            _ => self.under(class, |cx| {
                cx.java_locals(n, 0);
                cx.java_expr(n, 0);
                cx.locals.clear();
            }),
        }
    }

    fn java_params(&mut self, params: Node, out: &mut Vec<String>) {
        for p in named(params) {
            let name = field(p, "name").or_else(|| kids(p, "variable_declarator").first().and_then(|d| field(*d, "name")));
            let Some(name) = name.or_else(|| (p.kind() == "identifier").then_some(p)) else { continue };
            let ty = field(p, "type").and_then(|t| base_type(self.t(t)));
            self.locals.insert(self.t(name).to_string(), ty);
            out.push(self.t(name).to_string());
        }
    }

    fn java_function(&mut self, n: Node, class: u32) {
        let Some(name) = field(n, "name").map(|x| self.t(x)) else { return };
        let kind = if class == NONE { SymKind::Function } else { SymKind::Method };
        let s = self.sym(name, kind, class, n);
        let mut f = self.java_mods(n, s);
        let head = &self.src[n.start_byte()..field(n, "name").map(|x| x.start_byte()).unwrap_or(n.start_byte())];
        if name == "main" && head.contains("static") {
            f |= flags::ENTRY;
        }
        let prev = std::mem::replace(&mut self.cur, s);
        let saved = std::mem::take(&mut self.locals);
        let mut params = vec![];
        if let Some(p) = field(n, "parameters") {
            self.java_params(p, &mut params);
        }
        match field(n, "body") {
            Some(b) => {
                self.java_locals(b, 0);
                self.body_metrics(s, b);
                if f & flags::ENTRY == 0 && self.java_forwards(b, &params) {
                    f |= flags::PASSTHROUGH;
                }
            }
            None => f |= flags::DECL,
        }
        for c in ["type", "parameters", "body"] {
            if let Some(x) = field(n, c) {
                self.java_expr(x, 0);
            }
        }
        for t in kids(n, "throws") {
            self.java_expr(t, 0);
        }
        let sym = &mut self.out.syms[s as usize];
        sym.flags |= f;
        sym.param_names = params;
        self.locals = saved;
        self.cur = prev;
    }

    fn java_forwards(&self, body: Node, params: &[String]) -> bool {
        let v: Vec<Node> = named(body).into_iter().filter(|c| !c.kind().ends_with("comment")).collect();
        let [only] = v[..] else { return false };
        let Some(call) = only.named_child(0).filter(|c| c.kind() == "method_invocation" && matches!(only.kind(), "return_statement" | "expression_statement")) else {
            return false;
        };
        if field(call, "object").is_some_and(|o| o.kind() == "super") {
            return false;
        }
        let args: Vec<&str> = field(call, "arguments").map(named).unwrap_or_default().into_iter().map(|a| self.t(a)).collect();
        is_forwarding(params, &args)
    }

    fn java_locals(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match n.kind() {
            "local_variable_declaration" => {
                let ty = field(n, "type").map(|t| self.t(t)).unwrap_or("");
                for d in fields(n, "declarator") {
                    let Some(x) = field(d, "name") else { continue };
                    let ty = if ty == "var" {
                        field(d, "value").filter(|v| v.kind() == "object_creation_expression").and_then(|v| field(v, "type")).and_then(|t| base_type(self.t(t)))
                    } else {
                        base_type(ty)
                    };
                    self.locals.insert(self.t(x).to_string(), ty);
                }
            }
            "enhanced_for_statement" | "resource" | "catch_formal_parameter" | "instanceof_expression" | "formal_parameter" => {
                if let Some(x) = field(n, "name") {
                    let ty = field(n, "type").or_else(|| field(n, "right")).map(|t| self.t(t)).filter(|t| *t != "var").and_then(base_type);
                    self.locals.insert(self.t(x).to_string(), ty);
                }
            }
            "lambda_expression" => {
                if let Some(p) = field(n, "parameters") {
                    if p.kind() == "identifier" {
                        self.locals.insert(self.t(p).to_string(), None);
                    } else {
                        self.java_params(p, &mut vec![]);
                    }
                }
            }
            _ => {}
        }
        for c in named(n) {
            self.java_locals(c, depth + 1);
        }
    }

    fn java_args(&mut self, n: Node, each: bool, depth: u32) {
        for a in field(n, "arguments").map(named).unwrap_or_default() {
            let l = (each && a.kind() == "lambda_expression") as u8;
            self.loops = self.loops.saturating_add(l);
            self.java_expr(a, depth + 1);
            self.loops = self.loops.saturating_sub(l);
        }
    }

    fn java_expr(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let line = Self::line(n);
        match n.kind() {
            "line_comment" | "block_comment" | "switch_label" | "break_statement" | "continue_statement" => {}
            "identifier" | "type_identifier" => self.name_ref(self.t(n), EdgeKind::Use, line),
            "scoped_type_identifier" | "scoped_identifier" => {
                let segs: Vec<&str> = self.t(n).split('.').map(|s| s.split('<').next().unwrap_or(s).trim()).collect();
                self.chain_ref(&segs, false, false, line);
            }
            "field_access" => self.java_chain(n, false, depth),
            "method_invocation" => {
                let name = field(n, "name").map(|x| self.t(x)).unwrap_or("");
                let owner = field(n, "object").map(|x| self.t(x)).unwrap_or("");
                let args = field(n, "arguments").map(named).unwrap_or_default();
                self.jvm_call_signal(name, owner, &args, line);
                match field(n, "object") {
                    // 메서드와 지역 변수는 이름이 같아도 다른 것이다.
                    None => self.push_ref(Target::Name(name.to_string()), EdgeKind::Call, line),
                    Some(_) => self.java_chain(n, true, depth),
                }
                if matches!(name, "add" | "put" | "remove" | "clear" | "addAll" | "putAll" | "putIfAbsent") {
                    if let Some(o) = field(n, "object") {
                        self.write_signal(o);
                    }
                }
                self.java_args(n, name == "forEach", depth);
            }
            "object_creation_expression" => {
                if let Some(t) = field(n, "type") {
                    let text = self.t(t);
                    let args = field(n, "arguments").map(named).unwrap_or_default();
                    self.jvm_new_signal(text, &args, line);
                    if let Some(b) = base_type(text) {
                        let segs: Vec<&str> = b.split("::").collect();
                        if let [one] = segs[..] { self.name_ref(one, EdgeKind::Call, line) } else { self.chain_ref(&segs, false, true, line) }
                    }
                    for a in kids(t, "type_arguments") {
                        self.java_expr(a, depth + 1);
                    }
                }
                self.java_args(n, false, depth);
                for b in kids(n, "class_body") {
                    self.java_expr(b, depth + 1);
                }
            }
            "method_reference" => {
                let v = named(n);
                let (Some(o), Some(m)) = (v.first(), v.last().filter(|m| m.kind() == "identifier" && v.len() > 1)) else {
                    return v.into_iter().for_each(|c| self.java_expr(c, depth + 1));
                };
                match o.kind() {
                    "this" | "super" => self.push_ref(Target::Member(Recv::SelfTy, self.t(*m).into()), EdgeKind::Call, line),
                    "identifier" | "type_identifier" => self.chain_ref(&[self.t(*o), self.t(*m)], false, true, line),
                    _ => self.java_expr(*o, depth + 1),
                }
            }
            "marker_annotation" | "annotation" => {
                if let Some(x) = field(n, "name") {
                    self.java_expr(x, depth + 1);
                }
                if let Some(a) = field(n, "arguments") {
                    self.java_expr(a, depth + 1);
                }
            }
            "element_value_pair" => {
                if let Some(v) = field(n, "value") {
                    self.java_expr(v, depth + 1);
                }
            }
            "string_literal" => self.string(self.t(n).trim_matches('"'), line),
            _ => {
                // 함수 안에 적은 이름 없는 클래스의 메서드 이름은 참조가 아니다.
                let own = matches!(n.kind(), "method_declaration" | "class_declaration" | "constructor_declaration" | "record_declaration" | "labeled_statement");
                let skip = if n.kind() == "labeled_statement" { n.named_child(0) } else { field(n, "name").filter(|_| own) };
                match n.kind() {
                    "assignment_expression" => {
                        if let Some(l) = field(n, "left") {
                            self.write_signal(l);
                        }
                    }
                    "update_expression" => {
                        if let Some(l) = n.named_child(0) {
                            self.write_signal(l);
                        }
                    }
                    "synchronized_statement" => self.signal(Sig::Lock, "synchronized", line),
                    "catch_clause" => self.java_catch(n),
                    "array_access" => self.index_signal(n, false),
                    _ => {}
                }
                let var = self.push_loop_var(n);
                let mut c = n.walk();
                for ch in n.named_children(&mut c) {
                    if skip.is_some_and(|s| s.id() == ch.id()) {
                        continue;
                    }
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.java_expr(ch, depth + 1);
                    self.loops = self.loops.saturating_sub(body);
                }
                if var {
                    self.loop_vars.pop();
                }
            }
        }
    }

    /// 빈 catch. 까닭을 주석으로 적었거나 이름을 ignored 로 지은 것은 일부러 그런 것이다.
    fn java_catch(&mut self, n: Node) {
        let name = kids(n, "catch_formal_parameter").first().and_then(|p| field(*p, "name")).map(|x| self.t(x)).unwrap_or("");
        let empty = field(n, "body").is_some_and(|b| silent(self.src, b));
        if empty && !name.starts_with("ignore") && !name.starts_with("expected") && name != "_" {
            self.signal(Sig::Swallow, "catch", Self::line(n));
        }
    }

    fn java_chain(&mut self, n: Node, call: bool, depth: u32) {
        let line = Self::line(n);
        let mut segs: Vec<&str> = vec![];
        let mut cur = n;
        // 부르는 것은 맨 끝만이다. `a.b().c` 의 b() 는 결과의 타입을 알 수 없다.
        loop {
            match cur.kind() {
                "field_access" => segs.extend(field(cur, "field").map(|x| self.t(x))),
                "method_invocation" if cur.id() == n.id() => segs.extend(field(cur, "name").map(|x| self.t(x))),
                "parenthesized_expression" => {
                    match cur.named_child(0) {
                        Some(c) => cur = c,
                        None => return,
                    }
                    continue;
                }
                _ => break,
            }
            match field(cur, "object") {
                Some(o) => cur = o,
                None => return,
            }
        }
        if segs.is_empty() {
            return self.java_expr(cur, depth + 1);
        }
        match cur.kind() {
            "identifier" => {
                segs.push(self.t(cur));
                segs.reverse();
                self.chain_ref(&segs, false, call, line);
            }
            "this" => {
                segs.push("this");
                segs.reverse();
                self.chain_ref(&segs, true, call, line);
            }
            _ => {
                let recv = match cur.kind() {
                    "super" => Recv::SelfTy,
                    "object_creation_expression" if segs.len() == 1 => field(cur, "type").and_then(|t| base_type(self.t(t))).map_or(Recv::Unknown, Recv::Type),
                    _ => Recv::Unknown,
                };
                self.push_ref(Target::Member(recv, segs[0].to_string()), if call { EdgeKind::Call } else { EdgeKind::Use }, line);
                if cur.kind() != "super" {
                    self.java_expr(cur, depth + 1);
                }
            }
        }
    }
}
