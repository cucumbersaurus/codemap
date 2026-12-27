//! 파일 하나를 읽어 심볼, 참조, import 를 뽑는다. 파일 사이의 연결은 resolve 가 한다.
mod cfam;
mod checks;
mod python;
mod rust;
mod java;
mod kotlin;
mod signals;
mod ts;

pub use checks::{Facts, Layout, Spot};
pub use signals::{Sig, Signal};

use crate::model::{EdgeKind, FileKind, NONE, SymKind};
use rustc_hash::FxHashMap;
use std::hash::{Hash, Hasher};
use std::ops::ControlFlow;
use tree_sitter::{Node, Parser};

/// `.` 앞에 있는 것이 무엇인지
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Recv {
    SelfTy,
    /// 타입 이름을 아는 지역 변수나 인자. 경로 구분자는 `::`
    Type(String),
    SelfField(String),
    Unknown,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    Name(String),
    Path(Vec<String>),
    Member(Recv, String),
}

pub struct RawRef {
    pub sym: u32,
    pub module: u16,
    pub target: Target,
    pub kind: EdgeKind,
    pub line: u32,
    pub count: u32,
    /// 이 참조가 놓인 가장 깊은 반복문의 깊이
    pub loops: u8,
}

pub const MINHASH: usize = 24;

pub struct Shape {
    pub tokens: u32,
    pub hash: u64,
    pub min: [u32; MINHASH],
}

pub struct RawSym {
    pub name: String,
    pub kind: SymKind,
    pub parent: u32,
    /// 다른 파일에 있을 수 있는 소속 타입 (`Foo::bar`, `impl Foo`)
    pub owner: Option<String>,
    pub ty: Option<String>,
    pub aliases: Vec<String>,
    pub bases: Vec<String>,
    pub param_names: Vec<String>,
    pub line: u32,
    pub end_line: u32,
    pub cognitive: u16,
    pub nesting: u8,
    pub flags: u16,
    pub module: u16,
    pub shape: Option<Box<Shape>>,
    /// 본문의 지문
    pub hash: u32,
    /// 인자를 뺀 지역 이름의 수
    pub locals: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImportKind {
    PyImport,
    PyFrom,
    /// 파일 하나를 가리키는 글. item 이 없고 alias 만 있으면 모듈 전체
    Ts,
    /// `export { item as alias } from path`. path 가 비면 이 파일의 이름
    TsExport,
    Jvm,
    RustUse,
    RustMod,
    RustExternCrate,
    Include,
    SystemInclude,
}

pub struct RawImport {
    pub kind: ImportKind,
    pub path: Vec<String>,
    /// PyFrom 에서 가져오는 이름
    pub item: Option<String>,
    pub alias: Option<String>,
    pub glob: bool,
    /// 파이썬 상대 import 의 점 개수. 타입스크립트에서 1 은 나중에 부르거나 타입만 보는 `import()`
    pub level: u8,
    pub module: u16,
    pub line: u32,
}

#[derive(Default)]
pub struct Parsed {
    pub syms: Vec<RawSym>,
    pub refs: Vec<RawRef>,
    pub imports: Vec<RawImport>,
    /// 리소스 경로일 수 있는 문자열 (내용, 심볼, 줄)
    pub strings: Vec<(String, u32, u32)>,
    /// `getattr` 나 `__all__` 처럼 문자열로만 언급된 이름
    pub words: Vec<String>,
    /// Rust 인라인 모듈 경로. 0번은 파일 자신
    pub modules: Vec<Vec<String>>,
    pub signals: Vec<Signal>,
    /// 함수 안에서 찾은 결함과, 다른 파일을 봐야 정해지는 재료
    pub facts: Facts,
    /// `Cargo.toml` 의 내용
    pub manifest: Option<String>,
    pub loc: u32,
    pub entry: bool,
    pub test: bool,
    pub error: bool,
}

pub struct Cx<'a> {
    pub src: &'a str,
    pub out: Parsed,
    pub cur: u32,
    pub module: u16,
    pub in_test: bool,
    /// 지금 함수의 지역 이름과, 알 수 있으면 그 타입
    pub locals: FxHashMap<String, Option<String>>,
    seen: FxHashMap<(u32, Target, EdgeKind), usize>,
    /// (부모, 이름) 으로 찾는 첫 심볼
    index: FxHashMap<(u32, String), u32>,
    types: FxHashMap<String, Vec<u32>>,
    pub loops: u8,
    pub loop_vars: Vec<&'a str>,
    /// 데코레이터를 읽는 중인가
    pub decorator: bool,
    /// torch 를 가져온 파이썬 파일인가
    pub torch: bool,
    sig_seen: FxHashMap<(Sig, u32, String), usize>,
}

