//! page_pool.rs — backing store for `XMemAllocatePhysicalPages` (module `alloc_shim`).
//!
//! MEASURED (run pid 30780): the image calls
//!   `XMemAllocatePhysicalPages(flags=0x280, *count=0x2c60, pages_out)`
//! i.e. 11360 pages of 64 KiB ≈ 727 MB in one call, and then asserts `result == 1`.
//! Refusing the call is honest but fatal: the image does not branch on failure.
//!
//! Model (PRECEDENT: how a working third-party layer does it, rewritten here):
//!   * one pagefile-backed **section** per allocation, `n * 64 KiB`;
//!   * page numbers count 4 KiB frames, so a 64 KiB page's number is a multiple of 16 —
//!     the image keeps `number >> 4` in 21 bits and rebuilds it with `<< 4`;
//!   * a table from page number to (section, index), so a later `XMemMapPhysicalPages`
//!     can map the same page at a virtual address without copying.
//!
//! Why a section and not `VirtualAlloc`: only a section view can appear at more than one
//! virtual address. Copying would give the image a different memory model than the console
//! and would silently diverge as soon as a page is written through two views.
//!
//! What is NOT implemented here: mapping. `XMemMapPhysicalPages` still answers "failure"
//! and is the next step. Allocation alone is enough to pass the current assert.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;

pub const PAGE: usize = 0x1_0000;
/// 64 KiB = 16 frames of 4 KiB. Page numbers are frame numbers.
pub const FRAMES: usize = PAGE >> 12;
/// 21-bit `number >> 4` in the image bounds the table; keep well inside it.
const MAX_PAGE_NUMBER: usize = 1 << 24;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: *mut c_void,
        attributes: *const c_void,
        protect: u32,
        max_high: u32,
        max_low: u32,
        name: *const u16,
    ) -> *mut c_void;
    fn GetLastError() -> u32;
}

const PAGE_READWRITE: u32 = 0x04;
const INVALID_HANDLE_VALUE: *mut c_void = usize::MAX as *mut c_void;

/// One mapping created by an allocation. Kept alive for the process: the image may map its
/// pages at any later time, and dropping the section would invalidate every view.
struct Section {
    handle: usize,
    pages: usize,
}

struct Pool {
    sections: Vec<Section>,
    /// page number -> (section index, page index)
    table: HashMap<usize, (usize, usize)>,
    next_page: usize,
}

static POOL: std::sync::OnceLock<Mutex<Pool>> = std::sync::OnceLock::new();

fn pool() -> &'static Mutex<Pool> {
    POOL.get_or_init(|| {
        Mutex::new(Pool {
            sections: Vec::new(),
            table: HashMap::new(),
            next_page: FRAMES, // 0 is never a valid page number
        })
    })
}

pub struct Allocated {
    pub first_page: usize,
    pub pages: usize,
    pub bytes: usize,
}

/// Creates a section for `pages` 64 KiB pages and hands out their numbers into `out`.
/// Returns `Err` with the Win32 error code on failure — the caller reports it honestly.
pub fn allocate(pages: usize, out: *mut usize) -> Result<Allocated, u32> {
    if pages == 0 || out.is_null() {
        return Err(87); // ERROR_INVALID_PARAMETER
    }
    let bytes = match pages.checked_mul(PAGE) {
        Some(b) => b,
        None => return Err(87),
    };

    let handle = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            core::ptr::null(),
            PAGE_READWRITE,
            (bytes >> 32) as u32,
            bytes as u32,
            core::ptr::null(),
        )
    };
    if handle.is_null() {
        return Err(unsafe { GetLastError() });
    }

    let mut pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let first = pool.next_page;
    let span = pages.saturating_mul(FRAMES);
    if first.saturating_add(span) > MAX_PAGE_NUMBER {
        return Err(1455); // ERROR_NO_SYSTEM_RESOURCES
    }
    let index = pool.sections.len();
    pool.sections.push(Section { handle: handle as usize, pages });
    for i in 0..pages {
        let number = first + i * FRAMES;
        pool.table.insert(number, (index, i));
        unsafe { out.add(i).write(number) };
    }
    pool.next_page = first + span + FRAMES;

    Ok(Allocated { first_page: first, pages, bytes })
}

/// `(section handle, page index)` for a page number, if it is one of ours.
pub fn lookup(number: usize) -> Option<(usize, usize)> {
    let pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    pool.table.get(&number).and_then(|(s, i)| pool.sections.get(*s).map(|sec| (sec.handle, *i)))
}

pub fn stats() -> (usize, usize, usize) {
    let pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let bytes: usize = pool.sections.iter().map(|s| s.pages * PAGE).sum();
    (pool.sections.len(), pool.table.len(), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_is_sixteen_frames() {
        assert_eq!(FRAMES, 16);
        assert_eq!(PAGE, 0x1_0000);
    }

    #[test]
    fn page_numbers_are_multiples_of_sixteen() {
        // The image keeps `number >> 4` in 21 bits; a 64 KiB page must survive that.
        for i in 0..64 {
            let n = FRAMES + i * FRAMES;
            assert_eq!(n % FRAMES, 0);
            assert!(n >> 4 < (1 << 21));
        }
    }
}
