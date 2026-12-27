//! 작은 프로젝트를 만들어 분석 전체를 돌려 본다.
use crate::analyze;
use crate::model::*;
use std::path::PathBuf;

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Fixture {
    fn put(&self, path: &str, text: &str) -> PathBuf {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
    fn rm(&self, path: &str) -> PathBuf {
        let p = self.0.join(path);
        if p.is_dir() { std::fs::remove_dir_all(&p).unwrap() } else { std::fs::remove_file(&p).unwrap() }
        p
    }
}

fn run(name: &str, files: &[(&str, &str)]) -> Project {
    analyze::run(&fixture(name, files).0, &Default::default()).unwrap()
}

fn fixture(name: &str, files: &[(&str, &str)]) -> Fixture {
    let dir = std::env::temp_dir().join(format!("codemap-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fx = Fixture(dir);
    std::fs::create_dir_all(&fx.0).unwrap();
    // 알림과 같은 경로가 되도록 심볼릭 링크를 푼다.
    let fx2 = Fixture(fx.0.canonicalize().unwrap());
    std::mem::forget(fx);
    for (p, t) in files {
        fx2.put(p, t);
    }
    fx2
}

/// "a.py:foo" 또는 "a.py" 로 적은 간선이 있는지
fn edge(p: &Project, from: &str, to: &str) -> Option<Edge> {
    let name = |f: u32, s: u32| {
        let path = &p.files[f as usize].path;
        if s == NONE { path.to_string() } else { format!("{path}:{}", p.sym_label(s)) }
    };
    p.edges.iter().copied().find(|e| name(e.from, e.from_sym) == from && name(e.to, e.to_sym) == to)
}

#[track_caller]
fn has(p: &Project, from: &str, to: &str, kind: EdgeKind) {
    let e = edge(p, from, to).unwrap_or_else(|| panic!("간선 없음: {from} → {to}"));
    assert_eq!(e.kind, kind, "{from} → {to}");
}

fn issues(p: &Project, k: IssueKind) -> Vec<&Issue> {
    p.issues.iter().filter(|i| i.kind == k).collect()
}

#[test]
fn python_links() {
    let p = run(
        "py",
        &[
            ("pkg/__init__.py", "from .model import Model\n"),
            ("pkg/model.py", "from .base import Base\nLIMIT = 3\nclass Model(Base):\n    def __init__(self, other: 'Model'):\n        self.other = other\n    def go(self):\n        self.setup()\n        return LIMIT\n"),
            ("pkg/base.py", "class Base:\n    def setup(self):\n        pass\n"),
            ("main.py", "import pkg.base as b\nfrom pkg import Model\ndef main(LIMIT):\n    m = Model(None)\n    m.go()\n    x = b.Base()\n    open('assets/logo.png')\n    return LIMIT\n"),
            ("assets/logo.png", "x"),
            ("assets/unused.png", "x"),
        ],
    );
    has(&p, "pkg/model.py:Model", "pkg/base.py:Base", EdgeKind::Inherit);
    has(&p, "pkg/model.py:Model.go", "pkg/base.py:Base.setup", EdgeKind::Call);
    has(&p, "pkg/model.py:Model.go", "pkg/model.py:LIMIT", EdgeKind::Use);
    has(&p, "main.py:main", "pkg/model.py:Model", EdgeKind::Call);
    has(&p, "main.py:main", "pkg/model.py:Model.go", EdgeKind::Call);
    has(&p, "main.py:main", "pkg/base.py:Base", EdgeKind::Call);
    has(&p, "main.py:main", "assets/logo.png", EdgeKind::Resource);
    // 같은 이름의 인자는 다른 파일의 전역 변수가 아니다.
    assert!(edge(&p, "main.py:main", "pkg/model.py:LIMIT").is_none());
    let un = issues(&p, IssueKind::UnusedResource);
    assert_eq!(un.len(), 1);
    assert_eq!(&*p.files[un[0].files[0] as usize].path, "assets/unused.png");
}

#[test]
fn python_cycle_and_cut() {
    let p = run(
        "cyc",
        &[
            ("a.py", "import b\ndef fa():\n    b.fb()\n    b.fb2()\n    b.fb()\n"),
            ("b.py", "import c\ndef fb():\n    c.fc()\ndef fb2():\n    c.fc()\n"),
            ("c.py", "def fc():\n    from a import fa\n    fa()\n"),
            ("d.py", "import a\n"),
        ],
    );
    let c = issues(&p, IssueKind::FileCycle);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].files.len(), 3);
    let name = |f: u32| &*p.files[f as usize].path;
    assert_eq!(c[0].cut.iter().map(|&(a, b)| (name(a), name(b))).collect::<Vec<_>>(), [("c.py", "a.py")]);
}

#[test]
fn rust_links() {
    let p = run(
        "rs",
        &[
            ("Cargo.toml", "[package]\nname = \"my-app\"\n"),
            ("src/lib.rs", "pub mod shape;\npub mod util;\npub use shape::Circle;\n"),
            ("src/main.rs", "use my_app::{Circle, util::*};\nfn main() {\n    let c = Circle::new(1.0);\n    println!(\"{}\", helper(c.area()));\n}\n"),
            ("src/shape/mod.rs", "mod round;\npub use self::round::Circle;\npub trait Shape { fn area(&self) -> f64; }\n"),
            ("src/shape/round.rs", "use super::Shape;\nuse crate::util;\npub struct Circle { r: f64 }\nimpl Circle { pub fn new(r: f64) -> Self { Self { r } } }\nimpl Shape for Circle { fn area(&self) -> f64 { util::helper(self.r) } }\n"),
            ("src/util.rs", "pub fn helper(x: f64) -> f64 { x }\nstatic ICON: &[u8] = include_bytes!(\"../icon.png\");\n"),
            ("icon.png", "x"),
        ],
    );
    has(&p, "src/lib.rs", "src/util.rs", EdgeKind::Mod);
    has(&p, "src/main.rs:main", "src/shape/round.rs:Circle.new", EdgeKind::Call);
    has(&p, "src/main.rs:main", "src/shape/round.rs:Circle.area", EdgeKind::Call);
    has(&p, "src/main.rs:main", "src/util.rs:helper", EdgeKind::Call);
    has(&p, "src/shape/round.rs:Circle", "src/shape/mod.rs:Shape", EdgeKind::Inherit);
    has(&p, "src/shape/round.rs:Circle.area", "src/util.rs:helper", EdgeKind::Call);
    has(&p, "src/util.rs:ICON", "icon.png", EdgeKind::Resource);
}

#[test]
fn typescript_links() {
    let p = run(
        "ts",
        &[
            ("tsconfig.json", "{ // 주석\n \"compilerOptions\": { \"baseUrl\": \".\", \"paths\": { \"@/*\": [\"src/*\"], } } }"),
            ("package.json", "{\"name\": \"root\"}"),
            ("packages/kit/package.json", "{\"name\": \"@me/kit\", \"main\": \"dist/index.js\"}"),
            ("packages/kit/src/index.ts", "export const clamp = (x: number) => Math.min(x, 1);\n"),
            ("src/base.ts", "export abstract class Base {\n  protected log(s: string) { return s; }\n  abstract run(): void;\n}\n"),
            ("src/svc/store.ts", "import { Base } from '../base.js';\nexport interface Item { id: string }\nexport class Store extends Base {\n  items = new Map<string, Item>();\n  run() { this.log('x'); }\n  find(id: string): Item | undefined { return this.items.get(id); }\n}\nexport default function make() { return new Store(); }\n"),
            ("src/svc/index.ts", "export * from './store';\nexport { default as make } from './store';\n"),
            ("src/api.ts", "import { Store, make } from '@/svc';\nimport * as ns from './svc/store';\nimport { clamp } from '@me/kit';\nexport class Api {\n  constructor(private store: Store) {}\n  async load(id: string) { clamp(1); return this.store.find(id); }\n}\nexport const go = () => { const s: Store = make(); s.run(); const t = new ns.Store(); t.find('a'); };\nexport const tools = { ping() { return go(); } };\n"),
            ("src/App.tsx", "import { tools } from './api';\nimport Card from './Card';\nimport './app.css';\nimport logo from './logo.svg';\nexport default function App() { return <div onClick={() => tools.ping()}><Card src={logo} /></div>; }\n"),
            ("src/Card.jsx", "const Card = ({ src }) => <img src={src} />;\nexport default Card;\n"),
            ("src/app.css", "a{}"),
            ("src/logo.svg", "<svg/>"),
            ("lib/old.js", "class Old { go() { this.n = 1; } }\nfunction help() {}\nmodule.exports = { Old, help };\n"),
            ("lib/one.js", "const { help } = require('./old');\nconst all = require('./old');\nfunction use() { help(); const o = new all.Old(); }\nmodule.exports = use;\n"),
            ("lib/two.js", "const use = require('./one');\nfunction main() { use(); }\n"),
        ],
    );
    has(&p, "src/svc/store.ts:Store", "src/base.ts:Base", EdgeKind::Inherit);
    has(&p, "src/svc/store.ts:Store.run", "src/base.ts:Base.log", EdgeKind::Call);
    has(&p, "src/api.ts:Api.load", "src/svc/store.ts:Store.find", EdgeKind::Call);
    has(&p, "src/api.ts:Api.load", "packages/kit/src/index.ts:clamp", EdgeKind::Call);
    has(&p, "src/api.ts:go", "src/svc/store.ts:make", EdgeKind::Call);
    has(&p, "src/api.ts:go", "src/svc/store.ts:Store.run", EdgeKind::Call);
    has(&p, "src/api.ts:go", "src/svc/store.ts:Store", EdgeKind::Call);
    has(&p, "src/api.ts", "src/svc/index.ts", EdgeKind::Import);
    has(&p, "src/App.tsx:App", "src/api.ts:tools.ping", EdgeKind::Call);
    has(&p, "src/App.tsx:App", "src/Card.jsx:Card", EdgeKind::Call);
    has(&p, "src/App.tsx", "src/app.css", EdgeKind::Resource);
    has(&p, "src/App.tsx", "src/logo.svg", EdgeKind::Resource);
    has(&p, "lib/one.js:use", "lib/old.js:help", EdgeKind::Call);
    has(&p, "lib/one.js:use", "lib/old.js:Old", EdgeKind::Call);
    has(&p, "lib/two.js:main", "lib/one.js:use", EdgeKind::Call);
    assert!(p.symbols.iter().any(|s| &*s.name == "store" && s.kind == SymKind::Field));
}

#[test]
fn java_and_kotlin_links() {
    let p = run(
        "jvm",
        &[
            ("app/src/main/java/com/a/model/Item.java", "package com.a.model;\npublic class Item {\n  public static int made;\n  private String id;\n  public String id() { return id; }\n  public enum Kind { A, B }\n}\n"),
            ("app/src/main/java/com/a/Repo.java", "package com.a;\nimport com.a.model.*;\npublic interface Repo {\n  Item find(String id);\n}\n"),
            ("app/src/main/java/com/a/Base.java", "package com.a;\nabstract class Base {\n  protected void log(String s) { }\n}\n"),
            ("app/src/main/java/com/a/Service.java", "package com.a;\nimport com.a.model.Item;\nimport com.a.model.Item.Kind;\nimport static com.a.util.Texts.trim;\npublic class Service extends Base implements Repo {\n  private final Repo repo;\n  public Service(Repo repo) { this.repo = repo; }\n  @Override public Item find(String id) {\n    log(id);\n    Item it = repo.find(trim(id));\n    Item.made++;\n    it.id();\n    Kind k = Kind.A;\n    return new Item();\n  }\n}\n"),
            ("app/src/main/java/com/a/util/Texts.java", "package com.a.util;\npublic final class Texts {\n  public static String trim(String s) { return s.trim(); }\n}\n"),
            ("app/src/main/kotlin/com/a/ui/Screen.kt", "package com.a.ui\n\nimport com.a.Service\nimport com.a.model.Item\nimport com.a.util.shout\n\nclass Screen(private val service: Service) : View() {\n    companion object {\n        fun open(): Screen = Screen(make())\n    }\n\n    fun show(id: String) {\n        val item: Item = service.find(id)\n        item.id().shout()\n        helper(item)\n    }\n\n    private fun helper(item: Item) {\n        item.id()\n    }\n}\n"),
            ("app/src/main/kotlin/com/a/ui/Make.kt", "package com.a.ui\n\nimport com.a.Service\n\nfun make(): Service = Service(null)\n\nfun start() {\n    Screen.open().show(\"a\")\n}\n"),
            ("app/src/main/kotlin/com/a/util/Ext.kt", "package com.a.util\n\nfun String.shout(): String = uppercase()\n"),
        ],
    );
    let j = |s: &str| format!("app/src/main/java/com/a/{s}");
    let k = |s: &str| format!("app/src/main/kotlin/com/a/{s}");
    has(&p, &j("Service.java:Service"), &j("Base.java:Base"), EdgeKind::Inherit);
    has(&p, &j("Service.java:Service"), &j("Repo.java:Repo"), EdgeKind::Inherit);
    has(&p, &j("Service.java:Service.find"), &j("Base.java:Base.log"), EdgeKind::Call);
    has(&p, &j("Service.java:Service.find"), &j("Repo.java:Repo.find"), EdgeKind::Call);
    has(&p, &j("Service.java:Service.find"), &j("util/Texts.java:Texts.trim"), EdgeKind::Call);
    has(&p, &j("Service.java:Service.find"), &j("model/Item.java:Item.id"), EdgeKind::Call);
    has(&p, &j("Service.java:Service.find"), &j("model/Item.java:Item.made"), EdgeKind::Use);
    has(&p, &j("Service.java:Service.find"), &j("model/Item.java:Item.Kind"), EdgeKind::Use);
    has(&p, &j("Repo.java:Repo.find"), &j("model/Item.java:Item"), EdgeKind::Use);
    has(&p, &j("Service.java"), &j("model/Item.java"), EdgeKind::Import);
    has(&p, &k("ui/Screen.kt:Screen.show"), &j("Service.java:Service.find"), EdgeKind::Call);
    has(&p, &k("ui/Screen.kt:Screen.show"), &j("model/Item.java:Item.id"), EdgeKind::Call);
    has(&p, &k("ui/Screen.kt:Screen.show"), &k("util/Ext.kt:shout"), EdgeKind::Call);
    has(&p, &k("ui/Screen.kt:Screen.open"), &k("ui/Make.kt:make"), EdgeKind::Call);
    has(&p, &k("ui/Make.kt:start"), &k("ui/Screen.kt:Screen.open"), EdgeKind::Call);
    has(&p, &k("ui/Screen.kt:Screen.show"), &k("ui/Screen.kt:Screen.helper"), EdgeKind::Call);
}

/// 문법은 `!a.b()` 를 `(!a).b()` 로 읽는다. 부호가 붙어도 같은 곳을 가리켜야 한다.
#[test]
fn kotlin_negated_call_links() {
    let p = run(
        "kt_not",
        &[
            ("a/Box.kt", "package a\nclass Box {\n  fun full(): Boolean = true\n}\n"),
            ("a/User.kt", "package a\nclass User(private val box: Box) {\n  fun room(): Boolean = !box.full()\n}\n"),
        ],
    );
    has(&p, "a/User.kt:User.room", "a/Box.kt:Box.full", EdgeKind::Call);
    assert!(p.edges.iter().all(|e| !e.inferred), "추정으로 이어짐");
}

#[test]
fn c_calls_reach_definitions() {
    let p = run(
        "c",
        &[
            ("inc/foo.h", "#ifndef FOO_H\n#define FOO_H\n#define TWICE(x) (foo(x) * 2)\ntypedef struct node { int v; struct node *next; } node_t;\nenum mode { FAST, SLOW };\nint foo(int x);\nstatic inline int bar(int x) { return foo(x); }\n#endif\n"),
            ("src/foo.c", "#include \"foo.h\"\nstatic int hidden(int x) { return x; }\nint foo(int x) { return hidden(x) + FAST; }\n"),
            ("src/main.c", "#include \"foo.h\"\n#include <stdio.h>\nint main(void) { node_t n; n.v = foo(1); return TWICE(n.v); }\n"),
        ],
    );
    has(&p, "src/main.c", "inc/foo.h", EdgeKind::Import);
    has(&p, "src/main.c:main", "src/foo.c:foo", EdgeKind::Call);
    has(&p, "src/main.c:main", "inc/foo.h:node.v", EdgeKind::Use);
    has(&p, "src/foo.c:foo", "src/foo.c:hidden", EdgeKind::Call);
    has(&p, "src/foo.c:foo", "inc/foo.h:mode", EdgeKind::Use);
    // 헤더의 인라인 함수가 foo.h → foo.c → foo.h 순환으로 보이면 안 된다.
    assert!(issues(&p, IssueKind::FileCycle).is_empty());
}

#[test]
fn cpp_methods_and_bases() {
    let p = run(
        "cpp",
        &[
            ("base.hpp", "class Base { public: virtual ~Base(); virtual void draw() = 0; void tick(); };\n"),
            ("game.hpp", "#include \"base.hpp\"\nnamespace g {\nclass Game : public Base {\npublic:\n  Game(int n);\n  void draw() override;\n  void run();\nprivate:\n  int count_;\n  Base* other_;\n};\n}\n"),
            ("game.cpp", "#include \"game.hpp\"\nnamespace g {\nGame::Game(int n) : count_(n) {}\nvoid Game::draw() { count_++; }\nvoid Game::run() { draw(); tick(); other_->tick(); }\n}\n"),
            ("main.cpp", "#include \"game.hpp\"\nint main() { g::Game game(3); game.run(); auto p = new g::Game(1); p->run(); }\n"),
        ],
    );
    has(&p, "game.hpp:Game", "base.hpp:Base", EdgeKind::Inherit);
    has(&p, "main.cpp:main", "game.cpp:run", EdgeKind::Call);
    has(&p, "game.cpp:run", "game.cpp:draw", EdgeKind::Call);
    has(&p, "game.cpp:run", "base.hpp:Base.tick", EdgeKind::Call);
    has(&p, "game.cpp:draw", "game.hpp:Game.count_", EdgeKind::Use);
    assert!(issues(&p, IssueKind::FileCycle).is_empty());
}

#[test]
fn abstraction_hints() {
    let body = |a: &str, b: &str| {
        format!("    total = 0\n    for {a} in {b}:\n        if {a} > 3 and {a} < 90:\n            total += {a} * 2\n        elif {a} == 1:\n            total -= {a}\n        else:\n            total = max(total, {a})\n    while total > 100:\n        total = total // 2\n    return total + len({b})\n")
    };
    let src = format!(
        "def one(xs, width, height, scale, color):\n{}\ndef two(items, width, height, scale, color):\n{}\ndef three(width, height, scale, color):\n    return width\ndef wrap(a, b):\n    return three(a, b)\n\
         class A:\n    def fetch(self): pass\n    def parse(self): pass\n    def store(self): pass\n\
         class B:\n    def fetch(self): pass\n    def parse(self): pass\n    def store(self): pass\n",
        body("x", "xs"),
        body("item", "items")
    );
    let p = run("abs", &[("m.py", &src)]);
    let names = |i: &Issue| i.syms.iter().map(|&s| p.sym_label(s)).collect::<Vec<_>>();
    assert_eq!(names(issues(&p, IssueKind::CloneFn)[0]), ["one", "two"]);
    assert_eq!(names(issues(&p, IssueKind::ParamClump)[0]), ["one", "two", "three"]);
    assert_eq!(names(issues(&p, IssueKind::SimilarClass)[0]), ["A", "B"]);
    assert_eq!(names(issues(&p, IssueKind::Passthrough)[0]), ["wrap"]);
}

#[test]
fn many_loose_resources_become_one_node() {
    let files: Vec<(String, &str)> = (0..30).map(|i| (format!("img/{i}.png"), "x")).collect();
    let mut f: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    f.push(("a.py", "P = 'img/3.png'\n"));
    let p = run("bundle", &f);
    assert_eq!(p.files.len(), 3);
    assert_eq!(p.files.iter().map(|f| f.bundle).max(), Some(29));
    has(&p, "a.py:P", "img/3.png", EdgeKind::Resource);
}

#[test]
fn odd_input_does_not_panic() {
    let deep = format!("x = {}1{}\n", "(".repeat(5000), ")".repeat(5000));
    let p = run(
        "odd",
        &[
            ("empty.py", ""),
            ("broken.py", "def (:\n  class\n"),
            ("deep.py", &deep),
            ("broken.cpp", "class { void ::~(; } template<"),
            ("broken.rs", "impl { fn mod ::"),
            ("한글 이름.py", "값 = 1\ndef 함수():\n    return 값\n"),
        ],
    );
    assert_eq!(p.stats.code_files, 6);
    has(&p, "한글 이름.py:함수", "한글 이름.py:값", EdgeKind::Use);
}

/// 두 분석 결과가 같은지 견줄 수 있게 전부 글로 적는다.
fn dump(p: &Project) -> String {
    use std::fmt::Write;
    let mut o = format!("{:?} {} {}\n", p.shape, p.stats.scanned, p.stats.code_files);
    for f in &p.files {
        writeln!(o, "{} {:?} {} {} {} {} {} {}", f.path, f.kind, f.loc, f.fan_in, f.fan_out, f.cycle, f.impact, f.test).unwrap();
        for s in f.syms() {
            let y = &p.symbols[s];
            writeln!(o, "  {} {:?} {} {} {} {}", p.sym_label(s as u32), y.kind, y.line, y.fan_in, y.flags, y.hash).unwrap();
        }
    }
    let mut e: Vec<String> = p.edges.iter().map(|e| format!("{:?} {} {} {} {} {} {} {} {}", e.kind, e.from, e.from_sym, e.to, e.to_sym, e.line, e.count, e.inferred, e.loops)).collect();
    e.sort();
    o += &e.join("\n");
    for i in &p.issues {
        write!(o, "\n{:?} {:?} {} {} {} {:?} {:?} {:?}", i.kind, i.sev, i.score, i.title, i.detail, i.files, i.syms, i.cut).unwrap();
    }
    o
}

#[track_caller]
fn same(fx: &Fixture, got: &Project) {
    let full = analyze::run(&fx.0, &Default::default()).unwrap();
    let (a, b) = (dump(got), dump(&full));
    if a != b {
        let names = |p: &Project| p.files.iter().map(|f| f.path.to_string()).collect::<std::collections::BTreeSet<_>>();
        let (x, y) = (names(got), names(&full));
        assert!(x == y, "없어야 할 파일 {:?}, 빠진 파일 {:?}", x.difference(&y), y.difference(&x));
        let d = a.lines().zip(b.lines()).find(|(x, y)| x != y);
        panic!("부분 분석이 전체 분석과 다름: {d:?}");
    }
}

#[test]
fn incremental_equals_full() {
    let fx = fixture(
        "inc",
        &[
            ("a.py", "from b import g\ndef f():\n    return g()\n"),
            ("b.py", "def g():\n    return 1\n"),
            ("lib/c.h", "int c(int x);\n"),
            ("lib/c.c", "#include \"c.h\"\nint c(int x) { return x; }\n"),
            ("README.md", "![그림](img/logo.png)\n"),
            ("img/logo.png", "x"),
            (".gitignore", "out/\n"),
        ],
    );
    let (mut e, first) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
    same(&fx, &first);
    // 고치기: 순환이 생긴다
    let p = fx.put("b.py", "from a import f\ndef g():\n    return f()\n");
    let u = e.update(&[p.clone()], false).unwrap();
    assert_eq!(issues(&u, IssueKind::FileCycle).len(), 1);
    same(&fx, &u);
    // 내용이 그대로인 저장
    fx.put("b.py", "from a import f\ndef g():\n    return f()\n");
    assert!(e.update(&[p], false).is_none());
    // 새 폴더의 새 파일. 폴더 알림만 온다.
    fx.put("pkg/deep/n.py", "import b\nb.g()\n");
    same(&fx, &e.update(&[fx.0.join("pkg")], false).unwrap());
    // 무시하는 폴더
    let p = fx.put("out/gen.py", "x = 1\n");
    assert!(e.update(&[fx.0.join("out"), p.clone()], false).is_none());
    // C++ 파일이 생기면 헤더의 언어가 바뀐다
    let p2 = fx.put("lib/d.cpp", "#include \"c.h\"\nint d() { return c(2); }\n");
    let u = e.update(&[p2], false).unwrap();
    assert!(u.files.iter().any(|f| &*f.path == "lib/c.h" && f.kind == FileKind::Cpp));
    same(&fx, &u);
    // 이름 바꾸기와 지우기
    std::fs::rename(fx.0.join("a.py"), fx.0.join("a2.py")).unwrap();
    same(&fx, &e.update(&[fx.0.join("a.py"), fx.0.join("a2.py")], false).unwrap());
    let gone = [fx.rm("lib"), fx.rm("README.md")];
    same(&fx, &e.update(&gone, false).unwrap());
    // 무시 규칙이 바뀌면 전체를 다시 훑는다
    let p = fx.put(".gitignore", "img/\n");
    let u = e.update(&[p], false).unwrap();
    assert!(u.files.iter().any(|f| &*f.path == "out/gen.py"));
    same(&fx, &u);
}

#[test]
fn incremental_follows_new_imports() {
    let fx = fixture(
        "inc_ts",
        &[
            ("package.json", "{\"name\": \"root\"}"),
            ("src/a.ts", "import { g } from '@lib/b';\nexport function f() { return g(); }\n"),
            ("src/lib/b.ts", "export function g() { return 1; }\n"),
            ("jvm/A.java", "package p;\nclass A { int go() { return new B().one(); } }\n"),
        ],
    );
    let (mut e, first) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
    assert!(edge(&first, "src/a.ts:f", "src/lib/b.ts:g").is_none());
    // 별명은 tsconfig 가 생겨야 이어진다. 고치지 않은 파일의 간선이 바뀐다.
    let p = fx.put("tsconfig.json", "{\"compilerOptions\": {\"paths\": {\"@lib/*\": [\"./src/lib/*\"]}}}");
    let u = e.update(&[p], false).unwrap();
    assert!(edge(&u, "src/a.ts:f", "src/lib/b.ts:g").is_some());
    same(&fx, &u);
    // 나중에 생긴 코틀린 클래스를 자바가 부른다.
    let p = fx.put("jvm/B.kt", "package p\n\nclass B {\n    fun one(): Int = 1\n}\n");
    let u = e.update(&[p], false).unwrap();
    assert!(edge(&u, "jvm/A.java:A.go", "jvm/B.kt:B.one").is_some());
    same(&fx, &u);
}

#[test]
fn watcher_reports_saves() {
    use crate::live::{Live, Msg};
    use std::time::Duration;
    let fx = fixture("watch", &[("a.py", "def f():\n    pass\n"), ("b.py", "x = 1\n")]);
    let l = Live::start(fx.0.clone(), true, || {});
    let wait = Duration::from_secs(20);
    assert!(matches!(l.rx.recv_timeout(wait), Ok(Msg::Opened(Ok(_)))));
    fx.put("b.py", "from a import f\nf()\n");
    // 픽스처를 만들 때의 알림이 늦게 올 수도 있어, 원하는 결과가 나올 때까지 본다.
    loop {
        let Ok(Msg::Updated(p)) = l.rx.recv_timeout(wait) else { panic!("알림이 오지 않음") };
        if edge(&p, "b.py", "a.py:f").is_some() {
            break;
        }
    }
    // 폴더에는 우리가 만든 것만 있어야 한다.
    let mut left: Vec<_> = std::fs::read_dir(&fx.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    left.sort();
    assert_eq!(left, ["a.py", "b.py"]);
}

fn sev(p: &Project, k: IssueKind, g: Goal) -> Vec<u8> {
    issues(p, k).iter().map(|i| i.sev[g as usize]).collect()
}

#[test]
fn untrusted_input_reaches_sink() {
    let p = run(
        "sink",
        &[
            ("net.py", "import pickle\ndef read(sock):\n    return sock.recv(100)\ndef serve(sock):\n    handle(read(sock))\ndef handle(b):\n    return pickle.loads(b)\ndef local():\n    return pickle.loads(open('x', 'rb').read())\n"),
            ("db.py", "from flask import Flask, request\napp = Flask(__name__)\n@app.route('/')\ndef page():\n    return find(request.args['q'])\ndef find(q):\n    con.execute(f'SELECT * FROM t WHERE n = {q}')\ndef fine(q):\n    con.execute('SELECT * FROM t WHERE n = ?', (q,))\n"),
        ],
    );
    let t: Vec<&str> = issues(&p, IssueKind::InputToDanger).iter().map(|i| i.title.as_str()).collect();
    assert_eq!(t.len(), 2, "{t:?}");
    assert!(t.iter().any(|t| t.contains("역직렬화: handle")) && t.iter().any(|t| t.contains("SQL: find")), "{t:?}");
    assert_eq!(sev(&p, IssueKind::InputToDanger, Goal::Safe), [3, 3]);
    assert_eq!(sev(&p, IssueKind::InputToDanger, Goal::Fast), [0, 0]);
}

#[test]
fn cost_inside_callers_loop() {
    let p = run(
        "hot",
        &[
            ("train.py", "import torch\ndef step(m, x):\n    loss = m(x)\n    return loss.item()\ndef main(m, data):\n    for e in range(100):\n        for x in data:\n            step(m, x)\ndef once(m, x):\n    return m(x).item()\n"),
            ("mat.cpp", "void mul(float a[512][512], int n) {\n  for (int i = 0; i < n; i++)\n    for (int j = 0; j < n; j++)\n      a[j][i] = 0;\n}\nvoid ok(float a[512][512], int n) {\n  for (int i = 0; i < n; i++)\n    for (int j = 0; j < n; j++)\n      a[i][j] = 0;\n}\n"),
        ],
    );
    let v = issues(&p, IssueKind::HotCost);
    assert_eq!(v.len(), 1, "{:?}", v.iter().map(|i| &i.title).collect::<Vec<_>>());
    assert!(v[0].title.starts_with("step") && v[0].detail.contains("main → step"), "{} {}", v[0].title, v[0].detail);
    assert_eq!(v[0].sev[Goal::Maintain as usize], 0);
    let v = issues(&p, IssueKind::MemoryOrder);
    assert_eq!(v.len(), 1);
    assert!(v[0].title.starts_with("mul"));
}

#[test]
fn shared_state_across_threads() {
    let p = run(
        "race",
        &[(
            "w.cpp",
            "#include <thread>\n#include <atomic>\n#include <mutex>\nint hits = 0;\nstd::atomic<int> safe{0};\nint guarded = 0;\nstd::mutex m;\nvoid worker() { hits++; safe++; std::lock_guard<std::mutex> g(m); }\nvoid locked() { std::lock_guard<std::mutex> g(m); guarded++; }\nvoid read_all() { std::lock_guard<std::mutex> g(m); guarded = 0; }\nvoid reset() { hits = 0; safe = 0; }\nint main() { std::thread t(worker); std::thread u(locked); reset(); read_all(); t.join(); u.join(); }\n",
        )],
    );
    let v = issues(&p, IssueKind::ThreadShared);
    assert_eq!(v.iter().map(|i| i.title.split(' ').next().unwrap()).collect::<Vec<_>>(), ["hits"]);
    // 유지관리 목표에서는 참고로만 보인다.
    assert_eq!(v[0].sev, [3, 3, 1]);
}

#[test]
fn unsafe_invariant_with_public_field() {
    let p = run(
        "unsafe",
        &[("lib.rs", "pub struct Buf { ptr: *mut u8, pub len: usize }\nimpl Buf { pub fn last(&self) -> u8 { unsafe { *self.ptr.add(self.len - 1) } } }\npub struct Ok { ptr: *mut u8, len: usize }\nimpl Ok { pub fn last(&self) -> u8 { unsafe { *self.ptr.add(self.len - 1) } } }\npub struct F { pub x: f32 }\nimpl F { pub fn bits(&self) -> u32 { unsafe { *(&self.x as *const f32 as *const u32) } } }\n")],
    );
    let v = issues(&p, IssueKind::UnsafeLeak);
    assert_eq!(v.len(), 1);
    assert!(v[0].title.starts_with("Buf"));
}

#[test]
fn hierarchy_and_core_untested() {
    let mut f = vec![
        ("base.py".to_string(), "class Shape:\n    def make(self):\n        from circle import Circle\n        return Circle()\n".to_string()),
        ("circle.py".into(), "from base import Shape\nclass Circle(Shape):\n    pass\n".into()),
        ("core.py".into(), "def util(x):\n    return x\n".into()),
        ("tests/test_a.py".into(), "from circle import Circle\ndef test_a():\n    Circle()\n".into()),
    ];
    for i in 0..12 {
        f.push((format!("u{i}.py"), format!("from core import util\ndef go{i}():\n    return util({i})\n")));
    }
    let v: Vec<(&str, &str)> = f.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let p = run("hier", &v);
    assert_eq!(issues(&p, IssueKind::Inheritance).len(), 1);
    let v = issues(&p, IssueKind::Untested);
    assert_eq!(v.len(), 1);
    assert!(v[0].title.starts_with("core.py"));
    assert_eq!(p.files.iter().find(|f| &*f.path == "core.py").unwrap().impact, 12);
    assert_eq!(p.shape.core, 2);
}

#[test]
fn every_rule_is_explained() {
    for k in IssueKind::ALL {
        let r = k.rule();
        assert!(!r.why.is_empty() && !r.fix.is_empty() && !r.when.is_empty() && !r.sources.is_empty(), "{k:?}");
        assert!(r.sources.iter().all(|s| s.1.is_empty() || s.1.starts_with("https://")), "{k:?}");
        assert!(Goal::ALL.iter().any(|g| k.shown(*g)), "{k:?}");
    }
}

#[test]
fn changes_since_baseline() {
    use crate::changes::Snapshot;
    let fx = fixture(
        "diff",
        &[
            ("a.py", "from b import g\ndef f():\n    return g()\ndef keep():\n    return 1\n"),
            ("b.py", "def g():\n    return 1\n"),
            ("x.py", "from y import q\ndef p():\n    return q()\n"),
            ("y.py", "from x import p\ndef q():\n    return p()\n"),
        ],
    );
    let (mut e, p) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
    let base = Snapshot::new(&p);
    assert!(base.diff(&p).is_empty());
    let paths = [
        fx.put("b.py", "from a import f\ndef g():\n    return f()\n"),
        fx.put("y.py", "def q():\n    return 2\n"),
        fx.put("n.py", "def fresh():\n    pass\n"),
    ];
    let p = e.update(&paths, false).unwrap();
    let c = base.diff(&p);
    let name = |v: &[u32]| v.iter().map(|&f| p.files[f as usize].path.to_string()).collect::<Vec<_>>();
    assert_eq!(name(&c.modified), ["b.py", "y.py"]);
    assert_eq!(name(&c.added), ["n.py"]);
    let mut s: Vec<String> = c.syms.iter().map(|&s| p.sym_label(s)).collect();
    s.sort();
    assert_eq!(s, ["fresh", "g", "q"]);
    assert!(c.fresh.iter().any(|&i| p.issues[i].kind == IssueKind::FileCycle));
    assert!(c.solved.iter().any(|s| s.0 == IssueKind::FileCycle));
}

#[test]
fn layout_keeps_places() {
    use crate::layout::{self, Mode};
    use eframe::egui::Rect;
    let mut f: Vec<(String, String)> = (0..20).map(|i| (format!("d{}/m{i}.py", i % 4), "def a():\n    pass\n".repeat(1 + i % 5))).collect();
    f.push(("d1/sub/k.py".into(), "x = 1\n".into()));
    let v: Vec<(&str, &str)> = f.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let fx = fixture("place", &v);
    let (mut e, p) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
    let l = layout::build(&p, &|_| true, Mode::Folder);
    let paths = [
        fx.put("d1/m5.py", &(0..28).map(|i| format!("def n{i}():\n    pass\n")).collect::<String>()),
        fx.put("d2/new.py", "def z():\n    pass\n"),
        fx.put("fresh/one.py", "def z():\n    pass\n"),
        fx.rm("d3/m3.py"),
    ];
    let q = e.update(&paths, false).unwrap();
    let old = |path: &str| p.files.iter().position(|f| &*f.path == path).map(|i| l.nodes[i]);
    let before: Vec<Rect> = q.files.iter().map(|f| old(&f.path).unwrap_or(Rect::NOTHING)).collect();
    let m = layout::update(&q, &|_| true, &before).unwrap();
    let mut stay = 0;
    for (i, a) in m.nodes.iter().enumerate() {
        assert!(a.is_positive(), "{}", q.files[i].path);
        stay += (before[i].min == a.min) as usize;
        for (j, b) in m.nodes.iter().enumerate().skip(i + 1) {
            let o = a.intersect(*b);
            assert!(o.width() <= 0.5 || o.height() <= 0.5, "{} {} 겹침", q.files[i].path, q.files[j].path);
        }
    }
    assert!(stay >= 12, "제자리에 남은 노드 {stay}개");
    // 이웃한 폴더 상자도 겹치지 않는다.
    for (i, a) in m.dirs.iter().enumerate() {
        for b in &m.dirs[i + 1..] {
            if q.dirs[a.0 as usize].parent == q.dirs[b.0 as usize].parent {
                let o = a.1.intersect(b.1);
                assert!(o.width() <= 0.5 || o.height() <= 0.5, "{} {} 겹침", q.dirs[a.0 as usize].path, q.dirs[b.0 as usize].path);
            }
        }
    }
}

/// 실제 프로젝트의 사본을 마구 고치면서 부분 분석이 전체 분석과 같은지 본다.
/// CODEMAP_COPY=<사본 폴더> cargo test --release churn -- --ignored
#[test]
#[ignore]
fn churn_on_a_copy() {
    use crate::layout::{self, Mode};
    use eframe::egui::Rect;
    let Some(root) = std::env::var_os("CODEMAP_COPY") else { return };
    // 실수로 원본을 고치지 않도록 사본이라는 표시가 있어야 돈다.
    let root = PathBuf::from(root).canonicalize().unwrap();
    assert!(root.join("CODEMAP_COPY").exists(), "사본에 CODEMAP_COPY 파일을 만들어 주세요");
    let (mut e, mut p) = analyze::Engine::open(&root, &Default::default()).unwrap();
    let mut l = layout::build(&p, &|_| true, Mode::Folder);
    let mut seed = 12345u64;
    let mut rnd = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for round in 0..12 {
        let code: Vec<String> = p.files.iter().filter(|f| f.kind.is_code() && f.bundle == 0).map(|f| f.path.to_string()).collect();
        let mut paths = vec![];
        for _ in 0..1 + rnd(4) {
            let a = root.join(&code[rnd(code.len())]);
            let b = root.join(&code[rnd(code.len())]);
            if !a.exists() || !b.exists() {
                continue;
            }
            match rnd(5) {
                0 => std::fs::remove_file(&a).unwrap(),
                1 => {
                    let to = a.with_file_name(format!("moved_{round}_{}", a.file_name().unwrap().to_string_lossy()));
                    std::fs::rename(&a, &to).unwrap();
                    paths.push(to);
                }
                2 => {
                    let t = std::fs::read(&a).unwrap();
                    std::fs::write(&a, &t[..t.len() / 2]).unwrap();
                }
                3 => {
                    let t = [std::fs::read(&a).unwrap(), b"\n".to_vec(), std::fs::read(&b).unwrap()].concat();
                    std::fs::write(&a, t).unwrap();
                }
                _ => {
                    std::fs::copy(&b, &a).unwrap();
                }
            }
            paths.push(a);
        }
        let t = std::time::Instant::now();
        let Some(q) = e.update(&paths, false) else { continue };
        let took = t.elapsed();
        let full = analyze::run(&root, &Default::default()).unwrap();
        assert!(dump(&q) == dump(&full), "{round}번째에서 다름: {paths:?}");
        let at: std::collections::HashMap<&str, Rect> = p.files.iter().zip(&l.nodes).map(|(f, r)| (&*f.path, *r)).collect();
        let before: Vec<Rect> = q.files.iter().map(|f| at.get(&*f.path).copied().unwrap_or(Rect::NOTHING)).collect();
        let t = std::time::Instant::now();
        let m = layout::update(&q, &|_| true, &before).unwrap();
        let place = t.elapsed();
        let stay = m.nodes.iter().zip(&before).filter(|(a, b)| a.min == b.min).count();
        let mut by: Vec<usize> = (0..m.nodes.len()).collect();
        by.sort_by(|&a, &b| m.nodes[a].min.x.total_cmp(&m.nodes[b].min.x));
        for (k, &i) in by.iter().enumerate() {
            for &j in by[k + 1..].iter().take_while(|&&j| m.nodes[j].min.x < m.nodes[i].max.x) {
                let o = m.nodes[i].intersect(m.nodes[j]);
                assert!(o.width() <= 0.5 || o.height() <= 0.5, "{} {} 겹침", q.files[i].path, q.files[j].path);
            }
        }
        println!("{round}: 경로 {} 갱신 {took:?} 배치 {place:?} 제자리 {stay}/{}", paths.len(), m.nodes.len());
        (p, l) = (q, m);
    }
}

/// 경고마다 오른쪽 화면에 문제가 되는 줄이 실제로 나오는지
#[test]
fn issues_point_at_their_lines() {
    use crate::code::{What, plan};
    use crate::settings::CodeMode;
    let pad = "    x = 1\n".repeat(80);
    let fx = fixture(
        "issue-lines",
        &[
            ("srv.py", &format!("import pickle\nimport socket\ndef serve(s):\n{pad}    d = s.recv(10)\n    return pickle.loads(d)\ndef main():\n    s = socket.socket()\n    serve(s)\n")),
            ("a.py", "import b\ndef fa():\n    return b.fb()\n"),
            ("b.py", "import a\ndef fb():\n    return a.fa()\n"),
            ("m.rs", "pub struct A { b: Vec<B> }\npub struct B { n: i32 }\nimpl B {\n    fn up(&self, a: &A) -> usize {\n        a.b.len()\n    }\n}\n"),
        ],
    );
    let p = analyze::run(&fx.0, &Default::default()).unwrap();
    let marked = |k: IssueKind, off: &str| -> Vec<String> {
        let i = p.issues.iter().position(|i| i.kind == k).unwrap_or_else(|| panic!("{k:?} 없음"));
        let (w, _) = plan(&p, What::Issue(i), CodeMode::Part, &|f| &*p.files[f as usize].path == off);
        w.iter()
            .flat_map(|w| {
                let t = std::fs::read_to_string(p.abs(w.file)).unwrap();
                assert!(w.marks.iter().all(|m| w.ranges.iter().any(|r| (r.0..=r.1).contains(m))));
                // 긴 함수는 둘레만 보인다.
                assert!(w.ranges.iter().map(|r| r.1 - r.0 + 1).sum::<u32>() < 30);
                w.marks.iter().map(|&m| t.lines().nth(m as usize - 1).unwrap().trim().to_string()).collect::<Vec<_>>()
            })
            .collect()
    };
    let v = marked(IssueKind::InputToDanger, "");
    assert!(v.contains(&"d = s.recv(10)".to_string()) && v.contains(&"return pickle.loads(d)".to_string()), "{v:?}");
    let v = marked(IssueKind::TypeCycle, "");
    assert!(v.contains(&"pub struct A { b: Vec<B> }".to_string()) && v.iter().any(|l| l.contains("a: &A")), "{v:?}");
    let v = marked(IssueKind::FileCycle, "");
    assert!(v.contains(&"import a".to_string()) && v.contains(&"return b.fb()".to_string()), "{v:?}");
    let v = marked(IssueKind::FileCycle, "a.py");
    assert!(!v.contains(&"import b".to_string()) && v.contains(&"import a".to_string()), "{v:?}");
}

/// 실제 폴더에서 모든 경고의 코드를 띄워 본다: CODEMAP_DIR=<폴더> cargo test -- --ignored every_issue
#[test]
#[ignore]
fn every_issue_opens() {
    use crate::code::{CodeView, Row, What};
    use crate::settings::CodeMode;
    let dir = std::env::var("CODEMAP_DIR").expect("CODEMAP_DIR");
    let p = analyze::run(std::path::Path::new(&dir), &Default::default()).unwrap();
    let mut n: std::collections::BTreeMap<String, [usize; 4]> = Default::default();
    let mut slow = 0;
    for i in 0..p.issues.len() {
        let t = std::time::Instant::now();
        let v = CodeView::load(&p, What::Issue(i), CodeMode::Part, &|_| false);
        CodeView::load(&p, What::Issue(i), CodeMode::Whole, &|_| false);
        slow = slow.max(t.elapsed().as_millis());
        let e = n.entry(format!("{:?}", p.issues[i].kind)).or_default();
        e[0] += 1;
        e[1] += v.parts.is_empty() as usize;
        e[2] += v.parts.iter().all(|p| p.marks.is_empty()) as usize;
        e[3] = e[3].max(v.rows.iter().filter(|r| matches!(r, Row::Line(..))).count());
    }
    println!("{dir}: 가장 느린 것 {slow}ms (경고 수, 빈 화면, 짚은 줄 없음, 최대 줄 수)");
    n.iter().for_each(|(k, v)| println!("  {k:18} {v:?}"));
}

/// samples 폴더에 적어 둔 정답과 진단이 한 줄도 어긋나지 않아야 한다.
#[test]
fn samples_match_their_answers() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let p = analyze::run(&root, &Default::default()).unwrap();
    let s = crate::check::score(&p, &root);
    assert!(s.unknown.is_empty(), "모르는 이름 {:#?}", s.unknown);
    assert!(s.missed.is_empty(), "놓침 {:#?}", s.missed);
    assert!(s.wrong.is_empty(), "오탐 {:#?}", s.wrong);
    assert!(s.by.values().map(|v| v[0]).sum::<u32>() > 100);
}

/// 남이 만든 폴더를 열어도 앱이 죽거나, 멈추거나, 폴더 밖을 읽지 않아야 한다.
mod hostile {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn fifo(p: &Path) {
        assert!(std::process::Command::new("/usr/bin/mkfifo").arg(p).status().unwrap().success());
    }

    /// 멈추면 시험 전체가 멈추므로 다른 스레드에서 돌리고 기다린다.
    #[track_caller]
    fn within(sec: u64, root: &Path) -> Project {
        let (tx, rx) = std::sync::mpsc::channel();
        let r = root.to_path_buf();
        std::thread::spawn(move || tx.send(analyze::run(&r, &Default::default())));
        rx.recv_timeout(Duration::from_secs(sec)).expect("제때 끝나지 않음").unwrap()
    }

    fn paths(p: &Project) -> Vec<&str> {
        p.files.iter().map(|f| &*f.path).collect()
    }

    /// (파일, 앞, 여는 것, 가운데, 닫는 것, 뒤)
    const NESTS: &[(&str, &str, &str, &str, &str, &str)] = &[
        ("paren.c", "int f(int x){return ", "(", "x", ")", ";}\n"),
        ("block.c", "void f(){", "{", ";", "}", "}\n"),
        ("call.c", "int f(int x){return ", "g(", "x", ")", ";}\n"),
        ("bin.c", "int f(int x){return x", "+x", "", "", ";}\n"),
        ("if.c", "void f(int x){", "if(x){", "g();", "}", "}\n"),
        ("elif.c", "void f(int x){", "if(x)g();else ", "g();", "", "}\n"),
        ("chain.cpp", "void f(A x){x", ".a()", "", "", ";}\n"),
        ("lambda.cpp", "void f(){", "auto a=[&](){", "g();", "};", "}\n"),
        ("ns.cpp", "", "namespace a{", "int f(){return 1;}", "}", "\n"),
        ("paren.py", "def f(x):\n    return ", "(", "x", ")", "\n"),
        ("call.py", "def f(x):\n    return ", "g(", "x", ")", "\n"),
        ("list.py", "a = ", "[", "", "]", "\n"),
        ("chain.py", "def f(x):\n    return x", ".a()", "", "", "\n"),
        ("bin.py", "def f(x):\n    return x", "+x", "", "", "\n"),
        ("str.py", "def f(x):\n    return ''", "+'a/b.png'", "", "", "\n"),
        ("mod.rs", "", "mod a{", "fn f(){}", "}", "\n"),
        ("chain.rs", "fn f(x:A){x", ".a()", "", "", ";}\n"),
        ("call.rs", "fn f(x:A){", "g(", "x", ")", ";}\n"),
        ("block.rs", "fn f(){", "{", "g();", "}", "}\n"),
        ("fun.ts", "", "function f(){", "g();", "}", "\n"),
        ("arrow.ts", "const f=", "()=>", "1", "", ";\n"),
        ("jsx.tsx", "const f=()=>", "<a>", "x", "</a>", ";\n"),
        ("chain.js", "function f(x){x", ".then(a)", "", "", "}\n"),
        ("Cls.java", "", "class A{", "void f(){g();}", "}", "\n"),
        ("Call.java", "class A{void f(){", "g(", "1", ")", ";}}\n"),
        ("lam.kt", "fun f(){", "run{", "g()", "}", "}\n"),
        ("chain.kt", "fun f(x:A){x", ".a()", "", "", "}\n"),
    ];

    fn nest(n: &(&str, &str, &str, &str, &str, &str), k: usize) -> String {
        [n.1, &n.2.repeat(k), n.3, &n.4.repeat(k), n.5].concat()
    }

    #[test]
    fn deep_nesting_does_not_crash() {
        let fx = fixture("deep", &[("ok.py", "def fine():\n    pass\n")]);
        for n in NESTS {
            // 앞은 한계를 훌쩍 넘고, 뒤는 재귀가 견뎌야 하는 가장 깊은 쪽이다.
            fx.put(&format!("far/{}", n.0), &nest(n, 60_000));
            for k in [700, 1400, 2900] {
                fx.put(&format!("n{k}/{}", n.0), &nest(n, k));
            }
        }
        let t = Instant::now();
        let p = within(60, &fx.0);
        assert!(t.elapsed() < Duration::from_secs(40), "{:?}", t.elapsed());
        assert_eq!(p.files.len(), 1 + NESTS.len() * 4);
        assert!(p.symbols.iter().any(|s| &*s.name == "fine"));
        // 읽지 않은 파일은 못 읽었다고 알려야 한다.
        assert!(p.stats.parse_errors > NESTS.len() / 2, "{}", p.stats.parse_errors);
    }

    #[test]
    fn ordinary_nesting_is_still_read() {
        for n in NESTS {
            let q = crate::parse::parse(FileKind::from_ext(n.0.rsplit('.').next().unwrap()), &nest(n, 40), n.0);
            assert!(!q.error, "{}", n.0);
        }
    }

    /// 한 함수가 수만 줄이면 일이 줄 수의 제곱으로 늘던 것들
    #[test]
    fn huge_functions_finish() {
        let rep = |n: usize, f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<String>();
        let fx = fixture("huge", &[]);
        fx.put("a.rs", &format!("fn f(v:&mut Vec<i32>){{\n{}}}\n", rep(12_000, &|i| format!("let b{i}=v[{i}].clone();let g{i}=m.lock().unwrap();h(b{i}).unwrap();\n"))));
        fx.put("a.ts", &format!("async function f(p:any){{\n{}}}\n", rep(15_000, &|i| format!("const c{i}=await p.connect();c{i}.release();\n"))));
        fx.put("A.java", &format!("class A{{void f(){{\n{}}}}}\n", rep(10_000, &|i| format!("FileInputStream s{i}=new FileInputStream(\"a\");String t{i}=m.get(\"k\");t{i}.trim();\n"))));
        fx.put("a.kt", &format!("fun f(){{\n{}}}\n", rep(10_000, &|i| format!("val s{i}=File(\"a\").inputStream()\nval t{i}=m[\"k\"]!!\n"))));
        fx.put("a.c", &format!("int f(char*p,int n){{\n{}}}\n", rep(12_000, &|i| format!("char *b{i}=malloc(n*{i});strcpy(b{i},p);free(b{i});\n"))));
        fx.put("a.py", &rep(20_000, &|i| format!("def f{i}(x):\n    return f{}(x)\n", i + 1)));
        let t = Instant::now();
        let p = within(60, &fx.0);
        assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
        assert!(p.stats.partial >= 3, "{}", p.stats.partial);
        assert_eq!(p.symbols.iter().filter(|s| s.name.starts_with('f')).count(), 20_005);
    }

    #[test]
    fn endless_files_do_not_hang() {
        let fx = fixture("pipes", &[("a.py", "x = 1\n"), ("sub/b.py", "x = 1\n"), ("odd/c.py", "x = 1\n"), ("zero/d.py", "x = 1\n")]);
        fifo(&fx.0.join("sub/pipe.py"));
        fifo(&fx.0.join("odd/.gitignore"));
        symlink("/dev/zero", fx.0.join("zero/.ignore")).unwrap();
        let p = within(20, &fx.0);
        // 규칙을 읽을 수 없는 폴더만 건너뛴다.
        assert_eq!(paths(&p), ["a.py", "sub/b.py"]);
        fifo(&fx.0.join(".gitignore"));
        assert!(paths(&within(20, &fx.0)).contains(&"a.py"));
        // 위쪽 폴더의 규칙이 그래도 마찬가지다.
        assert_eq!(paths(&within(20, &fx.0.join("sub"))), ["b.py"]);
        std::fs::create_dir(fx.0.join(".git")).unwrap();
        fifo(&fx.0.join(".git/HEAD"));
        assert!(paths(&within(10, &fx.0)).contains(&"a.py"));
    }

    #[test]
    fn links_do_not_lead_outside() {
        let out = fixture("outside", &[("secret.py", "def secret():\n    pass\n")]);
        let fx = fixture("inside", &[("a.py", "def own():\n    pass\n"), ("b.py", "x = 1\n"), ("d/c.py", "x = 1\n")]);
        symlink(out.0.join("secret.py"), fx.0.join("link.py")).unwrap();
        symlink(&out.0, fx.0.join("dir")).unwrap();
        symlink("/", fx.0.join("d/root")).unwrap();
        let (mut e, p) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
        assert_eq!(paths(&p), ["a.py", "b.py", "d/c.py"]);
        // 보고 있는 동안 파일이나 폴더가 링크로 바뀐다.
        let b = fx.rm("b.py");
        symlink(out.0.join("secret.py"), &b).unwrap();
        let d = fx.rm("d");
        symlink(&out.0, &d).unwrap();
        let p = e.update(&[b, d.clone(), d.join("secret.py")], false).unwrap();
        assert_eq!(paths(&p), ["a.py"]);
        assert!(!p.symbols.iter().any(|s| &*s.name == "secret"));
    }

    #[test]
    fn strange_names_survive() {
        let long = format!("{}.py", "n".repeat(200));
        let names = ["a b.py", "한글.py", "a\nb.py", "a\tb.py", "\u{1b}[2J.py", "#x.py", "%41.py", "-rf.py", "a'\"`$(x).py", "a..py", &long];
        let fx = fixture("names", &[]);
        for n in names {
            fx.put(n, "import os\ndef f(p):\n    os.system(p)\n");
        }
        let (mut e, p) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
        assert_eq!(p.files.len(), names.len());
        let all: Vec<PathBuf> = names.iter().map(|n| fx.put(n, "def g():\n    pass\n")).collect();
        let p = e.update(&all, false).unwrap();
        assert_eq!(p.symbols.iter().filter(|s| &*s.name == "g").count(), names.len());
        for i in 0..p.files.len() {
            let v = crate::code::CodeView::load(&p, crate::code::What::Sel(crate::app::Sel::File(i as u32)), crate::settings::CodeMode::Whole, &|_| false);
            assert_eq!(v.docs.len(), 1);
        }
    }

    #[test]
    fn broken_bytes_are_read() {
        let fx = fixture("bytes", &[]);
        for ext in ["c", "cpp", "rs", "py", "ts", "tsx", "js", "java", "kt", "json", "toml", "md"] {
            for (i, b) in [&b""[..], b"\xff\xfe\x00d\x00e\x00f", b"\xef\xbb\xbfdef f():\n  pass\n", b"\0\0\0\0", b"\r\r\r", b"def f(\xed\xa0\x80):\n", b"\"\\", b"'''", b"/*", b"{", b"\xf0\x9f\x98"].iter().enumerate() {
                std::fs::write(fx.0.join(format!("x{i}.{ext}")), b).unwrap();
            }
        }
        std::fs::write(fx.0.join("Cargo.toml"), "[package\nname=").unwrap();
        std::fs::write(fx.0.join("package.json"), "[".repeat(100_000)).unwrap();
        std::fs::write(fx.0.join("tsconfig.json"), "{\"compilerOptions\":{\"paths\":{\"*\":[3,null]}}}").unwrap();
        within(20, &fx.0);
    }
}

#[test]
fn changed_kinds_and_names_leave_nothing_behind() {
    let fx = fixture("kinds", &[("a.py", "def a():\n    pass\n"), ("pkg/b.py", "def b():\n    pass\n"), ("Foo.py", "def foo():\n    pass\n"), ("한글.py", "def h():\n    pass\n")]);
    let (mut e, _) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
    let names = |p: &Project| p.files.iter().map(|f| f.path.to_string()).collect::<Vec<_>>();
    // 폴더가 같은 이름의 파일로, 파일이 폴더로
    let d = fx.rm("pkg");
    fx.put("pkg", "글");
    let a = fx.rm("a.py");
    fx.put("a.py/in.py", "x = 1\n");
    let p = e.update(&[d, a], false).unwrap();
    assert!(!names(&p).iter().any(|n| n == "pkg/b.py" || n == "a.py"), "{:?}", names(&p));
    assert!(names(&p).contains(&"a.py/in.py".to_string()));
    // 대소문자만 바꾼 이름은 옛 이름으로도 열린다.
    let old = fx.0.join("Foo.py");
    std::fs::rename(&old, fx.0.join("foo.py")).unwrap();
    let p = e.update(&[old, fx.0.join("foo.py")], false).unwrap();
    assert_eq!(names(&p).iter().filter(|n| n.eq_ignore_ascii_case("foo.py")).collect::<Vec<_>>(), ["foo.py"]);
    // 풀어쓴 한글로 온 알림
    fx.put("한글.py", "def h2():\n    pass\n");
    let nfd = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}.py";
    let p = e.update(&[fx.0.join(nfd)], false).unwrap();
    assert_eq!(names(&p).iter().filter(|n| n.ends_with(".py") && !n.is_ascii()).count(), 1);
    assert!(p.symbols.iter().any(|s| &*s.name == "h2"));
}