impl<'a> Cx<'a> {
    pub fn t(&self, n: Node) -> &'a str {
        &self.src[n.byte_range()]
    }

    pub fn line(n: Node) -> u32 {
        n.start_position().row as u32 + 1
    }

    pub fn push_ref(&mut self, target: Target, kind: EdgeKind, line: u32) {
        let key = (self.cur, target, kind);
        if let Some(&i) = self.seen.get(&key) {
            self.out.refs[i].count += 1;
            self.out.refs[i].loops = self.out.refs[i].loops.max(self.loops);
            return;
        }
        self.out.refs.push(RawRef {
            sym: self.cur,
            module: self.module,
            target: key.1.clone(),
            kind,
            line,
            count: 1,
            loops: self.loops,
        });
        self.seen.insert(key, self.out.refs.len() - 1);
    }

    pub fn name_ref(&mut self, name: &str, kind: EdgeKind, line: u32) {
        if name.is_empty() || self.locals.contains_key(name) {
            return;
        }
        self.push_ref(Target::Name(name.to_string()), kind, line);
    }

    /// `a.b.c` 형태를 풀어 낸 조각을 알맞은 참조로 바꾼다.
    pub fn chain_ref(&mut self, segs: &[&str], self_root: bool, call: bool, line: u32) {
        let k = |last: bool| if call && last { EdgeKind::Call } else { EdgeKind::Use };
        if segs.len() < 2 {
            return;
        }
        if self_root {
            self.push_ref(
                Target::Member(Recv::SelfTy, segs[1].into()),
                k(segs.len() == 2),
                line,
            );
            if segs.len() >= 3 {
                self.push_ref(
                    Target::Member(Recv::SelfField(segs[1].into()), segs[2].into()),
                    k(segs.len() == 3),
                    line,
                );
            }
        } else {
            let recv = match self.locals.get(segs[0]) {
                Some(Some(t)) => Recv::Type(t.clone()),
                Some(None) => Recv::Unknown,
                None => {
                    self.push_ref(
                        Target::Path(segs.iter().map(|s| s.to_string()).collect()),
                        k(true),
                        line,
                    );
                    return;
                }
            };
            let (name, last) = if recv == Recv::Unknown {
                (segs[segs.len() - 1], true)
            } else {
                (segs[1], segs.len() == 2)
            };
            self.push_ref(Target::Member(recv, name.into()), k(last), line);
        }
    }

    pub fn string(&mut self, s: &str, line: u32) {
        if s.len() < 3 || s.len() > 240 || s.contains('\n') {
            return;
        }
        // `"pkg.mod.Class"` 처럼 이름으로 불러오는 문자열
        if s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':')) {
            self.out.words.extend(s.split(['.', ':']).filter(|w| w.len() > 2).map(str::to_string));
        }
        let Some((stem, ext)) = s.rsplit_once('.') else {
            return;
        };
        if stem.is_empty()
            || ext.is_empty()
            || ext.len() > 11
            || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
            || s.contains("://")
        {
            return;
        }
        self.out.strings.push((s.to_string(), self.cur, line));
    }

    pub fn sym(&mut self, name: &str, kind: SymKind, parent: u32, n: Node) -> u32 {
        let flags = if self.in_test { crate::model::flags::TEST } else { 0 };
        self.out.syms.push(RawSym {
            name: name.to_string(),
            kind,
            parent,
            owner: None,
            ty: None,
            aliases: vec![],
            bases: vec![],
            param_names: vec![],
            line: Self::line(n),
            end_line: n.end_position().row as u32 + 1,
            cognitive: 0,
            nesting: 0,
            flags,
            module: self.module,
            shape: None,
            hash: fingerprint(self.t(n).as_bytes()) as u32,
            locals: 0,
        });
        let id = self.out.syms.len() as u32 - 1;
        self.index.entry((parent, name.to_string())).or_insert(id);
        if kind.is_type() {
            self.types.entry(name.to_string()).or_default().push(id);
        }
        id
    }

    pub fn find(&self, parent: u32, name: &str) -> Option<u32> {
        self.index.get(&(parent, name.to_string())).copied()
    }

    /// 이 파일에 있는 name 이라는 타입들
    pub fn types_named(&self, name: &str) -> &[u32] {
        self.types.get(name).map(|v| &v[..]).unwrap_or(&[])
    }

    pub fn body_metrics(&mut self, s: u32, body: Node) {
        let mut m = Metrics::default();
        m.cog(body, None, 0, self.src, 0);
        let shape = shape(body);
        let sym = &mut self.out.syms[s as usize];
        sym.cognitive = m.score.max(m.part).min(u16::MAX as u32) as u16;
        sym.nesting = m.max_nest.min(255) as u8;
        sym.shape = shape;
        sym.locals = self.locals.len().min(255) as u8;
    }
}

