//! 함수 하나 안에서 드러나는 결함을 찾는다. 파일을 읽을 때 한 번만 돌고 결과는 파일과 함께 간직된다.
//! 다른 파일을 봐야 정해지는 것(널을 돌려주는 함수, 잠금 순서, 여러 곳에 적힌 상수)은 재료만 적어 두고 진단 단계에 맡긴다.
mod c;
mod c_fast;
mod c_style;
mod flow;
mod py;
mod py_fast;
mod rs;
mod text;
mod ts;
mod java;
mod jvm;
mod kotlin;
mod walk;

use super::*;
use crate::model::flags;
use crate::rules::IssueKind;

pub struct Spot {
    pub kind: IssueKind,
    pub sym: u32,
    pub line: u32,
    pub sev: u8,
    pub what: String,
    /// 이 이름의 함수가 정말 널을 돌려줄 때만 결함이다.
    pub need: Option<String>,
    /// need 가 널이 아니라, 기다려야 하는 async 함수를 뜻한다.
    pub need_async: bool,
}

/// 잠금을 쥔 채 하는 일. 잠금 순서가 엇갈리는지 보는 데 쓴다.
pub struct Held {
    pub sym: u32,
    pub line: u32,
    pub lock: String,
    /// true 면 what 은 부른 함수, 아니면 이어서 잡은 잠금
    pub call: bool,
    pub what: String,
}

/// 반복하며 구조체 배열에서 읽는 필드
pub struct Scan {
    pub sym: u32,
    pub line: u32,
    pub ty: String,
    pub fields: Vec<String>,
}

pub struct Layout {
    pub name: String,
    pub fields: u32,
    /// 64비트 기준 크기. 모르는 타입이 섞여 있으면 None
    pub size: Option<u32>,
}

#[derive(Default)]
pub struct Facts {
    pub spots: Vec<Spot>,
    pub held: Vec<Held>,
    /// 함수가 잡는 잠금 (심볼, 줄, 이름)
    pub locks: Vec<(u32, u32, String)>,
    pub scans: Vec<Scan>,
    pub layouts: Vec<Layout>,
    /// 함수 안에 그대로 적힌 숫자 (값, 심볼, 줄)
    pub numbers: Vec<(String, u32, u32)>,
    /// 갈래마다의 이름표 (심볼, 줄, 이름표)
    pub switches: Vec<(u32, u32, Vec<String>)>,
    /// 다시 잡아도 되는 잠금
    pub reentrant: Vec<String>,
    /// 신호나 인터럽트가 부르는 함수
    pub handlers: Vec<String>,
    /// 너무 커서 끝까지 살피지 못했는가
    pub partial: bool,
}

/// 파일 하나를 살피는 데 쓸 수 있는 일의 양. 하나가 대략 노드 하나를 들르는 일이다.
/// 실제 프로젝트들에서 가장 많이 쓴 파일이 500만이었다. 함수 하나가 수만 줄이면 일이 줄 수의 제곱으로 늘어 여기서 끊는다.
const FUEL: i64 = 15_000_000;
/// 한 함수에서 이보다 많은 일이 일어나면 순서를 따지지 않는다. 사람이 쓴 만 줄짜리 main 이 2만쯤이었다.
const MAX_EVENTS: usize = 40_000;
/// 파일 하나에서 적어 두는, 잠금을 쥔 채 하는 일
const MAX_HELD: usize = 5_000;

thread_local! {
    static LEFT: std::cell::Cell<i64> = const { std::cell::Cell::new(FUEL) };
}

pub fn burn(n: usize) {
    LEFT.with(|l| l.set(l.get() - n as i64));
}

/// 글자를 훑는 일은 노드를 들르는 것보다 훨씬 싸다.
pub fn burn_text(bytes: usize) {
    burn(bytes / 32);
}

pub fn tired() -> bool {
    LEFT.with(|l| l.get() < 0)
}

pub struct Ck<'a> {
    pub src: &'a str,
    /// CUDA 표기를 지우기 전의 원문. 바이트 위치는 src 와 같다.
    pub raw: &'a str,
    pub kind: FileKind,
    pub name: &'a str,
    pub out: Facts,
    /// 널이나 None 을 돌려주기도 하는 함수가 시작하는 줄
    nullable: Vec<u32>,
    /// 파일에 이 낱말이 있는지 한 번 찾은 것
    says: std::cell::RefCell<Vec<(&'static str, bool)>>,
}

