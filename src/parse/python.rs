use super::*;
use crate::model::flags;

impl<'a> Cx<'a> {
    pub fn py_file(&mut self, root: Node, name: &str) {
        self.in_test = name.starts_with("test_") || name.ends_with("_test.py");
        self.out.entry = self.in_test
            || matches!(name, "__init__.py" | "__main__.py" | "setup.py" | "conftest.py");
        // 함수보다 늦게 나오는 import 도 있으므로 먼저 본문 전체에서 찾는다.
        self.torch = self.src.contains("import torch") || self.src.contains("from torch");
        self.py_block(root, NONE);
    }

    /// 모듈이나 클래스 바로 아래의 문장들
    fn py_block(&mut self, n: Node, class: u32) {
        for ch in named(n) {
            self.py_stmt(ch, class, false);
        }
    }

    fn py_stmt(&mut self, n: Node, class: u32, decorated: bool) {
        match n.kind() {
            "comment" => {}
            "function_definition" => self.py_function(n, class, decorated),
            "class_definition" => self.py_class(n, class, decorated),
            "decorated_definition" => {
                let before = self.out.syms.len();
                if let Some(d) = field(n, "definition") {
                    self.py_stmt(d, class, true);
                }
                let prev = self.cur;
                if before < self.out.syms.len() {
                    self.cur = before as u32;
                }
                for d in named(n) {
                    if d.kind() == "decorator" {
                        self.decorator = true;
                        self.py_expr(d, 0);
                        self.decorator = false;
                    }
                }
                self.cur = prev;
            }
            "if_statement" | "try_statement" | "with_statement" | "else_clause"
            | "elif_clause" | "except_clause" | "finally_clause" | "block" | "for_statement"
            | "while_statement" => {
                if n.kind() == "if_statement" {
                    if let Some(c) = field(n, "condition") {
                        let c = self.t(c);
                        if c.contains("__name__") && c.contains("__main__") {
                            self.out.entry = true;
                        }
                    }
                }
                if n.kind() == "except_clause" {
                    self.py_except_signal(n);
                }
                let var = self.push_loop_var(n);
                for ch in named(n) {
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.py_stmt(ch, class, false);
                    self.loops = self.loops.saturating_sub(body);
                }
                if var {
                    self.loop_vars.pop();
                }
            }
            "expression_statement" => {
                for ch in named(n) {
                    let prev = self.cur;
                    if ch.kind() == "assignment" {
                        // 오른쪽에서 쓰는 이름은 이 변수의 참조로 본다.
                        if let Some(s) = self.py_global_assign(ch, class) {
                            self.cur = s;
                        }
                    }
                    self.py_expr(ch, 0);
                    self.cur = prev;
                }
            }
            _ => self.py_expr(n, 0),
        }
    }

    fn py_global_assign(&mut self, n: Node, class: u32) -> Option<u32> {
        let left = field(n, "left")?;
        let mut first = None;
        let targets = match left.kind() {
            "identifier" => vec![left],
            "pattern_list" | "tuple_pattern" => {
                named(left).into_iter().filter(|c| c.kind() == "identifier").collect()
            }
            _ => vec![],
        };
        let ty = if targets.len() == 1 { self.py_value_type(n) } else { None };
        for t in targets {
            let name = self.t(t);
            if name == "_" || (name.starts_with("__") && name.ends_with("__")) {
                continue;
            }
            if let Some(d) = self.find(class, name) {
                first = first.or(Some(d));
                continue;
            }
            let kind = if class == NONE { SymKind::Variable } else { SymKind::Field };
            let s = self.sym(name, kind, class, n);
            self.out.syms[s as usize].ty = ty.clone();
            first = first.or(Some(s));
        }
        // `a = b = 1`
        if let Some(r) = field(n, "right") {
            if r.kind() == "assignment" {
                self.py_global_assign(r, class);
            }
        }
        first
    }

    /// `x: Foo = ...` 또는 `x = Foo(...)` 에서 타입 이름
    fn py_value_type(&self, assign: Node) -> Option<String> {
        if let Some(t) = field(assign, "type") {
            return base_type(self.t(t));
        }
        let r = field(assign, "right")?;
        self.py_ctor_type(r)
    }

    fn py_ctor_type(&self, r: Node) -> Option<String> {
        if r.kind() != "call" {
            return None;
        }
        let f = field(r, "function")?;
        if !matches!(f.kind(), "identifier" | "attribute") {
            return None;
        }
        let name = self.t(f);
        let last = name.rsplit('.').next()?;
        last.starts_with(|c: char| c.is_uppercase()).then(|| base_type(name)).flatten()
    }

