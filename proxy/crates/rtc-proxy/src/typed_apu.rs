//! typed_apu.rs — APU memory heap (apu.h) + ACP HAL shape contexts (acphal.h), module `apu_x`
//! (acphal.dll). Contract MEASURED from the local GDKX 10.0.26100.9661 headers; summary in
//! docs/evidence/P-0059/apu-contract.txt and docs/evidence/P-0060/acphal-xapu-layouts.txt.
//!
//! DIAG bridge under `RTC_APU=1|heap` (default OFF: every entry point keeps the old honest
//! E_NOTIMPL). It maps the console APU address space onto one real VirtualAlloc reservation:
//! `APU_ADDRESS` is the offset from the reservation base, so title arithmetic on the token works.
//! This is a memory bridge only: XApu decode/convert is NOT emulated (SILENT-AUDIO DIAG).
#![allow(non_snake_case, unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use crate::typed_common::{
    apu_bridge_enabled, apu_nullcodec, ensure_init, hex, read_bytes_guarded, trace, writable_len,
    E_INVALIDARG, E_NOTIMPL, E_POINTER, S_OK,
};

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const FACILITY_APU: u32 = 0xACA;
const FACILITY_ACP: u32 = 0xAC8;
const fn hr(facility: u32, code: u32) -> i32 {
    (0x8000_0000 | (facility << 16) | code) as i32
}
const APU_E_HEAP_ALREADY_ALLOCATED: i32 = hr(FACILITY_APU, 0x001);
const APU_E_HEAP_NOT_ALLOCATED: i32 = hr(FACILITY_APU, 0x002);
const ACP_E_ALREADY_ALLOCATED: i32 = hr(FACILITY_ACP, 0x001);
const ACP_E_NOT_ALLOCATED: i32 = hr(FACILITY_ACP, 0x002);

const APU_ALLOC_CACHED: u32 = 0x1;
const APU_ALLOC_NONCACHED: u32 = 0x2;
/// 64 KiB guard before the arenas: token 0 is never a valid APU address.
const GUARD: u32 = 0x1_0000;
const DEFAULT_NONCACHED: u32 = 1 << 20;
const PAGE: usize = 0x1000;

const MEM_RESERVE: u32 = 0x2000;
const MEM_COMMIT: u32 = 0x1000;
const PAGE_READWRITE: u32 = 0x04;

/// `pragma pack(1)` SHAPE_CONTEXTS from acphal.h: 6 UINT32 counts, 6 pointers, 6 APU_ADDRESS.
pub const SHAPE_CONTEXTS_BYTES: usize = 96;
const SHAPE_PTR_OFF: usize = 24;
const SHAPE_TOKEN_OFF: usize = 72;
/// sizeof from the GDKX C_ASSERT lines: SRC 32, EQCOMP 160, FILTVOL 32, DMA 16, XMA 64, PCM 32.
const SHAPE_ELEMENT: [u32; 6] = [32, 160, 32, 16, 64, 32];
const SHAPE_ALIGN: u32 = 64;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, prot: u32) -> *mut c_void;
}

/// Pure offset allocator; unit-tested offline (alignment, split, free, coalesce).
#[derive(Debug, Default)]
struct Arena {
    free: Vec<(u32, u32)>,
    allocs: BTreeMap<u32, u32>,
}

impl Arena {
    fn new(start: u32, end: u32) -> Self {
        let mut arena = Arena::default();
        if end > start {
            arena.free.push((start, end - start));
        }
        arena
    }

    fn alloc(&mut self, size: u32, align: u32) -> Option<u32> {
        if size == 0 || !align.is_power_of_two() {
            return None;
        }
        for i in 0..self.free.len() {
            let (off, len) = self.free[i];
            let aligned = (off as u64 + align as u64 - 1) & !(align as u64 - 1);
            let pad = (aligned - off as u64) as u32;
            let total = pad as u64 + size as u64;
            if len as u64 >= total {
                self.free.remove(i);
                if pad > 0 {
                    self.free.push((off, pad));
                }
                let after = aligned as u32 + size;
                if after < off + len {
                    self.free.push((after, off + len - after));
                }
                self.free.sort();
                self.allocs.insert(aligned as u32, size);
                return Some(aligned as u32);
            }
        }
        None
    }