#[test]
fn unreadable_file_is_told_and_retried() {
    use std::os::unix::fs::PermissionsExt;
    let fx = fixture("locked", &[("a.py", "def a():\n    pass\n"), ("b.py", "def b():\n    pass\n")]);
    let set = |m| std::fs::set_permissions(fx.0.join("a.py"), std::fs::Permissions::from_mode(m)).unwrap();
    set(0o000);
    let (mut e, p) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
    assert_eq!((p.stats.unread, p.files.len()), (1, 2));
    set(0o644);
    // 다른 파일이 바뀔 때 함께 다시 읽는다.
    let p = e.update(&[fx.put("b.py", "def b2():\n    pass\n")], false).unwrap();
    assert_eq!(p.stats.unread, 0);
    assert!(p.symbols.iter().any(|s| &*s.name == "a"));
}

#[test]
fn linked_root_sees_changes() {
    let fx = fixture("real-root", &[("a.py", "def a():\n    pass\n")]);
    let link = fx.0.with_extension("link");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&fx.0, &link).unwrap();
    let (mut e, p) = analyze::Engine::open(&link, &Default::default()).unwrap();
    std::fs::remove_file(&link).unwrap();
    assert_eq!(p.files.len(), 1);
    let p = e.update(&[fx.put("a.py", "def z():\n    pass\n")], false).unwrap();
    assert!(p.symbols.iter().any(|s| &*s.name == "z"));
}