pub fn children<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

pub fn named<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    if n.named_child_count() == 0 {
        return vec![];
    }
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

/// 아무 일도 하지 않고 까닭도 적지 않은 블록인가
fn silent(src: &str, block: Node) -> bool {
    let mut c = block.walk();
    // 타입스크립트 문법은 `{} // 말` 의 주석을 블록 안에 넣는다.
    let end = block.children(&mut c).find(|x| x.kind() == "}").map_or(block.end_byte(), |x| x.start_byte());
    named(block).iter().all(|x| x.start_byte() > end || (x.kind().ends_with("comment") && src[x.byte_range()].contains("기대: ")))
}

pub fn field<'t>(n: Node<'t>, name: &str) -> Option<Node<'t>> {
    n.child_by_field_name(name)
}

pub fn fields<'t>(n: Node<'t>, name: &str) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.children_by_field_name(name, &mut c).collect()
}

/// 이보다 깊은 구문 트리는 생성된 코드로 보고 더 들어가지 않는다.
pub const MAX_DEPTH: u32 = 1500;
/// 이보다 깊게 중첩된 파일은 구조를 읽지 않는다. 사람이 쓴 코드는 백 단계를 넘기도 어렵다.
const MAX_TREE: u32 = 3000;
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Default)]
struct Metrics {
    score: u32,
    max_nest: u32,
    /// 이름 붙인 안쪽 함수 가운데 가장 복잡한 것
    part: u32,
}

