use super::*;
use crate::model::flags;

impl<'a> Cx<'a> {
    pub fn rs_file(&mut self, root: Node) {
        self.rs_items(root);
    }

    fn rs_items(&mut self, n: Node) {
        let mut attrs: Vec<&str> = vec![];
        for ch in named(n) {
            match ch.kind() {
                "attribute_item" => attrs.push(self.t(ch)),
                "line_comment" | "block_comment" => {}
                _ => {
                    self.rs_item(ch, &attrs);
                    attrs.clear();
                }
            }
        }
    }

    fn rs_flags(&self, n: Node, attrs: &[&str]) -> u16 {
        let mut f = 0;
        if named(n).iter().any(|c| c.kind() == "visibility_modifier") {
            f |= flags::PUB;
        }
        for a in attrs {
            if a.contains("test") {
                f |= flags::TEST | flags::ENTRY;
            }
            if a.contains("no_mangle") || a.contains("export") || a.contains("macro") {
                f |= flags::ENTRY;
            }
        }
        f
    }

    fn rs_sym(&mut self, n: Node, kind: SymKind, parent: u32, attrs: &[&str]) -> Option<u32> {
        let name = self.t(field(n, "name")?);
        let f = self.rs_flags(n, attrs);
        let s = self.sym(name, kind, parent, n);
        self.out.syms[s as usize].flags |= f;
        Some(s)
    }

    /// 심볼 s 의 이름으로 노드 안의 참조를 모은다.
    fn rs_refs_of(&mut self, s: u32, n: Option<Node>) {
        if let Some(n) = n {
            let prev = std::mem::replace(&mut self.cur, s);
            self.rs_expr(n, 0);
            self.cur = prev;
        }
    }

