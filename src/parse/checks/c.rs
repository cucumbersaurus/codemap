//! C, C++: 널, 수명, 크기, 초기화처럼 취약점이 자주 나오는 자리
use super::flow::{Flow, Role};
use super::*;

pub struct Var<'a> {
    pub ty: &'a str,
    pub ptr: bool,
    pub refr: bool,
    pub dims: Vec<&'a str>,
    pub stat: bool,
    pub param: bool,
    pub konst: bool,
    pub init: Option<Node<'a>>,
}

pub struct CFn<'a> {
    pub node: Node<'a>,
    pub body: Node<'a>,
    pub name: &'a str,
    /// 참조를 돌려주는가
    pub ret_ref: bool,
    pub ret_ptr: bool,
    pub flow: Flow<'a>,
    pub vars: FxHashMap<&'a str, Var<'a>>,
    /// (이름, 줄, 순서표에서의 자리, 갈래)
    pub calls: Vec<(&'a str, u32, usize, u32)>,
}

const ALLOC: [&str; 9] = ["malloc", "calloc", "realloc", "strdup", "strndup", "aligned_alloc", "pvPortMalloc", "heap_caps_malloc", "kmalloc"];
const MAY_NULL: [&str; 14] = [
    "fopen", "fdopen", "freopen", "popen", "tmpfile", "getenv", "strchr", "strrchr", "strstr", "strpbrk", "memchr", "bsearch", "opendir",
    "gethostbyname",
];
/// 널을 받으면 그 자리에서 죽는 표준 함수
const NEEDS: [&str; 34] = [
    "memcpy", "memmove", "memset", "memcmp", "strcpy", "strncpy", "strcat", "strncat", "strlen", "strcmp", "strncmp", "strcasecmp", "sprintf",
    "snprintf", "fgets", "fgetc", "getc", "fread", "fwrite", "fputs", "fputc", "fprintf", "fscanf", "fseek", "ftell", "rewind", "feof", "fclose",
    "atoi", "atof", "strtol", "readdir", "puts", "strtok",
];
/// 받은 포인터를 간직하지 않는 표준 함수
const BORROWS: [&str; 34] = [
    "bind", "listen", "connect", "accept", "setsockopt", "getsockopt", "fstat", "ioctl", "lseek", "fcntl", "getsockname", "inet_pton",
    "printf", "scanf", "sscanf", "read", "write", "recv", "send", "fflush", "ferror", "fileno", "qsort", "strtod", "strtoul", "strdup", "strstr",
    "strchr", "memchr", "isalpha", "abs", "vsnprintf", "getline", "ungetc",
];
const FREES: [&str; 14] = [
    "free", "close", "kfree", "vfree", "kvfree", "cfree", "vPortFree", "heap_caps_free", "g_free", "cudaFree", "fclose", "pclose", "closedir", "_mm_free",
];
const LOCKS: [&str; 7] =
    ["pthread_mutex_lock", "EnterCriticalSection", "xSemaphoreTake", "mtx_lock", "spin_lock", "mutex_lock", "omp_set_lock"];
const UNLOCKS: [&str; 7] =
    ["pthread_mutex_unlock", "LeaveCriticalSection", "xSemaphoreGive", "mtx_unlock", "spin_unlock", "mutex_unlock", "omp_unset_lock"];
/// 잠근 채 부르면 다른 스레드까지 오래 세우는 것
const SLOW: [&str; 22] = [
    "sleep", "usleep", "nanosleep", "Sleep", "sleep_for", "sleep_until", "delay", "HAL_Delay", "vTaskDelay", "recv", "recvfrom", "connect",
    "accept", "send", "system", "popen", "getaddrinfo", "gethostbyname", "curl_easy_perform", "fsync", "select", "poll",
];

pub fn scalar(ty: &str) -> bool {
    let t = ty.trim_start_matches("const ").trim_start_matches("volatile ");
    matches!(t, "bool" | "BOOL" | "float" | "double" | "size_t" | "ssize_t" | "time_t" | "ptrdiff_t" | "BYTE" | "WORD" | "DWORD" | "byte" | "uintptr_t" | "intptr_t")
        || (t.ends_with("_t") && (t.starts_with("int") || t.starts_with("uint")))
        || t.split_whitespace().all(|w| matches!(w, "unsigned" | "signed" | "int" | "long" | "short" | "char"))
}

fn check_like(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["assert", "check", "verify", "ensure", "expect", "require", "likely", "valid", "is_null", "isnull"].iter().any(|k| n.contains(k))
}

