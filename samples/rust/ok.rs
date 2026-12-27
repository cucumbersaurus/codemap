// bad.rs 의 문제를 고친 코드
use std::collections::HashSet;
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;

#[repr(align(64))]
pub struct Padded(AtomicU64);

pub struct SplitStats {
    reads: Padded,
    writes: Padded,
}

pub struct Room {
    users: Mutex<Vec<String>>,
    log: Mutex<Vec<String>>,
}

pub fn parse_port(text: &str) -> Result<u16, std::num::ParseIntError> {
    text.trim().parse()
}

pub fn first_known(v: &[u32]) -> u32 {
    assert!(!v.is_empty());
    // SAFETY: 바로 위에서 비어 있지 않음을 확인했다.
    unsafe { *v.get_unchecked(0) }
}

pub fn read_header(buf: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*buf)
}

pub fn frame_size(body: &[u8]) -> Option<u16> {
    u16::try_from(body.len()).ok()
}

pub fn add_all(a: &[f32], b: &[f32], out: &mut [f32]) {
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        *o = x + y;
    }
}

pub fn add_sliced(a: &[f32], b: &[f32], out: &mut [f32]) {
    let n = out.len();
    let a = &a[..n];
    let b = &b[..n];
    for i in 0..n {
        out[i] = a[i] + b[i];
    }
}

pub fn square_list(n: usize) -> Vec<u64> {
    (0..n).map(|i| (i * i) as u64).collect()
}

pub fn evens(items: &[u32]) -> Vec<u32> {
    let mut v = Vec::new();
    for x in items {
        if x % 2 == 0 {
            v.push(*x);
        }
    }
    v
}

pub fn unique_set(items: &[u32]) -> usize {
    let mut seen = HashSet::new();
    for x in items {
        seen.insert(*x);
    }
    seen.len()
}

impl Room {
    pub fn enter(&self, name: &str) {
        self.users.lock().unwrap().push(name.into());
        self.log.lock().unwrap().push(name.into());
    }

    pub fn trim(&self) {
        let mut log = self.log.lock().unwrap();
        log.truncate(10);
        drop(log);
        let mut users = self.users.lock().unwrap();
        users.truncate(10);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses() {
        assert_eq!(super::parse_port("80").unwrap(), "80".parse::<u16>().unwrap());
    }
}