    fn rs_item(&mut self, n: Node, attrs: &[&str]) {
        match n.kind() {
            "function_item" => self.rs_function(n, NONE, None, attrs, false),
            "struct_item" | "union_item" => {
                let Some(s) = self.rs_sym(n, SymKind::Class, NONE, attrs) else { return };
                let Some(body) = field(n, "body") else { return };
                for fd in named(body) {
                    if fd.kind() == "field_declaration" {
                        let Some(f) = self.rs_sym(fd, SymKind::Field, s, &[]) else { continue };
                        let ty = field(fd, "type");
                        self.out.syms[f as usize].ty = ty.and_then(|t| base_type(self.t(t)));
                        let raw = ["*mut", "*const", "NonNull", "MaybeUninit", "usize", "UnsafeCell"];
                        if ty.is_some_and(|t| raw.iter().any(|k| self.t(t).contains(k))) {
                            self.out.syms[f as usize].flags |= flags::RAW;
                        }
                        self.rs_refs_of(s, ty);
                    } else if fd.kind() != "attribute_item" {
                        self.rs_refs_of(s, Some(fd));
                    }
                }
            }
            "enum_item" => {
                let Some(s) = self.rs_sym(n, SymKind::Enum, NONE, attrs) else { return };
                for v in field(n, "body").map(named).unwrap_or_default() {
                    self.rs_refs_of(s, field(v, "body"));
                }
            }
            "trait_item" => {
                let Some(s) = self.rs_sym(n, SymKind::Trait, NONE, attrs) else { return };
                if let Some(b) = field(n, "bounds") {
                    for c in named(b) {
                        if let Some(t) = base_type(self.t(c)) {
                            self.out.syms[s as usize].bases.push(t);
                        }
                    }
                }
                if let Some(body) = field(n, "body") {
                    self.rs_assoc(body, s, None, true);
                }
            }
            "impl_item" => {
                let Some(ty) = field(n, "type").and_then(|t| base_type(self.t(t))) else {
                    return;
                };
                let module = self.module;
                let local = self
                    .types_named(&ty)
                    .iter()
                    .map(|&i| i as usize)
                    .find(|&i| self.out.syms[i].parent == NONE && self.out.syms[i].module == module);
                let tr = field(n, "trait").and_then(|t| base_type(self.t(t)));
                let parent = local.map(|i| i as u32).unwrap_or(NONE);
                if let (Some(tr), Some(i)) = (&tr, local) {
                    self.out.syms[i].bases.push(tr.clone());
                }
                if let Some(body) = field(n, "body") {
                    let owner = if local.is_none() { Some(ty) } else { None };
                    self.rs_assoc(body, parent, owner, tr.is_some());
                }
                if local.is_none() {
                    if let Some(t) = field(n, "trait") {
                        self.rs_expr(t, 0);
                    }
                }
            }
            "const_item" | "static_item" => {
                let Some(s) = self.rs_sym(n, SymKind::Variable, NONE, attrs) else { return };
                self.out.syms[s as usize].ty =
                    field(n, "type").and_then(|t| base_type(self.t(t)));
                // `static mut` 가 아니면 컴파일러가 동시 접근을 막아 준다.
                if !self.t(n).contains("static mut ") {
                    self.out.syms[s as usize].flags |= flags::SYNC;
                }
                self.rs_refs_of(s, field(n, "type"));
                self.rs_refs_of(s, field(n, "value"));
            }
            "type_item" => {
                let Some(s) = self.rs_sym(n, SymKind::Alias, NONE, attrs) else { return };
                let ty = field(n, "type");
                self.out.syms[s as usize].ty = ty.and_then(|t| base_type(self.t(t)));
                self.rs_refs_of(s, ty);
            }
            "macro_definition" => {
                let Some(s) = self.rs_sym(n, SymKind::Macro, NONE, attrs) else { return };
                let prev = std::mem::replace(&mut self.cur, s);
                for r in named(n) {
                    if let Some(r) = field(r, "right") {
                        self.rs_tokens(r, 0);
                    }
                }
                self.cur = prev;
            }
            "mod_item" => {
                let Some(name) = field(n, "name") else { return };
                let name = self.t(name).to_string();
                let is_test = attrs.iter().any(|a| a.contains("test"));
                if let Some(body) = field(n, "body") {
                    let mut path = self.out.modules[self.module as usize].clone();
                    path.push(name);
                    self.out.modules.push(path);
                    let prev = self.module;
                    let prev_test = self.in_test;
                    self.module = self.out.modules.len() as u16 - 1;
                    self.in_test |= is_test;
                    self.rs_items(body);
                    self.module = prev;
                    self.in_test = prev_test;
                } else {
                    // `#[path = "x.rs"]`
                    let over = attrs.iter().find_map(|a| {
                        let a = a.strip_prefix("#[path")?;
                        a.split('"').nth(1).map(str::to_string)
                    });
                    self.out.imports.push(RawImport {
                        kind: ImportKind::RustMod,
                        path: vec![name],
                        item: over,
                        alias: None,
                        glob: false,
                        level: 0,
                        module: self.module,
                        line: Self::line(n),
                    });
                }
            }
            "foreign_mod_item" => {
                for d in field(n, "body").map(named).unwrap_or_default() {
                    if d.kind() == "function_signature_item" {
                        if let Some(s) = self.rs_sym(d, SymKind::Function, NONE, &[]) {
                            self.out.syms[s as usize].flags |= flags::DECL;
                        }
                    }
                }
            }
            _ => self.rs_expr(n, 0),
        }
    }

    fn rs_assoc(&mut self, body: Node, parent: u32, owner: Option<String>, is_trait: bool) {
        let mut attrs: Vec<&str> = vec![];
        for ch in named(body) {
            match ch.kind() {
                "attribute_item" => {
                    attrs.push(self.t(ch));
                    continue;
                }
                "function_item" => {
                    self.rs_function(ch, parent, owner.clone(), &attrs, is_trait);
                }
                "function_signature_item" => {
                    if let Some(s) = self.rs_sym(ch, SymKind::Method, parent, &attrs) {
                        self.out.syms[s as usize].flags |= flags::ENTRY;
                        self.rs_refs_of(s, field(ch, "parameters"));
                        self.rs_refs_of(s, field(ch, "return_type"));
                    }
                }
                "const_item" => {
                    if let Some(s) = self.rs_sym(ch, SymKind::Field, parent, &attrs) {
                        self.out.syms[s as usize].owner = owner.clone();
                        self.rs_refs_of(s, field(ch, "value"));
                    }
                }
                "line_comment" | "block_comment" => continue,
                _ => self.rs_refs_of(parent, Some(ch)),
            }
            attrs.clear();
        }
    }