    fn free(&mut self, off: u32) -> bool {
        let Some(size) = self.allocs.remove(&off) else {
            return false;
        };
        self.free.push((off, size));
        self.free.sort();
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(self.free.len());
        for (off, len) in self.free.drain(..) {
            if let Some(last) = merged.last_mut() {
                if last.0 + last.1 == off {
                    last.1 += len;
                    continue;
                }
            }
            merged.push((off, len));
        }
        self.free = merged;
        true
    }

    fn owns(&self, off: u32) -> bool {
        self.allocs.contains_key(&off)
    }

    fn bytes_in_use(&self) -> u32 {
        self.allocs.values().sum()
    }
}

struct Heap {
    base: usize,
    cached: Arena,
    noncached: Arena,
    shape: Option<Vec<(u32, u32)>>,
    declared_noncached: u32,
}

static HEAP: Mutex<Option<Heap>> = Mutex::new(None);

fn heap_lock() -> MutexGuard<'static, Option<Heap>> {
    HEAP.lock().unwrap_or_else(|e| e.into_inner())
}

unsafe fn commit(base: usize, off: u32, size: u32) -> bool {
    let start = base + off as usize;
    let cstart = start & !(PAGE - 1);
    let end = start.saturating_add(size as usize);
    let cend = (end + PAGE - 1) & !(PAGE - 1);
    !VirtualAlloc(cstart as *mut c_void, cend - cstart, MEM_COMMIT, PAGE_READWRITE).is_null()
}

fn round64k(v: u32) -> u32 {
    v.saturating_add(0xFFFF) & !0xFFFF
}

