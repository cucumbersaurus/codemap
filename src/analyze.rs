//! 분석의 전체 과정. 파일마다 읽은 결과를 간직해 두고, 바뀐 파일만 다시 읽는다.
use crate::history::{self, History};
use crate::model::*;
use crate::parse::{self, Parsed};
use crate::scan::Scanned;
use crate::{diagnose, files, macos, resolve, scan};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// 이보다 큰 소스는 생성된 코드로 보고 구조를 읽지 않는다.
const MAX_SOURCE: u64 = 2 * 1024 * 1024;
/// 이보다 큰 문서와 설정 파일은 안에 적힌 경로를 찾지 않는다.
const MAX_TEXT: u64 = 256 * 1024;
/// 한 폴더에 참조 없는 같은 종류 리소스가 이보다 많으면 노드 하나로 묶는다.
const BUNDLE_MIN: usize = 12;

/// 화면에 보여 줄 진행 상황
#[derive(Default)]
pub struct Progress {
    pub total: AtomicU32,
    pub done: AtomicU32,
}

/// 파일 하나를 읽은 결과
struct Cached {
    size: u64,
    mtime: u128,
    kind: FileKind,
    hash: u64,
    parsed: Arc<Parsed>,
}

pub struct Engine {
    root: PathBuf,
    files: Vec<Scanned>,
    cache: FxHashMap<String, Cached>,
    dirs: FxHashSet<String>,
    /// 무시 규칙에 걸린 것을 확인한 경로. 같은 곳에서 오는 알림을 다시 따지지 않는다.
    ignored: FxHashSet<String>,
    truncated: bool,
    history: Option<History>,
    empty: Arc<Parsed>,
}

fn texty(path: &str) -> bool {
    matches!(
        path.rsplit('.').next().unwrap_or(""),
        "md" | "html" | "htm" | "css" | "json" | "yaml" | "yml" | "toml" | "xml" | "qrc" | "ui" | "cmake" | "tex" | "rst"
    ) || path.ends_with("CMakeLists.txt")
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn readable(f: &Scanned) -> bool {
    if f.kind.is_code() { f.size <= MAX_SOURCE } else { f.size <= MAX_TEXT && texty(&f.path) }
}

/// 파일 하나에서 난 내부 오류가 나머지 파일까지 못 보게 하지 않는다.
fn parse_safe(f: &Scanned, b: &[u8]) -> Parsed {
    let run = std::panic::AssertUnwindSafe(|| parse_bytes(f, b));
    std::panic::catch_unwind(run).unwrap_or_else(|_| Parsed { error: true, ..Default::default() })
}

fn parse_bytes(f: &Scanned, b: &[u8]) -> Parsed {
    let src = String::from_utf8_lossy(b);
    if f.kind.is_code() {
        return parse::parse(f.kind, &src, name_of(&f.path));
    }
    let name = name_of(&f.path);
    let config = matches!(name, "Cargo.toml" | "jsconfig.json" | "package.json") || (name.starts_with("tsconfig") && name.ends_with(".json"));
    let manifest = config.then(|| src.to_string());
    Parsed { strings: parse::mentions(&src), manifest, ..Default::default() }
}

/// background 이면 다른 작업에 밀리는 우선순위로 돈다.
fn pool(threads: usize, background: bool) -> Result<rayon::ThreadPool, String> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .stack_size(64 << 20)
        .start_handler(move |_| {
            if background {
                macos::lower_priority();
            }
        })
        .build()
        .map_err(|e| e.to_string())
}

/// 폴더를 한 번 분석한다.
pub fn run(root: &Path, progress: &Progress) -> Result<Project, String> {
    Engine::open(root, progress).map(|x| x.1)
}