impl<'a> Ck<'a> {
    pub fn t(&self, n: Node<'a>) -> &'a str {
        let r = n.byte_range();
        // 긴 글은 받는 쪽이 처음부터 훑는다.
        if r.len() > 1024 {
            burn_text(r.len());
        }
        &self.src[r]
    }

    /// 파일 어딘가에 이 글이 있는가
    pub fn file_has(&self, w: &str) -> bool {
        burn_text(self.src.len());
        self.src.contains(w)
    }

    /// file_has 와 같고, 한 번 찾은 것은 다시 찾지 않는다.
    pub fn file_says(&self, w: &'static str) -> bool {
        let mut says = self.says.borrow_mut();
        if let Some(s) = says.iter().find(|s| s.0 == w) {
            return s.1;
        }
        let has = self.src.contains(w);
        says.push((w, has));
        has
    }

    pub fn spot(&mut self, kind: IssueKind, sev: u8, line: u32, what: impl Into<String>) {
        self.spot_if(kind, sev, line, what, None);
    }

    /// need 라는 함수가 정말 널을 돌려줄 때만 결함인 것
    pub fn spot_if(&mut self, kind: IssueKind, sev: u8, line: u32, what: impl Into<String>, need: Option<String>) {
        self.add(Spot { kind, sym: NONE, line, sev, what: what.into(), need, need_async: false });
    }

    pub fn add(&mut self, s: Spot) {
        // 끝까지 보지 못하고 내린 판단은 믿을 수 없다. 한 줄에서 같은 말을 두 번 하지도 않는다.
        let same = |o: &Spot| o.kind == s.kind && o.line == s.line && o.what == s.what;
        if !tired() && !self.out.spots.iter().rev().take(20).any(same) {
            self.out.spots.push(s);
        }
    }

    pub fn hold(&mut self, h: Held) {
        if self.out.held.len() < MAX_HELD {
            self.out.held.push(h);
        } else {
            self.out.partial = true;
        }
    }

    /// 순서를 따지기에 너무 긴 함수인가
    pub fn too_long(&mut self, f: &flow::Flow) -> bool {
        let long = f.evs.len() > MAX_EVENTS;
        self.out.partial |= long;
        long
    }

    pub fn cpp(&self) -> bool {
        self.kind == FileKind::Cpp
    }
}

pub fn line(n: Node) -> u32 {
    n.start_position().row as u32 + 1
}

/// 낱말로 나오는가. `buf` 는 `buffer` 에 들어 있지 않다.
pub fn has_word(text: &str, w: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    !w.is_empty() && text.match_indices(w).any(|(i, _)| !word(text[..i].chars().next_back()) && !word(text[i + w.len()..].chars().next()))
}

/// 부르는 이름의 마지막 조각. `std::vector<int>` 는 `vector`
pub fn tail(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit(['.', ':', '>']).next().unwrap_or(name).trim()
}

pub fn args<'t>(call: Node<'t>) -> Vec<Node<'t>> {
    field(call, "arguments").map(named).unwrap_or_default().into_iter().filter(|a| !a.kind().contains("comment")).collect()
}

/// 괄호와 형변환을 벗긴다.
pub fn strip(mut n: Node) -> Node {
    for _ in 0..16 {
        let next = match n.kind() {
            "parenthesized_expression" | "condition_clause" => field(n, "value").or_else(|| n.named_child(0)),
            "cast_expression" => field(n, "value"),
            _ => None,
        };
        match next {
            Some(x) => n = x,
            None => break,
        }
    }
    n
}

/// n 과 그 아래를 앞에서부터 들른다. 콜백이 false 를 돌려주면 그 아래로는 가지 않는다.
pub fn visit<'t>(n: Node<'t>, f: &mut impl FnMut(Node<'t>) -> bool) {
    fn go<'t>(n: Node<'t>, f: &mut impl FnMut(Node<'t>) -> bool, depth: u32) {
        // 잎은 커서를 만들지 않는다. 노드의 절반이 넘어서 차이가 크다.
        if depth > MAX_DEPTH || tired() || !f(n) || n.named_child_count() == 0 {
            return;
        }
        burn(n.named_child_count() + 1);
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            go(ch, f, depth + 1);
        }
    }
    go(n, f, 0)
}

/// 이 문장 안에 반복이나 다른 함수가 들어 있을 수 있는가. 글자만 보고 대부분의 문장을 건너뛴다.
pub fn may_loop(ck: &Ck, n: Node) -> bool {
    !matches!(n.kind(), "expression_statement" | "declaration" | "return_statement" | "assignment" | "call" | "condition_clause" | "parameters" | "import_statement" | "string" | "comment")
        || ck.src[n.byte_range()].contains("for")
        || ck.src[n.byte_range()].contains("while")
}

