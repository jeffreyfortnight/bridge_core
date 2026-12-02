//! alloc_shim: typed wrappers for the 12 signatures taken from the local SDK header (MEASURED, see RQ-0003).
//! Compiled only when RTC_PROXY_MODULE=alloc_shim. The export names come from exports/alloc_shim.txt
//! (`free` etc. are mapped to the internal `rtc_t_*` symbols by the generated .def, so they never clash
//! with the CRT).
//!
//! v0 = observe-only: where a real, behaviour-preserving implementation exists (heap / VirtualAlloc)
//! it is used; where none exists (physical pages, transfer, WS stats, tools memory) the wrapper returns
//! the policy value (default 0 = "not supported", SetLastError(ERROR_NOT_SUPPORTED)) and says so in the log.
use crate::generated::*;
use crate::runtime::{note, typed_ret};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering::*};

type BOOL = i32;
const ERROR_NOT_SUPPORTED: u32 = 50;
const HEAP_ZERO_MEMORY: u32 = 8;
const WS_STATS_SIZE: usize = 120; // MEASURED from the header: 120 bytes, align 8

#[link(name = "kernel32")]
extern "system" {
    fn GetProcessHeap() -> *mut c_void;
    fn HeapCreate(options: u32, initial: usize, maximum: usize) -> *mut c_void;
    fn HeapDestroy(h: *mut c_void) -> i32;
    fn HeapAlloc(h: *mut c_void, flags: u32, bytes: usize) -> *mut c_void;
    fn HeapFree(h: *mut c_void, flags: u32, p: *mut c_void) -> i32;
    fn VirtualAlloc(addr: *mut c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
    fn SetLastError(code: u32);
}

static HEAP: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Private growable heap, created lazily on the first call (never in DllMain).
fn heap() -> *mut c_void {
    let h = HEAP.load(Acquire);
    if !h.is_null() {
        return h;
    }
    unsafe {
        let mut n = HeapCreate(0, 0, 0);
        let own = !n.is_null();
        if !own {
            n = GetProcessHeap();
        }
        match HEAP.compare_exchange(null_mut(), n, AcqRel, Acquire) {
            Ok(_) => n,
            Err(cur) => {
                if own {
                    HeapDestroy(n);
                }
                cur
            }
        }
    }
}

// Zeroed memory: a correct program cannot depend on garbage, a buggy one is made deterministic.
// Alignment: HeapAlloc gives 16 bytes on x64. The alignment field inside `Attributes` is UNKNOWN
// (encoding not in the data I have), so over-aligned requests are NOT honoured in v0. The sampled
// Attributes values (PARGS lines) are the evidence needed to implement it.
fn alloc_impl(idx: usize, size: usize, attr: u64) -> *mut c_void {
    let p = unsafe { HeapAlloc(heap(), HEAP_ZERO_MEMORY, size) };
    note(idx, [size as u64, attr, 0, 0], p as usize as u64);
    p
}

fn free_impl(idx: usize, addr: *mut c_void, attr: u64) {
    if !addr.is_null() {
        // Only pointers returned by alloc/alloc_default may arrive here (HYPOTHESIS). A foreign pointer
        // (e.g. from virtual_alloc) would corrupt the heap; the log shows addr values to catch that.
        unsafe { HeapFree(heap(), 0, addr) };
    }
    note(idx, [addr as usize as u64, attr, 0, 0], 0);
}

/// No real implementation: report, return the policy value, set a clear error.
fn unsupported(idx: usize, args: [u64; 4]) -> u64 {
    let v = typed_ret(idx, args);
    if v == 0 {
        unsafe { SetLastError(ERROR_NOT_SUPPORTED) };
    }
    note(idx, args, v);
    v
}

#[no_mangle]
pub extern "system" fn rtc_t_alloc(size: usize, attributes: u64) -> *mut c_void {
    alloc_impl(SLOT_ALLOC, size, attributes)
}

#[no_mangle]
pub extern "system" fn rtc_t_alloc_default(size: usize, attributes: u64) -> *mut c_void {
    alloc_impl(SLOT_ALLOC_DEFAULT, size, attributes)
}

#[no_mangle]
pub extern "system" fn rtc_t_free(address: *mut c_void, attributes: u64) {
    free_impl(SLOT_FREE, address, attributes)
}

#[no_mangle]
pub extern "system" fn rtc_t_free_default(address: *mut c_void, attributes: u64) {
    free_impl(SLOT_FREE_DEFAULT, address, attributes)
}

/// Only 4 of 5 parameters are sampled (ABI v1 keeps rcx,rdx,r8,r9); `xmem_flags` is passed in slot 3,
/// `page_protection` is not logged. `xmem_flags` has no Win32 equivalent and is ignored (UNKNOWN encoding).
#[no_mangle]
pub extern "system" fn rtc_t_virtual_alloc(
    base_address: *mut c_void,
    size: usize,
    allocation_type: u32,
    xmem_flags: u64,
    page_protection: u32,
) -> *mut c_void {
    let p = unsafe { VirtualAlloc(base_address, size, allocation_type, page_protection) };
    note(
        SLOT_VIRTUAL_ALLOC,
        [base_address as usize as u64, size as u64, allocation_type as u64, xmem_flags],
        p as usize as u64,
    );
    p
}

#[no_mangle]
pub extern "system" fn rtc_t_alloc_physical_pages(xmem_flags: u64, number_of_pages: *mut usize, page_array: *mut usize) -> BOOL {
    unsupported(
        SLOT_ALLOC_PHYSICAL_PAGES,
        [xmem_flags, number_of_pages as usize as u64, page_array as usize as u64, 0],
    ) as BOOL
}

#[no_mangle]
pub extern "system" fn rtc_t_free_physical_pages(number_of_pages: usize, page_array: *const usize) -> BOOL {
    unsupported(SLOT_FREE_PHYSICAL_PAGES, [number_of_pages as u64, page_array as usize as u64, 0, 0]) as BOOL
}

#[no_mangle]
pub extern "system" fn rtc_t_map_physical_pages(
    virtual_address: *mut c_void,
    number_of_pages: usize,
    page_array: *const usize,
) -> *mut c_void {
    unsupported(
        SLOT_MAP_PHYSICAL_PAGES,
        [virtual_address as usize as u64, number_of_pages as u64, page_array as usize as u64, 0],
    ) as usize as *mut c_void
}

#[no_mangle]
pub extern "system" fn rtc_t_map_physical_pages_scatter(
    virtual_address_array: *mut *mut c_void,
    number_of_pages: usize,
    page_array: *const usize,
) -> BOOL {
    unsupported(
        SLOT_MAP_PHYSICAL_PAGES_SCATTER,
        [virtual_address_array as usize as u64, number_of_pages as u64, page_array as usize as u64, 0],
    ) as BOOL
}

#[no_mangle]
pub extern "system" fn rtc_t_transfer_memory(transfer_type: u32, transfer_size: usize) -> BOOL {
    unsupported(SLOT_TRANSFER_MEMORY, [transfer_type as u64, transfer_size as u64, 0, 0]) as BOOL
}

/// Default (policy 0): FALSE and the 120-byte struct is left untouched.
/// Experiment (env RTC_PROXY_RET_ALLOC_SHIM_<SYMBOL>=1): TRUE and the struct is zero-filled.
#[no_mangle]
pub extern "system" fn rtc_t_get_ws_stats(working_set_flags: u32, statistics: *mut c_void) -> BOOL {
    let args = [working_set_flags as u64, statistics as usize as u64, 0, 0];
    let v = typed_ret(SLOT_GET_WS_STATS, args);
    if v != 0 && !statistics.is_null() && (statistics as usize) % 8 == 0 {
        unsafe { std::ptr::write_bytes(statistics as *mut u8, 0, WS_STATS_SIZE) };
    }
    if v == 0 {
        unsafe { SetLastError(ERROR_NOT_SUPPORTED) };
    }
    note(SLOT_GET_WS_STATS, args, v);
    v as BOOL
}

#[no_mangle]
pub extern "system" fn rtc_t_is_tools_mem_available() -> BOOL {
    unsupported(SLOT_IS_TOOLS_MEM_AVAILABLE, [0; 4]) as BOOL
}
