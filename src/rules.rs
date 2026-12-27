//! 진단 항목의 목록. 항목마다 왜 문제인지, 어떻게 고칠지, 어느 자료를 따랐는지 적는다.
use crate::model::Goal;

/// (이름, 주소). 주소가 비어 있으면 이 앱이 정한 기준이다.
pub type Source = (&'static str, &'static str);

pub struct Rule {
    pub label: &'static str,
    pub group: &'static str,
    /// 안정성·보안, 고성능, 유지관리 순서
    pub weight: [Weight; 3],
    pub why: &'static str,
    pub fix: &'static str,
    /// 경고를 내는 조건
    pub when: &'static str,
    pub sources: &'static [Source],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// 이 목표와 관계없어 감춘다.
    Off,
    /// 참고로만 보인다.
    Low,
    Full,
}
use Weight::{Full, Low, Off};

macro_rules! kinds {
    ($($k:ident),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
        pub enum IssueKind { $($k),* }
        impl IssueKind {
            pub const ALL: &'static [IssueKind] = &[$(IssueKind::$k),*];
        }
    };
}

// 화면에 나오는 순서다. 같은 묶음끼리 이어서 둔다.
kinds! {
    NullDeref, Lifetime, Bounds, SizeMath, Uninit, LeakPath, Ownership, UnsafeLeak, UnsafeNoReason,
    InputToDanger, WebTaint, FormatString, HardSecret, WeakSecurity, DangerSpread,
    IgnoredResult, Swallowed, PanicPath, OddCondition, Fallthrough, SharedDefault, LoopMutation,
    ThreadShared, LockOrder, LockHeld, HandlerWork, GlobalState,
    HotCost, LoopWaste, Quadratic, CopyCost, PyScalar,
    MemoryOrder, PointerLayout, WideStruct, StructPadding, FalseSharing, Alignment,
    VectorBlock, KernelCost, GpuHabit,
    FileCycle, DirCycle, TypeCycle, Recursion,
    UnstableInterface, Crossing, HiddenCoupling, Inheritance,
    WildImport,
    BigClass, BigFile, ComplexFn, FnShape, BoolParams, NoDoc,
    Untested,
    MacroTrap, IfdefInBody, HeaderHygiene, HiddenPointer, JumpBack,
    CloneFn, RepeatedSwitch, MagicNumber, ParamClump, SimilarClass, Passthrough,
    DeadCode, DeadComment, DebtNote, UnusedResource,
}

const MO: Source = ("Mo, Cai, Kazman 외, Architecture Anti-patterns (IEEE TSE 2019)", "https://par.nsf.gov/servlets/purl/10118809");
const SEI: Source = ("카네기멜런대 SEI, 설계 문제와 소프트웨어 장애", "https://www.sei.cmu.edu/blog/when-your-softwares-check-engine-light-is-on-identifying-design-problems-that-impact-software-failure/");
const NASA: Source = ("NASA/JPL, The Power of 10", "https://www.eecs.umich.edu/~imarkov/10rules.pdf");
const TOP25: Source = ("MITRE, 2025 CWE Top 25", "https://cwe.mitre.org/top25/archive/2025/2025_top25_list.html");
const PYGUIDE: Source = ("Google Python Style Guide", "https://google.github.io/styleguide/pyguide.html");
const REVIEW: Source = ("Google 코드 리뷰 기준", "https://google.github.io/eng-practices/review/reviewer/looking-for.html");
const HINTS: Source = ("Google Abseil, Performance Hints", "https://abseil.io/fast/hints");
const CPP: Source = ("C++ Core Guidelines", "https://isocpp.github.io/CppCoreGuidelines/CppCoreGuidelines");
const TORCH: Source = ("PyTorch Performance Tuning Guide", "https://docs.pytorch.org/tutorials/recipes/recipes/tuning_guide.html");
const RUSTPERF: Source = ("The Rust Performance Book", "https://nnethercote.github.io/perf-book/heap-allocations.html");
const NOMICON: Source = ("The Rustonomicon, Working with Unsafe", "https://doc.rust-lang.org/nomicon/working-with-unsafe.html");
const PICKLE: Source = ("Python 공식 문서, pickle", "https://docs.python.org/3/library/pickle.html");
const KEV: Source = ("CISA·MITRE, 실제로 공격에 쓰인 취약점의 원인 (2025 KEV)", "https://cwe.mitre.org/top25/archive/2025/2025_kev_list.html");
const CHROMIUM: Source = ("Chromium, Memory safety", "https://www.chromium.org/Home/chromium-security/memory-safety/");
const LINUX: Source = ("리눅스 커널 코딩 스타일", "https://docs.kernel.org/process/coding-style.html");
const LINUX_OLD: Source = ("리눅스 커널, 쓰지 않기로 한 것들", "https://docs.kernel.org/process/deprecated.html");
const LINUX_RUST: Source = ("리눅스 커널, Rust 코딩 지침", "https://docs.kernel.org/rust/coding-guidelines.html");
const LINUX_CACHE: Source = ("리눅스 커널, False Sharing", "https://docs.kernel.org/kernel-hacking/false-sharing.html");
const LLVM: Source = ("LLVM 코딩 기준", "https://llvm.org/docs/CodingStandards.html");
const LLVM_VEC: Source = ("LLVM, 자동 벡터화", "https://llvm.org/docs/Vectorizers.html");
const CURL: Source = ("curl 코드 스타일 (금지 함수 목록)", "https://curl.se/dev/code-style.html");
const CERT: Source = ("SEI CERT C 코딩 표준", "https://cmu-sei.github.io/secure-coding-standards/sei-cert-c-coding-standard/");
const PEP8: Source = ("PEP 8", "https://peps.python.org/pep-0008/");
const PYFAQ: Source = ("Python 공식 문서, 프로그래밍 FAQ", "https://docs.python.org/3/faq/programming.html");
const CUDA: Source = ("NVIDIA CUDA Best Practices Guide", "https://docs.nvidia.com/cuda/cuda-c-best-practices-guide/index.html");
const NUMBA: Source = ("Numba, Performance Tips", "https://numba.readthedocs.io/en/stable/user/performance-tips.html");
const RUSTBOUNDS: Source = ("The Rust Performance Book, Bounds Checks", "https://nnethercote.github.io/perf-book/bounds-checks.html");
const TSGUIDE: Source = ("Google TypeScript Style Guide", "https://google.github.io/styleguide/tsguide.html");
const JAVAGUIDE: Source = ("Google Java Style Guide", "https://google.github.io/styleguide/javaguide.html");
const KOTLINGUIDE: Source = ("Android, Kotlin 스타일 가이드", "https://developer.android.com/kotlin/style-guide");
const CERTJAVA: Source = ("SEI CERT 자바 코딩 표준", "https://cmu-sei.github.io/secure-coding-standards/sei-cert-oracle-coding-standard-for-java/");
const JAVAOBJ: Source = ("자바 공식 문서, Object 의 equals·hashCode·wait", "https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/Object.html");
const OWN: Source = ("이 앱이 정한 기준", "");

macro_rules! cwe {
    ($n:literal, $t:literal) => {
        (concat!("CWE-", $n, " ", $t), concat!("https://cwe.mitre.org/data/definitions/", $n, ".html"))
    };
}