#[test]
fn very_long_lines_are_cheap_to_color() {
    use crate::code::{Doc, MAX_COLS};
    let d = Doc::new(0, FileKind::Data, format!("[{}]\n", "\"가\",".repeat(300_000)));
    let t = std::time::Instant::now();
    for _ in 0..200 {
        assert!(d.spans(1).iter().all(|s| s.0.end <= (MAX_COLS + 1) * 3));
    }
    assert!(t.elapsed().as_millis() < 500);
    assert!(d.spans(0).is_empty() && d.spans(99).is_empty());
    assert_eq!((d.line(0), d.line(99)), ("", ""));
}

/// 다시 돌려도 같은 순서가 나오는 난수
pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}

fn sample_files() -> Vec<(String, String)> {
    fn go(d: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() {
                go(&e.path(), out);
            } else if let Ok(t) = std::fs::read_to_string(e.path()) {
                out.push((e.file_name().to_string_lossy().into_owned(), t));
            }
        }
    }
    let mut v = vec![];
    go(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples"), &mut v);
    v.sort();
    v
}

/// 잘리거나 섞인 파일 하나
fn mutate(r: &mut Rng, all: &[(String, String)], t: &str) -> String {
    let c: Vec<char> = t.chars().collect();
    let (a, b) = (r.below(c.len()), r.below(c.len()));
    let (a, b) = (a.min(b), a.max(b));
    let s = |x: &[char]| x.iter().collect::<String>();
    let junk = ["{", "}", "(", ")", "\"", "'", "`", "\"\"\"", "/*", "가", "?.", "!!", " => ", "\\", "<", ">", "\n", "\t", "\0", "::", "${", "#", "0x", "]]"];
    match r.below(6) {
        0 => s(&c[..b]),
        1 => s(&c[a..]),
        2 => s(&c[a..b]),
        3 => s(&c[..a]) + junk[r.below(junk.len())] + &s(&c[b..]),
        4 => {
            // 토큰마다 드물게 바꾼다.
            c.iter().map(|x| if r.below(60) == 0 { junk[r.below(junk.len())].to_string() } else { x.to_string() }).collect()
        }
        _ => {
            let o = &all[r.below(all.len())].1;
            let k = o.char_indices().nth(r.below(o.chars().count())).map_or(0, |x| x.0);
            s(&c[..a]) + &o[k..]
        }
    }
}

