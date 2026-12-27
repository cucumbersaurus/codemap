//! Java 와 Kotlin 이 함께 쓰는 표준 라이브러리에서 생기는 결함
use super::c::short;
use super::walk::St;
use super::*;

pub struct Call<'a> {
    pub at: Option<Node<'a>>,
    pub owner: &'a str,
    pub name: &'a str,
    pub args: Vec<Node<'a>>,
}

pub const EACH: [&str; 14] = ["forEach", "forEachIndexed", "map", "mapNotNull", "filter", "flatMap", "any", "all", "none", "anyMatch", "allMatch", "noneMatch", "repeat", "onEach"];
/// 닫아야 하는 것을 여는 말
const OPEN: [&str; 20] = [
    "FileInputStream(", "FileOutputStream(", "FileReader(", "FileWriter(", "RandomAccessFile(", "Socket(", "ServerSocket(", "ZipFile(", "JarFile(", "Files.newInputStream(",
    ".getConnection(", ".inputStream()", ".outputStream()", ".bufferedReader()", ".bufferedWriter()", "Files.newOutputStream(", "Files.newBufferedReader(", "Files.newBufferedWriter(", "Files.lines(", "Files.walk(",
];
/// 요청에서 온 값
const WEB: [&str; 7] = [".getParameter(", ".getHeader(", ".getQueryString(", ".getPathInfo(", "call.parameters[", ".queryParameters[", "call.receiveText("];
/// 잠금을 쥔 채 부르면 오래 걸리는 것
const SLOW: [&str; 9] = ["Thread.sleep", "TimeUnit.sleep", "Files.readAllBytes", "Files.readAllLines", "Files.readString", "Files.write", "Files.writeString", "Files.copy", "HttpClient.send"];

pub fn kid<'a>(n: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut c = n.walk();
    n.named_children(&mut c).find(|x| x.kind() == kind)
}

