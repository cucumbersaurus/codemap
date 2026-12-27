//! git 이력에서 함께 바뀐 파일을 센다. 저장소에는 아무것도 쓰지 않는다.
use rustc_hash::FxHashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 최근 커밋만 본다. 오래된 구조의 흔적은 지금 고칠 거리가 아니다.
const MAX_COMMITS: &str = "3000";
/// 한 번에 이보다 많이 바꾼 커밋은 이름 바꾸기나 서식 정리라 결합의 증거가 못 된다.
const MAX_FILES: usize = 30;

#[derive(Default)]
pub struct History {
    pub head: String,
    pub commits: u32,
    /// 파일마다 바뀐 횟수
    pub changes: FxHashMap<Box<str>, u32>,
    /// 이름순으로 앞선 파일이 먼저 오는 쌍마다 함께 바뀐 횟수
    pub pairs: FxHashMap<(Box<str>, Box<str>), u32>,
}

/// /usr/bin/git 은 개발 도구가 없으면 설치 창을 띄우므로 실제 실행 파일만 쓴다.
fn git() -> Option<&'static str> {
    [
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
    ]
    .into_iter()
    .find(|p| Path::new(p).exists())
}

/// root 를 담은 저장소의 `.git`
pub fn git_dir(root: &Path) -> Option<PathBuf> {
    root.ancestors().map(|d| d.join(".git")).find(|d| d.exists())
}

fn run(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new(git()?)
        .arg("-C")
        .arg(root)
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"])
        .args(args)
        // 색인을 새로 쓰는 일을 막는다.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        // 부분 복제한 저장소에서 빠진 객체를 내려받지 않게 한다.
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn head(root: &Path) -> Option<String> {
    git_dir(root)?;
    run(root, &["rev-parse", "HEAD"]).map(|s| s.trim().to_string())
}

pub fn read(root: &Path) -> Option<History> {
    let head = head(root)?;
    let log = run(
        root,
        &["log", "--no-merges", "--no-renames", "--relative", "--name-only", "--no-show-signature", "-n", MAX_COMMITS, "--format=%x01"],
    )?;
    Some(parse(head, &log))
}

fn parse(head: String, log: &str) -> History {
    let mut h = History { head, ..Default::default() };
    for c in log.split('\u{1}').skip(1) {
        let mut f: Vec<&str> = c.lines().filter(|l| !l.is_empty()).collect();
        if f.is_empty() {
            continue;
        }
        h.commits += 1;
        if f.len() > MAX_FILES {
            continue;
        }
        f.sort_unstable();
        f.dedup();
        for (i, a) in f.iter().enumerate() {
            *h.changes.entry((*a).into()).or_default() += 1;
            for b in &f[i + 1..] {
                *h.pairs.entry(((*a).into(), (*b).into())).or_default() += 1;
            }
        }
    }
    // 한두 번 겹친 쌍은 쓰지 않으므로 버려 메모리를 줄인다.
    h.pairs.retain(|_, n| *n > 2);
    h.pairs.shrink_to_fit();
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_pairs() {
        let log = "\u{1}\n\na.py\nb.py\n\u{1}\n\nb.py\na.py\n\u{1}\n\na.py\nb.py\nc.py\n";
        let h = parse("x".into(), log);
        assert_eq!(h.commits, 3);
        assert_eq!(h.changes["a.py"], 3);
        assert_eq!(h.pairs.len(), 1);
        assert_eq!(h.pairs[&("a.py".into(), "b.py".into())], 3);
    }
}