impl Engine {
    pub fn open(root: &Path, progress: &Progress) -> Result<(Engine, Project), String> {
        let t = std::time::Instant::now();
        // 알림은 링크를 푼 경로로 오고, 상대 경로로는 위쪽 저장소를 찾지 못한다.
        let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if !root.is_dir() {
            return Err(format!("폴더를 열 수 없습니다: {}", root.display()));
        }
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        // 분석이 다른 작업을 밀어내지 않도록 코어의 절반만 쓴다. 풀은 분석이 끝나면 사라진다.
        let pool = pool((cores / 2).clamp(1, 8), false)?;
        let mut e = Engine {
            root: root.to_path_buf(),
            files: vec![],
            cache: FxHashMap::default(),
            dirs: FxHashSet::default(),
            ignored: FxHashSet::default(),
            truncated: false,
            history: None,
            empty: Arc::default(),
        };
        let history = std::thread::scope(|s| {
            let h = s.spawn(|| history::read(root));
            pool.install(|| {
                e.rescan();
                e.load(Some(progress));
            });
            h.join().unwrap_or(None)
        });
        e.history = history;
        let mut p = pool.install(|| e.build());
        p.stats.millis = t.elapsed().as_millis();
        Ok((e, p))
    }

    pub fn knows_dir(&self, d: &str) -> bool {
        self.dirs.contains(d)
    }

    fn rescan(&mut self) {
        let t = scan::walk(&self.root, "", None);
        self.files = t.files;
        self.dirs = t.dirs;
        self.ignored.clear();
        self.truncated = t.truncated | scan::finish(&mut self.files);
    }

    /// 아직 안 읽었거나 바뀐 파일을 읽는다. 내용이 달라진 것이 있으면 true
    fn load(&mut self, progress: Option<&Progress>) -> bool {
        let stale: Vec<&Scanned> = self
            .files
            .iter()
            .filter(|f| {
                readable(f)
                    && self
                        .cache
                        .get(&f.path)
                        .is_none_or(|c| (c.size, c.mtime, c.kind) != (f.size, f.mtime, f.kind))
            })
            .collect();
        if let Some(p) = progress {
            p.total.store(stale.len() as u32, Ordering::Relaxed);
        }
        let done: Vec<(String, Cached, bool)> = stale
            .par_iter()
            .filter_map(|f| {
                // 열지 못한 파일은 적어 두지 않아 다음 갱신 때 다시 해 본다.
                let bytes = files::read(&self.root.join(&f.path), MAX_SOURCE);
                if let Some(p) = progress {
                    p.done.fetch_add(1, Ordering::Relaxed);
                }
                let bytes = bytes.ok()?;
                let hash = parse::fingerprint(&bytes);
                let old = self.cache.get(&f.path).filter(|c| c.hash == hash && c.kind == f.kind);
                // 저장만 다시 하고 내용이 같으면 앞서 읽은 결과를 그대로 쓴다.
                let parsed = match old {
                    Some(c) => c.parsed.clone(),
                    None => Arc::new(parse_safe(f, &bytes)),
                };
                let c = Cached { size: f.size, mtime: f.mtime, kind: f.kind, hash, parsed };
                Some((f.path.clone(), c, old.is_none()))
            })
            .collect();
        let mut changed = false;
        for (path, c, new) in done {
            changed |= new;
            self.cache.insert(path, c);
        }
        changed
    }

