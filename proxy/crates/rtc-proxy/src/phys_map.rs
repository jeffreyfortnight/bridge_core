//! phys_map.rs — map pagefile-backed XMem pages into the image's placeholder VA ranges.
//!
//! The physical pages are real sections from `page_pool.rs`; the VAs come from
//! `XMemVirtualAlloc` placeholder reservations. Mapping a section view at the exact
//! address is the PC-side equivalent of `XMemMapPhysicalPages` (PRECEDENT, rewritten
//! locally from the GDKX workflow). No content is copied: the same section can back
//! multiple views, matching the console memory model.

use core::ffi::c_void;

use crate::page_pool;

const PAGE: usize = crate::page_pool::PAGE;
const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
const MEM_RELEASE: u32 = 0x8000;
const ERROR_INVALID_PARAMETER: u32 = 87;
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_RESERVE_PLACEHOLDER: u32 = 0x0004_0000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READWRITE: u32 = 0x04;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_BUSY: u32 = 170;
const ERROR_INVALID_ADDRESS: u32 = 487;
/// winnt.h: `MEM_REPLACE_PLACEHOLDER` for `MapViewOfFile3` (same bit as MEM_DECOMMIT).
const MEM_REPLACE_PLACEHOLDER: u32 = 0x0000_4000;
/// winnt.h: split a placeholder without freeing the pages it describes.
const MEM_PRESERVE_PLACEHOLDER: u32 = 0x0000_0002;

/// Opt-in: map one view per contiguous run instead of one view per 64 KiB page (ADR-0003).
/// Default OFF, so the behaviour that produced run 21252 stays reproducible.
const RUNS_ENV: &str = "RTC_PHYS_MAP_RUNS";