fn valid_alignment(alignment: u32) -> bool {
    alignment >= 4 && alignment.is_power_of_two()
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_apu_create_heap(cached: u32, noncached: u32) -> i32 {
    ensure_init();
    let noncached = if noncached == 0 { DEFAULT_NONCACHED } else { noncached };
    if !apu_bridge_enabled() {
        trace(&format!(
            "ApuCreateHeap cached={cached:#x} noncached={noncached:#x} -> E_NOTIMPL (RTC_APU off)"
        ));
        return E_NOTIMPL;
    }
    if cached == 0 {
        return E_INVALIDARG;
    }
    // HYPOTHESIS: the console APU heap rounds each size to 64 KiB. The measured image asks
    // 0x226e00 non-cached but allocates 0x228580 (350 XMA contexts + one ApuAlloc), which fits
    // 0x230000. apu.h does not state the granularity; the overflow line below makes it visible.
    let req_cached = cached;
    let req_noncached = noncached;
    let cached = round64k(cached);
    let noncached = round64k(noncached);
    let total = GUARD as u64 + cached as u64 + noncached as u64;
    if total > u32::MAX as u64 {
        trace(&format!(
            "ApuCreateHeap cached={cached:#x} noncached={noncached:#x} -> E_INVALIDARG (token space)"
        ));
        return E_INVALIDARG;
    }
    let mut guard = heap_lock();
    if guard.is_some() {
        return APU_E_HEAP_ALREADY_ALLOCATED;
    }
    let base = VirtualAlloc(core::ptr::null_mut(), total as usize, MEM_RESERVE, PAGE_READWRITE);
    if base.is_null() {
        trace(&format!(
            "ApuCreateHeap cached={cached:#x} noncached={noncached:#x} -> E_OUTOFMEMORY (reserve {total:#x})"
        ));
        return E_OUTOFMEMORY;
    }
    let cached_end = GUARD + cached;
    *guard = Some(Heap {
        base: base as usize,
        cached: Arena::new(GUARD, cached_end),
        noncached: Arena::new(cached_end, cached_end + noncached),
        shape: None,
        declared_noncached: req_noncached,
    });
    trace(&format!(
        "ApuCreateHeap req={req_cached:#x}/{req_noncached:#x} rounded={cached:#x}/{noncached:#x} -> base={base:p} cached_arena=[{GUARD:#x},{cached_end:#x}) noncached_arena=[{cached_end:#x},{:#x}) S_OK (DIAG silent-audio, real VirtualAlloc, 64K HYPOTHESIS)",
        cached_end + noncached
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_apu_alloc(
    va_out: *mut *mut c_void,
    pa_out: *mut u32,
    size: u32,
    alignment: u32,
    flags: u32,
) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        return E_NOTIMPL;
    }
    // apu.h: physicalAddress is _Out_opt_; titles may pass NULL and use only the VA.
    if va_out.is_null() {
        return E_POINTER;
    }
    *va_out = core::ptr::null_mut();
    if !pa_out.is_null() {
        *pa_out = 0;
    }
    if size == 0 || !valid_alignment(alignment) || (flags != APU_ALLOC_CACHED && flags != APU_ALLOC_NONCACHED) {
        trace(&format!(
            "ApuAlloc size={size:#x} align={alignment} flags={flags:#x} -> E_INVALIDARG"
        ));
        return E_INVALIDARG;
    }
    let mut guard = heap_lock();
    let Some(heap) = guard.as_mut() else {
        trace("ApuAlloc -> APU_E_HEAP_NOT_ALLOCATED");
        return APU_E_HEAP_NOT_ALLOCATED;
    };
    let arena = if flags == APU_ALLOC_NONCACHED {
        &mut heap.noncached
    } else {
        &mut heap.cached
    };
    let Some(off) = arena.alloc(size, alignment) else {
        trace(&format!(
            "ApuAlloc size={size:#x} align={alignment} flags={flags:#x} -> E_OUTOFMEMORY (arena)"
        ));
        return E_OUTOFMEMORY;
    };
    if !commit(heap.base, off, size) {
        arena.free(off);
        trace(&format!(
            "ApuAlloc size={size:#x} align={alignment} flags={flags:#x} off={off:#x} -> E_OUTOFMEMORY (commit)"
        ));
        return E_OUTOFMEMORY;
    }
    let va = (heap.base + off as usize) as *mut c_void;
    *va_out = va;
    if !pa_out.is_null() {
        *pa_out = off;
    }
    if flags == APU_ALLOC_NONCACHED && heap.noncached.bytes_in_use() > heap.declared_noncached {
        trace(&format!(
            "ApuAlloc OVERFLOW noncached in_use={:#x} > declared={:#x} (covered by 64K rounding; MEASURE the console granularity)",
            heap.noncached.bytes_in_use(),
            heap.declared_noncached
        ));
    }
    trace(&format!(
        "ApuAlloc size={size:#x} align={alignment} flags={flags:#x} -> va={va:p} token={off:#x} pa_out={} S_OK",
        if pa_out.is_null() { "null" } else { "written" }
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_apu_free(va: *mut c_void) {
    if !apu_bridge_enabled() || va.is_null() {
        return;
    }
    let mut guard = heap_lock();
    let Some(heap) = guard.as_mut() else {
        return;
    };
    let off = (va as usize).wrapping_sub(heap.base) as u32;
    let freed = heap.cached.free(off) || heap.noncached.free(off);
    trace(&format!("ApuFree va={va:p} token={off:#x} freed={freed}"));
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_apu_map_virtual_address(va: *const c_void) -> u32 {
    if !apu_bridge_enabled() || va.is_null() {
        return 0;
    }
    let guard = heap_lock();
    let Some(heap) = guard.as_ref() else {
        return 0;
    };
    let off = (va as usize).wrapping_sub(heap.base) as u32;
    if heap.cached.owns(off) || heap.noncached.owns(off) { off } else { 0 }
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_apu_map_apu_address(token: u32) -> *mut c_void {
    if !apu_bridge_enabled() || token == 0 {
        return core::ptr::null_mut();
    }
    let guard = heap_lock();
    let Some(heap) = guard.as_ref() else {
        return core::ptr::null_mut();
    };
    if heap.cached.owns(token) || heap.noncached.owns(token) {
        (heap.base + token as usize) as *mut c_void
    } else {
        core::ptr::null_mut()
    }
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_apu_is_virtual_address_valid(va: *const c_void, alignment: u32) -> bool {
    if !apu_bridge_enabled() || va.is_null() || alignment == 0 || !alignment.is_power_of_two() {
        return false;
    }
    let guard = heap_lock();
    let Some(heap) = guard.as_ref() else {
        return false;
    };
    let off = (va as usize).wrapping_sub(heap.base) as u32;
    let owned = heap.cached.owns(off) || heap.noncached.owns(off);
    if owned && off % alignment != 0 {
        trace(&format!(
            "ApuIsVirtualAddressValid token={off:#x} align={alignment} -> false (token alignment)"
        ));
    }
    owned && off % alignment == 0
}

/// `STDAPI AcpHalAllocateShapeContexts(SHAPE_CONTEXTS*)`, packed 96-byte struct. Allocates each
/// non-zero context array from the NON-CACHED arena and writes both the CPU pointer and the APU
/// token (contract: acphal.h). Only one allocation is allowed until ReleaseShapeContexts.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_acphal_allocate_shape_contexts(ctx: *mut c_void) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        trace(&format!(
            "AcpHalAllocateShapeContexts ctx={ctx:p} -> E_NOTIMPL (RTC_APU off)"
        ));
        return E_NOTIMPL;
    }
    if ctx.is_null() || writable_len(ctx as usize, SHAPE_CONTEXTS_BYTES) < SHAPE_CONTEXTS_BYTES {
        return E_INVALIDARG;
    }
    let bytes = read_bytes_guarded(ctx as usize, SHAPE_CONTEXTS_BYTES);
    let counts: Vec<u32> = (0..6)
        .map(|i| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap()))
        .collect();
    if counts[0] != 0 || counts[5] != 0 {
        if counts[0] != counts[4] + counts[5] {
            trace(&format!(
                "AcpHalAllocateShapeContexts counts={counts:?} -> E_INVALIDARG (src != xma+pcm)"
            ));
            return E_INVALIDARG;
        }
    }
    let mut guard = heap_lock();
    let Some(heap) = guard.as_mut() else {
        trace("AcpHalAllocateShapeContexts -> APU_E_HEAP_NOT_ALLOCATED");
        return APU_E_HEAP_NOT_ALLOCATED;
    };
    if heap.shape.is_some() {
        return ACP_E_ALREADY_ALLOCATED;
    }
    let mut plan: Vec<(usize, u32, u32)> = Vec::new();
    for i in 0..6 {
        if counts[i] == 0 {
            continue;
        }
        let Some(size) = counts[i].checked_mul(SHAPE_ELEMENT[i]) else {
            return E_INVALIDARG;
        };
        let Some(off) = heap.noncached.alloc(size, SHAPE_ALIGN) else {
            for (_, off, _) in plan.drain(..) {
                heap.noncached.free(off);
            }
            trace(&format!(
                "AcpHalAllocateShapeContexts counts={counts:?} -> E_OUTOFMEMORY at array {i}"
            ));
            return E_OUTOFMEMORY;
        };
        if !commit(heap.base, off, size) {
            heap.noncached.free(off);
            for (_, off, _) in plan.drain(..) {
                heap.noncached.free(off);
            }
            return E_OUTOFMEMORY;
        }
        plan.push((i, off, size));
    }
    for (i, off, _) in &plan {
        let va = (heap.base + *off as usize) as u64;
        core::ptr::write_unaligned((ctx as usize + SHAPE_PTR_OFF + i * 8) as *mut u64, va);
        core::ptr::write_unaligned((ctx as usize + SHAPE_TOKEN_OFF + i * 4) as *mut u32, *off);
    }
    let in_use = heap.noncached.bytes_in_use();
    heap.shape = Some(plan.iter().map(|(_, off, size)| (*off, *size)).collect());
    trace(&format!(
        "AcpHalAllocateShapeContexts counts={counts:?} arrays={} noncached_in_use={in_use:#x} -> S_OK (base={:#x})",
        plan.len(),
        heap.base
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_acphal_release_shape_contexts() -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        return E_NOTIMPL;
    }
    let mut guard = heap_lock();
    let Some(heap) = guard.as_mut() else {
        return APU_E_HEAP_NOT_ALLOCATED;
    };
    let Some(plan) = heap.shape.take() else {
        return ACP_E_NOT_ALLOCATED;
    };
    for (off, _) in &plan {
        heap.noncached.free(*off);
    }
    trace(&format!("AcpHalReleaseShapeContexts arrays={} -> S_OK", plan.len()));
    S_OK
}

struct AcpCommand {
    typ: u32,
    id: u64,
    frame: u32,
    notification: u32,
    payload: Vec<u8>,
}

const ACP_BLACKBOX_CAP: usize = 1024;
static ACP_BLACKBOX: Mutex<Vec<AcpCommand>> = Mutex::new(Vec::new());
static ACP_SPIN: AtomicU32 = AtomicU32::new(0);

/// `IAcpHal` from acphal.h is a COM-shaped object with SIX methods after creation:
/// 0 Connect(numCommands, numMessages), 1 Disconnect, 2 SubmitCommand(type, id, frame, data,
/// notification), 3 PopMessage(msg) -> bool, 4 GetNumMessages -> u32, 5 Release.
#[repr(C)]
struct AcpHalObj {
    vtbl: *const usize,
    connected: AtomicU32,
}

const ACPHAL_CONNECT: usize = 0;
const ACPHAL_DISCONNECT: usize = 1;
const ACPHAL_SUBMIT: usize = 2;
const ACPHAL_POP: usize = 3;
const ACPHAL_COUNT: usize = 4;
const ACPHAL_RELEASE: usize = 5;
const ACPHAL_SLOTS: usize = 6;

unsafe extern "system" fn acphal_connect(this: *mut c_void, num_commands: u32, num_messages: u32) -> i32 {
    if this.is_null() || num_commands == 0 {
        return E_INVALIDARG;
    }
    let obj = unsafe { &*(this as *const AcpHalObj) };
    obj.connected.store(1, Ordering::Relaxed);
    // DIAG silent-audio: the ACP command/message queues are not backed by a decoder. No
    // out-parameter is produced here; SubmitCommand is refused honestly below.
    trace(&format!(
        "AcpHal::Connect numCommands={num_commands} numMessages={num_messages} -> S_OK (DIAG queues, no decoder)"
    ));
    S_OK
}

unsafe extern "system" fn acphal_disconnect(this: *mut c_void) -> i32 {
    if this.is_null() {
        return E_POINTER;
    }
    let obj = unsafe { &*(this as *const AcpHalObj) };
    let was = obj.connected.swap(0, Ordering::Relaxed);
    trace(&format!("AcpHal::Disconnect connected={was} -> S_OK"));
    S_OK
}

unsafe extern "system" fn acphal_submit(
    this: *mut c_void,
    command: u32,
    command_id: u64,
    audio_frame: u32,
    data: *const c_void,
    notification: u32,
) -> i32 {
    let connected = if this.is_null() {
        false
    } else {
        unsafe { &*(this as *const AcpHalObj) }.connected.load(Ordering::Relaxed) != 0
    };
    if apu_nullcodec() && connected {
        let payload = if data.is_null() {
            Vec::new()
        } else {
            read_bytes_guarded(data as usize, 128)
        };
        let mut box_ = ACP_BLACKBOX.lock().unwrap_or_else(|e| e.into_inner());
        if box_.len() < ACP_BLACKBOX_CAP {
            box_.push(AcpCommand {
                typ: command,
                id: command_id,
                frame: audio_frame,
                notification,
                payload: payload.clone(),
            });
        } else {
            trace(&format!(
                "AcpHal::SubmitCommand BLACKBOX FULL cap={ACP_BLACKBOX_CAP} type={command} -> S_OK (dropped from log)"
            ));
        }
        drop(box_);
        ACP_SPIN.store(0, Ordering::Relaxed);
        if notification != 0 {
            let va = rtc_typed_apu_map_apu_address(notification);
            if !va.is_null() && writable_len(va as usize, 4) >= 4 {
                core::ptr::write_unaligned(va as *mut u32, 1);
                trace(&format!(
                    "AcpHal::SubmitCommand notif={notification:#x} -> completion word set (DIAG dry)"
                ));
            } else {
                trace(&format!(
                    "AcpHal::SubmitCommand notif={notification:#x} -> NOT an owned APU token (completion not written)"
                ));
            }
        }
        trace(&format!(
            "AcpHal::SubmitCommand type={command} id={command_id:#x} frame={audio_frame:#x} notif={notification:#x} data={} -> S_OK (NULLCODEC DIAG sink, NO decode, NO message)",
            hex(&payload)
        ));
        return S_OK;
    }
    trace(&format!(
        "AcpHal::SubmitCommand type={command} id={command_id:#x} frame={audio_frame:#x} notif={notification:#x} connected={connected} -> E_NOTIMPL (decode not emulated)"
    ));
    E_NOTIMPL
}

unsafe extern "system" fn acphal_pop_message(this: *mut c_void, _message: *mut c_void) -> bool {
    let _ = this;
    let n = ACP_SPIN.fetch_add(1, Ordering::Relaxed) + 1;
    if matches!(n, 1000 | 10_000 | 100_000 | 1_000_000) {
        trace(&format!(
            "AcpHal::PopMessage SPIN count={n} no messages produced -> probable HANG (title waits for a message)"
        ));
    }
    false
}

unsafe extern "system" fn acphal_num_messages(_this: *mut c_void) -> u32 {
    let n = ACP_SPIN.fetch_add(1, Ordering::Relaxed) + 1;
    if matches!(n, 1000 | 10_000 | 100_000 | 1_000_000) {
        trace(&format!(
            "AcpHal::GetNumMessages SPIN count={n} -> probable HANG"
        ));
    }
    0
}

unsafe extern "system" fn acphal_release(this: *mut c_void) {
    if this.is_null() {
        return;
    }
    drop(unsafe { Box::from_raw(this as *mut AcpHalObj) });
    trace("AcpHal::Release object freed");
}

fn acphal_vtbl() -> *const usize {
    static V: OnceLock<[usize; ACPHAL_SLOTS]> = OnceLock::new();
    V.get_or_init(|| {
        [
            acphal_connect as usize,
            acphal_disconnect as usize,
            acphal_submit as usize,
            acphal_pop_message as usize,
            acphal_num_messages as usize,
            acphal_release as usize,
        ]
    })
    .as_ptr()
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_acphal_create(out: *mut *mut c_void) -> i32 {
    ensure_init();
    if out.is_null() {
        return E_POINTER;
    }
    *out = core::ptr::null_mut();
    if !apu_bridge_enabled() {
        trace(&format!(
            "AcpHalCreate out={out:p} -> E_NOTIMPL (RTC_APU off)"
        ));
        return E_NOTIMPL;
    }
    let object = Box::into_raw(Box::new(AcpHalObj {
        vtbl: acphal_vtbl(),
        connected: AtomicU32::new(0),
    }));
    *out = object as *mut c_void;
    trace(&format!(
        "AcpHalCreate out={out:p} -> object={object:p} vtbl={:p} S_OK (DIAG IAcpHal)",
        acphal_vtbl()
    ));
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apu_error_codes_match_the_header_macros() {
        // MAKE_HRESULT(SEVERITY_ERROR, FACILITY_APU, code)
        assert_eq!(APU_E_HEAP_ALREADY_ALLOCATED as u32, 0x8ACA_0001);
        assert_eq!(APU_E_HEAP_NOT_ALLOCATED as u32, 0x8ACA_0002);
        assert_eq!(ACP_E_ALREADY_ALLOCATED as u32, 0x8AC8_0001);
    }

    #[test]
    fn shape_contexts_layout_is_the_packed_96_bytes() {
        assert_eq!(SHAPE_CONTEXTS_BYTES, 24 + 6 * 8 + 6 * 4);
        assert_eq!(SHAPE_PTR_OFF, 24);
        assert_eq!(SHAPE_TOKEN_OFF, 72);
        assert_eq!(SHAPE_ELEMENT.iter().sum::<u32>(), 336);
    }

    #[test]
    fn console_64k_rounding_covers_the_measured_noncached_split() {
        assert_eq!(round64k(0), 0);
        assert_eq!(round64k(0x226e00), 0x230000);
        assert_eq!(round64k(0x228580), 0x230000);
        assert_eq!(round64k(0x1_0000), 0x1_0000);
    }

    #[test]
    fn arena_align_split_free_coalesce() {
        let mut a = Arena::new(0x1000, 0x1_1000);
        let x = a.alloc(0x100, 0x1000).unwrap();
        assert_eq!(x, 0x1000);
        let y = a.alloc(0x10, 4).unwrap();
        assert_eq!(y, 0x1100);
        assert!(a.free(x));
        assert!(a.free(y));
        assert_eq!(a.bytes_in_use(), 0);
        assert_eq!(a.free, vec![(0x1000, 0x1_0000)]);
    }

    #[test]
    fn arena_oom_and_rejects() {
        let mut a = Arena::new(0, 0x100);
        assert!(a.alloc(0, 4).is_none());
        assert!(a.alloc(0x100, 3).is_none());
        assert!(a.alloc(0x200, 4).is_none());
        assert!(a.alloc(0x100, 4).is_some());
        assert!(a.alloc(1, 1).is_none());
    }

    #[test]
    fn allocation_alignment_is_token_relative() {
        let mut a = Arena::new(0x10000, 0x20000);
        let off = a.alloc(0x40, 0x1000).unwrap();
        assert_eq!(off % 0x1000, 0);
        assert_eq!(a.alloc(0x40, 0x1000).unwrap(), off + 0x1000);
    }
}
