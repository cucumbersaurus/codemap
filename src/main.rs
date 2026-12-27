mod analyze;
mod app;
mod canvas;
mod changes;
mod check;
mod code;
mod diagnose;
mod files;
mod graph;
mod history;
mod json;
mod layout;
mod live;
mod macos;
mod model;
mod options;
mod parse;
mod query;
mod resolve;
mod right;
mod rules;
mod scan;
mod settings;
mod syntax;
#[cfg(test)]
mod tests;
mod theme;
mod thumbs;
mod watch;

use model::Goal;

/// 파일 이름과 코드에는 터미널을 조종하는 글자가 들어 있을 수 있다. 보이는 글자로 바꾸고, 한 줄로 적을 것은 줄도 바꾸지 못하게 한다.
fn plain(s: &str, lines: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        // 뒤의 두 구간은 글자의 방향을 뒤집어 다른 이름처럼 보이게 한다.
        if (c.is_control() && !(lines && c == '\n')) || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// 컴파일러처럼 경고마다 `파일:줄: ` 로 시작하는 한 줄로 적는다.
fn list_lines(p: &model::Project, only: Option<&str>) {
    for i in p.issues.iter().filter(|i| p.sev(i) > 0 && only.is_none_or(|o| format!("{:?}", i.kind).eq_ignore_ascii_case(o))) {
        for &(f, l) in &i.lines {
            let head = format!("{l}줄: ");
            let what = i.detail.lines().find_map(|d| d.strip_prefix(&head)).unwrap_or(&i.title);
            println!("{}", plain(&format!("{}:{l}: [{}] {:?}: {what}", p.files[f as usize].path, p.sev(i), i.kind), false));
        }
    }
}

fn report(root: &std::path::Path, goal: Goal, only: Option<&str>, max: usize, lines: bool) -> i32 {
    let mut p = match analyze::run(root, &Default::default()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    p.goal = goal;
    if lines {
        list_lines(&p, only);
        return 0;
    }
    let (s, h) = (&p.stats, &p.shape);
    println!(
        "파일 {} (코드 {}, 화면 노드 {}), 심볼 {}, 간선 {} (추정 {}), 파일 간선 {}, 구문 오류 {}, 큰 파일 제외 {}, 열지 못함 {}, 일부만 검사 {}, {}ms{}",
        s.scanned, s.code_files, p.files.len(), p.symbols.len(), p.edges.len(),
        p.edges.iter().filter(|e| e.inferred).count(), p.file_edges.len(),
        s.parse_errors, s.skipped_large, s.unread, s.partial, s.millis,
        if s.truncated { ", 파일이 너무 많아 일부만 읽음" } else { "" }
    );
    println!(
        "목표 {}. 변경 전파 {:.1}%, 가장 큰 순환 {}개 파일, 의존 깊이 {}, 테스트가 닿는 파일 {}, 읽은 커밋 {}",
        goal.label(), h.propagation * 100.0, h.core, h.depth,
        h.tested.map_or("테스트 없음".into(), |t| format!("{t}/{}", h.code)), h.commits
    );
    let show = |i: &model::Issue| println!("  [{}] {}\n      {}", p.sev(i), plain(&i.title, false), plain(&i.detail, true).replace('\n', "\n      "));
    if only.is_none() {
        println!("\n# 먼저 볼 것");
        for i in diagnose::plan(&p, goal, |_| true) {
            println!("  {} — {}\n      방향: {}", p.issues[i].kind.label(), plain(&p.issues[i].title, false), p.issues[i].kind.rule().fix);
        }
    }
    for k in model::IssueKind::ALL {
        if !k.shown(goal) || only.is_some_and(|o| !format!("{k:?}").eq_ignore_ascii_case(o)) {
            continue;
        }
        let v: Vec<_> = p.issues.iter().filter(|i| i.kind == *k && p.sev(i) > 0).collect();
        println!("\n## {} / {} — {}건", k.group(), k.label(), v.len());
        v.iter().take(max).for_each(|i| show(i));
    }
    0
}

const USAGE: &str = "\
codemap [폴더]                 창을 열고 폴더를 분석합니다
codemap --report <폴더>        진단만 글로 출력합니다
                               --only <항목 이름> --max <항목마다 보일 수>
                               --lines  경고마다 파일:줄 로 시작하는 한 줄로 적습니다
codemap --check <폴더>         줄마다 적어 둔 정답으로 진단을 채점합니다 (samples 폴더 참고)
공통: --goal <safe|fast|maintain>  안정성·보안, 고성능 컴퓨팅, 유지관리 (기본)
창을 열 때 쓰는 옵션: --query <쿼리> --select <파일 또는 심볼> --issue <먼저 볼 것의 순번, 0부터>
                      --layered --isolate --zoom <배율> --changes --shot <저장할.png>
                      --settings --folders  설정 창이나 폴더 목록을 연 채로 시작합니다
                      --after <횟수>  파일 변경을 그만큼 반영한 뒤에 화면을 저장합니다";

#[derive(Default)]
struct Cli {
    boot: app::Boot,
    report: bool,
    check: bool,
    lines: bool,
    only: Option<String>,
    max: Option<usize>,
}

fn cli(args: Vec<String>) -> Result<Cli, String> {
    let mut c = Cli::default();
    let b = &mut c.boot;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or(format!("{a} 뒤에 값이 필요합니다"));
        let bad = |_| "숫자가 필요합니다".to_string();
        match a.as_str() {
            "--report" => c.report = true,
            "--check" => c.check = true,
            "--lines" => c.lines = true,
            "--only" => c.only = Some(val()?),
            "--max" => c.max = Some(val()?.parse().map_err(bad)?),
            "--goal" => {
                let v = val()?;
                b.goal = Some(Goal::from_key(&v).ok_or(format!("모르는 목표: {v}"))?);
            }
            "--query" => b.query = Some(val()?),
            "--select" => b.select = Some(val()?),
            "--issue" => b.issue = Some(val()?.parse().map_err(bad)?),
            "--zoom" => b.zoom = Some(val()?.parse().ok().filter(|z: &f32| z.is_finite() && *z > 0.0).ok_or("0보다 큰 숫자가 필요합니다")?),
            "--shot" => b.shot = Some(val()?.into()),
            "--after" => b.after = val()?.parse().map_err(bad)?,
            "--changes" => b.changes = true,
            "--settings" => b.settings = true,
            "--folders" => b.folders = true,
            "--layered" => b.layered = true,
            "--isolate" => b.isolate = true,
            // Finder 가 붙이는 인자
            a if a.starts_with("-psn_") => {}
            a if a.starts_with('-') => return Err(format!("모르는 옵션: {a}")),
            _ => b.root = Some(a.into()),
        }
    }
    Ok(c)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let c = cli(args).unwrap_or_else(|e| {
        eprintln!("{e}\n\n{USAGE}");
        std::process::exit(2);
    });
    let boot = c.boot;
    if c.check {
        let Some(root) = &boot.root else {
            eprintln!("{USAGE}");
            std::process::exit(2);
        };
        let p = analyze::run(root, &Default::default()).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2);
        });
        std::process::exit(check::print(&p, root));
    }
    if c.report {
        let Some(root) = &boot.root else {
            eprintln!("{USAGE}");
            std::process::exit(2);
        };
        std::process::exit(report(root, boot.goal.unwrap_or_default(), c.only.as_deref(), c.max.unwrap_or(8), c.lines));
    }
    let opt = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("CodeMap")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([760.0, 480.0])
            .with_drag_and_drop(true)
            // 비워 두면 앱 번들의 아이콘을 쓴다.
            .with_icon(eframe::egui::IconData::default())
            .with_active(boot.shot.is_none()),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("CodeMap", opt, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, boot))))) {
        eprintln!("창을 열 수 없습니다: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod plain_tests {
    use super::plain;

    #[test]
    fn names_cannot_drive_the_terminal() {
        assert_eq!(plain("가 a.py\n b", true), "가 a.py\n b");
        assert_eq!(plain("a\u{1b}]0;x\u{7}\nb.py:1: fake\r", false), "a\\u{1b}]0;x\\u{7}\\u{a}b.py:1: fake\\u{d}");
        assert_eq!(plain("gp\u{202e}yp.exe\u{9b}2J", true), "gp\\u{202e}yp.exe\\u{9b}2J");
    }
}
