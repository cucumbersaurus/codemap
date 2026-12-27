//! Rust: 컴파일러가 막아 주지 않는 것들
use super::c::{lock_name, short};
use super::*;

/// 바깥 사정에 따라 언제든 실패할 수 있는 일
const OUTSIDE: [&str; 18] = [
    ".parse()", ".parse::<", "File::open(", "File::create(", "fs::read", "fs::write", "read_to_string(", "read_line(", "from_utf8(", "from_str(", "env::var(",
    "TcpStream::connect(", "TcpListener::bind(", "Command::new(", "serde_json::from_slice(", "read_exact(", ".read(&mut ", ".accept()",
];

impl<'a> Ck<'a> {
    pub fn rs(&mut self, root: Node<'a>) {
        // (함수, 앞에 붙은 속성, 테스트인가)
        let mut fns: Vec<Node> = vec![];
        let nodes = flat(root, |n| !matches!(n.kind(), "token_tree"));
        let mut attrs = String::new();
        let mut skip_to = 0;
        for &(n, _) in &nodes {
            match n.kind() {
                "attribute_item" => attrs += self.t(n),
                "line_comment" | "block_comment" => {}
                "mod_item" | "function_item" | "struct_item" | "impl_item" | "enum_item" => {
                    let test = attrs.contains("test");
                    if test {
                        skip_to = skip_to.max(n.end_byte());
                    }
                    if n.start_byte() >= skip_to {
                        match n.kind() {
                            "function_item" => fns.push(n),
                            "struct_item" => self.rs_struct(n, &attrs),
                            _ => {}
                        }
                        let unsafe_impl = n.kind() == "impl_item" && self.t(n).starts_with("unsafe impl");
                        if unsafe_impl && !self.reasoned(n) {
                            self.spot(IssueKind::UnsafeNoReason, 2, line(n), format!("{} 이 왜 괜찮은지 적혀 있지 않음", short(self.t(n).split('{').next().unwrap_or(""))));
                        }
                    }
                    attrs.clear();
                }
                "source_file" | "declaration_list" | "attribute" | "identifier" | "arguments" | "token_tree" | "visibility_modifier" => {}
                _ => attrs.clear(),
            }
            if n.kind() == "unsafe_block" && n.start_byte() >= skip_to && !self.reasoned(n) {
                self.spot(IssueKind::UnsafeNoReason, 1, line(n), "unsafe 가 왜 안전한지 적혀 있지 않음 (// SAFETY: …)");
            }
        }
        for n in fns {
            self.rs_fn(n);
        }
    }

