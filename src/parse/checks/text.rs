//! 언어와 관계없이 보는 것: 비밀값, 남은 주석, 되풀이해 적은 숫자
use super::*;

/// 비밀번호나 열쇠를 담는 이름인가
pub fn secret_name(s: &str) -> bool {
    // `apiKey` 는 `api_key` 로 본다.
    let mut n = String::with_capacity(s.len() + 4);
    let mut low = false;
    for c in s.chars() {
        if c.is_uppercase() && low {
            n.push('_');
        }
        low = c.is_lowercase();
        n.extend(c.to_lowercase());
    }
    ["password", "passwd", "secret", "api_key", "apikey", "private_key", "access_key", "auth_token", "access_token", "session_id", "otp"]
        .iter()
        .any(|k| n.contains(k))
        || n == "token"
        || n.ends_with("_token") && !["pad", "eos", "bos", "unk", "sep", "cls", "mask", "next", "last", "num", "max", "new", "special", "stop", "start", "end"].iter().any(|k| n.starts_with(k))
}

/// 진짜 비밀값처럼 보이는 문자열인가
fn secret_value(name: &str, v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    let fake = ["your", "xxx", "example", "changeme", "dummy", "placeholder", "test", "none", "null", "todo", "****", "password", "secret", "<", "{", "$", "%", "/", "env"];
    if v.len() < 8 || v.contains(char::is_whitespace) || fake.iter().any(|f| l.contains(f)) {
        return false;
    }
    let (d, a) = (v.chars().any(|c| c.is_ascii_digit()), v.chars().any(|c| c.is_ascii_alphabetic()));
    // 열쇠 이름은 `user_token` 같은 항목 이름일 때도 많아 더 까다롭게 본다.
    let key = !name.to_ascii_lowercase().contains("passw");
    d && a && (!key || v.len() >= 16)
}

fn known_key(v: &str) -> Option<&'static str> {
    let long = |p: &str, n: usize| v.strip_prefix(p).is_some_and(|r| r.len() >= n && r.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')));
    if v.contains("-----BEGIN") && v.contains("PRIVATE KEY") {
        Some("개인 키")
    } else if long("AKIA", 16) {
        Some("AWS 접근 키")
    } else if long("ghp_", 30) || long("github_pat_", 30) {
        Some("GitHub 토큰")
    } else if long("AIza", 30) {
        Some("Google API 키")
    } else if v.starts_with("sk") && ["test", "example", "0123456789", "fake", "xxxx"].iter().any(|w| v.contains(w)) {
        None
    } else if long("sk-", 24) || long("sk_live_", 16) {
        Some("서비스 비밀 키")
    } else if long("xoxb-", 20) || long("xoxp-", 20) {
        Some("Slack 토큰")
    } else if long("hf_", 30) {
        Some("Hugging Face 토큰")
    } else {
        None
    }
}

/// 심볼 위나 본문 첫머리에 설명이 있는가. at 은 1부터 센 줄
pub fn documented(lines: &[&str], at: usize, kind: FileKind) -> bool {
    if kind == FileKind::Python {
        let from = at.saturating_sub(1);
        let head = lines[from.min(lines.len())..].iter().take(20).position(|l| l.split('#').next().unwrap_or("").trim_end().ends_with(':'));
        let doc = head.and_then(|h| lines.get(from + h + 1)).map(|l| l.trim_start());
        return doc.is_some_and(|l| ["\"\"\"", "'''", "r\"\"\"", "\"", "'", "#"].iter().any(|q| l.starts_with(q)));
    }
    let above = lines[..at.saturating_sub(1).min(lines.len())].iter().rev().map(|l| l.trim()).find(|l| !l.starts_with("#[") && !l.starts_with("template") && !l.starts_with("__") && !(l.starts_with('@') && (kind.is_script() || kind.is_jvm())));
    above.is_some_and(|l| l.starts_with("//") || l.starts_with('*') || l.ends_with("*/"))
}