    fn py_class(&mut self, n: Node, parent: u32, decorated: bool) {
        let Some(name) = field(n, "name") else { return };
        let s = self.sym(self.t(name), SymKind::Class, parent, n);
        if decorated {
            self.out.syms[s as usize].flags |= flags::ENTRY;
        }
        let prev = std::mem::replace(&mut self.cur, s);
        if let Some(sup) = field(n, "superclasses") {
            for b in named(sup) {
                if matches!(b.kind(), "identifier" | "attribute" | "subscript") {
                    if let Some(t) = base_type(self.t(b)) {
                        self.out.syms[s as usize].bases.push(t);
                    }
                } else if b.kind() == "keyword_argument" {
                    self.py_expr(b, 0);
                }
            }
        }
        if let Some(body) = field(n, "body") {
            self.py_block(body, s);
        }
        self.cur = prev;
    }

    fn py_params(&mut self, params: Node, out: &mut Vec<String>) {
        for p in named(params) {
            let (name, ty) = match p.kind() {
                "identifier" => (Some(p), None),
                "default_parameter" => (field(p, "name"), None),
                "typed_default_parameter" => (field(p, "name"), field(p, "type")),
                "typed_parameter" => (p.named_child(0), field(p, "type")),
                "list_splat_pattern" | "dictionary_splat_pattern" => (p.named_child(0), None),
                _ => (None, None),
            };
            let Some(mut name) = name else { continue };
            if name.kind() != "identifier" {
                name = name.named_child(0).unwrap_or(name);
            }
            let name = self.t(name).to_string();
            let ty = ty.and_then(|t| base_type(self.t(t)));
            self.locals.insert(name.clone(), ty);
            out.push(name);
        }
    }

    fn py_function(&mut self, n: Node, class: u32, decorated: bool) {
        let Some(name) = field(n, "name") else { return };
        let name = self.t(name);
        let kind = if class == NONE { SymKind::Function } else { SymKind::Method };
        let s = self.sym(name, kind, class, n);
        let prev = std::mem::replace(&mut self.cur, s);
        let saved = std::mem::take(&mut self.locals);
        let mut params = vec![];
        if let Some(p) = field(n, "parameters") {
            self.py_params(p, &mut params);
        }
        if class != NONE && params.first().is_some_and(|p| p == "self" || p == "cls") {
            params.remove(0);
        }
        if let Some(body) = field(n, "body") {
            self.py_locals(body, 0);
            if class != NONE {
                self.py_self_fields(body, class, 0);
            }
            self.body_metrics(s, body);
            if self.py_forwards(body, &params) {
                self.out.syms[s as usize].flags |= flags::PASSTHROUGH;
            }
            self.py_expr(body, 0);
        }
        if let Some(p) = field(n, "parameters") {
            self.py_expr(p, 0);
        }
        if let Some(r) = field(n, "return_type") {
            self.py_expr(r, 0);
        }
        let sym = &mut self.out.syms[s as usize];
        sym.param_names = params;
        let dunder = name.starts_with("__") && name.ends_with("__");
        if decorated || dunder || name == "main" || name.starts_with("test_") {
            sym.flags |= flags::ENTRY;
        }
        self.locals = saved;
        self.cur = prev;
    }

    fn py_forwards(&self, body: Node, params: &[String]) -> bool {
        let stmts: Vec<Node> = named(body)
            .into_iter()
            .filter(|s| {
                s.kind() != "comment"
                    && !(s.kind() == "expression_statement"
                        && s.named_child(0).is_some_and(|c| c.kind() == "string"))
            })
            .collect();
        let [only] = stmts[..] else { return false };
        if !matches!(only.kind(), "return_statement" | "expression_statement") {
            return false;
        }
        let Some(call) = only.named_child(0).filter(|c| c.kind() == "call") else {
            return false;
        };
        let (Some(f), Some(args)) = (field(call, "function"), field(call, "arguments")) else {
            return false;
        };
        if self.t(f).starts_with("super()") {
            return false;
        }
        let args: Vec<&str> = named(args)
            .iter()
            .map(|a| match (a.kind(), field(*a, "name"), field(*a, "value")) {
                ("keyword_argument", Some(k), Some(v)) if self.t(k) == self.t(v) => self.t(v),
                _ => self.t(*a),
            })
            .collect();
        is_forwarding(params, &args)
    }