impl<'a> Ck<'a> {
    /// 두 언어의 호출을 같은 꼴로 읽는다.
    pub fn jvm_call(&self, n: Node<'a>) -> Option<Call<'a>> {
        match n.kind() {
            "method_invocation" => {
                let at = field(n, "object");
                Some(Call { at, owner: at.map_or("", |o| self.t(o)), name: self.t(field(n, "name")?), args: args(n) })
            }
            "object_creation_expression" => Some(Call { at: None, owner: "", name: tail(self.t(field(n, "type")?)), args: args(n) }),
            "call_expression" => {
                let f = n.named_child(0)?;
                let mut c = match f.kind() {
                    // `f(1) { … }` 는 호출 두 겹으로 읽힌다.
                    "call_expression" => self.jvm_call(f)?,
                    "identifier" => Call { at: None, owner: "", name: self.t(f), args: vec![] },
                    "navigation_expression" => {
                        let v = named(f);
                        let mut at = *v.first()?;
                        // 문법이 `!a.b()` 를 `(!a).b()` 로 읽는다.
                        while at.kind() == "unary_expression" && self.t(at).starts_with(['!', '-', '+']) {
                            at = at.named_child(0)?;
                        }
                        Call { at: Some(at), owner: self.t(at), name: self.t(*v.last()?), args: vec![] }
                    }
                    _ => return None,
                };
                for x in named(n).into_iter().skip(1) {
                    match x.kind() {
                        "value_arguments" => c.args.extend(named(x).into_iter().filter(|a| a.kind() == "value_argument").filter_map(|a| named(a).last().copied())),
                        "annotated_lambda" => c.args.extend(kid(x, "lambda_literal")),
                        _ => {}
                    }
                }
                Some(c)
            }
            _ => None,
        }
    }

    pub fn jvm_literal(&self, n: Node<'a>) -> bool {
        match n.kind() {
            "string_literal" => self.kind == FileKind::Java || !self.t(n).contains('$'),
            k => matches!(k, "number_literal" | "character_literal" | "decimal_integer_literal" | "true" | "false" | "null_literal"),
        }
    }

    pub fn jvm_tainted(&self, v: Node<'a>, st: &St<'a>) -> bool {
        let t = self.t(v);
        let clean = ["parseInt(", "parseLong(", "valueOf(", ".toInt", ".toLong", "getName(", "UUID.fromString(", "encode(", "escape", "sanitize", ".equals(", "\"&lt;\""];
        if clean.iter().any(|c| t.contains(c)) {
            return false;
        }
        let mut hit = WEB.iter().any(|w| t.contains(w));
        visit(v, &mut |x| {
            hit |= x.kind() == "identifier" && st.tainted(self.t(x));
            !hit
        });
        hit
    }

    /// 부르는 자리마다 보는 것. dropped 는 결과를 버렸는지
    pub fn jvm_calls(&mut self, n: Node<'a>, c: &Call<'a>, st: &St<'a>, dropped: bool) {
        let l = line(n);
        let first = c.args.first().copied();
        let text = |ck: &Self| first.map(|a| ck.t(a).trim_matches('"').to_string()).unwrap_or_default();
        let ty = st.var(c.owner.trim_start_matches("this.")).map_or("", |v| v.ty);
        let base = ty.split('<').next().unwrap_or("");
        let is_file = base == "File" || c.owner.starts_with("new File(") || c.owner.starts_with("File(") || c.owner.ends_with("getParentFile()") || c.owner.trim_end_matches('?').ends_with("parentFile") || c.owner.ends_with("toFile()");
        if matches!(c.name, "put" | "add" | "remove" | "addAll" | "putAll") {
            if let Some(o) = c.at {
                self.jvm_race(o, st, Some(c.name));
            }
        }
        match c.name {
            "getInstance" if c.owner == "MessageDigest" => {
                let a = text(self).to_uppercase();
                if matches!(a.as_str(), "MD5" | "SHA1" | "SHA-1") && (self.t(st.fun().node).to_lowercase().contains("passw") || self.secretive(st)) {
                    self.spot(IssueKind::WeakSecurity, 3, l, format!("비밀번호에 빠른 해시 {a} 를 씀"));
                }
            }
            "getInstance" if c.owner == "Cipher" => {
                let a = text(self).to_uppercase();
                if a.starts_with("DES") || a.starts_with("RC4") || a.contains("/ECB/") && !a.starts_with("RSA") || a == "AES" {
                    self.spot(IssueKind::WeakSecurity, 3, l, format!("약한 암호 방식 {a}{}", if a == "AES" { ". 방식을 적지 않으면 ECB 로 돎" } else { "" }));
                }
            }
            "getInstance" if matches!(c.owner, "SSLContext") && matches!(text(self).as_str(), "SSL" | "SSLv3" | "TLSv1" | "TLSv1.1") => {
                self.spot(IssueKind::WeakSecurity, 2, l, format!("오래된 연결 방식 {}", text(self)))
            }
            "random" | "nextInt" | "nextLong" | "nextBytes" if (c.owner == "Math" || c.owner == "Random" || base == "Random" || c.owner.contains("Random(") && !c.owner.contains("Secure") || c.owner.contains("ThreadLocalRandom")) && self.secretive(st) => {
                self.spot(IssueKind::WeakSecurity, 3, l, "비밀값을 짐작할 수 있는 난수로 만듦. SecureRandom 을 쓰세요")
            }
            "newInstance" | "newFactory" if matches!(c.owner, "DocumentBuilderFactory" | "SAXParserFactory" | "XMLInputFactory") => {
                let safe = ["disallow-doctype-decl", "FEATURE_SECURE_PROCESSING", "SUPPORT_DTD", "ACCESS_EXTERNAL_DTD", "supportDTD", "external-general-entities"];
                let t = self.t(st.fun().node);
                // 만든 것을 단단히 하는 함수에 넘기기도 한다.
                let kept = st.above("variable_declarator").and_then(|v| field(v, "name")).or_else(|| st.above("property_declaration").and_then(|p| kid(p, "variable_declaration")).and_then(|d| d.named_child(0)));
                let given = kept.is_some_and(|x| t.contains(&format!("({})", self.t(x))));
                if !given && !safe.iter().any(|s| t.contains(s)) {
                    self.spot(IssueKind::WeakSecurity, 2, l, format!("{} 가 문서 밖의 파일과 주소를 읽게 둠 (XXE)", c.owner));
                }
            }
            "setHostnameVerifier" | "hostnameVerifier" | "setDefaultHostnameVerifier" => {
                let t = first.map(|a| self.t(a)).unwrap_or("");
                let flat: String = t.chars().filter(|c| !c.is_whitespace()).collect();
                if flat.ends_with("->true") || flat.ends_with("->true}") || flat == "{true}" || flat.contains("returntrue;") && !flat.contains("returnfalse") || t.contains("ALLOW_ALL") || t.contains("NoopHostnameVerifier") {
                    self.spot(IssueKind::WeakSecurity, 3, l, "어떤 서버 이름이든 받아들여 인증서 확인이 소용없음");
                }
            }
            "proceed" if st.fns.iter().any(|f| f.name == "onReceivedSslError") => self.spot(IssueKind::WeakSecurity, 3, l, "인증서 오류를 무시하고 계속 접속함"),
            "File" | "FileInputStream" | "FileReader" | "FileOutputStream" | "FileWriter" => self.jvm_path_taint(c, st, l),
            "get" if c.owner == "Paths" => self.jvm_path_taint(c, st, l),
            "of" if c.owner == "Path" => self.jvm_path_taint(c, st, l),
            "URL" | "create" | "URI" if c.name != "create" || c.owner == "URI" => {
                if first.is_some_and(|a| self.jvm_tainted(a, st) && !self.t(a).starts_with("\"http")) && !self.checked_in(st, &[".contains(", "getHost(", ".host", ".startsWith("]) {
                    self.spot(IssueKind::WebTaint, 3, l, format!("요청에서 온 주소로 접속함: {}", short(self.t(n))));
                }
            }
            "sendRedirect" | "respondRedirect" if first.is_some_and(|a| self.jvm_tainted(a, st)) && !self.checked_in(st, &[".startsWith(", ".contains("]) => {
                self.spot(IssueKind::WebTaint, 2, l, "요청에서 온 주소로 넘겨 보냄")
            }
            "println" | "print" | "write" | "append" if (c.owner.contains("getWriter()") || c.owner.ends_with(".writer") || base == "PrintWriter") && first.is_some_and(|a| self.t(a).contains('<') && self.jvm_tainted(a, st)) => {
                self.spot(IssueKind::WebTaint, 3, l, format!("요청에서 온 값을 HTML 에 그대로 넣음: {}", short(self.t(first.unwrap()))))
            }
            "compile" if c.owner == "Pattern" && st.depth() > 0 && first.is_some_and(|a| self.jvm_steady(a, st)) => self.spot(IssueKind::LoopWaste, 2, l, "같은 정규식을 한 바퀴마다 다시 읽어 만듦"),
            "Regex" if st.depth() > 0 && first.is_some_and(|a| self.jvm_steady(a, st)) => self.spot(IssueKind::LoopWaste, 2, l, "같은 정규식을 한 바퀴마다 다시 읽어 만듦"),
            "toRegex" if st.depth() > 0 && c.at.is_some_and(|a| self.jvm_literal(a)) => self.spot(IssueKind::LoopWaste, 2, l, "같은 정규식을 한 바퀴마다 다시 읽어 만듦"),
            "ObjectMapper" | "Gson" | "SecureRandom" | "jacksonObjectMapper" if st.depth() > 0 && c.args.is_empty() => {
                self.spot(IssueKind::LoopWaste, 2, l, format!("만드는 데 오래 걸리는 {} 를 한 바퀴마다 새로 만듦", c.name))
            }
            "contains" | "indexOf" if st.outer(c.owner).is_some() && matches!(base, "List" | "ArrayList" | "MutableList" | "LinkedList") && self.t(st.fun().node).contains(&format!("{}.add(", c.owner)) => {
                self.spot(IssueKind::Quadratic, 1, l, format!("한 바퀴마다 목록 {} 을 처음부터 훑음", c.owner))
            }
            "get" if base == "LinkedList" && st.outer(c.owner).is_some() => self.spot(IssueKind::Quadratic, 2, l, format!("연결 목록 {} 에서 순번으로 꺼낼 때마다 처음부터 따라감", c.owner)),
            "remove" | "removeAt" if st.outer(c.owner).is_some() && matches!(base, "ArrayList" | "MutableList") && first.is_some_and(|a| self.t(a) == "0") => {
                self.spot(IssueKind::Quadratic, 1, l, format!("{} 의 맨 앞을 지울 때마다 남은 원소를 모두 옮김", c.owner))
            }
            "abs" if c.owner == "Math" && first.is_some_and(|a| self.t(a).ends_with("hashCode()") || self.t(a).ends_with("nextInt()")) => {
                self.spot(IssueKind::SizeMath, 2, l, "가장 작은 정수는 abs 를 거쳐도 음수라 순번으로 쓰면 범위를 벗어남")
            }
            "run" if c.args.is_empty() && (base == "Thread" || c.owner.starts_with("new Thread(") || c.owner.starts_with("Thread(") || c.owner.starts_with("Thread {")) => {
                self.spot(IssueKind::OddCondition, 3, l, "run 은 새 스레드를 띄우지 않고 이 자리에서 돎. start 를 부르세요")
            }
            "wait" if c.args.len() <= 1 && st.depth() == 0 && (self.t(st.fun().node).contains("synchronized") || matches!(c.owner, "" | "this")) && self.src.contains("notify") => {
                self.spot(IssueKind::ThreadShared, 2, l, "wait 는 까닭 없이 깨어나기도 해서 조건을 while 로 다시 봐야 함")
            }
            "await" if base == "Condition" && st.depth() == 0 => self.spot(IssueKind::ThreadShared, 2, l, "await 는 까닭 없이 깨어나기도 해서 조건을 while 로 다시 봐야 함"),
            _ => {}
        }
        if !dropped {
            return;
        }
        match c.name {
            "mkdirs" | "mkdir" | "renameTo" | "createNewFile" | "delete" if is_file && c.args.len() == (c.name == "renameTo") as usize => {
                let sev = if c.name == "renameTo" { 2 } else { 1 };
                self.spot(IssueKind::IgnoredResult, sev, l, format!("{} 는 실패해도 예외 없이 false 만 돌려줌", c.name));
            }
            "trim" | "strip" | "toUpperCase" | "toLowerCase" | "uppercase" | "lowercase" | "replaceAll" | "substring" | "concat" if matches!(base, "String" | "") && !c.owner.is_empty() && (base == "String" || c.args.is_empty()) => {
                self.spot(IssueKind::IgnoredResult, 3, l, format!("{} 는 새 글을 돌려줄 뿐 원래 글을 바꾸지 않음", c.name))
            }
            "replace" if base == "String" => self.spot(IssueKind::IgnoredResult, 3, l, "replace 는 새 글을 돌려줄 뿐 원래 글을 바꾸지 않음"),
            "add" | "subtract" | "multiply" | "divide" | "setScale" | "negate" if matches!(base, "BigDecimal" | "BigInteger") => {
                self.spot(IssueKind::IgnoredResult, 3, l, format!("{base} 는 바뀌지 않는 값이라 {} 의 결과를 받아야 함", c.name))
            }
            "plusDays" | "minusDays" | "plusHours" | "plusMinutes" | "withDayOfMonth" => self.spot(IssueKind::IgnoredResult, 3, l, format!("{} 는 새 날짜를 돌려줄 뿐 원래 값을 바꾸지 않음", c.name)),
            "lock" if c.args.is_empty() && !c.owner.is_empty() => self.jvm_lock(n, c.owner, st),
            _ => {}
        }
    }

    fn jvm_path_taint(&mut self, c: &Call<'a>, st: &St<'a>, l: u32) {
        if let Some(a) = c.args.iter().find(|a| self.jvm_tainted(**a, st)) {
            if !self.checked_in(st, &[".startsWith(", "getCanonicalPath", "canonicalPath", "toRealPath", "FilenameUtils", ".contains("]) {
                self.spot(IssueKind::WebTaint, 3, l, format!("요청에서 온 값을 확인 없이 경로로 씀: {}", short(self.t(*a))));
            }
        }
    }

    /// `x.lock()` 뒤의 `x.unlock()` 이 finally 안에 있어야 한다.
    fn jvm_lock(&mut self, n: Node<'a>, owner: &'a str, st: &St<'a>) {
        let (mut free, mut safe) = (false, false);
        let want = format!("{owner}.unlock()");
        visit(st.fun().node, &mut |x| {
            if matches!(x.kind(), "finally_clause" | "finally_block") {
                safe |= self.t(x).contains(&want);
                return false;
            }
            free |= matches!(x.kind(), "method_invocation" | "call_expression") && self.t(x) == want;
            true
        });
        if free && !safe {
            self.spot(IssueKind::LeakPath, 2, line(n), format!("{owner} 를 잡고 푸는 사이에 예외가 나면 풀리지 않음. 푸는 일을 finally 에 두세요"));
        }
        // 잡은 줄 아래로 푸는 줄까지가 쥐고 있는 동안이다.
        let block = st.ups.iter().rev().take(2).find(|u| u.kind() == "block").copied();
        for s in block.map(named).unwrap_or_default().into_iter().filter(|s| s.start_byte() > n.end_byte()) {
            if self.t(s).starts_with(&want) {
                break;
            }
            self.jvm_held(line(n), owner, s, st);
        }
        let id = self.jvm_lock_id(owner, st);
        self.out.reentrant.push(tail(&id).to_string());
        self.out.locks.push((NONE, line(n), id));
    }

    fn jvm_lock_id(&self, t: &str, st: &St<'a>) -> String {
        let t = t.trim_start_matches("this.").replace("()", "");
        let class = st.fns.iter().rev().find(|f| f.name.starts_with(char::is_uppercase) && f.node.kind().contains("declaration")).map_or("", |f| f.name);
        match t.split_once('.') {
            Some((v, rest)) => format!("{}.{rest}", st.var(v).map_or(v, |v| v.ty)),
            None => format!("{class}.{t}"),
        }
    }

    /// lock 을 쥔 채 body 를 돈다.
    pub fn jvm_held(&mut self, l: u32, lock: &str, body: Node<'a>, st: &St<'a>) {
        let id = self.jvm_lock_id(lock, st);
        self.out.reentrant.push(tail(&id).to_string());
        self.out.locks.push((NONE, l, id.clone()));
        let mut inner = vec![];
        let mut calls = vec![];
        visit(body, &mut |x| {
            match x.kind() {
                "synchronized_statement" => inner.extend(x.named_child(0).and_then(|p| p.named_child(0)).map(|o| (line(x), self.t(o)))),
                "lambda_expression" | "class_body" => return false,
                "method_invocation" | "call_expression" => {
                    if let Some(c) = self.jvm_call(x) {
                        match c.name {
                            "synchronized" if self.kind == FileKind::Kotlin => inner.extend(c.args.first().map(|o| (line(x), self.t(*o)))),
                            "withLock" => inner.push((line(x), c.owner)),
                            "lock" if c.args.is_empty() && !c.owner.is_empty() => inner.push((line(x), c.owner)),
                            _ => calls.push((line(x), c.owner, c.name)),
                        }
                    }
                }
                _ => {}
            }
            true
        });
        for (at, o) in inner {
            let what = self.jvm_lock_id(o, st);
            if what != id {
                self.out.held.push(Held { sym: NONE, line: at, lock: id.clone(), call: false, what });
            }
        }
        for (at, o, f) in calls {
            let full = format!("{o}.{f}");
            let file = o.contains("File(") && matches!(f, "readLines" | "readText" | "readBytes" | "writeText" | "writeBytes" | "appendText" | "copyTo");
            if file || SLOW.contains(&full.as_str()) || f == "runBlocking" || f.ends_with("Blocking") {
                self.spot(IssueKind::LockHeld, 2, at, format!("{l}줄에서 잡은 {} 을 쥔 채 {full} 를 부름", tail(&id)));
            } else {
                self.out.held.push(Held { sym: NONE, line: at, lock: id.clone(), call: true, what: f.to_string() });
            }
        }
    }

    /// 지역 변수로 연 것을 닫는지 본다. block 은 선언을 담은 블록
    pub fn jvm_open(&mut self, name: &'a str, v: Node<'a>, st: &St<'a>) {
        let t = self.t(v);
        let opened = v.kind() != "object_creation_expression" && self.jvm_call(v).is_some_and(|c| {
            let io = matches!(c.name, "inputStream" | "outputStream" | "bufferedReader" | "bufferedWriter");
            io || c.name == "query" && c.owner.ends_with("ontentResolver") || c.name == "getConnection" && ["ataSource", "DriverManager", "ool"].iter().any(|w| c.owner.ends_with(w))
        });
        let made = opened || matches!(v.kind(), "object_creation_expression") || self.jvm_call(v).is_some_and(|c| matches!(c.owner, "" | "Files") && !c.name.starts_with(char::is_lowercase) || c.owner == "Files");
        // 코틀린은 getConnection() 을 connection 으로 쓴다.
        let prop = self.kind == FileKind::Kotlin && v.kind() == "navigation_expression" && (t.ends_with("ataSource.connection") || t.ends_with("ool.connection"));
        let cursor = opened && t.contains("ontentResolver");
        if !prop && !cursor && (!made || !OPEN.iter().any(|o| t.contains(o))) || st.fns.len() < 2 {
            return;
        }
        // `new BufferedReader(name)` 로 감싼 것을 닫으면 안쪽도 닫힌다.
        let mut also = vec![name];
        visit(st.fun().node, &mut |x| {
            let v = match x.kind() {
                "variable_declarator" => field(x, "name").zip(field(x, "value")),
                "property_declaration" => kid(x, "variable_declaration").and_then(|d| d.named_child(0)).zip(named(x).last().copied()),
                _ => None,
            };
            if let Some((w, v)) = v {
                let wraps = |c: Call<'a>| c.owner.is_empty() && ["Stream", "Reader", "Writer"].iter().any(|k| c.name.ends_with(k)) && c.args.first().is_some_and(|a| self.t(*a) == name);
                if self.jvm_call(v).is_some_and(wraps) {
                    also.push(self.t(w));
                }
            }
            true
        });
        if also.len() > 2 {
            return;
        }
        let name = also[also.len() - 1];
        let (mut closed, mut safe, mut moved) = (false, false, false);
        visit(st.fun().node, &mut |x| {
            if matches!(x.kind(), "finally_clause" | "finally_block" | "resource_specification") {
                safe |= has_word(self.t(x), name) && (x.kind() == "resource_specification" || self.t(x).contains("close"));
                return !safe;
            }
            match x.kind() {
                "return_statement" | "return_expression" | "yield_statement" => moved |= x.named_child(0).is_some_and(|r| self.t(r) == name || self.t(r).contains(&format!("({name}")) || self.t(r).contains(&format!(", {name}"))),
                "assignment_expression" | "assignment" => moved |= field(x, "right").is_some_and(|r| self.t(r) == name),
                "variable_declarator" => moved |= field(x, "value").is_some_and(|r| r.id() != v.id() && r.kind() != "method_invocation" && has_word(self.t(r), name)),
                // 다른 곳에 넘기면 누가 닫는지 여기서는 알 수 없다.
                "method_invocation" | "object_creation_expression" | "call_expression" => {
                    if let Some(c) = self.jvm_call(x) {
                        moved |= c.args.iter().any(|a| self.t(*a) == name);
                        safe |= c.owner == name && matches!(c.name, "use" | "useLines" | "copyTo") && c.name != "copyTo";
                        closed |= c.owner == name && c.name == "close";
                    }
                }
                _ => {}
            }
            true
        });
        let fix = if self.kind == FileKind::Java { "try (…) 로 여세요" } else { "use { } 로 여세요" };
        if safe || moved {
        } else if closed {
            self.spot(IssueKind::LeakPath, 1, line(v), format!("{name} 을 닫기 전에 예외가 나면 열린 채 남음. {fix}"));
        } else {
            self.spot(IssueKind::LeakPath, 2, line(v), format!("{name} 을 닫는 코드가 없음. {fix}"));
        }
    }

    /// 함수 안에서 만든 스레드 묶음은 닫지 않으면 스레드가 남는다.
    pub fn jvm_pool(&mut self, name: &'a str, v: Node<'a>, st: &St<'a>) {
        if st.fns.len() < 2 || !self.jvm_call(v).is_some_and(|c| c.owner == "Executors" && c.name.starts_with("new") && !c.name.contains("Virtual")) {
            return;
        }
        let mut kept = false;
        visit(st.fun().node, &mut |x| {
            match x.kind() {
                "return_statement" | "return_expression" | "assignment_expression" | "assignment" => kept |= named(x).last().is_some_and(|r| has_word(self.t(*r), name)),
                "method_invocation" | "object_creation_expression" | "call_expression" => {
                    if let Some(c) = self.jvm_call(x) {
                        kept |= c.owner == name && matches!(c.name, "shutdown" | "shutdownNow" | "close" | "use" | "asCoroutineDispatcher") || c.args.iter().any(|a| has_word(self.t(*a), name) && !a.kind().starts_with("lambda"));
                    }
                }
                _ => {}
            }
            !kept
        });
        if !kept {
            self.spot(IssueKind::LeakPath, 2, line(v), format!("{name} 의 스레드를 끝내지 않아 부를 때마다 스레드가 쌓임. shutdown 을 부르세요"));
        }
    }

    /// 끝까지 도는 반복에서 다음 원소를 본다. test 는 반복 안에서 끝을 가려내는 말
    pub fn jvm_next(&mut self, xs: &str, i: &str, body: Node<'a>) {
        if i.is_empty() || xs.is_empty() {
            return;
        }
        let t = self.t(body);
        for want in [format!("{xs}[{i} + 1]"), format!("{xs}.get({i} + 1)")] {
            let Some(p) = t.find(&want) else { continue };
            // 앞에서 순번을 견주면 끝을 가려낸 것이다.
            let asks = ["<", ">", "==", "!=", "lastIndex"].iter().any(|o| t[..p].lines().any(|l| l.contains(o) && has_word(l, i) && (l.contains("if") || l.contains("&&") || l.contains("||") || l.contains('?') || l.contains("while"))));
            if !asks {
                self.spot(IssueKind::Bounds, 3, walk::line_at(self.src, body.start_byte() + p), format!("끝까지 도는 동안 {want} 를 읽어 마지막에 범위를 벗어남"));
            }
        }
    }

    /// 도는 목록을 그 안에서 바꾸는 것
    pub fn jvm_mutates(&mut self, over: &'a str, body: Node<'a>, st: &St<'a>) {
        let name = [".keySet()", ".values()", ".entrySet()", ".keys", ".values", ".entries"].iter().find_map(|s| over.strip_suffix(s)).unwrap_or(over);
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')) || name.chars().all(|c| c.is_numeric()) || st.var(name).is_some_and(|v| [v.ty, v.val.map_or("", |x| self.t(x))].iter().any(|t| t.contains("Concurrent") || t.contains("CopyOnWrite"))) || self.src.contains("CopyOnWriteArray") {
            return;
        }
        let nodes = flat(body, |x| !matches!(x.kind(), "class_body"));
        for &(x, up) in &nodes {
            if !matches!(x.kind(), "method_invocation" | "call_expression") {
                continue;
            }
            let Some(c) = self.jvm_call(x).filter(|c| c.owner == name) else { continue };
            let changes = matches!(c.name, "add" | "addAll" | "remove" | "removeAll" | "removeIf" | "removeAt" | "clear") || (c.name == "put" && over != name && !c.args.first().is_some_and(|a| st.var(self.t(*a)).is_none()));
            if !changes {
                continue;
            }
            // 바꾸자마자 떠나면 괜찮다.
            let mut at = up;
            let mut gone = false;
            while let Some(p) = nodes.get(at) {
                if matches!(p.0.kind(), "block" | "switch_block_statement_group") {
                    gone = named(p.0).iter().any(|s| s.start_byte() > x.start_byte() && matches!(s.kind(), "break_statement" | "return_statement" | "return_expression") || s.start_byte() > x.start_byte() && self.t(*s) == "break");
                    break;
                }
                at = p.1;
            }
            if !gone && !self.t(body).trim_end_matches(['}', ' ', '\n']).ends_with("break;") {
                self.spot(IssueKind::LoopMutation, 3, line(x), format!("돌고 있는 {name} 을 바꿔 ConcurrentModificationException 이 남"));
            }
        }
    }

