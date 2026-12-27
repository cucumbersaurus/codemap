//! C, C++: 식과 문장의 모양에서 드러나는 결함과, 리눅스 같은 큰 C 프로젝트가 말리는 습관
use super::c::*;
use super::flow::Role;
use super::*;
use rustc_hash::FxHashSet;

/// (서식 문자열의 자리)
fn format_at(name: &str) -> Option<usize> {
    Some(match name {
        "printf" | "vprintf" | "wprintf" => 0,
        "fprintf" | "sprintf" | "syslog" | "dprintf" | "vfprintf" => 1,
        "snprintf" | "vsnprintf" => 2,
        _ => return None,
    })
}

fn op<'a>(ck: &Ck<'a>, n: Node<'a>) -> &'a str {
    field(n, "operator").map(|o| ck.t(o)).unwrap_or("")
}

/// 곱해지는 것들
fn factors<'a>(ck: &Ck<'a>, n: Node<'a>, out: &mut Vec<Node<'a>>) {
    let n = strip(n);
    if n.kind() == "binary_expression" && op(ck, n) == "*" {
        for s in [field(n, "left"), field(n, "right")].into_iter().flatten() {
            factors(ck, s, out);
        }
    } else {
        out.push(n);
    }
}

impl<'a> Ck<'a> {
    fn size_of(&self, f: &CFn<'a>, name: &str) -> Option<i64> {
        let v = f.vars.get(name)?;
        let elem = match v.ty.trim_start_matches("const ") {
            "char" | "unsigned char" | "signed char" | "uint8_t" | "int8_t" | "byte" | "bool" => 1,
            _ => return None,
        };
        (v.dims.len() == 1).then(|| int(v.dims[0]).map(|n| n * elem)).flatten()
    }

    pub fn c_syntax(&mut self, f: &CFn<'a>) {
        // `uint16_t n = blob.size();` 은 길면 조용히 잘린다.
        let mut cut = vec![];
        for e in f.flow.evs.iter().filter(|e| e.role == Role::Assign) {
            let (Some(v), Some(var)) = (e.val.map(strip), f.vars.get(e.name)) else { continue };
            let t = self.t(v);
            let len = v.kind() == "call_expression" && (t.starts_with("strlen(") || t.starts_with("std::strlen(") || t.ends_with(".size()") || t.ends_with(".length()") || t.ends_with("->size()"));
            let ty = var.ty.trim_start_matches("std::");
            if len && !var.ptr && matches!(ty, "uint8_t" | "int8_t" | "uint16_t" | "int16_t" | "short" | "unsigned short" | "unsigned char") {
                cut.push((e.line, format!("{} 이 {ty} 에 담기지 않으면 조용히 잘림", short(t))));
            }
        }
        for (l, w) in cut {
            self.spot(IssueKind::SizeMath, 2, l, w);
        }
        let nodes = flat(f.body, |_| true);
        let up = |i: usize| nodes.get(nodes[i].1).map(|x| x.0);
        let mut labels: FxHashMap<&str, u32> = FxHashMap::default();
        let mut ifdefs: Vec<u32> = vec![];
        for &(n, _) in &nodes {
            match n.kind() {
                "labeled_statement" => {
                    if let Some(l) = field(n, "label") {
                        labels.insert(self.t(l), line(n));
                    }
                }
                "preproc_if" | "preproc_ifdef" => ifdefs.push(line(n)),
                _ => {}
            }
        }
        if ifdefs.len() >= 3 {
            let (n, sev) = (ifdefs.len(), if ifdefs.len() >= 6 { 2 } else { 1 });
            for l in ifdefs {
                self.spot(IssueKind::IfdefInBody, sev, l, format!("함수 안에 조건부 컴파일이 {n}번"));
            }
        }
        // 이 함수에서 바깥 입력으로 채운 숫자
        let mut raw_num: FxHashSet<&str> = Default::default();
        for e in &f.flow.evs {
            if e.role == Role::Addr && e.note.ends_with("scanf") {
                raw_num.insert(e.name);
            }
            if let Some(v) = e.val.map(strip).filter(|v| e.role == Role::Assign && v.kind() == "call_expression") {
                if field(v, "function").is_some_and(|x| matches!(tail(self.t(x)), "atoi" | "atol" | "strtol" | "strtoul" | "stoi")) {
                    raw_num.insert(e.name);
                }
            }
        }
        for (at, &(n, _)) in nodes.iter().enumerate() {
            let l = line(n);
            match n.kind() {
                "call_expression" => self.c_call(f, n),
                "expression_statement" => self.c_ignored(n),
                "goto_statement" => {
                    let to = field(n, "label").and_then(|x| labels.get(self.t(x)).map(|at| (self.t(x), *at)));
                    if let Some((name, at)) = to.filter(|t| t.1 < l) {
                        self.spot(IssueKind::JumpBack, 1, l, format!("goto {name} 이 {at}줄로 되돌아감"));
                    }
                }
                "switch_statement" => self.c_switch(n),
                "if_statement" => {
                    let empty = field(n, "consequence").is_some_and(|b| b.kind() == "expression_statement" && self.t(b) == ";");
                    if empty && field(n, "alternative").is_none() {
                        self.spot(IssueKind::OddCondition, 3, l, "if 바로 뒤의 ; 때문에 아래 문장이 조건과 관계없이 돎");
                    }
                }
                // `while (바쁨);` 은 흔한 기다림이다. 바로 뒤가 본문처럼 들여 쓰여 있거나 블록일 때만 실수로 본다.
                "while_statement" => {
                    let empty = field(n, "body").is_some_and(|b| self.t(b) == ";");
                    let next = n.next_named_sibling().filter(|x| x.kind() != "comment").or_else(|| n.next_named_sibling().and_then(|x| x.next_named_sibling()));
                    let meant = next.is_some_and(|x| x.kind() == "compound_statement" || (line(x) > l && x.start_position().column > n.start_position().column));
                    if empty && meant {
                        self.spot(IssueKind::OddCondition, 3, l, "while 바로 뒤의 ; 때문에 아래 문장이 반복되지 않음");
                    }
                }
                "condition_clause" => self.c_assign_cond(n),
                "parenthesized_expression" if !self.cpp() && up(at).is_some_and(|p| matches!(p.kind(), "if_statement" | "while_statement")) => {
                    self.c_assign_cond(n)
                }
                "binary_expression" => self.c_binary(f, n),
                "for_statement" => self.c_bound_loop(f, n),
                "subscript_expression" => {
                    let (Some(a), Some(i)) = (field(n, "argument"), self.index(n)) else { continue };
                    if a.kind() != "identifier" {
                        continue;
                    }
                    let name = self.t(a);
                    let Some(v) = f.vars.get(name).filter(|v| !v.dims.is_empty()) else { continue };
                    let ix = self.t(i);
                    if let (Some(k), Some(max)) = (int(ix), int(v.dims[0])) {
                        let addr = up(at).is_some_and(|p| p.kind() == "pointer_expression");
                        if k >= max && !addr {
                            self.spot(IssueKind::Bounds, 3, l, format!("{name} 은 {max}칸인데 {k}번 칸을 만짐"));
                        }
                    }
                    if raw_num.contains(ix) && !f.flow.evs.iter().any(|e| e.name == ix && e.role == Role::Check && e.line <= l) {
                        self.spot(IssueKind::Bounds, 3, l, format!("밖에서 받은 {ix} 을 범위 확인 없이 {name} 의 첨자로 씀"));
                    }
                }
                "declaration" => self.c_vla(f, n),
                "number_literal" => self.c_number(n, at, &nodes),
                "cast_expression" => self.c_cast(f, n),
                _ => {}
            }
        }
    }

