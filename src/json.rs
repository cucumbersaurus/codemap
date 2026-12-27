//! 설정 파일을 읽는 작은 JSON 해석기. tsconfig 에 흔한 주석과 끝 쉼표도 받아들인다.

pub enum Json {
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
    Other,
}

impl Json {
    pub fn get(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Map(m) => m.iter().find(|x| x.0 == k).map(|x| &x.1),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(s) => Some(s),
            _ => None,
        }
    }
}

pub fn parse(s: &str) -> Option<Json> {
    value(s.as_bytes(), &mut 0, 0)
}

fn skip(b: &[u8], i: &mut usize) {
    while *i < b.len() {
        if b[*i..].starts_with(b"//") {
            while *i < b.len() && b[*i] != b'\n' {
                *i += 1;
            }
        } else if b[*i..].starts_with(b"/*") {
            *i += 2;
            while *i < b.len() && !b[*i..].starts_with(b"*/") {
                *i += 1;
            }
            *i = (*i + 2).min(b.len());
        } else if b[*i].is_ascii_whitespace() || b[*i] == b',' || b[*i] == b':' || b[*i] >= 0xEF && *i < 3 {
            *i += 1;
        } else if *i < 3 && b[0] == 0xEF {
            *i += 1;
        } else {
            return;
        }
    }
}

fn value(b: &[u8], i: &mut usize, depth: u32) -> Option<Json> {
    skip(b, i);
    if depth > 100 {
        return None;
    }
    match *b.get(*i)? {
        b'"' => string(b, i).map(Json::Text),
        b'{' => {
            *i += 1;
            let mut m = vec![];
            loop {
                skip(b, i);
                if *b.get(*i)? == b'}' {
                    *i += 1;
                    return Some(Json::Map(m));
                }
                let k = string(b, i)?;
                m.push((k, value(b, i, depth + 1)?));
            }
        }
        b'[' => {
            *i += 1;
            let mut v = vec![];
            loop {
                skip(b, i);
                if *b.get(*i)? == b']' {
                    *i += 1;
                    return Some(Json::List(v));
                }
                v.push(value(b, i, depth + 1)?);
            }
        }
        _ => {
            let from = *i;
            while *i < b.len() && (b[*i].is_ascii_alphanumeric() || matches!(b[*i], b'-' | b'+' | b'.')) {
                *i += 1;
            }
            (*i > from).then_some(Json::Other)
        }
    }
}

fn string(b: &[u8], i: &mut usize) -> Option<String> {
    if *b.get(*i)? != b'"' {
        return None;
    }
    *i += 1;
    let mut out = vec![];
    loop {
        match *b.get(*i)? {
            b'"' => {
                *i += 1;
                return String::from_utf8(out).ok();
            }
            // 경로와 이름만 읽으므로 \u 는 풀지 않는다.
            b'\\' => {
                out.push(*b.get(*i + 1)?);
                *i += 2;
            }
            c => {
                out.push(c);
                *i += 1;
            }
        }
    }
}

#[test]
fn reads_tsconfig_style() {
    let j = parse("// 주석\n{ \"a\": { \"@/*\": [\"./src/*\", ], /* x */ }, \"n\": -1.5e3, \"t\": true, \"s\": \"a\\\"b\" }").unwrap();
    let Some(Json::List(v)) = j.get("a").and_then(|a| a.get("@/*")) else { panic!() };
    assert_eq!(v[0].text(), Some("./src/*"));
    assert_eq!(j.get("s").and_then(|s| s.text()), Some("a\"b"));
    assert!(parse("{ \"a\": ").is_none() && parse("").is_none() && parse("{a}").is_none());
}
