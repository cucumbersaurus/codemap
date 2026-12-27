//! 기준점 이후에 무엇이 바뀌었는지, 그래서 구조가 나아졌는지 나빠졌는지 견준다.
use crate::diagnose::MAX_PER_KIND;
use crate::model::*;
use crate::parse::fingerprint;
use rustc_hash::{FxHashMap, FxHashSet};
use std::time::Instant;

struct Old {
    kind: IssueKind,
    sev: [u8; 3],
    title: String,
    members: Box<[u64]>,
    files: Box<[Box<str>]>,
}

/// 기준점의 모습. 이름 대신 지문만 남겨 메모리를 아낀다.
pub struct Snapshot {
    files: FxHashMap<Box<str>, u64>,
    syms: FxHashMap<u64, u32>,
    issues: Vec<Old>,
    pub shape: Shape,
    pub at: Instant,
}

#[derive(Default)]
pub struct Changes {
    /// 파일마다 바뀌었는가
    pub file: Vec<bool>,
    pub added: Vec<u32>,
    pub modified: Vec<u32>,
    pub removed: Vec<Box<str>>,
    /// 새로 생겼거나 본문이 달라진 요소
    pub syms: FxHashSet<u32>,
    /// 새로 생긴 진단
    pub fresh: Vec<usize>,
    /// 단계가 달라진 진단과 앞서의 단계
    pub moved: Vec<(usize, [u8; 3])>,
    pub solved: Vec<(IssueKind, [u8; 3], String)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.modified.is_empty() && self.removed.is_empty() && self.fresh.is_empty() && self.solved.is_empty() && self.moved.is_empty()
    }
}

/// 심볼마다의 열쇠. 같은 이름이 한 파일에 여럿이면 나온 순서로 구별한다.
pub fn sym_keys(p: &Project) -> Vec<u64> {
    let mut out = Vec::with_capacity(p.symbols.len());
    let mut buf = Vec::new();
    for f in &p.files {
        let mut seen: FxHashMap<u64, u32> = FxHashMap::default();
        for s in f.syms() {
            buf.clear();
            buf.extend_from_slice(f.path.as_bytes());
            buf.push(0);
            buf.extend_from_slice(p.sym_label(s as u32).as_bytes());
            let k = fingerprint(&buf);
            let n = seen.entry(k).or_default();
            out.push(k.wrapping_add((*n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)));
            *n += 1;
        }
    }
    out
}

/// 진단이 가리키는 것들. 심볼이 있으면 심볼로, 없으면 파일로 구별한다.
fn members(p: &Project, keys: &[u64], i: &Issue) -> Box<[u64]> {
    let mut v: Vec<u64> = if i.syms.is_empty() {
        i.files.iter().map(|&f| fingerprint(p.files[f as usize].path.as_bytes())).collect()
    } else {
        i.syms.iter().map(|&s| keys[s as usize]).collect()
    };
    v.sort_unstable();
    v.dedup();
    v.into()
}

/// 두 진단이 같은 문제를 가리키는 정도 (0~1)
fn alike(a: &[u64], b: &[u64]) -> f32 {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n as f32 / (a.len() + b.len() - n).max(1) as f32
}

/// new 의 진단마다 짝이 되는 old 의 진단. 가장 비슷한 것부터 잇는다.
fn pair_up(old: &[(IssueKind, &[u64])], new: &[(IssueKind, &[u64])]) -> Vec<Option<usize>> {
    let mut by: FxHashMap<(IssueKind, u64), Vec<usize>> = FxHashMap::default();
    for (i, (k, m)) in old.iter().enumerate() {
        for &x in m.iter() {
            by.entry((*k, x)).or_default().push(i);
        }
    }
    let mut cand: Vec<(f32, usize, usize)> = vec![];
    for (j, (k, m)) in new.iter().enumerate() {
        let mut seen = FxHashSet::default();
        for &x in m.iter() {
            for &i in by.get(&(*k, x)).into_iter().flatten() {
                if seen.insert(i) {
                    let s = alike(old[i].1, m);
                    if s >= 0.5 {
                        cand.push((s, i, j));
                    }
                }
            }
        }
    }
    cand.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut used = vec![false; old.len()];
    let mut out = vec![None; new.len()];
    for (_, i, j) in cand {
        if !used[i] && out[j].is_none() {
            used[i] = true;
            out[j] = Some(i);
        }
    }
    out
}