    fn py_bind(&mut self, n: Node, ty: Option<String>) {
        match n.kind() {
            "identifier" => {
                let e = self.locals.entry(self.t(n).to_string()).or_insert(None);
                if ty.is_some() {
                    *e = ty;
                }
            }
            "attribute" | "subscript" => {}
            _ => {
                for c in named(n) {
                    self.py_bind(c, None);
                }
            }
        }
    }

    fn py_locals(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match n.kind() {
            "assignment" => {
                let ty = self.py_value_type(n);
                if let Some(l) = field(n, "left") {
                    self.py_bind(l, ty);
                }
            }
            "for_statement" | "for_in_clause" => {
                if let Some(l) = field(n, "left") {
                    self.py_bind(l, None);
                }
            }
            "named_expression" => {
                if let Some(l) = field(n, "name") {
                    self.py_bind(l, None);
                }
            }
            "as_pattern" => {
                let ty = n.named_child(0).and_then(|v| self.py_ctor_type(v));
                if let Some(a) = field(n, "alias") {
                    if let Some(id) = a.named_child(0).filter(|c| c.kind() == "identifier") {
                        self.py_bind(id, ty);
                    } else {
                        self.py_bind(a, None);
                    }
                }
            }
            "lambda" => {
                if let Some(p) = field(n, "parameters") {
                    self.py_params(p, &mut vec![]);
                }
            }
            "function_definition" | "class_definition" => {
                if let Some(l) = field(n, "name") {
                    self.py_bind(l, None);
                }
                if let Some(p) = field(n, "parameters") {
                    self.py_params(p, &mut vec![]);
                }
            }
            _ => {}
        }
        for c in named(n) {
            self.py_locals(c, depth + 1);
        }
        if n.kind() == "global_statement" {
            for c in named(n) {
                let name = self.t(c).to_string();
                self.locals.remove(&name);
            }
        }
    }

    fn py_self_fields(&mut self, n: Node, class: u32, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        if n.kind() == "assignment" {
            if let Some(l) = field(n, "left") {
                let targets = if l.kind() == "attribute" { vec![l] } else { named(l) };
                for l in targets.into_iter().filter(|t| t.kind() == "attribute") {
                    let (Some(o), Some(a)) = (field(l, "object"), field(l, "attribute")) else {
                        continue;
                    };
                    if self.t(o) != "self" {
                        continue;
                    }
                    let name = self.t(a);
                    let mut ty = self.py_value_type(n);
                    // `self.x = x` 이면 인자의 타입 표기를 따른다.
                    if ty.is_none() {
                        if let Some(r) = field(n, "right").filter(|r| r.kind() == "identifier") {
                            ty = self.locals.get(self.t(r)).cloned().flatten();
                        }
                    }
                    let i = match self.find(class, name) {
                        Some(i) => i as usize,
                        None => self.sym(name, SymKind::Field, class, l) as usize,
                    };
                    if self.out.syms[i].ty.is_none() && self.out.syms[i].kind == SymKind::Field {
                        self.out.syms[i].ty = ty;
                    }
                }
            }
        }
        for c in named(n) {
            self.py_self_fields(c, class, depth + 1);
        }
    }

    fn py_import(&mut self, n: Node) {
        let line = Self::line(n);
        let module = self.module;
        let dotted = |cx: &Self, d: Node| -> Vec<String> {
            named(d).iter().map(|i| cx.t(*i).to_string()).collect()
        };
        let mk = |kind, path, item, alias, glob, level| RawImport {
            kind,
            path,
            item,
            alias,
            glob,
            level,
            module,
            line,
        };
        if n.kind() == "import_statement" {
            for m in fields(n, "name") {
                let (path, alias) = if m.kind() == "aliased_import" {
                    let Some(d) = field(m, "name") else { continue };
                    (dotted(self, d), field(m, "alias").map(|a| self.t(a).to_string()))
                } else {
                    (dotted(self, m), None)
                };
                self.out.imports.push(mk(ImportKind::PyImport, path, None, alias, false, 0));
            }
            return;
        }
        let Some(m) = field(n, "module_name") else { return };
        let (path, level) = if m.kind() == "relative_import" {
            let mut path = vec![];
            let mut level = 0;
            for c in named(m) {
                match c.kind() {
                    "import_prefix" => level = self.t(c).matches('.').count() as u8,
                    "dotted_name" => path = dotted(self, c),
                    _ => {}
                }
            }
            (path, level)
        } else {
            (dotted(self, m), 0)
        };
        let names = fields(n, "name");
        if names.is_empty() {
            self.out.imports.push(mk(ImportKind::PyFrom, path, None, None, true, level));
            return;
        }
        for m in names {
            let (item, alias) = if m.kind() == "aliased_import" {
                let Some(d) = field(m, "name") else { continue };
                (self.t(d).to_string(), field(m, "alias").map(|a| self.t(a).to_string()))
            } else {
                (self.t(m).to_string(), None)
            };
            self.out.imports.push(mk(
                ImportKind::PyFrom,
                path.clone(),
                Some(item),
                alias,
                false,
                level,
            ));
        }
    }

