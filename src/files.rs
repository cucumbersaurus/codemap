//! 분석하는 폴더의 파일을 여는 곳. 남의 폴더에는 끝나지 않는 파이프, 밖을 가리키는 링크, 끝없는 장치가 있을 수 있다.
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// 무시 규칙 파일은 사람이 적는 글이라 이보다 크지 않다.
const MAX_RULES: u64 = 4 << 20;

/// 링크를 따라가지 않고, 파이프를 기다리지 않는다.
#[cfg(target_os = "macos")]
const FLAGS: i32 = 0x0100 | 0x0004; // O_NOFOLLOW | O_NONBLOCK
#[cfg(not(target_os = "macos"))]
const FLAGS: i32 = 0o400000 | 0o4000;

/// 보통 파일만 연다. 훑은 뒤에 링크나 파이프로 바뀌었으면 실패한다.
pub fn open(path: &Path) -> Result<File> {
    let f = OpenOptions::new().read(true).custom_flags(FLAGS).open(path)?;
    if f.metadata()?.is_file() { Ok(f) } else { Err(Error::new(ErrorKind::InvalidInput, "보통 파일이 아님")) }
}

/// max 바이트까지만 읽는다.
pub fn head(path: &Path, max: u64) -> Result<Vec<u8>> {
    let f = open(path)?;
    let mut b = Vec::with_capacity(f.metadata()?.len().min(max) as usize);
    f.take(max).read_to_end(&mut b)?;
    Ok(b)
}

/// 전부 읽는다. 훑은 뒤에 max 보다 커졌으면 실패한다.
pub fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let b = head(path, max + 1)?;
    if b.len() as u64 > max { Err(Error::new(ErrorKind::InvalidData, "너무 큼")) } else { Ok(b) }
}

/// 없거나, 끝이 있는 보통 파일인가. 링크는 따라가서 본다.
pub fn finite(p: &Path) -> bool {
    std::fs::metadata(p).map_or(true, |m| m.is_dir() || m.is_file() && m.len() <= MAX_RULES)
}

/// 이 폴더의 무시 규칙을 읽어도 되는가. 훑는 라이브러리는 파이프도 그대로 열어 영영 기다린다.
pub fn rules_ok(dir: &Path) -> bool {
    let git = dir.join(".git");
    if ![".gitignore", ".ignore"].iter().all(|n| finite(&dir.join(n))) || !finite(&git) || !finite(&git.join("info/exclude")) {
        return false;
    }
    // 작업 트리의 `.git` 은 진짜 폴더가 적힌 글이다.
    if !git.is_file() {
        return true;
    }
    let line = |p: &Path| head(p, 1 << 16).ok().and_then(|b| Some(PathBuf::from(String::from_utf8_lossy(&b).lines().next()?.trim_start_matches("gitdir: "))));
    let Some(real) = line(&git) else { return true };
    // 라이브러리는 적힌 경로를 실행한 폴더에서부터 찾는다. 어느 쪽으로 읽어도 괜찮아야 한다.
    [real.clone(), dir.join(&real)].iter().all(|d| {
        let common = d.join("commondir");
        finite(&common) && line(&common).is_none_or(|c| [c.clone(), d.join(c)].iter().all(|c| finite(&c.join("info/exclude"))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::process::Command;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("codemap-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn fifo(p: &Path) {
        assert!(Command::new("/usr/bin/mkfifo").arg(p).status().unwrap().success());
    }

    #[test]
    fn opens_only_plain_files() {
        let d = dir("plain");
        std::fs::write(d.join("a"), "12345").unwrap();
        symlink(d.join("a"), d.join("link")).unwrap();
        fifo(&d.join("pipe"));
        assert_eq!(read(&d.join("a"), 5).unwrap(), b"12345");
        assert!(read(&d.join("a"), 4).is_err());
        assert_eq!(head(&d.join("a"), 2).unwrap(), b"12");
        for bad in ["link", "pipe", "none", "."] {
            assert!(read(&d.join(bad), 100).is_err(), "{bad}");
        }
        assert!(read(Path::new("/dev/zero"), 100).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn endless_rules_are_refused() {
        let d = dir("rules");
        assert!(rules_ok(&d));
        std::fs::write(d.join(".gitignore"), "*.log\n").unwrap();
        assert!(rules_ok(&d));
        for name in [".ignore", ".git"] {
            fifo(&d.join(name));
            assert!(!rules_ok(&d), "{name}");
            std::fs::remove_file(d.join(name)).unwrap();
            symlink("/dev/zero", d.join(name)).unwrap();
            assert!(!rules_ok(&d), "{name}");
            std::fs::remove_file(d.join(name)).unwrap();
        }
        // 작업 트리: .git 파일 → 진짜 폴더 → commondir
        let real = d.join("real");
        std::fs::create_dir_all(real.join("info")).unwrap();
        std::fs::write(d.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert!(rules_ok(&d));
        std::fs::write(real.join("commondir"), ".\n").unwrap();
        assert!(rules_ok(&d));
        fifo(&real.join("info/exclude"));
        assert!(!rules_ok(&d));
        std::fs::remove_dir_all(d).unwrap();
    }
}