/// 갱신 뒤에 앞서 보던 진단이 몇 번으로 바뀌었는지
pub fn follow(old: &Project, i: usize, new: &Project) -> Option<usize> {
    let (ok, nk) = (sym_keys(old), sym_keys(new));
    let want = &old.issues[i];
    let m = members(old, &ok, want);
    (0..new.issues.len())
        .filter(|&j| new.issues[j].kind == want.kind)
        .map(|j| (alike(&m, &members(new, &nk, &new.issues[j])), j))
        .filter(|x| x.0 >= 0.5)
        .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
        .map(|x| x.1)
}

impl Snapshot {
    pub fn new(p: &Project) -> Snapshot {
        let keys = sym_keys(p);
        Snapshot {
            files: p.files.iter().map(|f| (f.path.clone(), f.hash)).collect(),
            syms: keys.iter().zip(&p.symbols).map(|(k, s)| (*k, s.hash)).collect(),
            issues: p
                .issues
                .iter()
                .map(|i| Old {
                    kind: i.kind,
                    sev: i.sev,
                    title: i.title.clone(),
                    members: members(p, &keys, i),
                    files: i.files.iter().map(|&f| p.files[f as usize].path.clone()).collect(),
                })
                .collect(),
            shape: p.shape,
            at: Instant::now(),
        }
    }

    pub fn diff(&self, p: &Project) -> Changes {
        let keys = sym_keys(p);
        let mut c = Changes { file: vec![false; p.files.len()], ..Default::default() };
        for (f, n) in p.files.iter().enumerate() {
            match self.files.get(&n.path) {
                Some(h) if *h == n.hash => continue,
                Some(_) => c.modified.push(f as u32),
                None => c.added.push(f as u32),
            }
            c.file[f] = true;
            for s in n.syms() {
                if self.syms.get(&keys[s]) != Some(&p.symbols[s].hash) {
                    c.syms.insert(s as u32);
                }
            }
        }
        // 안에 든 것이 바뀌어 함께 달라진 클래스는 뺀다.
        let up: FxHashSet<u32> = c.syms.iter().map(|&s| p.symbols[s as usize].parent).filter(|&s| s != NONE).collect();
        c.syms.retain(|s| !up.contains(s) || !self.syms.contains_key(&keys[*s as usize]));
        let live: FxHashSet<&str> = p.files.iter().map(|f| &*f.path).collect();
        c.removed = self.files.keys().filter(|k| !live.contains(&***k)).cloned().collect();
        c.removed.sort_unstable();
        if c.added.is_empty() && c.modified.is_empty() && c.removed.is_empty() && self.shape == p.shape {
            return c;
        }

        let new: Vec<Box<[u64]>> = p.issues.iter().map(|i| members(p, &keys, i)).collect();
        let a: Vec<_> = self.issues.iter().map(|i| (i.kind, &*i.members)).collect();
        let b: Vec<_> = p.issues.iter().zip(&new).map(|(i, m)| (i.kind, &**m)).collect();
        let pair = pair_up(&a, &b);
        // 항목마다 수를 제한하므로, 꽉 찬 항목은 순위가 밀려 사라진 것과 고쳐진 것을 구별할 수 없다.
        // 그런 항목은 바뀐 파일이 낀 것만 센다.
        let mut full: FxHashSet<IssueKind> = FxHashSet::default();
        for k in IssueKind::ALL {
            let n = |v: &[(IssueKind, &[u64])]| v.iter().filter(|x| x.0 == *k).count();
            if n(&a) >= MAX_PER_KIND || n(&b) >= MAX_PER_KIND {
                full.insert(*k);
            }
        }
        let touched: FxHashSet<&str> =
            c.added.iter().chain(&c.modified).map(|&f| &*p.files[f as usize].path).chain(c.removed.iter().map(|r| &**r)).collect();
        let mut kept = vec![false; self.issues.len()];
        for (j, i) in pair.iter().enumerate() {
            let it = &p.issues[j];
            match i {
                Some(i) => {
                    kept[*i] = true;
                    if self.issues[*i].sev != it.sev {
                        c.moved.push((j, self.issues[*i].sev));
                    }
                }
                None if full.contains(&it.kind) && !it.files.iter().any(|&f| c.file[f as usize]) => {}
                None => c.fresh.push(j),
            }
        }
        for (o, _) in self.issues.iter().zip(kept).filter(|x| !x.1) {
            if !full.contains(&o.kind) || o.files.iter().any(|f| touched.contains(&**f)) {
                c.solved.push((o.kind, o.sev, o.title.clone()));
            }
        }
        c
    }
}
