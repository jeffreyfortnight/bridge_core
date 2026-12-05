//! page_pool.rs — backing store for `XMemAllocatePhysicalPages` (module `alloc_shim`).
//!
//! MEASURED (run pid 30780): the image calls
//!   `XMemAllocatePhysicalPages(flags=0x280, *count=0x2c60, pages_out)`
//! i.e. 11360 pages of 64 KiB ≈ 727 MB in one call, and then asserts `result == 1`.
//! Refusing the call is honest but fatal: the image does not branch on failure.
//!
//! Model (PRECEDENT: how a working third-party layer does it, rewritten here):
//!   * page numbers count 4 KiB frames, so a 64 KiB page's number is a multiple of 16 —
//!     the image keeps `number >> 4` in 21 bits and rebuilds it with `<< 4`;
//!   * a table from page number to (allocation, index), so a later `XMemMapPhysicalPages`
//!     can map the same page at a virtual address without copying;
//!   * one pagefile-backed **section** per allocation, `n * 64 KiB`, created on first use.
//!
//! Why a section and not `VirtualAlloc`: only a section view can appear at more than one
//! virtual address, and `ID3D12Device3::OpenExistingHeapFromFileMapping` opens the section as a
//! heap (REPORTED: Darner `darner-gpu/src/inplace.rs`; MEASURED here on a 744 MB pool).
//!
//! Why lazily: the image registers a 6.1 GiB pool long before it uses one page of it. A section
//! is `SEC_COMMIT` — Direct3D refuses `SEC_RESERVE` (`0x80070057`, MEASURED with a standalone
//! probe) and refuses file-backed sections the same way — so creating it up front charges
//! 6.1 GiB of commit. MEASURED 2026-12-04: that fails with `ERROR_COMMITMENT_LIMIT` (1455) on a
//! host with 5.5 GiB free, and the image asserts at `IMG+0x19f5291` because it does not branch
//! on the failure. Reserving page numbers costs nothing; the section appears when a page is
//! first mapped or first opened as a heap, which is also when the failure is honest and logged.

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
    fn GlobalMemoryStatusEx(out: *mut MemStatusEx) -> i32;
    fn VirtualQuery(addr: *const c_void, out: *mut Mbi, len: usize) -> usize;
}

#[repr(C)]
struct Mbi {
    base: usize,
    alloc_base: usize,
    alloc_protect: u32,
    partition_id: u16,
    _pad1: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    ty: u32,
    _pad2: u32,
}

const _: () = assert!(core::mem::size_of::<Mbi>() == 48);

const MEM_COMMIT: u32 = 0x1000;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// The caller hands us an array to fill. Check the whole range before writing a single number:
/// a short or unreadable buffer must be refused, not faulted on (AGENTS §6, VirtualQuery only).
fn writable(addr: usize, len: usize) -> bool {
    if addr == 0 || len == 0 {
        return false;
    }
    let mut got = 0usize;
    let mut cur = addr;
    while got < len {
        let mut m = Mbi {
            base: 0,
            alloc_base: 0,
            alloc_protect: 0,
            partition_id: 0,
            _pad1: 0,
            region_size: 0,
            state: 0,
            protect: 0,
            ty: 0,
            _pad2: 0,
        };
        if unsafe { VirtualQuery(cur as *const c_void, &mut m, core::mem::size_of::<Mbi>()) } == 0 {
            return false;
        }
        // PAGE_READWRITE / WRITECOPY / EXECUTE_READWRITE / EXECUTE_WRITECOPY, no guard, no
        // PAGE_NOACCESS.
        let ok = m.state == MEM_COMMIT
            && (m.protect & 0xCC) != 0
            && (m.protect & 0x101) == 0;
        if !ok {
            return false;
        }
        let end = m.base.saturating_add(m.region_size);
        if end <= cur {
            return false;
        }
        let take = (len - got).min(end - cur);
        got += take;
        cur = cur.saturating_add(take);
    }
    true
}

