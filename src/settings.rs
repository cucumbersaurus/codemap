//! 사용자가 고른 값. 분석하는 폴더가 아니라 앱의 자료 폴더에 둔다.
use crate::model::Goal;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::path::{Path, PathBuf};

/// 무엇을 눌렀을 때 오른쪽 코드 화면에 무엇을 띄울지
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CodeMode {
    /// 함수 본문이나 경고에 걸린 줄 둘레만
    Part,
    Whole,
    Off,
}

impl CodeMode {
    pub const ALL: [CodeMode; 3] = [CodeMode::Part, CodeMode::Whole, CodeMode::Off];
    fn key(self) -> &'static str {
        match self {
            CodeMode::Part => "part",
            CodeMode::Whole => "whole",
            CodeMode::Off => "off",
        }
    }
    fn from_key(s: &str) -> Option<CodeMode> {
        CodeMode::ALL.into_iter().find(|m| m.key() == s)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub goal: Goal,
    pub live: bool,
    pub sym_code: CodeMode,
    pub issue_code: CodeMode,
    pub code_font: f32,
    /// 오른쪽 화면이 창에서 차지하는 비율
    pub split: f32,
    /// 아래쪽 단축키 띠
    pub hints: bool,
    /// 숨길 이름의 패턴. .gitignore 와 같은 문법이다.
    pub hide: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            goal: Goal::Maintain,
            live: true,
            sym_code: CodeMode::Part,
            issue_code: CodeMode::Part,
            code_font: 11.5,
            split: 0.4,
            hints: true,
            hide: vec![],
        }
    }
}

/// 한 번에 켜고 끄는 패턴 묶음
pub const BUNDLES: &[(&str, &[&str])] = &[
    ("로그와 실행 결과", &["*.log", "logs/", "log/", "runs/", "outputs/", "wandb/"]),
    ("테스트", &["tests/", "test/", "test_*.py", "*_test.py", "conftest.py", "*_test.c", "*_test.cpp", "*_test.rs"]),
];

/// `NaN` 은 숫자로 읽히지만 clamp 를 그대로 지나 화면 계산을 모두 망친다.
fn number(v: &str, old: f32) -> f32 {
    v.parse().ok().filter(|n: &f32| n.is_finite()).unwrap_or(old)
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "goal" => s.goal = Goal::from_key(v).unwrap_or(s.goal),
                "live" => s.live = v != "off",
                "sym_code" => s.sym_code = CodeMode::from_key(v).unwrap_or(s.sym_code),
                "issue_code" => s.issue_code = CodeMode::from_key(v).unwrap_or(s.issue_code),
                "code_font" => s.code_font = number(v, s.code_font).clamp(8.0, 20.0),
                "split" => s.split = number(v, s.split).clamp(0.15, 0.7),
                "hints" => s.hints = v != "off",
                "hide" if !v.trim().is_empty() => s.hide.push(v.to_string()),
                _ => {}
            }
        }
        s
    }

    pub fn text(&self) -> String {
        let on = |b| if b { "on" } else { "off" };
        let mut t = format!(
            "goal={}\nlive={}\nsym_code={}\nissue_code={}\ncode_font={}\nsplit={:.3}\nhints={}\n",
            self.goal.key(),
            on(self.live),
            self.sym_code.key(),
            self.issue_code.key(),
            self.code_font,
            self.split,
            on(self.hints)
        );
        for h in self.hide.iter().filter(|h| !h.trim().is_empty()) {
            t += &format!("hide={h}\n");
        }
        t
    }

    pub fn has_bundle(&self, b: &[&str]) -> bool {
        b.iter().all(|p| self.hide.iter().any(|h| h == p))
    }

    pub fn set_bundle(&mut self, b: &[&str], on: bool) {
        self.hide.retain(|h| !b.contains(&h.as_str()));
        if on {
            self.hide.extend(b.iter().map(|p| p.to_string()));
        }
    }
}

/// 숨길 것: 모든 프로젝트에 쓰는 패턴과, 이 프로젝트에서 고른 폴더나 파일
pub struct Hide {
    rules: Gitignore,
    pub paths: Vec<String>,
}

