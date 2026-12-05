//! heapwrap.rs - descriptor-heap wrapper for the console ABI.
//!
//! MEASURED (run with slot-0xe logging): the image returns `D3D12_CPU_DESCRIPTOR_HANDLE`
//! from heap slot 9 in **RAX** (`mov r14, rax; mov [rsi+0x20], rax` at `IMG+0x1cf335b`),
//! while the PC runtime returns the 8-byte handle through a **hidden pointer in RDX**
//! (`D3D12Core+0x5c0c0: mov rax,[rcx+0xe0]; mov [rdx],rax; mov rax,rdx; ret`). The image
//! passes RDX=0, so the raw PC heap faults writing to null. Slots 9 and 10 translate that.
//!
//! Non-struct slots are forwarded unchanged. Slot 8 (`GetDesc`) is measured before it is
//! translated: the image uses the IMG order for large struct returns (see devwrap header),
//! which is the opposite of the PC order, so guessing here would corrupt the wrapper.

#![allow(non_snake_case, dead_code, unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use crate::devwrap::{Guid, log};

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;

const IID_UNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
/// ID3D12DescriptorHeap {8efb471d-616c-4f49-90f7-127bb763fa51}
const IID_DESC_HEAP: Guid = Guid {
    d1: 0x8efb_471d,
    d2: 0x616c,
    d3: 0x4f49,
    d4: [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
};

#[repr(C)]
struct HeapWrap {
    vtbl: *const usize,
    real: *mut c_void,
    refs: AtomicU32,
    /// Set once the real PC heap has been released, so a second zero cannot release it twice.
    freed: AtomicU32,
    /// Identifies a HeapWrap so `unwrap` can hand the real PC heap back to the runtime.
    magic: u64,
}

const HEAP_MAGIC: u64 = 0x5254_4845_4150_5753; // "RTHEAPWS"

/// If `p` is one of our heap wrappers, return the real PC heap underneath; otherwise return `p`.
/// A bad pointer is left untouched (VirtualQuery guard, AGENTS §6) so a stale value cannot fault here.
pub unsafe fn unwrap(p: *mut c_void) -> *mut c_void {
    if p.is_null() || !crate::devwrap::readable(p as usize, core::mem::size_of::<HeapWrap>()) {
        return p;
    }
    let w = &*(p as *const HeapWrap);
    if w.magic == HEAP_MAGIC { w.real } else { p }
}

fn fmt_guid(g: &Guid) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.d1, g.d2, g.d3, g.d4[0], g.d4[1], g.d4[2], g.d4[3], g.d4[4], g.d4[5], g.d4[6], g.d4[7]
    )
}

// ---------------------------------------------------------------- IUnknown

unsafe extern "system" fn heap_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() || riid.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let g = unsafe { *riid };
    if g == IID_UNKNOWN || g == IID_DESC_HEAP {
        unsafe { heap_add_ref(this) };
        *out = this;
        log(&format!("HEAP QueryInterface iid={} -> wrapper", fmt_guid(&g)));
        return S_OK;
    }
    // Pageable and friends are not wrapped: their methods are non-struct, so the PC
    // pointer is safe to hand over and the image may pass it back to the device.
    let w = unsafe { &*(this as *const HeapWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        unsafe { core::mem::transmute(*vt) };
    let hr = unsafe { qi(w.real, riid, out) };
    log(&format!(
        "HEAP QueryInterface iid={} -> real hr={:#x} out={:p}",
        fmt_guid(&g), hr as u32, unsafe { *out }
    ));
    hr
}

unsafe extern "system" fn heap_add_ref(this: *mut c_void) -> u32 {
    let w = unsafe { &*(this as *const HeapWrap) };
    w.refs.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn heap_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let w = unsafe { &*(this as *const HeapWrap) };
    let prev = w.refs.fetch_sub(1, Relaxed);
    if prev == 0 {
        // A release without a reference is a caller bug; report zero instead of wrapping to
        // u32::MAX and never release the real heap twice.
        w.refs.store(0, Relaxed);
        return 0;
    }
    let left = prev - 1;
    if left == 0 && w.freed.swap(1, Relaxed) == 0 {
        let vt = unsafe { *(w.real as *const *const usize) };
        let rel: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*vt.add(2)) };
        unsafe { rel(w.real) };
        // The wrapper itself is leaked on purpose, like devwrap/objwrap: a stale pointer inside
        // the image must not become a use-after-free. Freeing it here was the only place in the
        // proxy that did that.
    }
    left
}