    fn index(&self, n: Node<'a>) -> Option<Node<'a>> {
        field(n, "index").or_else(|| field(n, "indices").and_then(|i| i.named_child(0)))
    }

    fn c_assign_cond(&mut self, n: Node<'a>) {
        let Some(v) = field(n, "value").or_else(|| n.named_child(0)) else { return };
        if v.kind() == "assignment_expression" && op(self, v) == "=" {
            self.spot(IssueKind::OddCondition, 3, line(v), format!("비교가 아니라 대입: {}", short(self.t(v))));
        }
    }

    fn c_binary(&mut self, f: &CFn<'a>, n: Node<'a>) {
        let (Some(a), Some(b)) = (field(n, "left"), field(n, "right")) else { return };
        let (o, l) = (op(self, n), line(n));
        let (ta, tb) = (self.t(a), self.t(b));
        if matches!(o, "==" | "!=") {
            for (s, x) in [(a, b), (b, a)] {
                let cstr = !self.cpp() || (x.kind() == "identifier" && f.vars.get(self.t(x)).is_some_and(|v| v.ptr && v.ty.ends_with("char")));
                if s.kind() == "string_literal" && x.kind() != "string_literal" && cstr {
                    self.spot(IssueKind::OddCondition, 3, l, "문자열의 내용이 아니라 주소를 비교");
                }
                // 0.1 은 이진수로 정확히 적을 수 없다.
                if s.kind() == "number_literal" && inexact(self.t(s)) && x.kind() != "number_literal" {
                    self.spot(IssueKind::OddCondition, if self.t(s).ends_with('f') { 1 } else { 2 }, l, format!("반올림이 섞이는 실수를 {o} 로 비교: {}", short(self.t(n))));
                }
            }
        }
        let same = ta == tb && !ta.contains('(') && a.kind() != "number_literal";
        if same && matches!(o, "==" | "&&" | "||" | "<" | ">" | "-") && !(o == "==" && f.vars.get(ta).is_some_and(|v| matches!(v.ty, "float" | "double"))) {
            self.spot(IssueKind::OddCondition, 2, l, format!("양쪽이 같은 식: {}", short(self.t(n))));
        }
        if matches!(o, "&" | "|") && b.kind() == "binary_expression" && matches!(op(self, b), "==" | "!=") {
            self.spot(IssueKind::OddCondition, 3, l, format!("== 가 {o} 보다 먼저 묶임: {}", short(self.t(n))));
        }
        let unsigned = |t: &str| f.vars.get(t).is_some_and(|v| !v.ptr && (v.ty.starts_with("unsigned") || v.ty.starts_with("uint") || v.ty == "size_t"));
        if o == ">=" && tb == "0" && unsigned(ta) {
            self.spot(IssueKind::SizeMath, 3, l, format!("{ta} 은 부호 없는 수라 늘 0 이상이어서 조건이 거짓이 되지 않음"));
        }
        // 비어 있으면 size() - 1 이 아주 큰 수가 된다.
        if matches!(o, "<" | "<=") && b.kind() == "binary_expression" && op(self, b) == "-" {
            let Some(s) = field(b, "left").map(|x| self.t(x)).filter(|t| t.ends_with(".size()") || t.ends_with("->size()")) else { return };
            let base = s.trim_end_matches("size()").trim_end_matches(['.', '>', '-']);
            let guard = self.t(f.body).contains(&format!("{base}.empty()")) || f.flow.checked(base);
            if !guard && !ta.starts_with("(int)") && !f.vars.get(ta).is_some_and(|v| v.ty == "int") {
                self.spot(IssueKind::SizeMath, 2, l, format!("{base} 이 비어 있으면 size() - 1 이 아주 큰 수가 됨"));
            }
        }
    }

    fn c_vla(&mut self, f: &CFn<'a>, n: Node<'a>) {
        for d in fields(n, "declarator") {
            let mut c = d;
            while c.kind() != "array_declarator" {
                match field(c, "declarator") {
                    Some(x) => c = x,
                    None => break,
                }
            }
            let Some(s) = field(c, "size").filter(|s| c.kind() == "array_declarator" && s.kind() == "identifier") else { continue };
            let name = self.t(s);
            if f.vars.get(name).is_some_and(|v| !v.konst || v.param) && !constant(name) {
                self.spot(IssueKind::Bounds, 2, line(n), format!("스택 배열의 크기를 실행 중에 정함: [{name}]. 큰 값이면 스택이 넘침"));
            }
        }
    }

    /// `for (i = 0; i <= N; i++) a[i]` 에서 a 가 N 칸일 때
    /// name 이 max 칸짜리 배열인가. 파일 바깥에 선언한 배열도 본다.
    fn dim(&self, f: &CFn<'a>, name: &str, max: &str) -> bool {
        match f.vars.get(name) {
            Some(v) => v.dims.first().is_some_and(|d| *d == max),
            None => {
                let decl = format!(" {name}[{max}]");
                burn_text(self.src.len());
                self.src.match_indices(&decl).any(|(i, _)| {
                    let next = self.src[i + decl.len()..].trim_start();
                    let head = self.src[..i].rsplit('\n').next().unwrap_or("");
                    (next.starts_with(';') || next.starts_with('=')) && head.starts_with(|c: char| c.is_alphabetic() || c == '_')
                })
            }
        }
    }

    fn c_bound_loop(&mut self, f: &CFn<'a>, n: Node<'a>) {
        let (Some(c), Some(body)) = (field(n, "condition"), field(n, "body")) else { return };
        if c.kind() != "binary_expression" || op(self, c) != "<=" {
            return;
        }
        let (Some(i), Some(max)) = (field(c, "left").map(|x| self.t(x)), field(c, "right").map(|x| self.t(x))) else { return };
        let mut hit = None;
        visit(body, &mut |x| {
            if x.kind() == "subscript_expression" {
                let (Some(a), Some(ix)) = (field(x, "argument"), self.index(x)) else { return true };
                if self.t(ix) == i && self.dim(f, self.t(a), max) {
                    hit = hit.or(Some((line(x), self.t(a))));
                }
            }
            true
        });
        if let Some((l, a)) = hit {
            self.spot(IssueKind::Bounds, 3, l, format!("{a} 은 {max}칸인데 <= 로 돌아 한 칸을 넘어감"));
        }
    }

    fn c_call(&mut self, f: &CFn<'a>, n: Node<'a>) {
        let Some(fun) = field(n, "function").filter(|x| x.kind() != "field_expression") else { return };
        let name = tail(self.t(fun));
        let list = args(n);
        let l = line(n);
        let src = self.src;
        let text = |i: usize| list.get(i).map(|a| &src[a.byte_range()]).unwrap_or("");
        let is_array = |t: &str| f.vars.get(t).is_some_and(|v| !v.dims.is_empty());

        if let Some(at) = format_at(name).filter(|at| !name.starts_with('v') && *at < list.len()) {
            let a = strip(list[at]);
            let t = self.t(a);
            let text_of = t.strip_suffix(".c_str()").or(t.strip_suffix(".data()"));
            let fixed = (!matches!(a.kind(), "identifier" | "subscript_expression" | "field_expression") && text_of.is_none_or(constant))
                || constant(t)
                || f.vars.get(t).is_some_and(|v| v.init.is_some_and(|i| i.kind() == "string_literal") || (v.param && has_word("fmt format", t)));
            if !fixed && list.len() == at + 1 {
                self.spot(IssueKind::FormatString, 3, l, format!("{name} 의 서식 자리에 값을 바로 넣음: {t}"));
            }
        }

        // 크기를 재지 않는 복사
        let dst = text(0);
        match name {
            "gets" => self.spot(IssueKind::Bounds, 3, l, "gets 는 길이를 막을 방법이 없음"),
            "strcpy" | "strcat" | "stpcpy" | "wcscpy" => {
                let lit = list.get(1).filter(|a| a.kind() == "string_literal").map(|a| self.t(*a).len() as i64 - 1);
                let fits = lit.is_some_and(|n| name == "strcpy" && self.size_of(f, dst).is_some_and(|m| n <= m));
                // `out = malloc(strlen(s) + 1); strcpy(out, s);` 는 길이를 재고 잡았다.
                let from = text(1);
                let sized = f.flow.evs.iter().filter(|e| e.name == dst && e.line <= l).filter_map(|e| e.val).any(|v| {
                    let t = self.t(v).replace(' ', "");
                    t.contains(&format!("strlen({from})+")) || t.contains(&format!("+strlen({from})")) || t.contains(&format!("1+strlen({from})"))
                });
                // 짧은 글자를 크기를 아는 자리(매크로로 적은 크기)에 넣는 것은 거의 언제나 맞춰 둔 것이다.
                let short_lit = lit.is_some_and(|n| n <= 128) && f.vars.get(dst).is_some_and(|v| v.dims.first().is_some_and(|d| int(d).is_none()));
                if !fits && !sized && !short_lit {
                    let sev = if is_array(dst) && lit.is_none() { 3 } else { 2 };
                    self.spot(IssueKind::Bounds, sev, l, format!("{name}({}, …) 가 {} 의 크기를 확인하지 않음", short(dst), short(dst)));
                }
            }
            "sprintf" | "vsprintf" => {
                let fmt = text(1);
                if fmt.contains("%s") {
                    self.spot(IssueKind::Bounds, if is_array(dst) { 3 } else { 2 }, l, format!("sprintf 의 %s 가 {} 의 크기를 넘을 수 있음", short(dst)));
                }
            }
            "scanf" | "sscanf" | "fscanf" => {
                let fmt = text(if name == "scanf" { 0 } else { 1 });
                if fmt.contains("%s") {
                    self.spot(IssueKind::Bounds, 3, l, format!("{name} 의 %s 에 최대 길이가 없음"));
                }
            }
            "memcpy" | "memmove" | "recv" | "read" | "fread" | "fgets" => {
                let (d, len) = match name {
                    "recv" | "read" => (text(1), text(2)),
                    "fread" => (dst, text(2)),
                    "fgets" => (dst, text(1)),
                    _ => (dst, text(2)),
                };
                if let (Some(k), Some(max)) = (int(len), self.size_of(f, d)) {
                    if k > max {
                        self.spot(IssueKind::Bounds, 3, l, format!("{d} 은 {max}바이트인데 {k}바이트를 채움"));
                    }
                }
                let free_len = f.vars.get(len).is_some_and(|v| !v.konst) && !f.flow.evs.iter().any(|e| e.name == len && e.role == Role::Check);
                if name.starts_with("mem") && is_array(d) && free_len {
                    self.spot(IssueKind::Bounds, 2, l, format!("길이 {len} 을 확인하지 않고 고정 배열 {d} 에 복사"));
                }
                // recv 가 버퍼를 꽉 채우면 buf[n] 은 한 칸 밖이다.
                if matches!(name, "recv" | "read") && len == format!("sizeof({d})") {
                    let into = f.flow.evs.iter().find(|e| e.role == Role::Assign && e.val.map(strip).is_some_and(|v| v.id() == n.id())).map(|e| e.name);
                    if let Some(v) = into {
                        let want = format!("{d}[{v}]");
                        let mut at = None;
                        visit(f.body, &mut |x| {
                            if x.kind() == "assignment_expression" && field(x, "left").is_some_and(|y| self.t(y) == want) {
                                at = at.or(Some(line(x)));
                            }
                            true
                        });
                        if let Some(at) = at {
                            self.spot(IssueKind::Bounds, 3, at, format!("버퍼가 꽉 차면 {want} 은 한 칸 밖. sizeof({d}) - 1 만 받아야 함"));
                        }
                    }
                }
            }
            _ => {}
        }

        // 크기 계산
        let size = match name {
            "malloc" | "alloca" | "pvPortMalloc" | "kmalloc" | "heap_caps_malloc" => list.first(),
            "realloc" => list.get(1),
            _ => None,
        };
        if let Some(&s) = size {
            let s = strip(s);
            let st = self.t(s);
            if s.kind() == "call_expression" && st.starts_with("strlen(") {
                self.spot(IssueKind::SizeMath, 3, l, format!("끝의 0 이 들어갈 자리가 없음: {}", short(self.t(n))));
            }
            // `n = strlen(s); p = malloc(n);`
            let last = f.flow.evs.iter().rfind(|e| e.name == st && e.role == Role::Assign && e.line < l);
            if s.kind() == "identifier" && last.and_then(|e| e.val).map(strip).is_some_and(|v| self.t(v).starts_with("strlen(") && v.kind() == "call_expression") {
                let body = self.t(f.body);
                let ends = body.contains("strcpy(") || body.contains(&format!("[{st}]"));
                self.spot(IssueKind::SizeMath, if ends { 3 } else { 1 }, l, format!("{st} 은 strlen 의 값이라 끝의 0 이 들어갈 자리가 없음"));
            }
            // `bytes = w * h * c; malloc(bytes)` 는 곱이 적힌 줄을 본다.
            let made = last.and_then(|e| e.val.map(|v| (strip(v), e.line))).filter(|(v, _)| s.kind() == "identifier" && v.kind() == "binary_expression" && op(self, *v) == "*");
            let (s, st, l) = made.map_or((s, st, l), |(v, at)| (v, self.t(v), at));
            let mut fs = vec![];
            factors(self, s, &mut fs);
            let run: Vec<&str> = fs
                .iter()
                .filter(|x| matches!(x.kind(), "identifier" | "field_expression"))
                .map(|x| self.t(*x))
                .filter(|t| !constant(t) && !f.vars.get(t).is_some_and(|v| v.konst && !v.param))
                .collect();
            let seen = |t: &&str| f.flow.evs.iter().any(|e| e.name == *t && e.role == Role::Check && e.line <= l);
            if fs.len() >= 2 && !run.is_empty() && !run.iter().all(seen) {
                // 인자 둘 이상을 곱하면 32비트에서 넘치기 쉽다.
                let sev = if run.len() >= 2 { 2 } else { 1 };
                self.spot(IssueKind::SizeMath, sev, l, format!("{name} 의 크기를 곱으로 구함: {}. 넘치면 작은 버퍼가 잡힘", short(st)));
            }
            if name == "alloca" && fs.iter().any(|x| x.kind() == "identifier" && !constant(self.t(*x))) {
                self.spot(IssueKind::Bounds, 2, l, format!("스택에서 실행 중에 정한 크기를 잡음: {}", short(self.t(n))));
            }
        }
        let by = match name {
            "memset" | "memcpy" | "memmove" | "strncpy" | "strncat" | "recv" | "read" => Some((if matches!(name, "recv" | "read") { 1 } else { 0 }, 2)),
            "snprintf" | "fgets" | "strlcpy" => Some((0, if name == "strlcpy" { 2 } else { 1 })),
            _ => None,
        };
        if let Some((d, s)) = by {
            let (d, s) = (text(d), text(s));
            let whole = s.strip_prefix("sizeof").map(|x| x.trim().trim_start_matches('(').trim_end_matches(')').trim());
            if whole == Some(d) && f.vars.get(d).is_some_and(|v| v.ptr && v.dims.is_empty()) {
                self.spot(IssueKind::SizeMath, 3, l, format!("sizeof({d}) 는 가리키는 버퍼가 아니라 포인터의 크기"));
            }
        }
        if name == "rand" || name == "random" {
            let near = [f.name, f.flow.evs.iter().find(|e| e.role == Role::Assign && e.line == l).map(|e| e.name).unwrap_or("")];
            if near.iter().any(|s| text::secret_name(s)) {
                self.spot(IssueKind::WeakSecurity, 3, l, format!("{name} 은 다음 값을 짐작할 수 있어 비밀값에 쓰면 안 됨"));
            }
        }
        if matches!(name, "MD5" | "MD5_Init" | "SHA1" | "SHA1_Init" | "DES_set_key" | "EVP_md5" | "EVP_des_ecb" | "EVP_aes_128_ecb" | "EVP_aes_256_ecb") {
            self.spot(IssueKind::WeakSecurity, 2, l, format!("{name}: 이미 깨졌거나 무늬가 남는 암호 방식"));
        }
        if matches!(name, "mktemp" | "tmpnam" | "tempnam") {
            self.spot(IssueKind::WeakSecurity, 2, l, format!("{name}: 이름을 짓고 여는 사이에 다른 프로그램이 끼어들 수 있음"));
        }
        if name == "signal" && list.len() == 2 {
            self.out.handlers.push(text(1).to_string());
        }
        if name == "attachInterrupt" {
            self.out.handlers.push(text(1).to_string());
        }
        if name == "assert" {
            let side = list.first().is_some_and(|a| {
                let mut hit = false;
                visit(*a, &mut |x| {
                    hit |= matches!(x.kind(), "assignment_expression" | "update_expression");
                    !hit
                });
                hit
            });
            if side {
                self.spot(IssueKind::IgnoredResult, 3, l, "assert 안에서 값을 바꿈. NDEBUG 로 빌드하면 통째로 사라짐");
            }
        }
    }

    fn c_ignored(&mut self, n: Node<'a>) {
        let Some(x) = n.named_child(0) else { return };
        if x.kind() == "assignment_expression" {
            // p = realloc(p, n) 이 실패하면 옛 블록의 주소를 잃는다.
            let (Some(l), Some(r)) = (field(x, "left"), field(x, "right").map(strip)) else { return };
            if r.kind() == "call_expression" && field(r, "function").is_some_and(|f| self.t(f) == "realloc") && args(r).first().is_some_and(|a| self.t(*a) == self.t(l)) {
                self.spot(IssueKind::IgnoredResult, 2, line(x), format!("realloc 이 실패하면 {} 이 널이 되어 옛 메모리를 잃음", short(self.t(l))));
            }
            return;
        }
        if x.kind() != "call_expression" {
            return;
        }
        let Some(f) = field(x, "function").filter(|f| f.kind() == "identifier") else { return };
        let (sev, why) = match self.t(f) {
            "scanf" | "fscanf" | "sscanf" => (2, "읽지 못하면 변수가 옛 값 그대로 남음"),
            "fread" | "read" | "recv" => (2, "덜 읽었거나 실패한 것을 알 수 없음"),
            "setuid" | "setgid" | "seteuid" | "setegid" | "setgroups" | "chroot" => (3, "실패하면 권한을 내려놓지 못한 채 계속 돎"),
            "realloc" => (3, "새 주소를 버림"),
            "chdir" | "ftruncate" | "mkstemp" => (1, "실패를 알 수 없음"),
            "pthread_create" | "pthread_mutex_init" | "cudaMalloc" => (1, "실패하면 뒤에서 이상하게 죽음"),
            _ => return,
        };
        self.spot(IssueKind::IgnoredResult, sev, line(x), format!("{} 의 결과를 버림. {why}", self.t(f)));
    }

    fn c_switch(&mut self, n: Node<'a>) {
        let Some(body) = field(n, "body") else { return };
        let cases: Vec<Node> = named(body).into_iter().filter(|c| c.kind() == "case_statement").collect();
        let labels: Vec<String> = cases.iter().filter_map(|c| field(*c, "value")).map(|v| tail(self.t(v)).trim_matches(['(', ')']).to_string()).collect();
        self.out.switches.push((NONE, line(n), labels));
        for (i, c) in cases.iter().enumerate() {
            if i + 1 == cases.len() {
                break;
            }
            let value = field(*c, "value").map(|v| v.id());
            let body: Vec<Node> = named(*c).into_iter().filter(|x| Some(x.id()) != value && x.kind() != "comment").collect();
            let Some(&last) = body.last() else { continue };
            // 다음 case 앞에 일부러 이어진다고 적어 둔 것
            let gap: String = self.src[last.start_byte()..cases[i + 1].start_byte()].lines().map(|l| l.split("기대:").next().unwrap_or("")).collect::<Vec<_>>().join("\n").to_ascii_lowercase();
            if gap.contains("fall") || gap.contains("no break") || gap.contains("이어") || self.leaves(last) {
                continue;
            }
            let next = field(cases[i + 1], "value").map(|v| self.t(v)).unwrap_or("default");
            self.spot(IssueKind::Fallthrough, 2, line(last), format!("break 가 없어 {next} 까지 이어서 돎"));
        }
    }

    /// 이 문장을 지나면 뒤로 이어지지 않는가
    fn leaves(&self, n: Node<'a>) -> bool {
        match n.kind() {
            "break_statement" | "return_statement" | "continue_statement" | "goto_statement" | "throw_statement" | "attributed_statement" => true,
            "compound_statement" => named(n).into_iter().rfind(|c| c.kind() != "comment").is_some_and(|c| self.leaves(c)),
            "if_statement" => {
                let alt = field(n, "alternative").map(|a| if a.kind() == "else_clause" { a.named_child(0).unwrap_or(a) } else { a });
                field(n, "consequence").is_some_and(|c| self.leaves(c)) && alt.is_some_and(|a| self.leaves(a))
            }
            "while_statement" | "for_statement" => field(n, "condition").is_none_or(|c| matches!(self.t(c).trim_matches(['(', ')']), "1" | "true")),
            "do_statement" => field(n, "body").is_some_and(|c| self.leaves(c)),
            "expression_statement" => n.named_child(0).is_none_or(|c| {
                let t = self.t(c);
                let f = tail(t.split('(').next().unwrap_or(""));
                // 이름이 대문자인 것은 매크로라 무엇을 하는지 알 수 없다.
                matches!(f, "exit" | "abort" | "_exit" | "longjmp" | "unreachable" | "__builtin_unreachable" | "usage" | "fallthrough" | "fatal" | "die" | "panic")
                    || (c.kind() == "call_expression" && constant(f))
                    || (c.kind() == "identifier" && (constant(t) || t == "fallthrough"))
            }),
            "preproc_if" | "preproc_ifdef" => true,
            _ => false,
        }
    }

    fn c_number(&mut self, n: Node<'a>, at: usize, nodes: &[(Node<'a>, usize)]) {
        let t = self.t(n);
        // 표를 채우는 값이나 이름을 붙이는 자리는 뺀다.
        let mut p = nodes[at].1;
        for _ in 0..4 {
            let Some(&(x, next)) = nodes.get(p) else { break };
            match x.kind() {
                "initializer_list" | "enumerator" | "array_declarator" | "case_statement" => return,
                "declaration" => {
                    if self.t(x).starts_with("const") || self.t(x).starts_with("static const") || self.t(x).contains("constexpr") {
                        return;
                    }
                    break;
                }
                "expression_statement" | "return_statement" => break,
                _ => {}
            }
            p = next;
        }
        self.number(t, line(n));
    }

    /// 바이트 버퍼를 더 넓은 타입으로 바로 읽는다.
    fn c_cast(&mut self, f: &CFn<'a>, n: Node<'a>) {
        let (Some(t), Some(v)) = (field(n, "type"), field(n, "value")) else { return };
        self.narrow_ptr(f, self.t(t), v, line(n));
    }

    pub fn narrow_ptr(&mut self, f: &CFn<'a>, ty: &str, v: Node<'a>, l: u32) {
        let Some(base) = ty.trim().strip_suffix('*') else { return };
        let base = base.trim().trim_start_matches("const ").trim_start_matches("volatile ").trim();
        let wide = matches!(base, "uint16_t" | "int16_t" | "uint32_t" | "int32_t" | "uint64_t" | "int64_t" | "float" | "double" | "int" | "long" | "short" | "unsigned" | "unsigned int");
        if !wide {
            return;
        }
        let v = strip(v);
        // `&buf[1]`, `buf + 1`, `buf`
        let (root, moved) = match v.kind() {
            "identifier" => (Some(v), false),
            "binary_expression" => (field(v, "left").map(strip), true),
            "pointer_expression" => (field(v, "argument").filter(|a| a.kind() == "subscript_expression").and_then(|a| field(a, "argument")), true),
            _ => (None, false),
        };
        let Some(name) = root.filter(|r| r.kind() == "identifier").map(|r| self.t(r)) else { return };
        let Some(var) = f.vars.get(name) else { return };
        // 버퍼의 맨 앞은 대개 맞춰져 있다. 옮긴 거리가 크기의 배수로 보이면 괜찮다.
        let size = match base {
            "uint16_t" | "int16_t" | "short" => 2,
            "uint64_t" | "int64_t" | "double" | "long" => 8,
            _ => 4,
        };
        let by = match v.kind() {
            "binary_expression" => field(v, "right").map(|r| self.t(r)),
            "pointer_expression" => field(v, "argument").and_then(|a| field(a, "indices")).and_then(|i| i.named_child(0)).map(|r| self.t(r)),
            _ => None,
        }
        .unwrap_or("0");
        let known = int(by.trim_start_matches('(').trim_end_matches(')'));
        if !moved || known.is_some_and(|n| n % size == 0) || by.contains("sizeof") || by.contains('~') || by.contains("lign") || by.contains(&format!("* {size}")) || by.contains(&format!("{size} *")) {
            return;
        }
        let sev = if known.is_some() { 2 } else { 1 };
        let bytes = matches!(var.ty.trim_start_matches("const ").trim_start_matches("unsigned ").trim_start_matches("signed "), "char" | "uint8_t" | "int8_t" | "byte" | "BYTE");
        if bytes && (var.ptr || !var.dims.is_empty()) && moved {
            self.spot(IssueKind::Alignment, sev, l, format!("바이트 버퍼 {name} 을 {base} 로 바로 읽음. 주소가 맞지 않을 수 있음"));
        }
    }

    pub fn c_shape(&mut self, f: &CFn<'a>) {
        // 이름만으로는 무엇인지 알 수 없는 참거짓 인자
        let bools: Vec<&str> = f.vars.iter().filter(|(_, v)| v.param && !v.ptr && !v.refr && matches!(v.ty, "bool" | "BOOL" | "_Bool")).map(|x| *x.0).collect();
        self.bools(bools, line(f.node));
    }

    pub fn bools(&mut self, mut v: Vec<&str>, l: u32) {
        if v.len() >= 3 {
            v.sort_unstable();
            self.spot(IssueKind::BoolParams, if v.len() >= 4 { 2 } else { 1 }, l, format!("참거짓 인자 {}개: {}", v.len(), v.join(", ")));
        }
    }

    pub fn c_file(&mut self, root: Node<'a>) {
        let header = [".h", ".hpp", ".hh", ".hxx", ".cuh"].iter().any(|e| self.name.ends_with(e));
        // 여기서 따질 것은 함수 밖에 있다.
        let nodes = flat(root, |n| n.kind() != "compound_statement");
        for &(n, _) in &nodes {
            match n.kind() {
                "preproc_function_def" => self.c_macro(n),
                "preproc_def" => {
                    let v = field(n, "value").map(|v| self.t(v).trim()).unwrap_or("");
                    let v = v.split("//").next().unwrap_or("").split("/*").next().unwrap_or("").trim();
                    let bare = !v.starts_with(['(', '"', '\'', '{', '-']) && !v.contains([';', '{', '(', '"']);
                    if bare && [" + ", " - ", " | ", " << ", "+"].iter().any(|o| v.contains(o)) && v.starts_with(|c: char| c.is_alphanumeric()) {
                        let name = field(n, "name").map(|x| self.t(x)).unwrap_or("");
                        self.spot(IssueKind::MacroTrap, 2, line(n), format!("{name} 을 괄호로 감싸지 않아 곱하면 값이 달라짐: {v}"));
                    }
                }
                "type_definition" => {
                    for d in fields(n, "declarator") {
                        if d.kind() == "pointer_declarator" && !kind_in(d, "function_declarator") {
                            let name = decl_name(d).map(|x| self.t(x)).unwrap_or("");
                            // 이름이 스스로 포인터라고 말하면 숨은 것이 아니다.
                            let low = name.to_lowercase();
                            if ["ptr", "pointer", "iterator", "handle"].iter().any(|k| low.contains(k)) {
                                continue;
                            }
                            self.spot(IssueKind::HiddenPointer, 1, line(n), format!("{name} 이라는 이름에서 포인터인 것이 보이지 않음"));
                        }
                    }
                }
                _ => {}
            }
        }
        if header {
            self.c_header(root, &nodes);
        }
    }

    fn c_macro(&mut self, n: Node<'a>) {
        let name = field(n, "name").map(|x| self.t(x)).unwrap_or("");
        let v = field(n, "value").map(|x| self.t(x)).unwrap_or("").replace("\\\n", " ");
        let v = v.trim();
        let l = line(n);
        if has_word(v, "return") || has_word(v, "goto") {
            self.spot(IssueKind::MacroTrap, 2, l, format!("{name} 안에서 return 이나 goto 를 해, 부르는 쪽에서는 떠나는 것이 보이지 않음"));
        }
        let inner = v.trim_end_matches(';').trim();
        if inner.contains(';') && !inner.starts_with("do") && !inner.starts_with("({") && !inner.starts_with("for") && !v.contains("#") && !inner.starts_with('{') {
            self.spot(IssueKind::MacroTrap, 2, l, format!("{name} 이 여러 문장인데 do {{ … }} while (0) 로 묶지 않아, 중괄호 없는 if 뒤에서 첫 문장만 조건을 따름"));
        }
        let expr = !v.contains([';', '{']) && !v.contains('#') && !v.contains("__VA_ARGS__");
        if !expr {
            return;
        }
        let params: Vec<&str> = field(n, "parameters").map(named).unwrap_or_default().iter().map(|p| self.t(*p)).collect();
        let b: Vec<char> = v.chars().collect();
        let mut twice = vec![];
        for p in params {
            let (mut count, mut open) = (0, false);
            let pc: Vec<char> = p.chars().collect();
            let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
            for i in 0..b.len().saturating_sub(pc.len() - 1) {
                if b[i..i + pc.len()] != pc[..] || (i > 0 && word(b.get(i - 1))) || word(b.get(i + pc.len())) {
                    continue;
                }
                let before = b[..i].iter().rev().find(|c| !c.is_whitespace()).copied();
                let after = b[i + pc.len()..].iter().find(|c| !c.is_whitespace()).copied();
                // `X(16) X(17)` 은 인자로 받은 매크로를 부르는 것이다.
                if after == Some('(') && before != Some('(') {
                    continue;
                }
                let sizeof = v[..].contains(&format!("sizeof({p})")) || v.contains(&format!("sizeof(*({p}))"));
                count += !sizeof as u32;
                let sign = |c: Option<char>| c.is_some_and(|c| "*/%+-<>&|^".contains(c));
                let member = after == Some('-') && b[i + pc.len()..].iter().collect::<String>().trim_start().starts_with("->");
                open |= (sign(before) || sign(after)) && !member;
            }
            if open {
                self.spot(IssueKind::MacroTrap, 2, l, format!("{name} 의 인자 {p} 를 괄호로 감싸지 않아 a + b 를 넘기면 셈이 달라짐"));
            } else if count >= 2 {
                twice.push(p);
            }
        }
        if !twice.is_empty() {
            self.spot(IssueKind::MacroTrap, 1, l, format!("{name} 이 인자 {} 를 두 번 셈해 i++ 나 함수 호출을 넘기면 두 번 돎", twice.join(", ")));
        }
    }

    fn c_header(&mut self, root: Node<'a>, nodes: &[(Node<'a>, usize)]) {
        let guard = self.file_says("#pragma once")
            || named(root).into_iter().find(|n| n.kind() != "comment").is_some_and(|n| matches!(n.kind(), "preproc_ifdef" | "preproc_if"));
        if !guard && !nodes.iter().all(|n| matches!(n.0.kind(), "comment" | "translation_unit")) {
            self.spot(IssueKind::HeaderHygiene, 2, 1, "두 번 끼워 넣는 것을 막는 표시가 없음 (#pragma once 나 include guard)");
        }
        for &(n, up) in nodes {
            let top = {
                // 파일 바로 아래이거나 이름공간 안
                let mut p = up;
                loop {
                    match nodes.get(p).map(|x| x.0.kind()) {
                        None | Some("translation_unit") => break true,
                        Some("preproc_ifdef" | "preproc_if" | "preproc_else" | "preproc_elif" | "namespace_definition" | "declaration_list" | "linkage_specification") => {}
                        _ => break false,
                    }
                    p = nodes[p].1;
                }
            };
            if !top {
                continue;
            }
            let (t, l) = (self.t(n), line(n));
            let quiet = ["static", "inline", "extern", "constexpr", "template", "const ", "typedef", "friend", "consteval"];
            match n.kind() {
                "using_declaration" if t.starts_with("using namespace") => {
                    self.spot(IssueKind::HeaderHygiene, 2, l, format!("{} 가 이 헤더를 쓰는 모든 파일에 번짐", t.trim_end_matches(';')));
                }
                "preproc_include" if t.contains("<iostream>") => {
                    self.spot(IssueKind::HeaderHygiene, 1, l, "<iostream> 이 끼워 넣는 파일마다 정적 생성자를 더함. 헤더에는 <iosfwd> 나 <ostream> 이면 충분");
                }
                // 매크로가 만드는 선언은 펼치기 전에는 무엇인지 알 수 없다.
                "declaration" if t.split('=').next().unwrap_or("").contains('(') || t.starts_with(['c', 's', 'e', 'u']) && ["class ", "struct ", "enum ", "union "].iter().any(|k| t.starts_with(k) && !t.contains('=')) => {}
                // 매크로 때문에 클래스가 끊겨 읽히면 멤버가 바깥 선언처럼 보인다.
                "declaration" if n.start_position().column > 4 || macro_word(t) => {}
                "declaration" => {
                    let var = fields(n, "declarator").into_iter().any(|d| !kind_in(d, "function_declarator"));
                    if var && !quiet.iter().any(|q| has_word(t, q.trim())) {
                        self.spot(IssueKind::HeaderHygiene, 3, l, "헤더에서 변수를 정의함. 두 파일이 끼워 넣으면 링크가 깨짐");
                    } else if var && t.starts_with("static ") && !has_word(t, "const") && !has_word(t, "constexpr") && !has_word(t, "inline") {
                        self.spot(IssueKind::HeaderHygiene, 2, l, "헤더의 static 변수는 파일마다 따로 생겨 서로 다른 값을 봄");
                    }
                }
                "function_definition" => {
                    let head = field(n, "body").map(|b| &self.src[n.start_byte()..b.start_byte()]).unwrap_or(t);
                    let before = self.raw[..n.start_byte()].rsplit(['\n', ';', '}']).next().unwrap_or("");
                    let ok = quiet.iter().any(|q| has_word(head, q.trim())) || before.contains("__") || before.contains("inline") || head.contains("inline") || macro_word(head) || head.contains("::") && head.contains('<');
                    let templ = nodes.get(up).is_some_and(|p| p.0.kind() == "template_declaration");
                    if !ok && !templ && field(n, "type").is_some() {
                        self.spot(IssueKind::HeaderHygiene, 2, l, "헤더의 함수 본문에 inline 이 없음. 두 파일이 끼워 넣으면 링크가 깨짐");
                    }
                }
                _ => {}
            }
        }
    }
}

/// `NPY_NO_EXPORT` 처럼 무엇으로 펼쳐질지 모르는 말이 앞에 붙었는가
fn macro_word(t: &str) -> bool {
    t.split(['=', '(']).next().unwrap_or("").split_whitespace().rev().skip(1).any(|w| w.len() > 3 && w.contains('_') && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
}

/// 이진 실수로 정확히 적을 수 없는 상수인가. 0.5 는 정확하고 0.1 은 아니다.
pub fn inexact(t: &str) -> bool {
    let float = t.contains('.') && !t.starts_with("0x");
    let v: Option<f64> = t.trim_end_matches(['f', 'F', 'l', 'L']).parse().ok();
    float && v.is_some_and(|v| (v as f32) as f64 != v)
}