    /// 같은 스레드에서만 만지지 않는 자리에서 필드를 잠금 없이 바꾼다.
    pub fn jvm_race(&mut self, x: Node<'a>, st: &St<'a>, call: Option<&str>) {
        let t = self.t(x).trim_start_matches("this.");
        // 이름이 이 함수들 가운데 어디서 선언됐는지. 지역 변수면 스레드마다 다를 수 있다.
        let Some(at) = st.fns.iter().rposition(|f| f.vars.contains_key(t)) else { return };
        let class = |f: &super::walk::Fun| matches!(f.node.kind(), "class_body" | "class_declaration" | "object_declaration" | "companion_object");
        if !class(&st.fns[at]) {
            return;
        }
        if call.is_some() {
            let v = &st.fns[at].vars[t];
            let made = v.val.map_or("", |v| self.t(v));
            if !["new HashMap", "new ArrayList", "new LinkedHashMap", "new HashSet", "mutableMapOf", "mutableListOf", "mutableSetOf", "HashMap", "arrayListOf"].iter().any(|k| made.starts_with(k)) {
                return;
            }
        }
        // 필드와 이 자리 사이에 스레드를 띄우는 호출이 있는가
        let from = st.fns[at].node;
        let mut spawn = false;
        for u in st.ups.iter().rev().take_while(|u| u.id() != from.id()) {
            if u.kind() == "synchronized_statement" {
                return;
            }
            let Some(c) = self.jvm_call(*u) else { continue };
            if matches!(c.name, "synchronized" | "withLock" | "withPermit") {
                return;
            }
            let pool = matches!(c.name, "submit" | "execute" | "runAsync" | "supplyAsync") && !st.var(c.owner).and_then(|v| v.val).is_some_and(|v| self.t(v).contains("SingleThread"));
            let one = matches!(c.name, "Thread" | "thread") && c.owner.is_empty();
            let lambda = c.args.iter().any(|a| matches!(a.kind(), "lambda_expression" | "lambda_literal"));
            if (pool || one) && lambda {
                spawn = !self.t(*u).contains(".lock()");
                break;
            }
        }
        if spawn {
            let what = match call {
                Some(f) => format!("여러 스레드에서 도는 자리에서 잠금 없이 {t}.{f} 를 부름"),
                None => format!("여러 스레드에서 도는 자리에서 잠금 없이 {t} 를 바꿔 더한 것이 사라질 수 있음"),
            };
            self.spot(IssueKind::ThreadShared, 2, line(x), what);
        }
    }