impl IssueKind {
    pub fn rule(self) -> &'static Rule {
        use IssueKind::*;
        match self {
            InputToDanger => &Rule {
                label: "외부 입력이 위험한 호출에 닿음",
                group: "신뢰 경계",
                weight: [Full, Off, Low],
                why: "바깥에서 받은 값이 함수 몇 개를 거쳐 명령 실행, 코드 평가, 역직렬화 같은 곳에 닿습니다. 파일마다 따로 보면 정상이라 검토에서 놓치기 쉽습니다.",
                fix: "입력을 받는 자리에서 검증해 정해진 타입으로 바꾸고, 위험한 호출은 그 타입만 받는 모듈 하나에 모으세요.",
                when: "네트워크나 웹에서 값을 읽는 함수와 그 호출자에서 호출 6번 안에 위험한 호출이 있을 때. 표준 입력은 한 단계 가볍게 봅니다. 중간에서 검증하는지는 보지 못합니다.",
                sources: &[TOP25, cwe!(78, "명령 삽입"), cwe!(502, "신뢰할 수 없는 데이터 역직렬화"), PICKLE],
            },
            DangerSpread => &Rule {
                label: "위험한 작업이 흩어짐",
                group: "신뢰 경계",
                weight: [Full, Off, Low],
                why: "같은 종류의 위험한 작업을 여러 파일이 직접 합니다. 한 곳을 고쳐도 나머지가 남고, 검토할 범위가 프로젝트 전체로 번집니다.",
                fix: "그 작업만 맡는 모듈을 하나 두고 나머지 파일은 그 함수를 부르게 하세요.",
                when: "같은 종류의 위험한 작업을 파일 3개 이상이 직접 할 때",
                sources: &[TOP25, NOMICON, OWN],
            },
            UnsafeLeak => &Rule {
                label: "unsafe 전제가 밖으로 열림",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "unsafe 코드가 기대는 필드를 모듈 밖에서 바꿀 수 있습니다. 안전한 코드만 고쳐도 메모리 오류가 생길 수 있습니다.",
                fix: "필드를 비공개로 하고, 전제를 지키는 메서드로만 바꾸게 하세요.",
                when: "unsafe 를 쓰는 메서드가 포인터나 길이 같은 pub 필드를 읽을 때",
                sources: &[NOMICON],
            },
            Ownership => &Rule {
                label: "할당과 해제의 책임이 나뉨",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "메모리를 잡는 파일과 놓는 파일이 다릅니다. 누가 언제 해제하는지 코드에 드러나지 않아 누수나 해제 후 사용으로 이어지기 쉽습니다.",
                fix: "만드는 함수와 없애는 함수를 같은 모듈에 짝으로 두세요. C++ 라면 소유권을 unique_ptr 같은 타입으로 드러내세요.",
                when: "직접 할당하는 파일에 해제하는 코드가 하나도 없을 때. 혼자 돌고 끝나는 프로그램은 참고로만 보입니다.",
                sources: &[cwe!(416, "해제 후 사용"), cwe!(772, "수명이 끝난 자원 미해제"), TOP25],
            },
            Swallowed => &Rule {
                label: "오류를 삼킴",
                group: "오류 처리",
                weight: [Full, Off, Low],
                why: "모든 예외를 잡고 아무 일도 하지 않습니다. 부르는 쪽은 실패한 줄 모르고 잘못된 상태로 계속 돕니다.",
                fix: "처리할 수 있는 예외만 잡고, 나머지는 위로 올려 한 곳에서 기록하고 처리하세요.",
                when: "모든 예외를 잡는 블록이 비어 있거나 Rust 의 .ok() 로 결과를 버릴 때. 많이 불리는 함수일수록 무겁게 봅니다. 빈 catch 와 .catch(() => {}), finally 안의 return 도 봅니다. 까닭을 주석으로 적었거나 이름이 ignored 인 것은 뺍니다.",
                sources: &[cwe!(390, "오류를 감지하고도 조치 없음"), PYGUIDE],
            },
            ThreadShared => &Rule {
                label: "잠금 없이 나눠 쓰는 상태",
                group: "공유 상태",
                weight: [Full, Full, Low],
                why: "다른 스레드나 인터럽트에서 도는 함수와 나머지 코드가 같은 전역 상태를 만지는데 잠금이 보이지 않습니다. 가끔만 나타나는 버그가 됩니다.",
                fix: "상태와 잠금을 한 타입에 묶거나, 값을 큐로 넘겨 한 스레드만 쓰게 하세요.",
                when: "스레드로 띄운 함수나 인터럽트 처리 함수에서 닿는 곳이 전역을 쓰고, 그 밖의 함수도 같은 전역을 쓰는데 한쪽에라도 잠금이 없을 때. atomic, 잠금 객체, thread_local 은 뺍니다. volatile 이 아닌 필드를 두 번 확인하고 만드는 것, static 으로 나눠 쓰는 SimpleDateFormat, while 로 감싸지 않은 wait 도 봅니다.",
                sources: &[cwe!(1058, "다중 스레드에서 쓰는 상수가 아닌 정적 상태"), CPP, JAVAOBJ, CERTJAVA],
            },
            GlobalState => &Rule {
                label: "여러 곳에서 바꾸는 전역 상태",
                group: "공유 상태",
                weight: [Full, Low, Full],
                why: "여러 함수가 같은 전역 변수를 바꿉니다. 함수의 결과가 인자가 아니라 실행 순서에 따라 달라져 재현과 테스트가 어렵습니다.",
                fix: "상태를 가진 구조체나 클래스를 만들어 필요한 함수에 넘기세요. 전역이 꼭 필요하면 파일 안에 감추고 함수로만 바꾸세요.",
                when: "함수 2개 이상이 같은 전역을 바꾸거나, 다른 파일에서 바꿀 때",
                sources: &[PYGUIDE, NASA, CPP],
            },
            HotCost => &Rule {
                label: "반복 안쪽의 비싼 작업",
                group: "계산 비용",
                weight: [Off, Full, Off],
                why: "부르는 쪽의 반복문까지 합치면 이 함수는 겹친 반복 안에서 돕니다. 그 안의 할당, 입출력, 잠금, GPU 동기화는 횟수만큼 곱해집니다. 함수만 보면 드러나지 않습니다.",
                fix: "버퍼를 반복 밖에서 만들어 넘기고, 항목마다 부르는 대신 묶음을 한 번에 처리하는 함수를 두세요. GPU 값은 모아서 가끔만 읽으세요.",
                when: "부르는 쪽까지 더한 반복 깊이가 스레드 생성 1, GPU 동기화와 직접 할당 2, 입출력·잠금·임시 할당 3, 출력 4 이상일 때 (앱의 기준). 실제 실행 횟수는 재지 않으므로 고치기 전에 프로파일러로 확인하세요.",
                sources: &[HINTS, TORCH, RUSTPERF, cwe!(1050, "반복 안의 과한 자원 소비"), CPP],
            },
            MemoryOrder => &Rule {
                label: "메모리 순서를 거스르는 반복",
                group: "캐시와 배치",
                weight: [Off, Full, Off],
                why: "안쪽 반복이 배열의 바깥 차원을 움직여 매번 먼 주소를 읽거나, 파이썬 반복문이 원소를 하나씩 만집니다.",
                fix: "C, C++, Rust 는 안쪽 반복이 마지막 첨자를 움직이게 순서를 바꾸세요. 파이썬은 배열 전체 연산으로 바꾸거나 컴파일되는 코드로 옮기세요.",
                when: "겹친 반복에서 첨자 순서가 뒤집혔거나, 파이썬 이중 반복이 두 첨자로 원소에 접근할 때. 16번 이하로 도는 반복은 뺍니다.",
                sources: &[CPP, OWN],
            },
            PointerLayout => &Rule {
                label: "포인터로 흩어진 자료 배치",
                group: "캐시와 배치",
                weight: [Off, Full, Off],
                why: "원소마다 따로 할당하는 자료 구조를 씁니다. 순회할 때마다 캐시에 없는 주소를 따라가게 됩니다.",
                fix: "연속된 배열에 담고 포인터 대신 번호로 가리키세요. 맵은 값을 연속으로 담는 종류로 바꿔 보세요.",
                when: "list, map, unordered_map, 포인터 배열, LinkedList 를 8번 이상 적었거나 반복 안에서 쓰는 파일. 여러 번 쓸수록 앞에 나옵니다.",
                sources: &[HINTS, CPP],
            },
            FileCycle => &Rule {
                label: "파일 순환",
                group: "의존 구조",
                weight: [Full, Low, Full],
                why: "순환에 든 파일은 따로 이해하거나 테스트하거나 떼어 낼 수 없습니다. 사실상 파일 하나처럼 움직입니다.",
                fix: "끊을 후보로 나온 약한 참조부터 보세요. 함께 쓰는 타입을 아래층 파일로 옮기거나, 필요한 것을 인자로 받으면 끊어집니다.",
                when: "확실한 참조만으로 파일이 서로 돌아올 때. 헤더와 그 구현 파일은 한 모듈로 봅니다. 같은 패키지 안의 자바·코틀린 순환과 타입만 오가는 타입스크립트 순환은 가볍게 봅니다.",
                sources: &[cwe!(1047, "순환 의존 모듈"), MO],
            },
            DirCycle => &Rule {
                label: "폴더 순환",
                group: "의존 구조",
                weight: [Low, Off, Full],
                why: "폴더끼리 서로를 압니다. 어느 쪽이 기반이고 어느 쪽이 응용인지 층이 없는 상태입니다.",
                fix: "참조가 적은 방향을 거꾸로 된 의존으로 보고 없애세요.",
                when: "폴더 사이의 참조가 돌아올 때. 부모와 자식 폴더 사이는 가볍게 봅니다.",
                sources: &[MO, SEI],
            },
            TypeCycle => &Rule {
                label: "클래스 순환",
                group: "의존 구조",
                weight: [Low, Off, Full],
                why: "클래스들이 서로를 직접 알아 하나만 바꾸거나 시험할 수 없습니다.",
                fix: "한쪽이 상대의 전체가 아니라 필요한 값이나 작은 인터페이스만 받게 하세요.",
                when: "클래스나 구조체가 서로를 참조해 돌아올 때",
                sources: &[cwe!(1047, "순환 의존 모듈"), MO],
            },
            Recursion => &Rule {
                label: "돌아오는 호출",
                group: "의존 구조",
                weight: [Full, Off, Off],
                why: "여러 함수가 돌아가며 서로를 부릅니다. 스택을 얼마나 쓸지, 반드시 끝나는지 코드만 보고 보장하기 어렵습니다.",
                fix: "깊이 한도를 인자로 넘겨 넘으면 오류를 내거나, 할 일 목록을 쓰는 반복문으로 바꾸세요.",
                when: "확실한 호출만으로 함수가 자기에게 돌아올 때. 자기만 부르는 함수는 참고로 표시합니다.",
                sources: &[NASA],
            },
            UnstableInterface => &Rule {
                label: "자주 흔들리는 핵심 파일",
                group: "의존 구조",
                weight: [Full, Off, Full],
                why: "많은 파일이 기대는 파일이 자주 바뀌고, 그때마다 기대는 파일도 함께 고쳤습니다. 연구에서 오류와 변경이 가장 많이 몰린 유형 가운데 하나입니다.",
                fix: "자주 바뀌는 부분과 안정된 부분을 다른 파일로 나누고, 밖에는 안정된 쪽만 내보이세요.",
                when: "10개 넘는 파일이 기대고, 그 가운데 10개 넘는 파일이 git 이력에서 2번 넘게 함께 바뀌었을 때 (논문의 설정값)",
                sources: &[MO, SEI],
            },
            Crossing => &Rule {
                label: "의존이 교차하는 파일",
                group: "의존 구조",
                weight: [Full, Low, Full],
                why: "많이 쓰이면서 많이 쓰기도 합니다. 아래쪽 변경이 이 파일을 거쳐 위쪽 전체로 퍼집니다.",
                fix: "위에서 부르는 부분과 아래를 부르는 부분을 나누세요. 조립하는 일은 맨 위로, 공통 타입은 맨 아래로 보냅니다.",
                when: "git 이력에서 양쪽으로 4개 넘는 파일과 2번 넘게 함께 바뀌었을 때 (논문의 설정값). 이력이 없으면 들어옴과 나감이 모두 8 이상일 때",
                sources: &[MO, SEI],
            },
            HiddenCoupling => &Rule {
                label: "숨은 결합",
                group: "의존 구조",
                weight: [Full, Off, Full],
                why: "코드에는 아무 참조가 없는데 이력에서는 늘 함께 바뀝니다. 같은 약속을 두 곳에 적어 둔 것이라 한쪽만 고치면 버그가 됩니다.",
                fix: "함께 바뀌는 형식, 상수, 규칙을 한 파일에 두고 양쪽이 가져다 쓰게 하세요.",
                when: "참조가 없는 두 코드 파일이 4번 이상, 덜 바뀐 쪽 커밋의 절반 이상에서 함께 바뀌었을 때",
                sources: &[MO, SEI, OWN],
            },
            Inheritance => &Rule {
                label: "어긋난 상속 구조",
                group: "의존 구조",
                weight: [Full, Low, Full],
                why: "부모가 자식을 알면 자식을 더할 때마다 부모를 고쳐야 하고, 깊거나 넓은 계층은 한 줄 바꾼 영향이 어디까지 가는지 알기 어렵습니다.",
                fix: "부모가 자식을 고르는 코드는 따로 떼어 등록 목록이나 생성 함수로 옮기세요. 깊은 상속은 필드로 갖는 방식으로 바꿔 보세요.",
                when: "부모가 자기 자식을 참조할 때, 상속이 7단계를 넘을 때, 자식이 10개를 넘을 때 (CWE 문서의 권고값) 봉인한 클래스 안에 모두 적은 자식은 세지 않습니다.",
                sources: &[SEI, MO, cwe!(1074, "지나치게 깊은 상속"), cwe!(1086, "지나치게 많은 자식 클래스")],
            },
            BigClass => &Rule {
                label: "역할이 섞인 클래스",
                group: "책임 분리",
                weight: [Low, Off, Full],
                why: "한 클래스 안에 서로 필드도 호출도 나누지 않는 메서드 묶음이 있습니다. 이름만 같이 쓰는 다른 클래스들입니다.",
                fix: "아래에 나온 묶음대로 나누면 됩니다. 묶음끼리는 이미 이어져 있지 않아 나누는 비용이 적습니다.",
                when: "메서드가 8개 이상이고 필드와 호출로 이어지지 않은 묶음이 둘 이상이거나, 메서드가 25개 이상일 때 (앱의 기준)",
                sources: &[REVIEW, OWN],
            },
            BigFile => &Rule {
                label: "역할이 섞인 큰 파일",
                group: "책임 분리",
                weight: [Low, Off, Full],
                why: "파일이 크고, 안에 서로 참조하지 않는 묶음이 들어 있기도 합니다. 관계없는 변경이 같은 파일에서 부딪칩니다.",
                fix: "이어지지 않은 묶음을 파일로 떼어 내세요.",
                when: "코드가 1000줄을 넘을 때 (CWE-1080 의 권고값)",
                sources: &[cwe!(1080, "지나치게 긴 소스 파일")],
            },
            ComplexFn => &Rule {
                label: "한 번에 이해하기 어려운 함수",
                group: "책임 분리",
                weight: [Full, Off, Full],
                why: "갈래와 중첩이 많아 모든 경우를 머릿속에 담을 수 없습니다. 테스트가 빠지는 경우도 여기서 나옵니다.",
                fix: "단계마다 이름 있는 함수로 나누고, 예외 조건은 앞에서 먼저 돌려보내세요.",
                when: "인지 복잡도 25 이상 (앱의 기준), 인자 7개 초과 (CWE-1064). 안정성 목표에서는 60줄 초과도 봅니다 (NASA 규칙 4) 자바스크립트와 코틀린의 함수 안에 이름 붙여 둔 함수는 더하지 않고 가장 복잡한 하나로 봅니다.",
                sources: &[REVIEW, NASA, cwe!(1064, "지나치게 많은 인자"), OWN],
            },
            Untested => &Rule {
                label: "테스트가 닿지 않는 핵심",
                group: "책임 분리",
                weight: [Full, Off, Full],
                why: "많은 파일이 기대는데 테스트에서 이어지는 길이 없습니다. 여기서 난 오류는 다른 곳의 증상으로 나타납니다.",
                fix: "이 파일의 공개 함수부터 테스트를 붙이세요. 붙이기 어렵다면 전역 상태나 입출력이 섞여 있는지 먼저 보세요.",
                when: "프로젝트에 테스트가 있고, 파일 10개 이상이 기대는 파일의 함수가 테스트에서 하나도 닿지 않을 때",
                sources: &[REVIEW, OWN],
            },
            CloneFn => &Rule {
                label: "구조가 같은 함수",
                group: "추상화 후보",
                weight: [Low, Off, Full],
                why: "이름과 상수만 다른 복사본입니다. 버그를 고칠 때 한쪽을 빠뜨리게 됩니다.",
                fix: "다른 부분을 인자로 빼서 하나로 합치세요. 여러 파일에 있으면 공통 모듈로 옮기세요.",
                when: "이름과 상수를 지운 구조가 같거나 80% 이상 비슷할 때",
                sources: &[cwe!(1041, "중복 코드"), OWN],
            },
            ParamClump => &Rule {
                label: "함께 다니는 인자",
                group: "추상화 후보",
                weight: [Off, Off, Full],
                why: "같은 값 묶음이 여러 함수를 함께 다닙니다. 이름 붙지 않은 타입이 있다는 뜻입니다.",
                fix: "묶음에 이름을 붙여 구조체나 dataclass 로 만드세요.",
                when: "같은 인자 4개 이상이 함수 3개 이상에 나올 때",
                sources: &[cwe!(1064, "지나치게 많은 인자"), OWN],
            },
            SimilarClass => &Rule {
                label: "닮은 클래스",
                group: "추상화 후보",
                weight: [Off, Off, Full],
                why: "같은 메서드를 가졌는데 공통 타입이 없습니다. 부르는 쪽이 종류마다 갈라집니다.",
                fix: "공통 메서드를 인터페이스, 트레이트, 부모 클래스로 뽑으세요.",
                when: "메서드 3개 이상, 절반 이상이 겹치는데 공통 부모가 없을 때",
                sources: &[OWN],
            },
            NullDeref => &Rule {
                label: "없을 수 있는 값을 그냥 씀",
                group: "메모리 안전",
                weight: [Full, Off, Low],
                why: "실패하면 널이나 None 이 되는 값을 확인 없이 따라갑니다. 평소에는 멀쩡하다가 파일이 없거나 입력이 어긋난 날에만 죽습니다. 2025년 목록에서 여덟 계단 오른 원인입니다.",
                fix: "받은 바로 다음 줄에서 확인하고, 없을 때 할 일을 정하세요. 늘 있어야 한다면 없는 경우를 돌려주지 않게 함수를 바꾸는 편이 낫습니다. 코틀린과 타입스크립트는 ?. 와 ?: (??) 로 없을 때의 값을 적을 수 있습니다.",
                when: "malloc, fopen, getenv, strchr, dynamic_cast, 맵의 find, re.match, dict.get, 그리고 이 프로젝트에서 널이나 None 을 섞어 돌려주는 함수의 결과를 확인 없이 쓸 때. 먼저 쓰고 나중에 확인하는 것도 봅니다. 타입스크립트의 find, match, querySelector 와 !, 자바의 Map.get, readLine, 확인 없는 Optional.get, 코틀린의 !! 도 봅니다. ?. 로 이은 것과 앞에서 확인한 것은 뺍니다.",
                sources: &[cwe!(476, "널 포인터 역참조"), TOP25, CERT, ("Kotlin 공식 문서, Null safety", "https://kotlinlang.org/docs/null-safety.html")],
            },
            Lifetime => &Rule {
                label: "수명이 끝난 메모리",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "해제했거나 이미 사라진 메모리를 가리킵니다. 그 자리에 다른 값이 들어오면 공격자가 프로그램의 흐름을 바꿀 수 있습니다. 실제 공격에 쓰인 취약점의 원인 가운데 두 번째로 많습니다.",
                fix: "해제한 포인터에는 바로 NULL 을 넣고, C++ 라면 unique_ptr 이나 값으로 주인을 하나만 두세요. 지역 변수의 주소 대신 값을 돌려주세요.",
                when: "같은 길에서 해제한 뒤 다시 쓰거나 두 번 해제할 때, 지역 변수의 주소를 돌려줄 때, 사라질 임시 문자열을 가리킬 때, std::move 로 넘긴 것을 다시 쓸 때. 다른 함수를 거친 해제는 보지 못합니다.",
                sources: &[cwe!(416, "해제 후 사용"), cwe!(415, "이중 해제"), cwe!(562, "스택 주소 반환"), KEV, CHROMIUM],
            },
            Bounds => &Rule {
                label: "버퍼 밖을 만질 수 있음",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "받는 버퍼의 크기를 재지 않거나 한 칸 넘게 씁니다. 옆에 있는 값이나 돌아갈 주소를 덮어써 원격 코드 실행으로 이어지는 대표적인 길입니다.",
                fix: "길이를 함께 받는 함수(snprintf, 폭을 적은 scanf)로 바꾸고, 밖에서 온 숫자는 첨자로 쓰기 전에 범위를 확인하세요.",
                when: "strcpy, sprintf 의 %s, 폭 없는 scanf, gets, 배열보다 큰 상수로 읽기, <= 로 한 칸 넘는 반복, 크기를 실행 중에 정한 스택 배열, 확인하지 않은 입력을 첨자로 쓸 때 자바의 i <= xs.length, 코틀린의 0..xs.size 도 봅니다.",
                sources: &[cwe!(787, "범위 밖 쓰기"), cwe!(120, "크기 확인 없는 복사"), KEV, LINUX_OLD, CURL],
            },
            SizeMath => &Rule {
                label: "크기 계산 실수",
                group: "메모리 안전",
                weight: [Full, Off, Low],
                why: "크기를 셈하다 넘치거나 다른 것의 크기를 잽니다. 그러면 필요한 것보다 작은 버퍼가 잡히고, 그 뒤의 멀쩡한 코드가 밖을 덮어씁니다.",
                fix: "개수와 크기를 따로 받는 calloc 같은 함수를 쓰고, 곱하기 전에 한도를 확인하세요. 크기는 포인터가 아니라 가리키는 것으로 재세요.",
                when: "할당 크기를 곱셈으로 구하는데 확인이 없을 때(값 하나면 참고), strlen 만큼만 잡을 때, 포인터에 sizeof 를 쓸 때, 부호 없는 수가 0 이상인지 볼 때, 빈 목록에서 size() - 1, 길이를 작은 정수에 담을 때 자바에서 int 로 곱한 뒤 long 에 담을 때와 Math.abs(hashCode()) 도 봅니다.",
                sources: &[cwe!(190, "정수 넘침"), cwe!(131, "버퍼 크기 계산 오류"), cwe!(467, "포인터에 쓴 sizeof"), LINUX_OLD, CERTJAVA],
            },
            Uninit => &Rule {
                label: "값을 넣기 전에 읽음",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "선언만 한 변수를 읽습니다. 그때그때 다른 쓰레기 값이 나와 재현되지 않는 버그가 되고, 앞서 쓰던 비밀값이 새기도 합니다.",
                fix: "선언할 때 값을 넣거나, 쓰기 바로 앞에서 선언하세요.",
                when: "숫자나 포인터인 지역 변수를 선언한 뒤 처음 나오는 곳이 읽기일 때. Rust 는 MaybeUninit 을 채우지 않고 쓸 때",
                sources: &[cwe!(457, "초기화하지 않은 변수 사용"), CPP, CERT],
            },
            LeakPath => &Rule {
                label: "어떤 길에서는 놓지 않음",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "끝까지 가면 잘 놓지만 중간에 떠나는 길에서는 메모리나 잠금을 쥔 채 나갑니다. 오류가 거듭되면 메모리가 바닥나거나 프로그램 전체가 멈춥니다.",
                fix: "나가는 길을 하나로 모아 거기서 놓으세요. 리눅스 커널은 이 목적으로 goto 를 씁니다. C++ 는 unique_ptr 과 lock_guard, 파이썬은 with 를 쓰면 저절로 놓입니다. 자바는 try (…), 코틀린은 use { } 와 withLock { } 을 쓰세요. useEffect 는 떼는 함수를 돌려주세요.",
                when: "얻은 것과 놓는 것 사이에 놓지 않고 떠나는 return 이 있거나, 얻은 것을 넘기지도 놓지도 않을 때. 얻는 데 실패해 떠나는 길은 뺍니다. 자바와 코틀린에서 닫지 않는 스트림, finally 밖에서 푸는 잠금, GlobalScope 로 띄운 일, 붙인 것을 떼지 않는 useEffect 도 봅니다.",
                sources: &[cwe!(401, "수명이 끝난 메모리 미해제"), cwe!(667, "잘못된 잠금"), LINUX, CPP, ("Oracle, try-with-resources", "https://docs.oracle.com/javase/tutorial/essential/exceptions/tryResourceClose.html"), ("kotlinx.coroutines, GlobalScope", "https://kotlinlang.org/api/kotlinx.coroutines/kotlinx-coroutines-core/kotlinx.coroutines/-global-scope/"), ("React, useEffect", "https://react.dev/reference/react/useEffect")],
            },
            UnsafeNoReason => &Rule {
                label: "이유를 적지 않은 unsafe",
                group: "메모리 안전",
                weight: [Full, Low, Low],
                why: "컴파일러가 확인하지 못하는 전제가 어디에도 적혀 있지 않습니다. 나중에 고치는 사람은 무엇을 지켜야 하는지 모른 채 고치게 됩니다.",
                fix: "바로 위에 // SAFETY: 로 왜 안전한지 적으세요. 적을 말이 없다면 안전하지 않은 것일 수 있습니다.",
                when: "unsafe 블록이나 unsafe impl 의 바로 위와 첫 줄에 safety 라는 설명이 없을 때",
                sources: &[LINUX_RUST, NOMICON],
            },
            WebTaint => &Rule {
                label: "웹에서 온 값을 그대로 씀",
                group: "신뢰 경계",
                weight: [Full, Off, Low],
                why: "요청에 담긴 값이 확인 없이 파일 경로, 접속할 주소, 화면의 HTML 이 됩니다. XSS 는 2025년 목록의 1위이고, 경로 조작은 실제 공격에 쓰인 원인 6위입니다.",
                fix: "경로는 정해 둔 폴더 안인지 확인하고, 주소는 허용 목록과 견주고, 화면에는 템플릿을 거쳐 내보내세요.",
                when: "라우트 함수의 인자나 request 에서 온 값이 open, requests.get, HTML 문자열에 닿을 때, 필터 없이 tar 를 풀 때. 같은 함수 안만 보고, 허용 목록이나 정수 변환을 거치면 뺍니다. Express 의 req.query, 서블릿의 getParameter, Spring 의 @RequestParam 과, innerHTML·dangerouslySetInnerHTML 에 거르지 않은 값을 넣는 것도 봅니다.",
                sources: &[cwe!(79, "XSS"), cwe!(22, "경로 조작"), cwe!(918, "SSRF"), TOP25, ("Flask, 보안 고려사항", "https://flask.palletsprojects.com/en/stable/web-security/"), ("Python 공식 문서, tarfile", "https://docs.python.org/3/library/tarfile.html")],
            },
            FormatString => &Rule {
                label: "값을 서식 문자열로 씀",
                group: "신뢰 경계",
                weight: [Full, Off, Low],
                why: "밖에서 온 글자에 %n 이나 %s 가 들어 있으면 메모리를 읽거나 쓰게 됩니다.",
                fix: "printf(\"%s\", s) 처럼 서식은 늘 상수로 적으세요.",
                when: "printf 계열의 서식 자리에 상수가 아닌 값 하나만 넣었을 때",
                sources: &[cwe!(134, "외부에서 정하는 서식 문자열"), CERT],
            },
            HardSecret => &Rule {
                label: "코드에 적힌 비밀값",
                group: "신뢰 경계",
                weight: [Full, Off, Low],
                why: "저장소를 볼 수 있는 사람은 모두 이 값을 압니다. 지워도 git 이력에 남습니다.",
                fix: "환경 변수나 비밀값 저장소에서 읽고, 이미 올렸다면 값부터 새로 발급받으세요.",
                when: "알려진 열쇠 모양(AWS, GitHub 등)이거나, 비밀번호나 토큰이라는 이름에 그럴듯한 값이 적혀 있을 때. 예시로 보이는 값은 뺍니다. 값 자체는 여기에 보이지 않습니다.",
                sources: &[cwe!(798, "하드코딩한 자격 증명")],
            },
            WeakSecurity => &Rule {
                label: "약하거나 꺼 둔 보안 장치",
                group: "신뢰 경계",
                weight: [Full, Off, Low],
                why: "짐작할 수 있는 난수, 깨진 암호 방식, 꺼 둔 인증서 확인은 겉으로는 잘 돌아서 뚫린 뒤에야 드러납니다.",
                fix: "난수는 secrets 나 운영체제의 것을, 비밀번호는 전용 해시(argon2, bcrypt)를 쓰고, 인증서 확인은 켜 두세요.",
                when: "비밀값을 만들며 random 이나 rand 를 쓸 때, 비밀값에 MD5 나 SHA-1 을 쓸 때, ECB 나 DES, verify=False, 디버그 모드 서버, mktemp. 파일 지문으로 쓰는 MD5 는 뺍니다. Math.random, java.util.Random 으로 만든 토큰, rejectUnauthorized: false, 빈 TrustManager, 문서 밖을 읽게 둔 XML 해석기(XXE)도 봅니다.",
                sources: &[cwe!(327, "깨진 암호 방식"), cwe!(338, "약한 난수"), cwe!(295, "인증서 확인 누락"), ("Python 공식 문서, secrets", "https://docs.python.org/3/library/secrets.html"), ("OWASP, XXE 막기", "https://cheatsheetseries.owasp.org/cheatsheets/XML_External_Entity_Prevention_Cheat_Sheet.html")],
            },
            IgnoredResult => &Rule {
                label: "실패를 확인하지 않음",
                group: "오류 처리",
                weight: [Full, Off, Low],
                why: "실패할 수 있는 일의 결과를 버립니다. 실패한 뒤의 코드는 있지도 않은 값을 믿고 돕니다.",
                fix: "돌려준 값을 확인하세요. realloc 은 다른 이름으로 받아 확인한 뒤에 바꾸세요. 약속(Promise)은 await 하거나 .catch 를 붙이세요.",
                when: "scanf, fread, recv, setuid 같은 함수의 결과를 버릴 때, p = realloc(p, …), assert 안에서 값을 바꿀 때, check 없는 subprocess.run 기다리지 않은 async 함수, forEach 에 넘긴 async 함수, 새 값을 돌려줄 뿐인 trim 같은 메서드, File.delete 와 mkdirs 의 결과를 버릴 때도 봅니다. void 를 붙인 것은 일부러 버린 것으로 봅니다.",
                sources: &[cwe!(252, "확인하지 않은 반환값"), NASA, CERT, ("Python 공식 문서, subprocess", "https://docs.python.org/3/library/subprocess.html"), ("typescript-eslint, no-floating-promises", "https://typescript-eslint.io/rules/no-floating-promises/"), CERTJAVA],
            },
            PanicPath => &Rule {
                label: "바깥 사정으로 멈추는 코드",
                group: "오류 처리",
                weight: [Full, Off, Low],
                why: "입력이나 파일, 통신이 어긋나면 unwrap 이 프로그램을 통째로 멈춥니다. 서버라면 요청 하나로 멈추게 할 수 있습니다.",
                fix: "? 로 오류를 올리고, 멈출지는 맨 위에서 정하세요.",
                when: "main 과 테스트가 아닌 함수에서 파일, 통신, 해석, 환경 변수의 결과에 unwrap 이나 expect 를 쓸 때. 잠금의 unwrap 은 뺍니다.",
                sources: &[("The Rust Book, panic! 을 쓸 때와 아닐 때", "https://doc.rust-lang.org/book/ch09-03-to-panic-or-not-to-panic.html"), cwe!(755, "예외 상황의 잘못된 처리")],
            },
            OddCondition => &Rule {
                label: "뜻과 다르게 도는 문장",
                group: "오류 처리",
                weight: [Full, Low, Full],
                why: "컴파일도 되고 돌기도 하지만 적은 사람의 뜻과 다릅니다. 눈으로 훑어서는 거의 보이지 않습니다.",
                fix: "비교인지 대입인지, 값인지 주소인지 확인하세요. 실수는 차이가 충분히 작은지로 견주세요.",
                when: "조건 안의 대입, if 바로 뒤의 세미콜론, 문자열 주소 비교, 양쪽이 같은 식, == 보다 늦게 묶이는 &, 0.1 처럼 정확히 적을 수 없는 실수와의 ==, 파이썬의 튜플 assert 와 글자에 쓴 is === NaN, 새로 만든 [] 와의 비교, 견주는 함수 없는 숫자 sort, 조건 안에서 부른 React 훅, 자바 문자열의 ==, equals 만 있고 hashCode 가 없는 클래스도 봅니다.",
                sources: &[cwe!(481, "비교 대신 대입"), CERT, CPP, JAVAOBJ, ("React, Rules of Hooks", "https://react.dev/reference/rules/rules-of-hooks")],
            },
            Fallthrough => &Rule {
                label: "빠진 break",
                group: "오류 처리",
                weight: [Full, Off, Full],
                why: "한 갈래를 마친 뒤 다음 갈래까지 이어서 돕니다. 일부러 그런 것인지 빠뜨린 것인지 코드만 보고는 알 수 없습니다.",
                fix: "break 를 넣거나, 일부러라면 [[fallthrough]] 나 주석으로 적으세요.",
                when: "내용이 있는 case 가 break, return 없이 다음 case 로 이어지고 표시도 없을 때",
                sources: &[LINUX_OLD, cwe!(484, "빠진 break"), CPP],
            },
            SharedDefault => &Rule {
                label: "호출끼리 나눠 쓰는 값",
                group: "오류 처리",
                weight: [Full, Off, Full],
                why: "기본값으로 둔 목록은 함수를 정의할 때 하나만 만들어집니다. 앞 호출이 넣은 것이 다음 호출에 남아 있습니다.",
                fix: "기본값을 None 으로 두고 함수 안에서 새로 만드세요.",
                when: "목록이나 사전인 기본값을 함수가 바꾸거나 밖에 넘길 때, 반복 변수를 나중에 읽는 lambda 를 간직할 때. 읽기만 하는 기본값은 뺍니다. fill([]) 로 채운 배열과, var 순번을 나중에 읽는 함수도 봅니다.",
                sources: &[PYFAQ, PYGUIDE],
            },
            LoopMutation => &Rule {
                label: "돌면서 바꾸는 목록",
                group: "오류 처리",
                weight: [Full, Off, Low],
                why: "돌고 있는 목록에 넣거나 빼면 원소를 건너뛰거나, C++ 에서는 이미 옮겨진 메모리를 읽습니다.",
                fix: "바꿀 것을 따로 모아 반복이 끝난 뒤에 바꾸거나, 복사본을 도세요. C++ 는 erase 가 돌려주는 반복자를 받으세요.",
                when: "for 로 도는 목록을 그 본문에서 넣거나 뺄 때. 바꾸자마자 반복을 떠나면 뺍니다. 자바와 코틀린의 목록·맵, 자바스크립트의 for…of 도 봅니다.",
                sources: &[cwe!(416, "해제 후 사용"), CPP, ("자바 공식 문서, ConcurrentModificationException", "https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/util/ConcurrentModificationException.html")],
            },
            LockOrder => &Rule {
                label: "엇갈리는 잠금 순서",
                group: "공유 상태",
                weight: [Full, Full, Low],
                why: "한쪽은 A 를 쥐고 B 를 기다리고, 다른 쪽은 B 를 쥐고 A 를 기다리면 둘 다 영원히 멈춥니다. 파일이 다르면 검토에서 보이지 않습니다.",
                fix: "잠그는 순서를 하나로 정해 적어 두세요. C++ 는 std::scoped_lock(a, b) 가 순서를 맞춰 줍니다.",
                when: "두 잠금을 서로 반대 순서로 잡는 함수가 있거나, 쥔 잠금을 부른 함수에서 다시 잡을 때. 호출을 3번까지 따라가고, 다시 잡아도 되는 잠금은 뺍니다. 잠금은 이름으로 구별합니다.",
                sources: &[cwe!(833, "교착 상태"), CPP],
            },
            LockHeld => &Rule {
                label: "잠근 채 오래 걸리는 일",
                group: "공유 상태",
                weight: [Full, Full, Low],
                why: "잠금을 쥔 채 쉬거나 통신을 기다립니다. 같은 잠금이 필요한 다른 스레드도 그동안 모두 섭니다.",
                fix: "필요한 값을 꺼내 잠금을 푼 다음에 오래 걸리는 일을 하세요.",
                when: "잠금 안에서 sleep, 통신, 다른 프로그램 실행을 할 때, Rust 의 표준 잠금을 쥔 채 .await 할 때 자바의 synchronized 와 코틀린의 withLock 도 봅니다.",
                sources: &[cwe!(667, "잘못된 잠금"), CPP],
            },
            HandlerWork => &Rule {
                label: "인터럽트 안에서 하면 안 되는 일",
                group: "공유 상태",
                weight: [Full, Low, Low],
                why: "신호나 인터럽트는 아무 순간에나 끼어듭니다. 마침 malloc 이나 printf 가 돌던 중이었다면 그 함수가 쥔 잠금을 다시 기다리며 멈춥니다.",
                fix: "처리 함수에서는 깃발만 세우고, 실제 일은 본래 흐름에서 하세요.",
                when: "신호나 인터럽트가 부르는 함수에서 호출 3번 안에 할당, 출력, 잠금, 기다림이 있을 때",
                sources: &[cwe!(364, "신호 처리기의 경쟁 상태"), CERT],
            },
            LoopWaste => &Rule {
                label: "반복마다 되풀이하는 같은 계산",
                group: "계산 비용",
                weight: [Off, Full, Off],
                why: "돌아도 답이 바뀌지 않는 계산이나 이름 찾기를 매번 합니다. 파이썬은 컴파일러가 밖으로 빼 주지 않습니다. 함수 밖의 겹친 반복은 함수 안보다 2.3~2.5배 느렸습니다 (파이썬 3.14 에서 직접 잰 값).",
                fix: "반복 앞에서 한 번 셈해 지역 변수에 담으세요. 큰 반복은 함수 안에 두세요.",
                when: "인자가 반복 안에서 바뀌지 않는 수학 함수, sorted, set 등, 겹친 반복에서 3번 넘게 찾는 a.b.c, 함수 밖에서 range() 로 겹쳐 도는 반복, 줄마다 부르는 std::endl, 정규식 컴파일(파이썬은 만든 것을 기억해 두므로 참고). if 안에 있는 것은 뺍니다. 자바와 코틀린의 정규식 컴파일과 Long 으로 하는 덧셈, 화면 크기 읽기와 모양 바꾸기를 번갈아 하는 것도 봅니다.",
                sources: &[cwe!(1050, "반복 안의 과한 자원 소비"), LLVM, ("regex 크레이트 문서", "https://docs.rs/regex/latest/regex/"), OWN, ("web.dev, 배치를 되풀이해 셈하지 않기", "https://web.dev/articles/avoid-large-complex-layouts-and-layout-thrashing")],
            },
            Quadratic => &Rule {
                label: "커질수록 제곱으로 느려짐",
                group: "계산 비용",
                weight: [Low, Full, Low],
                why: "한 바퀴마다 지금까지 모은 것을 다시 복사하거나 처음부터 훑습니다. 작은 시험 자료에서는 보이지 않다가 자료가 열 배가 되면 백 배 느려집니다.",
                fix: "모아 두었다가 끝에 한 번 합치고, 앞에서 빼는 것은 deque 로, 있는지 보는 것은 set 으로 바꾸세요.",
                when: "반복 안의 np.append, torch.cat, pd.concat, 문자열 덧붙이기, pop(0), 목록에 대한 in, 조건의 strlen, 앞에서 하는 erase 한 바퀴마다 펼쳐 복사하는 [...a, x], reduce 안의 펼치기, 모으면서 훑는 includes 와 contains, 자바와 코틀린의 문자열 += 도 봅니다.",
                sources: &[PYFAQ, ("NumPy, append", "https://numpy.org/doc/stable/reference/generated/numpy.append.html"), HINTS],
            },
            CopyCost => &Rule {
                label: "없어도 되는 복사",
                group: "계산 비용",
                weight: [Off, Full, Low],
                why: "읽기만 하는데 통째로 복사해 받습니다. 원소마다 메모리를 새로 잡기도 합니다.",
                fix: "const 참조로 받고, 개수를 알면 자리를 미리 잡으세요.",
                when: "C++ 에서 vector, map, string 을 값으로 받아 읽기만 할 때, 무거운 원소를 값으로 받으며 돌 때, Rust 에서 몇 개일지 아는 Vec 을 빈 채로 시작할 때 JSON 으로 바꿨다가 다시 읽는 복사도 봅니다.",
                sources: &[CPP, HINTS, RUSTPERF, ("MDN, structuredClone", "https://developer.mozilla.org/en-US/docs/Web/API/Window/structuredClone")],
            },
            PyScalar => &Rule {
                label: "파이썬이 하나씩 하는 셈",
                group: "계산 비용",
                weight: [Off, Full, Off],
                why: "배열의 원소를 인터프리터가 하나씩 꺼내 셈합니다. 같은 계산을 배열 전체로 하면 보통 수십 배 빠릅니다.",
                fix: "배열끼리 바로 셈하거나, 꼭 반복문이어야 하면 Numba 의 @njit 을 붙이세요.",
                when: "NumPy 배열이나 텐서로 아는 이름의 원소를 for 로 하나씩 셈할 때, iterrows, apply(axis=1), np.vectorize. @njit 이 붙은 함수는 뺍니다.",
                sources: &[NUMBA, ("NumPy, vectorize", "https://numpy.org/doc/stable/reference/generated/numpy.vectorize.html"), ("pandas, iterrows", "https://pandas.pydata.org/docs/reference/api/pandas.DataFrame.iterrows.html")],
            },
            WideStruct => &Rule {
                label: "큰 구조체에서 조금만 읽음",
                group: "캐시와 배치",
                weight: [Off, Full, Off],
                why: "캐시는 64바이트씩 읽어 옵니다. 구조체 배열을 돌며 필드 한둘만 쓰면 나머지는 자리만 차지하고 버려집니다.",
                fix: "자주 도는 필드만 따로 배열로 빼세요(SoA). 다 빼기 부담스러우면 자주 쓰는 것과 아닌 것 둘로만 나눠도 됩니다.",
                when: "가장 안쪽 반복이 구조체 배열에서 필드 2개 이하만 읽어 셈하는데, 구조체가 64바이트를 넘거나 필드가 12개 이상일 때",
                sources: &[CPP, HINTS, CUDA],
            },
            StructPadding => &Rule {
                label: "빈자리가 많은 구조체",
                group: "캐시와 배치",
                weight: [Off, Full, Low],
                why: "필드마다 맞춰야 할 주소가 있어 작은 것과 큰 것을 섞어 적으면 사이가 빕니다. 캐시 한 줄에 들어가는 개수가 줄어듭니다.",
                fix: "큰 필드부터 적으세요. 파일이나 통신으로 주고받는 구조체라면 순서를 바꾸면 안 됩니다.",
                when: "순서만 바꿔도 8바이트 이상, 12% 이상 줄어들 때. 배열로 쓰는 것이 보이면 한 단계 올립니다. 64비트 기준이고, 모르는 타입이 섞여 있으면 셈하지 않습니다. Rust 는 컴파일러가 순서를 바꿔 주므로 뺍니다.",
                sources: &[HINTS, CPP],
            },
            FalseSharing => &Rule {
                label: "캐시 줄을 두고 다투는 스레드",
                group: "캐시와 배치",
                weight: [Off, Full, Off],
                why: "서로 다른 변수라도 같은 64바이트 안에 있으면, 한 코어가 쓸 때마다 다른 코어의 캐시가 버려집니다. 스레드를 늘렸는데 더 느려지는 흔한 까닭입니다.",
                fix: "스레드마다 지역 변수에 모아 끝에 한 번만 적거나, alignas(64) 로 줄을 나누세요.",
                when: "스레드 번호로 고른 배열 칸을 반복 안에서 계속 쓸 때, 한 구조체에 붙어 있는 atomic 둘 이상을 같은 파일에서 바꿀 때. 실제로 함께 쓰이는지는 perf c2c 로 확인하세요.",
                sources: &[LINUX_CACHE, HINTS],
            },
            Alignment => &Rule {
                label: "맞지 않을 수 있는 주소",
                group: "캐시와 배치",
                weight: [Full, Full, Low],
                why: "바이트 버퍼의 아무 자리나 4나 8바이트 수로 바로 읽으면 어떤 기기에서는 죽고, 정렬이 필요한 SIMD 명령은 곧바로 죽습니다. 죽지 않아도 캐시 줄 둘에 걸쳐 느려집니다.",
                fix: "memcpy 로 옮겨 담으세요. 컴파일러가 명령 하나로 바꿔 줍니다. SIMD 는 alignas 로 맞추거나 loadu 를 쓰세요.",
                when: "정렬된 주소만 받는 _mm_load 계열에 배열의 중간 주소를 넘기는데 파일에 정렬을 맞추는 코드가 없을 때, char 나 uint8_t 버퍼를 더 넓은 포인터로 바꿀 때",
                sources: &[CERT, cwe!(704, "잘못된 형변환"), CUDA],
            },
            VectorBlock => &Rule {
                label: "벡터로 묶이지 않는 반복",
                group: "벡터와 GPU",
                weight: [Off, Full, Off],
                why: "CPU 는 한 번에 4개, 8개씩 셈할 수 있지만 이 반복은 그렇게 바꿀 수 없는 모양입니다.",
                fix: "실수 합은 #pragma omp simd reduction(+:s) 로 순서를 바꿔도 된다고 알리고, 상수에는 f 를 붙이세요. Rust 는 zip 이나 같은 길이로 자른 조각을 쓰세요.",
                when: "가장 안쪽 반복에서 실수를 한 변수에 더할 때, 앞 칸의 결과를 쓸 때, float 에 정확히 적을 수 없는 double 상수를 섞을 때, Rust 에서 여러 배열을 첨자로 읽을 때. -ffast-math 로 빌드한다면 실수 합은 무시하세요.",
                sources: &[LLVM_VEC, RUSTBOUNDS, NUMBA],
            },
            KernelCost => &Rule {
                label: "GPU 커널 안의 비싼 일",
                group: "벡터와 GPU",
                weight: [Off, Full, Off],
                why: "커널 안의 작은 낭비는 스레드 수만 개가 함께 치릅니다. 이웃한 스레드가 이웃한 주소를 읽어야 한 번에 묶여 옵니다.",
                fix: "상수에 f 를 붙이고, 첨자는 threadIdx.x 가 바로 옆 칸을 가리키게 놓고, 필드마다 배열을 따로 두세요.",
                when: "커널에서 float 에 double 상수를 섞을 때, threadIdx.x 에 폭을 곱해 읽을 때, 실행 중에 정해지는 수로 나눌 때(상수로 나누면 뺌), 구조체 배열의 필드를 읽을 때, printf 나 malloc 을 부를 때",
                sources: &[CUDA, ("CUDA Programming Guide, 커널 쓰기", "https://docs.nvidia.com/cuda/cuda-programming-guide/02-basics/writing-cuda-kernels.html")],
            },
            GpuHabit => &Rule {
                label: "GPU 를 놀리는 코드",
                group: "벡터와 GPU",
                weight: [Off, Full, Off],
                why: "GPU 가 셈하는 시간보다 자료를 기다리거나 옮기는 시간이 길어집니다.",
                fix: "텐서는 처음부터 GPU 에 만들고, 자료는 여러 일꾼이 미리 읽게 하고, 평가할 때는 기울기를 끄세요.",
                when: "CPU 에서 만들어 GPU 로 옮길 때, num_workers 없는 DataLoader, no_grad 없는 평가, loss 를 그대로 더할 때, 반복 안의 cudaMalloc 이나 cudaMemcpy, 고정 메모리가 아닌 것의 비동기 복사",
                sources: &[TORCH, CUDA, ("CUDA Programming Guide, 비동기 실행", "https://docs.nvidia.com/cuda/cuda-programming-guide/02-basics/asynchronous-execution.html")],
            },
            WildImport => &Rule {
                label: "무엇을 가져왔는지 모르는 import",
                group: "의존 구조",
                weight: [Low, Off, Full],
                why: "import * 는 이름이 어디서 왔는지 감춥니다. 두 모듈에 같은 이름이 있으면 나중 것이 조용히 덮습니다.",
                fix: "쓰는 이름만 적거나 모듈 이름을 붙여 쓰세요.",
                when: "파이썬 파일이 import * 를 쓸 때. 이름을 모아 내보내는 __init__.py 는 뺍니다. 자바와 코틀린의 import a.b.* 도 봅니다. import static 은 뺍니다.",
                sources: &[PEP8, PYGUIDE, JAVAGUIDE, KOTLINGUIDE],
            },
            FnShape => &Rule {
                label: "리눅스 기준을 넘는 함수",
                group: "책임 분리",
                weight: [Low, Off, Full],
                why: "리눅스 커널은 함수가 화면 한두 장에 들어오고, 지역 변수는 5~10개를 넘지 않고, 들여쓰기는 3단계를 넘지 않기를 바랍니다. 사람이 한 번에 붙들 수 있는 것이 일곱 가지쯤이기 때문입니다.",
                fix: "한 가지 일만 하도록 나누고, 나눈 함수에 하는 일이 드러나는 이름을 붙이세요.",
                when: "48줄(24줄 화면 두 장), 지역 변수 10개, 제어문 중첩 3단계 가운데 둘 이상을 넘을 때. 셋을 모두 넘으면 주의로 올립니다. 이미 복잡한 함수로 나온 것은 뺍니다.",
                sources: &[LINUX, LLVM],
            },
            BoolParams => &Rule {
                label: "뜻을 알 수 없는 참거짓 인자",
                group: "책임 분리",
                weight: [Low, Off, Full],
                why: "부르는 쪽에는 f(true, false, true) 만 보입니다. 순서를 바꿔 넣어도 컴파일러가 잡아 주지 못합니다.",
                fix: "리눅스 커널은 이럴 때 깃발 하나로 묶으라고 합니다. 이름 있는 enum 이나 옵션 구조체도 좋습니다.",
                when: "참거짓 인자가 3개 이상일 때 (앱의 기준). 이름을 붙여 부를 수 있는 파이썬과 코틀린은 뺍니다.",
                sources: &[LINUX, OWN],
            },
            NoDoc => &Rule {
                label: "설명 없는 공용 함수",
                group: "책임 분리",
                weight: [Low, Off, Full],
                why: "여러 파일이 기대는 함수인데 무엇을 약속하는지 적혀 있지 않습니다. 부르는 쪽마다 본문을 읽고 짐작합니다.",
                fix: "어떻게가 아니라 무엇을 하는지, 실패하면 무엇을 돌려주는지를 함수 위에 적으세요.",
                when: "다른 파일 5개 이상이 부르고, 인자가 3개 이상이거나 30줄을 넘는데 설명이 없을 때 (앱의 기준). 헤더의 선언에 있으면 있는 것으로 봅니다.",
                sources: &[LINUX, LLVM, OWN],
            },
            MacroTrap => &Rule {
                label: "함정이 있는 매크로",
                group: "C 언어의 습관",
                weight: [Full, Off, Full],
                why: "매크로는 함수처럼 보이지만 글자를 그대로 바꿔 넣습니다. 인자를 두 번 셈하거나, 부르는 함수를 몰래 떠나거나, 곱셈이 먼저 묶입니다.",
                fix: "inline 함수나 constexpr 로 바꾸세요. 매크로여야 한다면 인자와 전체를 괄호로 감싸고, 여러 문장은 do { … } while (0) 로 묶으세요.",
                when: "인자나 식을 괄호로 감싸지 않았을 때, 안에서 return 이나 goto 를 할 때, 여러 문장을 묶지 않았을 때, 인자를 두 번 쓸 때(참고)",
                sources: &[LINUX, CPP, CERT],
            },
            IfdefInBody => &Rule {
                label: "함수 안의 조건부 컴파일",
                group: "C 언어의 습관",
                weight: [Low, Off, Full],
                why: "켜는 조합마다 다른 함수가 됩니다. 흐름을 따라 읽기 어렵고, 꺼 둔 쪽은 깨져도 모릅니다.",
                fix: "리눅스 커널처럼, 다른 부분을 함수로 떼어 헤더에서 한 번만 고르고 .c 파일은 조건 없이 부르게 하세요.",
                when: "함수 하나에 #if 나 #ifdef 가 3번 이상일 때 (횟수는 앱의 기준)",
                sources: &[LINUX],
            },
            HeaderHygiene => &Rule {
                label: "헤더가 밖으로 흘리는 것",
                group: "C 언어의 습관",
                weight: [Low, Low, Full],
                why: "헤더에 적은 것은 끼워 넣는 모든 파일에 복사됩니다. 거기서 정의하면 링크가 깨지고, using namespace 는 남의 파일에서 이름이 겹치게 합니다.",
                fix: "헤더에는 선언만 두고 정의는 소스 파일로 옮기세요. 함수라면 inline 을 붙이세요.",
                when: "헤더에서 변수나 inline 아닌 함수를 정의할 때, using namespace, 두 번 끼워 넣기를 막는 표시가 없을 때, <iostream> 을 끼워 넣을 때",
                sources: &[CPP, LLVM],
            },
            HiddenPointer => &Rule {
                label: "이름 뒤에 숨은 포인터",
                group: "C 언어의 습관",
                weight: [Low, Off, Full],
                why: "typedef 로 가리면 복사인지 가리키는 것인지, 널일 수 있는지가 코드에서 보이지 않습니다.",
                fix: "struct foo *p 처럼 드러내 쓰세요. 안을 절대 보여 주지 않을 손잡이라면 그대로 두어도 됩니다.",
                when: "typedef 가 포인터에 이름을 붙일 때. 함수 포인터와 이름에 ptr, handle 처럼 포인터라고 적은 것은 뺍니다.",
                sources: &[LINUX, CURL],
            },
            JumpBack => &Rule {
                label: "뒤로 뛰는 goto",
                group: "C 언어의 습관",
                weight: [Low, Off, Full],
                why: "goto 로 만든 반복은 언제 끝나는지, 변수가 어떤 상태인지 따라가기 어렵습니다.",
                fix: "반복문으로 바꾸세요. 정리하러 앞으로 뛰는 goto 는 리눅스 커널도 권하는 방식이라 괜찮습니다.",
                when: "goto 가 자기보다 위에 있는 이름표로 갈 때",
                sources: &[CPP, NASA, LINUX],
            },
            RepeatedSwitch => &Rule {
                label: "여러 곳에서 되풀이하는 같은 갈래",
                group: "추상화 후보",
                weight: [Low, Off, Full],
                why: "같은 종류를 나누는 갈래가 함수마다 있습니다. 종류를 하나 더하려면 모두 찾아 고쳐야 하고, 하나를 빠뜨려도 조용합니다.",
                fix: "종류마다 다른 것을 표 하나나 가상 함수로 모으세요.",
                when: "이름표가 3개 이상이고 70% 이상 겹치는 갈래가 함수 3개 이상에 있을 때 (앱의 기준). 숫자나 글자 하나로 나누는 것과, 빠진 갈래를 컴파일러가 알려 주는 Rust 는 뺍니다.",
                sources: &[CPP, OWN],
            },
            MagicNumber => &Rule {
                label: "여러 곳에 적힌 같은 숫자",
                group: "추상화 후보",
                weight: [Low, Off, Full],
                why: "뜻을 적지 않은 같은 숫자가 흩어져 있습니다. 한 곳만 고치면 나머지와 어긋납니다.",
                fix: "이름 있는 상수 하나로 만들어 가져다 쓰세요.",
                when: "뜻있는 자리가 4개 이상인 숫자(1000 보다 크면 3개)가 파일 2개, 함수 3개 이상에 그대로 적혀 있을 때 (앱의 기준). 2의 거듭제곱, 연도, 표에 든 값은 뺍니다.",
                sources: &[CPP, cwe!(1106, "부족한 상수 사용"), OWN],
            },
            DeadComment => &Rule {
                label: "주석으로 남은 코드",
                group: "안 쓰는 것",
                weight: [Off, Off, Full],
                why: "언제 왜 껐는지 알 수 없고 고쳐지지도 않습니다. 검색에는 걸려 산 코드와 헷갈립니다.",
                fix: "지우세요. 옛 코드는 git 이력에 있습니다.",
                when: "이어진 주석에서 코드로 보이는 줄이 5줄 이상이고 60% 를 넘을 때 (앱의 기준). 문서 주석의 예제는 뺍니다.",
                sources: &[REVIEW, OWN],
            },
            DebtNote => &Rule {
                label: "고치기로 하고 남긴 표시",
                group: "안 쓰는 것",
                weight: [Low, Off, Full],
                why: "적은 사람이 스스로 문제라고 말한 자리입니다. 버그가 여기서 나올 때가 많습니다.",
                fix: "지금 고치거나, 언제 무엇이 되면 고칠지를 이슈로 옮기세요.",
                when: "파일에 FIXME, HACK, XXX 가 있거나 TODO 가 3개 이상일 때 까닭을 적지 않은 @ts-ignore 와 @ts-nocheck 도 봅니다.",
                sources: &[cwe!(546, "의심스러운 주석"), PYGUIDE, TSGUIDE],
            },
            Passthrough => &Rule {
                label: "단순 전달 함수",
                group: "추상화 후보",
                weight: [Off, Off, Full],
                why: "받은 인자를 그대로 넘기기만 합니다. 필요하지 않은 층은 읽을 거리만 늘립니다.",
                fix: "직접 부르세요. 바깥에 내보이는 경계로 일부러 둔 것이라면 그대로 두면 됩니다.",
                when: "본문이 같은 인자로 부르는 호출 하나뿐일 때",
                sources: &[REVIEW],
            },
            DeadCode => &Rule {
                label: "참조 없는 코드",
                group: "안 쓰는 것",
                weight: [Low, Off, Full],
                why: "아무도 부르지 않는 코드도 읽고 고치고 검토해야 합니다.",
                fix: "지우세요. 밖에 공개하는 API 라면 무시해도 됩니다.",
                when: "이름이 프로젝트 어디에도 나오지 않을 때 밖의 클래스를 물려받은 자바·코틀린 클래스는 설정 파일이 부를 수 있어 뺍니다.",
                sources: &[cwe!(561, "죽은 코드")],
            },
            UnusedResource => &Rule {
                label: "참조 없는 리소스",
                group: "안 쓰는 것",
                weight: [Off, Off, Full],
                why: "코드나 문서에서 경로를 찾지 못한 파일입니다.",
                fix: "지우거나, 실행 중에 이름을 조합해 읽는 파일이면 무시하세요.",
                when: "이미지나 미디어 파일의 경로가 어디에도 나오지 않을 때",
                sources: &[OWN],
            },
        }
    }

    /// 파일마다 하나로 묶어 보일 항목. 하나하나가 급하지 않은 습관에 가까운 것들이다.
    pub fn by_file(self) -> bool {
        use IssueKind::*;
        matches!(self, UnsafeNoReason | MacroTrap | HeaderHygiene | HiddenPointer | DeadComment | DebtNote | WildImport | HardSecret)
    }

    pub fn group(self) -> &'static str {
        self.rule().group
    }

    pub fn label(self) -> &'static str {
        self.rule().label
    }

    /// 기본 단계 s 를 목표마다의 단계로 바꾼다.
    pub fn sev(self, s: u8) -> [u8; 3] {
        self.rule().weight.map(|w| match w {
            Off => 0,
            Low => s.min(1),
            Full => s,
        })
    }

    pub fn shown(self, g: Goal) -> bool {
        self.rule().weight[g as usize] != Off
    }
}
