//! (0.18.2) Large pieces of memory go back to the system the moment they are free. macOS' own allocator keeps freed ones for later, and they
//! count as Tern's: opening a 20 MB file left 50 MB more in use, ten keys in a line of 5 MB left 500 MB. Everything under 1 MB, and all of
//! it on Linux (whose allocator does this itself), is the system's allocator as before.
use std::alloc::{GlobalAlloc, Layout, System};
pub struct Tern;
/// From this size on.
const LARGE: usize = 1 << 20;
const PAGE: usize = 16 << 10;
fn large(size: usize, align: usize) -> bool { size >= LARGE && align <= PAGE }
fn whole(size: usize) -> usize { size.div_ceil(PAGE) * PAGE }
unsafe fn map(size: usize) -> *mut u8 { let p = unsafe { libc::mmap(std::ptr::null_mut(), whole(size), libc::PROT_READ | libc::PROT_WRITE, libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0) }; if p == libc::MAP_FAILED { std::ptr::null_mut() } else { p.cast() } }
// SAFETY: a piece is `large` by the layout it was asked for with, which every call for it gives again; so it is always given back the way it came.
unsafe impl GlobalAlloc for Tern {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { unsafe { if large(l.size(), l.align()) { map(l.size()) } else { System.alloc(l) } } }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 { unsafe { if large(l.size(), l.align()) { map(l.size()) } else { System.alloc_zeroed(l) } } }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { unsafe { if large(l.size(), l.align()) { libc::munmap(p.cast(), whole(l.size())); } else { System.dealloc(p, l) } } }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        unsafe {
            match (large(l.size(), l.align()), large(size, l.align())) {
                (false, false) => System.realloc(p, l, size),
                (true, true) if whole(size) <= whole(l.size()) => { let (a, b) = (whole(size), whole(l.size())); if a < b { libc::munmap(p.add(a).cast(), b - a); } p }
                _ => { let n = self.alloc(Layout::from_size_align_unchecked(size, l.align())); if !n.is_null() { std::ptr::copy_nonoverlapping(p, n, l.size().min(size)); self.dealloc(p, l); } n }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Over the border in both directions, what was written stays; and freed memory is not Tern's any more.
    #[test]
    fn large_pieces_grow_shrink_and_go_back() {
        // (it measures a whole process: one of its own, not the one other tests run in)
        if std::env::var_os("TERN_TEST_ALONE").is_none() {
            let o = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "--test-threads=1", "core::mem::tests::large_pieces_grow_shrink_and_go_back"]).env("TERN_TEST_ALONE", "1").output().unwrap();
            let said = String::from_utf8_lossy(&o.stdout); assert!(o.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&o.stderr)); return
        }
        let mut v: Vec<u8> = vec![]; for i in 0..3_000_000u32 { v.push(i as u8); } v.truncate(1_500_000); v.shrink_to_fit(); assert!(v.iter().enumerate().all(|(i, b)| *b == i as u8));
        v.truncate(900_000); v.shrink_to_fit(); v.reserve_exact(4_000_000); assert!(v.iter().enumerate().all(|(i, b)| *b == i as u8)); assert!(vec![0u8; 9 << 20].iter().all(|b| *b == 0));
        let used = || unsafe { let mut r: libc::rusage_info_v4 = std::mem::zeroed(); libc::proc_pid_rusage(libc::getpid(), 4, (&raw mut r).cast()); r.ri_phys_footprint >> 20 };
        let was = used(); for _ in 0..20 { std::hint::black_box(vec![1u8; 20 << 20]); } assert!(used() < was + 10, "{} → {}", was, used());
    }
}
