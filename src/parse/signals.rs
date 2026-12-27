//! 구조 진단의 재료가 되는 신호: 외부 입력, 위험한 호출, 할당, 잠금, 스레드, 전역 변경.
//! 여기서는 무엇이 어디에 있는지만 적는다. 문제인지는 호출 관계를 아는 진단 단계에서 정한다.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Sig {
    /// 바깥에서 값이 들어오는 자리
    Input,
    Exec,
    Eval,
    Deser,
    Sql,
    /// 크기를 확인하지 않는 문자열 복사
    RawCopy,
    Unsafe,
    Swallow,
    /// 스레드로 띄우는 함수. what 에는 인자에 나온 이름들이 공백으로 이어져 있다.
    Spawn,
    /// 이미 있는 스레드에 일을 맡기는 호출. what 은 Spawn 과 같다.
    Submit,
    Lock,
    /// 지역이 아닌 이름에 쓰기
    Write,
    /// 직접 해제해야 하는 할당
    Alloc,
    Free,
    /// 반복 안에 있으면 비싼 임시 할당
    Temp,
    Io,
    Log,
    GpuSync,
    Scatter,
    Stride,
    PyElem,
    /// 기다리기만 하는 호출
    Sleep,
}

pub struct Signal {
    pub kind: Sig,
    pub sym: u32,
    pub line: u32,
    pub loops: u8,
    pub count: u32,
    pub what: String,
}

fn last(name: &str) -> &str {
    name.rsplit(['.', ':', '>']).next().unwrap_or(name)
}

const SQL: [&str; 5] = ["SELECT ", "INSERT ", "UPDATE ", "DELETE ", "DROP "];

impl<'a> Cx<'a> {
    pub fn signal(&mut self, kind: Sig, what: &str, line: u32) {
        let key = (kind, self.cur, what.to_string());
        if let Some(&i) = self.sig_seen.get(&key) {
            let s = &mut self.out.signals[i];
            s.count += 1;
            if self.loops > s.loops {
                s.loops = self.loops;
                s.line = line;
            }
            return;
        }
        self.out.signals.push(Signal {
            kind,
            sym: self.cur,
            line,
            loops: self.loops,
            count: 1,
            what: what.to_string(),
        });
        self.sig_seen.insert(key, self.out.signals.len() - 1);
    }

    /// n 의 자식 ch 가 반복해서 도는 본문인가
    pub fn repeats(&self, n: Node, ch: Node) -> bool {
        match n.kind() {
            "for_statement" | "while_statement" | "do_statement" | "for_range_loop"
            | "for_expression" | "while_expression" | "loop_expression" | "list_comprehension"
            | "set_comprehension" | "generator_expression" | "dictionary_comprehension" | "for_in_statement"
            | "enhanced_for_statement" | "do_while_statement" => {
                // 코틀린의 본문에는 이름표가 없다. for 와 while 은 끝, do 는 처음에 온다.
                let body = field(n, "body").or_else(|| {
                    let k = n.named_child_count() as u32;
                    if n.kind() == "do_while_statement" { n.named_child(0) } else { n.named_child(k.saturating_sub(1)) }
                });
                body.is_some_and(|b| b.id() == ch.id())
            }
            _ => false,
        }
    }