impl Metrics {
    /// SonarSource 의 인지 복잡도를 간추린 계산. 중첩된 분기일수록 점수가 커진다.
    /// 부모는 인자로 받는다. Node::parent 는 매번 뿌리부터 찾아 내려와 큰 파일에서 느리다.
    fn cog(&mut self, n: Node, up: Option<Node>, nest: u32, src: &str, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let mut inner = nest;
        let parent = up.map(|p| p.kind()).unwrap_or("");
        // 이름 붙인 안쪽 함수는 하나씩 따로 읽으므로 더하지 않고 가장 복잡한 것과 견준다.
        let apart = match n.kind() {
            "function_declaration" | "method_definition" => up.is_some(),
            "arrow_function" | "function_expression" => matches!(parent, "variable_declarator" | "pair"),
            _ => false,
        };
        if apart {
            let mut m = Metrics::default();
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                m.cog(ch, Some(n), 0, src, depth + 1);
            }
            self.part = self.part.max(m.score).max(m.part);
            self.max_nest = self.max_nest.max(m.max_nest);
            return;
        }
        match n.kind() {
            "if_statement" | "if_expression" if n.is_named() => {
                // 자바와 코틀린은 else 를 감싸는 마디 없이 셋째 자식으로 둔다.
                let bare_else = |x: Node| x.named_child_count() >= 3 && x.named_child(2).is_some_and(|c| c.kind() != "else_clause" && !c.kind().contains("comment"));
                if bare_else(n) && n.named_child(2).is_some_and(|c| !matches!(c.kind(), "if_statement" | "if_expression")) {
                    self.score += 1;
                }
                let chained = up.is_some_and(|p| p.kind() == n.kind() && bare_else(p) && p.named_child(2).is_some_and(|c| c.id() == n.id()));
                if parent == "else_clause" || chained {
                    self.score += 1;
                } else {
                    self.score += 1 + nest;
                    inner = nest + 1;
                }
            }
            "elif_clause" => self.score += 1,
            "else_clause" => {
                let chained = named(n)
                    .first()
                    .is_some_and(|c| matches!(c.kind(), "if_statement" | "if_expression"));
                if !chained {
                    self.score += 1;
                }
            }
            "for_statement" | "while_statement" | "do_statement" | "for_range_loop"
            | "for_expression" | "while_expression" | "loop_expression" | "switch_statement"
            | "for_in_statement" | "enhanced_for_statement" | "do_while_statement" | "switch_expression"
            | "when_expression" | "ternary_expression" | "catch_block"
            | "match_statement" | "match_expression" | "conditional_expression"
            | "catch_clause" | "except_clause" => {
                self.score += 1 + nest;
                inner = nest + 1;
            }
            "lambda_expression" | "closure_expression" | "function_definition"
            | "function_item" | "arrow_function" | "function_expression" | "method_definition"
            | "lambda_literal" => inner = nest + 1,
            "binary_expression" | "boolean_operator" => {
                if let Some(op) = field(n, "operator") {
                    let op = &src[op.byte_range()];
                    let logical = matches!(op, "&&" | "||" | "and" | "or");
                    let same = up
                        .and_then(|p| field(p, "operator"))
                        .is_some_and(|p| &src[p.byte_range()] == op);
                    if logical && !same {
                        self.score += 1;
                    }
                }
            }
            _ => {}
        }
        self.max_nest = self.max_nest.max(inner);
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            self.cog(ch, Some(n), inner, src, depth + 1);
        }
    }
}

/// 이름과 상수를 지운 토큰 열의 지문. 이름만 다른 복사본을 찾는 데 쓴다.
fn shape(body: Node) -> Option<Box<Shape>> {
    let mut toks: Vec<u16> = Vec::new();
    fn walk(n: Node, toks: &mut Vec<u16>, depth: u32) {
        let k = n.kind();
        if k.contains("comment") || depth > MAX_DEPTH {
            return;
        }
        if k.contains("string") || k.ends_with("literal") || k == "integer" || k == "float" {
            toks.push(2);
            return;
        }
        if n.child_count() == 0 {
            toks.push(if k.ends_with("identifier") { 1 } else { n.kind_id().wrapping_add(8) });
            return;
        }
        let mut c = n.walk();
        for ch in n.children(&mut c) {
            walk(ch, toks, depth + 1);
        }
    }
    walk(body, &mut toks, 0);
    if toks.len() < 40 {
        return None;
    }
    let mut h = rustc_hash::FxHasher::default();
    toks.hash(&mut h);
    let mut min = [u32::MAX; MINHASH];
    for w in toks.windows(5) {
        let mut h = rustc_hash::FxHasher::default();
        w.hash(&mut h);
        let mut x = h.finish();
        for m in min.iter_mut() {
            // splitmix64 를 이어 돌려 독립적인 해시를 만든다.
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            *m = (*m).min((z >> 32) as u32);
        }
    }
    Some(Box::new(Shape { tokens: toks.len() as u32, hash: h.finish(), min }))
}

