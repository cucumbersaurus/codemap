//! 그래프 탐색 쿼리. `kind:function cog>20 -is:test` 같은 조건을 모두 만족하는 노드를 찾는다.
use crate::model::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Item {
    File(u32),
    Sym(u32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Op {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Num {
    In,
    Out,
    Deg,
    Impact,
    Loc,
    Size,
    Syms,
    Cog,
    Nest,
    Params,
}

#[derive(Clone, PartialEq, Debug)]
enum Cond {
    Text(String),
    Path(String),
    Name(String),
    Lang(String),
    Kind(String),
    Is(Flag),
    Uses(String),
    UsedBy(String),
    Num(Num, Op, f64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Flag {
    Cycle,
    Isolated,
    Hub,
    Entry,
    Test,
    Unused,
    Leaf,
    Root,
    Code,
    Resource,
    Issue,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scope {
    Both,
    Files,
    Syms,
}

pub struct Query {
    /// 바깥은 or, 안쪽은 and
    any: Vec<Vec<(bool, Cond)>>,
    scope: Scope,
}

pub const PRESETS: &[(&str, &str, &str)] = &[
    ("허브", "is:hub", "연결이 유난히 많은 파일"),
    ("고립", "is:isolated is:code", "아무것과도 이어지지 않은 코드 파일"),
    ("순환", "is:cycle", "순환 의존에 속한 파일"),
    ("시작점", "is:root is:code", "쓰기만 하고 쓰이지는 않는 파일"),
    ("말단", "is:leaf is:code", "다른 파일을 쓰지 않는 파일"),
    ("진단 있음", "is:issue", "주의 이상의 진단이 걸린 파일"),
    ("영향 큰 파일", "is:code impact>=20 -is:test", "고치면 스무 개 넘는 파일에 영향이 닿을 수 있는 파일"),
    ("큰 파일", "is:code loc>500", "코드가 500줄을 넘는 파일"),
    ("복잡한 함수", "kind:function cog>25", "인지 복잡도가 25를 넘는 함수"),
    ("안 불리는 함수", "kind:function is:unused -is:test", "프로젝트 안에서 호출을 못 찾은 함수"),
    ("많이 쓰는 함수", "kind:function in>10", "10곳 넘게 쓰이는 함수"),
    ("참조된 이미지", "lang:image in>0", "코드나 문서가 쓰는 이미지"),
    ("참조 없는 이미지", "lang:image is:unused", "경로를 찾지 못한 이미지"),
];

pub const HELP: &str = "\
단어            이름이나 경로에 포함
name:foo  path:src/
lang:python     c cpp rust python typescript javascript java kotlin
                image media data doc other
kind:class      function method field variable enum trait macro alias file
in>5  out=0  deg>=10     들어오는, 나가는, 전체 연결 수
loc>300  size>100        줄 수, 크기(KB)
impact>20                고치면 영향이 닿을 수 있는 파일 수
syms>40                  파일 안의 요소 수
cog>20  nest>4  params>6 함수 복잡도
is:hub  is:isolated  is:cycle  is:root  is:leaf
is:unused  is:entry  is:test  is:issue  is:code  is:resource
uses:foo        foo 를 쓰는 파일
usedby:foo      foo 가 쓰는 파일
-조건           조건의 반대
A or B          둘 중 하나";

fn num(name: &str) -> Option<(Num, Scope)> {
    Some(match name {
        "in" => (Num::In, Scope::Both),
        "out" => (Num::Out, Scope::Both),
        "deg" => (Num::Deg, Scope::Both),
        "impact" => (Num::Impact, Scope::Files),
        "loc" | "lines" => (Num::Loc, Scope::Both),
        "size" => (Num::Size, Scope::Files),
        "syms" => (Num::Syms, Scope::Files),
        "cog" => (Num::Cog, Scope::Syms),
        "nest" => (Num::Nest, Scope::Syms),
        "params" => (Num::Params, Scope::Syms),
        _ => return None,
    })
}

pub fn parse(s: &str) -> Result<Query, String> {
    let mut any = vec![vec![]];
    let mut scope = Scope::Both;
    let mut plain = true;
    for raw in s.split_whitespace() {
        if raw.eq_ignore_ascii_case("or") {
            any.push(vec![]);
            continue;
        }
        let (neg, t) = match raw.strip_prefix('-') {
            Some(r) if !r.is_empty() => (true, r),
            _ => (false, raw),
        };
        let lower = t.to_lowercase();
        let (cond, sc) = if let Some(i) = lower.find(['<', '>', '=']).filter(|i| !lower[..*i].contains(':')) {
            let (n, sc) = num(&lower[..i]).ok_or_else(|| format!("'{}' 은 모르는 항목입니다", &lower[..i]))?;
            let rest = &lower[i..];
            let (op, v) = [("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt), ("=", Op::Eq)]
                .iter()
                .find_map(|(p, o)| rest.strip_prefix(p).map(|v| (*o, v)))
                .unwrap();
            let v = v.parse().map_err(|_| format!("'{t}' 뒤에 숫자가 필요합니다"))?;
            plain = false;
            (Cond::Num(n, op, v), sc)
        } else if let Some((k, v)) = lower.split_once(':').filter(|(_, v)| !v.starts_with(':')) {
            if v.is_empty() {
                return Err(format!("'{k}:' 뒤에 값이 필요합니다"));
            }
            plain = false;
            let v = v.to_string();
            match k {
                "path" => (Cond::Path(v), Scope::Both),
                "name" => (Cond::Name(v), Scope::Both),
                "lang" => {
                    if !FileKind::ALL.iter().any(|k| k.key() == v) {
                        return Err(format!("'{v}' 은 모르는 언어입니다"));
                    }
                    (Cond::Lang(v), Scope::Both)
                }
                "kind" if v == "file" => (Cond::Path(String::new()), Scope::Files),
                "kind" => {
                    let ok = ["class", "enum", "trait", "alias", "function", "method", "field", "variable", "macro"];
                    if !ok.contains(&v.as_str()) {
                        return Err(format!("'{v}' 은 모르는 종류입니다"));
                    }
                    (Cond::Kind(v), Scope::Syms)
                }
                "uses" => (Cond::Uses(v), Scope::Files),
                "usedby" => (Cond::UsedBy(v), Scope::Files),
                "is" => {
                    let (f, sc) = match v.as_str() {
                        "cycle" => (Flag::Cycle, Scope::Files),
                        "isolated" => (Flag::Isolated, Scope::Both),
                        "hub" => (Flag::Hub, Scope::Files),
                        "entry" => (Flag::Entry, Scope::Both),
                        "test" => (Flag::Test, Scope::Both),
                        "unused" => (Flag::Unused, Scope::Both),
                        "leaf" => (Flag::Leaf, Scope::Both),
                        "root" => (Flag::Root, Scope::Both),
                        "code" => (Flag::Code, Scope::Files),
                        "resource" => (Flag::Resource, Scope::Files),
                        "issue" => (Flag::Issue, Scope::Files),
                        _ => return Err(format!("'is:{v}' 은 모르는 조건입니다")),
                    };
                    (Cond::Is(f), sc)
                }
                _ => return Err(format!("'{k}:' 은 모르는 항목입니다")),
            }
        } else {
            (Cond::Text(lower), Scope::Both)
        };
        match (scope, sc) {
            (_, Scope::Both) => {}
            (Scope::Both, s) => scope = s,
            (a, b) if a == b => {}
            _ => return Err("파일 조건과 심볼 조건은 함께 쓸 수 없습니다".into()),
        }
        any.last_mut().unwrap().push((neg, cond));
    }
    // 단어 없이 조건만 있으면 파일을 찾는다.
    if scope == Scope::Both && !plain {
        scope = Scope::Files;
    }
    any.retain(|a| !a.is_empty());
    if any.is_empty() {
        return Err(String::new());
    }
    Ok(Query { any, scope })
}

/// 연결 수가 이 값 이상이면 허브로 본다. 코드 파일 상위 5% 이면서 최소 8.
pub fn hub_threshold(p: &Project) -> u32 {
    let mut d: Vec<u32> =
        p.files.iter().filter(|f| f.kind.is_code()).map(|f| f.fan_in + f.fan_out).collect();
    d.sort_unstable();
    d.get(d.len() * 95 / 100).copied().unwrap_or(0).max(8)
}

pub fn run(p: &Project, q: &Query) -> Vec<Item> {
    let hub = hub_threshold(p);
    let mut issue = vec![false; p.files.len()];
    for i in p.issues.iter().filter(|i| p.sev(i) >= 2) {
        for &f in &i.files {
            issue[f as usize] = true;
        }
    }
    let ok = |it: Item| q.any.iter().any(|all| all.iter().all(|(neg, c)| test(p, it, c, hub, &issue) != *neg));
    let mut out = vec![];
    if q.scope != Scope::Syms {
        out.extend((0..p.files.len() as u32).map(Item::File).filter(|&i| ok(i)));
    }
    if q.scope != Scope::Files {
        out.extend((0..p.symbols.len() as u32).map(Item::Sym).filter(|&i| ok(i)));
    }
    let deg = |i: &Item| match *i {
        Item::File(f) => (0, p.files[f as usize].fan_in + p.files[f as usize].fan_out),
        Item::Sym(s) => {
            let y = &p.symbols[s as usize];
            (1, y.fan_in + y.fan_out + y.cognitive as u32)
        }
    };
    out.sort_by_key(|i| {
        let (k, d) = deg(i);
        (k, std::cmp::Reverse(d))
    });
    out
}

fn has(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(needle)
}

fn test(p: &Project, it: Item, c: &Cond, hub: u32, issue: &[bool]) -> bool {
    let (file, sym) = match it {
        Item::File(f) => (&p.files[f as usize], None),
        Item::Sym(s) => {
            let y = &p.symbols[s as usize];
            (&p.files[y.file as usize], Some(y))
        }
    };
    let (fin, fout) = sym.map(|s| (s.fan_in, s.fan_out)).unwrap_or((file.fan_in, file.fan_out));
    match c {
        Cond::Text(t) => match sym {
            Some(s) => has(&s.name, t),
            None => has(&file.path, t),
        },
        Cond::Path(t) => has(&file.path, t),
        Cond::Name(t) => match sym {
            Some(s) => has(&s.name, t),
            None => has(file.path.rsplit('/').next().unwrap_or(""), t),
        },
        Cond::Lang(l) => file.kind.key() == l,
        Cond::Kind(k) => sym.is_some_and(|s| s.kind.key() == k || (k == "function" && s.kind == SymKind::Method)),
        Cond::Uses(t) | Cond::UsedBy(t) => {
            let Item::File(f) = it else { return false };
            let uses = matches!(c, Cond::Uses(_));
            p.adj[f as usize].iter().any(|&e| {
                let e = &p.file_edges[e as usize];
                let (me, other) = if uses { (e.from, e.to) } else { (e.to, e.from) };
                me == f && has(&p.files[other as usize].path, t)
            })
        }
        Cond::Num(n, op, v) => {
            let x = match n {
                Num::In => fin as f64,
                Num::Out => fout as f64,
                Num::Deg => (fin + fout) as f64,
                Num::Impact => file.impact as f64,
                Num::Loc => sym.map(|s| s.lines()).unwrap_or(file.loc) as f64,
                Num::Size => file.size as f64 / 1024.0,
                Num::Syms => file.syms().len() as f64,
                Num::Cog => sym.map(|s| s.cognitive).unwrap_or(0) as f64,
                Num::Nest => sym.map(|s| s.nesting).unwrap_or(0) as f64,
                Num::Params => sym.map(|s| s.params).unwrap_or(0) as f64,
            };
            match op {
                Op::Lt => x < *v,
                Op::Le => x <= *v,
                Op::Eq => x == *v,
                Op::Ge => x >= *v,
                Op::Gt => x > *v,
            }
        }
        Cond::Is(f) => match f {
            Flag::Cycle => file.cycle != NONE,
            Flag::Isolated => match it {
                Item::File(f) => p.adj[f as usize].is_empty(),
                Item::Sym(_) => fin + fout == 0,
            },
            Flag::Hub => fin + fout >= hub,
            Flag::Entry => sym.map(|s| s.has(flags::ENTRY)).unwrap_or(file.entry),
            Flag::Test => match sym {
                Some(s) => s.has(flags::TEST),
                None => file.test,
            },
            Flag::Unused => {
                fin == 0
                    && match sym {
                        Some(s) => !s.has(flags::ENTRY | flags::DECL),
                        None => !file.entry,
                    }
            }
            Flag::Leaf => fout == 0 && fin > 0,
            Flag::Root => fin == 0 && fout > 0,
            Flag::Code => file.kind.is_code(),
            Flag::Resource => !file.kind.is_code(),
            Flag::Issue => match it {
                Item::File(f) => issue[f as usize],
                _ => false,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_parse() {
        for (name, q, _) in PRESETS {
            assert!(parse(q).is_ok(), "{name}");
        }
    }

    #[test]
    fn help_lists_every_language() {
        for k in FileKind::ALL {
            assert!(HELP.split_whitespace().any(|w| w.trim_start_matches("lang:") == k.key()), "{}", k.key());
        }
    }

    #[test]
    fn values_may_hold_comparison_signs() {
        assert_eq!(parse("name:operator<=").unwrap().any[0][0].1, Cond::Name("operator<=".into()));
        assert_eq!(parse("path:a=b/c").unwrap().any[0][0].1, Cond::Path("a=b/c".into()));
    }

    #[test]
    fn any_text_is_answered() {
        for q in ["-", "--", "or or", ":", "a:", "::", "std::vector", "<", "in>=<3", "in>1e999", "loc>-1", "is:", "가>3", "İn>3", "-or", "\u{0}"] {
            let _ = parse(q);
        }
    }

    #[test]
    fn rejects_unknown() {
        assert!(parse("foo:bar").is_err());
        assert!(parse("in>x").is_err());
        assert!(parse("is:hub cog>3").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn splits_or_and_negation() {
        let q = parse("a -b or in>=3").unwrap();
        assert_eq!(q.any.len(), 2);
        assert!(q.any[0][1].0);
        assert_eq!(q.any[1][0].1, Cond::Num(Num::In, Op::Ge, 3.0));
    }
}
