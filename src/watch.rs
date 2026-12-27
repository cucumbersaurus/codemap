//! 폴더의 변경 알림을 받는다. macOS 의 FSEvents 를 쓰므로 폴더에 아무것도 쓰지 않고,
//! 바뀐 것이 없으면 깨어나지도 않는다.
use std::ffi::{CStr, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

type Ref = *const c_void;
type Callback = extern "C" fn(Ref, *mut c_void, usize, *const *const c_char, *const u32, *const u64);

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: Ref,
    release: Ref,
    describe: Ref,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFArrayCreate(a: Ref, v: *const Ref, n: isize, cb: *const c_void) -> Ref;
    fn CFStringCreateWithBytes(a: Ref, b: *const u8, n: isize, enc: u32, ext: u8) -> Ref;
    fn CFRelease(r: Ref);
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventsGetCurrentEventId() -> u64;
    fn FSEventStreamCreate(a: Ref, cb: Callback, cx: *const Context, paths: Ref, since: u64, latency: f64, flags: u32) -> Ref;
    fn FSEventStreamSetDispatchQueue(s: Ref, q: Ref);
    fn FSEventStreamSetExclusionPaths(s: Ref, paths: Ref) -> u8;
    fn FSEventStreamStart(s: Ref) -> u8;
    fn FSEventStreamStop(s: Ref);
    fn FSEventStreamInvalidate(s: Ref);
    fn FSEventStreamRelease(s: Ref);
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: Ref) -> Ref;
    fn dispatch_sync_f(q: Ref, cx: *mut c_void, f: extern "C" fn(*mut c_void));
    fn dispatch_release(q: Ref);
}

const NO_DEFER: u32 = 0x2;
const WATCH_ROOT: u32 = 0x4;
const FILE_EVENTS: u32 = 0x10;
/// 알림이 너무 많아 일부를 잃었거나 루트가 바뀐 경우
const RESCAN: u32 = 0x1 | 0x2 | 0x4 | 0x20;

/// 바뀐 경로와, 전부 다시 훑어야 하는지
pub type Batch = (Vec<PathBuf>, bool);
type Sink = Box<dyn Fn(Batch) + Send>;

pub struct Watcher {
    stream: Ref,
    queue: Ref,
    sink: *mut Sink,
}

// 스트림은 만든 스레드에 묶이지 않는다. 알림은 queue 하나에서만 온다.
unsafe impl Send for Watcher {}

extern "C" fn on_event(_: Ref, info: *mut c_void, n: usize, paths: *const *const c_char, flags: *const u32, _: *const u64) {
    let sink = unsafe { &*(info as *const Sink) };
    let mut out = Vec::with_capacity(n);
    let mut rescan = false;
    for i in 0..n {
        let (p, f) = unsafe { (CStr::from_ptr(*paths.add(i)), *flags.add(i)) };
        rescan |= f & RESCAN != 0;
        out.push(PathBuf::from(std::ffi::OsStr::from_bytes(p.to_bytes())));
    }
    sink((out, rescan));
}

fn cf_paths(paths: &[PathBuf]) -> Ref {
    unsafe {
        let v: Vec<Ref> = paths
            .iter()
            .map(|p| p.as_os_str().as_bytes())
            // 0x08000100 = kCFStringEncodingUTF8
            .map(|b| CFStringCreateWithBytes(std::ptr::null(), b.as_ptr(), b.len() as isize, 0x0800_0100, 0))
            .filter(|r| !r.is_null())
            .collect();
        let a = CFArrayCreate(std::ptr::null(), v.as_ptr(), v.len() as isize, &raw const kCFTypeArrayCallBacks);
        v.into_iter().for_each(|r| CFRelease(r));
        a
    }
}

impl Watcher {
    /// paths 아래의 변경을 latency 초 동안 모아 sink 로 보낸다. skip 아래의 변경은 커널이 걸러 낸다.
    pub fn new(paths: &[PathBuf], skip: &[PathBuf], since: u64, latency: f64, sink: impl Fn(Batch) + Send + 'static) -> Option<Watcher> {
        let sink: *mut Sink = Box::into_raw(Box::new(Box::new(sink)));
        unsafe {
            let cx = Context {
                version: 0,
                info: sink.cast(),
                retain: std::ptr::null(),
                release: std::ptr::null(),
                describe: std::ptr::null(),
            };
            let list = cf_paths(paths);
            let stream = FSEventStreamCreate(std::ptr::null(), on_event, &cx, list, since, latency, NO_DEFER | WATCH_ROOT | FILE_EVENTS);
            CFRelease(list);
            if stream.is_null() {
                drop(Box::from_raw(sink));
                return None;
            }
            // FSEvents 가 받는 제외 경로는 8개까지다.
            let skip = &skip[..skip.len().min(8)];
            if !skip.is_empty() {
                let list = cf_paths(skip);
                FSEventStreamSetExclusionPaths(stream, list);
                CFRelease(list);
            }
            let queue = dispatch_queue_create(c"codemap.watch".as_ptr(), std::ptr::null());
            FSEventStreamSetDispatchQueue(stream, queue);
            let w = Watcher { stream, queue, sink };
            // 실패하면 w 가 버려지면서 정리된다.
            (FSEventStreamStart(stream) != 0).then_some(w)
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        extern "C" fn nothing(_: *mut c_void) {}
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            FSEventStreamRelease(self.stream);
            // 이미 돌고 있던 알림 처리가 끝난 뒤에 sink 를 버린다.
            dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.sink));
        }
    }
}

/// 지금까지의 마지막 알림 번호. 이 번호를 넘기면 그 뒤에 바뀐 것부터 받는다.
pub fn now() -> u64 {
    unsafe { FSEventsGetCurrentEventId() }
}

/// 분석에서 빠졌고 변경이 잦은 폴더
pub fn noisy(root: &Path, known: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    ["target", "node_modules", ".venv", "venv", ".git/objects", "wandb", ".mypy_cache", "DerivedData"]
        .iter()
        // 이름이 같아도 프로젝트의 소스 폴더면 지켜본다.
        .filter(|d| !known(d))
        .map(|d| root.join(d))
        .filter(|d| d.is_dir())
        .collect()
}