// ---------------------------------------------------------------- forwarding

/// `this` is the wrapper for slots 3..8; the real PC object is at `[rcx+8]`.
macro_rules! fwd {
    ($name:ident, $slot:literal) => {
        #[unsafe(naked)]
        unsafe extern "system" fn $name() {
            core::arch::naked_asm!(
                "mov rcx, [rcx + 8]",
                "mov rax, [rcx]",
                "jmp qword ptr [rax + {off}]",
                off = const $slot * 8,
            );
        }
    };
}

// 3..4 Get/SetPrivateData, 5 SetPrivateDataInterface, 6 SetName, 7 GetDevice.
fwd!(fwd_get_private_data, 3);
fwd!(fwd_set_private_data, 4);
fwd!(fwd_set_private_data_interface, 5);
fwd!(fwd_set_name, 6);
fwd!(fwd_get_device, 7);

/// Slot 8: measured, not translated yet. Capture the raw first four register arguments and
/// leave the caller's memory untouched; a wrong-order translation would overwrite the wrapper.
unsafe extern "system" fn heap_get_desc(a0: usize, a1: usize, a2: usize, a3: usize) {
    log(&format!(
        "HEAP GetDesc raw rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} (not translated)",
        a0, a1, a2, a3
    ));
}

// ---------------------------------------------------------------- handle getters

/// Slot 9: the image wants the handle in RAX; the PC call takes `&handle` in RDX.
unsafe extern "system" fn heap_get_cpu_handle(this: *mut c_void) -> usize {
    let w = unsafe { &*(this as *const HeapWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: unsafe extern "system" fn(*mut c_void, *mut usize) -> *mut usize =
        unsafe { core::mem::transmute(*vt.add(9)) };
    let mut handle: usize = 0;
    unsafe { f(w.real, &mut handle) };
    log(&format!("HEAP GetCPUDescriptorHandleForHeapStart -> {:#x}", handle));
    handle
}

/// Slot 10, same shape as slot 9.
unsafe extern "system" fn heap_get_gpu_handle(this: *mut c_void) -> usize {
    let w = unsafe { &*(this as *const HeapWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: unsafe extern "system" fn(*mut c_void, *mut usize) -> *mut usize =
        unsafe { core::mem::transmute(*vt.add(10)) };
    let mut handle: usize = 0;
    unsafe { f(w.real, &mut handle) };
    log(&format!("HEAP GetGPUDescriptorHandleForHeapStart -> {:#x}", handle));
    handle
}

/// Slots 11..15 are not part of the PC descriptor-heap interface; answer honestly.
unsafe extern "system" fn heap_unknown(this: *mut c_void) -> i32 {
    log(&format!("HEAP slot past the PC interface this={:p} -> E_NOTIMPL", this));
    E_NOTIMPL
}

fn vtbl() -> *const usize {
    // The PC interface ends at slot 10; the console one may be longer, and a slot read past the
    // end of this array is an out-of-bounds read. Fill the tail with an honest E_NOTIMPL.
    static V: OnceLock<[usize; 160]> = OnceLock::new();
    V.get_or_init(|| {
        let mut a = [heap_unknown as usize; 160];
        a[0] = heap_query_interface as usize;
        a[1] = heap_add_ref as usize;
        a[2] = heap_release as usize;
        a[3] = fwd_get_private_data as usize;
        a[4] = fwd_set_private_data as usize;
        a[5] = fwd_set_private_data_interface as usize;
        a[6] = fwd_set_name as usize;
        a[7] = fwd_get_device as usize;
        a[8] = heap_get_desc as usize;
        a[9] = heap_get_cpu_handle as usize;
        a[10] = heap_get_gpu_handle as usize;
        a
    })
    .as_ptr()
}

pub unsafe fn wrap(real: *mut c_void) -> *mut c_void {
    let w = Box::into_raw(Box::new(HeapWrap {
        vtbl: vtbl(),
        real,
        refs: AtomicU32::new(1),
        freed: AtomicU32::new(0),
        magic: HEAP_MAGIC,
    }));
    log(&format!("HEAP wrap={:p} real={:p} vtbl={:p} pc_slots=11", w, real, vtbl()));
    w as *mut c_void
}
