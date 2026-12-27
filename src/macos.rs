//! macOS 프레임워크를 직접 부르는 얇은 층: 이미지 축소판, 시스템 글꼴, 메모리 반환.
use std::ffi::{c_int, c_void};
use std::path::Path;

type Ref = *const c_void;

#[repr(C)]
struct CGRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: Ref;
    static kCFBooleanFalse: Ref;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFURLCreateFromFileSystemRepresentation(a: Ref, buf: *const u8, len: isize, dir: u8) -> Ref;
    fn CFNumberCreate(a: Ref, ty: isize, v: *const c_void) -> Ref;
    fn CFDictionaryCreate(a: Ref, k: *const Ref, v: *const Ref, n: isize, kc: *const c_void, vc: *const c_void) -> Ref;
    fn CFRelease(r: Ref);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
    static kCGImageSourceShouldCache: Ref;
    fn CGImageSourceCreateWithURL(url: Ref, opt: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(src: Ref, i: usize, opt: Ref) -> Ref;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(i: Ref) -> usize;
    fn CGImageGetHeight(i: Ref) -> usize;
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGBitmapContextCreate(d: *mut c_void, w: usize, h: usize, bpc: usize, bpr: usize, cs: Ref, info: u32) -> Ref;
    fn CGContextDrawImage(c: Ref, r: CGRect, i: Ref);
}

unsafe extern "C" {
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buf: *mut c_void) -> c_int;
    fn getpid() -> c_int;
    fn pthread_set_qos_class_self_np(class: u32, rel: c_int) -> c_int;
}

/// 지금 스레드를 낮은 우선순위로 돌린다. 애플 실리콘에서는 주로 효율 코어를 쓴다.
pub fn lower_priority() {
    // 0x11 = QOS_CLASS_UTILITY
    unsafe {
        pthread_set_qos_class_self_np(0x11, 0);
    }
}

/// 잡은 CF 객체를 범위가 끝날 때 놓는다.
struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}
fn owned(r: Ref) -> Option<Owned> {
    (!r.is_null()).then_some(Owned(r))
}

/// 긴 변이 max 이하인 축소판. (너비, 높이, 알파가 곱해진 RGBA)
/// 원본을 통째로 풀지 않아 큰 사진도 메모리를 적게 쓴다.
pub fn thumbnail(path: &Path, max: i64) -> Option<(usize, usize, Vec<u8>)> {
    use std::os::unix::ffi::OsStrExt;
    let b = path.as_os_str().as_bytes();
    unsafe {
        let url = owned(CFURLCreateFromFileSystemRepresentation(std::ptr::null(), b.as_ptr(), b.len() as isize, 0))?;
        let src = owned(CGImageSourceCreateWithURL(url.0, std::ptr::null()))?;
        // 4 = kCFNumberSInt64Type
        let num = owned(CFNumberCreate(std::ptr::null(), 4, &max as *const i64 as *const c_void))?;
        let keys = [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
            kCGImageSourceShouldCache,
        ];
        let vals = [kCFBooleanTrue, kCFBooleanTrue, num.0, kCFBooleanFalse];
        let opt = owned(CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            4,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        ))?;
        let img = owned(CGImageSourceCreateThumbnailAtIndex(src.0, 0, opt.0))?;
        let (w, h) = (CGImageGetWidth(img.0), CGImageGetHeight(img.0));
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        let mut px = vec![0u8; w * h * 4];
        let cs = owned(CGColorSpaceCreateDeviceRGB())?;
        // 1 = kCGImageAlphaPremultipliedLast
        let ctx = owned(CGBitmapContextCreate(px.as_mut_ptr().cast(), w, h, 8, w * 4, cs.0, 1))?;
        CGContextDrawImage(ctx.0, CGRect { x: 0.0, y: 0.0, w: w as f64, h: h as f64 }, img.0);
        drop(ctx);
        Some((w, h, px))
    }
}

/// 분석에 쓰고 비운 메모리를 운영체제에 돌려준다.
pub fn release_free_memory() {
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

/// 활성 상태 보기의 "메모리" 값과 같은 수치 (바이트)
pub fn memory_footprint() -> u64 {
    // rusage_info_v0: uuid 16바이트 뒤로 u64 필드가 이어지고 ri_phys_footprint 는 8번째다.
    let mut buf = [0u64; 64];
    unsafe {
        if proc_pid_rusage(getpid(), 0, buf.as_mut_ptr().cast()) != 0 {
            return 0;
        }
    }
    buf[2 + 7]
}

/// 글꼴 파일을 메모리에 복사하지 않고 매핑한다. 실제로 읽은 쪽만 올라온다.
pub fn map_font(path: &str) -> Option<&'static [u8]> {
    let f = std::fs::File::open(path).ok()?;
    let m = unsafe { memmap2::Mmap::map(&f).ok()? };
    Some(Box::leak(Box::new(m)))
}
