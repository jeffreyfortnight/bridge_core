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
/// Base interfaces below ID3D12DescriptorHeap; the wrapper implements them itself, so QI must
/// return the wrapper and never the raw PC pointer. GUIDs from the local Windows SDK d3d12.h.
/// ID3D12Object {c4fec28f-7966-4e95-9f94-f431cb56c3b8}
const IID_D3D12_OBJECT: Guid = Guid {
    d1: 0xc4fe_c28f,
    d2: 0x7966,
    d3: 0x4e95,
    d4: [0x9f, 0x94, 0xf4, 0x31, 0xcb, 0x56, 0xc3, 0xb8],
};
/// ID3D12DeviceChild {905db94b-a00c-4140-9df5-2b64ca9ea357}
const IID_D3D12_DEVICE_CHILD: Guid = Guid {
    d1: 0x905d_b94b,
    d2: 0xa00c,
    d3: 0x4140,
    d4: [0x9d, 0xf5, 0x2b, 0x64, 0xca, 0x9e, 0xa3, 0x57],
};
/// ID3D12Pageable {63ee58fb-1268-4835-86da-f008ce62f0d6}
const IID_D3D12_PAGEABLE: Guid = Guid {
    d1: 0x63ee_58fb,
    d2: 0x1268,
    d3: 0x4835,
    d4: [0x86, 0xda, 0xf0, 0x08, 0xce, 0x62, 0xf0, 0xd6],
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
    if g == IID_UNKNOWN
        || g == IID_DESC_HEAP
        || g == IID_D3D12_OBJECT
        || g == IID_D3D12_DEVICE_CHILD
        || g == IID_D3D12_PAGEABLE
    {
        unsafe { heap_add_ref(this) };
        *out = this;
        log(&format!("HEAP QueryInterface iid={} -> wrapper", fmt_guid(&g)));
        return S_OK;
    }
    // Everything else answers E_NOINTERFACE: forwarding would hand the image a raw PC pointer
    // whose console vtable slots do not match (P-0058). GetDevice (slot 7) still forwards, and
    // returning a wrapped device is a separate task.
    log(&format!(
        "HEAP QueryInterface iid={} -> E_NOINTERFACE (honest)",
        fmt_guid(&g)
    ));
    E_NOINTERFACE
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qi_answers_the_wrapper_for_base_iids_and_refuses_unknown() {
        let mut heap = HeapWrap {
            vtbl: core::ptr::null(),
            real: core::ptr::null_mut(),
            refs: AtomicU32::new(1),
            freed: AtomicU32::new(0),
            magic: HEAP_MAGIC,
        };
        let this = &mut heap as *mut HeapWrap as *mut c_void;
        let mut out: *mut c_void = core::ptr::null_mut();
        for iid in [
            IID_UNKNOWN,
            IID_DESC_HEAP,
            IID_D3D12_OBJECT,
            IID_D3D12_DEVICE_CHILD,
            IID_D3D12_PAGEABLE,
        ] {
            let hr = unsafe { heap_query_interface(this, &iid, &mut out) };
            assert_eq!(hr, S_OK);
            assert_eq!(out, this, "base IID must stay on the wrapper");
        }
        let unknown = Guid { d1: 1, d2: 2, d3: 3, d4: [4; 8] };
        let hr = unsafe { heap_query_interface(this, &unknown, &mut out) };
        assert_eq!(hr, E_NOINTERFACE);
        assert!(out.is_null(), "unknown IID must not expose the real heap");
    }
}