    /// `xs[xs.length]`
    pub fn past_end(&mut self, l: u32, a: &str, i: &str) {
        if i.strip_prefix(a).is_some_and(|r| matches!(r, ".length" | ".size")) {
            self.spot(IssueKind::Bounds, 3, l, format!("{a}[{i}] 는 마지막 원소의 다음 자리"));
        }
    }

    /// 파일 맨 위의 객체 from 을 name 으로 받아 고치면 다음에 쓰는 곳도 바뀐다.
    pub fn shared_alias(&mut self, name: &str, from: &str, st: &St<'a>) {
        let mut at = None;
        visit(st.fun().node, &mut |x| {
            let hit = match x.kind() {
                "call_expression" => {
                    let f = self.t(x.named_child(0).unwrap_or(x));
                    f.starts_with(&format!("{name}.")) && matches!(tail(f), "push" | "unshift" | "splice" | "add" | "addAll" | "put" | "remove" | "clear")
                }
                "assignment_expression" | "assignment" => field(x, "left").is_some_and(|a| self.t(a).starts_with(&format!("{name}.")) || self.t(a).starts_with(&format!("{name}["))),
                _ => false,
            };
            if hit {
                at = at.or(Some(line(x)));
            }
            true
        });
        if let Some(l) = at {
            self.spot(IssueKind::SharedDefault, 2, l, format!("{name} 은 복사본이 아니라 모두가 쓰는 {from} 이라 다른 곳의 값도 바뀜"));
        }
    }