/// n 아래의 모든 노드와 그 부모의 번호. Node::parent 는 부를 때마다 뿌리부터 찾아 내려와 느리다.
pub fn flat<'t>(n: Node<'t>, enter: impl Fn(Node<'t>) -> bool) -> Vec<(Node<'t>, usize)> {
    let mut out = vec![(n, usize::MAX)];
    let mut c = n.walk();
    let mut stack = vec![0usize];
    // 앞에서부터 들르는 순서를 지킨다.
    let mut seq: Vec<(Node<'t>, usize)> = vec![];
    while let Some(i) = stack.pop() {
        let (x, up) = out[i];
        let me = seq.len();
        seq.push((x, up));
        if x.named_child_count() > 0 && !tired() && enter(x) {
            burn(x.named_child_count());
            let kids: Vec<Node> = x.named_children(&mut c).collect();
            for k in kids.into_iter().rev() {
                out.push((k, me));
                stack.push(out.len() - 1);
            }
        }
    }
    seq
}

/// 정수 상수. `0x10`, `64u`, `1'000` 을 읽는다.
pub fn int(text: &str) -> Option<i64> {
    let t = text.trim().replace(['_', '\''], "").to_ascii_lowercase();
    let t = t.trim_end_matches(['u', 'l']);
    match t.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// 바뀌지 않는 값으로 보이는 이름: `MAX_LEN`, `kSize`
pub fn constant(name: &str) -> bool {
    let mut c = name.chars();
    (name.len() > 1 && !name.chars().any(|c| c.is_lowercase())) || (c.next() == Some('k') && c.next().is_some_and(|c| c.is_uppercase()))
}

pub fn run(kind: FileKind, root: Node, src: &str, raw: &str, name: &str, out: &mut Parsed) {
    let mut ck = Ck { src, raw, kind, name, out: Facts::default(), nullable: vec![], says: Default::default() };
    LEFT.with(|l| l.set(FUEL));
    match kind {
        FileKind::Python => ck.py(root),
        FileKind::Rust => ck.rs(root),
        FileKind::Ts | FileKind::Js => ck.ts(root),
        FileKind::Java => ck.java(root),
        FileKind::Kotlin => ck.kotlin(root),
        _ => ck.c(root),
    }
    ck.text(root);
    let Ck { out: mut facts, nullable, .. } = ck;
    facts.partial |= tired();

    // 줄마다 그 줄을 담은 가장 안쪽 함수와 타입을 적어 두고 심볼을 찾는다.
    let lines = src.lines().count() + 2;
    let (mut fns, mut types) = (vec![NONE; lines], vec![NONE; lines]);
    for (i, s) in out.syms.iter().enumerate() {
        let map = match s.kind {
            k if k.is_fn() && s.flags & flags::DECL == 0 => &mut fns,
            k if k.is_type() => &mut types,
            _ => continue,
        };
        let end = (s.end_line as usize + 1).min(lines);
        map[(s.line as usize).min(end)..end].fill(i as u32);
    }
    let at = |l: u32| match fns.get(l as usize) {
        Some(&s) if s != NONE => s,
        _ => types.get(l as usize).copied().unwrap_or(NONE),
    };
    facts.spots.iter_mut().for_each(|s| s.sym = at(s.line));
    facts.held.iter_mut().for_each(|s| s.sym = at(s.line));
    facts.scans.iter_mut().for_each(|s| s.sym = at(s.line));
    facts.locks.iter_mut().for_each(|s| s.0 = at(s.1));
    facts.numbers.iter_mut().for_each(|s| s.1 = at(s.2));
    facts.switches.iter_mut().for_each(|s| s.0 = at(s.1));
    for l in nullable {
        let s = fns.get(l as usize).copied().unwrap_or(NONE);
        // 이름 없는 안쪽 함수가 돌려준 널을 바깥 함수의 것으로 보지 않는다.
        let own = s != NONE && (!(kind.is_script() || kind.is_jvm()) || out.syms[s as usize].line == l);
        if own {
            out.syms[s as usize].flags |= flags::NULLABLE;
        }
    }
    let text: Vec<&str> = src.lines().collect();
    for s in out.syms.iter_mut().filter(|s| s.kind.is_fn()) {
        if text::documented(&text, s.line as usize, kind) {
            s.flags |= flags::DOC;
        }
    }
    out.facts = facts;
}

/// CUDA 의 `<<<…>>>` 와 `__global__` 같은 표기를 같은 길이의 공백으로 바꾼다. C++ 문법으로 읽어도 호출과 함수가 온전히 남는다.
pub fn plain_cuda(src: &str) -> String {
    let mut b = src.as_bytes().to_vec();
    let mut i = 0;
    while let Some(p) = src[i..].find("<<<").map(|p| p + i) {
        let end = src[p..].find(">>>").map(|e| p + e + 3).filter(|e| !src[p..*e].contains([';', '{']));
        let Some(e) = end else {
            i = p + 3;
            continue;
        };
        for x in &mut b[p..e] {
            if *x != b'\n' {
                *x = b' ';
            }
        }
        i = e;
    }
    for w in ["__global__", "__device__", "__host__", "__forceinline__", "__noinline__", "__shared__", "__constant__", "__restrict__", "__restrict"] {
        for (p, _) in src.match_indices(w) {
            b[p..p + w.len()].fill(b' ');
        }
    }
    String::from_utf8(b).unwrap_or_else(|_| src.to_string())
}
