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
    /// Section page index claimed by a first mapping. Unbound pages reserve nothing: a VA-aligned
    /// mapping may claim their home index, and they bind elsewhere when they are first mapped.
    used: Vec<bool>,
}

struct Pool {
    sections: Vec<Section>,
    /// page number -> (section index, current page index, bound)
    table: HashMap<usize, (usize, usize, bool)>,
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
    pool.sections.push(Section {
        handle: handle as usize,
        pages,
        used: vec![false; pages],
    });
    for i in 0..pages {
        let number = first + i * FRAMES;
        pool.table.insert(number, (index, i, false));
        unsafe { out.add(i).write(number) };
    }
    pool.next_page = first + span + FRAMES;

    Ok(Allocated { first_page: first, pages, bytes })
}

/// `(section handle, page index)` for a page that has already been mapped.
pub fn lookup(number: usize) -> Option<(usize, usize)> {
    let pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let &(section, index, bound) = pool.table.get(&number)?;
    if !bound {
        return None;
    }
    pool.sections.get(section).map(|sec| (sec.handle, index))
}

/// Bind a page to a section index on its first mapping; later mappings return the same index, so
/// every view of the page aliases the same bytes. `desired` is the VA-aligned index when the
/// caller wants the section laid out like the reservation.
pub fn bind(number: usize, desired: Option<usize>) -> Option<(usize, usize)> {
    let mut pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let (section, home, bound) = *pool.table.get(&number)?;
    if bound {
        return Some((pool.sections.get(section)?.handle, home));
    }
    let (handle, index) = {
        let sec = pool.sections.get_mut(section)?;
        let index = choose_index(sec.pages, &sec.used, home, desired)?;
        sec.used[index] = true;
        (sec.handle, index)
    };
    let entry = pool.table.get_mut(&number)?;
    entry.1 = index;
    entry.2 = true;
    Some((handle, index))
}

/// Pure: pick the section page for a first mapping. `desired` wins when free, then the
/// allocation-order `home`, then any free page.
pub fn choose_index(pages: usize, used: &[bool], home: usize, desired: Option<usize>) -> Option<usize> {
    let free = |i: usize| i < pages && !used.get(i).copied().unwrap_or(true);
    if let Some(d) = desired.filter(|&d| free(d)) {
        return Some(d);
    }
    if free(home) {
        return Some(home);
    }
    (0..pages).find(|&i| free(i))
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

    #[test]
    fn default_layout_uses_the_home_index() {
        assert_eq!(choose_index(4, &[false; 4], 3, None), Some(3));
        // Home taken → the next free page, never an overwrite.
        assert_eq!(choose_index(4, &[true, false, false, false], 0, None), Some(1));
    }

    #[test]
    fn aligned_layout_prefers_the_reservation_offset() {
        assert_eq!(choose_index(4, &[false; 4], 0, Some(2)), Some(2));
        // A desired index taken by an earlier box falls back to the home page, not out of range.
        assert_eq!(choose_index(4, &[false, false, true, false], 0, Some(2)), Some(0));
        assert_eq!(choose_index(4, &[false; 4], 0, Some(9)), Some(0));
    }

    #[test]
    fn a_full_section_refuses_instead_of_overwriting() {
        assert_eq!(choose_index(2, &[true, true], 0, Some(1)), None);
    }

    #[test]
    fn bind_is_stable_across_later_mappings() {
        let mut out = [0usize; 4];
        allocate(4, out.as_mut_ptr()).expect("section");
        // First map: the VA-aligned index. A later map of the same page keeps it, so views alias.
        assert_eq!(bind(out[1], Some(3)).map(|(_, i)| i), Some(3));
        assert_eq!(bind(out[1], Some(0)).map(|(_, i)| i), Some(3));
        // An unbound page still gets its desired index when free.
        assert_eq!(bind(out[2], Some(0)).map(|(_, i)| i), Some(0));
    }

    #[test]
    fn aligned_runs_win_over_another_pages_home() {
        // Run 21252: one allocation, mapped as runs whose VA offsets are not the allocation order.
        // Unbound pages must not reserve their home index, or the first run cannot take its range.
        let mut out = [0usize; 8];
        allocate(8, out.as_mut_ptr()).expect("section");
        for (token_start, desired_start) in [(0usize, 4usize), (4, 0)] {
            for i in 0..4 {
                assert_eq!(
                    bind(out[token_start + i], Some(desired_start + i)).map(|(_, idx)| idx),
                    Some(desired_start + i)
                );
            }
        }
    }
}
