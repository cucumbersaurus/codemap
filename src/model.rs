//! 분석 결과를 담는 자료 구조. 화면과 분석기가 함께 쓴다.
pub use crate::rules::IssueKind;
use std::path::PathBuf;

pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FileKind {
    C,
    Cpp,
    Rust,
    Python,
    Ts,
    Js,
    Java,
    Kotlin,
    Image,
    Media,
    Data,
    Doc,
    Other,
}

impl FileKind {
    pub const ALL: [FileKind; 13] = [
        FileKind::C,
        FileKind::Cpp,
        FileKind::Rust,
        FileKind::Python,
        FileKind::Ts,
        FileKind::Js,
        FileKind::Java,
        FileKind::Kotlin,
        FileKind::Image,
        FileKind::Media,
        FileKind::Data,
        FileKind::Doc,
        FileKind::Other,
    ];

    pub fn from_ext(ext: &str) -> FileKind {
        match ext.to_ascii_lowercase().as_str() {
            "c" => FileKind::C,
            // .h 는 프로젝트에 C++ 파일이 있으면 나중에 Cpp 로 바뀐다.
            "h" => FileKind::C,
            "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "ipp" | "tpp" | "inl"
            | "ino" | "cu" | "cuh" => FileKind::Cpp,
            "rs" => FileKind::Rust,
            "py" | "pyw" | "pyi" => FileKind::Python,
            "ts" | "tsx" | "mts" | "cts" => FileKind::Ts,
            "js" | "jsx" | "mjs" | "cjs" => FileKind::Js,
            "java" => FileKind::Java,
            "kt" | "kts" => FileKind::Kotlin,
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "ico"
            | "icns" | "psd" | "svg" | "tga" => FileKind::Image,
            "wav" | "mp3" | "ogg" | "flac" | "m4a" | "aac" | "mid" | "mp4" | "mov" | "avi"
            | "mkv" | "webm" | "ttf" | "otf" | "ttc" | "woff" | "woff2" | "obj" | "fbx"
            | "gltf" | "glb" | "stl" | "blend" => FileKind::Media,
            "json" | "jsonl" | "yaml" | "yml" | "toml" | "xml" | "csv" | "tsv" | "ini" | "cfg"
            | "conf" | "sql" | "db" | "sqlite" | "npy" | "npz" | "pkl" | "pt" | "pth"
            | "onnx" | "safetensors" | "parquet" | "h5" | "bin" | "dat" | "plist" | "qrc"
            | "ui" | "glsl" | "vert" | "frag" | "comp" | "metal" | "hlsl" | "wgsl" | "spv"
            | "lock" => FileKind::Data,
            "md" | "txt" | "rst" | "html" | "htm" | "css" | "pdf" | "tex" | "ipynb" | "cmake"
            | "docx" => FileKind::Doc,
            _ => FileKind::Other,
        }
    }

    pub fn is_code(self) -> bool {
        !matches!(self, FileKind::Image | FileKind::Media | FileKind::Data | FileKind::Doc | FileKind::Other)
    }

    pub fn is_script(self) -> bool {
        matches!(self, FileKind::Ts | FileKind::Js)
    }

    pub fn is_jvm(self) -> bool {
        matches!(self, FileKind::Java | FileKind::Kotlin)
    }

    /// 서로 이름을 부를 수 있는 언어인가
    pub fn mixes(self, o: FileKind) -> bool {
        self == o || (self.is_c_family() && o.is_c_family()) || (self.is_script() && o.is_script()) || (self.is_jvm() && o.is_jvm())
    }

    pub fn is_c_family(self) -> bool {
        matches!(self, FileKind::C | FileKind::Cpp)
    }