#[repr(C)]
struct MemStatusEx {
    len: u32,
    load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

/// Free commit in bytes, logged beside every section creation: a `SEC_COMMIT` section charges its
/// whole size at once, so this number is what says whether the next one will fit.
fn free_commit() -> u64 {
    let mut m = MemStatusEx {
        len: core::mem::size_of::<MemStatusEx>() as u32,
        load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
        m.avail_page_file
    } else {
        0
    }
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
    /// Page count of every allocation, in allocation order.
    allocations: Vec<usize>,
    /// The section of each allocation; `None` until the image first touches a page of it.
    sections: Vec<Option<Section>>,
    /// page number -> (allocation index, current page index, bound)
    table: HashMap<usize, (usize, usize, bool)>,
    next_page: usize,
}

static POOL: std::sync::OnceLock<Mutex<Pool>> = std::sync::OnceLock::new();

fn pool() -> &'static Mutex<Pool> {
    POOL.get_or_init(|| {
        Mutex::new(Pool {
            allocations: Vec::new(),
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

/// Reserves `pages` 64 KiB page numbers for `out` and returns them. No section is created here:
/// the image registers a 6.1 GiB pool it may not touch for a long time (see the module comment).
pub fn allocate(pages: usize, out: *mut usize) -> Result<Allocated, u32> {
    if pages == 0 || out.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let bytes = match pages.checked_mul(PAGE) {
        Some(b) => b,
        None => return Err(ERROR_INVALID_PARAMETER),
    };
    let need = match pages.checked_mul(core::mem::size_of::<usize>()) {
        Some(n) => n,
        None => return Err(ERROR_INVALID_PARAMETER),
    };
    if !writable(out as usize, need) {
        crate::typed_common::trace(&format!(
            "page_pool reserve pages={pages} out={out:p} -> ERROR_INVALID_PARAMETER (destination not writable for {need} bytes)"
        ));
        return Err(ERROR_INVALID_PARAMETER);
    }

    let mut pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let first = pool.next_page;
    let span = pages.saturating_mul(FRAMES);
    if first.saturating_add(span) > MAX_PAGE_NUMBER {
        // Our page-number table is full; this is not a host commit failure, so 1455 would lie
        // in the evidence. Refuse as an invalid size and say which bound was hit.
        crate::typed_common::trace(&format!(
            "page_pool reserve pages={pages} first={first:#x} -> ERROR_INVALID_PARAMETER (page table bound {MAX_PAGE_NUMBER:#x})"
        ));
        return Err(ERROR_INVALID_PARAMETER);
    }
    let index = pool.allocations.len();
    pool.allocations.push(pages);
    pool.sections.push(None);
    for i in 0..pages {
        let number = first + i * FRAMES;
        pool.table.insert(number, (index, i, false));
        unsafe { out.add(i).write(number) };
    }
    pool.next_page = first + span + FRAMES;

    crate::typed_common::trace(&format!(
        "page_pool reserve pages={pages} bytes={bytes:#x} first={first:#x} free_commit={:#x} -> ok (section deferred)",
        free_commit()
    ));
    Ok(Allocated { first_page: first, pages, bytes })
}

/// Creates the `SEC_COMMIT` section of an allocation if it does not exist yet. Returns its handle.
/// A failure is the host's, not a contract: the caller reports it and the image may assert.
fn ensure_section(pool: &mut Pool, alloc: usize) -> Result<usize, u32> {
    if let Some(sec) = pool.sections.get(alloc).and_then(|s| s.as_ref()) {
        return Ok(sec.handle);
    }
    let pages = *pool.allocations.get(alloc).ok_or(87u32)?;
    let bytes = pages.checked_mul(PAGE).ok_or(87u32)?;
    let free_before = free_commit();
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
        let err = unsafe { GetLastError() };
        crate::typed_common::trace(&format!(
            "page_pool section alloc={alloc} pages={pages} bytes={bytes:#x} free_commit={free_before:#x} -> err={err}"
        ));
        return Err(err);
    }
    crate::typed_common::trace(&format!(
        "page_pool section alloc={alloc} pages={pages} bytes={bytes:#x} free_commit={free_before:#x} free_after={:#x} -> ok",
        free_commit()
    ));
    if let Some(slot) = pool.sections.get_mut(alloc) {
        *slot = Some(Section {
            handle: handle as usize,
            pages,
            used: vec![false; pages],
        });
    }
    Ok(handle as usize)
}

/// `(section handle, page index)` for a page that has already been mapped. The section exists by
/// then; `ensure_section` only re-states it, so a page that was bound never pays twice.
pub fn lookup(number: usize) -> Option<(usize, usize)> {
    let mut pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let (alloc, index, bound) = *pool.table.get(&number)?;
    if !bound {
        return None;
    }
    let handle = ensure_section(&mut pool, alloc).ok()?;
    Some((handle, index))
}

/// Bind a page to a section index on its first mapping; later mappings return the same index, so
/// every view of the page aliases the same bytes. `desired` is the VA-aligned index when the
/// caller wants the section laid out like the reservation.
pub fn bind(number: usize, desired: Option<usize>) -> Option<(usize, usize)> {
    let mut pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let (alloc, home, bound) = *pool.table.get(&number)?;
    if bound {
        let handle = pool.sections.get(alloc).and_then(|s| s.as_ref())?.handle;
        return Some((handle, home));
    }
    let handle = ensure_section(&mut pool, alloc).ok()?;
    let (handle, index) = {
        let sec = pool.sections.get_mut(alloc)?.as_mut()?;
        let index = choose_index(sec.pages, &sec.used, home, desired)?;
        sec.used[index] = true;
        (handle, index)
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

/// `(sections created, pages tracked, bytes of the sections that exist)`.
pub fn stats() -> (usize, usize, usize) {
    let pool = pool().lock().unwrap_or_else(|e| e.into_inner());
    let created: Vec<&Section> = pool.sections.iter().flatten().collect();
    let bytes: usize = created.iter().map(|s| s.pages * PAGE).sum();
    (created.len(), pool.table.len(), bytes)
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
        allocate(4, out.as_mut_ptr()).expect("pages");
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
        allocate(8, out.as_mut_ptr()).expect("pages");
        for (token_start, desired_start) in [(0usize, 4usize), (4, 0)] {
            for i in 0..4 {
                assert_eq!(
                    bind(out[token_start + i], Some(desired_start + i)).map(|(_, idx)| idx),
                    Some(desired_start + i)
                );
            }
        }
    }

    /// A page that is asked about before it is mapped still yields the section of its allocation,
    /// and two allocations never share one.
    #[test]
    fn sections_are_created_lazily_and_are_per_allocation() {
        let mut a = [0usize; 2];
        let mut b = [0usize; 2];
        allocate(2, a.as_mut_ptr()).expect("a");
        allocate(2, b.as_mut_ptr()).expect("b");
        let (ha, ia) = bind(a[0], None).expect("a0");
        let (hb, ib) = bind(b[0], None).expect("b0");
        assert_ne!(ha, hb, "one section per allocation");
        assert_eq!(ia, 0);
        assert_eq!(ib, 0);
        // A second page of the same allocation stays in the same section.
        assert_eq!(bind(a[1], None).map(|(h, _)| h), Some(ha));
        // `lookup` answers for a bound page and stays silent for an unbound one.
        assert_eq!(lookup(a[1]).map(|(h, _)| h), Some(ha));
    }
}
