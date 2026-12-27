// 컴파일은 되지만 멈추거나 느려지는 Rust 코드
use regex::Regex;
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;
use std::time::Duration;

pub struct Stats {
    reads: AtomicU64,
    writes: AtomicU64, // 기대: FalseSharing
}

pub struct Shared {
    users: Mutex<Vec<String>>,
    log: Mutex<Vec<String>>,
}

pub fn port(text: &str) -> u16 {
    text.trim().parse().unwrap() // 기대: PanicPath
}

pub fn config(path: &str) -> String {
    std::fs::read_to_string(path).expect("설정") // 기대: PanicPath
}

pub fn first(v: &[u32]) -> u32 {
    unsafe { *v.get_unchecked(0) } // 기대: UnsafeNoReason
}

pub fn header(buf: &[u8]) -> u32 {
    // SAFETY: 길이는 부르는 쪽이 확인했다.
    unsafe { *(buf.as_ptr() as *const u32) } // 기대: Alignment
}

pub fn frame_len(body: &[u8]) -> u16 {
    body.len() as u16 // 기대: SizeMath
}

pub fn matches(lines: &[String]) -> usize {
    let mut n = 0;
    for l in lines {
        let re = Regex::new(r"\d+").unwrap(); // 기대: LoopWaste
        n += re.is_match(l) as usize;
    }
    n
}

pub fn add(a: &[f32], b: &[f32], out: &mut [f32]) {
    for i in 0..out.len() { // 기대: VectorBlock
        out[i] = a[i] + b[i];
    }
}

pub fn squares(n: usize) -> Vec<u64> {
    let mut v = Vec::new(); // 기대: CopyCost
    for i in 0..n {
        v.push((i * i) as u64);
    }
    v
}

pub fn unique(items: &[u32]) -> Vec<u32> {
    let mut seen: Vec<u32> = Vec::new();
    for x in items {
        if !seen.contains(x) { // 기대: Quadratic
            seen.push(*x);
        }
    }
    seen
}

pub fn letters(s: &str) -> usize {
    let mut n = 0;
    for i in 0..s.len() {
        if s.chars().nth(i) == Some('a') { // 기대: Quadratic
            n += 1;
        }
    }
    n
}

impl Stats {
    pub fn hit(&self) {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.writes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Shared {
    pub fn join(&self, name: &str) {
        let mut users = self.users.lock().unwrap();
        let mut log = self.log.lock().unwrap(); // 기대: LockOrder
        users.push(name.into());
        log.push(name.into());
    }

    pub fn rotate(&self) {
        let mut log = self.log.lock().unwrap();
        let users = self.users.lock().unwrap(); // 기대: LockOrder
        log.truncate(users.len());
    }

    pub fn nap(&self) {
        let users = self.users.lock().unwrap();
        std::thread::sleep(Duration::from_secs(1)); // 기대: LockHeld
        println!("{}", users.len());
    }
}

pub fn draw(fill: bool, border: bool, shadow: bool) -> u8 { // 기대: BoolParams
    fill as u8 + border as u8 + shadow as u8
}
