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
    fn UnmapViewOfFile(base: *mut c_void) -> i32;
    fn GetLastError() -> u32;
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
    // The destination was reserved by VirtualAlloc2 (placeholder replaced with a normal
    // reservation). Release it so MapViewOfFileEx can claim the exact addresses.
    unsafe { VirtualFree(base, 0, MEM_RELEASE) };

    for (i, number) in pages.iter().enumerate() {
        let (section, index) = page_pool::lookup(*number).ok_or(ERROR_INVALID_PARAMETER)?;
        let target = unsafe { base.add(i * PAGE) };
        let view = unsafe {
            MapViewOfFileEx(
                section as *mut c_void,
                FILE_MAP_ALL_ACCESS,
                0,
                (index * PAGE) as u32,
                PAGE,
                target,
            )
        };
        if view.is_null() {
            return Err(unsafe { GetLastError() });
        }
    }
    Ok(pages.len())
}

/// Unmap a previously mapped contiguous range.
pub fn unmap(base: *mut c_void, pages: usize) -> Result<usize, u32> {
    if base.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // Mapped views must be released with UnmapViewOfFile, not VirtualFree(MEM_RELEASE).
    let n = pages.max(1);
    for i in 0..n {
        let view = unsafe { base.add(i * PAGE) };
        let ok = unsafe { UnmapViewOfFile(view) };
        if ok == 0 {
            return Err(unsafe { GetLastError() });
        }
    }
    Ok(n)
}
