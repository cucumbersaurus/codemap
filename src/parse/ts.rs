//! TypeScript 와 JavaScript. JSX 도 여기서 읽는다.
use super::*;
use crate::model::flags;

/// 이 이름의 메서드는 프레임워크나 언어가 부른다.
const CALLED: [&str; 24] = [
    "constructor", "render", "toString", "toJSON", "valueOf", "componentDidMount", "componentDidUpdate", "componentWillUnmount", "componentDidCatch",
    "shouldComponentUpdate", "getSnapshotBeforeUpdate", "connectedCallback", "disconnectedCallback", "attributeChangedCallback", "onload", "onunload",
    "ngOnInit", "ngOnDestroy", "ngOnChanges", "ngAfterViewInit", "transform", "canActivate", "intercept", "handle",
];
/// 넘긴 함수를 원소마다 부르는 메서드
const EACH: [&str; 11] = ["forEach", "map", "filter", "reduce", "reduceRight", "some", "every", "flatMap", "find", "findIndex", "sort"];
/// 함수를 감싸 같은 이름의 함수로 돌려주는 것
const WRAP: [&str; 8] = ["memo", "forwardRef", "observer", "useCallback", "debounce", "throttle", "cache", "asyncHandler"];

pub fn is_fn(n: Node) -> bool {
    matches!(n.kind(), "arrow_function" | "function_expression" | "generator_function")
}

fn token(n: Node, t: &str) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|x| !x.is_named() && x.kind() == t)
}

/// 괄호, `!`, `as T` 를 벗긴다.
fn bare(mut n: Node) -> Node {
    for _ in 0..16 {
        match n.kind() {
            "parenthesized_expression" | "non_null_expression" | "as_expression" | "satisfies_expression" => match n.named_child(0) {
                Some(c) => n = c,
                None => break,
            },
            _ => break,
        }
    }
    n
}

/// 본문 전체가 try/catch 이면 실패가 밖으로 나가지 않는다.
fn guarded(body: Node) -> bool {
    let v: Vec<Node> = named(body).into_iter().filter(|c| c.kind() != "comment").collect();
    matches!(v[..], [t] if t.kind() == "try_statement" && field(t, "handler").is_some())
}

fn has_jsx(n: Node, depth: u32) -> bool {
    depth < 60 && (n.kind().starts_with("jsx_") || named(n).into_iter().any(|c| has_jsx(c, depth + 1)))
}

impl<'a> Cx<'a> {
    /// s 안에 있는 것으로 치고 f 를 한다.
    pub fn under<T>(&mut self, s: u32, f: impl FnOnce(&mut Self) -> T) -> T {
        let prev = std::mem::replace(&mut self.cur, s);
        let out = f(self);
        self.cur = prev;
        out
    }

    pub fn ts_file(&mut self, root: Node, name: &str) {
        self.in_test = [".test.", ".spec.", ".e2e.", ".stories."].iter().any(|k| name.contains(k));
        let base = name.split('.').next().unwrap_or("");
        self.out.entry = self.in_test
            || name.ends_with(".d.ts")
            || name.contains(".config.")
            || matches!(base, "index" | "main" | "server" | "cli" | "page" | "layout" | "route" | "middleware" | "_app" | "_document" | "preload" | "background");
        for ch in named(root) {
            self.ts_stmt(ch, 0);
        }
    }

    fn ts_import_as(&mut self, kind: ImportKind, spec: &str, item: Option<&str>, alias: Option<&str>, glob: bool, line: u32) {
        self.out.imports.push(RawImport {
            kind,
            path: if spec.is_empty() { vec![] } else { vec![spec.to_string()] },
            item: item.map(str::to_string),
            alias: alias.map(str::to_string),
            glob,
            level: 0,
            module: 0,
            line,
        });
    }

