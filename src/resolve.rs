//! 파일마다 뽑은 이름을 실제 정의에 잇는다.
mod jvm;
mod ts;
use crate::model::*;
use crate::parse::{ImportKind, Parsed, RawSym, Recv, Target};
use crate::scan::Scanned;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

/// 표준 라이브러리 타입에도 흔해서 이름만으로는 추정하지 않는 메서드
const COMMON: &[&str] = &[
    "get", "set", "add", "append", "push", "pop", "len", "size", "insert", "remove", "clear",
    "update", "items", "keys", "values", "copy", "clone", "read", "write", "open", "close",
    "join", "split", "strip", "format", "replace", "find", "index", "count", "sort", "reverse",
    "extend", "map", "filter", "iter", "next", "new", "from", "into", "to_string", "as_str",
    "unwrap", "expect", "is_empty", "contains", "start", "stop", "run", "wait", "send", "recv",
    "lock", "load", "save", "begin", "end", "data", "name", "value", "type", "id", "x", "y", "z",
    "push_back", "emplace_back", "front", "back", "reset", "first", "last", "min", "max", "sum",
    "mean", "shape", "dtype", "device", "to", "step", "train", "eval", "forward", "parameters",
    "state_dict", "flush", "print", "execute", "commit", "connect", "group", "match", "search",
    "encode", "decode", "lower", "upper", "startswith", "endswith", "exists", "mkdir", "parent",
    "path", "stem", "text", "json", "dump", "loads", "dumps", "result", "submit", "seek", "tell",
    "fill", "reshape", "view", "item", "tolist", "numpy", "cpu", "abs", "sqrt", "take", "zip",
    "fold", "collect", "ok", "err", "is_some", "is_none", "is_ok", "is_err", "as_ref", "as_mut",
    "borrow", "borrow_mut", "deref", "drop", "eq", "cmp", "hash", "fmt", "default", "swap",
    "width", "height", "draw", "show", "init", "key", "state", "error", "info", "debug", "log",
    "args", "kwargs", "config", "status", "code", "position", "color", "input", "output", "next_u64",
];

#[derive(Clone, Debug)]
enum Res {
    Sym(u32),
    PyMod(String),
    RsMod(usize),
    File(u32),
}

enum PyBind {
    Sym(u32),
    Mod(String),
    From(String, String),
}

#[derive(Default)]
struct RMod<'a> {
    parent: Option<usize>,
    root: usize,
    children: FxHashMap<&'a str, usize>,
    items: FxHashMap<&'a str, u32>,
    uses: Vec<(&'a str, &'a [String])>,
    globs: Vec<&'a [String]>,
}

/// 한 파일을 해석하는 동안만 쓰는 상태
struct Ctx {
    file: u32,
    module: usize,
    /// C/C++: include 로 보이는 파일 전부. 정렬되어 있다.
    vis: Arc<[u32]>,
    cache: RefCell<FxHashMap<(usize, String, bool), Option<Res>>>,
}

type RsVisited = FxHashSet<(usize, String)>;

struct R<'a> {
    files: &'a [Scanned],
    parsed: &'a [Arc<Parsed>],
    base: Vec<u32>,
    raw: Vec<&'a RawSym>,
    sfile: Vec<u32>,
    path_ix: FxHashMap<&'a str, u32>,
    by_name: FxHashMap<&'a str, Vec<u32>>,
    py_dirs: FxHashSet<&'a str>,
    py_scope: Vec<FxHashMap<&'a str, PyBind>>,
    py_globs: Vec<Vec<String>>,
    rmods: Vec<RMod<'a>>,
    rfile: FxHashMap<(u32, u16), usize>,
    crates: FxHashMap<String, usize>,
    ts: ts::Ts<'a>,
    jvm: jvm::Jvm<'a>,
    rs_macros: FxHashMap<&'a str, u32>,
    c_top: FxHashMap<&'a str, Vec<u32>>,
    c_inc: Vec<Vec<u32>>,
    c_vis: Vec<OnceLock<Arc<[u32]>>>,
    members: FxHashMap<u32, FxHashMap<&'a str, u32>>,
    owner_class: FxHashMap<u32, u32>,
    bases: FxHashMap<u32, Vec<u32>>,
    member_names: FxHashMap<&'a str, Vec<u32>>,
    /// 선언 → 정의
    impl_of: FxHashMap<u32, u32>,
}

fn dir_of(p: &str) -> &str {
    p.rsplit_once('/').map(|x| x.0).unwrap_or("")
}

fn base_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

fn is_header(p: &str) -> bool {
    matches!(p.rsplit('.').next(), Some("h" | "hh" | "hpp" | "hxx" | "h++" | "inl" | "ipp" | "tpp"))
}

fn stem(p: &str) -> &str {
    let n = base_name(p);
    n.rsplit_once('.').map(|x| x.0).unwrap_or(n)
}

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() { rest.to_string() } else { format!("{dir}/{rest}") }
}

/// `a/./b/../c` 를 `a/c` 로. 루트 밖으로 나가면 None
fn normalize(p: &str) -> Option<String> {
    let mut out: Vec<&str> = vec![];
    for s in p.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            _ => out.push(s),
        }
    }
    Some(out.join("/"))
}

fn ancestors(dir: &str) -> impl Iterator<Item = &str> {
    let mut cur = Some(dir);
    std::iter::from_fn(move || {
        let d = cur?;
        cur = if d.is_empty() { None } else { Some(dir_of(d)) };
        Some(d)
    })
}