impl<'a> CFn<'a> {
    /// `p`, `p->x`, `this->a.b` 처럼 값이 놓인 자리를 가리키는 이름
    pub fn key(&self, ck: &Ck<'a>, n: Node<'a>) -> Option<&'a str> {
        let n = strip(n);
        match n.kind() {
            "identifier" => Some(ck.t(n)),
            "field_expression" => {
                let mut c = n;
                while c.kind() == "field_expression" {
                    c = field(c, "argument")?;
                }
                let t = ck.t(n);
                (matches!(c.kind(), "identifier" | "this") && !t.contains([' ', '\n'])).then_some(t)
            }
            _ => None,
        }
    }

    fn lv(&mut self, ck: &Ck<'a>, n: Node<'a>, role: Role, br: u32, note: &'a str) {
        let n = strip(n);
        match n.kind() {
            "identifier" => self.flow.push(ck.t(n), role, line(n), br, note, None),
            "this" => {}
            "field_expression" => {
                if let Some(k) = self.key(ck, n) {
                    self.flow.push(k, role, line(n), br, note, None);
                }
                if let Some(a) = field(n, "argument") {
                    let arrow = field(n, "operator").is_some_and(|o| ck.t(o) == "->");
                    self.lv(ck, a, if arrow { Role::Deref } else { Role::Member }, br, "");
                }
            }
            "pointer_expression" if ck.t(n).starts_with('*') => {
                if let Some(a) = field(n, "argument") {
                    self.lv(ck, a, Role::Deref, br, "");
                }
            }
            "subscript_expression" => {
                if let Some(a) = field(n, "argument") {
                    self.lv(ck, a, Role::Deref, br, "");
                }
                for i in field(n, "indices").map(named).unwrap_or_default() {
                    self.go(ck, i, br);
                }
                if let Some(i) = field(n, "index") {
                    self.go(ck, i, br);
                }
            }
            _ => self.go(ck, n, br),
        }
    }

    /// 조건으로 쓰인 식. 여기 나온 이름은 확인한 것으로 본다.
    fn cond(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        let n = strip(n);
        match n.kind() {
            "identifier" | "field_expression" => self.lv(ck, n, Role::Check, br, "널"),
            "unary_expression" => {
                if let Some(a) = field(n, "argument") {
                    self.cond(ck, a, br);
                }
            }
            "binary_expression" => {
                let op = field(n, "operator").map(|o| ck.t(o)).unwrap_or("");
                let both = [field(n, "left"), field(n, "right")];
                let null = both.iter().flatten().any(|s| matches!(ck.t(*s), "NULL" | "nullptr" | "0"));
                for s in both.into_iter().flatten() {
                    match op {
                        "&&" | "||" => self.cond(ck, s, br),
                        "==" | "!=" | "<" | ">" | "<=" | ">=" if self.key(ck, s).is_some() => {
                            self.lv(ck, s, Role::Check, br, if null { "널" } else { "비교" })
                        }
                        _ => self.go(ck, s, br),
                    }
                }
            }
            "assignment_expression" => {
                self.go(ck, n, br);
                if let Some(l) = field(n, "left").filter(|l| self.key(ck, *l).is_some()) {
                    self.lv(ck, l, Role::Check, br, "널");
                }
            }
            "declaration" => {
                self.go(ck, n, br);
                for d in fields(n, "declarator") {
                    if let Some(id) = decl_name(d) {
                        self.flow.push(ck.t(id), Role::Check, line(d), br, "널", None);
                    }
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

    fn declare(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        let Some(tn) = field(n, "type") else { return };
        let ty = ck.t(tn);
        let quals: Vec<&str> = named(n).iter().filter(|c| matches!(c.kind(), "storage_class_specifier" | "type_qualifier")).map(|c| ck.t(*c)).collect();
        let stat = quals.iter().any(|q| matches!(*q, "static" | "extern" | "thread_local"));
        let konst = quals.iter().any(|q| matches!(*q, "const" | "constexpr"));
        for d in fields(n, "declarator") {
            let Some(id) = decl_name(d) else { continue };
            let name = ck.t(id);
            // `std::lock_guard<std::mutex> l(m);` 은 함수 선언과 모양이 같다.
            let guard = matches!(tail(ty), "lock_guard" | "unique_lock" | "scoped_lock" | "shared_lock");
            if guard {
                let inside = field(d, "value").or_else(|| field(d, "parameters")).map(|v| ck.t(v)).unwrap_or("");
                let text = inside.trim_matches(|c| matches!(c, '(' | ')' | '{' | '}'));
                if !text.is_empty() && !text.contains("defer_lock") {
                    for m in text.split(',').map(str::trim).filter(|m| !m.contains("::")) {
                        self.flow.push(m, Role::Lock, line(d), br, "raii", None);
                    }
                }
                continue;
            }
            if kind_in(d, "function_declarator") && !kind_in(d, "parenthesized_declarator") {
                continue;
            }
            let init = (d.kind() == "init_declarator").then(|| field(d, "value")).flatten();
            let ptr = kind_in(d, "pointer_declarator");
            let refr = kind_in(d, "reference_declarator");
            let mut dims = vec![];
            let mut c = Some(d);
            while let Some(x) = c {
                if x.kind() == "array_declarator" {
                    dims.insert(0, field(x, "size").map(|s| ck.t(s)).unwrap_or(""));
                    if let Some(s) = field(x, "size") {
                        self.go(ck, s, br);
                    }
                }
                c = field(x, "declarator");
            }
            if let Some(v) = init {
                self.go(ck, v, br);
            }
            let plain = init.is_none() && !stat && !refr && dims.is_empty() && (ptr || scalar(ty));
            let role = if plain { Role::Decl } else { Role::Assign };
            self.know(name, Var { ty, ptr, refr, dims, stat, param: false, konst, init });
            self.flow.push(name, role, line(d), br, "", init);
        }
    }

    fn call(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        let Some(f) = field(n, "function") else { return };
        let full = ck.t(f);
        let name = tail(full);
        let list = args(n);
        let l = line(n);
        if f.kind() == "field_expression" {
            if let Some(o) = field(f, "argument") {
                let arrow = field(f, "operator").is_some_and(|x| ck.t(x) == "->");
                if let Some(k) = self.key(ck, o) {
                    match name {
                        "lock" if list.is_empty() => self.flow.push(k, Role::Lock, l, br, "", None),
                        "unlock" if list.is_empty() => self.flow.push(k, Role::Unlock, l, br, "", None),
                        _ => {}
                    }
                }
                self.lv(ck, o, if arrow { Role::Deref } else { Role::Member }, br, name);
            }
        } else if f.kind() == "identifier" && self.vars.contains_key(name) {
            self.flow.push(name, Role::Read, l, br, "", None);
        } else if !matches!(f.kind(), "identifier" | "qualified_identifier" | "template_function") {
            self.go(ck, f, br);
        }
        let lockish = if LOCKS.contains(&name) {
            Some(Role::Lock)
        } else if UNLOCKS.contains(&name) {
            Some(Role::Unlock)
        } else {
            None
        };
        if let (Some(r), Some(a)) = (lockish, list.first()) {
            self.flow.push(ck.t(*a).trim_start_matches('&'), r, l, br, "", None);
            return;
        }
        if FREES.contains(&name) {
            if let Some(a) = list.first() {
                match self.key(ck, *a) {
                    Some(_) => self.lv(ck, *a, Role::Free, br, name),
                    None => self.go(ck, *a, br),
                }
            }
            return;
        }
        if name == "move" && full.starts_with("std::") {
            if let Some(a) = list.first() {
                self.lv(ck, *a, Role::Move, br, "");
            }
            return;
        }
        for a in &list {
            // 묶음 괄호나 형변환을 벗긴 이름
            let s = strip(*a);
            if s.kind() == "pointer_expression" && ck.t(s).starts_with('&') {
                if let Some(x) = field(s, "argument") {
                    self.lv(ck, x, Role::Addr, br, name);
                }
            } else if self.key(ck, s).is_some() {
                self.lv(ck, s, if check_like(name) { Role::Check } else { Role::Arg }, br, name);
            } else if check_like(name) {
                self.cond(ck, s, br);
            } else {
                self.go(ck, s, br);
            }
        }
        self.calls.push((full, l, self.flow.evs.len(), br));
    }

    /// 같은 이름이 블록마다 다른 모양으로 선언되면 어느 것인지 가릴 수 없으므로 모양을 잊는다.
    fn know(&mut self, name: &'a str, v: Var<'a>) {
        if let Some(old) = self.vars.get_mut(name) {
            if old.ty != v.ty || old.ptr != v.ptr || old.dims != v.dims || old.param != v.param {
                *old = Var { ty: "", ptr: false, refr: true, dims: vec![], stat: true, param: false, konst: false, init: None };
                return;
            }
        }
        self.vars.insert(name, v);
    }

    pub fn go(&mut self, ck: &Ck<'a>, n: Node<'a>, br: u32) {
        match n.kind() {
            // 함수 안에 적은 타입과 그 메서드는 따로 본다.
            "class_specifier" | "struct_specifier" | "union_specifier" | "enum_specifier" | "function_definition" => {}
            // #if 와 #else 는 둘 가운데 하나만 컴파일된다.
            "preproc_if" | "preproc_ifdef" | "preproc_elif" | "preproc_else" => {
                let alt = field(n, "alternative").map(|a| a.id());
                let skip = [field(n, "condition"), field(n, "name")].map(|x| x.map(|x| x.id()));
                let b = self.flow.branch(br, "", false, false);
                for c in named(n) {
                    if Some(c.id()) == alt {
                        self.go(ck, c, br);
                    } else if !skip.contains(&Some(c.id())) {
                        self.go(ck, c, b);
                    }
                }
            }
            "comment" | "sizeof_expression" | "string_literal" | "number_literal" | "type_descriptor" => {}
            "declaration" => self.declare(ck, n, br),
            "identifier" => self.lv(ck, n, Role::Read, br, ""),
            "field_expression" | "subscript_expression" => self.lv(ck, n, Role::Read, br, ""),
            "pointer_expression" => match (ck.t(n).starts_with('&'), field(n, "argument")) {
                (true, Some(a)) => self.lv(ck, a, Role::Addr, br, ""),
                (_, Some(_)) => self.lv(ck, n, Role::Read, br, ""),
                _ => {}
            },
            "call_expression" => self.call(ck, n, br),
            "assignment_expression" => {
                let (Some(l), Some(r)) = (field(n, "left"), field(n, "right")) else { return };
                self.go(ck, r, br);
                let op = field(n, "operator").map(|o| ck.t(o)).unwrap_or("=");
                let l = strip(l);
                if op != "=" {
                    self.lv(ck, l, Role::Read, br, "");
                }
                match self.key(ck, l) {
                    Some(k) => {
                        if let Some(a) = field(l, "argument").filter(|_| l.kind() == "field_expression") {
                            let arrow = field(l, "operator").is_some_and(|o| ck.t(o) == "->");
                            self.lv(ck, a, if arrow { Role::Deref } else { Role::Member }, br, "");
                        }
                        self.flow.push(k, Role::Assign, line(n), br, "", Some(r));
                    }
                    None => self.lv(ck, l, Role::Read, br, ""),
                }
            }
            "update_expression" => {
                if let Some(a) = field(n, "argument") {
                    self.lv(ck, a, Role::Read, br, "");
                    if let Some(k) = self.key(ck, a) {
                        self.flow.push(k, Role::Assign, line(n), br, "", None);
                    }
                }
            }
            "delete_expression" => {
                for a in named(n) {
                    if self.key(ck, a).is_some() {
                        self.lv(ck, a, Role::Free, br, "delete");
                    } else {
                        self.go(ck, a, br);
                    }
                }
            }
            "unary_expression" if ck.t(n).starts_with('!') => self.cond(ck, n, br),
            "binary_expression" => {
                let op = field(n, "operator").map(|o| ck.t(o)).unwrap_or("");
                if matches!(op, "==" | "!=" | "&&" | "||") {
                    self.cond(ck, n, br);
                } else if op == ">>" && ck.cpp() {
                    // `in >> x` 는 x 를 채운다.
                    if let Some(l) = field(n, "left") {
                        self.go(ck, l, br);
                    }
                    if let Some(r) = field(n, "right") {
                        match self.key(ck, r) {
                            Some(k) => self.flow.push(k, Role::Assign, line(r), br, "", None),
                            None => self.go(ck, r, br),
                        }
                    }
                } else {
                    self.all(ck, n, br);
                }
            }
            "conditional_expression" => {
                if let Some(c) = field(n, "condition") {
                    self.cond(ck, c, br);
                }
                let guard = field(n, "condition").map(|c| ck.t(c)).unwrap_or("");
                for f in ["consequence", "alternative"] {
                    if let Some(x) = field(n, f) {
                        let b = self.flow.branch(br, guard, false, false);
                        self.go(ck, x, b);
                    }
                }
            }
            "if_statement" => {
                let c = field(n, "condition");
                let guard = c.map(|c| ck.t(c)).unwrap_or("");
                if let Some(c) = c {
                    for i in named(c).into_iter().filter(|i| i.kind() == "init_statement") {
                        self.all(ck, i, br);
                    }
                    self.cond(ck, c, br);
                }
                for f in ["consequence", "alternative"] {
                    if let Some(x) = field(n, f) {
                        let b = self.flow.branch(br, guard, false, false);
                        self.go(ck, x, b);
                    }
                }
            }
            "while_statement" | "for_statement" | "do_statement" | "for_range_loop" => {
                if let Some(i) = field(n, "initializer") {
                    self.go(ck, i, br);
                }
                if n.kind() == "for_range_loop" {
                    if let Some(r) = field(n, "right") {
                        self.lv(ck, r, Role::Read, br, "");
                    }
                    if let (Some(d), Some(t)) = (field(n, "declarator"), field(n, "type")) {
                        if let Some(id) = decl_name(d) {
                            let (ptr, refr) = (kind_in(d, "pointer_declarator"), kind_in(d, "reference_declarator"));
                            let v = Var { ty: ck.t(t), ptr, refr, dims: vec![], stat: false, param: false, konst: false, init: None };
                            self.know(ck.t(id), v);
                            self.flow.push(ck.t(id), Role::Assign, line(d), br, "", None);
                        }
                    }
                }
                let c = field(n, "condition");
                let guard = c.map(|c| ck.t(c)).unwrap_or("");
                self.flow.loops += 1;
                if let Some(c) = c.filter(|_| n.kind() != "do_statement") {
                    self.cond(ck, c, br);
                }
                if let Some(b) = field(n, "body") {
                    // do 의 본문은 한 번은 반드시 돈다.
                    let b2 = self.flow.branch(br, guard, n.kind() == "do_statement", false);
                    self.go(ck, b, b2);
                    if let Some(u) = field(n, "update") {
                        self.go(ck, u, b2);
                    }
                }
                if let Some(c) = c.filter(|_| n.kind() == "do_statement") {
                    self.cond(ck, c, br);
                }
                self.flow.loops -= 1;
            }
            "case_statement" => {
                let b = self.flow.branch(br, "", false, false);
                self.all(ck, n, b);
            }
            "switch_statement" => {
                if let Some(c) = field(n, "condition") {
                    self.cond(ck, c, br);
                }
                if let Some(b) = field(n, "body") {
                    self.all(ck, b, br);
                }
            }
            "catch_clause" => {
                let b = self.flow.branch(br, "", false, false);
                self.all(ck, n, b);
            }
            "compound_statement" => {
                let b = self.flow.branch(br, "", true, false);
                self.all(ck, n, b);
            }
            "lambda_expression" => {
                let b = self.flow.branch(br, "", false, true);
                if let Some(x) = field(n, "body") {
                    self.go(ck, x, b);
                }
            }
            "return_statement" | "throw_statement" | "co_return_statement" => {
                self.all(ck, n, br);
                self.flow.push("", Role::Exit, line(n), br, ck.t(n), n.named_child(0));
            }
            // goto 는 정리하러 가는 길일 때가 많다. 떠난 것으로만 적고 돌려주는 식은 비운다.
            "goto_statement" => self.flow.push("", Role::Exit, line(n), br, "goto", None),
            "gnu_asm_expression" => {
                visit(n, &mut |x| {
                    if x.kind() == "identifier" {
                        self.flow.push(ck.t(x), Role::Assign, line(x), br, "", None);
                    }
                    true
                });
            }
            _ => self.all(ck, n, br),
        }
    }
}

pub fn kind_in(d: Node, kind: &str) -> bool {
    let mut c = Some(d);
    while let Some(x) = c {
        if x.kind() == kind {
            return true;
        }
        c = field(x, "declarator").or_else(|| named(x).into_iter().find(|y| y.kind().ends_with("declarator")));
    }
    false
}

pub fn decl_name(d: Node) -> Option<Node> {
    let mut c = d;
    for _ in 0..32 {
        if matches!(c.kind(), "identifier" | "field_identifier" | "type_identifier" | "qualified_identifier") {
            return Some(c);
        }
        c = field(c, "declarator").or_else(|| named(c).into_iter().find(|x| x.kind().ends_with("declarator") || x.kind().ends_with("identifier")))?;
    }
    None
}

impl<'a> Ck<'a> {
    pub fn c(&mut self, root: Node<'a>) {
        let mut fns = vec![];
        visit(root, &mut |n| {
            if n.kind() == "function_definition" {
                fns.push(n);
            }
            // 함수를 담을 수 없는 문장은 들르지 않는다.
            !matches!(n.kind(), "expression_statement" | "return_statement" | "preproc_include" | "parameter_list" | "comment" | "enum_specifier") && (n.kind() != "declaration" || self.t(n).contains('{'))
        });
        for n in fns {
            if tired() {
                return;
            }
            if let Some(f) = self.c_flow(n).filter(|f| !self.too_long(&f.flow)) {
                self.c_null(&f);
                self.c_lifetime(&f);
                self.c_leaks(&f);
                self.c_uninit(&f);
                self.c_locks(&f);
                self.c_syntax(&f);
                self.c_fast(&f);
                self.c_shape(&f);
            }
        }
        self.c_types(root);
        self.c_file(root);
    }

    fn c_flow(&mut self, n: Node<'a>) -> Option<CFn<'a>> {
        let body = field(n, "body")?;
        let d = field(n, "declarator")?;
        let mut fd = d;
        while fd.kind() != "function_declarator" {
            fd = field(fd, "declarator").or_else(|| named(fd).into_iter().find(|c| c.kind().ends_with("declarator")))?;
        }
        let mut f = CFn {
            node: n,
            body,
            name: decl_name(field(fd, "declarator")?).map(|x| tail(self.t(x))).unwrap_or(""),
            ret_ref: d.kind() == "reference_declarator",
            ret_ptr: d.kind() == "pointer_declarator",
            flow: Flow::new(),
            vars: FxHashMap::default(),
            calls: vec![],
        };
        for p in field(fd, "parameters").map(named).unwrap_or_default() {
            let (Some(t), Some(d)) = (field(p, "type"), field(p, "declarator")) else { continue };
            let Some(id) = decl_name(d) else { continue };
            let ptr = kind_in(d, "pointer_declarator") || kind_in(d, "array_declarator");
            let konst = named(p).iter().any(|q| q.kind() == "type_qualifier" && self.t(*q) == "const");
            let v = Var { ty: self.t(t), ptr, refr: kind_in(d, "reference_declarator"), dims: vec![], stat: false, param: true, konst, init: None };
            f.vars.insert(self.t(id), v);
            f.flow.push(self.t(id), Role::Assign, line(p), 0, "param", None);
        }
        for c in named(body) {
            f.go(self, c, 0);
        }
        let nulls = f.flow.evs.iter().filter(|e| e.role == Role::Exit && !f.flow.in_lambda(e.branch));
        let (mut null, mut value) = (false, false);
        for t in nulls.filter_map(|e| e.val).map(|v| self.t(v)) {
            match t {
                "NULL" | "nullptr" => null = true,
                _ => value = true,
            }
        }
        if f.ret_ptr && null && value {
            self.nullable.push(line(n));
        }
        Some(f)
    }

    /// 널일 수 있는 값을 돌려주는 식인가. (설명, 단계, 프로젝트 함수라면 그 이름)
    fn c_may_null(&self, f: &CFn<'a>, v: Node<'a>) -> Option<(String, u8, Option<String>)> {
        let v = strip(v);
        if v.kind() == "new_expression" {
            return self.t(v).contains("nothrow").then(|| ("new (std::nothrow)".into(), 2, None));
        }
        if v.kind() != "call_expression" {
            return None;
        }
        let fun = field(v, "function")?;
        let full = self.t(fun);
        let name = tail(full);
        if full.starts_with("dynamic_cast<") {
            return full.contains('*').then(|| ("dynamic_cast".into(), 3, None));
        }
        if fun.kind() == "field_expression" {
            // 맵의 find 는 못 찾으면 end() 를 준다.
            return (name == "find" && args(v).len() == 1).then(|| ("find() 가 못 찾으면 end()".into(), 3, None));
        }
        if ALLOC.contains(&name) {
            return Some((format!("{name} 은 메모리가 모자라면 널"), 2, None));
        }
        if MAY_NULL.contains(&name) {
            return Some((format!("{name} 은 실패하면 널"), 3, None));
        }
        let known = NEEDS.contains(&name) || BORROWS.contains(&name) || f.vars.contains_key(name) || name.is_empty();
        (!known && fun.kind() == "identifier").then(|| (format!("{name} 은 널을 돌려주기도 함"), 3, Some(name.to_string())))
    }

    fn c_null(&mut self, f: &CFn<'a>) {
        let fl = &f.flow;
        for (i, e) in fl.evs.iter().enumerate() {
            if e.role == Role::Assign {
                let Some((why, sev, need)) = e.val.and_then(|v| self.c_may_null(f, v)) else { continue };
                // it->second 처럼 따라가는 반복자만 본다.
                for (_, u) in fl.after(i, e.name) {
                    let used = u.role == Role::Deref || (matches!(u.role, Role::Arg | Role::Free) && NEEDS.contains(&u.note));
                    if u.role == Role::Check || u.role == Role::Addr {
                        break;
                    }
                    if used {
                        if fl.dominates(e.branch, u.branch) {
                            self.spot_if(IssueKind::NullDeref, sev, u.line, format!("{} 을 확인하지 않고 씀. {why}", e.name), need);
                        }
                        break;
                    }
                }
            }
            // 이미 따라간 뒤에 널인지 확인한다.
            if e.role == Role::Deref && f.vars.get(e.name).is_some_and(|v| v.ptr) {
                let before = fl.evs[..i].iter().rev().take_while(|x| !Flow::resets(x, e.name)).any(|x| x.name == e.name && x.role != Role::Read);
                if before {
                    continue;
                }
                let late = fl.after(i, e.name).find(|(_, c)| c.role == Role::Check);
                if let Some((_, c)) = late.filter(|(_, c)| c.note == "널" && c.loops == e.loops && c.line > e.line && fl.dominates(e.branch, c.branch)) {
                    self.spot(IssueKind::NullDeref, 2, e.line, format!("{} 을 여기서 이미 썼는데 널 확인은 {}줄에 있음", e.name, c.line));
                }
            }
        }
    }

    fn c_lifetime(&mut self, f: &CFn<'a>) {
        let fl = &f.flow;
        for (i, e) in fl.evs.iter().enumerate() {
            match e.role {
                Role::Free => {
                    let base = e.name.split(['.', '-']).next().unwrap_or("");
                    // `s->buf` 는 s 를 받은 함수가 새로 채울 수 있다.
                    let refill = |j: usize| {
                        base != e.name && fl.evs[i + 1..j].iter().any(|x| x.name == base && matches!(x.role, Role::Arg | Role::Addr))
                    };
                    let hit = fl.after(i, e.name).find(|(_, u)| matches!(u.role, Role::Deref | Role::Arg | Role::Free | Role::Member | Role::Addr));
                    // if 안에서 해제하고 빠져나가지 않았는데, 그 if 뒤에서 조건 없이 다시 해제한다.
                    let falls = |u: &flow::Ev| {
                        let up = fl.branches[e.branch as usize].parent;
                        u.role == Role::Free && e.branch != 0 && fl.inside(u.branch, up) && fl.dominates(u.branch, up) && !leaves(f, e.line, u.line)
                    };
                    let Some((j, u)) = hit.filter(|(j, u)| u.role != Role::Addr && (fl.dominates(e.branch, u.branch) || falls(u)) && !refill(*j)) else { continue };
                    let what = if u.role == Role::Free {
                        format!("{} 을 {}줄에 이어 두 번 해제", e.name, e.line)
                    } else {
                        format!("{}줄에서 해제한 {} 을 다시 씀", e.line, e.name)
                    };
                    let _ = j;
                    self.spot(IssueKind::Lifetime, 3, u.line, what);
                }
                Role::Move => {
                    // `m[p->id()] = std::move(p);` 처럼 같은 문장 안에서는 아직 옮겨지지 않았다.
                    let hit = fl.after(i, e.name).find(|(_, u)| !matches!(u.role, Role::Check | Role::Addr) && u.line > e.line);
                    let refill = ["clear", "reset", "assign", "resize", "empty", "swap", "emplace"];
                    let Some((_, u)) = hit.filter(|(_, u)| fl.dominates(e.branch, u.branch) && !refill.contains(&u.note) && u.role != Role::Move) else { continue };
                    self.spot(IssueKind::Lifetime, 2, u.line, format!("{}줄에서 std::move 로 넘긴 {} 을 다시 씀", e.line, e.name));
                }
                Role::Exit if !fl.in_lambda(e.branch) => {
                    let Some(v) = e.val.map(strip).filter(|_| e.note.starts_with("return")) else { continue };
                    let local = |n: &str| f.vars.get(n).filter(|v| !v.param && !v.stat && !v.refr);
                    let t = self.t(v);
                    let bad = match v.kind() {
                        "pointer_expression" if t.starts_with('&') => local(t[1..].trim()).is_some_and(|v| !v.ptr || v.dims.is_empty()),
                        "identifier" => {
                            // `const T& f()` 가 지역 변수를 돌려주면 참조할 것이 없다.
                            let by_ref = f.ret_ref && local(t).is_some_and(|v| !v.ptr && v.dims.is_empty());
                            let array = |t: &str| local(t).is_some_and(|v| !v.dims.is_empty());
                            // `char *p = buf; return p;` 처럼 이름만 바꾼 것
                            let mut from = fl.evs[..i].iter().filter(|x| x.name == t && x.role == Role::Assign).peekable();
                            let alias = local(t).is_some_and(|v| v.ptr) && from.peek().is_some() && from.all(|x| x.val.map(strip).is_some_and(|v| v.kind() == "identifier" && array(self.t(v))));
                            by_ref || f.ret_ptr && (array(t) || alias)
                        }
                        "call_expression" => {
                            f.ret_ptr
                                && t.strip_suffix(".c_str()").or(t.strip_suffix(".data()")).is_some_and(|b| {
                                    local(b).is_some_and(|v| !v.ptr && matches!(tail(v.ty), "string" | "vector" | "array" | "wstring"))
                                })
                        }
                        _ => false,
                    };
                    if bad {
                        self.spot(IssueKind::Lifetime, 3, e.line, format!("함수가 끝나면 사라지는 지역 변수를 돌려줌: {t}"));
                    }
                }
                Role::Assign => {
                    // `const char *p = make().c_str();` 의 임시 문자열은 이 줄에서 사라진다.
                    let Some(v) = e.val.map(strip).filter(|v| v.kind() == "call_expression") else { continue };
                    let t = self.t(v);
                    let Some(fun) = field(v, "function").filter(|x| x.kind() == "field_expression" && t.ends_with(".c_str()")) else { continue };
                    let Some(o) = field(fun, "argument").map(strip) else { continue };
                    let o_text = self.t(o);
                    let temp = o.kind() == "binary_expression"
                        || (o.kind() == "call_expression"
                            && field(o, "function").is_some_and(|x| {
                                let name = tail(self.t(x));
                                // 이 파일에서 string 을 값으로 돌려주는 함수
                                matches!(name, "str" | "string" | "to_string" | "substr" | "getline") || self.file_has(&format!("string {name}("))
                            }));
                    if temp && f.vars.get(e.name).is_some_and(|v| v.ptr) {
                        self.spot(IssueKind::Lifetime, 3, e.line, format!("바로 사라지는 임시 문자열을 가리킴: {}", short(o_text)));
                    }
                }
                _ => {}
            }
        }
    }

    /// 어떤 길에서는 놓지 않고 떠나는 자원과 잠금
    fn c_leaks(&mut self, f: &CFn<'a>) {
        let fl = &f.flow;
        for (i, a) in fl.evs.iter().enumerate() {
            let lock = a.role == Role::Lock && a.note != "raii";
            let got = match a.role {
                Role::Assign => a.val.map(strip).and_then(|v| match v.kind() {
                    "new_expression" => Some("new"),
                    "call_expression" => field(v, "function")
                        .filter(|x| x.kind() == "identifier" || self.t(*x).starts_with("std::"))
                        .map(|x| tail(self.t(x)))
                        .filter(|n| ALLOC.contains(n) || matches!(*n, "fopen" | "popen" | "opendir" | "fdopen" | "socket" | "open")),
                    _ => None,
                }),
                Role::Lock if lock => Some("잠금"),
                _ => None,
            };
            let Some(got) = got else { continue };
            // 파일이나 소켓의 번호
            let fd = matches!(got, "socket" | "open");
            let own = lock || f.vars.get(a.name).is_some_and(|v| !v.param && !v.stat && !v.refr && if fd { v.ty == "int" && !v.ptr } else { v.ptr || v.ty == "auto" });
            // main 이 끝나면 운영체제가 모두 거둬 간다.
            if !own || fl.in_lambda(a.branch) || (f.name == "main" && !lock) {
                continue;
            }
            let end = fl.evs[i + 1..].iter().position(|e| Flow::resets(e, a.name)).map_or(fl.evs.len(), |p| p + i + 1);
            let span = &fl.evs[i + 1..end];
            let release = |e: &flow::Ev| e.name == a.name && e.role == if lock { Role::Unlock } else { Role::Free };
            // 다른 곳에 적어 두면 주인이 바뀐 것이다.
            let given = |e: &flow::Ev| {
                e.name == a.name
                    && (matches!(e.role, Role::Read | Role::Addr | Role::Move)
                        || (e.role == Role::Arg && !NEEDS.contains(&e.note) && !BORROWS.contains(&e.note)))
            };
            match span.iter().rposition(release) {
                None if lock || fd => {}
                None => {
                    let out = |e: &flow::Ev| e.role == Role::Exit && has_word(e.note, a.name);
                    if f.name != "main" && !span.iter().any(|e| given(e) || out(e)) && end == fl.evs.len() {
                        self.spot(IssueKind::LeakPath, 2, a.line, format!("{got} 으로 얻은 {} 을 놓는 코드가 없음", a.name));
                    }
                }
                Some(last) => {
                    for (j, x) in span[..last].iter().enumerate() {
                        if x.role != Role::Exit || x.note == "goto" || !fl.dominates(a.branch, x.branch) || has_word(x.note, a.name) {
                            continue;
                        }
                        let freed = span[..j].iter().any(|r| release(r) && fl.dominates(r.branch, x.branch));
                        let asked = if lock {
                            fl.guarded(a.branch, x.branch, a.name)
                        } else {
                            fl.asked(a.branch, x.branch, a.name, |f| NEEDS.contains(&f) || BORROWS.contains(&f))
                        };
                        let stored = !lock && span[..j].iter().any(|e| given(e) && e.role != Role::Arg && fl.dominates(e.branch, x.branch));
                        if freed || stored || asked || fl.in_lambda(x.branch) {
                            continue;
                        }
                        let what = if lock {
                            format!("{}줄에서 잡은 잠금 {} 을 풀지 않고 떠남", a.line, a.name)
                        } else {
                            format!("{}줄에서 {got} 으로 얻은 {} 을 놓지 않고 떠남", a.line, a.name)
                        };
                        self.spot(IssueKind::LeakPath, if lock { 3 } else { 2 }, x.line, what);
                        break;
                    }
                }
            }
        }
    }

    fn c_uninit(&mut self, f: &CFn<'a>) {
        let fl = &f.flow;
        for (i, d) in fl.evs.iter().enumerate().filter(|(_, e)| e.role == Role::Decl) {
            let Some((j, u)) = fl.evs.iter().enumerate().skip(i + 1).find(|(_, e)| e.name == d.name || e.name.strip_prefix(d.name).is_some_and(|r| r.starts_with('.'))) else { continue };
            let reads = match u.role {
                Role::Read | Role::Deref | Role::Check => true,
                Role::Arg => matches!(u.note, "printf" | "abs" | "sqrt" | "strlen" | "atoi" | "free"),
                _ => false,
            };
            if !reads || u.name != d.name || u.line == d.line {
                continue;
            }
            // 반복 안에서 읽고 뒤에서 채우는 것은 첫 바퀴를 따로 다룰 때 흔한 모양이다.
            let later = fl.evs[j + 1..].iter().any(|e| e.name == d.name && matches!(e.role, Role::Assign | Role::Addr) && e.loops > d.loops && e.line != u.line);
            if u.loops > d.loops && later {
                continue;
            }
            self.spot(IssueKind::Uninit, 3, u.line, format!("{} 은 {}줄에서 선언만 하고 값을 넣지 않았음", d.name, d.line));
        }
    }

    fn c_locks(&mut self, f: &CFn<'a>) {
        let fl = &f.flow;
        for (i, a) in fl.evs.iter().enumerate().filter(|(_, e)| e.role == Role::Lock) {
            // `std::unique_lock<std::mutex> lk(mu);` 이 적힌 줄
            burn_text(self.src.len());
            let decl = self.src.lines().nth(a.line as usize - 1).unwrap_or("");
            if a.note == "raii" && decl.contains("recursive") {
                self.out.reentrant.push(lock_name(a.name));
            }
            let held = |j: usize, br: u32| {
                if a.note == "raii" {
                    // 이름의 범위가 끝나면 풀린다.
                    // unique_lock 은 중간에 풀 수도 있다.
                    let opened = f.calls.iter().any(|c| c.2 > i && c.2 <= j && c.0.strip_suffix(".unlock").is_some_and(|g| decl.contains(&format!("{g}(")) || decl.contains(&format!("{g}{{"))));
                    fl.inside(a.branch, br) && !opened
                } else {
                    fl.dominates(a.branch, br) && !fl.evs[i + 1..j].iter().any(|e| e.role == Role::Unlock && e.name == a.name)
                }
            };
            let id = lock_name(a.name);
            self.out.locks.push((NONE, a.line, id.clone()));
            for (j, b) in fl.evs.iter().enumerate().skip(i + 1).filter(|(_, e)| e.role == Role::Lock && e.line > a.line) {
                if held(j, b.branch) {
                    self.hold(Held { sym: NONE, line: b.line, lock: id.clone(), call: false, what: lock_name(b.name) });
                }
            }
            for &(name, l, at, br) in f.calls.iter().filter(|c| c.2 > i) {
                if !held(at, br) || fl.in_lambda(br) != fl.in_lambda(a.branch) {
                    continue;
                }
                if SLOW.contains(&tail(name)) {
                    self.spot(IssueKind::LockHeld, 2, l, format!("{}줄에서 잡은 {id} 을 쥔 채 {} 를 부름", a.line, tail(name)));
                } else {
                    self.hold(Held { sym: NONE, line: l, lock: id.clone(), call: true, what: tail(name).to_string() });
                }
            }
        }
    }
}

/// `&this->m_lock` 과 `m_lock` 을 같은 잠금으로 본다.
pub fn lock_name(s: &str) -> String {
    s.trim_start_matches(['&', '*']).rsplit(['.', '>']).next().unwrap_or(s).trim().to_string()
}

pub fn short(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 48 { format!("{}…", one.chars().take(47).collect::<String>()) } else { one }
}

/// a 줄과 b 줄 사이에서 반복이나 함수를 떠나는가
fn leaves(f: &CFn, a: u32, b: u32) -> bool {
    let mut hit = false;
    visit(f.body, &mut |n| {
        hit |= matches!(n.kind(), "break_statement" | "continue_statement" | "goto_statement" | "return_statement" | "case_statement" | "else_clause") && (a..=b).contains(&line(n));
        !hit
    });
    hit
}