    pub fn label(self) -> &'static str {
        match self {
            FileKind::C => "C",
            FileKind::Cpp => "C++",
            FileKind::Rust => "Rust",
            FileKind::Python => "Python",
            FileKind::Ts => "TypeScript",
            FileKind::Js => "JavaScript",
            FileKind::Java => "Java",
            FileKind::Kotlin => "Kotlin",
            FileKind::Image => "이미지",
            FileKind::Media => "미디어",
            FileKind::Data => "데이터",
            FileKind::Doc => "문서",
            FileKind::Other => "기타",
        }
    }

    /// 쿼리에서 쓰는 이름
    pub fn key(self) -> &'static str {
        match self {
            FileKind::C => "c",
            FileKind::Cpp => "cpp",
            FileKind::Rust => "rust",
            FileKind::Python => "python",
            FileKind::Ts => "typescript",
            FileKind::Js => "javascript",
            FileKind::Java => "java",
            FileKind::Kotlin => "kotlin",
            FileKind::Image => "image",
            FileKind::Media => "media",
            FileKind::Data => "data",
            FileKind::Doc => "doc",
            FileKind::Other => "other",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SymKind {
    Class,
    Enum,
    Trait,
    Alias,
    Function,
    Method,
    Field,
    Variable,
    Macro,
}

impl SymKind {
    pub fn badge(self) -> &'static str {
        match self {
            SymKind::Class => "C",
            SymKind::Enum => "E",
            SymKind::Trait => "T",
            SymKind::Alias => "A",
            SymKind::Function => "f",
            SymKind::Method => "m",
            SymKind::Field => "·",
            SymKind::Variable => "v",
            SymKind::Macro => "#",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SymKind::Class => "클래스/구조체",
            SymKind::Enum => "열거형",
            SymKind::Trait => "트레이트/인터페이스",
            SymKind::Alias => "타입 별칭",
            SymKind::Function => "함수",
            SymKind::Method => "메서드",
            SymKind::Field => "필드",
            SymKind::Variable => "변수",
            SymKind::Macro => "매크로",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            SymKind::Class => "class",
            SymKind::Enum => "enum",
            SymKind::Trait => "trait",
            SymKind::Alias => "alias",
            SymKind::Function => "function",
            SymKind::Method => "method",
            SymKind::Field => "field",
            SymKind::Variable => "variable",
            SymKind::Macro => "macro",
        }
    }
    pub fn is_type(self) -> bool {
        matches!(self, SymKind::Class | SymKind::Enum | SymKind::Trait)
    }
    pub fn is_fn(self) -> bool {
        matches!(self, SymKind::Function | SymKind::Method)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum EdgeKind {
    /// Rust `mod x;` 같은 포함 관계. 순환 판정에서는 뺀다.
    Mod,
    /// 선언과 정의의 짝
    Decl,
    Import,
    Inherit,
    Call,
    Use,
    Resource,
}

impl EdgeKind {
    pub fn label(self) -> &'static str {
        match self {
            EdgeKind::Mod => "모듈 포함",
            EdgeKind::Decl => "선언 구현",
            EdgeKind::Import => "import/include",
            EdgeKind::Inherit => "상속/구현",
            EdgeKind::Call => "호출",
            EdgeKind::Use => "참조",
            EdgeKind::Resource => "리소스",
        }
    }
}

pub mod flags {
    pub const DECL: u16 = 1;
    pub const STATIC: u16 = 2;
    pub const PUB: u16 = 4;
    pub const TEST: u16 = 8;
    /// 데코레이터, `#[no_mangle]`, trait 구현 등 밖에서 불릴 수 있는 심볼
    pub const ENTRY: u16 = 16;
    pub const PASSTHROUGH: u16 = 32;
    /// 날 포인터나 길이처럼 unsafe 코드가 믿고 쓰는 값
    pub const RAW: u16 = 64;
    /// atomic, 잠금, thread_local 처럼 스스로 안전한 상태
    pub const SYNC: u16 = 128;
    /// 널이나 None 을 돌려주기도 하는 함수
    pub const NULLABLE: u16 = 256;
    /// 설명이 붙은 함수
    pub const DOC: u16 = 512;
    /// 부른 쪽이 기다리지 않으면 실패가 사라지는 async 함수
    pub const ASYNC: u16 = 1024;
}

pub struct Symbol {
    pub name: Box<str>,
    pub file: u32,
    pub parent: u32,
    pub line: u32,
    pub end_line: u32,
    pub cognitive: u16,
    pub nesting: u8,
    pub params: u8,
    pub kind: SymKind,
    pub flags: u16,
    pub fan_in: u32,
    pub fan_out: u32,
    /// 본문의 지문
    pub hash: u32,
}

impl Symbol {
    pub fn has(&self, f: u16) -> bool {
        self.flags & f != 0
    }
    pub fn lines(&self) -> u32 {
        self.end_line.saturating_sub(self.line) + 1
    }
}

pub struct FileNode {
    /// 프로젝트 루트 기준 경로
    pub path: Box<str>,
    /// 다른 파일과 구별되는 가장 짧은 경로 꼬리가 시작하는 위치
    pub label_at: u32,
    pub kind: FileKind,
    pub dir: u32,
    pub size: u64,
    pub loc: u32,
    pub sym_start: u32,
    pub sym_end: u32,
    /// 0 이면 보통 파일. 1 이상이면 참조 없는 리소스 여러 개를 묶은 노드다.
    pub bundle: u32,
    /// 프로그램 시작점(main 등)이나 테스트처럼 참조가 없어도 되는 파일
    pub entry: bool,
    pub fan_in: u32,
    pub fan_out: u32,
    /// 순환 그룹 번호. 없으면 NONE
    pub cycle: u32,
    /// 이 파일을 고치면 직접이든 건너서든 영향받을 수 있는 코드 파일 수
    pub impact: u32,
    pub test: bool,
    /// 파일 내용의 지문. 바뀐 파일을 가려내는 데 쓴다.
    pub hash: u64,
}

impl FileNode {
    /// `mod.rs` 처럼 흔한 이름은 폴더를 붙여 구별한 이름
    pub fn label(&self) -> &str {
        &self.path[self.label_at as usize..]
    }
    pub fn syms(&self) -> std::ops::Range<usize> {
        self.sym_start as usize..self.sym_end as usize
    }
}

pub struct Dir {
    pub path: Box<str>,
    pub parent: u32,
}

/// 심볼 단위 간선. from_sym/to_sym 이 NONE 이면 파일 자체를 가리킨다.
#[derive(Clone, Copy)]
pub struct Edge {
    pub from: u32,
    pub from_sym: u32,
    pub to: u32,
    pub to_sym: u32,
    pub line: u32,
    pub count: u32,
    pub kind: EdgeKind,
    /// 수신 객체의 타입을 몰라 이름만으로 추정한 간선
    pub inferred: bool,
    /// 이 참조가 놓인 반복문의 깊이
    pub loops: u8,
}

/// 파일 쌍마다 하나로 합친 간선
#[derive(Clone, Copy)]
pub struct FileEdge {
    pub from: u32,
    pub to: u32,
    pub weight: u32,
    /// 순환 판정에 쓰는 확실한 의존인가
    pub strong: bool,
    pub kind: EdgeKind,
    /// 같은 순환 그룹 안의 간선인가
    pub in_cycle: bool,
}

/// 무엇을 위한 코드인지. 같은 결함도 목표에 따라 무게가 다르다.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Goal {
    Safe,
    Fast,
    #[default]
    Maintain,
}

