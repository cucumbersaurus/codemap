// 실패나 초기화를 놓치기 쉬운 Rust 코드
use std::io::Read;
use std::mem::MaybeUninit;
use std::net::TcpStream;

pub fn pull(stream: &mut TcpStream) -> Vec<u8> {
    let mut buf = vec![0u8; 512];
    let n = stream.read(&mut buf).unwrap(); // 기대: PanicPath
    buf.truncate(n);
    buf
}

pub fn ids(rows: &[(u32, u32)]) -> Vec<u32> {
    let mut out = Vec::new(); // 기대: CopyCost
    for r in rows {
        out.push(r.0);
    }
    out
}

pub fn blank() -> u64 {
    let slot = MaybeUninit::<u64>::uninit();
    // SAFETY: 아무 값이나 괜찮다고 여겼다 (틀린 생각)
    unsafe { slot.assume_init() } // 기대: Uninit
}