/// 타입 표기에서 실제 메서드를 가진 타입 이름만 남긴다. `&mut Box<a::Foo>` 는 `a::Foo`.
pub fn base_type(text: &str) -> Option<String> {
    let mut s = text.trim();
    loop {
        let before = s;
        s = s.trim_matches(|c: char| {
            c.is_whitespace() || matches!(c, '&' | '*' | '"' | '\'' | '(' | ')')
        });
        for p in ["mut ", "const ", "dyn ", "impl ", "struct ", "class ", "enum ", "volatile "] {
            s = s.strip_prefix(p).unwrap_or(s);
        }
        // 수명 표기 `'a Foo`
        if before.trim_start().trim_start_matches('&').starts_with('\'') {
            if let Some((life, rest)) = s.split_once(' ') {
                if life.len() <= 8 && !life.contains(['<', ':']) {
                    s = rest;
                }
            }
        }
        if let Some((a, b)) = s.split_once('|') {
            s = if a.trim() == "None" { b } else { a };
        }
        if let Some(i) = s.find(['<', '[']) {
            let outer = s[..i].rsplit([':', '.']).next().unwrap_or("");
            if matches!(
                outer,
                "Box" | "Rc" | "Arc" | "RefCell" | "unique_ptr" | "shared_ptr" | "weak_ptr"
                    | "Optional" | "Type" | "type"
            ) {
                let end = s.rfind(['>', ']']).unwrap_or(s.len());
                if end > i {
                    s = &s[i + 1..end];
                    continue;
                }
            }
            s = &s[..i];
        }
        if s == before {
            break;
        }
    }
    let s = s.replace('.', "::");
    let ok = !s.is_empty()
        && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':')
        && !s.starts_with(|c: char| c.is_ascii_digit());
    ok.then_some(s)
}

/// 인자 목록이 매개변수를 그대로 넘기기만 하는지 본다.
pub fn is_forwarding(params: &[String], args: &[&str]) -> bool {
    !params.is_empty() && params.len() == args.len() && params.iter().zip(args).all(|(p, a)| p == a)
}

thread_local! {
    static PARSER: std::cell::RefCell<Parser> = std::cell::RefCell::new(Parser::new());
}