/// FUZZ=<횟수> 로 더 오래 돌려 볼 수 있다.
fn rounds(usual: usize) -> usize {
    std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(usual)
}

#[test]
fn damaged_files_are_read_without_panic() {
    use rayon::prelude::*;
    let all = sample_files();
    (0..rounds(20)).into_par_iter().for_each(|k| {
        for (i, (name, t)) in all.iter().enumerate() {
            let kind = FileKind::from_ext(name.rsplit('.').next().unwrap());
            if !kind.is_code() {
                continue;
            }
            let text = mutate(&mut Rng((k * 10_007 + i) as u64), &all, t);
            let run = || crate::parse::parse(kind, &text, name);
            let Ok(p) = std::panic::catch_unwind(run) else { panic!("{name} {k} {i}\n{text}") };
            let lines = text.lines().count() as u32 + 1;
            for s in &p.syms {
                assert!(s.line >= 1 && s.line <= s.end_line && s.end_line <= lines, "{name} {k}: {} {}..{} / {lines}", s.name, s.line, s.end_line);
                assert!(s.parent == NONE || (s.parent as usize) < p.syms.len());
            }
            assert!(p.facts.spots.iter().all(|s| s.line >= 1 && s.line <= lines && (s.sym == NONE || (s.sym as usize) < p.syms.len())), "{name} {k}");
        }
    });
}