    fn py_expr(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match n.kind() {
            "comment" | "global_statement" | "nonlocal_statement" => {}
            "import_statement" | "import_from_statement" => self.py_import(n),
            "identifier" => self.name_ref(self.t(n), EdgeKind::Use, Self::line(n)),
            "attribute" => self.py_attr(n, false, depth),
            "call" => {
                if let Some(f) = field(n, "function") {
                    self.py_call_signal(f, n);
                    match f.kind() {
                        "identifier" => self.name_ref(self.t(f), EdgeKind::Call, Self::line(f)),
                        "attribute" => self.py_attr(f, true, depth),
                        _ => self.py_expr(f, depth + 1),
                    }
                }
                if let Some(a) = field(n, "arguments") {
                    self.py_expr(a, depth + 1);
                }
            }
            "keyword_argument" => {
                if let Some(v) = field(n, "value") {
                    self.py_expr(v, depth + 1);
                }
            }
            "string" => {
                let parts = named(n);
                let plain = !parts.iter().any(|p| p.kind() == "interpolation");
                for p in parts {
                    if p.kind() == "string_content" && plain {
                        self.string(self.t(p), Self::line(p));
                    } else if p.kind() == "interpolation" {
                        self.py_expr(p, depth + 1);
                    }
                }
            }
            "type" => {
                // 따옴표로 감싼 앞방향 참조 `x: "Foo"`
                if let Some(s) = n.named_child(0).filter(|c| c.kind() == "string") {
                    if let Some(t) = base_type(self.t(s)) {
                        if !t.contains("::") {
                            self.name_ref(&t, EdgeKind::Use, Self::line(n));
                        }
                    }
                    return;
                }
                for c in named(n) {
                    self.py_expr(c, depth + 1);
                }
            }
            _ => {
                match n.kind() {
                    "assignment" | "augmented_assignment" => {
                        if let Some(l) = field(n, "left") {
                            self.write_signal(l);
                        }
                    }
                    "except_clause" => self.py_except_signal(n),
                    "with_statement" => {
                        let head = named(n).first().map(|c| self.t(*c)).unwrap_or("");
                        if head.to_lowercase().contains("lock") {
                            self.signal(Sig::Lock, "with", Self::line(n));
                        }
                    }
                    "subscript" => self.index_signal(n, true),
                    _ => {}
                }
                let var = self.push_loop_var(n);
                let mut c = n.walk();
                for ch in n.named_children(&mut c) {
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.py_expr(ch, depth + 1);
                    self.loops = self.loops.saturating_sub(body);
                }
                if var {
                    self.loop_vars.pop();
                }
            }
        }
    }

    fn py_attr(&mut self, n: Node, call: bool, depth: u32) {
        let line = Self::line(n);
        let mut segs: Vec<&str> = vec![];
        let mut cur = n;
        while cur.kind() == "attribute" {
            if let Some(a) = field(cur, "attribute") {
                segs.push(self.t(a));
            }
            match field(cur, "object") {
                Some(o) => cur = o,
                None => return,
            }
        }
        if cur.kind() == "identifier" {
            let root = self.t(cur);
            if root == "request" && segs.iter().any(|s| matches!(*s, "args" | "form" | "json" | "files" | "data" | "values")) {
                self.signal(Sig::Input, "웹 요청", line);
            }
            segs.push(root);
            segs.reverse();
            self.chain_ref(&segs, root == "self" || root == "cls", call, line);
            return;
        }
        let kind = if call { EdgeKind::Call } else { EdgeKind::Use };
        let recv = if cur.kind() == "call" && self.t(cur) == "super()" {
            Recv::SelfTy
        } else {
            match self.py_ctor_type(cur) {
                Some(t) if segs.len() == 1 => Recv::Type(t),
                _ => Recv::Unknown,
            }
        };
        self.push_ref(Target::Member(recv, segs[0].to_string()), kind, line);
        self.py_expr(cur, depth + 1);
    }
}