    /// 한 바퀴 도는 동안 바뀌지 않는 인자인가
    fn jvm_steady(&self, a: Node<'a>, st: &St<'a>) -> bool {
        self.jvm_literal(a) || a.kind() == "identifier" && st.outer(self.t(a)).is_some_and(|v| v.depth == 0)
    }

    /// equals 를 고치고 hashCode 를 고치지 않은 클래스
    pub fn jvm_equals(&mut self, names: &[(&'a str, u32)]) {
        if let Some(e) = names.iter().find(|n| n.0 == "equals").filter(|_| !names.iter().any(|n| n.0 == "hashCode")) {
            self.spot(IssueKind::OddCondition, 2, e.1, "equals 만 고치고 hashCode 를 고치지 않아 HashMap 과 HashSet 에서 찾지 못함");
        }
    }

    /// 확인하고 잠그고 다시 확인하는 방법은 필드가 volatile 이어야 옳다.
    pub fn jvm_twice(&mut self, n: Node<'a>, cond: &'a str, st: &St<'a>) {
        let c = cond.trim_matches(['(', ')']);
        let Some(x) = c.strip_suffix("== null").map(|x| x.trim().trim_start_matches("this.")) else { return };
        let t = self.t(n);
        let Some((_, inner)) = t.split_once("synchronized") else { return };
        if inner.contains(c) && st.var(x).is_some_and(|v| v.depth == 0 && !v.ty.starts_with("volatile ")) {
            self.spot(IssueKind::ThreadShared, 3, line(n), format!("{x} 이 volatile 이 아니라 다른 스레드가 덜 만들어진 객체를 볼 수 있음"));
        }
    }
}
