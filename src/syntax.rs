//! 코드 화면의 색 입히기. 한 줄씩 보고, 여러 줄에 걸친 주석과 문자열만 상태로 넘긴다.
use crate::model::FileKind;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Plain,
    Keyword,
    Text,
    Comment,
    Number,
    Call,
    Type,
}

/// 줄이 시작될 때의 상태
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    #[default]
    Code,
    Comment,
    /// 끝나지 않은 큰따옴표 문자열 (Rust)
    Quote,
    Triple(u8),
    /// 끝나지 않은 백틱 문자열 (JavaScript)
    Tick,
}

const C: &[&str] = &[
    "auto", "bool", "break", "case", "catch", "char", "class", "const", "constexpr", "continue", "default", "delete", "do",
    "double", "else", "enum", "explicit", "extern", "false", "float", "for", "friend", "goto", "if", "inline", "int", "long",
    "namespace", "new", "noexcept", "nullptr", "operator", "override", "private", "protected", "public", "register", "return",
    "short", "signed", "sizeof", "static", "struct", "switch", "template", "this", "throw", "true", "try", "typedef",
    "typename", "union", "unsigned", "using", "virtual", "void", "volatile", "while",
];
const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static",
    "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
];
const PYTHON: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "False",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass",
    "raise", "return", "self", "True", "try", "while", "with", "yield",
];

const TS: &[&str] = &[
    "abstract", "any", "as", "async", "await", "boolean", "break", "case", "catch", "class", "const", "continue", "debugger",
    "declare", "default", "delete", "do", "else", "enum", "export", "extends", "false", "finally", "for", "from", "function",
    "if", "implements", "import", "in", "instanceof", "interface", "keyof", "let", "namespace", "never", "new", "null",
    "number", "of", "override", "private", "protected", "public", "readonly", "return", "satisfies", "static", "string",
    "super", "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "unknown", "var", "void", "while", "yield",
];
const JAVA: &[&str] = &[
    "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class", "continue", "default", "do", "double",
    "else", "enum", "extends", "false", "final", "finally", "float", "for", "if", "implements", "import", "instanceof", "int",
    "interface", "long", "native", "new", "null", "package", "permits", "private", "protected", "public", "record", "return",
    "sealed", "short", "static", "super", "switch", "synchronized", "this", "throw", "throws", "transient", "true", "try",
    "var", "void", "volatile", "while", "yield",
];
const KOTLIN: &[&str] = &[
    "abstract", "actual", "annotation", "as", "break", "by", "catch", "class", "companion", "const", "continue", "crossinline",
    "data", "do", "else", "enum", "expect", "false", "final", "finally", "for", "fun", "if", "import", "in", "init", "inline",
    "inner", "interface", "internal", "is", "it", "lateinit", "null", "object", "open", "operator", "out", "override", "package",
    "private", "protected", "public", "reified", "return", "sealed", "super", "suspend", "this", "throw", "true", "try",
    "typealias", "val", "value", "var", "vararg", "when", "where", "while",
];