impl<'a> Ck<'a> {
    pub fn text(&mut self, root: Node<'a>) {
        let mut comments: Vec<Node> = vec![];
        let mut strings: Vec<(Node, Option<&'a str>)> = vec![];
        // 이름과 문자열이 만나는 자리: 대입, 이름 붙인 인자, 사전, 선언
        fn go<'a>(ck: &Ck<'a>, n: Node<'a>, name: Option<&'a str>, comments: &mut Vec<Node<'a>>, strings: &mut Vec<(Node<'a>, Option<&'a str>)>, depth: u32) {
            if depth > MAX_DEPTH {
                return;
            }
            let k = n.kind();
            if k.ends_with("comment") {
                comments.push(n);
                return;
            }
            if matches!(k, "string" | "string_literal" | "raw_string_literal" | "template_string" | "multiline_string_literal") {
                strings.push((n, name));
                return;
            }
            let own = match k {
                "assignment" | "assignment_expression" => field(n, "left"),
                "keyword_argument" | "default_parameter" | "const_item" | "static_item" => field(n, "name"),
                "pair" => field(n, "key"),
                "init_declarator" => field(n, "declarator"),
                "variable_declarator" | "public_field_definition" => field(n, "name"),
                // 코틀린은 값에 이름표가 없어 마지막 자식을 본다.
                "property_declaration" => jvm::kid(n, "variable_declaration").and_then(|v| v.named_child(0)),
                "let_declaration" => field(n, "pattern"),
                "preproc_def" => field(n, "name"),
                _ => None,
            };
            let value = own.map(|_| field(n, "right").or_else(|| field(n, "value")).or_else(|| if k == "property_declaration" { named(n).last().copied() } else { None }));
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                let pass = if value.flatten().is_some_and(|v| v.id() == ch.id()) {
                    own.map(|o| ck.t(o))
                } else if matches!(k, "reference_expression" | "concatenated_string" | "parenthesized_expression") {
                    name
                } else {
                    None
                };
                go(ck, ch, pass, comments, strings, depth + 1);
            }
            if k == "preproc_def" {
                if let (Some(o), Some(v)) = (own, field(n, "value")) {
                    if ck.t(v).trim().starts_with('"') {
                        strings.push((v, Some(ck.t(o))));
                    }
                }
            }
        }
        go(self, root, None, &mut comments, &mut strings, 0);
        for (n, name) in strings {
            let v = self.t(n).trim().trim_start_matches(['r', 'b', 'u', 'f']).trim_matches(['"', '\'', '#', '`']);
            let l = line(n);
            if let Some(what) = known_key(v) {
                self.spot(IssueKind::HardSecret, 3, l, format!("{what} 로 보이는 값이 코드에 적혀 있음"));
            } else if let Some(name) = name.map(|n| n.trim_matches(['"', '\'', '*'])).filter(|n| secret_name(n) && secret_value(n, v)) {
                self.spot(IssueKind::HardSecret, 3, l, format!("{} 의 값이 코드에 적혀 있음", tail(name).split('[').next().unwrap_or(name)));
            } else if let Some((user, rest)) = v.split_once("://").and_then(|x| x.1.split_once('@')).and_then(|x| x.0.split_once(':')) {
                let plain = !rest.is_empty() && !rest.contains(['{', '$', '%', '<', '/', ' ']) && !user.contains(['/', ' ', '{']);
                if plain && !["password", "pass", "pwd"].contains(&rest) {
                    self.spot(IssueKind::HardSecret, 3, l, "주소 안에 비밀번호가 적혀 있음");
                }
            }
        }
        self.comments(&comments);
    }

    fn comments(&mut self, all: &[Node<'a>]) {
        let mut debt: Vec<(u32, &str)> = vec![];
        // (첫 줄, 끝 줄, 코드로 보이는 줄, 모든 줄)
        let mut runs: Vec<(u32, u32, u32, u32)> = vec![];
        // 식만 늘어놓은 것은 설명일 때가 많다. 부르거나 갈라지는 줄이 있어야 코드로 본다.
        let mut acts: Vec<bool> = vec![];
        for n in all {
            let t = self.t(*n);
            for w in ["FIXME", "HACK", "XXX", "TODO"] {
                let tag = t.match_indices(w).any(|(i, _)| {
                    let end = t[i + w.len()..].chars().next();
                    !t[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') && end.is_none_or(|c| matches!(c, ':' | '(' | ' ' | '\n' | '!'))
                });
                if tag {
                    debt.push((line(*n), w));
                    break;
                }
            }
            // 문서 주석 안의 예제는 남은 코드가 아니다.
            if ["///", "//!", "/**", "/*!"].iter().any(|p| t.starts_with(p)) {
                continue;
            }
            let (from, to) = (line(*n), n.end_position().row as u32 + 1);
            let (mut code, mut total) = (0, 0);
            let mut act = self.kind != FileKind::Python;
            let mut told = false;
            for l in t.lines() {
                let l = l.trim().trim_start_matches("//").trim_start_matches("/*").trim_end_matches("*/").trim_start_matches('#').trim();
                if l.is_empty() {
                    continue;
                }
                total += 1;
                let c = self.codey(l);
                code += c as u32;
                act |= c && (l.ends_with(':') || l.starts_with("return") || (l.ends_with(')') && !l.contains(" = ")));
                // `아래와 같다:` 로 시작하는 주석은 그 코드를 설명하는 글이다.
                told |= !c && code == 0 && l.ends_with(':');
            }
            match runs.last_mut() {
                Some(r) if from <= r.1 + 1 => {
                    r.1 = to;
                    r.2 += code;
                    r.3 += total;
                    *acts.last_mut().unwrap() |= act;
                    if told && r.2 == 0 {
                        // 뒤에 나오는 코드를 세지 않게 한다.
                        r.3 += 1000;
                    }
                }
                _ => {
                    runs.push((from, to, code, total + if told { 1000 } else { 0 }));
                    acts.push(act);
                }
            }
        }
        for ((from, to, code, total), act) in runs.into_iter().zip(acts) {
            if act && code >= 5 && code * 10 >= total * 6 {
                self.spot(IssueKind::DeadComment, if code >= 20 { 2 } else { 1 }, from, format!("{from}~{to}줄에 주석으로 남은 코드 {code}줄"));
            }
        }
        let hard = debt.iter().filter(|d| d.1 != "TODO").count();
        if hard > 0 || debt.len() >= 3 {
            for (l, w) in debt {
                self.spot(IssueKind::DebtNote, 1, l, w);
            }
        }
    }

    fn codey(&self, l: &str) -> bool {
        if self.kind == FileKind::Python {
            let head = l.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.'))).next().unwrap_or("");
            let rest = l[head.len()..].trim_start();
            let block = matches!(head, "if" | "for" | "while" | "def" | "class" | "with" | "elif" | "try" | "else" | "except") && l.ends_with(':');
            let call = !head.is_empty() && rest.starts_with('(') && l.ends_with(')') && !head.ends_with('.');
            let set = !head.is_empty() && !head.ends_with('.') && ["= ", "+= ", "-= "].iter().any(|o| rest.starts_with(o));
            return block || call || set || matches!(head, "return" | "import") && !l.ends_with('.');
        }
        let end = l.split("//").next().unwrap_or("").trim_end();
        end.ends_with(';') || matches!(end, "{" | "}" | "};" | "})" | "});") || (end.ends_with('{') && end.contains(['(', '=']))
    }

    pub fn number(&mut self, t: &str, l: u32) {
        let v = t.trim_end_matches(['f', 'F', 'l', 'L', 'u', 'U']).replace(['_', '\''], "");
        if v.starts_with("0x") || v.starts_with("0b") || !v.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return;
        }
        // 4096.0 과 4096 은 같은 수다.
        let v = v.strip_suffix(".0").map(str::to_string).unwrap_or(v);
        let digits: String = v.split(['e', 'E']).next().unwrap_or("").chars().filter(|c| c.is_ascii_digit()).collect();
        let sig = digits.trim_matches('0').len();
        let pi = v.starts_with("3.14");
        let whole: Option<u64> = v.parse().ok();
        // 2의 거듭제곱, 연도, 자리표시로 쓰는 수는 뜻이 스스로 드러난다.
        let plain = whole.is_some_and(|n| n.is_power_of_two() || (n + 1).is_power_of_two() || (1900..2100).contains(&n) || (19_000_101..=21_001_231).contains(&n) || matches!(n, 1234 | 12345 | 123456 | 1337));
        if (sig >= 4 || pi || (sig == 3 && whole.is_some_and(|n| n > 1000))) && !plain {
            self.out.numbers.push((if pi { "3.14…".into() } else { v }, NONE, l));
        }
    }
}