    fn ts_spec(&mut self, s: Node) -> &'a str {
        let spec = self.t(s).trim_matches(['"', '\'', '`']);
        // 스타일이나 그림은 리소스로 잇는다.
        let ext = spec.rsplit_once('.').map(|x| x.1).unwrap_or("");
        if !FileKind::from_ext(ext).is_code() {
            self.string(spec, Self::line(s));
        }
        spec
    }

    fn ts_import(&mut self, n: Node) {
        let line = Self::line(n);
        let kids = named(n);
        if let Some(r) = kids.iter().find(|c| c.kind() == "import_require_clause") {
            if let (Some(s), Some(id)) = (field(*r, "source"), r.named_child(0)) {
                let spec = self.ts_spec(s);
                self.ts_import_as(ImportKind::Ts, spec, None, Some(self.t(id)), false, line);
            }
            return;
        }
        let Some(s) = field(n, "source") else { return };
        let spec = self.ts_spec(s);
        let Some(clause) = kids.into_iter().find(|c| c.kind() == "import_clause") else {
            self.ts_import_as(ImportKind::Ts, spec, None, None, false, line);
            return;
        };
        for c in named(clause) {
            match c.kind() {
                "identifier" => self.ts_import_as(ImportKind::Ts, spec, Some("default"), Some(self.t(c)), false, line),
                "namespace_import" => {
                    let a = c.named_child(0).map(|x| self.t(x));
                    self.ts_import_as(ImportKind::Ts, spec, None, a, false, line)
                }
                "named_imports" => {
                    for i in named(c).into_iter().filter(|i| i.kind() == "import_specifier") {
                        let Some(name) = field(i, "name").map(|x| self.t(x)) else { continue };
                        let a = field(i, "alias").map(|x| self.t(x)).unwrap_or(name);
                        self.ts_import_as(ImportKind::Ts, spec, Some(name), Some(a), false, Self::line(i));
                    }
                }
                _ => {}
            }
        }
    }

    fn ts_export(&mut self, n: Node, f: u16) {
        let line = Self::line(n);
        let spec = field(n, "source").map(|s| self.ts_spec(s));
        for d in fields(n, "decorator") {
            self.ts_expr(d, 0);
        }
        let from = spec.unwrap_or("");
        let mut listed = false;
        for c in named(n) {
            match c.kind() {
                "export_clause" => {
                    listed = true;
                    for i in named(c).into_iter().filter(|i| i.kind() == "export_specifier") {
                        let Some(name) = field(i, "name").map(|x| self.t(x)) else { continue };
                        let a = field(i, "alias").map(|x| self.t(x)).unwrap_or(name);
                        self.ts_import_as(ImportKind::TsExport, from, Some(name), Some(a), false, Self::line(i));
                    }
                }
                "namespace_export" => {
                    listed = true;
                    let a = c.named_child(0).map(|x| self.t(x));
                    self.ts_import_as(ImportKind::TsExport, from, None, a, false, line);
                }
                // `export = foo`
                "identifier" if field(n, "value").is_none() => {
                    listed = true;
                    self.ts_import_as(ImportKind::TsExport, "", Some(self.t(c)), Some("default"), false, line);
                }
                _ => {}
            }
        }
        if spec.is_some() && !listed {
            self.ts_import_as(ImportKind::TsExport, from, None, None, true, line);
        }
        let default = token(n, "default");
        let f = f | flags::PUB | if default { flags::ENTRY } else { 0 };
        if let Some(d) = field(n, "declaration") {
            let before = self.out.syms.len();
            self.ts_stmt(d, f);
            if default && before < self.out.syms.len() {
                let name = self.out.syms[before].name.clone();
                self.ts_import_as(ImportKind::TsExport, "", Some(&name), Some("default"), false, line);
            }
        }
        if let Some(v) = field(n, "value") {
            self.ts_default(v, f, line);
        }
    }

    /// `export default 식` 과 `module.exports = 식`
    fn ts_default(&mut self, v: Node, f: u16, line: u32) {
        let v = bare(v);
        if v.kind() == "identifier" {
            self.ts_import_as(ImportKind::TsExport, "", Some(self.t(v)), Some("default"), false, line);
            self.ts_expr(v, 0);
        } else if is_fn(v) || v.kind() == "class" {
            self.ts_value("default", v, v, NONE, f | flags::ENTRY);
        } else {
            self.ts_expr(v, 0);
        }
    }

    fn ts_stmt(&mut self, n: Node, f: u16) {
        match n.kind() {
            "comment" | "empty_statement" => {}
            "import_statement" => self.ts_import(n),
            "export_statement" => self.ts_export(n, f),
            "class_declaration" | "abstract_class_declaration" => {
                self.ts_class("default", n, n, NONE, f);
            }
            "interface_declaration" => self.ts_interface(n, f),
            "type_alias_declaration" => {
                let (Some(name), Some(v)) = (field(n, "name"), field(n, "value")) else { return };
                let name = self.t(name);
                if v.kind() == "object_type" {
                    let s = self.sym(name, SymKind::Trait, NONE, n);
                    self.out.syms[s as usize].flags |= f;
                    self.ts_members(v, s);
                    return;
                }
                let s = self.sym(name, SymKind::Alias, NONE, n);
                self.out.syms[s as usize].flags |= f;
                self.out.syms[s as usize].ty = base_type(self.t(v));
                self.under(s, |cx| cx.ts_expr(v, 0));
            }
            "enum_declaration" => {
                let Some(name) = field(n, "name") else { return };
                let s = self.sym(self.t(name), SymKind::Enum, NONE, n);
                self.out.syms[s as usize].flags |= f;
                for m in field(n, "body").map(named).unwrap_or_default() {
                    if let Some(v) = field(m, "value") {
                        self.under(s, |cx| cx.ts_expr(v, 0));
                    }
                }
            }
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                let name = field(n, "name").map(|x| self.t(x)).unwrap_or("default");
                // 본문 앞에 적은 오버로드 선언은 하나로 합친다.
                if n.kind() == "function_signature" && self.find(NONE, name).is_some() {
                    return;
                }
                self.ts_function(name, n, n, NONE, f);
            }
            "lexical_declaration" | "variable_declaration" => {
                for d in named(n).into_iter().filter(|d| d.kind() == "variable_declarator") {
                    self.ts_global(d, f);
                }
            }
            "internal_module" | "module" => {
                for c in field(n, "body").map(named).unwrap_or_default() {
                    self.ts_stmt(c, f);
                }
            }
            "ambient_declaration" => {
                for c in named(n) {
                    if c.kind() == "statement_block" {
                        named(c).into_iter().for_each(|c| self.ts_stmt(c, f | flags::DECL));
                    } else {
                        self.ts_stmt(c, f | flags::DECL);
                    }
                }
            }
            "expression_statement" => {
                let Some(c) = n.named_child(0) else { return };
                if c.kind() == "internal_module" {
                    return self.ts_stmt(c, f);
                }
                if c.kind() == "assignment_expression" && self.ts_commonjs(c, f) {
                    return;
                }
                self.ts_expr(c, 0);
            }
            _ => self.ts_expr(n, 0),
        }
    }

    /// `module.exports = …`, `exports.x = …`
    fn ts_commonjs(&mut self, n: Node, f: u16) -> bool {
        let (Some(l), Some(r)) = (field(n, "left"), field(n, "right")) else { return false };
        let left = self.t(l);
        let line = Self::line(n);
        if left == "module.exports" {
            if r.kind() == "object" {
                for p in named(r) {
                    match p.kind() {
                        "shorthand_property_identifier" => {
                            let name = self.t(p);
                            self.ts_import_as(ImportKind::TsExport, "", Some(name), Some(name), false, line);
                        }
                        "pair" => {
                            let (Some(k), Some(v)) = (field(p, "key"), field(p, "value")) else { continue };
                            let k = self.t(k).trim_matches(['"', '\'']);
                            if v.kind() == "identifier" {
                                self.ts_import_as(ImportKind::TsExport, "", Some(self.t(v)), Some(k), false, line);
                            } else {
                                self.ts_value(k, v, p, NONE, f | flags::PUB);
                            }
                        }
                        "method_definition" => {
                            let name = field(p, "name").map(|x| self.t(x)).unwrap_or("");
                            self.ts_function(name, p, p, NONE, f | flags::PUB);
                        }
                        _ => self.ts_expr(p, 0),
                    }
                }
            } else {
                self.ts_default(r, f | flags::PUB, line);
            }
            return true;
        }
        let Some(name) = left.strip_prefix("module.exports.").or_else(|| left.strip_prefix("exports.")).filter(|n| !n.contains(['.', '['])) else {
            return false;
        };
        if r.kind() == "identifier" {
            self.ts_import_as(ImportKind::TsExport, "", Some(self.t(r)), Some(name), false, line);
        } else {
            self.ts_value(name, r, n, NONE, f | flags::PUB);
        }
        true
    }

    fn ts_type(&self, n: Node) -> Option<String> {
        base_type(self.t(n).trim_start_matches(':'))
    }

    fn ts_value_type(&self, n: Node) -> Option<String> {
        if let Some(t) = field(n, "type") {
            return self.ts_type(t);
        }
        self.ts_ctor(field(n, "value")?)
    }

    fn ts_ctor(&self, v: Node) -> Option<String> {
        match v.kind() {
            "new_expression" => base_type(self.t(field(v, "constructor")?)),
            "as_expression" => v.named_child(1).and_then(|t| base_type(self.t(t))),
            "parenthesized_expression" | "await_expression" | "non_null_expression" => self.ts_ctor(v.named_child(0)?),
            _ => None,
        }
    }

    /// 파일 맨 위의 `const a = …`
    fn ts_global(&mut self, d: Node, f: u16) {
        let Some(name) = field(d, "name") else { return };
        let value = field(d, "value");
        if name.kind() != "identifier" {
            let v = value.map(bare);
            if let Some(spec) = v.and_then(|v| self.ts_required(v)) {
                for p in named(name) {
                    let (item, alias) = match p.kind() {
                        "shorthand_property_identifier_pattern" => (self.t(p), self.t(p)),
                        "pair_pattern" => match (field(p, "key"), field(p, "value")) {
                            (Some(k), Some(v)) if v.kind() == "identifier" => (self.t(k), self.t(v)),
                            _ => continue,
                        },
                        _ => continue,
                    };
                    self.ts_import_as(ImportKind::Ts, spec, Some(item), Some(alias), false, Self::line(d));
                }
                return;
            }
            // `const { a, b } = f()` 의 이름들도 전역이다.
            for id in self.ts_names(name) {
                let s = self.sym(id, SymKind::Variable, NONE, d);
                self.out.syms[s as usize].flags |= f;
            }
            return value.map(|v| self.ts_expr(v, 0)).unwrap_or(());
        }
        let name = self.t(name);
        let Some(v) = value else {
            let s = self.sym(name, SymKind::Variable, NONE, d);
            self.out.syms[s as usize].flags |= f;
            self.out.syms[s as usize].ty = self.ts_value_type(d);
            if let Some(t) = field(d, "type") {
                self.under(s, |cx| cx.ts_expr(t, 0));
            }
            return;
        };
        if let Some(spec) = self.ts_required(bare(v)) {
            self.ts_import_as(ImportKind::Ts, spec, None, Some(name), false, Self::line(d));
            return;
        }
        self.ts_value(name, v, d, NONE, f);
        if let (Some(t), Some(s)) = (field(d, "type"), self.find(NONE, name)) {
            if !self.out.syms[s as usize].kind.is_fn() {
                self.out.syms[s as usize].ty = self.ts_type(t);
            }
            self.under(s, |cx| cx.ts_expr(t, 0));
        }
    }

    fn ts_names(&self, n: Node) -> Vec<&'a str> {
        match n.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => vec![self.t(n)],
            "object_assignment_pattern" | "assignment_pattern" => field(n, "left").map(|l| self.ts_names(l)).unwrap_or_default(),
            "pair_pattern" => field(n, "value").map(|l| self.ts_names(l)).unwrap_or_default(),
            "object_pattern" | "array_pattern" | "rest_pattern" => named(n).into_iter().flat_map(|c| self.ts_names(c)).collect(),
            _ => vec![],
        }
    }

    /// `require("x")` 이면 그 이름
    fn ts_required(&mut self, v: Node) -> Option<&'a str> {
        if v.kind() != "call_expression" || self.t(field(v, "function")?) != "require" {
            return None;
        }
        let s = field(v, "arguments")?.named_child(0).filter(|s| s.kind() == "string")?;
        Some(self.ts_spec(s))
    }

    /// name 에 v 를 담는다. 함수나 클래스면 그 이름의 함수와 클래스가 된다. at 은 심볼이 차지하는 범위
    fn ts_value(&mut self, name: &str, v: Node, at: Node, parent: u32, f: u16) {
        let inner = bare(v);
        if is_fn(inner) {
            self.ts_function(name, inner, at, parent, f);
            return;
        }
        if inner.kind() == "class" {
            self.ts_class(name, inner, at, parent, f);
            return;
        }
        if inner.kind() == "call_expression" {
            let callee = field(inner, "function").map(|x| self.t(x)).unwrap_or("");
            let wrap = WRAP.contains(&callee.rsplit('.').next().unwrap_or(callee));
            let args = field(inner, "arguments").map(named).unwrap_or_default();
            if let Some(&a) = args.iter().find(|a| is_fn(**a)).filter(|_| wrap) {
                let s = self.ts_function(name, a, at, parent, f);
                for x in args.iter().filter(|x| x.id() != a.id()).chain(field(inner, "type_arguments").as_ref()) {
                    self.under(s, |cx| cx.ts_expr(*x, 0));
                }
                return;
            }
        }
        let kind = if parent == NONE { SymKind::Variable } else { SymKind::Field };
        let s = match self.find(parent, name).filter(|_| parent != NONE) {
            Some(s) => s,
            None => self.sym(name, kind, parent, at),
        };
        let ty = self.ts_ctor(inner);
        let sym = &mut self.out.syms[s as usize];
        sym.flags |= f;
        sym.ty = sym.ty.take().or(ty);
        // `const api = { get() {}, post: () => {} }` 의 함수들은 api 의 메서드로 본다.
        if inner.kind() == "object" && parent == NONE {
            for p in named(inner) {
                let own = match p.kind() {
                    "method_definition" => Some(p),
                    "pair" => field(p, "value").map(bare).filter(|v| is_fn(*v)),
                    _ => None,
                };
                let key = field(p, "key").or_else(|| field(p, "name")).filter(|k| k.kind() == "property_identifier");
                match (own, key) {
                    (Some(v), Some(k)) => {
                        // 이름이 문자열로 쓰일 때가 많아 쓰임이 없다고 말하지 않는다.
                        self.ts_function(self.t(k), v, p, s, flags::ENTRY);
                    }
                    _ => self.under(s, |cx| cx.ts_expr(p, 0)),
                }
            }
            return;
        }
        self.ts_locals(v, true, 0);
        self.under(s, |cx| cx.ts_expr(v, 0));
        if parent == NONE {
            self.locals.clear();
        }
    }

    fn ts_heritage(&mut self, n: Node, s: u32) {
        for c in named(n) {
            match c.kind() {
                "class_heritage" | "extends_clause" | "implements_clause" | "extends_type_clause" => self.ts_heritage(c, s),
                "type_arguments" => self.ts_expr(c, 0),
                "generic_type" => {
                    self.ts_heritage(c, s);
                }
                "identifier" | "type_identifier" | "member_expression" | "nested_type_identifier" => {
                    let t = base_type(self.t(c));
                    self.out.syms[s as usize].bases.extend(t);
                }
                // `extends mixin(Base)`
                _ => self.ts_expr(c, 0),
            }
        }
    }

    fn ts_class(&mut self, name: &str, n: Node, at: Node, parent: u32, f: u16) {
        let name = if name == "default" { field(n, "name").map(|x| self.t(x)).unwrap_or(name) } else { name };
        let s = self.sym(name, SymKind::Class, parent, at);
        let deco = fields(n, "decorator");
        self.out.syms[s as usize].flags |= f | if deco.is_empty() { 0 } else { flags::ENTRY };
        self.under(s, |cx| {
            for d in deco {
                cx.decorator = true;
                cx.ts_expr(d, 0);
                cx.decorator = false;
            }
            for h in named(n).into_iter().filter(|c| c.kind() == "class_heritage") {
                cx.ts_heritage(h, s);
            }
            if let Some(b) = field(n, "body") {
                cx.ts_members(b, s);
            }
        });
    }

    fn ts_interface(&mut self, n: Node, f: u16) {
        let Some(name) = field(n, "name") else { return };
        let s = self.sym(self.t(name), SymKind::Trait, NONE, n);
        self.out.syms[s as usize].flags |= f;
        self.under(s, |cx| {
            for h in named(n).into_iter().filter(|c| c.kind() == "extends_type_clause") {
                cx.ts_heritage(h, s);
            }
            if let Some(b) = field(n, "body") {
                cx.ts_members(b, s);
            }
        });
    }

    /// 클래스, 인터페이스, 객체 타입의 속
    fn ts_members(&mut self, body: Node, class: u32) {
        let mut deco: Vec<Node> = vec![];
        for m in named(body) {
            if m.kind() == "decorator" {
                deco.push(m);
                continue;
            }
            let own: Vec<Node> = deco.drain(..).chain(fields(m, "decorator")).collect();
            let before = self.out.syms.len();
            let name = field(m, "name").filter(|x| x.kind() != "computed_property_name").map(|x| self.t(x).trim_matches(['"', '\'']));
            match (m.kind(), name) {
                ("method_definition", Some(name)) => {
                    let f = if CALLED.contains(&name) { flags::ENTRY } else { 0 };
                    self.ts_function(name, m, m, class, f);
                }
                ("method_signature" | "abstract_method_signature", Some(name)) => {
                    if self.find(class, name).is_none() {
                        self.ts_function(name, m, m, class, flags::DECL);
                    }
                }
                ("public_field_definition" | "property_signature", Some(name)) => {
                    if let Some(v) = field(m, "value") {
                        self.ts_value(name, v, m, class, 0);
                    } else {
                        self.sym(name, SymKind::Field, class, m);
                    }
                    if let (Some(t), Some(s)) = (field(m, "type"), self.find(class, name)) {
                        if self.out.syms[s as usize].kind == SymKind::Field {
                            self.out.syms[s as usize].ty = self.ts_type(t);
                        }
                        self.under(s, |cx| cx.ts_expr(t, 0));
                    }
                }
                ("comment", _) => {}
                _ => self.under(class, |cx| cx.ts_expr(m, 0)),
            }
            if !own.is_empty() && before < self.out.syms.len() {
                self.out.syms[before].flags |= flags::ENTRY;
                for d in own {
                    self.decorator = true;
                    self.under(before as u32, |cx| cx.ts_expr(d, 0));
                    self.decorator = false;
                }
            }
        }
    }

    fn ts_bind(&mut self, n: Node, ty: Option<String>) {
        if n.kind() == "identifier" {
            let e = self.locals.entry(self.t(n).to_string()).or_insert(None);
            if ty.is_some() {
                *e = ty;
            }
            return;
        }
        for id in self.ts_names(n) {
            self.locals.entry(id.to_string()).or_insert(None);
        }
    }

    fn ts_params(&mut self, n: Node, out: &mut Vec<String>, class: u32) {
        if let Some(p) = field(n, "parameter") {
            self.ts_bind(p, None);
            out.push(self.t(p).to_string());
        }
        for p in field(n, "parameters").map(named).unwrap_or_default() {
            let Some(pat) = field(p, "pattern") else { continue };
            if pat.kind() == "this" {
                continue;
            }
            let ty = field(p, "type").and_then(|t| self.ts_type(t));
            self.ts_bind(pat, ty.clone());
            let name = if pat.kind() == "identifier" { self.t(pat) } else { "{}" };
            out.push(name.to_string());
            // `constructor(private readonly svc: Service)` 는 필드도 만든다.
            let own = named(p).iter().any(|c| c.kind() == "accessibility_modifier") || token(p, "readonly");
            if own && class != NONE && pat.kind() == "identifier" && self.find(class, name).is_none() {
                let s = self.sym(name, SymKind::Field, class, p);
                self.out.syms[s as usize].ty = ty;
            }
        }
    }

    fn ts_function(&mut self, name: &str, n: Node, at: Node, parent: u32, f: u16) -> u32 {
        let kind = if parent == NONE { SymKind::Function } else { SymKind::Method };
        let s = self.sym(name, kind, parent, at);
        let body = field(n, "body");
        let saved = std::mem::take(&mut self.locals);
        let prev = std::mem::replace(&mut self.cur, s);
        let mut params = vec![];
        self.ts_params(n, &mut params, if name == "constructor" { parent } else { NONE });
        let mut f = f | if body.is_none() { flags::DECL } else { 0 };
        if token(n, "async") && body.is_some_and(|b| !guarded(b)) {
            f |= flags::ASYNC;
        }
        if name.starts_with("test") && self.in_test {
            f |= flags::ENTRY;
        }
        if let Some(b) = body {
            let own = self.ts_locals(b, false, 0);
            if parent != NONE {
                self.ts_this_fields(b, parent, 0);
            }
            self.body_metrics(s, b);
            // 화면을 그리는 함수는 훅과 태그로 길어지는 것이 보통이다.
            self.out.syms[s as usize].locals = if has_jsx(b, 0) { 0 } else { (own + params.len() as u32).min(255) as u8 };
            if self.ts_forwards(b, &params) {
                f |= flags::PASSTHROUGH;
            }
        }
        for c in ["type_parameters", "parameters", "return_type", "body"] {
            if let Some(x) = field(n, c) {
                self.ts_expr(x, 0);
            }
        }
        let sym = &mut self.out.syms[s as usize];
        sym.flags |= f;
        sym.param_names = params;
        self.locals = saved;
        self.cur = prev;
        s
    }

    fn ts_forwards(&self, body: Node, params: &[String]) -> bool {
        let call = if body.kind() == "statement_block" {
            let v: Vec<Node> = named(body).into_iter().filter(|c| c.kind() != "comment").collect();
            let [only] = v[..] else { return false };
            if !matches!(only.kind(), "return_statement" | "expression_statement") {
                return false;
            }
            only.named_child(0)
        } else {
            Some(body)
        };
        let Some(call) = call.map(|c| if c.kind() == "await_expression" { c.named_child(0).unwrap_or(c) } else { c }).filter(|c| c.kind() == "call_expression") else {
            return false;
        };
        if field(call, "function").is_none_or(|f| self.t(f).starts_with("super")) {
            return false;
        }
        let args: Vec<&str> = field(call, "arguments").map(named).unwrap_or_default().into_iter().map(|a| self.t(a)).collect();
        is_forwarding(params, &args)
    }

    /// 지역 이름을 모은다. 안쪽 함수의 이름도 함께 담고, 이 함수가 직접 선언한 것의 수를 돌려준다.
    fn ts_locals(&mut self, n: Node, nested: bool, depth: u32) -> u32 {
        if depth > MAX_DEPTH {
            return 0;
        }
        let mut own = 0;
        let mut deeper = nested;
        match n.kind() {
            "variable_declarator" => {
                let ty = self.ts_value_type(n);
                if let Some(l) = field(n, "name") {
                    own += !nested as u32;
                    self.ts_bind(l, ty);
                }
            }
            "for_in_statement" if field(n, "kind").is_some() => {
                if let Some(l) = field(n, "left") {
                    self.ts_bind(l, None);
                }
            }
            "catch_clause" => {
                if let Some(l) = field(n, "parameter") {
                    self.ts_bind(l, None);
                }
            }
            "function_declaration" | "generator_function_declaration" | "class_declaration" => {
                deeper = true;
                if let Some(l) = field(n, "name") {
                    let name = self.t(l).to_string();
                    self.locals.entry(name).or_insert(None);
                }
                self.ts_params(n, &mut vec![], NONE);
            }
            "arrow_function" | "function_expression" | "generator_function" | "method_definition" => {
                deeper = true;
                self.ts_params(n, &mut vec![], NONE);
            }
            _ => {}
        }
        for c in named(n) {
            own += self.ts_locals(c, deeper, depth + 1);
        }
        own
    }

    /// 자바스크립트는 `this.x = …` 로 필드를 만든다.
    fn ts_this_fields(&mut self, n: Node, class: u32, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        if n.kind() == "assignment_expression" {
            if let (Some(l), Some(r)) = (field(n, "left"), field(n, "right")) {
                let own = l.kind() == "member_expression" && field(l, "object").is_some_and(|o| o.kind() == "this");
                if let Some(name) = field(l, "property").filter(|_| own).map(|x| self.t(x)) {
                    let ty = self.ts_ctor(r).or_else(|| self.locals.get(self.t(r)).cloned().flatten());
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
            self.ts_this_fields(c, class, depth + 1);
        }
    }

    fn ts_expr(&mut self, n: Node, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let line = Self::line(n);
        match n.kind() {
            "comment" | "jsx_text" | "jsx_closing_element" | "number" | "regex" | "statement_identifier" | "property_identifier" | "predefined_type" => {}
            "identifier" | "type_identifier" | "shorthand_property_identifier" => self.name_ref(self.t(n), EdgeKind::Use, line),
            "nested_type_identifier" | "nested_identifier" => {
                let segs: Vec<&str> = self.t(n).split('.').map(str::trim).collect();
                self.chain_ref(&segs, false, false, line);
            }
            "member_expression" => self.ts_member(n, false, depth),
            "call_expression" => {
                let Some(f) = field(n, "function") else { return };
                self.ts_call_signal(f, n);
                match f.kind() {
                    "identifier" if self.t(f) == "require" => {
                        if let Some(spec) = self.ts_required(n) {
                            self.ts_import_as(ImportKind::Ts, spec, None, None, false, line);
                        }
                    }
                    "identifier" => self.name_ref(self.t(f), EdgeKind::Call, line),
                    "import" => {
                        if let Some(s) = field(n, "arguments").and_then(|a| a.named_child(0)).filter(|s| s.kind() == "string") {
                            let spec = self.ts_spec(s);
                            self.ts_import_as(ImportKind::Ts, spec, None, None, false, line);
                            self.out.imports.last_mut().unwrap().level = 1;
                        }
                    }
                    "member_expression" => self.ts_member(f, true, depth),
                    "super" => {}
                    _ => self.ts_expr(f, depth + 1),
                }
                if let Some(t) = field(n, "type_arguments") {
                    self.ts_expr(t, depth + 1);
                }
                let each = f.kind() == "member_expression" && field(f, "property").is_some_and(|p| EACH.contains(&self.t(p)));
                for a in field(n, "arguments").map(named).unwrap_or_default() {
                    let l = (each && is_fn(a)) as u8;
                    self.loops = self.loops.saturating_add(l);
                    self.ts_expr(a, depth + 1);
                    self.loops = self.loops.saturating_sub(l);
                }
            }
            "new_expression" => {
                if let Some(c) = field(n, "constructor") {
                    match c.kind() {
                        "identifier" => self.name_ref(self.t(c), EdgeKind::Call, line),
                        "member_expression" => self.ts_member(c, true, depth),
                        _ => self.ts_expr(c, depth + 1),
                    }
                    if self.t(c) == "Function" {
                        self.signal(Sig::Eval, "new Function", line);
                    }
                }
                for c in ["type_arguments", "arguments"] {
                    if let Some(x) = field(n, c) {
                        self.ts_expr(x, depth + 1);
                    }
                }
            }
            "jsx_opening_element" | "jsx_self_closing_element" => {
                let name = field(n, "name");
                if let Some(c) = name {
                    match c.kind() {
                        // 소문자로 시작하면 HTML 태그다.
                        "identifier" if self.t(c).starts_with(|c: char| c.is_uppercase()) => self.name_ref(self.t(c), EdgeKind::Call, line),
                        "member_expression" => self.ts_member(c, true, depth),
                        _ => {}
                    }
                }
                for c in named(n).into_iter().filter(|c| Some(c.id()) != name.map(|x| x.id())) {
                    self.ts_expr(c, depth + 1);
                }
            }
            "string" => self.string(self.t(n).trim_matches(['"', '\'']), line),
            "template_string" => {
                let sub: Vec<Node> = named(n).into_iter().filter(|c| c.kind() == "template_substitution").collect();
                if sub.is_empty() {
                    self.string(self.t(n).trim_matches('`'), line);
                }
                for c in sub {
                    self.ts_expr(c, depth + 1);
                }
            }
            _ => {
                match n.kind() {
                    "assignment_expression" | "augmented_assignment_expression" => {
                        if let Some(l) = field(n, "left") {
                            self.write_signal(bare(l));
                        }
                    }
                    "update_expression" => {
                        if let Some(l) = field(n, "argument") {
                            self.write_signal(bare(l));
                        }
                    }
                    "catch_clause" => {
                        if field(n, "body").is_some_and(|b| silent(self.src, b)) {
                            self.signal(Sig::Swallow, "catch", line);
                        }
                    }
                    "subscript_expression" => self.index_signal(n, false),
                    _ => {}
                }
                let var = self.push_loop_var(n);
                let mut c = n.walk();
                for ch in n.named_children(&mut c) {
                    let body = self.repeats(n, ch) as u8;
                    self.loops = self.loops.saturating_add(body);
                    self.ts_expr(ch, depth + 1);
                    self.loops = self.loops.saturating_sub(body);
                }
                if var {
                    self.loop_vars.pop();
                }
            }
        }
    }

    fn ts_member(&mut self, n: Node, call: bool, depth: u32) {
        let line = Self::line(n);
        let mut segs: Vec<&str> = vec![];
        let mut cur = n;
        while cur.kind() == "member_expression" {
            segs.extend(field(cur, "property").map(|p| self.t(p)));
            match field(cur, "object") {
                Some(o) => cur = bare(o),
                None => return,
            }
        }
        if segs.is_empty() {
            return;
        }
        match cur.kind() {
            "identifier" => {
                let root = self.t(cur);
                if matches!(root, "req" | "request" | "ctx") && segs.iter().any(|s| matches!(*s, "query" | "params" | "body")) {
                    self.signal(Sig::Input, "웹 요청", line);
                }
                segs.push(root);
                segs.reverse();
                self.chain_ref(&segs, false, call, line);
            }
            "this" => {
                segs.push("this");
                segs.reverse();
                self.chain_ref(&segs, true, call, line);
            }
            _ => {
                let kind = if call { EdgeKind::Call } else { EdgeKind::Use };
                let recv = match cur.kind() {
                    "super" => Recv::SelfTy,
                    _ => self.ts_ctor(cur).filter(|_| segs.len() == 1).map_or(Recv::Unknown, Recv::Type),
                };
                self.push_ref(Target::Member(recv, segs[0].to_string()), kind, line);
                if cur.kind() != "super" {
                    self.ts_expr(cur, depth + 1);
                }
            }
        }
    }
}