    /// 반복문의 변수 이름을 쌓는다. 반복문이 아니면 아무 일도 하지 않는다.
    pub fn push_loop_var(&mut self, n: Node) -> bool {
        let v = match n.kind() {
            "for_statement" => field(n, "left").or_else(|| {
                let i = field(n, "initializer").or_else(|| field(n, "init"))?;
                let d = field(i, "declarator").or_else(|| i.named_child(0))?;
                field(d, "declarator").or_else(|| field(d, "left")).or_else(|| field(d, "name"))
            }),
            "for_expression" => field(n, "pattern"),
            _ => None,
        };
        let Some(v) = v.filter(|v| v.kind() == "identifier") else { return false };
        // `i < 4` 나 `0..3` 처럼 몇 번 안 도는 반복은 첨자 순서를 따질 것이 아니다.
        let bound = ["condition", "value", "right"].iter().find_map(|f| field(n, f)).map(|b| self.t(b)).unwrap_or("");
        let digits: String = bound.trim_end_matches([')', ';']).chars().rev().take_while(|c| c.is_ascii_digit()).collect();
        let small = digits.chars().rev().collect::<String>().parse::<u32>().is_ok_and(|n| n <= 16) && !bound.contains(" + ");
        self.loop_vars.push(if small { "" } else { self.t(v) });
        true
    }