    fn rs_function(
        &mut self,
        n: Node,
        parent: u32,
        owner: Option<String>,
        attrs: &[&str],
        is_trait: bool,
    ) {
        let kind = if parent != NONE || owner.is_some() {
            SymKind::Method
        } else {
            SymKind::Function
        };
        let Some(s) = self.rs_sym(n, kind, parent, attrs) else { return };
        let prev = std::mem::replace(&mut self.cur, s);
        let saved = std::mem::take(&mut self.locals);
        let mut params = vec![];
        if let Some(ps) = field(n, "parameters") {
            for p in named(ps).into_iter().filter(|p| p.kind() == "parameter") {
                let ty = field(p, "type").and_then(|t| base_type(self.t(t)));
                if let Some(pat) = field(p, "pattern") {
                    self.rs_bind(pat, ty);
                    params.push(self.t(pat).trim_start_matches("mut ").to_string());
                }
            }
            self.rs_expr(ps, 0);
        }
        if let Some(r) = field(n, "return_type") {
            self.rs_expr(r, 0);
        }
        // `unsafe fn`
        if named(n).iter().any(|c| c.kind() == "function_modifiers" && self.t(*c).contains("unsafe")) {
            self.signal(Sig::Unsafe, "unsafe fn", Self::line(n));
        }
        let mut forwards = false;
        if let Some(body) = field(n, "body") {
            self.rs_locals(body, 0);
            self.body_metrics(s, body);
            forwards = self.rs_forwards(body, &params);
            self.rs_expr(body, 0);
        }
        let sym = &mut self.out.syms[s as usize];
        if sym.name == "main" || is_trait {
            sym.flags |= flags::ENTRY;
        }
        if sym.name == "main" && parent == NONE {
            self.out.entry = true;
        }
        if forwards && !is_trait {
            sym.flags |= flags::PASSTHROUGH;
        }
        sym.param_names = params;
        sym.owner = owner;
        self.locals = saved;
        self.cur = prev;
    }

    fn rs_forwards(&self, body: Node, params: &[String]) -> bool {
        let stmts = named(body);
        let [only] = stmts[..] else { return false };
        let call = if only.kind() == "expression_statement" {
            only.named_child(0)
        } else {
            Some(only)
        };
        let Some(call) = call.filter(|c| c.kind() == "call_expression") else { return false };
        let (Some(f), Some(args)) = (field(call, "function"), field(call, "arguments")) else {
            return false;
        };
        let callee = self.t(f).rsplit([':', '.']).next().unwrap_or("");
        if !callee.starts_with(|c: char| c.is_lowercase()) {
            return false;
        }
        let args: Vec<&str> = named(args).iter().map(|a| self.t(*a)).collect();
        is_forwarding(params, &args)
    }

    fn rs_bind(&mut self, n: Node, ty: Option<String>) {
        match n.kind() {
            "identifier" | "shorthand_field_identifier" => {
                let name = self.t(n);
                if name.starts_with(|c: char| c.is_lowercase() || c == '_') {
                    self.locals.insert(name.to_string(), ty);
                }
            }
            "scoped_identifier" | "scoped_type_identifier" => {}
            _ => {
                let skip = field(n, "type").map(|t| t.id());
                let cond = field(n, "condition").map(|t| t.id());
                let single = n.kind() == "mut_pattern" || n.kind() == "ref_pattern";
                for c in named(n) {
                    if Some(c.id()) != skip && Some(c.id()) != cond {
                        self.rs_bind(c, if single { ty.clone() } else { None });
                    }
                }
            }
        }
    }