    /// 알림으로 받은 경로를 반영한다. 구조에 영향이 없으면 None
    pub fn update(&mut self, paths: &[PathBuf], mut rescan: bool) -> Option<Project> {
        let t = std::time::Instant::now();
        let mut changed = false;
        let mut git = false;
        let mut rel: Vec<String> = vec![];
        for p in paths {
            let s = p.to_string_lossy();
            if let Some((_, g)) = s.split_once("/.git/") {
                git |= g == "HEAD" || g == "packed-refs" || g == "logs/HEAD" || g.starts_with("refs/heads/");
                continue;
            }
            let Ok(r) = p.strip_prefix(&self.root) else { continue };
            let r = r.to_string_lossy().into_owned();
            // 무시한 폴더 안의 규칙은 여기에 영향이 없다. 패키지를 설치할 때마다 전체를 훑지 않게 한다.
            if self.dirs.contains(r.rsplit_once('/').map_or("", |x| x.0)) {
                let name = name_of(&r);
                rescan |= matches!(name, ".gitignore" | ".ignore");
                // 옆 폴더가 빌드 결과인지 알려 주는 파일이 생기거나 없어졌다.
                rescan |= scan::MARKERS.contains(&name) && p.is_file() != self.files.iter().any(|f| f.path == r);
            }
            if !r.is_empty() {
                rel.push(r);
            }
        }
        rel.sort_unstable();
        rel.dedup();
        if rescan {
            let before = std::mem::take(&mut self.files);
            self.rescan();
            changed = before.len() != self.files.len()
                || before.iter().zip(&self.files).any(|(a, b)| (&a.path, a.size, a.mtime) != (&b.path, b.size, b.mtime));
        } else {
            for r in rel {
                changed |= self.touch(&r);
            }
            if changed {
                self.truncated |= scan::finish(&mut self.files);
            }
        }
        if git {
            let head = history::head(&self.root);
            if head.as_deref() != self.history.as_ref().map(|h| h.head.as_str()) {
                self.history = history::read(&self.root);
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        let pool = pool(4, true).ok()?;
        pool.install(|| {
            let live: FxHashSet<&str> = self.files.iter().map(|f| f.path.as_str()).collect();
            let gone = self.cache.keys().filter(|k| !live.contains(k.as_str())).cloned().collect::<Vec<_>>();
            for k in &gone {
                self.cache.remove(k);
            }
            self.load(None);
            let mut p = self.build();
            p.stats.millis = t.elapsed().as_millis();
            Some(p)
        })
    }

    /// 경로 하나를 다시 본다. 목록이 달라지면 true
    fn touch(&mut self, r: &str) -> bool {
        // 무시한 폴더 안에서 온 알림
        let mut up = Some(r);
        while let Some(d) = up {
            if self.ignored.contains(d) {
                return false;
            }
            up = d.rsplit_once('/').map(|x| x.0);
        }
        let full = self.root.join(r);
        let meta = std::fs::symlink_metadata(&full).ok();
        // 대소문자나 한글 풀어쓰기만 다른 옛 이름으로도 파일이 열린다. 디스크에 적힌 이름만 남긴다.
        if meta.as_ref().is_some_and(|m| !m.is_symlink())
            && let Ok(real) = full.canonicalize()
        {
            let real = real.strip_prefix(&self.root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            if real != r {
                return self.forget(r) | (!real.is_empty() && self.touch(&real));
            }
        }
        // finish 전까지는 목록이 정렬되어 있지 않을 수 있어 차례로 찾는다.
        let at = self.files.iter().position(|f| f.path == r);
        match meta {
            None => self.forget(r),
            Some(m) if m.is_file() && at.is_some() => {
                let new = scan::describe(r, &m);
                let f = &mut self.files[at.unwrap()];
                if (f.size, f.mtime) == (new.size, new.mtime) {
                    return false;
                }
                let size = f.size;
                f.size = new.size;
                f.mtime = new.mtime;
                // 내용이 그대로인 저장은 여기서 걸러 그림을 다시 만들지 않는다.
                let same = self.cache.get(r).is_some_and(|c| {
                    size == new.size && files::read(&full, MAX_SOURCE).is_ok_and(|b| parse::fingerprint(&b) == c.hash)
                });
                !same
            }
            Some(m) if m.is_dir() && self.dirs.contains(r) => self.compare(r),
            // 파일이 폴더나 링크로 바뀌었으면 앞서 적은 것을 지우고 새로 본다.
            Some(_) => self.forget(r) | self.discover(r),
        }
    }

    /// 아는 폴더에서 온 알림. 지우고 새로 만들었거나 다른 폴더를 그 이름으로 옮겨 왔으면 안의 파일마다 알림이 오지 않는다.
    fn compare(&mut self, r: &str) -> bool {
        let t = scan::walk(&self.root, r, None);
        let inside = format!("{r}/");
        let new: FxHashMap<&str, &Scanned> = t.files.iter().map(|f| (f.path.as_str(), f)).collect();
        let n = self.files.len();
        self.files.retain(|f| !f.path.starts_with(&inside) || new.contains_key(f.path.as_str()));
        let mut changed = n != self.files.len();
        self.dirs.retain(|d| !d.starts_with(&inside));
        self.dirs.extend(t.dirs.iter().cloned());
        let old: FxHashMap<&str, (u64, u128)> = self.files.iter().filter(|f| f.path.starts_with(&inside)).map(|f| (f.path.as_str(), (f.size, f.mtime))).collect();
        let add: Vec<Scanned> = t.files.iter().filter(|f| !old.contains_key(f.path.as_str())).cloned().collect();
        let edited: Vec<&str> = t.files.iter().filter(|f| old.get(f.path.as_str()).is_some_and(|o| *o != (f.size, f.mtime))).map(|f| f.path.as_str()).collect();
        changed |= !add.is_empty();
        self.files.extend(add);
        for f in edited {
            changed |= self.touch(f);
        }
        changed
    }

    /// 경로와 그 아래를 목록에서 뺀다.
    fn forget(&mut self, r: &str) -> bool {
        let inside = format!("{r}/");
        let n = self.files.len();
        self.files.retain(|f| f.path != r && !f.path.starts_with(&inside));
        self.dirs.retain(|d| d != r && !d.starts_with(&inside));
        n != self.files.len()
    }

    /// 처음 보는 경로. 아는 폴더의 바로 아래까지 올라가 무시 규칙에 걸리는지 본다.
    fn discover(&mut self, r: &str) -> bool {
        let mut child = r;
        let mut dir = "";
        while let Some((d, _)) = child.rsplit_once('/') {
            if self.dirs.contains(d) {
                dir = d;
                break;
            }
            child = d;
        }
        let t = scan::walk(&self.root, dir, Some(1));
        if let Some(f) = t.files.into_iter().find(|f| f.path == child) {
            self.files.retain(|x| x.path != f.path);
            self.files.push(f);
            return true;
        }
        if !t.dirs.contains(child) {
            if self.ignored.len() > 10_000 {
                self.ignored.clear();
            }
            // 훑는 사이에 지워진 임시 파일은 무시 규칙에 걸린 것이 아니다.
            if self.root.join(child).exists() {
                self.ignored.insert(child.to_string());
            }
            return false;
        }
        let t = scan::walk(&self.root, child, None);
        self.dirs.extend(t.dirs);
        let have: FxHashSet<String> = t.files.iter().map(|f| f.path.clone()).collect();
        self.files.retain(|f| !have.contains(&f.path));
        self.files.extend(t.files);
        !have.is_empty()
    }

    fn build(&self) -> Project {
        let parsed: Vec<Arc<Parsed>> = self
            .files
            .iter()
            .map(|f| self.cache.get(&f.path).filter(|_| readable(f)).map_or_else(|| self.empty.clone(), |c| c.parsed.clone()))
            .collect();
        let hash: Vec<u64> = self
            .files
            .iter()
            .map(|f| match self.cache.get(&f.path) {
                Some(c) => c.hash,
                None => f.size ^ f.mtime as u64,
            })
            .collect();
        let linked = resolve::link(&self.files, &parsed);
        let mut p = assemble(&self.root, &self.files, &hash, &parsed, &linked);
        p.stats.truncated = self.truncated;
        p.stats.unread = self.files.iter().filter(|f| f.kind.is_code() && readable(f) && !self.cache.contains_key(&f.path)).count();
        diagnose::run(&mut p, &parsed, &linked, self.history.as_ref());
        p
    }
}

fn assemble(
    root: &Path,
    files: &[Scanned],
    hash: &[u64],
    parsed: &[Arc<Parsed>],
    linked: &resolve::Linked,
) -> Project {
    let mut p = Project { root: root.to_path_buf(), ..Default::default() };
    p.stats.scanned = files.len();
    p.stats.code_files = files.iter().filter(|f| f.kind.is_code()).count();
    p.stats.skipped_large =
        files.iter().filter(|f| f.kind.is_code() && f.size > MAX_SOURCE).count();
    p.stats.partial = parsed.iter().filter(|p| p.facts.partial).count();
    p.stats.parse_errors = parsed.iter().filter(|p| p.error).count();

    let mut touched = vec![false; files.len()];
    for e in &linked.edges {
        touched[e.from as usize] = true;
        touched[e.to as usize] = true;
    }
    let dir_of = |s: &str| s.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    let ext_of = |s: &str| {
        let n = s.rsplit('/').next().unwrap_or(s);
        n.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default()
    };
    let mut groups: FxHashMap<(String, String), Vec<usize>> = FxHashMap::default();
    for (i, f) in files.iter().enumerate() {
        if !f.kind.is_code() && !touched[i] {
            groups.entry((dir_of(&f.path), ext_of(&f.path))).or_default().push(i);
        }
    }
    let mut bundle_of: FxHashMap<usize, (usize, u32, u64)> = FxHashMap::default();
    for g in groups.values().filter(|g| g.len() > BUNDLE_MIN) {
        let size = g.iter().map(|&i| files[i].size).sum();
        for &i in g {
            bundle_of.insert(i, (g[0], g.len() as u32, size));
        }
    }

    let mut dir_ix: FxHashMap<String, u32> = FxHashMap::default();
    p.dirs.push(Dir { path: "".into(), parent: NONE });
    dir_ix.insert(String::new(), 0);
    fn dir_id(d: &str, p: &mut Project, ix: &mut FxHashMap<String, u32>) -> u32 {
        if let Some(&i) = ix.get(d) {
            return i;
        }
        let up = d.rsplit_once('/').map(|x| x.0).unwrap_or("");
        let parent = dir_id(up, p, ix);
        p.dirs.push(Dir { path: d.into(), parent });
        ix.insert(d.to_string(), p.dirs.len() as u32 - 1);
        p.dirs.len() as u32 - 1
    }

    let mut remap = vec![NONE; files.len()];
    let mut sym = 0u32;
    for (i, f) in files.iter().enumerate() {
        let n = parsed[i].syms.len() as u32;
        let (path, size, bundle) = match bundle_of.get(&i) {
            Some(&(first, _, _)) if first != i => {
                remap[i] = remap[first];
                continue;
            }
            Some(&(_, count, size)) => {
                let e = ext_of(&f.path);
                let label = if e.is_empty() { "확장자 없음".into() } else { format!("*.{e}") };
                let d = dir_of(&f.path);
                let sep = if d.is_empty() { "" } else { "/" };
                (format!("{d}{sep}{label}"), size, count)
            }
            None => (f.path.clone(), f.size, 0),
        };
        let dir = dir_id(&dir_of(&path), &mut p, &mut dir_ix);
        let test = f.kind.is_code() && (parsed[i].test || path.split('/').any(|d| matches!(d, "test" | "tests" | "__tests__")));
        remap[i] = p.files.len() as u32;
        p.files.push(FileNode {
            path: path.into(),
            label_at: 0,
            kind: f.kind,
            dir,
            size,
            loc: parsed[i].loc,
            sym_start: sym,
            sym_end: sym + n,
            bundle,
            entry: parsed[i].entry,
            fan_in: 0,
            fan_out: 0,
            cycle: NONE,
            impact: 0,
            test,
            hash: hash[i],
        });
        let me = p.files.len() as u32 - 1;
        for s in &parsed[i].syms {
            let g = p.symbols.len();
            p.symbols.push(Symbol {
                name: s.name.as_str().into(),
                file: me,
                parent: linked.parents[g],
                line: s.line,
                end_line: s.end_line,
                cognitive: s.cognitive,
                nesting: s.nesting,
                params: s.param_names.len().min(255) as u8,
                kind: s.kind,
                flags: if test { s.flags | flags::TEST } else { s.flags },
                fan_in: 0,
                fan_out: 0,
                hash: s.hash,
            });
        }
        sym += n;
    }

    shortest_labels(&mut p.files);

    p.edges = linked.edges.clone();
    for e in &mut p.edges {
        e.from = remap[e.from as usize];
        e.to = remap[e.to as usize];
    }

    // 파일 단위로 합친다.
    let mut agg: FxHashMap<(u32, u32), FileEdge> = FxHashMap::default();
    for e in p.edges.iter().filter(|e| e.from != e.to) {
        let strong = !e.inferred
            && matches!(e.kind, EdgeKind::Import | EdgeKind::Inherit | EdgeKind::Call | EdgeKind::Use);
        let a = agg.entry((e.from, e.to)).or_insert(FileEdge {
            from: e.from,
            to: e.to,
            weight: 0,
            strong: false,
            kind: e.kind,
            in_cycle: false,
        });
        a.weight += e.count;
        a.strong |= strong;
        a.kind = a.kind.max(e.kind);
    }
    p.file_edges = agg.into_values().collect();
    p.file_edges.sort_unstable_by_key(|e| (e.from, e.to));
    p.adj = vec![vec![]; p.files.len()];
    for (i, e) in p.file_edges.iter().enumerate() {
        p.adj[e.from as usize].push(i as u32);
        p.adj[e.to as usize].push(i as u32);
        if e.kind != EdgeKind::Mod {
            p.files[e.from as usize].fan_out += 1;
            p.files[e.to as usize].fan_in += 1;
        }
    }
    p.sym_adj = vec![vec![]; p.files.len()];
    for (i, e) in p.edges.iter().enumerate() {
        p.sym_adj[e.from as usize].push(i as u32);
        if e.to != e.from {
            p.sym_adj[e.to as usize].push(i as u32);
        }
        if e.kind == EdgeKind::Decl {
            continue;
        }
        // 안쪽 요소로 오가는 의존은 바깥 클래스에도 더한다.
        let up = |s: u32| if s == NONE { NONE } else { p.symbols[s as usize].parent };
        let (fp, tp) = (up(e.from_sym), up(e.to_sym));
        for s in [e.from_sym, fp] {
            if s != NONE && s != tp && s != e.to_sym {
                p.symbols[s as usize].fan_out += 1;
            }
        }
        for s in [e.to_sym, tp] {
            if s != NONE && s != fp && s != e.from_sym {
                p.symbols[s as usize].fan_in += 1;
            }
        }
    }
    p
}

/// 겹치지 않을 때까지 폴더를 하나씩 앞에 붙인다.
fn shortest_labels(files: &mut [FileNode]) {
    let start = |p: &str, depth: usize| p.rmatch_indices('/').nth(depth).map(|(i, _)| i + 1).unwrap_or(0);
    let mut todo: Vec<usize> = (0..files.len()).collect();
    for depth in 0..32 {
        let mut n: FxHashMap<&str, u32> = FxHashMap::default();
        for &i in &todo {
            *n.entry(&files[i].path[start(&files[i].path, depth)..]).or_default() += 1;
        }
        let dup: Vec<bool> =
            todo.iter().map(|&i| n[&files[i].path[start(&files[i].path, depth)..]] > 1).collect();
        for &i in &todo {
            files[i].label_at = start(&files[i].path, depth) as u32;
        }
        let mut k = dup.iter();
        todo.retain(|_| *k.next().unwrap());
        if todo.is_empty() {
            break;
        }
    }
}

pub fn human(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} KB", n as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", n as f64 / 1_073_741_824.0),
    }
}
