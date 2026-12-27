use super::*;
use crate::model::flags;

impl<'a> Cx<'a> {
    pub fn c_file(&mut self, root: Node, name: &str) {
        self.in_test = name.starts_with("test_") || name.contains("_test.");
        let ino = name.ends_with(".ino");
        self.c_items(root, NONE, false);
        for s in &mut self.out.syms {
            if s.kind != SymKind::Function {
                continue;
            }
            let entry = matches!(
                s.name.as_str(),
                "main" | "wmain" | "WinMain" | "wWinMain" | "DllMain" | "app_main"
                    | "LLVMFuzzerTestOneInput"
            ) || (ino && matches!(s.name.as_str(), "setup" | "loop"));
            // 인터럽트 벡터나 HAL 이 부르는 함수는 코드 안에 호출이 없다.
            let hook = s.name.ends_with("_IRQHandler")
                || s.name.ends_with("_Handler")
                || s.name.ends_with("Callback")
                || s.name == "ISR";
            if entry || hook {
                s.flags |= flags::ENTRY;
            }
            if entry && s.flags & flags::DECL == 0 {
                self.out.entry = true;
            }
        }
        self.out.entry |= self.in_test;
    }

    fn c_items(&mut self, n: Node, class: u32, hidden: bool) {
        for ch in named(n) {
            self.c_item(ch, class, hidden);
        }
    }