impl<'a> R<'a> {
    fn kind(&self, f: u32) -> FileKind {
        self.files[f as usize].kind
    }
    fn path(&self, f: u32) -> &'a str {
        &self.files[f as usize].path
    }

    fn new(files: &'a [Scanned], parsed: &'a [Arc<Parsed>]) -> Self {
        let mut base = Vec::with_capacity(files.len());
        let mut raw = vec![];
        let mut sfile = vec![];
        for (f, p) in parsed.iter().enumerate() {
            base.push(raw.len() as u32);
            raw.extend(p.syms.iter());
            sfile.resize(raw.len(), f as u32);
        }
        let mut by_name: FxHashMap<&str, Vec<u32>> = FxHashMap::default();
        let mut path_ix = FxHashMap::default();
        for (i, f) in files.iter().enumerate() {
            path_ix.insert(f.path.as_str(), i as u32);
            by_name.entry(base_name(&f.path)).or_default().push(i as u32);
        }
        R {
            files,
            parsed,
            base,
            raw,
            sfile,
            path_ix,
            by_name,
            py_dirs: Default::default(),
            py_scope: vec![],
            py_globs: vec![],
            rmods: vec![],
            rfile: Default::default(),
            crates: Default::default(),
            ts: Default::default(),
            jvm: Default::default(),
            rs_macros: Default::default(),
            c_top: Default::default(),
            c_inc: vec![],
            c_vis: files.iter().map(|_| OnceLock::new()).collect(),
            members: Default::default(),
            owner_class: Default::default(),
            bases: Default::default(),
            member_names: Default::default(),
            impl_of: Default::default(),
        }
    }

    fn parent(&self, s: u32) -> u32 {
        let p = self.raw[s as usize].parent;
        if p == NONE { NONE } else { self.base[self.sfile[s as usize] as usize] + p }
    }

    // ---------- Python ----------

    fn py_file_of(&self, m: &str) -> Option<u32> {
        self.path_ix
            .get(format!("{m}.py").as_str())
            .or_else(|| self.path_ix.get(join(m, "__init__.py").as_str()))
            .or_else(|| self.path_ix.get(format!("{m}.pyi").as_str()))
            .copied()
    }

    fn py_exists(&self, m: &str) -> bool {
        self.py_file_of(m).is_some() || self.py_dirs.contains(m)
    }

    fn py_module(&self, f: u32, path: &[String], level: u8) -> Option<String> {
        let dir = dir_of(self.path(f));
        let rel = path.join("/");
        if level > 0 {
            let d = ancestors(dir).nth(level as usize - 1)?;
            let m = if rel.is_empty() { d.to_string() } else { join(d, &rel) };
            return (m.is_empty() || self.py_exists(&m)).then_some(m);
        }
        for d in ancestors(dir) {
            let m = join(d, &rel);
            // 자기 자신과 이름이 같은 외부 패키지를 가져오는 경우
            if self.py_exists(&m) && self.py_file_of(&m) != Some(f) {
                return Some(m);
            }
        }
        for d in ["src", "lib"] {
            let m = join(d, &rel);
            if self.py_exists(&m) {
                return Some(m);
            }
        }
        if path.len() >= 2 {
            let last = path.last()?;
            let mut hit = None;
            for (name, tail) in
                [(format!("{last}.py"), format!("/{rel}.py")), ("__init__.py".into(), format!("/{rel}/__init__.py"))]
            {
                for &c in self.by_name.get(name.as_str()).into_iter().flatten() {
                    if let Some(p) = self.path(c).strip_suffix(tail.as_str()) {
                        if hit.is_some() {
                            return None;
                        }
                        hit = Some(join(p, &rel));
                    }
                }
            }
            return hit;
        }
        None
    }

    fn build_python(&mut self) {
        for f in self.files.iter().filter(|f| f.kind == FileKind::Python) {
            for d in ancestors(dir_of(&f.path)) {
                if d.is_empty() || !self.py_dirs.insert(d) {
                    break;
                }
            }
        }
        for f in 0..self.files.len() as u32 {
            let mut scope = FxHashMap::default();
            let mut globs = vec![];
            if self.kind(f) == FileKind::Python {
                let p = &self.parsed[f as usize];
                for i in &p.imports {
                    let Some(m) = self.py_module(f, &i.path, i.level) else { continue };
                    if i.kind == ImportKind::PyImport {
                        if let Some(a) = &i.alias {
                            scope.insert(a.as_str(), PyBind::Mod(m));
                        } else if let Some(first) = i.path.first() {
                            let mut top = m.as_str();
                            for _ in 1..i.path.len() {
                                top = dir_of(top);
                            }
                            scope.insert(first.as_str(), PyBind::Mod(top.to_string()));
                        }
                    } else if i.glob {
                        globs.push(m);
                    } else if let Some(item) = &i.item {
                        let name = i.alias.as_ref().unwrap_or(item);
                        scope.insert(name.as_str(), PyBind::From(m, item.clone()));
                    }
                }
                for (i, s) in p.syms.iter().enumerate() {
                    if s.parent == NONE {
                        scope.insert(s.name.as_str(), PyBind::Sym(self.base[f as usize] + i as u32));
                    }
                }
            }
            self.py_scope.push(scope);
            self.py_globs.push(globs);
        }
    }

    fn py_get(&self, f: u32, name: &str, depth: u8) -> Option<Res> {
        if depth > 8 {
            return None;
        }
        match self.py_scope[f as usize].get(name) {
            Some(PyBind::Sym(s)) => Some(Res::Sym(*s)),
            Some(PyBind::Mod(m)) => Some(Res::PyMod(m.clone())),
            Some(PyBind::From(m, item)) => self.py_item(m, item, depth + 1),
            None => self.py_globs[f as usize].iter().find_map(|m| {
                let g = self.py_file_of(m)?;
                if g == f { None } else { self.py_get(g, name, depth + 1) }
            }),
        }
    }

    fn py_item(&self, m: &str, item: &str, depth: u8) -> Option<Res> {
        if let Some(r) = self.py_file_of(m).and_then(|g| self.py_get(g, item, depth)) {
            return Some(r);
        }
        let sub = join(m, item);
        self.py_exists(&sub).then_some(Res::PyMod(sub))
    }

    // ---------- Rust ----------

    fn build_rust(&mut self, manifests: &[(String, String)]) {
        let mut roots: Vec<(String, Option<String>)> = vec![];
        for (path, text) in manifests.iter().filter(|m| m.0.ends_with("Cargo.toml")) {
            let dir = dir_of(path);
            let mut section = "";
            let mut name = None;
            let mut lib_name = None;
            let mut lib_path = "src/lib.rs".to_string();
            let mut extra = vec![];
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    section = line;
                } else if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim().trim_matches('"').to_string();
                    match (section, k.trim()) {
                        ("[package]", "name") => name = Some(v),
                        ("[lib]", "name") => lib_name = Some(v),
                        ("[lib]", "path") => lib_path = v,
                        (_, "path") if v.ends_with(".rs") => extra.push(v),
                        _ => {}
                    }
                }
            }
            let crate_name = lib_name.or(name).map(|n| n.replace('-', "_"));
            roots.push((join(dir, &lib_path), crate_name));
            roots.push((join(dir, "src/main.rs"), None));
            roots.push((join(dir, "build.rs"), None));
            roots.extend(extra.into_iter().map(|e| (join(dir, &e), None)));
            for f in self.files.iter().filter(|f| f.kind == FileKind::Rust) {
                for d in ["src/bin", "tests", "examples", "benches"] {
                    let d = join(dir, d);
                    let fd = dir_of(&f.path);
                    if fd == d || (dir_of(fd) == d && f.path.ends_with("/main.rs")) {
                        roots.push((f.path.clone(), None));
                    }
                }
            }
        }
        for (p, name) in roots {
            let Some(p) = normalize(&p) else { continue };
            let Some(&f) = self.path_ix.get(p.as_str()) else { continue };
            let m = self.add_rmod(f, None, true, 0);
            if let Some(n) = name {
                self.crates.insert(n, m);
            }
        }
        // Cargo.toml 이 없거나 어디서도 mod 로 잇지 않은 파일
        for f in 0..self.files.len() as u32 {
            if self.kind(f) == FileKind::Rust && !self.rfile.contains_key(&(f, 0)) {
                self.add_rmod(f, None, true, 0);
            }
        }
    }

    fn add_rmod(&mut self, f: u32, parent: Option<usize>, is_root: bool, depth: u32) -> usize {
        if let Some(&m) = self.rfile.get(&(f, 0)) {
            return m;
        }
        let p = &self.parsed[f as usize];
        let first = self.rmods.len();
        for (k, path) in p.modules.iter().enumerate() {
            let id = self.rmods.len();
            let mut m = RMod::default();
            m.root = parent.map(|p| self.rmods[p].root).unwrap_or(first);
            if k == 0 {
                m.parent = parent;
            } else {
                // 바깥 모듈은 항상 먼저 기록되어 있다.
                let up = p.modules[..k].iter().rposition(|q| q[..] == path[..path.len() - 1]);
                let up = first + up.unwrap_or(0);
                m.parent = Some(up);
                self.rmods[up].children.insert(path.last().unwrap(), id);
            }
            self.rmods.push(m);
            self.rfile.insert((f, k as u16), id);
        }
        for (i, s) in p.syms.iter().enumerate() {
            if s.parent == NONE && s.owner.is_none() && s.kind != SymKind::Method {
                let g = self.base[f as usize] + i as u32;
                self.rmods[first + s.module as usize].items.entry(&s.name).or_insert(g);
                if s.kind == SymKind::Macro {
                    self.rs_macros.insert(&s.name, g);
                }
            }
        }
        for i in &p.imports {
            let m = first + i.module as usize;
            match i.kind {
                ImportKind::RustUse if i.glob => self.rmods[m].globs.push(&i.path),
                ImportKind::RustUse => {
                    let name = i.alias.as_ref().or(i.path.last());
                    if let Some(n) = name {
                        self.rmods[m].uses.push((n, &i.path));
                    }
                }
                _ => {}
            }
        }
        if depth < 64 {
            let path = self.path(f);
            for i in p.imports.iter().filter(|i| i.kind == ImportKind::RustMod) {
                if let Some(c) = self.rs_mod_file(path, is_root, i, p) {
                    let up = first + i.module as usize;
                    let m = self.add_rmod(c, Some(up), false, depth + 1);
                    self.rmods[up].children.insert(&i.path[0], m);
                }
            }
        }
        first
    }

    fn rs_mod_file(
        &self,
        path: &str,
        is_root: bool,
        i: &crate::parse::RawImport,
        p: &Parsed,
    ) -> Option<u32> {
        let dir = dir_of(path);
        if let Some(over) = &i.item {
            return self.path_ix.get(normalize(&join(dir, over))?.as_str()).copied();
        }
        let mut d = if is_root || base_name(path) == "mod.rs" {
            dir.to_string()
        } else {
            join(dir, stem(path))
        };
        for s in &p.modules[i.module as usize] {
            d = join(&d, s);
        }
        let n = &i.path[0];
        self.path_ix
            .get(join(&d, &format!("{n}.rs")).as_str())
            .or_else(|| self.path_ix.get(join(&d, &format!("{n}/mod.rs")).as_str()))
            .copied()
    }

    /// 모듈 m 에 직접 정의된 것
    fn rs_own(&self, m: usize, seg: &str, more: bool) -> Option<Res> {
        let md = &self.rmods[m];
        let child = md.children.get(seg).map(|&c| Res::RsMod(c));
        let item = md.items.get(seg).map(|&s| Res::Sym(s));
        if more { child.or(item) } else { item.or(child) }
    }

    /// 모듈 m 의 이름 공간에서 한 조각을 찾는다. more 이면 뒤에 조각이 더 있다.
    fn rs_in(&self, m: usize, seg: &str, more: bool, seen: &mut RsVisited) -> Option<Res> {
        if let Some(r) = self.rs_own(m, seg, more) {
            return Some(r);
        }
        // use 를 따라가다 제자리로 돌아오면 멈춘다.
        if !seen.insert((m, seg.to_string())) {
            return None;
        }
        let md = &self.rmods[m];
        for (_, path) in md.uses.iter().filter(|(n, _)| *n == seg) {
            if let Some(r) = self.rs_path(m, path, seen) {
                return Some(r);
            }
        }
        for g in &md.globs {
            if let Some(Res::RsMod(t)) = self.rs_path(m, g, seen) {
                if let Some(r) = self.rs_in(t, seg, more, seen) {
                    return Some(r);
                }
            }
        }
        None
    }

    fn rs_path(&self, m: usize, segs: &[String], seen: &mut RsVisited) -> Option<Res> {
        let (first, rest) = segs.split_first()?;
        let mut cur = match first.as_str() {
            "crate" | "$crate" => Res::RsMod(self.rmods[m].root),
            "self" => Res::RsMod(m),
            "super" => Res::RsMod(self.rmods[m].parent?),
            s => self
                .rs_own(m, s, !rest.is_empty())
                .or_else(|| self.crates.get(s).filter(|_| !rest.is_empty()).map(|&c| Res::RsMod(c)))
                .or_else(|| self.rs_in(m, s, !rest.is_empty(), seen))
                .or_else(|| self.crates.get(s).map(|&c| Res::RsMod(c)))?,
        };
        for (i, s) in rest.iter().enumerate() {
            cur = match cur {
                Res::RsMod(c) if s == "super" => Res::RsMod(self.rmods[c].parent?),
                Res::RsMod(c) => self.rs_in(c, s, i + 1 < rest.len(), seen)?,
                Res::Sym(t) => match self.member(self.deref_type(t), s, 0) {
                    Some(x) => Res::Sym(x),
                    // 열거형 변형이나 derive 된 함수는 타입까지만 잇는다.
                    None => return Some(Res::Sym(t)),
                },
                r => return Some(r),
            };
        }
        Some(cur)
    }

    // ---------- C / C++ ----------

    fn build_c(&mut self) {
        for (g, s) in self.raw.iter().enumerate() {
            if !self.kind(self.sfile[g]).is_c_family() {
                continue;
            }
            if s.parent == NONE && s.owner.is_none() {
                self.c_top.entry(&s.name).or_default().push(g as u32);
            } else if s.kind.is_type() {
                self.c_top.entry(&s.name).or_default().push(g as u32);
            }
            for a in &s.aliases {
                self.c_top.entry(a).or_default().push(g as u32);
            }
        }
        self.c_inc = (0..self.files.len() as u32)
            .map(|f| {
                if !self.kind(f).is_c_family() {
                    return vec![];
                }
                let mut v: Vec<u32> = self.parsed[f as usize]
                    .imports
                    .iter()
                    .filter_map(|i| self.c_include(f, &i.path[0], i.kind))
                    .collect();
                v.sort_unstable();
                v.dedup();
                v
            })
            .collect();
    }

    fn c_include(&self, f: u32, inc: &str, kind: ImportKind) -> Option<u32> {
        let dir = dir_of(self.path(f));
        if kind == ImportKind::Include {
            if let Some(&t) = normalize(&join(dir, inc)).and_then(|p| self.path_ix.get(p.as_str())) {
                return Some(t);
            }
        }
        let inc = normalize(inc.trim_start_matches("../"))?;
        for d in ancestors(dir) {
            for sub in ["", "include", "inc", "Inc", "src"] {
                let p = join(&if sub.is_empty() { d.to_string() } else { join(d, sub) }, &inc);
                if let Some(&t) = self.path_ix.get(p.as_str()) {
                    return Some(t);
                }
            }
        }
        // `-I` 경로를 모르므로 경로 끝이 맞는 헤더 가운데 가장 가까운 것을 고른다.
        let tail = format!("/{inc}");
        let common = |p: &str| p.split('/').zip(dir.split('/')).take_while(|(a, b)| a == b).count();
        self.by_name
            .get(base_name(&inc))?
            .iter()
            .copied()
            .filter(|&c| self.path(c).ends_with(&tail))
            .max_by_key(|&c| common(self.path(c)))
    }

    fn c_closure(&self, f: u32) -> Arc<[u32]> {
        if !self.kind(f).is_c_family() {
            return Arc::default();
        }
        let make = || {
            let mut seen = FxHashSet::default();
            let mut q = vec![f];
            while let Some(x) = q.pop() {
                if seen.insert(x) {
                    q.extend(&self.c_inc[x as usize]);
                }
            }
            let mut v: Vec<u32> = seen.into_iter().collect();
            v.sort_unstable();
            v.into()
        };
        self.c_vis[f as usize].get_or_init(make).clone()
    }

    /// 선언을 정의로 바꾼다. 헤더 안의 인라인 코드는 선언만 알면 되므로 그대로 둔다.
    /// 그러지 않으면 foo.h → foo.c → foo.h 라는 가짜 순환이 생긴다.
    fn definition(&self, cx: &Ctx, s: u32) -> u32 {
        if is_header(self.path(cx.file)) {
            return s;
        }
        self.impl_of.get(&s).copied().unwrap_or(s)
    }

    fn c_name(&self, cx: &Ctx, name: &str) -> Option<(u32, bool)> {
        let c = self.c_top.get(name)?;
        let is_decl = |s: u32| self.raw[s as usize].flags & flags::DECL != 0;
        let is_static = |s: u32| self.raw[s as usize].flags & flags::STATIC != 0;
        let file = |s: u32| self.sfile[s as usize];
        if let Some(&s) = c.iter().find(|&&s| file(s) == cx.file && !is_decl(s)) {
            return Some((s, false));
        }
        if let Some(&s) = c.iter().find(|&&s| cx.vis.binary_search(&file(s)).is_ok()) {
            if !is_decl(s) {
                return Some((s, false));
            }
            return Some((self.definition(cx, s), false));
        }
        let mut defs = c.iter().copied().filter(|&s| !is_decl(s) && !is_static(s));
        let one = defs.next()?;
        // 헤더를 거치지 않고 이름만 맞은 경우
        (defs.next().is_none() && self.raw[one as usize].kind == SymKind::Function)
            .then_some((one, true))
    }

    /// 선언마다 정의를 찾아 짝짓는다. 이름이 같은 정의가 여럿이면 파일 이름이 같은 쪽을 고른다.
    fn pair_decls(&mut self) {
        let mut out = vec![];
        let mut pair = |r: &Self, cands: &[u32]| {
            let defs: Vec<u32> = cands
                .iter()
                .copied()
                .filter(|&s| r.raw[s as usize].flags & (flags::DECL | flags::STATIC) == 0)
                .collect();
            for &d in cands {
                if r.raw[d as usize].flags & flags::DECL == 0 {
                    continue;
                }
                let st = stem(r.path(r.sfile[d as usize]));
                let kind = r.raw[d as usize].kind;
                let same = |s: &&u32| r.raw[**s as usize].kind == kind;
                let best = defs
                    .iter()
                    .filter(same)
                    .find(|&&s| stem(r.path(r.sfile[s as usize])) == st)
                    .or_else(|| (defs.iter().filter(same).count() == 1).then(|| &defs[0]).filter(same));
                if let Some(&b) = best {
                    out.push((d, b));
                }
            }
        };
        for c in self.c_top.values() {
            pair(self, c);
        }
        // C++ 메서드: 같은 클래스에 붙은 선언과 정의
        let mut by: FxHashMap<(u32, &str), Vec<u32>> = FxHashMap::default();
        for g in 0..self.raw.len() as u32 {
            if self.raw[g as usize].kind != SymKind::Method
                || !self.kind(self.sfile[g as usize]).is_c_family()
            {
                continue;
            }
            let p = self.class_of(g);
            if let Some(p) = p {
                by.entry((p, &self.raw[g as usize].name)).or_default().push(g);
            }
        }
        for c in by.values() {
            let def = c.iter().find(|&&s| self.raw[s as usize].flags & flags::DECL == 0);
            if let Some(&def) = def {
                for &d in c {
                    if self.raw[d as usize].flags & flags::DECL != 0 {
                        out.push((d, def));
                    }
                }
            }
        }
        self.impl_of.extend(out);
    }

    // ---------- 공통 ----------

    fn ctx(&self, f: u32) -> Ctx {
        Ctx {
            file: f,
            module: self.rfile.get(&(f, 0)).copied().unwrap_or(0),
            vis: self.c_closure(f),
            cache: Default::default(),
        }
    }

    fn rs_module(&self, f: u32, module: u16) -> usize {
        self.rfile.get(&(f, module)).copied().unwrap_or(0)
    }

    fn lookup(&self, cx: &Ctx, segs: &[String]) -> Option<(Res, bool)> {
        let first = segs.first()?;
        match self.kind(cx.file) {
            FileKind::Python => {
                let mut cur = self.py_get(cx.file, first, 0)?;
                for s in &segs[1..] {
                    cur = match cur {
                        Res::PyMod(m) => match self.py_item(&m, s, 0) {
                            Some(r) => r,
                            None => return Some((Res::PyMod(m), false)),
                        },
                        Res::Sym(t) => match self.member(self.deref_type(t), s, 0) {
                            Some(x) => Res::Sym(x),
                            None => return Some((Res::Sym(t), false)),
                        },
                        r => return Some((r, false)),
                    };
                }
                Some((cur, false))
            }
            FileKind::Rust => {
                let key = (cx.module, first.clone(), segs.len() > 1);
                if segs.len() == 1 {
                    if let Some(r) = cx.cache.borrow().get(&key) {
                        return r.clone().map(|r| (r, false));
                    }
                }
                let r = self.rs_path(cx.module, segs, &mut Default::default());
                if segs.len() == 1 {
                    cx.cache.borrow_mut().insert(key, r.clone());
                }
                r.map(|r| (r, false))
            }
            k if k.is_script() => {
                let mut cur = self.ts_get(cx.file, first, 0)?;
                for s in &segs[1..] {
                    cur = match cur {
                        Res::File(g) => match self.ts_item(g, s, 0) {
                            Some(r) => r,
                            None => return Some((Res::File(g), false)),
                        },
                        Res::Sym(t) => match self.member(self.deref_type(t), s, 0) {
                            Some(x) => Res::Sym(x),
                            None => return Some((Res::Sym(t), false)),
                        },
                        r => return Some((r, false)),
                    };
                }
                Some((cur, false))
            }
            k if k.is_jvm() => self.jvm_path(cx.file, segs).map(|s| (Res::Sym(s), false)),
            _ => {
                let last = segs.last()?;
                if segs.len() >= 2 {
                    let owner = &segs[segs.len() - 2];
                    if let Some((o, inf)) = self.c_name(cx, owner) {
                        let o = self.deref_type(o);
                        if self.raw[o as usize].kind.is_type() {
                            return Some((Res::Sym(self.member(o, last, 0).unwrap_or(o)), inf));
                        }
                    }
                }
                self.c_name(cx, last).map(|(s, i)| (Res::Sym(s), i))
            }
        }
    }

    fn split(t: &str) -> Vec<String> {
        t.split("::").filter(|s| !s.is_empty()).map(str::to_string).collect()
    }

    fn resolve_type(&self, cx: &Ctx, t: &str) -> Option<u32> {
        match self.lookup(cx, &Self::split(t))? {
            (Res::Sym(s), _) => Some(self.deref_type(s)),
            _ => None,
        }
    }

    /// 변수나 별칭이면 그 타입으로 따라간다.
    fn deref_type(&self, s: u32) -> u32 {
        let mut s = s;
        for _ in 0..4 {
            let r = self.raw[s as usize];
            if r.kind.is_type() {
                return s;
            }
            let Some(t) = &r.ty else { return s };
            let f = self.sfile[s as usize];
            let cx = Ctx {
                file: f,
                module: self.rs_module(f, r.module),
                vis: self.c_closure(f),
                cache: Default::default(),
            };
            let segs = Self::split(t);
            // 자기 이름을 다시 가리키는 별칭
            if segs.last().is_some_and(|l| *l == r.name) {
                return s;
            }
            match self.lookup_shallow(&cx, &segs) {
                Some(n) if n != s => s = n,
                _ => return s,
            }
        }
        s
    }

    /// deref_type 이 다시 자신을 부르지 않도록 첫 이름만 본다.
    fn lookup_shallow(&self, cx: &Ctx, segs: &[String]) -> Option<u32> {
        let one = std::slice::from_ref(segs.last()?);
        let segs = if self.kind(cx.file).is_c_family() { one } else { segs };
        if segs.len() > 1 && self.kind(cx.file) == FileKind::Python {
            let Res::PyMod(m) = self.py_get(cx.file, &segs[0], 0)? else { return None };
            return match self.py_item(&m, &segs[1], 0)? {
                Res::Sym(s) => Some(s),
                _ => None,
            };
        }
        if self.kind(cx.file).is_script() && segs.len() > 1 {
            return match self.ts_get(cx.file, &segs[0], 0)? {
                Res::File(g) => match self.ts_item(g, &segs[1], 0)? {
                    Res::Sym(s) => Some(s),
                    _ => None,
                },
                _ => None,
            };
        }
        if self.kind(cx.file).is_jvm() {
            return if segs.len() > 1 { self.jvm_full(cx.file, segs).or_else(|| self.jvm_get(cx.file, segs.last()?)) } else { self.jvm_get(cx.file, &segs[0]) };
        }
        match self.lookup(cx, segs)?.0 {
            Res::Sym(s) => Some(s),
            _ => None,
        }
    }

    fn class_of(&self, s: u32) -> Option<u32> {
        if s == NONE {
            return None;
        }
        if self.raw[s as usize].kind.is_type() {
            return Some(s);
        }
        let p = self.parent(s);
        if p != NONE { Some(p) } else { self.owner_class.get(&s).copied() }
    }

    fn member(&self, class: u32, name: &str, depth: u8) -> Option<u32> {
        if let Some(&m) = self.members.get(&class).and_then(|m| m.get(name)) {
            return Some(m);
        }
        if depth > 8 {
            return None;
        }
        self.bases.get(&class)?.iter().find_map(|&b| self.member(b, name, depth + 1))
    }

    fn build_members(&mut self) {
        let n = self.raw.len() as u32;
        for g in 0..n {
            let p = self.parent(g);
            if p != NONE {
                self.members.entry(p).or_default().entry(&self.raw[g as usize].name).or_insert(g);
            }
        }
        // 다른 파일에 정의된 메서드를 소속 타입에 붙인다.
        let found: Vec<(u32, u32)> = (0..self.files.len() as u32)
            .into_par_iter()
            .flat_map_iter(|f| {
                let p = &self.parsed[f as usize];
                let mut cx = None;
                let mut out = vec![];
                for (i, s) in p.syms.iter().enumerate() {
                    let Some(o) = &s.owner else { continue };
                    let cx = cx.get_or_insert_with(|| self.ctx(f));
                    cx.module = self.rs_module(f, s.module);
                    if let Some(c) = self.resolve_type(cx, o) {
                        if self.raw[c as usize].kind.is_type() {
                            out.push((self.base[f as usize] + i as u32, c));
                        }
                    }
                }
                out
            })
            .collect();
        for (m, c) in found {
            self.owner_class.insert(m, c);
            self.members.entry(c).or_default().entry(&self.raw[m as usize].name).or_insert(m);
        }
        let bases: Vec<(u32, Vec<u32>)> = (0..self.files.len() as u32)
            .into_par_iter()
            .flat_map_iter(|f| {
                let mut cx = None;
                let mut out = vec![];
                for (i, s) in self.parsed[f as usize].syms.iter().enumerate() {
                    if s.bases.is_empty() {
                        continue;
                    }
                    let g = self.base[f as usize] + i as u32;
                    let cx = cx.get_or_insert_with(|| self.ctx(f));
                    cx.module = self.rs_module(f, s.module);
                    let mut v: Vec<u32> = s
                        .bases
                        .iter()
                        .filter_map(|b| self.resolve_type(cx, b))
                        .filter(|&b| b != g && self.raw[b as usize].kind.is_type())
                        .collect();
                    v.dedup();
                    out.push((g, v));
                }
                out
            })
            .collect();
        self.bases = bases.into_iter().filter(|b| !b.1.is_empty()).collect();
        for (c, m) in &self.members {
            for name in m.keys() {
                self.member_names.entry(name).or_default().push(*c);
            }
        }
    }

    fn infer(&self, f: u32, name: &str) -> Option<u32> {
        if name.len() < 3 || COMMON.contains(&name) {
            return None;
        }
        let [c] = self.member_names.get(name)?[..] else { return None };
        let same_lang = self.kind(f).mixes(self.kind(self.sfile[c as usize]));
        same_lang.then(|| self.member(c, name, 0)).flatten()
    }

    /// 결과: (파일, 심볼 또는 NONE, 추정 여부)
    fn resolve(&self, cx: &Ctx, sym: u32, target: &Target, call: bool) -> Option<(u32, u32, bool)> {
        let hit = |s: u32, inf: bool| {
            let s = self.definition(cx, s);
            Some((self.sfile[s as usize], s, inf))
        };
        let from_res = |r: Res, inf: bool| match r {
            Res::Sym(s) => hit(s, inf),
            Res::PyMod(m) => self.py_file_of(&m).map(|f| (f, NONE, inf)),
            Res::RsMod(_) => None,
            // `const Foo = require("./foo")` 의 Foo 는 그 파일이 내보낸 하나일 수 있다.
            Res::File(f) => match self.ts_item(f, "default", 0) {
                Some(Res::Sym(s)) => hit(s, inf),
                _ => Some((f, NONE, inf)),
            },
        };
        match target {
            Target::Name(n) => {
                // C++ 메서드 안의 이름은 this 의 멤버일 수 있다.
                let lang = self.kind(cx.file);
                if lang.is_jvm() {
                    if let Some(m) = self.jvm_outer(sym, n) {
                        return hit(m, false);
                    }
                }
                let in_class = lang.is_c_family()
                    || (!lang.is_script() && sym != NONE && self.raw[sym as usize].kind.is_type());
                if in_class && lang != FileKind::Rust {
                    if let Some(m) = self.class_of(sym).and_then(|c| self.member(c, n, 0)) {
                        return hit(m, false);
                    }
                }
                match self.lookup(cx, std::slice::from_ref(n)) {
                    Some((r, inf)) => from_res(r, inf),
                    None if lang == FileKind::Rust && call => {
                        self.rs_macros.get(n.as_str()).and_then(|&m| hit(m, false))
                    }
                    None => None,
                }
            }
            Target::Path(p) => {
                // C++ `obj.x` 의 obj 가 this 의 필드인 경우
                if self.kind(cx.file).is_c_family() {
                    if let Some(m) = self.class_of(sym).and_then(|c| self.member(c, &p[0], 0)) {
                        let c = self.deref_type(m);
                        return match self.member(c, &p[1], 0) {
                            Some(x) => hit(x, false),
                            None => hit(m, false),
                        };
                    }
                    if let Some((v, _)) = self.c_name(cx, &p[0]) {
                        if self.raw[v as usize].kind == SymKind::Variable {
                            let c = self.deref_type(v);
                            return hit(self.member(c, &p[1], 0).unwrap_or(v), false);
                        }
                    }
                }
                if self.kind(cx.file).is_jvm() {
                    if let Some(mut m) = self.jvm_outer(sym, &p[0]) {
                        for s in &p[1..] {
                            match self.member(self.deref_type(m), s, 0) {
                                Some(x) => m = x,
                                None => break,
                            }
                        }
                        return hit(m, false);
                    }
                }
                let (r, inf) = self.lookup(cx, p)?;
                from_res(r, inf)
            }
            Target::Member(recv, name) => {
                // 코틀린의 확장 함수는 받는 쪽의 타입을 몰라도 이름으로 찾는다.
                if self.kind(cx.file) == FileKind::Kotlin && call {
                    if let Some(s) = self.jvm_get(cx.file, name).filter(|&s| self.raw[s as usize].owner.is_some()) {
                        return hit(s, false);
                    }
                }
                let class = match recv {
                    Recv::SelfTy => self.class_of(sym)?,
                    Recv::Type(t) => self.resolve_type(cx, t)?,
                    Recv::SelfField(fd) => {
                        let m = self.class_of(sym).and_then(|c| self.member(c, fd, 0))?;
                        if self.raw[m as usize].ty.is_none() {
                            let m = self.infer(cx.file, name)?;
                            return hit(m, true);
                        }
                        let c = self.deref_type(m);
                        if c == m {
                            return None;
                        }
                        c
                    }
                    Recv::Unknown => return hit(self.infer(cx.file, name)?, true),
                };
                hit(self.member(class, name, 0)?, false)
            }
        }
    }

    fn resource(&self, f: u32, s: &str, guess: bool) -> Option<(u32, bool)> {
        let s = s.replace('\\', "/");
        let dir = dir_of(self.path(f));
        if let Some(&t) = normalize(&join(dir, &s)).and_then(|p| self.path_ix.get(p.as_str())) {
            return Some((t, false));
        }
        let s = normalize(s.trim_start_matches("../").trim_start_matches('/'))?;
        for d in ancestors(dir) {
            if let Some(&t) = self.path_ix.get(join(d, &s).as_str()) {
                return Some((t, false));
            }
        }
        if !guess {
            return None;
        }
        let tail = format!("/{s}");
        let mut c = self
            .by_name
            .get(base_name(&s))?
            .iter()
            .copied()
            .filter(|&c| self.path(c).ends_with(&tail) && !self.kind(c).is_code());
        let one = c.next()?;
        c.next().is_none().then_some((one, true))
    }

    fn file_edges(&self, f: u32) -> Vec<Edge> {
        let p = &self.parsed[f as usize];
        let b = self.base[f as usize];
        let g = |s: u32| if s == NONE { NONE } else { b + s };
        let mut map: FxHashMap<(u32, u32, u32, EdgeKind), Edge> = FxHashMap::default();
        let mut add = |from_sym, to, to_sym: u32, kind, line, count, inferred, loops: u8| {
            if to == f && (from_sym == NONE || to_sym == NONE || from_sym == to_sym) {
                return;
            }
            let e = map.entry((from_sym, to, to_sym, kind)).or_insert(Edge {
                from: f,
                from_sym,
                to,
                to_sym,
                line,
                count: 0,
                kind,
                inferred,
                loops: 0,
            });
            e.count += count;
            e.loops = e.loops.max(loops);
            e.inferred &= inferred;
        };
        let mut cx = self.ctx(f);
        for i in &p.imports {
            let t = match i.kind {
                ImportKind::Include | ImportKind::SystemInclude => {
                    self.c_include(f, &i.path[0], i.kind)
                }
                ImportKind::PyImport => {
                    self.py_module(f, &i.path, 0).and_then(|m| self.py_file_of(&m))
                }
                ImportKind::PyFrom => self.py_module(f, &i.path, i.level).and_then(|m| {
                    // `from pkg import mod` 는 mod 파일을 가리킨다.
                    let sub = i.item.as_ref().and_then(|it| match self.py_item(&m, it, 0) {
                        Some(Res::PyMod(s)) => self.py_file_of(&s),
                        _ => None,
                    });
                    sub.or_else(|| self.py_file_of(&m))
                }),
                ImportKind::RustMod => {
                    let m = self.rs_module(f, i.module);
                    let c = self.rmods.get(m).and_then(|m| m.children.get(i.path[0].as_str()));
                    let t = c.and_then(|c| {
                        self.rs_mod_file(self.path(f), self.rmods[m].parent.is_none(), i, p)
                            .filter(|t| self.rfile.get(&(*t, 0)) == Some(c))
                    });
                    if let Some(t) = t {
                        add(NONE, t, NONE, EdgeKind::Mod, i.line, 1, false, 0);
                    }
                    None
                }
                ImportKind::RustUse => {
                    cx.module = self.rs_module(f, i.module);
                    match self.rs_path(cx.module, &i.path, &mut Default::default()) {
                        Some(Res::Sym(s)) => Some(self.sfile[s as usize]),
                        // 모듈만 가져온 경우 실제 사용은 참조에서 잡힌다.
                        _ => None,
                    }
                }
                ImportKind::RustExternCrate => None,
                ImportKind::Ts | ImportKind::TsExport => i.path.first().and_then(|s| self.ts_module(f, s)),
                // 통째로 가져온 패키지는 실제 쓰임에서 잡힌다.
                ImportKind::Jvm => self.jvm_full(f, &i.path).map(|s| self.sfile[s as usize]),
            };
            if let Some(t) = t {
                // `import()` 는 파일을 읽는 순서를 묶지 않는다.
                let late = i.kind == ImportKind::Ts && i.level == 1;
                add(NONE, t, NONE, EdgeKind::Import, i.line, 1, late, 0);
            }
        }
        for r in &p.refs {
            cx.module = self.rs_module(f, r.module);
            let from = g(r.sym);
            let Some((tf, ts, inf)) = self.resolve(&cx, from, &r.target, r.kind == EdgeKind::Call)
            else {
                continue;
            };
            // 클래스와 그 안의 요소 사이는 포함 관계라 선으로 그리지 않는다.
            if ts != NONE && from != NONE && (self.parent(ts) == from || self.parent(from) == ts) {
                continue;
            }
            // C 계열에서 선언이 자기 정의를 가리키는 경우
            if from != NONE && ts != NONE && self.impl_of.get(&from) == Some(&ts) {
                continue;
            }
            add(from, tf, ts, r.kind, r.line, r.count, inf, r.loops);
        }
        for (i, _) in p.syms.iter().enumerate() {
            let s = b + i as u32;
            for &t in self.bases.get(&s).into_iter().flatten() {
                add(s, self.sfile[t as usize], t, EdgeKind::Inherit, self.raw[s as usize].line, 1, false, 0);
            }
            if let Some(&c) = self.owner_class.get(&s) {
                add(s, self.sfile[c as usize], c, EdgeKind::Decl, self.raw[s as usize].line, 1, false, 0);
            }
        }
        for (s, sym, line) in &p.strings {
            if let Some((t, inf)) = self.resource(f, s, true) {
                if t != f {
                    add(g(*sym), t, NONE, EdgeKind::Resource, *line, 1, inf, 0);
                }
            }
        }
        map.into_values().collect()
    }
}