/// 아무렇게나 고친 뒤에도 바뀐 것만 읽은 결과가 처음부터 읽은 결과와 같아야 한다.
#[test]
fn random_edits_match_a_fresh_read() {
    let all: Vec<_> = sample_files().into_iter().filter(|f| f.1.len() < 20_000).collect();
    for seed in 0..rounds(6) {
        let mut r = Rng(seed as u64 + 99);
        let fx = fixture(&format!("edits{seed}"), &[("keep.py", "x = 1\n")]);
        let (mut e, _) = analyze::Engine::open(&fx.0, &Default::default()).unwrap();
        for step in 0..25 {
            let mut paths = vec![];
            for _ in 0..1 + r.below(4) {
                let dir = ["", "a/", "a/b/", "c/", "out/", "node_modules/"][r.below(6)];
                let (name, t) = &all[r.below(all.len())];
                let path = format!("{dir}{name}");
                match r.below(10) {
                    0..=4 => {
                        if !fx.0.join(&path).is_dir() {
                            paths.push(fx.put(&path, &if r.below(3) == 0 { mutate(&mut r, &all, t) } else { t.clone() }));
                        }
                    }
                    5 | 6 => {
                        // 있는 파일 하나를 지우거나 옮긴다.
                        let have: Vec<_> = ignore::Walk::new(&fx.0).flatten().filter(|e| e.path().is_file()).map(|e| e.into_path()).collect();
                        if let Some(f) = have.get(r.below(have.len())) {
                            if r.below(2) == 0 {
                                std::fs::remove_file(f).unwrap();
                            } else {
                                let to = fx.0.join(format!("a/moved{step}.py"));
                                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                                std::fs::rename(f, &to).unwrap();
                                paths.push(to);
                            }
                            paths.push(f.clone());
                        }
                    }
                    7 => {
                        // 폴더째 지우거나 옮긴다. 알림은 폴더 것만 온다.
                        let (a, b) = (fx.0.join("a"), fx.0.join("c/moved"));
                        if a.is_dir() {
                            if r.below(2) == 0 || b.exists() {
                                std::fs::remove_dir_all(&a).unwrap();
                            } else {
                                std::fs::create_dir_all(fx.0.join("c")).unwrap();
                                std::fs::rename(&a, &b).unwrap();
                                paths.push(b);
                            }
                            paths.push(a);
                        }
                    }
                    8 => paths.push(fx.put(".gitignore", ["out/\n", "a/b\n", "*.c\n", "", "!keep.py\nc\n"][r.below(5)])),
                    _ => paths.push(fx.put(["package.json", "a/package.json", "tsconfig.json", "Cargo.toml", "a/pom.xml"][r.below(5)], "{}")),
                }
            }
            if let Some(p) = e.update(&paths, false) {
                same(&fx, &p);
            }
        }
        // 마지막에는 바뀐 것이 없다고 한 갱신까지 모두 맞았는지 본다.
        let p = e.update(&[fx.put("last.py", "def last():\n    pass\n")], false).unwrap();
        same(&fx, &p);
    }
}
