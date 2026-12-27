# CodeMap

C, C++, CUDA, Rust, Python, TypeScript·JavaScript, Java, Kotlin 프로젝트의 의존 구조를 그리고, 구조 문제를 찾아 주는 macOS 앱입니다.

- 빌드: `./build-app.sh` 를 실행하면 `dist/CodeMap.app` 이 생깁니다. `--install` 을 붙이면 `~/Applications` 에도 복사합니다.
- 글로만 보기: `dist/CodeMap.app/Contents/MacOS/CodeMap --report <폴더> --goal safe|fast|maintain`
- 경고마다 줄 번호까지 보기: 위 명령에 `--lines`
- 테스트: `cargo test --profile quick`

## 경고가 잘 맞는지 확인하기

`samples/` 에 일부러 문제를 넣은 코드(`bad_*`)와, 비슷해 보이지만 맞는 코드(`ok_*`)가 있습니다.

- 앱에서 `samples` 폴더를 열고 경고를 누르면 오른쪽에 그 줄이 나옵니다. 줄 끝에 적힌 `기대: 항목이름` 과 같으면 맞게 찾은 것입니다.
- 한 번에 채점하려면 `dist/CodeMap.app/Contents/MacOS/CodeMap --check samples` 를 실행합니다. 항목마다 맞힘, 놓침, 오탐을 셉니다.
- 직접 만든 폴더도 됩니다. 문제가 있는 줄 끝에 `// 기대: NullDeref` 나 `# 기대: 커질수록 제곱으로 느려짐` 처럼 적으세요. 표시가 없는 줄에 경고가 나오면 오탐으로 셉니다.
- 아직 못 찾는 것은 `한계: 항목이름` 으로 적어 둡니다 (`limits.*`). 점수에는 넣지 않습니다.
- 순환, 죽은 코드처럼 폴더 전체를 봐야 하는 구조 항목은 채점하지 않습니다.

경고는 코드를 돌리지 않고 읽기만 해서 내는 것이라, 확인할 곳을 알려 주는 것이지 버그라는 증명은 아닙니다.
함수 하나 안의 흐름을 주로 보고, 다른 함수를 거친 해제나 같은 메모리를 가리키는 다른 이름은 따라가지 못합니다.

## TypeScript, Java, Kotlin 에서 알아 둘 것

- `.ts .tsx .mts .cts .js .jsx .mjs .cjs .java .kt .kts` 를 읽습니다. JavaScript 는 TypeScript 와 같은 규칙으로 봅니다.
- `import` 는 상대 경로, `tsconfig.json` 의 `paths`·`baseUrl`, 한 저장소에 든 다른 패키지까지 따라갑니다. `extends` 는 따로 읽지 않지만 위쪽 폴더의 tsconfig 에 적힌 `paths` 는 함께 봅니다. `node_modules` 안은 보지 않습니다.
- 자바와 코틀린은 서로의 클래스를 부르는 것까지 이어집니다.
- `node_modules`, `dist`, `build`, 최소화한 `.min.js` 처럼 만들어진 파일은 보지 않습니다.
- 타입을 추론해야 아는 것은 이름으로 짐작해 `추정` 으로 표시하거나 잇지 않습니다.

## 구조

| 파일 | 하는 일 |
|---|---|
| `files.rs` | 분석하는 폴더의 파일을 안전하게 엶 |
| `scan.rs`, `parse/` | 파일을 찾고, 파일마다 요소와 신호를 읽음 |
| `parse/checks/` | 함수 안의 결함을 찾음. `c*.rs` 는 C, C++, CUDA, `py*.rs` 는 Python, `rs.rs` 는 Rust, `ts.rs` 는 TypeScript·JavaScript, `java.rs`·`kotlin.rs` 와 둘이 함께 쓰는 `jvm.rs` |
| `resolve.rs`, `resolve/` | 이름을 실제 정의에 이음. tsconfig 의 `paths` 와 작업공간 패키지는 `resolve/ts.rs`, 자바·코틀린 패키지는 `resolve/jvm.rs` |
| `diagnose.rs`, `rules.rs` | 구조 문제를 찾음. 항목마다의 이유, 기준, 출처는 `rules.rs` |
| `check.rs` | `samples/` 채점 |
| `analyze.rs`, `live.rs`, `watch.rs` | 파일별 결과를 간직하고, 바뀐 파일만 다시 읽음 |
| `changes.rs` | 기준점과 견줌 |
| `app.rs`, `canvas.rs`, `layout.rs` | 상태, 그래프, 배치 |
| `right.rs`, `code.rs`, `syntax.rs` | 오른쪽 코드 화면. 경고마다 어떤 줄을 띄울지는 `code.rs` |
| `options.rs`, `settings.rs` | 설정 창, 폴더 숨기기, 아래쪽 단축키 띠 |

## 남이 만든 폴더를 열 때

코드를 실행하지 않고 읽기만 하며, 일부러 망가뜨린 폴더를 열어도 앱이 죽거나 멈추지 않도록 한도를 둡니다.

- 링크는 따라가지 않고, 보통 파일만 엽니다. 무시 규칙을 읽을 수 없는 폴더는 건너뜁니다.
- 2MB 가 넘거나 3000단계보다 깊게 중첩된 소스는 구조를 읽지 않습니다. 함수 하나가 수만 줄이면 일부 검사를 건너뛰고, 왼쪽 경고 목록 위에 그 수를 적습니다.
- git 은 이력을 읽는 데만 쓰고, 저장소 설정에 적힌 명령이나 내려받기는 막습니다. 15초가 넘으면 이력 없이 봅니다.
- 두 번 눌러 열 때 글은 편집기로, 그림·소리·영상·PDF 는 보는 앱으로 엽니다. 나머지는 Finder 에서 보이기만 하고 실행하지 않습니다.

`cargo test --profile quick` 에 이것들을 확인하는 시험이 들어 있습니다. `FUZZ=200`(망가진 파일, 아무렇게나 고치기)이나 `MONKEY=40`(화면을 아무 데나 누르기)을 앞에 붙이면 더 오래 돌립니다.

분석하는 폴더에는 아무것도 쓰지 않습니다. 설정은 `~/Library/Application Support/CodeMap/` 에 있습니다.
갱신이 얼마나 걸리는지 보려면 `CODEMAP_TRACE=1` 로 실행하세요.

## 라이선스

[MIT](LICENSE)