pub fn parse(kind: FileKind, raw: &str, name: &str) -> Parsed {
    let cuda = matches!(kind, FileKind::Cpp) && (raw.contains("__global__") || raw.contains("__device__") || raw.contains("<<<"));
    let plain = if cuda { checks::plain_cuda(raw) } else { String::new() };
    let src = if cuda { &*plain } else { raw };
    let lang: tree_sitter::Language = match kind {
        FileKind::C => tree_sitter_c::LANGUAGE.into(),
        FileKind::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        FileKind::Rust => tree_sitter_rust::LANGUAGE.into(),
        FileKind::Python => tree_sitter_python::LANGUAGE.into(),
        // `<T>x` 형변환은 .ts 에서만, 태그는 나머지에서만 쓴다.
        FileKind::Ts if !name.ends_with(".tsx") => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        FileKind::Ts | FileKind::Js => tree_sitter_typescript::LANGUAGE_TSX.into(),
        FileKind::Java => tree_sitter_java::LANGUAGE.into(),
        FileKind::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
        _ => return Parsed::default(),
    };
    // 한 줄로 눌러 담은 배포용 파일은 사람이 고치는 코드가 아니다.
    if kind.is_script() && (name.contains(".min.") || src.len() > 5_000 && src.len() / src.bytes().filter(|b| *b == b'\n').count().max(1) > 400) {
        return Parsed { loc: src.lines().count() as u32, entry: true, modules: vec![vec![]], ..Default::default() };
    }
    let tree = PARSER.with(|p| {
        let mut p = p.borrow_mut();
        p.set_language(&lang).ok()?;
        // 문법 분석기가 한 파일에 붙들리면 그 파일만 포기한다.
        let start = std::time::Instant::now();
        let mut late = |_: &tree_sitter::ParseState| if start.elapsed() > PATIENCE { ControlFlow::Break(()) } else { ControlFlow::Continue(()) };
        let opt = tree_sitter::ParseOptions::new().progress_callback(&mut late);
        let tree = p.parse_with_options(&mut |i, _| &src.as_bytes()[i.min(src.len())..], None, Some(opt));
        if tree.is_none() {
            p.reset();
        }
        tree
    });
    let mut cx = Cx {
        src,
        out: Parsed::default(),
        cur: NONE,
        module: 0,
        in_test: false,
        locals: FxHashMap::default(),
        seen: FxHashMap::default(),
        index: FxHashMap::default(),
        types: FxHashMap::default(),
        loops: 0,
        loop_vars: vec![],
        decorator: false,
        torch: false,
        sig_seen: FxHashMap::default(),
    };
    cx.out.modules.push(vec![]);
    cx.out.loc = src.lines().filter(|l| !l.trim().is_empty()).count() as u32;
    let Some(tree) = tree else {
        cx.out.error = true;
        return cx.out;
    };
    let root = tree.root_node();
    cx.out.error = root.has_error();
    // 끝없이 중첩된 파일을 따라 내려가면 스택이 넘쳐 앱이 통째로 죽는다.
    if too_deep(&tree) {
        cx.out.error = true;
        return cx.out;
    }
    match kind {
        FileKind::Python => cx.py_file(root, name),
        FileKind::Rust => cx.rs_file(root),
        FileKind::Ts | FileKind::Js => cx.ts_file(root, name),
        FileKind::Java => cx.java_file(root, name),
        FileKind::Kotlin => cx.kt_file(root, name),
        _ => cx.c_file(root, name),
    }
    cx.out.test = cx.in_test;
    let mut out = cx.out;
    checks::run(kind, root, src, raw, name, &mut out);
    out
}

/// 뿌리에서 가장 먼 잎까지가 MAX_TREE 보다 먼가. 이 함수만은 재귀하지 않아야 한다.
fn too_deep(tree: &tree_sitter::Tree) -> bool {
    let mut c = tree.walk();
    let mut depth = 0;
    loop {
        // 아래에 든 노드가 남은 깊이보다 적으면 내려가 볼 것도 없다. 거의 모든 가지가 여기서 끝난다.
        if depth + c.node().descendant_count() as u32 > MAX_TREE && c.goto_first_child() {
            depth += 1;
            if depth > MAX_TREE {
                return true;
            }
            continue;
        }
        while !c.goto_next_sibling() {
            if !c.goto_parent() {
                return false;
            }
            depth -= 1;
        }
    }
}

pub fn fingerprint(b: &[u8]) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    b.hash(&mut h);
    h.finish()
}

/// 문서와 설정 파일에서 리소스 경로일 수 있는 낱말만 뽑는다. 코드가 아닌 파일도 한 번만 읽으면 된다.
pub fn mentions(text: &str) -> Vec<(String, u32, u32)> {
    let mut seen: rustc_hash::FxHashSet<&str> = Default::default();
    let mut out = vec![];
    for (ln, line) in text.lines().enumerate() {
        for tok in line.split(|c: char| {
            c.is_whitespace()
                || matches!(c, '"' | '\'' | '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | ',' | '=' | ';' | '`' | '|')
        }) {
            let tok = tok.trim_end_matches([':', '.']);
            let Some((_, ext)) = tok.rsplit_once('.') else { continue };
            // 3.14 같은 숫자는 확장자가 글자로 시작하지 않는다.
            let path = (4..=240).contains(&tok.len())
                && ext.len() <= 11
                && ext.starts_with(|c: char| c.is_ascii_alphabetic())
                && !tok.contains("://");
            if path && seen.insert(tok) {
                out.push((tok.to_string(), NONE, ln as u32 + 1));
            }
        }
    }
    out
}