    /// `a[i][j]` 의 첨자를 왼쪽부터 모은다. 첨자가 이름 하나가 아니면 빈 문자열
    fn subscripts(&self, n: Node) -> Vec<&'a str> {
        let mut out = vec![];
        let mut cur = n;
        loop {
            let ix: Vec<Node> = match cur.kind() {
                "subscript" => fields(cur, "subscript"),
                "subscript_expression" => field(cur, "indices").map(named).or_else(|| Some(vec![field(cur, "index")?])).unwrap_or_default(),
                "array_access" => field(cur, "index").into_iter().collect(),
                "index_expression" => cur.named_child(1).into_iter().collect(),
                _ => break,
            };
            let mut ix = ix;
            if let [t] = ix[..] {
                if t.kind() == "tuple" {
                    ix = named(t);
                }
            }
            for i in ix.into_iter().rev() {
                out.push(if i.kind() == "identifier" { self.t(i) } else { "" });
            }
            match cur.named_child(0) {
                Some(c) => cur = c,
                None => break,
            }
        }
        out.reverse();
        out
    }

    /// 겹친 반복에서 첨자 순서를 본다. 바깥 첨자부터 보므로 a[i][j] 의 a[i] 는 다시 보지 않는다.
    pub fn index_signal(&mut self, n: Node, python: bool) {
        if self.loop_vars.len() < 2 {
            return;
        }
        let ix = self.subscripts(n);
        if ix.len() < 2 {
            return;
        }
        let depth = |v: &str| self.loop_vars.iter().rposition(|l| !v.is_empty() && *l == v);
        let known: Vec<usize> = ix.iter().filter_map(|v| depth(v)).collect();
        let line = Self::line(n);
        if python {
            if known.len() >= 2 {
                self.signal(Sig::PyElem, "", line);
            }
        } else if known.len() == ix.len() && known[0] > known[known.len() - 1] {
            let name: String = ix.iter().map(|i| format!("[{i}]")).collect();
            self.signal(Sig::Stride, &name, line);
        }
    }

    /// 인자 안에 나온 이름들
    pub fn idents(&self, n: Node) -> String {
        fn walk<'a>(cx: &Cx<'a>, n: Node, out: &mut Vec<&'a str>, depth: u32) {
            // `flag.load()` 의 load 는 띄우는 함수가 아니다. `this->run()` 의 run 만 남긴다.
            if n.kind() == "field_expression" {
                let own = n.named_child(0).is_some_and(|o| matches!(cx.t(o), "this" | "self"));
                if !own {
                    if let Some(o) = n.named_child(0) {
                        walk(cx, o, out, depth + 1);
                    }
                    return;
                }
            }
            if n.kind().ends_with("identifier") && n.child_count() == 0 && out.len() < 40 {
                out.push(cx.t(n));
            }
            if depth < 60 {
                for c in named(n) {
                    walk(cx, c, out, depth + 1);
                }
            }
        }
        let mut v = vec![];
        walk(self, n, &mut v, 0);
        v.join(" ")
    }

    /// 대입문의 왼쪽이 지역 이름이 아니면 적는다.
    pub fn write_signal(&mut self, left: Node) {
        if self.cur == NONE || !self.out.syms[self.cur as usize].kind.is_fn() {
            return;
        }
        let mut n = left;
        let mut name = None;
        for _ in 0..16 {
            match n.kind() {
                "identifier" => {
                    let root = self.t(n);
                    // `mod.x = 1` 은 x 에, `X[0] = 1` 은 X 에 쓴 것이다.
                    if !self.locals.contains_key(root) && !matches!(root, "self" | "cls" | "this") {
                        name = name.or(Some(root));
                    } else {
                        name = None;
                    }
                    break;
                }
                // `Counter.total = 1` 은 정적 필드 total 에 쓴 것이다.
                "field_access" | "navigation_expression" => {
                    name = field(n, "field").or_else(|| n.named_child(1)).map(|a| self.t(a));
                    match n.named_child(0) {
                        Some(o) => n = o,
                        None => return,
                    }
                }
                "attribute" => {
                    name = field(n, "attribute").map(|a| self.t(a));
                    match field(n, "object") {
                        Some(o) => n = o,
                        None => return,
                    }
                }
                "pattern_list" | "tuple_pattern" => {
                    for c in named(n) {
                        self.write_signal(c);
                    }
                    return;
                }
                "subscript" | "subscript_expression" | "index_expression" | "field_expression"
                | "pointer_expression" | "parenthesized_expression" | "member_expression" | "array_access" => {
                    name = None;
                    match n.named_child(0) {
                        Some(c) => n = c,
                        None => return,
                    }
                }
                _ => return,
            }
        }
        if let Some(v) = name {
            self.signal(Sig::Write, v, Self::line(left));
        }
    }

    pub fn py_call_signal(&mut self, f: Node, n: Node) {
        let name = self.t(f);
        let (line, tail) = (Self::line(n), last(name));
        let head = name.split('.').next().unwrap_or("");
        let args = field(n, "arguments");
        let text = args.map(|a| self.t(a)).unwrap_or("");
        let no_args = args.is_none_or(|a| named(a).is_empty());
        let method = name.contains('.');
        if self.decorator {
            if method && matches!(tail, "route" | "get" | "post" | "put" | "delete" | "patch" | "websocket") {
                self.signal(Sig::Input, "웹 요청", line);
            }
            return;
        }
        match name {
            "eval" | "exec" => {
                let plain = args.and_then(|a| a.named_child(0)).is_some_and(|a| a.kind() == "string");
                if !plain {
                    self.signal(Sig::Eval, name, line);
                }
            }
            "os.system" | "os.popen" => self.signal(Sig::Exec, name, line),
            "input" | "sys.stdin.read" | "sys.stdin.readline" => self.signal(Sig::Input, "표준 입력", line),
            "yaml.load" if !text.contains("Safe") => self.signal(Sig::Deser, name, line),
            "yaml.unsafe_load" | "shelve.open" | "joblib.load" => self.signal(Sig::Deser, name, line),
            "torch.load" if text.contains("weights_only=False") => self.signal(Sig::Deser, name, line),
            "np.load" | "numpy.load" if text.contains("allow_pickle=True") => self.signal(Sig::Deser, name, line),
            "print" => self.signal(Sig::Log, name, line),
            "open" => self.signal(Sig::Io, name, line),
            _ => {}
        }
        match (head, tail) {
            ("subprocess", _) if text.contains("shell=True") => self.signal(Sig::Exec, name, line),
            ("pickle" | "cPickle" | "dill" | "marshal" | "cloudpickle", "load" | "loads") => {
                self.signal(Sig::Deser, name, line)
            }
            ("np" | "numpy" | "jnp" | "cp" | "torch", _)
                if matches!(
                    tail,
                    "zeros" | "ones" | "empty" | "full" | "array" | "tensor" | "arange" | "concatenate" | "cat"
                        | "stack" | "append" | "vstack" | "hstack" | "zeros_like" | "ones_like" | "eye" | "linspace"
                ) =>
            {
                self.signal(Sig::Temp, name, line)
            }
            ("copy", "deepcopy") | ("pd", "concat") => self.signal(Sig::Temp, name, line),
            ("requests" | "httpx" | "urllib", "get" | "post" | "put" | "patch" | "delete" | "request" | "urlopen" | "urlretrieve") if method => self.signal(Sig::Io, name, line),
            ("logger" | "logging" | "log", "debug" | "info" | "warning" | "error") => self.signal(Sig::Log, name, line),
            _ => {}
        }
        if !method {
            if matches!(tail, "Thread" | "Timer") {
                let v = args.map(|a| self.idents(a)).unwrap_or_default();
                self.signal(Sig::Spawn, &v, line);
            }
            return;
        }
        match tail {
            "recv" | "recvfrom" | "recv_into" if !no_args => self.signal(Sig::Input, "네트워크", line),
            "get_json" if head == "request" => self.signal(Sig::Input, "웹 요청", line),
            "execute" | "executemany" | "executescript" => {
                let built = args.and_then(|a| a.named_child(0)).is_some_and(|a| match a.kind() {
                    "string" => named(a).iter().any(|c| c.kind() == "interpolation"),
                    "binary_operator" => true,
                    "call" => self.t(a).contains(".format("),
                    _ => false,
                });
                if built && SQL.iter().any(|k| text.to_uppercase().contains(k)) {
                    self.signal(Sig::Sql, tail, line);
                }
            }
            "Thread" | "Timer" | "submit" | "run_in_executor" | "start_new_thread" | "to_thread" => {
                let v = args.map(|a| self.idents(a)).unwrap_or_default();
                let new = matches!(tail, "Thread" | "Timer" | "start_new_thread");
                self.signal(if new { Sig::Spawn } else { Sig::Submit }, &v, line);
            }
            "acquire" => self.signal(Sig::Lock, name, line),
            "item" | "cpu" | "tolist" | "numpy" | "nonzero" if no_args && self.torch => {
                self.signal(Sig::GpuSync, &format!(".{tail}()"), line)
            }
            "synchronize" if name.contains("cuda") => self.signal(Sig::GpuSync, name, line),
            "read_text" | "write_text" | "read_bytes" | "write_bytes" | "read_csv" | "to_csv" | "imread"
            | "imwrite" | "savefig" | "savetxt" | "loadtxt" => self.signal(Sig::Io, tail, line),
            // 모듈에 있는 목록이나 사전을 바꾸는 메서드
            "append" | "extend" | "update" | "add" | "insert" | "pop" | "remove" | "clear" | "setdefault"
            | "popitem" | "appendleft" => {
                if let Some(o) = field(f, "object").filter(|o| o.kind() == "identifier") {
                    self.write_signal(o);
                }
            }
            _ => {}
        }
    }

    /// 모든 예외를 잡고 아무 일도 안 하는 except
    pub fn py_except_signal(&mut self, n: Node) {
        let kids: Vec<Node> = named(n).into_iter().filter(|c| c.kind() != "comment").collect();
        let Some((body, caught)) = kids.split_last() else { return };
        let all = caught.is_empty()
            || caught.iter().all(|c| {
                let t = self.t(*c);
                t.starts_with("Exception") || t.starts_with("BaseException")
            });
        let empty = body.kind() == "block"
            && named(*body).iter().all(|s| {
                matches!(s.kind(), "pass_statement" | "continue_statement" | "comment")
                    || (s.kind() == "expression_statement" && self.t(*s) == "...")
            });
        if all && empty {
            self.signal(Sig::Swallow, "except", Self::line(n));
        }
    }

    pub fn c_call_signal(&mut self, f: Node, n: Node) {
        let name = self.t(f);
        let (line, tail) = (Self::line(n), last(name));
        let args = field(n, "arguments");
        let text = args.map(|a| self.t(a)).unwrap_or("");
        let no_args = args.is_none_or(|a| named(a).is_empty());
        let method = f.kind() == "field_expression";
        let free_fn = !method;
        // `make_unique<Foo>` 의 타입 인자는 뗀다.
        let tail = tail.split('<').next().unwrap_or(tail);
        let bare = if name.starts_with("std::") { name[5..].split('<').next().unwrap_or(name) } else { tail };
        let k = match bare {
            "system" | "popen" | "_popen" | "ShellExecuteA" | "ShellExecuteW" | "WinExec" if free_fn => Sig::Exec,
            "strcpy" | "strcat" | "sprintf" | "vsprintf" | "gets" | "stpcpy" | "wcscpy" | "wcscat" if free_fn => {
                Sig::RawCopy
            }
            "scanf" | "sscanf" | "fscanf" if free_fn && text.contains("%s") => Sig::RawCopy,
            "malloc" | "calloc" | "realloc" | "strdup" | "aligned_alloc" | "posix_memalign" | "cudaMalloc"
                if free_fn =>
            {
                Sig::Alloc
            }
            "free" | "cudaFree" if free_fn => Sig::Free,
            "make_unique" | "make_shared" => Sig::Temp,
            "delay" | "HAL_Delay" | "vTaskDelay" | "sleep" | "usleep" | "Sleep" | "sleep_for" if free_fn => Sig::Sleep,
            "pthread_create" | "async" | "CreateThread" | "xTaskCreate" | "thread" | "jthread" | "_beginthreadex"
                if free_fn =>
            {
                let v = args.map(|a| self.idents(a)).unwrap_or_default();
                self.signal(Sig::Spawn, &v, line);
                return;
            }
            "pthread_mutex_lock" | "__disable_irq" | "xSemaphoreTake" | "EnterCriticalSection" | "noInterrupts"
            | "taskENTER_CRITICAL" => Sig::Lock,
            "lock" if method && no_args => Sig::Lock,
            "fopen" | "fread" | "fwrite" | "fgets" | "fscanf" | "fflush" => Sig::Io,
            "printf" | "fprintf" | "puts" | "OutputDebugStringA" => Sig::Log,
            "cudaDeviceSynchronize" | "cudaStreamSynchronize" | "cudaMemcpy" | "clFinish" | "glReadPixels"
            | "glFinish" | "vkDeviceWaitIdle" | "vkQueueWaitIdle" | "waitUntilCompleted" => Sig::GpuSync,
            _ => {
                if free_fn && matches!(bare, "recv" | "recvfrom" | "recvmsg" | "accept") {
                    self.signal(Sig::Input, "네트워크", line);
                }
                return;
            }
        };
        self.signal(k, bare, line);
        if matches!(bare, "scanf" | "gets") {
            self.signal(Sig::Input, "표준 입력", line);
        }
    }

    /// 타입 이름에서 드러나는 것: 잠금 객체, 스레드, 흩어진 자료 구조
    pub fn c_decl_signal(&mut self, n: Node) {
        let Some(t) = field(n, "type") else { return };
        let ty = self.t(t);
        let line = Self::line(n);
        let Some(name) = ty.strip_prefix("std::") else { return };
        let head = name.split('<').next().unwrap_or(name);
        match head {
            "lock_guard" | "unique_lock" | "scoped_lock" | "shared_lock" => self.signal(Sig::Lock, ty, line),
            "thread" | "jthread" => {
                for d in fields(n, "declarator") {
                    if d.named_child_count() > 1 {
                        let v = self.idents(d);
                        self.signal(Sig::Spawn, &v, line);
                    }
                }
            }
            "ifstream" | "ofstream" | "fstream" => self.signal(Sig::Io, ty, line),
            "vector" | "string" | "deque" | "stringstream" | "ostringstream" if self.cur != NONE => {
                // 참조는 할당하지 않는다.
                let by_ref = fields(n, "declarator").iter().any(|d| self.t(*d).starts_with(['&', '*']));
                if !by_ref && self.loops > 0 {
                    self.signal(Sig::Temp, &format!("std::{head}"), line);
                }
            }
            _ => {}
        }
    }

    pub fn c_scatter_signal(&mut self, text: &str, line: u32) {
        let Some(name) = text.strip_prefix("std::") else { return };
        let (head, rest) = name.split_once('<').unwrap_or((name, ""));
        match head {
            "list" | "map" | "set" | "unordered_map" | "unordered_set" | "multimap" | "multiset" | "forward_list" => {
                self.signal(Sig::Scatter, &format!("std::{head}"), line)
            }
            "vector" if rest.starts_with("std::unique_ptr") || rest.starts_with("std::shared_ptr") => {
                self.signal(Sig::Scatter, "포인터 vector", line)
            }
            _ => {}
        }
    }

    pub fn rs_call_signal(&mut self, f: Node, n: Node) {
        let name = self.t(f);
        let line = Self::line(n);
        let args = field(n, "arguments");
        let text = args.map(|a| self.t(a)).unwrap_or("");
        let no_args = args.is_none_or(|a| named(a).is_empty());
        if f.kind() == "field_expression" {
            let tail = field(f, "field").map(|x| self.t(x)).unwrap_or("");
            match tail {
                "lock" if no_args => self.signal(Sig::Lock, ".lock()", line),
                "read" | "write" if no_args => self.signal(Sig::Lock, "RwLock", line),
                "to_string" | "to_owned" | "to_vec" | "collect" if no_args => {
                    self.signal(Sig::Temp, &format!(".{tail}()"), line)
                }
                "accept" | "recv_from" => self.signal(Sig::Input, "네트워크", line),
                "read_line" if text.starts_with("(&mut") => self.signal(Sig::Input, "줄 입력", line),
                "spawn" => {
                    let v = args.map(|a| self.idents(a)).unwrap_or_default();
                    if !v.is_empty() {
                        self.signal(Sig::Submit, &v, line);
                    }
                }
                _ => {}
            }
            return;
        }
        let two = name.rsplitn(3, "::").take(2).collect::<Vec<_>>();
        let (tail, owner) = (two[0], two.get(1).copied().unwrap_or(""));
        match (owner, tail) {
            ("Command", "new") if ["\"sh\"", "\"bash\"", "\"cmd\"", "\"/bin/sh\""].iter().any(|s| text.contains(s)) => {
                self.signal(Sig::Exec, "Command::new", line)
            }
            ("thread" | "tokio" | "task", "spawn" | "spawn_blocking") => {
                let v = args.map(|a| self.idents(a)).unwrap_or_default();
                self.signal(if owner == "thread" { Sig::Spawn } else { Sig::Submit }, &v, line);
            }
            ("File", "open" | "create") | ("fs", _) => self.signal(Sig::Io, name, line),
            ("Box" | "Rc" | "Arc", "new") | ("Vec" | "String", "with_capacity") | ("String", "from") => {
                self.signal(Sig::Temp, &format!("{owner}::{tail}"), line)
            }
            _ => {}
        }
    }

    pub fn rs_macro_signal(&mut self, name: &str, line: u32) {
        match name {
            "println" | "eprintln" | "print" | "eprint" | "info" | "debug" | "trace" | "warn" => {
                self.signal(Sig::Log, &format!("{name}!"), line)
            }
            "vec" | "format" => self.signal(Sig::Temp, &format!("{name}!"), line),
            _ => {}
        }
    }

    pub fn ts_call_signal(&mut self, f: Node, n: Node) {
        let name = self.t(f);
        let (line, tail) = (Self::line(n), last(name));
        let head = name.split('.').next().unwrap_or("");
        let args = field(n, "arguments").map(named).unwrap_or_default();
        let first = args.first().copied();
        let method = f.kind() == "member_expression";
        if self.decorator {
            if matches!(name, "Get" | "Post" | "Put" | "Delete" | "Patch" | "Body" | "Query" | "Param") {
                self.signal(Sig::Input, "웹 요청", line);
            }
            return;
        }
        // 값이 섞인 글인가
        let built = first.is_some_and(|a| match a.kind() {
            "template_string" => named(a).iter().any(|c| c.kind() == "template_substitution"),
            "binary_expression" => true,
            _ => false,
        });
        let fixed = first.is_some_and(|a| matches!(a.kind(), "string" | "arrow_function" | "function_expression")) || first.is_some_and(|a| a.kind() == "template_string") && !built;
        match name {
            "eval" | "vm.runInNewContext" | "vm.runInThisContext" if !fixed => self.signal(Sig::Eval, name, line),
            "fetch" | "axios" => self.signal(Sig::Io, name, line),
            _ => {}
        }
        match (head, tail) {
            // 정규식의 exec 와 헷갈리지 않게, 이름 그대로이거나 child_process 의 것만 본다.
            (_, "exec" | "execSync") if (!method || matches!(head, "child_process" | "cp" | "childProcess")) && !fixed && self.src.contains("child_process") => {
                self.signal(Sig::Exec, name, line)
            }
            (_, "spawn" | "spawnSync" | "execFile") if args.iter().any(|a| self.t(*a).replace(' ', "").contains("shell:true")) => self.signal(Sig::Exec, name, line),
            ("console", "log" | "debug" | "info" | "warn" | "error") => self.signal(Sig::Log, name, line),
            ("axios", _) if method => self.signal(Sig::Io, name, line),
            _ if tail.ends_with("Sync") && ["read", "write", "stat", "exists", "append", "mkdir"].iter().any(|p| tail.starts_with(p)) => self.signal(Sig::Io, tail, line),
            ("fs" | "fsp" | "fsPromises", "readFile" | "writeFile" | "stat" | "readdir" | "appendFile") => self.signal(Sig::Io, name, line),
            ("req" | "request", "json" | "text" | "formData") if method && args.is_empty() => self.signal(Sig::Input, "웹 요청", line),
            (_, "query" | "execute" | "raw" | "$queryRawUnsafe" | "$executeRawUnsafe" | "prepare") if method && built => {
                let t = self.t(first.unwrap()).to_uppercase();
                if SQL.iter().any(|k| t.contains(k)) {
                    self.signal(Sig::Sql, tail, line);
                }
            }
            (_, "unserialize") if self.src.contains("node-serialize") => self.signal(Sig::Deser, name, line),
            // `.catch(() => {})`
            (_, "catch") if method => {
                let empty = first.filter(|a| super::ts::is_fn(*a)).and_then(|a| field(a, "body")).is_some_and(|b| b.kind() == "statement_block" && named(b).is_empty());
                if empty {
                    // 여러 줄로 이어 부르면 catch 가 적힌 줄이 자리다.
                    self.signal(Sig::Swallow, ".catch(() => {})", field(f, "property").map_or(line, Self::line));
                }
            }
            // 파일 맨 위의 목록이나 사전을 바꾸는 메서드
            (_, "push" | "set" | "add" | "delete" | "clear" | "splice" | "pop" | "shift" | "unshift") if method => {
                if let Some(o) = field(f, "object").filter(|o| o.kind() == "identifier") {
                    self.write_signal(o);
                }
            }
            _ => {}
        }
    }

    pub fn rs_type_signal(&mut self, text: &str, line: u32) {
        if text.starts_with("LinkedList<") {
            self.signal(Sig::Scatter, "LinkedList", line);
        } else if ["Vec<Box<", "Vec<Rc<", "Vec<Arc<"].iter().any(|p| text.starts_with(p)) && !text.contains("<dyn ") {
            self.signal(Sig::Scatter, "포인터 Vec", line);
        }
    }
}