impl Default for Hide {
    fn default() -> Self {
        Hide { rules: Gitignore::empty(), paths: vec![] }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Off {
    No,
    Path,
    Rule,
}

impl Hide {
    pub fn new(patterns: &[String], paths: Vec<String>) -> Hide {
        let mut b = GitignoreBuilder::new("");
        for p in patterns {
            // 잘못 쓴 패턴은 그 줄만 건너뛴다.
            let _ = b.add_line(None, p.trim());
        }
        Hide { rules: b.build().unwrap_or_else(|_| Gitignore::empty()), paths }
    }

    /// 읽을 수 없는 패턴
    pub fn bad(patterns: &[String]) -> Vec<&str> {
        let bad = |p: &&String| GitignoreBuilder::new("").add_line(None, p.trim()).is_err();
        patterns.iter().filter(bad).map(|p| p.as_str()).collect()
    }

    pub fn test(&self, path: &str, dir: bool) -> Off {
        if path.is_empty() {
            return Off::No;
        }
        let under = |p: &String| path.strip_prefix(p.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'));
        if self.paths.iter().any(under) {
            Off::Path
        } else if !self.rules.is_empty() && self.rules.matched_path_or_any_parents(path, dir).is_ignore() {
            Off::Rule
        } else {
            Off::No
        }
    }
}

pub fn data_file(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/CodeMap").join(name))
}

pub fn read(name: &str) -> String {
    // 테스트는 이 컴퓨터의 설정에 기대거나 그것을 바꾸지 않는다.
    if cfg!(test) {
        return String::new();
    }
    data_file(name).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default()
}

pub fn write(name: &str, text: &str) {
    if cfg!(test) {
        return;
    }
    let Some(f) = data_file(name) else { return };
    let _ = std::fs::create_dir_all(f.parent().unwrap());
    let _ = replace(&f, text);
}

/// 다 적은 뒤에 이름을 바꾼다. 적는 도중에 꺼져도 앞서 저장한 것이 남는다.
fn replace(f: &Path, text: &str) -> std::io::Result<()> {
    // 링크로 걸어 둔 설정 파일은 링크를 남기고 가리키는 쪽을 바꾼다.
    let f = &f.canonicalize().unwrap_or_else(|_| f.to_path_buf());
    let new = f.with_extension(format!("{}.new", std::process::id()));
    let done = std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, f));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// 목록 파일은 줄과 탭으로 나뉜다. 이름에 그것이 들어 있으면 적을 수 없다.
pub fn listable(p: &str) -> bool {
    !p.contains(['\n', '\r', '\t'])
}

/// 프로젝트마다 숨긴 폴더. 한 줄에 `프로젝트<탭>폴더` 하나씩 적는다.
pub fn hidden_of(text: &str, root: &Path) -> Vec<String> {
    let root = root.to_string_lossy();
    text.lines().filter_map(|l| l.split_once('\t')).filter(|x| x.0 == root).map(|x| x.1.to_string()).collect()
}

pub fn with_hidden(text: &str, root: &Path, paths: &[String]) -> String {
    let root = root.to_string_lossy();
    let mut out: String =
        text.lines().filter(|l| l.split_once('\t').is_some_and(|x| x.0 != root)).map(|l| format!("{l}\n")).collect();
    for p in paths.iter().filter(|p| listable(&root) && listable(p)) {
        out += &format!("{root}\t{p}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip() {
        let mut s = Settings { goal: Goal::Fast, live: false, sym_code: CodeMode::Whole, issue_code: CodeMode::Off, code_font: 13.0, split: 0.5, hints: false, hide: vec![] };
        s.set_bundle(BUNDLES[0].1, true);
        assert_eq!(Settings::parse(&s.text()), s);
        assert!(s.has_bundle(BUNDLES[0].1) && !s.has_bundle(BUNDLES[1].1));
        // 앞선 버전이 남긴 파일
        let old = Settings::parse("goal=safe\nlive=on\n");
        assert_eq!(old, Settings { goal: Goal::Safe, ..Default::default() });
    }

    #[test]
    fn broken_values_fall_back() {
        for v in ["NaN", "inf", "-inf", "", "x"] {
            let s = Settings::parse(&format!("code_font={v}\nsplit={v}\n"));
            assert_eq!(s, Settings::default(), "{v}");
        }
        let s = Settings::parse("code_font=1e30\nsplit=-5\n");
        assert_eq!((s.code_font, s.split), (20.0, 0.15));
    }

    #[test]
    fn names_cannot_forge_list_lines() {
        let a = Path::new("/p/a");
        let t = with_hidden("", a, &["ok".into(), "x\n/p/b\tsecret".into(), "t\tab".into()]);
        assert_eq!(t, "/p/a\tok\n");
        assert_eq!(with_hidden("", Path::new("/p/x\n/p/b"), &["y".into()]), "");
    }

    #[test]
    fn saving_replaces_whole_file() {
        let d = std::env::temp_dir().join(format!("codemap-set-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("settings.txt");
        replace(&f, "long old text").unwrap();
        replace(&f, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        assert!(replace(&d.join("none/settings.txt"), "x").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hides_folders_and_patterns() {
        let h = Hide::new(&["*.log".into(), "tests/".into(), "!keep.log".into()], vec!["old/exp".into()]);
        assert_eq!(h.test("a/b.log", false), Off::Rule);
        assert_eq!(h.test("a/keep.log", false), Off::No);
        assert_eq!(h.test("x/tests/deep/t.py", false), Off::Rule);
        assert_eq!(h.test("old/exp/a.py", false), Off::Path);
        assert_eq!(h.test("old/exp", true), Off::Path);
        assert_eq!(h.test("old/exp2/a.py", false), Off::No);
        assert_eq!(h.test("", true), Off::No);
    }

    #[test]
    fn hidden_list_is_kept_per_project() {
        let (a, b) = (Path::new("/p/a"), Path::new("/p/b"));
        let t = with_hidden("", a, &["x".into(), "y z".into()]);
        let t = with_hidden(&t, b, &["q".into()]);
        let t = with_hidden(&t, a, &["y z".into()]);
        assert_eq!(hidden_of(&t, a), ["y z"]);
        assert_eq!(hidden_of(&t, b), ["q"]);
    }
}