    /// 바로 위나 첫 줄에 SAFETY 설명이 있는가
    fn reasoned(&self, n: Node<'a>) -> bool {
        let at = self.src[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        let above: Vec<&str> = self.src[..at].lines().rev().take(8).collect();
        let noted = |l: &str| l.to_lowercase().contains("safety");
        let mut ok = false;
        for l in above {
            let l = l.trim();
            if noted(l) {
                ok = true;
                break;
            }
            // 이어지는 주석과 속성만 거슬러 올라간다.
            if !(l.starts_with("//") || l.starts_with("#[") || l.ends_with('=') || l.ends_with('(')) {
                break;
            }
        }
        ok || self.t(n).lines().take(3).any(|l| l.contains("//") && noted(l)) || noted(self.src[at..].lines().next().unwrap_or(""))
    }

    fn rs_struct(&mut self, n: Node<'a>, attrs: &str) {
        let Some(body) = field(n, "body") else { return };
        let name = field(n, "name").map(|x| self.t(x)).unwrap_or("");
        let v: Vec<(&str, u32)> = named(body)
            .into_iter()
            .filter(|f| f.kind() == "field_declaration")
            .filter(|f| field(*f, "type").is_some_and(|t| self.t(t).trim_start_matches("std::sync::atomic::").trim_start_matches("atomic::").strip_prefix("Atomic").is_some_and(|r| !r.starts_with("Cell"))))
            .filter_map(|f| field(f, "name").map(|x| (self.t(x), line(f))))
            .collect();
        let busy = v.iter().any(|x| self.file_has(&format!("{}.fetch_", x.0)));
        if v.len() >= 2 && busy && !attrs.contains("align(") {
            let names: Vec<&str> = v.iter().map(|x| x.0).collect();
            self.spot(IssueKind::FalseSharing, 1, v[1].1, format!("{name} 안에 Atomic {} 이 붙어 있을 수 있어, 하나를 고치면 다른 것을 읽는 코어도 줄을 다시 받음", names.join(", ")));
        }
    }

    fn rs_fn(&mut self, n: Node<'a>) {
        let Some(body) = field(n, "body") else { return };
        let name = field(n, "name").map(|x| self.t(x)).unwrap_or("");
        let bools: Vec<&str> = field(n, "parameters")
            .map(named)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| field(*p, "type").is_some_and(|t| self.t(t) == "bool"))
            .filter_map(|p| field(p, "pattern"))
            .map(|p| self.t(p))
            .collect();
        self.bools(bools, line(n));
        let nodes = flat(body, |x| x.kind() != "function_item" && x.kind() != "token_tree");
        // 반복 깊이
        let mut loops = vec![0u8; nodes.len()];
        for i in 1..nodes.len() {
            let (x, up) = nodes[i];
            let p = nodes[up].0;
            let inside = matches!(p.kind(), "for_expression" | "while_expression" | "loop_expression") && field(p, "body").is_some_and(|b| b.id() == x.id());
            loops[i] = loops[up] + inside as u8;
        }
        // 이름마다 선언된 모양
        let mut lets: FxHashMap<&str, (&str, u8, u32)> = FxHashMap::default();
        for (i, &(x, _)) in nodes.iter().enumerate().filter(|x| x.1.0.kind() == "let_declaration") {
            if let Some(p) = field(x, "pattern") {
                let v = field(x, "type").or(field(x, "value")).map(|v| self.t(v)).unwrap_or("");
                lets.insert(self.t(p).trim_start_matches("mut "), (v, loops[i], line(x)));
            }
        }
        for (i, &(x, up)) in nodes.iter().enumerate() {
            let l = line(x);
            match x.kind() {
                "call_expression" => {
                    let Some(f) = field(x, "function") else { continue };
                    let full = self.t(f);
                    if let ("field_expression", Some(o), Some(m)) = (f.kind(), field(f, "value"), field(f, "field").map(|m| self.t(m))) {
                        self.rs_method(name, x, o, m, loops[i], &lets, l);
                    }
                    if (full == "Regex::new" || full.ends_with("::Regex::new")) && loops[i] > 0 {
                        self.spot(IssueKind::LoopWaste, 3, l, "정규식을 바퀴마다 새로 컴파일. 반복 앞이나 LazyLock 에 두세요");
                    }
                    if full.ends_with("mem::uninitialized") || (self.t(x).contains("MaybeUninit::uninit().assume_init()")) {
                        self.spot(IssueKind::Uninit, 3, l, "초기화하지 않은 메모리를 값으로 씀");
                    }
                    // `let x = MaybeUninit::uninit(); … x.assume_init()`
                    if let Some(o) = full.strip_suffix(".assume_init").filter(|o| lets.get(o).is_some_and(|v| v.0.contains("MaybeUninit") && v.0.ends_with("::uninit()"))) {
                        let t = self.t(n);
                        let filled = [format!("{o}.write("), format!("{o}.as_mut_ptr("), format!("&mut {o}"), format!("{o}.as_ptr("), format!("\n        {o} = "), format!("addr_of_mut!({o}")].iter().any(|k| t.contains(k.as_str()));
                        if !filled {
                            self.spot(IssueKind::Uninit, 3, l, format!("{o} 을 채우지 않고 값으로 씀"));
                        }
                    }
                    if full.contains("danger_accept_invalid_certs") {
                        self.spot(IssueKind::WeakSecurity, 3, l, "인증서를 확인하지 않아 중간에서 가로채도 모름");
                    }
                }
                "type_cast_expression" => {
                    let (Some(v), Some(t)) = (field(x, "value"), field(x, "type")) else { continue };
                    let (v, t) = (self.t(v), self.t(t));
                    if v.ends_with(".len()") && matches!(t, "u8" | "i8" | "u16" | "i16") {
                        self.spot(IssueKind::SizeMath, 2, l, format!("{} 이 {t} 에 담기지 않으면 조용히 잘림. {t}::try_from 을 쓰세요", short(v)));
                    }
                    // 바이트 주소는 4나 8로 나누어떨어진다는 보장이 없다.
                    let bytes = v.ends_with(".as_ptr()") && {
                        let root = v.trim_end_matches(".as_ptr()").split(['[', '.']).next().unwrap_or("");
                        let sig = field(n, "parameters").map(|p| self.t(p)).unwrap_or("");
                        sig.contains(&format!("{root}: &[u8]")) || lets.get(root).is_some_and(|x| x.0.contains("u8"))
                    };
                    let wide = ["u16", "u32", "u64", "i16", "i32", "i64", "f32", "f64", "u128"].iter().any(|w| t == format!("*const {w}") || t == format!("*mut {w}"));
                    let mut p = up;
                    let mut whole = "";
                    for _ in 0..4 {
                        whole = nodes.get(p).map(|q| self.t(q.0)).unwrap_or("");
                        p = nodes.get(p).map_or(usize::MAX, |q| q.1);
                    }
                    if bytes && wide && !whole.contains("read_unaligned") && !whole.contains("write_unaligned") && !self.t(body).contains("read_unaligned") {
                        self.spot(IssueKind::Alignment, 2, l, format!("바이트 주소를 {t} 로 바로 읽음. read_unaligned 나 from_le_bytes 를 쓰세요"));
                    }
                }
                "for_expression" => self.rs_for(x, loops[i] + 1, &lets),
                _ => {}
            }
        }
        self.rs_locks(&nodes);
        // 파일에 그대로 적힌 숫자
        for &(x, up) in nodes.iter().filter(|x| matches!(x.0.kind(), "integer_literal" | "float_literal")) {
            let mut p = up;
            let mut table = false;
            for _ in 0..4 {
                let Some(q) = nodes.get(p) else { break };
                table |= matches!(q.0.kind(), "array_expression" | "const_item" | "static_item" | "match_pattern");
                p = q.1;
            }
            if !table {
                let t = self.t(x);
                let t = ["f32", "f64", "u8", "u16", "u32", "u64", "i32", "i64", "usize", "isize"].iter().fold(t, |t, s| t.strip_suffix(s).unwrap_or(t));
                self.number(t, line(x));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rs_method(&mut self, name: &str, x: Node<'a>, o: Node<'a>, m: &str, loops: u8, lets: &FxHashMap<&'a str, (&'a str, u8, u32)>, l: u32) {
        let t = self.t(o);
        if matches!(m, "unwrap" | "expect") && name != "main" {
            // 잠금의 unwrap 은 다른 스레드가 죽었을 때만 실패하므로 흔히 그대로 둔다.
            let last = t.rsplit(')').nth(1).map(|_| t).unwrap_or(t);
            if let Some(k) = OUTSIDE.iter().find(|k| last.contains(**k)).filter(|_| !t.starts_with('"')) {
                let k = k.trim_matches(['.', '(', ':', '<', ')']);
                self.spot(IssueKind::PanicPath, 2, l, format!("{k} 가 실패하면 프로그램이 멈춤. ? 로 올리거나 기본값을 정하세요"));
            }
        }
        if loops == 0 {
            return;
        }
        let list = args(x);
        let first = list.first().map(|a| self.t(*a)).unwrap_or("");
        let is_vec = |s: &str| lets.get(s).is_some_and(|v| v.0.starts_with("Vec") || v.0.starts_with("vec!") || v.0.ends_with("collect::<Vec<_>>()"));
        match m {
            "remove" | "insert" if first == "0" && is_vec(t) => {
                self.spot(IssueKind::Quadratic, 2, l, format!("{t}.{m}(0…) 은 나머지를 모두 한 칸씩 옮김. VecDeque 를 쓰세요"));
            }
            "nth" if t.ends_with(".chars()") => {
                self.spot(IssueKind::Quadratic, 2, l, format!("{} 은 매번 문자열을 처음부터 셈. 반복 앞에서 Vec<char> 로 모으거나 바이트로 보세요", short(self.t(x))));
            }
            "contains" if is_vec(t) && lets.get(t).is_some_and(|v| v.1 < loops && !v.0.starts_with("vec![")) => {
                self.spot(IssueKind::Quadratic, 2, l, format!("Vec {t} 에 있는지 볼 때마다 처음부터 훑음. HashSet 을 함께 두세요"));
            }
            _ => {}
        }
    }

    fn rs_for(&mut self, x: Node<'a>, depth: u8, lets: &FxHashMap<&'a str, (&'a str, u8, u32)>) {
        let (Some(p), Some(v), Some(body)) = (field(x, "pattern"), field(x, "value"), field(x, "body")) else { return };
        let (i, range) = (self.t(p), self.t(v));
        let nodes = flat(body, |n| !matches!(n.kind(), "token_tree" | "closure_expression"));
        let inner = nodes.iter().any(|n| matches!(n.0.kind(), "for_expression" | "while_expression" | "loop_expression"));
        let count = range.contains("..") && !range.contains(".step_by");
        let end = range.split("..").nth(1).unwrap_or("").trim_start_matches('=');
        // 조각이나 Vec 을 통째로 돌면 길이를 안다.
        let whole = range.trim_start_matches('&').trim_end_matches(".iter()");
        let known = count || [": &[", ": &Vec<", ": Vec<"].iter().any(|k| self.file_has(&format!("({whole}{k}")) || self.file_has(&format!(", {whole}{k}")));
        let every = !nodes.iter().any(|n| matches!(n.0.kind(), "continue_expression" | "break_expression"));
        // 몇 번 돌지 아는데 자리를 미리 잡지 않은 Vec
        for &(n, up) in &nodes {
            if n.kind() != "call_expression" || !nodes.get(up).is_some_and(|q| q.0.kind() == "expression_statement" && nodes.get(q.1).is_some_and(|b| b.1 == usize::MAX)) {
                continue;
            }
            let Some(o) = field(n, "function").and_then(|f| self.t(f).strip_suffix(".push")) else { continue };
            let bare = lets.get(o).filter(|v| matches!(v.0, "Vec::new()" | "vec![]") && v.1 < depth);
            if let Some(v) = bare.filter(|_| known && every && int(end).is_none_or(|n| n > 64) && !self.file_has(&format!("{o}.reserve("))) {
                self.spot(IssueKind::CopyCost, 1, v.2, format!("{o} 이 몇 개까지 찰지 아는데 Vec::new() 로 시작해 자랄 때마다 옮김. with_capacity 를 쓰세요"));
            }
        }
        if inner || !count || int(end).is_some_and(|n| n <= 16) {
            return;
        }
        let mut arrays: Vec<&str> = vec![];
        for &(n, _) in nodes.iter().filter(|n| n.0.kind() == "index_expression") {
            if let (Some(a), Some(ix)) = (n.named_child(0), n.named_child(1)) {
                if self.t(ix) == i && a.kind() == "identifier" && !arrays.contains(&self.t(a)) {
                    arrays.push(self.t(a));
                }
            }
        }
        // 길이를 미리 맞춰 두면 컴파일러가 확인을 뺀다.
        let before = &self.src[..x.start_byte()];
        let from = before.rfind("fn ").unwrap_or(0);
        let told = arrays.iter().any(|a| before[from..].contains(&format!("&{a}[..")) || before[from..].contains(&format!("&mut {a}[.."))) || before[from..].contains("assert");
        let own = arrays.iter().filter(|a| end == format!("{a}.len()")).count();
        // 원소마다 함수를 부르는 반복은 범위 확인을 빼도 묶이지 않는다.
        let calls = nodes.iter().any(|n| n.0.kind() == "call_expression" && !["sqrt", "abs", "min", "max", "mul_add"].iter().any(|m| field(n.0, "function").is_some_and(|f| self.t(f).ends_with(m))));
        if arrays.len() - own >= 2 && !told && !calls {
            self.spot(
                IssueKind::VectorBlock,
                if depth >= 2 { 2 } else { 1 },
                line(x),
                format!("{} 을 첨자로 읽을 때마다 범위를 확인해 벡터로 묶이지 않음. zip 으로 돌거나 앞에서 같은 길이로 자르세요", arrays.join(", ")),
            );
        }
    }

    fn rs_locks(&mut self, nodes: &[(Node<'a>, usize)]) {
        for (i, &(x, up)) in nodes.iter().enumerate().filter(|x| x.1.0.kind() == "let_declaration") {
            let (Some(p), Some(v)) = (field(x, "pattern"), field(x, "value").map(|v| self.t(v))) else { continue };
            // `let g = m.lock().unwrap();` 만 끝까지 쥔다. 값을 꺼내 쓰는 것은 그 줄에서 풀린다.
            let held = [".lock().unwrap()", ".lock()", ".write().unwrap()"].iter().find_map(|s| v.strip_suffix(s)).or_else(|| v.split_once(".lock().expect(").map(|x| x.0));
            let Some(owner) = held.filter(|o| !o.contains('\n') && !o.contains('(')) else { continue };
            let (id, guard) = (lock_name(owner), self.t(p).trim_start_matches("mut "));
            self.out.locks.push((NONE, line(x), id.clone()));
            let end = nodes.get(up).map_or(0, |b| b.0.end_byte());
            for &(y, _) in nodes[i + 1..].iter().filter(|y| y.0.start_byte() >= x.end_byte() && y.0.start_byte() < end) {
                if tired() {
                    return;
                }
                burn(4);
                let t = self.t(y);
                match y.kind() {
                    "call_expression" => {
                        let f = field(y, "function").map(|f| self.t(f)).unwrap_or("");
                        if t == format!("drop({guard})") {
                            break;
                        }
                        if let Some(o) = f.strip_suffix(".lock").filter(|o| !o.contains('(')) {
                            self.hold(Held { sym: NONE, line: line(y), lock: id.clone(), call: false, what: lock_name(o) });
                        } else if f.ends_with("thread::sleep") || f.ends_with("TcpStream::connect") || f.ends_with("Command::new") {
                            self.spot(IssueKind::LockHeld, 2, line(y), format!("{}줄에서 잡은 {id} 을 쥔 채 {f} 를 부름", line(x)));
                        } else {
                            self.hold(Held { sym: NONE, line: line(y), lock: id.clone(), call: true, what: tail(f).to_string() });
                        }
                    }
                    "await_expression" => {
                        // 표준 잠금은 쉬는 동안에도 스레드를 막는다.
                        if v.contains(".unwrap()") || v.contains(".expect(") {
                            self.spot(IssueKind::LockHeld, 3, line(y), format!("{}줄에서 잡은 {id} 을 쥔 채 .await 로 쉼. 같은 잠금을 기다리는 일이 모두 멈출 수 있음", line(x)));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}