    fn c_item(&mut self, n: Node, class: u32, hidden: bool) {
        match n.kind() {
            "preproc_include" => self.c_include(n),
            "preproc_def" | "preproc_function_def" => {
                let Some(name) = field(n, "name") else { return };
                let name = self.t(name);
                let value = field(n, "value").map(|v| self.t(v)).unwrap_or("");
                // 값 없는 매크로는 대부분 include guard 다.
                if value.trim().is_empty() {
                    return;
                }
                let s = self.sym(name, SymKind::Macro, NONE, n);
                // preproc 노드는 줄바꿈까지 포함한다.
                let line = self.out.syms[s as usize].line;
                self.out.syms[s as usize].end_line = line + value.matches('\n').count() as u32;
                let prev = std::mem::replace(&mut self.cur, s);
                for w in value.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
                    if w.len() > 1 && !w.starts_with(|c: char| c.is_ascii_digit()) {
                        self.push_ref(Target::Name(w.into()), EdgeKind::Use, line);
                    }
                }
                self.cur = prev;
            }
            "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif"
            | "preproc_elifdef" | "linkage_specification" | "declaration_list" | "ERROR"
            | "export_declaration" => {
                self.c_items(n, class, hidden);
            }
            "namespace_definition" => {
                let anon = field(n, "name").is_none();
                if let Some(b) = field(n, "body") {
                    self.c_items(b, NONE, hidden || anon);
                }
            }
            "template_declaration" => {
                for ch in named(n) {
                    if ch.kind() != "template_parameter_list" {
                        self.c_item(ch, class, hidden);
                    }
                }
            }
            "function_definition" => self.c_function(n, class, hidden),
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
                self.c_type(n, class, None);
            }
            "type_definition" => {
                let Some(ty) = field(n, "type") else { return };
                let names: Vec<&str> = fields(n, "declarator")
                    .iter()
                    .filter_map(|d| self.c_decl_name(*d))
                    .map(|d| self.t(d))
                    .collect();
                if field(ty, "body").is_some() {
                    let s = self.c_type(ty, class, names.first().copied());
                    if let Some(s) = s {
                        for nm in names {
                            if self.out.syms[s as usize].name != nm {
                                self.out.syms[s as usize].aliases.push(nm.to_string());
                            }
                        }
                    }
                    return;
                }
                let base = base_type(self.t(ty));
                for nm in names {
                    // `typedef struct foo foo;`
                    if base.as_deref() == Some(nm) {
                        continue;
                    }
                    let s = self.sym(nm, SymKind::Alias, class, n);
                    self.out.syms[s as usize].ty = base.clone();
                    self.c_refs_of(s, ty);
                }
            }
            "alias_declaration" => {
                let Some(nm) = field(n, "name") else { return };
                let s = self.sym(self.t(nm), SymKind::Alias, class, n);
                if let Some(t) = field(n, "type") {
                    self.out.syms[s as usize].ty = base_type(self.t(t));
                    self.c_refs_of(s, t);
                }
            }
            "declaration" | "field_declaration" => self.c_declaration(n, class, hidden),
            "expression_statement" | "static_assert_declaration" | "using_declaration" => {
                self.c_expr(n, 0)
            }
            _ => {}
        }
    }

    fn c_refs_of(&mut self, s: u32, n: Node) {
        let prev = std::mem::replace(&mut self.cur, s);
        self.c_expr(n, 0);
        self.cur = prev;
    }

    fn c_include(&mut self, n: Node) {
        let Some(p) = field(n, "path") else { return };
        let raw = self.t(p);
        let kind = if p.kind() == "system_lib_string" {
            ImportKind::SystemInclude
        } else if p.kind() == "string_literal" {
            ImportKind::Include
        } else {
            return;
        };
        let path = raw.trim_matches(|c| matches!(c, '"' | '<' | '>')).replace('\\', "/");
        self.out.imports.push(RawImport {
            kind,
            path: vec![path],
            item: None,
            alias: None,
            glob: true,
            level: 0,
            module: 0,
            line: Self::line(n),
        });
    }

    fn c_is_static(&self, n: Node) -> bool {
        named(n).iter().any(|c| c.kind() == "storage_class_specifier" && self.t(*c) == "static")
    }

    /// 포인터, 배열, 참조 표기를 벗겨 이름 노드를 찾는다.
    fn c_decl_name<'t>(&self, n: Node<'t>) -> Option<Node<'t>> {
        let mut cur = n;
        for _ in 0..32 {
            match cur.kind() {
                "identifier" | "field_identifier" | "type_identifier" | "qualified_identifier"
                | "destructor_name" | "operator_name" | "operator_cast"
                | "structured_binding_declarator" => return Some(cur),
                "template_function" | "template_method" => cur = field(cur, "name")?,
                _ => {
                    cur = field(cur, "declarator").or_else(|| {
                        named(cur).into_iter().find(|c| {
                            c.kind().ends_with("declarator") || c.kind().ends_with("identifier")
                        })
                    })?
                }
            }
        }
        None
    }

    fn c_fn_declarator<'t>(&self, n: Node<'t>) -> Option<Node<'t>> {
        let mut cur = n;
        for _ in 0..32 {
            if cur.kind() == "function_declarator" {
                // `int (*fp)(int)` 는 함수가 아니라 함수 포인터 변수다.
                let inner = field(cur, "declarator")?;
                return (inner.kind() != "parenthesized_declarator").then_some(cur);
            }
            cur = field(cur, "declarator").or_else(|| {
                named(cur).into_iter().find(|c| c.kind().ends_with("declarator"))
            })?;
        }
        None
    }

    /// `ns::Foo::bar` 를 (Foo, bar) 로 나눈다.
    fn c_split_name(&self, n: Node) -> (Option<String>, String) {
        let text: String = self.t(n).split_whitespace().collect::<Vec<_>>().join(" ");
        // 템플릿 인자 안의 `::` 는 구분자가 아니다.
        let mut depth = 0;
        let mut parts: Vec<String> = vec![String::new()];
        let mut it = text.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                ':' if depth == 0 && it.peek() == Some(&':') => {
                    it.next();
                    parts.push(String::new());
                    continue;
                }
                _ if depth > 0 => continue,
                _ => {}
            }
            if c != '<' && c != '>' || text.contains("operator") {
                parts.last_mut().unwrap().push(c);
            }
        }
        let name = parts.pop().unwrap_or_default();
        (parts.pop().filter(|p| !p.is_empty()), name)
    }

    fn c_params(&mut self, fd: Node) -> Vec<String> {
        let mut out = vec![];
        for p in field(fd, "parameters").map(named).unwrap_or_default() {
            if !p.kind().ends_with("parameter_declaration") {
                continue;
            }
            let ty = field(p, "type").and_then(|t| base_type(self.t(t)));
            if let Some(nm) = field(p, "declarator").and_then(|d| self.c_decl_name(d)) {
                let name = self.t(nm).to_string();
                self.locals.insert(name.clone(), ty);
                out.push(name);
            } else if ty.as_deref() != Some("void") {
                out.push(String::new());
            }
        }
        out
    }

    fn c_function(&mut self, n: Node, class: u32, hidden: bool) {
        let Some(fd) = field(n, "declarator").and_then(|d| self.c_fn_declarator(d)) else {
            // 매크로 때문에 잘못 읽힌 정의라도 본문의 참조는 살린다.
            if let Some(b) = field(n, "body") {
                self.c_expr(b, 0);
            }
            return;
        };
        let Some(nm) = field(fd, "declarator").and_then(|d| self.c_decl_name(d)) else { return };
        let (owner, name) = self.c_split_name(nm);
        let mut parent = class;
        if class == NONE {
            if let Some(o) = &owner {
                parent = self.types_named(o).first().copied().unwrap_or(NONE);
            }
        }
        let is_method = parent != NONE || owner.is_some();
        let kind = if is_method { SymKind::Method } else { SymKind::Function };
        let s = self.sym(&name, kind, parent, n);
        let is_static = !is_method && (hidden || self.c_is_static(n));
        let prev = std::mem::replace(&mut self.cur, s);
        let saved = std::mem::take(&mut self.locals);
        let params = self.c_params(fd);
        if let Some(p) = field(fd, "parameters") {
            self.c_expr(p, 0);
        }
        if let Some(t) = field(n, "type") {
            self.c_expr(t, 0);
        }
        let mut forwards = false;
        for c in named(n) {
            if c.kind() == "field_initializer_list" {
                self.c_expr(c, 0);
            }
        }
        if let Some(b) = field(n, "body") {
            self.c_locals(b, 0);
            self.body_metrics(s, b);
            forwards = self.c_forwards(b, &params);
            self.c_expr(b, 0);
        }
        self.locals = saved;
        self.cur = prev;
        let special = name.starts_with('~') || name.starts_with("operator");
        let ctor = owner.as_deref() == Some(name.as_str())
            || (parent != NONE && self.out.syms[parent as usize].name == name);
        let overrides = named(fd).iter().any(|c| c.kind() == "virtual_specifier");
        let sym = &mut self.out.syms[s as usize];
        sym.param_names = params;
        sym.owner = if parent == NONE { owner } else { None };
        if is_static {
            sym.flags |= flags::STATIC;
        }
        if special || ctor || overrides {
            sym.flags |= flags::ENTRY;
        }
        if forwards && !special && !ctor && !overrides {
            sym.flags |= flags::PASSTHROUGH;
        }
    }

    fn c_forwards(&self, body: Node, params: &[String]) -> bool {
        let stmts: Vec<Node> =
            named(body).into_iter().filter(|s| s.kind() != "comment").collect();
        let [only] = stmts[..] else { return false };
        if !matches!(only.kind(), "return_statement" | "expression_statement") {
            return false;
        }
        let Some(call) = only.named_child(0).filter(|c| c.kind() == "call_expression") else {
            return false;
        };
        let Some(args) = field(call, "arguments") else { return false };
        let args: Vec<&str> = named(args).iter().map(|a| self.t(*a)).collect();
        is_forwarding(params, &args)
    }

    fn c_type(&mut self, n: Node, parent: u32, fallback: Option<&str>) -> Option<u32> {
        let body = field(n, "body")?;
        let (name, is_enum) = (
            field(n, "name").map(|x| self.c_split_name(x).1).or(fallback.map(str::to_string)),
            n.kind() == "enum_specifier",
        );
        let kind = if is_enum { SymKind::Enum } else { SymKind::Class };
        let s = self.sym(name.as_deref().unwrap_or("(이름 없음)"), kind, parent, n);
        let prev = std::mem::replace(&mut self.cur, s);
        if is_enum {
            let mut names = vec![];
            for e in named(body) {
                if let Some(x) = field(e, "name") {
                    names.push(self.t(x).to_string());
                }
                if let Some(v) = field(e, "value") {
                    self.c_expr(v, 0);
                }
            }
            self.out.syms[s as usize].aliases = names;
        } else {
            for c in named(n) {
                if c.kind() == "base_class_clause" {
                    for b in named(c) {
                        if b.kind().ends_with("identifier") || b.kind() == "template_type" {
                            if let Some(t) = base_type(self.t(b)) {
                                self.out.syms[s as usize].bases.push(t);
                            }
                        }
                    }
                }
            }
            self.c_items(body, s, false);
        }
        self.cur = prev;
        Some(s)
    }

    fn c_declaration(&mut self, n: Node, class: u32, hidden: bool) {
        let ty_node = field(n, "type");
        let mut ty = None;
        if let Some(t) = ty_node {
            if field(t, "body").is_some() {
                if let Some(s) = self.c_type(t, class, None) {
                    ty = Some(self.out.syms[s as usize].name.clone());
                }
            } else {
                ty = base_type(self.t(t));
            }
        }
        let is_static = hidden || self.c_is_static(n);
        let is_extern = named(n)
            .iter()
            .any(|c| c.kind() == "storage_class_specifier" && self.t(*c) == "extern");
        for d in fields(n, "declarator") {
            let func = self.c_fn_declarator(d);
            let Some(nm) = self.c_decl_name(func.unwrap_or(d)) else { continue };
            let (owner, name) = self.c_split_name(nm);
            if name.is_empty() || nm.kind() == "structured_binding_declarator" {
                continue;
            }
            let kind = match (func.is_some(), class != NONE) {
                (true, true) => SymKind::Method,
                (true, false) => SymKind::Function,
                (false, true) => SymKind::Field,
                (false, false) => SymKind::Variable,
            };
            let s = self.sym(&name, kind, class, n);
            let saved = std::mem::take(&mut self.locals);
            let params = func.map(|f| self.c_params(f)).unwrap_or_default();
            let virt = named(n).iter().any(|c| c.kind() == "virtual")
                || children(n).iter().any(|c| c.kind() == "virtual");
            let decl = self.t(n);
            let head = &decl[..decl.find('=').unwrap_or(decl.len())];
            let sync = ["thread_local", "__thread", "atomic", "_Atomic", "std::mutex", "std::once_flag"];
            let own = if sync.iter().any(|k| head.contains(k)) { flags::SYNC } else { 0 };
            let sym = &mut self.out.syms[s as usize];
            sym.param_names = params;
            sym.owner = owner;
            if func.is_some() || is_extern {
                sym.flags |= flags::DECL;
            } else {
                sym.flags |= own;
                sym.ty = ty.clone();
            }
            if virt {
                sym.flags |= flags::ENTRY;
            }
            if is_static && class == NONE {
                sym.flags |= flags::STATIC;
            }
            let prev = std::mem::replace(&mut self.cur, s);
            if let Some(t) = ty_node.filter(|t| field(*t, "body").is_none()) {
                self.c_expr(t, 0);
            }
            if let Some(p) = func.and_then(|f| field(f, "parameters")) {
                self.c_expr(p, 0);
            }
            if let Some(v) = field(d, "value").or_else(|| field(n, "default_value")) {
                self.c_expr(v, 0);
            }
            self.cur = prev;
            self.locals = saved;
        }
    }

    fn c_locals(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        if matches!(
            n.kind(),
            "declaration" | "parameter_declaration" | "optional_parameter_declaration"
                | "for_range_loop" | "condition_declaration"
        ) {
            let mut ty = field(n, "type").and_then(|t| base_type(self.t(t)));
            for d in fields(n, "declarator") {
                // `auto x = new Foo()` / `auto x = Foo(..)`
                if ty.as_deref() == Some("auto") {
                    ty = field(d, "value").and_then(|v| match v.kind() {
                        "new_expression" => field(v, "type").and_then(|t| base_type(self.t(t))),
                        "call_expression" => field(v, "function")
                            .and_then(|f| base_type(self.t(f)))
                            .filter(|t| t.starts_with(|c: char| c.is_uppercase())),
                        _ => None,
                    });
                }
                let Some(nm) = self.c_decl_name(d) else { continue };
                if nm.kind() == "structured_binding_declarator" {
                    for c in named(nm) {
                        self.locals.insert(self.t(c).to_string(), None);
                    }
                } else {
                    self.locals.insert(self.t(nm).to_string(), ty.clone());
                }
            }
        }
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            self.c_locals(ch, depth + 1);
        }
    }

    fn c_qualified(&mut self, n: Node, kind: EdgeKind, depth: u32) {
        self.c_scatter_signal(self.t(n), Self::line(n));
        let mut segs: Vec<String> = vec![];
        let mut cur = Some(n);
        while let Some(c) = cur {
            let part = |cx: &mut Self, p: Node| -> String {
                if let Some(a) = field(p, "arguments") {
                    cx.c_expr(a, depth + 1);
                }
                field(p, "name").map(|x| cx.t(x)).unwrap_or(cx.t(p)).to_string()
            };
            if c.kind() == "qualified_identifier" {
                if let Some(s) = field(c, "scope") {
                    let p = part(self, s);
                    segs.push(p);
                }
                cur = field(c, "name");
            } else {
                let p = part(self, c);
                segs.push(p);
                cur = None;
            }
        }
        if segs.first().is_some_and(|s| s == "std") {
            return;
        }
        let line = Self::line(n);
        if segs.len() == 1 {
            self.push_ref(Target::Name(segs.remove(0)), kind, line);
        } else {
            self.push_ref(Target::Path(segs), kind, line);
        }
    }

    fn c_expr(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let line = Self::line(n);
        match n.kind() {
            "comment" | "namespace_identifier" | "primitive_type" => {}
            "preproc_include" => self.c_include(n),
            "identifier" | "type_identifier" => self.name_ref(self.t(n), EdgeKind::Use, line),
            "qualified_identifier" => self.c_qualified(n, EdgeKind::Use, depth),
            "field_expression" => self.c_field(n, false, depth),
            "call_expression" => {
                if let Some(f) = field(n, "function") {
                    self.c_call_signal(f, n);
                    match f.kind() {
                        "identifier" => self.name_ref(self.t(f), EdgeKind::Call, line),
                        "qualified_identifier" => self.c_qualified(f, EdgeKind::Call, depth),
                        "field_expression" => self.c_field(f, true, depth),
                        _ => self.c_expr(f, depth + 1),
                    }
                }
                if let Some(a) = field(n, "arguments") {
                    self.c_expr(a, depth + 1);
                }
            }
            "field_initializer" => {
                for c in named(n) {
                    if c.kind() == "field_identifier" {
                        self.push_ref(
                            Target::Member(Recv::SelfTy, self.t(c).into()),
                            EdgeKind::Use,
                            line,
                        );
                    } else {
                        self.c_expr(c, depth + 1);
                    }
                }
            }
            "string_literal" | "raw_string_literal" => {
                for c in named(n) {
                    if c.kind().ends_with("string_content") {
                        self.string(self.t(c), line);
                    }
                }
            }
            _ => {
                match n.kind() {
                    "assignment_expression" => {
                        if let Some(l) = field(n, "left") {
                            self.write_signal(l);
                        }
                    }
                    "update_expression" => {
                        if let Some(l) = field(n, "argument") {
                            self.write_signal(l);
                        }
                    }
                    "new_expression" => self.signal(Sig::Alloc, "new", line),
                    "delete_expression" => self.signal(Sig::Free, "delete", line),
                    "declaration" => self.c_decl_signal(n),
                    "subscript_expression" => self.index_signal(n, false),
                    "catch_clause" => {
                        let empty = field(n, "body").is_some_and(|b| b.named_child_count() == 0);
                        if empty && field(n, "parameters").is_some_and(|p| self.t(p) == "(...)") {
                            self.signal(Sig::Swallow, "catch (...)", line);
                        }
                    }
                    "preproc_call" if self.t(n).contains("omp critical") || self.t(n).contains("omp atomic") => {
                        self.signal(Sig::Lock, "omp", line)
                    }
                    _ => {}
                }
                let var = self.push_loop_var(n);
                let mut c = n.walk();
                for ch in n.named_children(&mut c) {
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.c_expr(ch, depth + 1);
                    self.loops = self.loops.saturating_sub(body);
                }
                if var {
                    self.loop_vars.pop();
                }
            }
        }
    }

    fn c_field(&mut self, n: Node, call: bool, depth: u32) {
        let line = Self::line(n);
        let mut segs: Vec<&str> = vec![];
        let mut cur = n;
        while cur.kind() == "field_expression" {
            if let Some(a) = field(cur, "field") {
                segs.push(self.t(a));
            }
            match field(cur, "argument") {
                Some(o) => cur = o,
                None => return,
            }
        }
        if matches!(cur.kind(), "identifier" | "this") {
            segs.push(self.t(cur));
            segs.reverse();
            self.chain_ref(&segs, cur.kind() == "this", call, line);
            return;
        }
        let kind = if call { EdgeKind::Call } else { EdgeKind::Use };
        self.push_ref(Target::Member(Recv::Unknown, segs[0].to_string()), kind, line);
        self.c_expr(cur, depth + 1);
    }
}