/// Opt-in: bind a page's offset in its section to its offset in the enclosing reservation, so the
/// section is laid out exactly like the VA range the image asked for (ADR-0005). Default OFF.
const ALIGN_ENV: &str = "RTC_PHYS_MAP_ALIGN";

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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MapViewOfFileEx(
        section: *mut c_void,
        desired_access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
        base: *mut c_void,
    ) -> *mut c_void;
    fn VirtualFree(base: *mut c_void, size: usize, free_type: u32) -> i32;
    fn VirtualAlloc(addr: *mut c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
    fn UnmapViewOfFile(base: *mut c_void) -> i32;
    fn VirtualQuery(addr: *const c_void, out: *mut Mbi, len: usize) -> usize;
    fn GetLastError() -> u32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetModuleHandleA(name: *const u8) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    fn CreateFileMappingW(
        file: *mut c_void,
        sa: *const c_void,
        protect: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
}

type MapViewOfFile3Fn = unsafe extern "system" fn(
    section: *mut c_void,
    process: *mut c_void,
    base: *mut c_void,
    offset: u64,
    view_size: usize,
    alloc_type: u32,
    protect: u32,
    params: *mut c_void,
    param_count: u32,
) -> *mut c_void;

/// Resolve `MapViewOfFile3` lazily (Win10 1803+); a missing export is an honest error, not a crash.
unsafe fn map_view_of_file3() -> Option<MapViewOfFile3Fn> {
    use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    static P: AtomicUsize = AtomicUsize::new(0);
    let p = P.load(Relaxed);
    if p != 0 {
        return Some(unsafe { core::mem::transmute(p) });
    }
    let mut f: *const c_void = core::ptr::null();
    for dll in [b"kernelbase.dll\0".as_slice(), b"kernel32.dll\0".as_slice()] {
        let module = unsafe { GetModuleHandleA(dll.as_ptr()) };
        if module.is_null() {
            continue;
        }
        f = unsafe { GetProcAddress(module, b"MapViewOfFile3\0".as_ptr()) };
        if !f.is_null() {
            break;
        }
    }
    if f.is_null() {
        return None;
    }
    P.store(f as usize, Relaxed);
    Some(unsafe { core::mem::transmute(f) })
}

fn runs_enabled() -> bool {
    matches!(std::env::var(RUNS_ENV).ok().as_deref(), Some("1"))
}

fn align_enabled() -> bool {
    matches!(std::env::var(ALIGN_ENV).ok().as_deref(), Some("reservation"))
}

/// First section page index for a VA-aligned mapping: the VA's offset in its outer reservation.
/// `None` keeps the allocation-order layout.
fn aligned_first_page(va: usize) -> Option<usize> {
    if !align_enabled() {
        return None;
    }
    let (base, _) = crate::typed_alloc_xmem::enclosing_region(va)?;
    (va - base).checked_div(PAGE)
}

/// Every live mapping as `(base VA, first page number, page count)`. Slot `0x85` needs it: the
/// section behind a VA is the only honest heap source when the views are 64 KiB each
/// (ADR-0004, knowledge taken from Darner).
static MAPPINGS: std::sync::Mutex<Vec<(usize, usize, usize)>> = std::sync::Mutex::new(Vec::new());

fn record_mapping(base: usize, first_page: usize, count: usize) {
    if let Ok(mut g) = MAPPINGS.lock() {
        g.push((base, first_page, count));
    }
}

fn forget_mapping(base: usize) {
    if let Ok(mut g) = MAPPINGS.lock() {
        g.retain(|&(b, _, _)| b != base);
    }
}

/// Pure: index of the page that contains `va` inside a mapping of `count` pages at `base`.
/// `None` when the VA is outside the mapping or the arithmetic would overflow.
pub fn page_index_in(base: usize, count: usize, va: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let end = base.checked_add(count.checked_mul(PAGE)?)?;
    if va < base || va >= end {
        return None;
    }
    Some((va - base) / PAGE)
}

/// `(section handle, offset inside the section)` for a VA that lies in one of our mappings.
/// The offset is what a resource placed in a section-backed heap must use: the VA offset and the
/// section offset differ by the first page's index in the section.
///
/// NOTE: this lives in the alloc_shim proxy. Slot `0x85` lives in the gfx_x proxy, which is a
/// different DLL and cannot read these statics — see ADR-0004 for the bridge that has to exist
/// before this function can be called from there.
pub fn section_for_va(va: usize) -> Option<(usize, usize)> {
    let g = MAPPINGS.lock().ok()?;
    for &(base, first, count) in g.iter() {
        let Some(i) = page_index_in(base, count, va) else { continue };
        let (section, index) = page_pool::lookup(first.checked_add(i)?)?;
        let offset = index.checked_mul(PAGE)? + (va - base) % PAGE;
        return Some((section, offset));
    }
    None
}

/// Pure: group resolved `(section, page index)` pairs into maximal runs of the same section with
/// consecutive indices. A run is what one `MapViewOfFileEx` can cover, because the destination VAs
/// are consecutive by construction.
/// Returns `(first page in the slice, section handle, page count)`.
pub fn group_runs(resolved: &[(usize, usize)]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < resolved.len() {
        let (section, index) = resolved[i];
        let mut count = 1usize;
        while i + count < resolved.len() {
            let (next_section, next_index) = resolved[i + count];
            if next_section != section || next_index != index + count {
                break;
            }
            count += 1;
        }
        out.push((i, section, count));
        i += count;
    }
    out
}

/// Regions already turned into placeholders by `convert_reservation_to_placeholder`.
static CONVERTED: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

fn was_converted(base: usize) -> bool {
    CONVERTED.lock().map(|g| g.contains(&base)).unwrap_or(false)
}

fn mark_converted(base: usize) {
    if let Ok(mut g) = CONVERTED.lock() {
        g.push(base);
    }
}

/// P-0039 path (B): the image's init accepts a plain reservation but not a placeholder, and the
/// scatter map needs a placeholder. Convert at the first map into the region, after init has run.
/// Refuses when anything is already mapped inside (freeing would lose it) or when the region has
/// recorded children (their reservations would be destroyed).
fn convert_reservation_to_placeholder(base: usize, size: usize) -> Result<(), u32> {
    if base == 0 || size == 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if let Ok(g) = MAPPINGS.lock() {
        if g.iter().any(|&(b, _, _)| b >= base && b < base + size) {
            return Err(ERROR_BUSY);
        }
    }
    let regions = crate::typed_alloc_xmem::regions_snapshot();
    if regions.iter().any(|r| r.base > base && r.base < base + size) {
        return Err(ERROR_BUSY);
    }
    unsafe {
        if VirtualFree(base as *mut c_void, 0, MEM_RELEASE) == 0 {
            return Err(GetLastError());
        }
        let f = crate::typed_alloc_xmem::virtual_alloc2().ok_or(ERROR_NOT_SUPPORTED)?;
        let p = f(
            -1isize,
            base as *mut c_void,
            size,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            PAGE_NOACCESS,
            core::ptr::null_mut(),
            0,
        );
        if p.is_null() {
            return Err(GetLastError());
        }
        if p as usize != base {
            VirtualFree(p, 0, MEM_RELEASE);
            return Err(ERROR_INVALID_ADDRESS);
        }
    }
    Ok(())
}

/// Map `pages` consecutively at `base`. Each page number is a 4 KiB frame number from
/// `page_pool`; one XMem page is 16 frames (64 KiB). Returns Win32 error on failure.
pub fn map_contiguous(base: *mut c_void, pages: &[usize]) -> Result<usize, u32> {
    if base.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if pages.is_empty() {
        return Ok(0);
    }
    // Bind before releasing the destination: a failure here leaves the reservation intact.
    let first = aligned_first_page(base as usize);
    let mut resolved = Vec::with_capacity(pages.len());
    for (i, number) in pages.iter().enumerate() {
        let desired = first.and_then(|d| d.checked_add(i));
        resolved.push(page_pool::bind(*number, desired).ok_or(ERROR_INVALID_PARAMETER)?);
    }
    // The destination was reserved by VirtualAlloc2 (placeholder replaced with a normal
    // reservation). Release it so MapViewOfFileEx can claim the exact addresses.
    if crate::typed_alloc_xmem::placeholder_enabled() {
        // P-0039 path (B): convert the enclosing plain reservation on the first map into it. The
        // image's init rejects placeholders, so the conversion cannot happen at reserve time.
        if let Some(rec) = crate::typed_alloc_xmem::enclosing_region_record(base as usize) {
            if rec.host_type & MEM_RESERVE_PLACEHOLDER == 0 && !was_converted(rec.base) {
                convert_reservation_to_placeholder(rec.base, rec.size)?;
                mark_converted(rec.base);
                crate::typed_common::trace(&format!(
                    "PHYS convert base={:#x} size={:#x} -> placeholder",
                    rec.base, rec.size
                ));
            }
        }
        // P-0039: the reservation is a placeholder, so replace the target subranges with section
        // views. This is the only way to map a single 64 KiB page inside a 24 GiB reservation;
        // VirtualFree(MEM_RELEASE) on a subrange would fail and MapViewOfFileEx would get 487.
        let f = unsafe { map_view_of_file3() }.ok_or(ERROR_NOT_SUPPORTED)?;
        let process = unsafe { GetCurrentProcess() };
        if runs_enabled() {
            for (first, section, count) in group_runs(&resolved) {
                let (_, index) = resolved[first];
                let target = unsafe { base.add(first * PAGE) };
                let bytes = count * PAGE;
                // The placeholder must be exactly the view size: split the subrange first
                // (M1, P-0039). Freeing with MEM_PRESERVE_PLACEHOLDER keeps it a placeholder.
                unsafe { VirtualFree(target, bytes, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) };
                let view = unsafe {
                    f(
                        section as *mut c_void,
                        process,
                        target,
                        (index * PAGE) as u64,
                        bytes,
                        MEM_REPLACE_PLACEHOLDER,
                        PAGE_READWRITE,
                        core::ptr::null_mut(),
                        0,
                    )
                };
                if view.is_null() {
                    return Err(unsafe { GetLastError() });
                }
            }
        } else {
            for (i, (section, index)) in resolved.iter().enumerate() {
                let target = unsafe { base.add(i * PAGE) };
                unsafe { VirtualFree(target, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) };
                let view = unsafe {
                    f(
                        *section as *mut c_void,
                        process,
                        target,
                        (*index * PAGE) as u64,
                        PAGE,
                        MEM_REPLACE_PLACEHOLDER,
                        PAGE_READWRITE,
                        core::ptr::null_mut(),
                        0,
                    )
                };
                if view.is_null() {
                    return Err(unsafe { GetLastError() });
                }
            }
        }
        record_mapping(base as usize, pages[0], pages.len());
        return Ok(pages.len());
    }

    unsafe { VirtualFree(base, 0, MEM_RELEASE) };

    if runs_enabled() {
        // ADR-0003: one view per contiguous run. The whole point is that `VirtualQuery` then
        // reports the real range size instead of one 64 KiB page.
        for (first, section, count) in group_runs(&resolved) {
            let (_, index) = resolved[first];
            let target = unsafe { base.add(first * PAGE) };
            let view = unsafe {
                MapViewOfFileEx(
                    section as *mut c_void,
                    FILE_MAP_ALL_ACCESS,
                    0,
                    (index * PAGE) as u32,
                    count * PAGE,
                    target,
                )
            };
            if view.is_null() {
                return Err(unsafe { GetLastError() });
            }
        }
        record_mapping(base as usize, pages[0], pages.len());
        return Ok(pages.len());
    }

    for (i, (section, index)) in resolved.iter().enumerate() {
        let target = unsafe { base.add(i * PAGE) };
        let view = unsafe {
            MapViewOfFileEx(
                *section as *mut c_void,
                FILE_MAP_ALL_ACCESS,
                0,
                (*index * PAGE) as u32,
                PAGE,
                target,
            )
        };
        if view.is_null() {
            return Err(unsafe { GetLastError() });
        }
    }
    record_mapping(base as usize, pages[0], pages.len());
    Ok(pages.len())
}

/// Unmap a previously mapped contiguous range.
pub fn unmap(base: *mut c_void, pages: usize) -> Result<usize, u32> {
    if base.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    forget_mapping(base as usize);
    let n = pages.max(1);
    if runs_enabled() {
        // Views may cover several pages, so walk view boundaries instead of stepping by page.
        // `VirtualQuery` on a mapped view reports that view's size, which is exactly the stride.
        let total = n * PAGE;
        let mut offset = 0usize;
        while offset < total {
            let view = unsafe { base.add(offset) };
            let mut mbi = Mbi {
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
            let got = unsafe {
                VirtualQuery(view as *const c_void, &mut mbi, core::mem::size_of::<Mbi>())
            };
            if got == 0 || mbi.state != MEM_COMMIT || mbi.region_size == 0 {
                return Err(unsafe { GetLastError() });
            }
            let ok = unsafe { UnmapViewOfFile(view) };
            if ok == 0 {
                return Err(unsafe { GetLastError() });
            }
            offset += mbi.region_size;
        }
        return Ok(n);
    }
    // Mapped views must be released with UnmapViewOfFile, not VirtualFree(MEM_RELEASE).
    for i in 0..n {
        let view = unsafe { base.add(i * PAGE) };
        let ok = unsafe { UnmapViewOfFile(view) };
        if ok == 0 {
            return Err(unsafe { GetLastError() });
        }
    }
    Ok(n)
}

/// Export for the other proxy DLL (ADR-0004). `gfx_x` cannot read this module's statics, so the
/// only way to answer "which section backs this VA" is a symbol. Returns 1 on success, 0 when the
/// VA is not ours, -1 on a null out-pointer.
///
/// Deliberately not a hardcoded name on the caller side: `gfx_x` scans loaded modules for this
/// symbol instead of knowing that this DLL is called something in particular.
#[no_mangle]
pub extern "system" fn rtc_xmem_section_for_va(
    va: usize,
    out_section: *mut usize,
    out_offset: *mut usize,
) -> i32 {
    if out_section.is_null() || out_offset.is_null() {
        return -1;
    }
    match section_for_va(va) {
        Some((section, offset)) => {
            unsafe {
                *out_section = section;
                *out_offset = offset;
            }
            1
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_has_no_runs() {
        assert!(group_runs(&[]).is_empty());
    }

    #[test]
    fn single_page_is_one_run() {
        assert_eq!(group_runs(&[(7, 3)]), vec![(0, 7, 1)]);
    }

    #[test]
    fn consecutive_pages_in_one_section_merge() {
        let pages = [(1, 10), (1, 11), (1, 12)];
        assert_eq!(group_runs(&pages), vec![(0, 1, 3)]);
    }

    #[test]
    fn a_gap_in_the_section_index_starts_a_new_run() {
        let pages = [(1, 10), (1, 11), (1, 20), (1, 21)];
        assert_eq!(group_runs(&pages), vec![(0, 1, 2), (2, 1, 2)]);
    }

    #[test]
    fn a_different_section_starts_a_new_run() {
        let pages = [(1, 10), (2, 11), (2, 12)];
        assert_eq!(group_runs(&pages), vec![(0, 1, 1), (1, 2, 2)]);
    }

    #[test]
    fn the_measured_432_page_piece_is_one_run() {
        // Run 21252: 432 consecutive 64 KiB pages of one section, the 27.0 MiB piece at
        // 0x2746a2b0000. With ADR-0003 they must map as a single view.
        let pages: Vec<(usize, usize)> = (0..432).map(|i| (3usize, 100 + i)).collect();
        assert_eq!(group_runs(&pages), vec![(0, 3, 432)]);
    }

    #[test]
    fn page_index_covers_the_whole_mapping() {
        let base = 0x1000_0000;
        assert_eq!(page_index_in(base, 4, base), Some(0));
        assert_eq!(page_index_in(base, 4, base + PAGE), Some(1));
        assert_eq!(page_index_in(base, 4, base + 4 * PAGE - 1), Some(3));
    }

    #[test]
    fn page_index_rejects_what_is_outside() {
        let base = 0x1000_0000;
        assert_eq!(page_index_in(base, 4, base - 1), None);
        assert_eq!(page_index_in(base, 4, base + 4 * PAGE), None);
        assert_eq!(page_index_in(base, 0, base), None);
    }

    #[test]
    fn page_index_refuses_to_overflow() {
        assert_eq!(page_index_in(usize::MAX - PAGE, 4, usize::MAX - 1), None);
    }

    /// The whole path on a real section: `SEC_RESERVE` allocation, fixed-address view, commit,
    /// write, read back, unmap. A regression here is a first-write fault inside the image.
    #[cfg(windows)]
    #[test]
    fn a_reserved_section_maps_and_is_writable() {
        let mut out = [0usize; 2];
        page_pool::allocate(2, out.as_mut_ptr()).expect("section");
        // MEM_RESERVE: the destination XMemVirtualAlloc would have left for a later map.
        let base = unsafe { VirtualAlloc(core::ptr::null_mut(), 2 * PAGE, 0x2000, PAGE_READWRITE) };
        assert!(!base.is_null(), "destination reservation");
        assert_eq!(map_contiguous(base, &out).expect("map"), 2);
        unsafe {
            let p = base as *mut u8;
            p.write(0x5a);
            p.add(PAGE).write(0xa5);
            assert_eq!(p.read(), 0x5a, "first page did not keep its bytes");
            assert_eq!(p.add(PAGE).read(), 0xa5, "second page did not keep its bytes");
        }
        unmap(base, 2).expect("unmap");
    }

    /// M1 (P-0039): `MapViewOfFile3(MEM_REPLACE_PLACEHOLDER)` replaces a placeholder of exactly
    /// the view size, so a subrange must be split out first. The test records both outcomes and
    /// requires the split path to work; the no-split path is a measurement, not an assertion.
    #[cfg(windows)]
    #[test]
    fn placeholder_mapping_requires_the_split() {
        unsafe {
            let f = crate::typed_alloc_xmem::virtual_alloc2().expect("VirtualAlloc2");
            let m3 = map_view_of_file3().expect("MapViewOfFile3");
            let ph_size = 2 * PAGE;
            let make_ph = || {
                f(
                    -1isize,
                    core::ptr::null_mut(),
                    ph_size,
                    MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                    PAGE_NOACCESS,
                    core::ptr::null_mut(),
                    0,
                )
            };
            let sec = CreateFileMappingW(
                usize::MAX as *mut c_void,
                core::ptr::null(),
                PAGE_READWRITE,
                0,
                PAGE as u32,
                core::ptr::null(),
            );
            assert!(!sec.is_null(), "one-page section");

            let ph1 = make_ph();
            assert!(!ph1.is_null());
            let without = m3(
                sec,
                GetCurrentProcess(),
                ph1,
                0,
                PAGE,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                core::ptr::null_mut(),
                0,
            );
            let err_without = if without.is_null() { GetLastError() } else { 0 };
            if !without.is_null() {
                UnmapViewOfFile(without);
            }
            VirtualFree(ph1, 0, MEM_RELEASE);

            let ph2 = make_ph();
            assert!(!ph2.is_null());
            assert_ne!(
                VirtualFree(ph2, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                0,
                "splitting the placeholder failed"
            );
            let with = m3(
                sec,
                GetCurrentProcess(),
                ph2,
                0,
                PAGE,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                core::ptr::null_mut(),
                0,
            );
            let err_with = if with.is_null() { GetLastError() } else { 0 };
            println!("M1 probe: without split err={err_without}, with split err={err_with}");
            assert!(!with.is_null(), "mapping after the split must succeed (err={err_with})");
            UnmapViewOfFile(with);
            VirtualFree(ph2, 0, MEM_RELEASE);
            CloseHandle(sec);
        }
    }
}