    /// `Foo::new(..)`, `Foo { .. }` 처럼 타입이 드러나는 값
    fn rs_value_type(&self, v: Node) -> Option<String> {
        match v.kind() {
            "struct_expression" => field(v, "name").and_then(|t| base_type(self.t(t))),
            "call_expression" => {
                let f = field(v, "function").filter(|f| f.kind() == "scoped_identifier")?;
                let p = field(f, "path")?;
                let ty = base_type(self.t(p))?;
                let last = ty.rsplit("::").next()?;
                last.starts_with(|c: char| c.is_uppercase()).then_some(ty)
            }
            "try_expression" | "reference_expression" | "await_expression" => {
                v.named_child(v.named_child_count().checked_sub(1)? as u32)
                    .and_then(|c| self.rs_value_type(c))
            }
            _ => None,
        }
    }

    fn rs_locals(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match n.kind() {
            "let_declaration" => {
                let ty = field(n, "type")
                    .and_then(|t| base_type(self.t(t)))
                    .or_else(|| field(n, "value").and_then(|v| self.rs_value_type(v)));
                if let Some(p) = field(n, "pattern") {
                    self.rs_bind(p, ty);
                }
            }
            "for_expression" | "let_condition" | "parameter" => {
                if let Some(p) = field(n, "pattern") {
                    self.rs_bind(p, None);
                }
            }
            "closure_parameters" => {
                for c in named(n) {
                    if c.kind() != "parameter" {
                        self.rs_bind(c, None);
                    }
                }
            }
            "match_pattern" => self.rs_bind(n, None),
            "function_item" | "const_item" => {
                if let Some(p) = field(n, "name") {
                    self.locals.insert(self.t(p).to_string(), None);
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            self.rs_locals(ch, depth + 1);
        }
    }

    fn rs_use(&mut self, n: Node, prefix: &[String], line: u32) {
        let push = |cx: &mut Self, path: Vec<String>, alias: Option<String>, glob: bool| {
            cx.out.imports.push(RawImport {
                kind: ImportKind::RustUse,
                path,
                item: None,
                alias,
                glob,
                level: 0,
                module: cx.module,
                line,
            });
        };
        let join = |cx: &Self, n: Node| -> Vec<String> {
            let mut p = prefix.to_vec();
            p.extend(cx.t(n).split("::").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
            p
        };
        match n.kind() {
            "scoped_use_list" => {
                let p = match field(n, "path") {
                    Some(p) => join(self, p),
                    None => prefix.to_vec(),
                };
                if let Some(l) = field(n, "list") {
                    for c in named(l) {
                        self.rs_use(c, &p, line);
                    }
                }
            }
            "use_list" => {
                for c in named(n) {
                    self.rs_use(c, prefix, line);
                }
            }
            "use_as_clause" => {
                let Some(p) = field(n, "path") else { return };
                let mut path = join(self, p);
                if path.len() > 1 && path.last().is_some_and(|l| l == "self") {
                    path.pop();
                }
                let alias = field(n, "alias").map(|a| self.t(a).to_string());
                push(self, path, alias, false);
            }
            "use_wildcard" => {
                let p = match n.named_child(0) {
                    Some(c) => join(self, c),
                    None => prefix.to_vec(),
                };
                push(self, p, None, true);
            }
            "self" if !prefix.is_empty() => push(self, prefix.to_vec(), None, false),
            "identifier" | "scoped_identifier" | "crate" | "self" | "super" => {
                let p = join(self, n);
                push(self, p, None, false);
            }
            _ => {}
        }
    }

    fn rs_scoped(&mut self, n: Node, call: bool, depth: u32) {
        let kind = if call { EdgeKind::Call } else { EdgeKind::Use };
        let mut segs: Vec<&str> = vec![];
        let mut cur = Some(n);
        while let Some(c) = cur {
            match c.kind() {
                "scoped_identifier" | "scoped_type_identifier" => {
                    if let Some(nm) = field(c, "name") {
                        segs.push(self.t(nm));
                    }
                    cur = field(c, "path");
                }
                "generic_type" | "generic_type_with_turbofish" => {
                    if let Some(a) = field(c, "type_arguments") {
                        self.rs_expr(a, depth + 1);
                    }
                    cur = field(c, "type");
                }
                "identifier" | "type_identifier" | "crate" | "self" | "super" | "metavariable" => {
                    segs.push(self.t(c));
                    cur = None;
                }
                _ => {
                    self.rs_expr(c, depth + 1);
                    return;
                }
            }
        }
        segs.reverse();
        self.rs_path(&segs, kind, Self::line(n));
    }

    fn rs_path(&mut self, segs: &[&str], kind: EdgeKind, line: u32) {
        match segs {
            [] => {}
            ["Self"] => {}
            ["Self", m, ..] => {
                self.push_ref(Target::Member(Recv::SelfTy, m.to_string()), kind, line)
            }
            [one] => self.name_ref(one, kind, line),
            _ => self.push_ref(
                Target::Path(segs.iter().map(|s| s.to_string()).collect()),
                kind,
                line,
            ),
        }
    }

    fn rs_expr(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let line = Self::line(n);
        match n.kind() {
            "line_comment" | "block_comment" | "attribute_item" | "lifetime" | "label"
            | "visibility_modifier" | "self_parameter" => {}
            "use_declaration" => {
                if let Some(a) = field(n, "argument") {
                    self.rs_use(a, &[], line);
                }
            }
            "extern_crate_declaration" => {
                if let Some(a) = field(n, "name") {
                    self.out.imports.push(RawImport {
                        kind: ImportKind::RustExternCrate,
                        path: vec![self.t(a).to_string()],
                        item: None,
                        alias: field(n, "alias").map(|a| self.t(a).to_string()),
                        glob: false,
                        level: 0,
                        module: self.module,
                        line,
                    });
                }
            }
            "identifier" | "type_identifier" => {
                if self.t(n) != "Self" {
                    self.name_ref(self.t(n), EdgeKind::Use, line);
                }
            }
            "scoped_identifier" | "scoped_type_identifier" => self.rs_scoped(n, false, depth),
            "field_expression" => self.rs_field(n, false, depth),
            "call_expression" => {
                let mut f = field(n, "function");
                if let Some(g) = f.filter(|f| f.kind() == "generic_function") {
                    if let Some(a) = field(g, "type_arguments") {
                        self.rs_expr(a, depth + 1);
                    }
                    f = field(g, "function");
                }
                if let Some(f) = f {
                    self.rs_call_signal(f, n);
                    match f.kind() {
                        "identifier" => self.name_ref(self.t(f), EdgeKind::Call, line),
                        "scoped_identifier" => self.rs_scoped(f, true, depth),
                        "field_expression" => self.rs_field(f, true, depth),
                        _ => self.rs_expr(f, depth + 1),
                    }
                }
                if let Some(a) = field(n, "arguments") {
                    self.rs_expr(a, depth + 1);
                }
            }
            "macro_invocation" => {
                if let Some(m) = field(n, "macro") {
                    if m.kind() == "identifier" {
                        self.rs_macro_signal(self.t(m), line);
                        self.name_ref(self.t(m), EdgeKind::Call, line);
                    } else {
                        self.rs_scoped(m, true, depth);
                    }
                }
                for c in named(n) {
                    if c.kind() == "token_tree" {
                        self.rs_tokens(c, depth + 1);
                    }
                }
            }
            "string_literal" | "raw_string_literal" => {
                for c in named(n) {
                    if c.kind() == "string_content" {
                        self.string(self.t(c), line);
                    }
                }
            }
            _ => {
                match n.kind() {
                    "unsafe_block" => self.signal(Sig::Unsafe, "unsafe", line),
                    "assignment_expression" | "compound_assignment_expr" => {
                        if let Some(l) = field(n, "left") {
                            self.write_signal(l);
                        }
                    }
                    "generic_type" => self.rs_type_signal(self.t(n), line),
                    "index_expression" => self.index_signal(n, false),
                    // 결과를 버리는 `f().ok();`
                    "expression_statement" if self.t(n).ends_with(".ok();") => {
                        self.signal(Sig::Swallow, ".ok()", line)
                    }
                    _ => {}
                }
                let var = self.push_loop_var(n);
                let mut c = n.walk();
                for ch in n.named_children(&mut c) {
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.rs_expr(ch, depth + 1);
                    self.loops = self.loops.saturating_sub(body);
                }
                if var {
                    self.loop_vars.pop();
                }
            }
        }
    }

    fn rs_field(&mut self, n: Node, call: bool, depth: u32) {
        let line = Self::line(n);
        let mut segs: Vec<&str> = vec![];
        let mut cur = n;
        while cur.kind() == "field_expression" {
            if let Some(a) = field(cur, "field") {
                segs.push(self.t(a));
            }
            match field(cur, "value") {
                Some(o) => cur = o,
                None => return,
            }
        }
        if matches!(cur.kind(), "identifier" | "self") {
            segs.push(self.t(cur));
            segs.reverse();
            self.chain_ref(&segs, cur.kind() == "self", call, line);
            return;
        }
        let kind = if call { EdgeKind::Call } else { EdgeKind::Use };
        let recv = match self.rs_value_type(cur) {
            Some(t) if segs.len() == 1 && t != "Self" => Recv::Type(t),
            Some(_) if segs.len() == 1 => Recv::SelfTy,
            _ => Recv::Unknown,
        };
        self.push_ref(Target::Member(recv, segs[0].to_string()), kind, line);
        self.rs_expr(cur, depth + 1);
    }

    /// 매크로 안은 구문 트리가 없으므로 토큰 앞뒤 글자로 경로와 멤버를 알아낸다.
    fn rs_tokens(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let toks = children(n);
        let mut i = 0;
        while i < toks.len() {
            let t = toks[i];
            match t.kind() {
                "token_tree" | "token_repetition" | "token_repetition_pattern" => {
                    self.rs_tokens(t, depth + 1)
                }
                "string_literal" | "raw_string_literal" => self.rs_expr(t, depth + 1),
                "identifier" | "crate" | "self" | "super" | "type_identifier" => {
                    let mut segs = vec![self.t(t)];
                    let mut sep = "";
                    let mut end = t.end_byte();
                    let mut j = i + 1;
                    while j < toks.len() {
                        let gap_end = toks[j].start_byte();
                        let rest = &self.src[end..];
                        let this = if rest.starts_with("::") {
                            "::"
                        } else if rest.starts_with('.') && !rest.starts_with("..") {
                            "."
                        } else {
                            break;
                        };
                        if sep.is_empty() {
                            sep = this;
                        }
                        // 구분자 토큰 자체를 건너뛴다.
                        if gap_end < end + this.len() {
                            j += 1;
                            continue;
                        }
                        if sep != this
                            || gap_end != end + this.len()
                            || !matches!(
                                toks[j].kind(),
                                "identifier" | "self" | "super" | "type_identifier"
                            )
                        {
                            break;
                        }
                        segs.push(self.t(toks[j]));
                        end = toks[j].end_byte();
                        j += 1;
                        i = j - 1;
                    }
                    let call = self.src[end..].starts_with('(');
                    let line = Self::line(t);
                    let kind = if call { EdgeKind::Call } else { EdgeKind::Use };
                    if segs.len() == 1 {
                        if !matches!(segs[0], "self" | "crate" | "super" | "Self") {
                            self.name_ref(segs[0], kind, line);
                        }
                    } else if sep == "::" {
                        self.rs_path(&segs, kind, line);
                    } else {
                        self.chain_ref(&segs, segs[0] == "self", call, line);
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}