impl Goal {
    pub const ALL: [Goal; 3] = [Goal::Safe, Goal::Fast, Goal::Maintain];
    pub fn label(self) -> &'static str {
        match self {
            Goal::Safe => "안정성·보안",
            Goal::Fast => "고성능 컴퓨팅",
            Goal::Maintain => "유지관리",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Goal::Safe => "safe",
            Goal::Fast => "fast",
            Goal::Maintain => "maintain",
        }
    }
    pub fn from_key(s: &str) -> Option<Goal> {
        Goal::ALL.into_iter().find(|g| g.key() == s)
    }
}

pub struct Issue {
    pub kind: IssueKind,
    /// 목표마다의 단계. 0 이면 그 목표에서는 보이지 않는다. 1 참고, 2 주의, 3 우선 확인
    pub sev: [u8; 3],
    pub score: u32,
    pub title: String,
    pub detail: String,
    pub files: Vec<u32>,
    pub syms: Vec<u32>,
    /// 문제가 되는 줄 (파일, 줄)
    pub lines: Vec<(u32, u32)>,
    /// 끊어 볼 만한 간선 (파일 번호 쌍)
    pub cut: Vec<(u32, u32)>,
}

#[derive(Default, Clone)]
pub struct Stats {
    pub scanned: usize,
    pub code_files: usize,
    pub skipped_large: usize,
    pub truncated: bool,
    pub parse_errors: usize,
    /// 열 수 없거나 읽는 중에 바뀐 소스
    pub unread: usize,
    /// 너무 커서 일부 검사를 건너뛴 소스
    pub partial: usize,
    pub millis: u128,
}

/// 프로젝트 전체를 한눈에 보는 구조 지표
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    /// 파일 하나를 고칠 때 영향이 닿을 수 있는 파일 비율의 평균 (0~1)
    pub propagation: f32,
    /// 가장 큰 순환 묶음의 파일 수
    pub core: u32,
    /// 의존을 따라 내려가는 가장 긴 길의 파일 수
    pub depth: u32,
    pub code: u32,
    /// 테스트에서 닿는 파일 수. 테스트가 없으면 None
    pub tested: Option<u32>,
    /// 읽은 git 커밋 수
    pub commits: u32,
}

#[derive(Default)]
pub struct Project {
    pub root: PathBuf,
    pub files: Vec<FileNode>,
    pub symbols: Vec<Symbol>,
    pub dirs: Vec<Dir>,
    pub edges: Vec<Edge>,
    pub file_edges: Vec<FileEdge>,
    /// 파일마다 닿는 file_edges 번호
    pub adj: Vec<Vec<u32>>,
    /// 파일마다 닿는 edges 번호
    pub sym_adj: Vec<Vec<u32>>,
    pub issues: Vec<Issue>,
    pub stats: Stats,
    pub shape: Shape,
    pub goal: Goal,
}

impl Project {
    pub fn sev(&self, i: &Issue) -> u8 {
        i.sev[self.goal as usize]
    }
    pub fn sym_label(&self, s: u32) -> String {
        let sym = &self.symbols[s as usize];
        if sym.parent != NONE {
            let p = &self.symbols[sym.parent as usize];
            format!("{}.{}", p.name, sym.name)
        } else {
            sym.name.to_string()
        }
    }
    pub fn abs(&self, f: u32) -> PathBuf {
        self.root.join(&*self.files[f as usize].path)
    }
}
