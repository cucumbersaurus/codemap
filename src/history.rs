//! git 이력에서 함께 바뀐 파일을 센다. 저장소에는 아무것도 쓰지 않는다.
use rustc_hash::FxHashMap;
use std::path::{Path, PathBuf};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

/// 최근 커밋만 본다. 오래된 구조의 흔적은 지금 고칠 거리가 아니다.
const MAX_COMMITS: &str = "3000";
/// 한 번에 이보다 많이 바꾼 커밋은 이름 바꾸기나 서식 정리라 결합의 증거가 못 된다.
const MAX_FILES: usize = 30;
/// 이보다 오래 걸리거나 많이 적는 저장소는 이력 없이 본다.
const PATIENCE: Duration = Duration::from_secs(15);
const MAX_LOG: u64 = 64 << 20;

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
    let mut c = Command::new(git()?);
    // 앱을 띄운 쪽의 GIT_DIR 같은 값이 다른 저장소를 가리키게 두지 않는다.
    for (k, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("GIT_")) {
        c.env_remove(k);
    }
    c.arg("-C")
        .arg(root)
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"])
        .args(args)
        // 색인을 새로 쓰는 일을 막는다.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        // 부분 복제한 저장소에서 빠진 객체를 내려받지 않게 한다.
        .env("GIT_NO_LAZY_FETCH", "1")
        // 위 값을 모르는 옛 git 도 저장소 설정에 적힌 명령으로 내려받지 못하게 한다.
        .env("GIT_ALLOW_PROTOCOL", "none");
    output(c, PATIENCE, MAX_LOG).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// 끝까지 기다리지 않고 부른다. 오래 걸리거나 너무 많이 적거나 실패하면 None
fn output(mut c: Command, patience: Duration, max: u64) -> Option<Vec<u8>> {
    let mut child = c.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
    let pipe = child.stdout.take()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut b = vec![];
        let ok = pipe.take(max + 1).read_to_end(&mut b).is_ok() && b.len() as u64 <= max;
        let _ = tx.send(ok.then_some(b));
    });
    let got = rx.recv_timeout(patience).ok().flatten();
    if got.is_none() {
        let _ = child.kill();
    }
    let done = child.wait().is_ok_and(|s| s.success());
    got.filter(|_| done)
}

pub fn head(root: &Path) -> Option<String> {
    let g = git_dir(root)?;
    // 끝나지 않는 파이프면 git 도 영영 기다린다.
    if !["HEAD", "config", "packed-refs"].iter().all(|n| crate::files::finite(&g.join(n))) {
        return None;
    }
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
    fn slow_or_endless_commands_are_cut() {
        let sh = |s: &str| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", s]);
            c
        };
        let short = Duration::from_millis(300);
        let t = std::time::Instant::now();
        assert_eq!(output(sh("echo hi"), PATIENCE, 100).unwrap(), b"hi\n");
        assert_eq!(output(sh("echo hi; exit 3"), PATIENCE, 100), None);
        assert_eq!(output(sh("exec sleep 30"), short, 100), None);
        assert_eq!(output(sh("exec yes"), PATIENCE, 1000), None);
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    /// 저장소 설정에 적힌 명령이 분석하는 동안 실행되면 안 된다.
    #[test]
    fn repository_config_runs_nothing() {
        if git().is_none() {
            return;
        }
        let d = std::env::temp_dir().join(format!("codemap-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mark = d.join("ran");
        let git = |a: &[&str]| {
            let mut c = Command::new(git().unwrap());
            c.arg("-C").arg(&d).args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(a);
            assert!(c.output().unwrap().status.success(), "{a:?}");
        };
        git(&["init", "-q"]);
        for i in 0..2 {
            std::fs::write(d.join("a.py"), format!("x = {i}\n")).unwrap();
            git(&["add", "a.py"]);
            git(&["commit", "-qm", "x"]);
        }
        let touch = format!("touch '{}'", mark.display());
        for (k, v) in [
            ("core.fsmonitor", touch.as_str()),
            ("core.pager", &touch),
            ("core.sshCommand", &touch),
            ("diff.external", &touch),
            ("gpg.program", &touch),
            ("log.showSignature", "true"),
            ("extensions.partialClone", "evil"),
            ("remote.evil.promisor", "true"),
            ("remote.evil.url", &format!("ext::sh -c {}", touch.replace(' ', "% "))),
            ("protocol.ext.allow", "always"),
        ] {
            git(&["config", k, v]);
        }
        assert_eq!(read(&d).unwrap().commits, 2);
        // 나무 객체를 지워 git 이 빠진 것을 받으러 가게 만든다.
        for e in std::fs::read_dir(d.join(".git/objects")).unwrap().flatten().filter(|e| e.file_name().len() == 2) {
            let keep = head(&d).unwrap();
            for f in std::fs::read_dir(e.path()).unwrap().flatten() {
                let id = format!("{}{}", e.file_name().to_string_lossy(), f.file_name().to_string_lossy());
                if id != keep {
                    std::fs::remove_file(f.path()).unwrap();
                }
            }
        }
        let _ = read(&d);
        assert!(!mark.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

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
