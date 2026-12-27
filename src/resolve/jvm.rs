//! Java, Kotlin: 패키지로 이름을 찾는다. 두 언어는 서로의 이름을 그대로 쓴다.
use super::*;

#[derive(Default)]
pub(super) struct Jvm<'a> {
    packages: FxHashMap<String, FxHashMap<&'a str, Vec<u32>>>,
    /// 파일마다: 자신의 이름, import 한 이름, 통째로 가져온 것, 패키지
    own: Vec<FxHashMap<&'a str, u32>>,
    uses: Vec<FxHashMap<&'a str, &'a [String]>>,
    globs: Vec<Vec<&'a [String]>>,
    home: Vec<String>,
}

impl<'a> R<'a> {
    pub(super) fn build_jvm(&mut self) {
        if !self.files.iter().any(|f| f.kind.is_jvm()) {
            return;
        }
        for f in 0..self.files.len() as u32 {
            let (mut own, mut uses, mut globs, mut home) = (FxHashMap::default(), FxHashMap::default(), vec![], String::new());
            if self.kind(f).is_jvm() {
                let p = &self.parsed[f as usize];
                home = p.modules.first().map(|m| m.join(".")).unwrap_or_default();
                // 패키지를 적지 않은 파일들은 같은 폴더끼리만 서로 보인다.
                if home.is_empty() {
                    home = format!("/{}", dir_of(self.path(f)));
                }
                let pkg = self.jvm.packages.entry(home.clone()).or_default();
                for top in [true, false] {
                    for (i, s) in p.syms.iter().enumerate().filter(|(_, s)| (s.parent == NONE) == top) {
                        let g = self.base[f as usize] + i as u32;
                        if top {
                            pkg.entry(&s.name).or_default().push(g);
                            own.entry(s.name.as_str()).or_insert(g);
                        } else if s.kind.is_type() {
                            own.entry(s.name.as_str()).or_insert(g);
                        }
                    }
                }
                for i in &p.imports {
                    if i.glob {
                        globs.push(&i.path[..]);
                    } else if let Some(n) = i.alias.as_ref().or(i.path.last()) {
                        uses.insert(n.as_str(), &i.path[..]);
                    }
                }
            }
            self.jvm.own.push(own);
            self.jvm.uses.push(uses);
            self.jvm.globs.push(globs);
            self.jvm.home.push(home);
        }
    }

    /// 패키지 pkg 의 name. 여러 모듈에 같은 것이 있으면 f 와 가까운 쪽
    fn jvm_in(&self, f: u32, pkg: &str, name: &str) -> Option<u32> {
        let v = self.jvm.packages.get(pkg)?.get(name)?;
        let here = self.path(f);
        let common = |s: u32| self.path(self.sfile[s as usize]).bytes().zip(here.bytes()).take_while(|(a, b)| a == b).count();
        if v.len() == 1 { Some(v[0]) } else { v.iter().copied().rev().max_by_key(|&s| common(s)) }
    }

    /// `com.a.Outer.Inner.name` 처럼 끝까지 적은 이름
    pub(super) fn jvm_full(&self, f: u32, path: &[String]) -> Option<u32> {
        for i in (1..path.len()).rev() {
            let Some(mut s) = self.jvm_in(f, &path[..i].join("."), &path[i]) else { continue };
            for n in &path[i + 1..] {
                match self.members.get(&s).and_then(|m| m.get(n.as_str())) {
                    Some(&x) => s = x,
                    None => return Some(s),
                }
            }
            return Some(s);
        }
        None
    }

    pub(super) fn jvm_get(&self, f: u32, name: &str) -> Option<u32> {
        if let Some(&s) = self.jvm.own[f as usize].get(name) {
            return Some(s);
        }
        if let Some(p) = self.jvm.uses[f as usize].get(name) {
            return self.jvm_full(f, p);
        }
        self.jvm_in(f, &self.jvm.home[f as usize], name).or_else(|| {
            self.jvm.globs[f as usize].iter().find_map(|g| {
                self.jvm_in(f, &g.join("."), name).or_else(|| {
                    // `import static a.B.*`
                    let c = self.jvm_full(f, g)?;
                    self.members.get(&c)?.get(name).copied()
                })
            })
        })
    }

    pub(super) fn jvm_path(&self, f: u32, segs: &[String]) -> Option<u32> {
        let Some(mut s) = self.jvm_get(f, &segs[0]) else {
            return if segs.len() > 2 { self.jvm_full(f, segs) } else { None };
        };
        for n in &segs[1..] {
            match self.member(self.deref_type(s), n, 0) {
                Some(x) => s = x,
                None => return Some(s),
            }
        }
        Some(s)
    }

    /// 감싸는 클래스들의 name
    pub(super) fn jvm_outer(&self, sym: u32, name: &str) -> Option<u32> {
        let mut c = self.class_of(sym)?;
        for _ in 0..8 {
            if let Some(m) = self.member(c, name, 0) {
                return Some(m);
            }
            c = self.parent(c);
            if c == NONE {
                break;
            }
        }
        None
    }
}
