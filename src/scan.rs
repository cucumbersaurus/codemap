//! 프로젝트 폴더를 훑어 파일 목록을 만든다.
use crate::files;
use crate::model::FileKind;
use ignore::WalkBuilder;
use rustc_hash::FxHashSet;
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Scanned {
    pub path: String,
    pub size: u64,
    /// 수정 시각 (나노초)
    pub mtime: u128,
    pub kind: FileKind,
}

/// 이보다 많으면 나머지는 버리고 화면에 알린다.
const MAX_FILES: usize = 300_000;
const MAX_CODE: usize = 30_000;

/// is_generated_dir 가 보는 파일
pub const MARKERS: &[&str] = &["package.json", "pom.xml", "build.gradle", "build.gradle.kts", "pyvenv.cfg", "CMakeCache.txt", "CACHEDIR.TAG"];

/// 내려받거나 빌드로 생긴 폴더. 프로젝트 자신의 코드가 아니다.
fn is_generated_dir(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    matches!(
        name,
        "node_modules" | "__pycache__" | "site-packages" | "Pods" | "DerivedData" | "venv"
    ) || name.starts_with("cmake-build-")
        || name.ends_with(".app")
        || name.ends_with(".framework")
        || name.ends_with(".egg-info")
        || p.join("pyvenv.cfg").exists()
        || p.join("CMakeCache.txt").exists()
        || (matches!(name, "Library" | "Temp" | "Logs" | "obj") && is_unity_root(p.parent()))
        || (name == "target" && (p.join("CACHEDIR.TAG").exists() || beside(p, &["pom.xml"])))
        || (matches!(name, "build" | "out" | "bin") && beside(p, &["build.gradle", "build.gradle.kts", "pom.xml"]))
        || (matches!(name, "dist" | "build" | "out" | "coverage") && beside(p, &["package.json"]))
        || name == "bower_components"
}

/// 같은 폴더에 names 가운데 하나가 있는가
fn beside(p: &Path, names: &[&str]) -> bool {
    p.parent().is_some_and(|d| names.iter().any(|n| d.join(n).exists()))
}

fn is_unity_root(p: Option<&Path>) -> bool {
    p.is_some_and(|p| p.join("ProjectSettings").is_dir() && p.join("Assets").is_dir())
}

pub fn describe(rel: &str, m: &std::fs::Metadata) -> Scanned {
    let p = Path::new(rel);
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
    let kind = if name == "CMakeLists.txt" { FileKind::Doc } else { FileKind::from_ext(ext) };
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Scanned { path: rel.to_string(), size: m.len(), mtime, kind }
}

#[derive(Default)]
pub struct Tree {
    pub files: Vec<Scanned>,
    /// 훑은 폴더. 무시한 폴더는 들어 있지 않다.
    pub dirs: FxHashSet<String>,
    pub truncated: bool,
}

/// root 안의 at 폴더를 훑는다. depth 를 주면 그 단계까지만 본다.
/// 무시 규칙은 위쪽 폴더의 .gitignore 까지 똑같이 따른다.
pub fn walk(root: &Path, at: &str, depth: Option<usize>) -> Tree {
    let start = if at.is_empty() { root.to_path_buf() } else { root.join(at) };
    let out: Mutex<Tree> = Mutex::default();
    let top = start.clone();
    // 여기나 위쪽의 규칙을 읽을 수 없으면 규칙 없이 훑는다. 아래쪽 폴더라면 그 폴더만 건너뛴다.
    // 라이브러리는 parents 를 꺼도 다른 규칙이 켜져 있으면 위쪽 폴더의 파일을 연다.
    let rules = start.ancestors().all(files::rules_ok);
    WalkBuilder::new(&start)
        .require_git(false)
        .follow_links(false)
        .parents(rules)
        .ignore(rules)
        .git_ignore(rules)
        .git_exclude(rules)
        .max_depth(depth)
        .threads(if depth.is_some() { 1 } else { 4 })
        .filter_entry(move |e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            !is_dir || e.path() == top || (!is_generated_dir(e.path()) && files::rules_ok(e.path()))
        })
        .build_parallel()
        .run(|| {
            Box::new(|e| {
                let Ok(e) = e else { return ignore::WalkState::Continue };
                let Ok(rel) = e.path().strip_prefix(root) else {
                    return ignore::WalkState::Continue;
                };
                let rel = rel.to_string_lossy();
                let Some(t) = e.file_type() else { return ignore::WalkState::Continue };
                if t.is_dir() {
                    out.lock().unwrap().dirs.insert(rel.into_owned());
                    return ignore::WalkState::Continue;
                }
                if !t.is_file() {
                    return ignore::WalkState::Continue;
                }
                let Ok(m) = e.metadata() else { return ignore::WalkState::Continue };
                let s = describe(&rel, &m);
                let mut o = out.lock().unwrap();
                if o.files.len() >= MAX_FILES {
                    o.truncated = true;
                    return ignore::WalkState::Quit;
                }
                o.files.push(s);
                ignore::WalkState::Continue
            })
        });
    out.into_inner().unwrap()
}

/// 목록을 정렬하고, 프로젝트 전체를 봐야 정해지는 것을 정한다. 한도를 넘어 버린 것이 있으면 true
pub fn finish(v: &mut Vec<Scanned>) -> bool {
    v.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    // 헤더의 언어는 프로젝트에 C++ 소스가 있는지로 정한다.
    let header = |f: &Scanned| f.path.ends_with(".h") || f.path.ends_with(".H");
    let cpp = v.iter().any(|f| f.kind == FileKind::Cpp && !header(f));
    for f in v.iter_mut().filter(|f| header(f)) {
        f.kind = if cpp { FileKind::Cpp } else { FileKind::C };
    }
    let mut code = 0;
    v.retain(|f| {
        code += f.kind.is_code() as usize;
        !f.kind.is_code() || code <= MAX_CODE
    });
    code > MAX_CODE
}