/// 문서나 설정 파일이 언급한 리소스를 잇는다.
fn text_mentions(r: &R, f: u32) -> Vec<Edge> {
    let mut out: FxHashMap<u32, Edge> = FxHashMap::default();
    for (tok, _, line) in &r.parsed[f as usize].strings {
        if let Some((t, _)) = r.resource(f, tok, false) {
            if t != f && !r.kind(t).is_code() {
                out.entry(t)
                    .or_insert(Edge {
                        from: f,
                        from_sym: NONE,
                        to: t,
                        to_sym: NONE,
                        line: *line,
                        count: 0,
                        kind: EdgeKind::Resource,
                        inferred: false,
                        loops: 0,
                    })
                    .count += 1;
            }
        }
    }
    out.into_values().collect()
}

pub struct Linked {
    pub edges: Vec<Edge>,
    /// 부모를 전역 번호로 바꾼 값
    pub parents: Vec<u32>,
    /// 다른 파일에 있는 소속 클래스
    pub owners: FxHashMap<u32, u32>,
    pub bases: FxHashMap<u32, Vec<u32>>,
}

/// 파일을 읽지 않는다. 필요한 내용은 모두 parsed 에 들어 있다.
pub fn link(files: &[Scanned], parsed: &[Arc<Parsed>]) -> Linked {
    let mut r = R::new(files, parsed);
    r.build_python();
    let manifests: Vec<(String, String)> = files
        .iter()
        .zip(parsed)
        .filter_map(|(f, p)| Some((f.path.clone(), p.manifest.clone()?)))
        .collect();
    r.build_rust(&manifests);
    r.build_c();
    r.build_ts(&manifests);
    r.build_jvm();
    r.build_members();
    r.pair_decls();
    let mut edges: Vec<Edge> = (0..files.len() as u32)
        .into_par_iter()
        .flat_map_iter(|f| {
            if r.kind(f).is_code() {
                return r.file_edges(f);
            }
            text_mentions(&r, f)
        })
        .collect();
    for (&d, &i) in &r.impl_of {
        if d != i {
            edges.push(Edge {
                from: r.sfile[i as usize],
                from_sym: i,
                to: r.sfile[d as usize],
                to_sym: d,
                line: r.raw[i as usize].line,
                count: 1,
                kind: EdgeKind::Decl,
                inferred: false,
                loops: 0,
            });
        }
    }
    edges.sort_unstable_by_key(|e| (e.from, e.to, e.from_sym, e.to_sym, e.kind));
    let parents = (0..r.raw.len() as u32).map(|s| r.parent(s)).collect();
    Linked { edges, parents, owners: r.owner_class, bases: r.bases }
}