pub fn line(kind: FileKind, s: &str, mut st: State) -> (Vec<(Range<usize>, Class)>, State) {
    let words = match kind {
        FileKind::C | FileKind::Cpp => C,
        FileKind::Rust => RUST,
        FileKind::Python => PYTHON,
        FileKind::Ts | FileKind::Js => TS,
        FileKind::Java => JAVA,
        FileKind::Kotlin => KOTLIN,
        _ => return (vec![(0..s.len(), Class::Plain)], State::Code),
    };
    let py = kind == FileKind::Python;
    let b = s.as_bytes();
    let mut out: Vec<(Range<usize>, Class)> = vec![];
    let mut push = |r: Range<usize>, c: Class| {
        if r.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(l) if l.1 == c && l.0.end == r.start => l.0.end = r.end,
            _ => out.push((r, c)),
        }
    };
    let mut i = 0;
    while i < b.len() {
        let rest = &s[i..];
        let find = |t: &str| rest.find(t).map(|n| i + n + t.len());
        match st {
            State::Comment => {
                let e = find("*/");
                push(i..e.unwrap_or(b.len()), Class::Comment);
                i = e.unwrap_or(b.len());
                if e.is_some() {
                    st = State::Code;
                }
                continue;
            }
            State::Triple(q) => {
                let e = find(if q == b'"' { "\"\"\"" } else { "'''" });
                push(i..e.unwrap_or(b.len()), Class::Text);
                i = e.unwrap_or(b.len());
                if e.is_some() {
                    st = State::Code;
                }
                continue;
            }
            State::Tick => {
                let (e, done) = quote_end(b, i, b'`');
                push(i..e, Class::Text);
                i = e;
                if done {
                    st = State::Code;
                }
                continue;
            }
            State::Quote => {
                let (e, done) = quote_end(b, i, b'"');
                push(i..e, Class::Text);
                i = e;
                if done {
                    st = State::Code;
                }
                continue;
            }
            State::Code => {}
        }
        let c = b[i];
        if (py && c == b'#') || (!py && rest.starts_with("//")) {
            push(i..b.len(), Class::Comment);
            break;
        }
        if !py && rest.starts_with("/*") {
            push(i..i + 2, Class::Comment);
            i += 2;
            st = State::Comment;
            continue;
        }
        if (py || kind.is_jvm()) && rest.starts_with("\"\"\"") || py && rest.starts_with("'''") {
            push(i..i + 3, Class::Text);
            i += 3;
            st = State::Triple(c);
            continue;
        }
        if kind.is_script() && c == b'`' {
            push(i..i + 1, Class::Text);
            i += 1;
            st = State::Tick;
            continue;
        }
        // Rust 의 'a 는 수명이지 문자가 아니다.
        let lifetime = kind == FileKind::Rust && c == b'\'' && {
            let mut cs = rest[1..].chars();
            let first = cs.next();
            first != Some('\\') && cs.next() != Some('\'')
        };
        if c == b'"' || (c == b'\'' && !lifetime) {
            let (e, done) = quote_end(b, i + 1, c);
            push(i..e, Class::Text);
            i = e;
            if !done && kind == FileKind::Rust && c == b'"' {
                st = State::Quote;
            }
            continue;
        }
        let ch = rest.chars().next().unwrap();
        if ch.is_ascii_digit() {
            let n = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')).unwrap_or(rest.len());
            push(i..i + n, Class::Number);
            i += n;
        } else if ch.is_alphabetic() || ch == '_' {
            let n = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
            let w = &rest[..n];
            let k = if words.contains(&w) {
                Class::Keyword
            } else if rest[n..].starts_with('(') || rest[n..].starts_with("!(") {
                Class::Call
            } else if ch.is_uppercase() && w.contains(|c: char| c.is_lowercase()) {
                Class::Type
            } else {
                Class::Plain
            };
            push(i..i + n, k);
            i += n;
        } else {
            push(i..i + ch.len_utf8(), Class::Plain);
            i += ch.len_utf8();
        }
    }
    (out, st)
}

/// 닫는 따옴표 바로 뒤의 자리와, 이 줄에서 닫혔는지
fn quote_end(b: &[u8], mut i: usize, q: u8) -> (usize, bool) {
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
        } else if b[i] == q {
            return (i + 1, true);
        } else {
            i += 1;
        }
    }
    (b.len(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_cover_every_line() {
        let src = "fn f<'a>(x: &'a str) { let c = '\\''; let s = \"한글 \\\" // no\"; /* 주석\n 계속 */ g(1.5) } // 끝\n#include \"a.h\"\n'''문서\n끝''' x = 'y\\";
        for k in [FileKind::C, FileKind::Cpp, FileKind::Rust, FileKind::Python, FileKind::Ts, FileKind::Java, FileKind::Kotlin, FileKind::Doc] {
            let mut st = State::Code;
            for l in src.lines() {
                let (v, n) = line(k, l, st);
                st = n;
                let mut at = 0;
                for (r, _) in &v {
                    assert_eq!(r.start, at);
                    assert!(l.is_char_boundary(r.end), "{k:?} {l}");
                    at = r.end;
                }
                assert_eq!(at, l.len(), "{k:?} {l}");
            }
        }
    }

    #[test]
    fn knows_strings_comments_and_lifetimes() {
        let of = |k, s: &'static str| line(k, s, State::Code).0.into_iter().map(|(r, c)| (&s[r], c)).collect::<Vec<_>>();
        assert!(of(FileKind::Rust, "x: &'a str, g(1)").contains(&("g", Class::Call)));
        assert_eq!(of(FileKind::Python, "a # \"b\"").last().unwrap(), &("# \"b\"", Class::Comment));
        assert_eq!(line(FileKind::Ts, "x = `a ${b}", State::Code).1, State::Tick);
        assert_eq!(line(FileKind::Ts, "c` + f()", State::Tick).0[0], (0..2, Class::Text));
        assert_eq!(line(FileKind::Kotlin, "x = \"\"\"a", State::Code).1, State::Triple(b'"'));
        assert_eq!(line(FileKind::Cpp, "a /* b", State::Code).1, State::Comment);
        assert_eq!(line(FileKind::Python, "x = \"\"\"a", State::Code).1, State::Triple(b'"'));
    }
}
