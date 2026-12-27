// bad_subtle.rs 를 고친 코드
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::net::TcpStream;

pub fn pull(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; 512];
    let n = stream.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

pub fn ids(rows: &[(u32, u32)]) -> Vec<u32> {
    rows.iter().map(|r| r.0).collect()
}

// 몇 개를 담을지 미리 알 수 없다
pub fn large(rows: &[(u32, u32)]) -> Vec<u32> {
    let mut out = Vec::new();
    for r in rows {
        if r.1 < 10 {
            continue;
        }
        out.push(r.0);
    }
    out
}

pub fn filled() -> u64 {
    let mut slot = MaybeUninit::<u64>::uninit();
    slot.write(7);
    // SAFETY: 바로 위에서 채웠다
    unsafe { slot.assume_init() }
}
