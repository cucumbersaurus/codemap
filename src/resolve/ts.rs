//! TypeScript, JavaScript: import 의 글을 파일로 바꾸고, 다시 내보낸 이름을 따라간다.
use super::*;
use crate::json::{self, Json};

pub(super) enum Bind<'a> {
    Sym(u32),
    /// 파일 전체
    Mod(u32),
    /// 다른 파일이 내보낸 이름
    From(u32, &'a str),
}

#[derive(Default)]
pub(super) struct Ts<'a> {
    scope: Vec<FxHashMap<&'a str, Bind<'a>>>,
    out: Vec<FxHashMap<&'a str, Bind<'a>>>,
    /// `export * from`
    star: Vec<Vec<u32>>,
    /// (폴더, 앞부분, 뒷부분, 바꿔 볼 경로들)
    paths: Vec<(String, String, Option<String>, Vec<String>)>,
    roots: Vec<(String, String)>,
    /// 한 저장소에 함께 든 패키지: 이름 → (폴더, 시작 파일)
    packages: FxHashMap<String, (String, Vec<String>)>,
}

const EXT: [&str; 9] = [".ts", ".tsx", ".d.ts", ".js", ".jsx", ".mts", ".cts", ".mjs", ".cjs"];

impl<'a> R<'a> {
    fn ts_config(&mut self, manifests: &[(String, String)]) {
        for (path, text) in manifests {
            let dir = dir_of(path).to_string();
            let name = base_name(path);
            if name == "package.json" {
                let Some(j) = json::parse(text) else { continue };
                let Some(n) = j.get("name").and_then(|n| n.text()) else { continue };
                let entry = ["source", "types", "module", "main"].iter().filter_map(|k| j.get(k)?.text()).map(str::to_string).collect();
                self.ts.packages.insert(n.to_string(), (dir, entry));
            } else if name.ends_with(".json") {
                let Some(j) = json::parse(text) else { continue };
                let Some(o) = j.get("compilerOptions") else { continue };
                let base = o.get("baseUrl").and_then(|b| b.text()).and_then(|b| normalize(&join(&dir, b)));
                if let Some(Json::Map(m)) = o.get("paths") {
                    for (k, v) in m {
                        let Json::List(v) = v else { continue };
                        let at = base.as_deref().unwrap_or(&dir);
                        let to = v.iter().filter_map(|x| normalize(&join(at, x.text()?))).collect();
                        let (head, tail) = k.split_once('*').map_or((k.as_str(), None), |(a, b)| (a, Some(b.to_string())));
                        self.ts.paths.push((dir.clone(), head.to_string(), tail, to));
                    }
                }
                self.ts.roots.extend(base.map(|b| (dir, b)));
            }
        }
    }

    /// 확장자와 index 를 붙여 가며 찾는다.
    fn ts_file(&self, p: &str) -> Option<u32> {
        let get = |p: &str| self.path_ix.get(p).copied().filter(|&f| self.kind(f).is_script());
        if let Some(f) = get(p) {
            return Some(f);
        }
        // `./a.js` 라고 적고 a.ts 를 가리키는 것이 ESM 의 관례다.
        for (js, ts) in [(".js", &[".ts", ".tsx", ".d.ts"][..]), (".jsx", &[".tsx"]), (".mjs", &[".mts"]), (".cjs", &[".cts"])] {
            if let Some(s) = p.strip_suffix(js) {
                if let Some(f) = ts.iter().find_map(|e| get(&format!("{s}{e}"))) {
                    return Some(f);
                }
            }
        }
        EXT.iter().find_map(|e| get(&format!("{p}{e}"))).or_else(|| EXT.iter().find_map(|e| get(&join(p, &format!("index{e}")))))
    }

