//! 정답이 적힌 폴더로 진단을 채점한다. 결함이 있는 줄에 `기대: 항목이름` 을, 잡지 못하는 줄에 `한계: 항목이름` 을 적어 둔다.
use crate::model::{IssueKind, Project};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// 줄이 아니라 폴더 전체의 모양을 보는 항목. 예제가 작아 늘 나오므로 채점하지 않는다.
fn judged(k: IssueKind) -> bool {
    use IssueKind::*;
    !matches!(
        k,
        DeadCode | Untested | UnusedResource | CloneFn | SimilarClass | ParamClump | Passthrough | BigClass | BigFile | HiddenCoupling | DangerSpread | NoDoc
    )
}

#[derive(Default)]
pub struct Score {
    /// 항목마다 (맞힘, 놓침, 잘못 알림)
    pub by: BTreeMap<IssueKind, [u32; 3]>,
    pub missed: Vec<String>,
    pub wrong: Vec<String>,
    /// 한계로 적어 둔 줄 가운데 (아직 못 잡음, 이제 잡음)
    pub limits: [u32; 2],
    /// 이름을 잘못 적은 표시
    pub unknown: Vec<String>,
}

pub fn score(p: &Project, root: &Path) -> Score {
    let mut out = Score::default();
    let mut want: BTreeMap<(String, u32, IssueKind), bool> = BTreeMap::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in p.files.iter().filter(|f| f.kind.is_code()) {
        let text = crate::files::read(&root.join(&*f.path), 1 << 26).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        for (i, l) in text.lines().enumerate() {
            for (mark, must) in [("기대: ", true), ("한계: ", false)] {
                let Some((_, rest)) = l.split_once(mark) else { continue };
                for name in rest.trim_end_matches("*/").split(',').map(str::trim) {
                    match IssueKind::ALL.iter().find(|k| format!("{k:?}") == name || k.label() == name) {
                        Some(k) => drop(want.insert((f.path.to_string(), i as u32 + 1, *k), must)),
                        None => out.unknown.push(format!("{}:{}  {name}", f.path, i + 1)),
                    }
                }
            }
        }
        texts.insert(f.path.to_string(), text.lines().map(str::to_string).collect());
    }
    let mut got: BTreeMap<(String, u32, IssueKind), &str> = BTreeMap::new();
    for i in p.issues.iter().filter(|i| judged(i.kind)) {
        let mut at: BTreeSet<(u32, u32)> = i.lines.iter().copied().collect();
        // 줄이 없으면 함수가 시작하는 줄로 본다.
        if at.is_empty() {
            at.extend(i.syms.iter().take(1).map(|&s| (p.symbols[s as usize].file, p.symbols[s as usize].line)));
        }
        for (f, l) in at {
            got.insert((p.files[f as usize].path.to_string(), l, i.kind), &i.title);
        }
    }
    let line = |f: &str, l: u32| texts.get(f).and_then(|t| t.get(l as usize - 1)).map(|s| s.trim()).unwrap_or("").to_string();
    for ((f, l, k), must) in &want {
        // 주석 묶음은 표시한 줄 바로 아래에서 시작할 수 있다.
        let hit = got.contains_key(&(f.clone(), *l, *k)) || (*k == IssueKind::DeadComment && got.contains_key(&(f.clone(), l + 1, *k)));
        if !must {
            out.limits[hit as usize] += 1;
            continue;
        }
        out.by.entry(*k).or_default()[!hit as usize] += 1;
        if !hit {
            out.missed.push(format!("{f}:{l}  {} ({k:?})  {}", k.label(), line(f, *l)));
        }
    }
    for ((f, l, k), title) in &got {
        let known = want.contains_key(&(f.clone(), *l, *k)) || (*k == IssueKind::DeadComment && want.contains_key(&(f.clone(), l.saturating_sub(1), *k)));
        if !known {
            out.by.entry(*k).or_default()[2] += 1;
            out.wrong.push(format!("{f}:{l}  {} ({k:?})  {title}", k.label()));
        }
    }
    out
}

pub fn print(p: &Project, root: &Path) -> i32 {
    let s = score(p, root);
    let sum = s.by.values().fold([0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
    if sum[0] + sum[1] == 0 {
        println!("이 폴더에는 '기대: 항목이름' 이 적힌 줄이 없습니다.");
        return 1;
    }
    println!("맞힘  놓침  오탐  항목");
    for (k, [a, b, c]) in &s.by {
        println!("{a:>4}  {b:>4}  {c:>4}  {} ({k:?})", k.label());
    }
    println!("{:>4}  {:>4}  {:>4}  모두", sum[0], sum[1], sum[2]);
    println!("한계로 적어 둔 줄: {}개는 아직 못 잡고 {}개는 잡음", s.limits[0], s.limits[1]);
    for (name, v) in [("모르는 항목 이름", &s.unknown), ("놓친 줄", &s.missed), ("표시가 없는데 나온 경고", &s.wrong)] {
        if !v.is_empty() {
            println!("\n{name}");
            v.iter().for_each(|x| println!("  {}", crate::plain(x, false)));
        }
    }
    (sum[1] + sum[2] > 0 || !s.unknown.is_empty()) as i32
}