    pub(super) fn ts_module(&self, f: u32, spec: &str) -> Option<u32> {
        let dir = dir_of(self.path(f));
        let spec = spec.split(['?', '#']).next().filter(|s| !s.is_empty()).unwrap_or(spec);
        if spec.starts_with('.') {
            return self.ts_file(&normalize(&join(dir, spec))?);
        }
        for d in ancestors(dir) {
            for (_, head, tail, to) in self.ts.paths.iter().filter(|p| p.0 == d) {
                let hit = match tail {
                    None => (spec == head).then_some(""),
                    Some(t) => spec.strip_prefix(head.as_str()).and_then(|s| s.strip_suffix(t.as_str())),
                };
                let Some(mid) = hit else { continue };
                if let Some(x) = to.iter().find_map(|p| self.ts_file(&p.replace('*', mid))) {
                    return Some(x);
                }
            }
            for (_, base) in self.ts.roots.iter().filter(|r| r.0 == d) {
                if let Some(x) = self.ts_file(&join(base, spec)) {
                    return Some(x);
                }
            }
            // 번들러 설정에만 적어 두는 흔한 줄임말
            if let Some(rest) = spec.strip_prefix("@/").or_else(|| spec.strip_prefix("~/")) {
                if let Some(x) = self.ts_file(&join(&join(d, "src"), rest)).or_else(|| self.ts_file(&join(d, rest))) {
                    return Some(x);
                }
            }
        }
        let parts = if spec.starts_with('@') { 2 } else { 1 };
        let name: String = spec.split('/').take(parts).collect::<Vec<_>>().join("/");
        let (d, entry) = self.ts.packages.get(&name)?;
        let sub = spec[name.len()..].trim_start_matches('/');
        if !sub.is_empty() {
            return self.ts_file(&join(d, sub)).or_else(|| self.ts_file(&join(&join(d, "src"), sub)));
        }
        // 시작 파일은 빌드한 결과를 가리킬 때가 많아 원본 자리도 본다.
        entry
            .iter()
            .find_map(|e| self.ts_file(&normalize(&join(d, e))?))
            .or_else(|| ["src/index", "index", "src/main"].iter().find_map(|e| self.ts_file(&join(d, e))))
    }

    pub(super) fn build_ts(&mut self, manifests: &[(String, String)]) {
        if !self.files.iter().any(|f| f.kind.is_script()) {
            return;
        }
        self.ts_config(manifests);
        for f in 0..self.files.len() as u32 {
            let (mut scope, mut out, mut star) = (FxHashMap::default(), FxHashMap::default(), vec![]);
            if self.kind(f).is_script() {
                let p = &self.parsed[f as usize];
                let base = self.base[f as usize];
                for (i, s) in p.syms.iter().enumerate().filter(|(_, s)| s.parent == NONE) {
                    // 같은 이름의 타입과 값이 있으면 먼저 적은 것을 쓴다.
                    scope.entry(s.name.as_str()).or_insert(Bind::Sym(base + i as u32));
                }
                for i in &p.imports {
                    let to = i.path.first().map(|s| self.ts_module(f, s));
                    if i.kind == ImportKind::Ts {
                        let (Some(Some(g)), Some(a)) = (to, &i.alias) else { continue };
                        let b = i.item.as_ref().map_or(Bind::Mod(g), |x| Bind::From(g, x));
                        scope.entry(a.as_str()).or_insert(b);
                        continue;
                    }
                    match (to, &i.item, &i.alias) {
                        (Some(Some(g)), None, None) => star.push(g),
                        (Some(Some(g)), Some(x), Some(a)) => drop(out.insert(a.as_str(), Bind::From(g, x))),
                        (Some(Some(g)), None, Some(a)) => drop(out.insert(a.as_str(), Bind::Mod(g))),
                        // 이 파일의 이름을 내보낸다. 가져온 이름일 수도 있다.
                        (None, Some(x), Some(a)) => drop(out.insert(a.as_str(), Bind::From(f, x))),
                        _ => {}
                    }
                }
            }
            self.ts.scope.push(scope);
            self.ts.out.push(out);
            self.ts.star.push(star);
        }
    }

    fn ts_bind(&self, b: &Bind, at: u32, depth: u8) -> Option<Res> {
        match b {
            Bind::Sym(s) => Some(Res::Sym(*s)),
            Bind::Mod(g) => Some(Res::File(*g)),
            Bind::From(g, x) if *g == at => self.ts_get(at, x, depth + 1),
            Bind::From(g, x) => self.ts_item(*g, x, depth + 1),
        }
    }

    pub(super) fn ts_get(&self, f: u32, name: &str, depth: u8) -> Option<Res> {
        if depth > 12 {
            return None;
        }
        self.ts_bind(self.ts.scope[f as usize].get(name)?, f, depth)
    }

    /// f 가 name 으로 내보낸 것
    pub(super) fn ts_item(&self, f: u32, name: &str, depth: u8) -> Option<Res> {
        if depth > 12 {
            return None;
        }
        if let Some(b) = self.ts.out[f as usize].get(name) {
            return self.ts_bind(b, f, depth);
        }
        // 가져오기만 하고 내보내지 않은 이름은 밖에서 볼 수 없다.
        if let Some(Bind::Sym(s)) = self.ts.scope[f as usize].get(name) {
            return Some(Res::Sym(*s));
        }
        if let Some(r) = self.ts.star[f as usize].iter().filter(|&&g| g != f).find_map(|&g| self.ts_item(g, name, depth + 1)) {
            return Some(r);
        }
        // 이름 없이 내보낸 것을 가져왔으면 파일까지만 잇는다.
        (name == "default" && self.ts.out[f as usize].is_empty()).then_some(Res::File(f))
    }
}
