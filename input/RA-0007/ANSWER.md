# ANSWER to RQ-0007 — first method call on the Xbox device interface faults inside the PC runtime

Aliases only: `alloc_shim`, `gfx_x`, `cred_x`, `IMG`, `MOD`, `PROXY`. I ask for no real paths, names or symbols.

## 0. How to read the tags

| Tag | Meaning in this document |
|---|---|
| **MEASURED** | Observed on your machine and written in RQ-0007. I measured nothing myself. I have no toolchain and no access to your host. |
| **REPORTED** | Taken from a third party. This includes the third-party layer from your question 1. It also includes the public D3D12 SDK header layout, which I quote from memory and did not re-fetch in this session. |
| **HYPOTHESIS** | My inference. The text says what would confirm or kill it. |
| **UNKNOWN** | Not determinable from RQ-0007. The text says what to log to find out. |

---

## 1. Short verdict

1. **Q1.** Offset `0xd0` is slot 26. **REPORTED:** in the public PC `ID3D12Device` layout this is `GetCustomHeapProperties`. Your third-party layer matches the PC layout **exactly** for every offset you list. **HYPOTHESIS:** the layout is therefore the same on the Xbox interface for slots 0..43. I cannot confirm it for the Xbox interface itself. The IID `{5405c344-…}` is **UNKNOWN** to me.
2. **Q2.** **HYPOTHESIS (high confidence):** the fault is not about the slot or the struct size. Your forwarder passes the arguments to `MOD` in the wrong register order.
   - At the call site, `IMG` passes `rcx = return slot, rdx = this`.
   - `MOD` (PC ABI) expects `rcx = this, rdx = return slot`.
   - Your stub only replaced `rdx` and left `rcx` alone. So `MOD` took the **stack address of the return slot as `this`** and the **device as the return buffer**.
   - The `MOD+0x2430e` read then walks off the top of the stack.
3. **Q3.** Own object plus per-slot adapter stubs. A raw forward is sound only as a bootstrap for slots 0..43. A complete `devwrap.rs` follows in section 5.

---

## 2. Fact ledger

| # | Fact | Tag |
|---|---|---|
| F1 | Call site in `IMG` is `rcx = &ret_slot (rsp+0xd0)`, `rdx = device`, `r8 = 1`, `r9 = 1`, `call [rax+0xd0]`, with `rax = [rdx]`. | **MEASURED** |
| F2 | With the raw device pointer and no wrapper, the fault is identical. | **MEASURED** |
| F3 | At the fault, `rcx = 0x23508ff5a0`, which is 0x1c0 above `rsp = 0x23508ff3e0`. So `rcx` is a stack address. | **MEASURED** |
| F4 | At the fault, `rdi = real device`. | **MEASURED** |
| F5 | The `VEH av` line prints `target=` empty, so the faulting address is not recorded. | **MEASURED** |
| F6 | Your first stub read `this` from `rcx` and crashed inside itself. | **MEASURED** (as you report it) |
| F7 | PC `ID3D12Device` vtable: slots 0..2 are IUnknown, 3..6 are ID3D12Object, 7..43 are ID3D12Device. The full list is in section 5 `NAMES`. Slot 26 = `GetCustomHeapProperties`, 25 = `GetResourceAllocationInfo`, 27 = `CreateCommittedResource`, 7 = `GetNodeCount`, 8 = `CreateCommandQueue`, 9 = `CreateCommandAllocator`, 12 = `CreateCommandList`. | **REPORTED** (public header, from memory) |
| F8 | The third-party offsets (`0xd0`, `0xc8`, `0xd8`, `0x38`, `0x40`, `0x48`, `0x60`) are exactly slots 26, 25, 27, 7, 8, 9, 12. | **REPORTED** (your RQ), consistent with F7 |
| F9 | On the PC, the C binding of the struct-returning methods is `(This, RetVal, args…)`. So `this` is first and the return pointer second. MSVC and clang-cl on x64 do the same for C++ member functions. | **REPORTED** (public header / documented ABI, from memory) |
| F10 | `sizeof(D3D12_HEAP_PROPERTIES)` is **20 bytes** (five `UINT`s), not 32. It does not fit in `RAX`, so it is returned through a hidden pointer. `D3D12_RESOURCE_ALLOCATION_INFO` is 16 bytes (two `UINT64`s), also through a hidden pointer. `LUID` (`GetAdapterLuid`) is 8 bytes and comes back in `RAX`. | **REPORTED** (public header) |
| F11 | The Xbox variant could return a different struct from `GetCustomHeapProperties`. | **UNKNOWN** |
| F12 | The third-party layer has 160 slots. If the IID is a derived Xbox interface, slots 44..159 are Xbox-only extensions. | **REPORTED** + **HYPOTHESIS** |
| F13 | Tripwire: slot `0x26` ×3, then `0x08`. | **MEASURED** |
| F14 | In F13, `0x26` is decimal 26 printed with a `0x` prefix. It means three calls to `GetCustomHeapProperties`, probably heapType DEFAULT/UPLOAD/READBACK, then `CreateCommandQueue`. | **HYPOTHESIS**. If it is really hex, 0x26 = 38 = `GetCopyableFootprints`. That would contradict F1, because F1 says slot 26 in decimal. Please confirm how the tripwire prints it. |
| F15 | "The image asserts on the first non-success" and "three slot-26 calls before slot 8" agree with each other. Slot 26 returns a struct, so there is no HRESULT to check. The first HRESULT-returning call is slot 8. | **HYPOTHESIS** |

---

## 3. Q1 — is `0xd0` really `GetCustomHeapProperties`?

- **F1 + F7:** the call is `[vtbl + 0xd0]`, which is slot 26, which is `GetCustomHeapProperties` in the PC layout. The call-site arguments `r8 = nodeMask = 1`, `r9 = heapType = 1` (DEFAULT) fit a `(nodeMask, heapType)` signature. **HYPOTHESIS: yes.**
- **F8:** your third-party layer matches the PC layout in every offset you cite. For the 0..43 range that is as much confirmation as I can offer without the Xbox headers. **REPORTED, not MEASURED on this interface.**
- **UNKNOWN:** whether the Xbox interface changes any slot in 0..43. It may append slots after 43 or reorder them. Section 7 gives a cheap check. For every slot 0..43 the stub logs the raw `rcx/rdx/r8/r9`, and the self-test compares the result against the real PC call.

Corrections to the question:

- The return struct is **20 bytes, not 32** (F10). "A larger struct than the PC 32 bytes" starts from the wrong number.
- The IID `{5405c344-d457-444e-b4dd-2366e45aee39}` is **UNKNOWN**. The PC `ID3D12Device` has a different IID. The Xbox IID is likely a derived interface that extends `ID3D12Device` (**HYPOTHESIS**).

---

## 4. Q2 — why does `MOD` fault?

### What I think happens

What your forwarder does with the first call:

| | `IMG` passes | Forwarder passes to `MOD` | `MOD` expects (F9) |
|---|---|---|---|
| `rcx` | `&ret_slot` (stack) | `&ret_slot` (unchanged) | `this` |
| `rdx` | wrapper | **real device** | `&ret_slot` |
| `r8` | 1 | 1 | nodeMask |
| `r9` | 1 | 1 | heapType |

So `MOD`:

- treats the stack address as `this` and reads device fields at large offsets from it, which is off the top of the stack (F3, F5);
- treats the real device as the return buffer, which is why `rdi` holds the device (F4);
- would write 20 bytes into the device object if it got that far.

### Two points in the RQ that I read differently

- **"`rdi` holds the real device, so `this` arrived correctly."** I don't read it that way. `rdi` holds the pointer that came in `rdx`. Under the PC ABI that is the return buffer. F4 does not show that `this` was correct. F3 shows the opposite, because `rcx` is a stack address.
- **"So the ABI is the MSVC x64 struct-return convention: `rcx` = return slot, `this` in `rdx`."** Per F9, MSVC passes `this` in `rcx` and the hidden return pointer in `rdx` for member functions. So the order in F1 is not the stock MSVC order. Why `IMG` calls it that way is **UNKNOWN**. **HYPOTHESIS:** this is how the Xbox side declares struct-returning methods. F1 and F2 (the identical fault with no wrapper) are consistent with `IMG` really calling that way.

### What would confirm or kill this (all cheap)

1. **Self-test in `devwrap.rs`.** It calls the real PC device's slot 26 with the PC order, then calls the wrapper's slot 26 with the `IMG` order. If both give the same 20 bytes, the swap is right. The result is logged as `SELFTEST`. This runs without the image.
2. **Log `ExceptionInformation[1]`** in your VEH. That is the faulting address, and F5 shows it is missing. Under the hypothesis it is a stack address plus an offset past the thread stack top.
3. **Check a second struct-returning call site in `IMG`**, for example slot 25 (`GetResourceAllocationInfo`). If the same order (`rcx = ret`, `rdx = this`) shows up there, the convention is general.

### Other candidates from your list

| Candidate | Verdict |
|---|---|
| Wrong slot | **HYPOTHESIS:** unlikely. F1, F7 and F8 agree. |
| Larger return struct | **HYPOTHESIS:** unlikely to be the cause. A larger struct would corrupt the stack, not fault on a read through a stack-address `this`. Also F10: the PC size is 20 bytes. |
| Different argument order | **HYPOTHESIS: this is the cause**, but only for `this` versus the return pointer. `nodeMask` and `heapType` look normal. |
| Something needed before the call | **HYPOTHESIS:** unlikely. A fresh `ID3D12Device` can answer this call. |

---

## 5. Q3 — is forwarding a PC device sound?

**Verdict:**

- **Sound as a bootstrap for slots 0..43, once the argument order is fixed.** Yes.
- **Not sound as the final design.**

Reasons the final design needs more:

1. **Slots 44..159 do not exist on a PC device (F12).** **HYPOTHESIS:** the image will call them. They need your own implementation or a stub that gets the right return value.
2. **The `this`/return-pointer order differs between `IMG` and `MOD` (F1, F9).** Every PC object you hand out (queue, allocator, list, fence, resource, heap, descriptor heap) will eventually be called with the `IMG` order on its struct-returning methods. Examples: `GetDesc` on resource, heap, descriptor heap and queue. **HYPOTHESIS.** Non-struct methods keep the normal order. This slice does **not** wrap those objects.
3. **Xbox memory semantics** (physical pages, fixed virtual addresses, placed resources) will not translate through a plain `CreatePlacedResource` forward. **HYPOTHESIS.** This is out of scope for this slice.

The `devwrap.rs` below is the "own object" design already. It has one wrapper object with an own 160-slot vtable. Each slot is a small stub. A slot can later be replaced with a native translating function through `set_override`. Nothing more is needed to get past slot 26 and slot 8.

### Minimal first slice — which methods, in what order

| Order | Slot | Method | Source | Notes |
|---|---|---|---|---|
| 1 | 26 ×3 | `GetCustomHeapProperties(nodeMask, heapType)` | F13 (observed) | Struct return. Argument order swapped by the stub. |
| 2 | 8 | `CreateCommandQueue(desc, riid, ppv)` | F13 (observed) | First HRESULT call (F15). Risk: the image may pass Xbox-specific queue flags or an Xbox IID, and PC would answer `E_NOINTERFACE`. The stub logs `riid`. |
| 3 | 36 | `CreateFence(initialValue, flags, riid, ppv)` | **HYPOTHESIS** | |
| 4 | 9 | `CreateCommandAllocator(type, riid, ppv)` | **HYPOTHESIS** | |
| 5 | 12 | `CreateCommandList(nodeMask, type, alloc, pso, riid, ppv)` | **HYPOTHESIS** | Has stack arguments. The tail jump keeps them intact. |
| 6 | 14, 15 | `CreateDescriptorHeap`, `GetDescriptorHandleIncrementSize` | **HYPOTHESIS** | |
| 7 | 13, 7 | `CheckFeatureSupport`, `GetNodeCount` | **HYPOTHESIS** | |
| 8 | 3..6 | private data / `SetName` | **HYPOTHESIS** | |

Everything from 3 down is a guess about order. The log will show the real order.

---

## 6. Files

One replacement file: **`devwrap.rs`**. It is complete and self-contained. It uses std only and no external crates.

Not compiled by me. **UNKNOWN: whether it compiles on your 1.98.0 toolchain.** If it does not, send the compiler error text.

What it does:

- owns the wrapper object and a 160-slot vtable;
- implements `QueryInterface` / `AddRef` / `Release` itself;
- forwards slots 3..43 to the real device;
- swaps `rcx`/`rdx` for the struct-returning slots 25 and 26;
- logs and returns `E_NOTIMPL` for slots 44..159;
- exposes `d3d12_xbox_create_device`, which creates the real device, builds the wrapper and runs the self-test.

Contracts you did not touch: `XMemVirtualAlloc`, `D3D12ConfigureVirtualMemoryX`, `XMemAllocatePhysicalPages`, the `cred_x` factory and file objects. None of them are referenced here.

```rust
//! devwrap.rs - ID3D12Device wrapper behind the Xbox device interface.
//!
//! Wrapper object layout (fixed, do not reorder):
//!   +0  vtbl  : *const usize   (our 160-slot table)
//!   +8  real  : *mut c_void    (real PC ID3D12Device)
//!   +16 refs  : u32
//!
//! Calling-convention facts this file relies on:
//!   * IMG calls struct-returning slots as   rcx = &ret, rdx = this, r8.., r9..   (MEASURED at slot 26)
//!   * MOD (PC d3d12.dll) expects            rcx = this, rdx = &ret, r8.., r9..   (REPORTED)
//!   * every other slot: this in rcx (HYPOTHESIS; the log prints raw rcx/rdx so it can be checked)

#![allow(non_snake_case, non_upper_case_globals, dead_code)]
#![allow(unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

// ---------------------------------------------------------------- constants

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;

const SLOT_COUNT: usize = 160; // REPORTED (third-party layer)
const PC_SLOTS: usize = 44; // 0..=43 exist on a PC ID3D12Device
const HI_N: usize = SLOT_COUNT - PC_SLOTS; // 116
const FEATURE_LEVEL_12_0: u32 = 0xC000;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

/// Slots whose return value goes through a hidden pointer (> 8 bytes).
/// 25 GetResourceAllocationInfo (16 B), 26 GetCustomHeapProperties (20 B).
/// 43 GetAdapterLuid returns an 8-byte LUID in RAX, so it is NOT here.
const SRET_SLOTS: [usize; 2] = [25, 26];

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

const IID_UNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
// PC ID3D12Device (REPORTED, from memory)
const IID_PC_DEV: Guid = Guid {
    d1: 0x1898_19f1,
    d2: 0x1db6,
    d3: 0x4b57,
    d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};
// The IID the image passes to the create call (MEASURED in RQ-0007)
const IID_XBOX_DEV: Guid = Guid {
    d1: 0x5405_c344,
    d2: 0xd457,
    d3: 0x444e,
    d4: [0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39],
};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct HeapProps {
    ty: u32,
    cpu_page: u32,
    pool: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
}
const _: () = assert!(core::mem::size_of::<HeapProps>() == 20);
const SENTINEL: HeapProps = HeapProps {
    ty: 0xAAAA_AAAA,
    cpu_page: 0xAAAA_AAAA,
    pool: 0xAAAA_AAAA,
    creation_node_mask: 0xAAAA_AAAA,
    visible_node_mask: 0xAAAA_AAAA,
};

const NAMES: [&str; PC_SLOTS] = [
    "QueryInterface", "AddRef", "Release", "GetPrivateData", "SetPrivateData",
    "SetPrivateDataInterface", "SetName", "GetNodeCount", "CreateCommandQueue",
    "CreateCommandAllocator", "CreateGraphicsPipelineState", "CreateComputePipelineState",
    "CreateCommandList", "CheckFeatureSupport", "CreateDescriptorHeap",
    "GetDescriptorHandleIncrementSize", "CreateRootSignature", "CreateConstantBufferView",
    "CreateShaderResourceView", "CreateUnorderedAccessView", "CreateRenderTargetView",
    "CreateDepthStencilView", "CreateSampler", "CopyDescriptors", "CopyDescriptorsSimple",
    "GetResourceAllocationInfo", "GetCustomHeapProperties", "CreateCommittedResource",
    "CreateHeap", "CreatePlacedResource", "CreateReservedResource", "CreateSharedHandle",
    "OpenSharedHandle", "OpenSharedHandleByName", "MakeResident", "Evict", "CreateFence",
    "GetDeviceRemovedReason", "GetCopyableFootprints", "CreateQueryHeap",
    "SetStablePowerState", "CreateCommandSignature", "GetResourceTiling", "GetAdapterLuid",
];

// ---------------------------------------------------------------- win32

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn OutputDebugStringA(s: *const u8);
    fn IsBadReadPtr(p: *const c_void, n: usize) -> i32;
}

// ---------------------------------------------------------------- logging

static LOGGER: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static NIMPL_CALLS: AtomicUsize = AtomicUsize::new(0);

/// Route devwrap logging into your existing logger: `devwrap::set_logger(my_log)`.
pub fn set_logger(f: fn(&str)) {
    LOGGER.store(f as usize, Relaxed);
}

fn emit(s: &str) {
    let h = LOGGER.load(Relaxed);
    if h != 0 {
        let f: fn(&str) = unsafe { core::mem::transmute(h) };
        f(s);
    }
    let mut b = String::with_capacity(s.len() + 16);
    b.push_str("[devwrap] ");
    b.push_str(s);
    b.push('\n');
    b.push('\0');
    unsafe { OutputDebugStringA(b.as_ptr()) };
}

macro_rules! dlog {
    ($($a:tt)*) => { emit(&format!($($a)*)) };
}

fn fmt_guid(g: &Guid) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.d1, g.d2, g.d3, g.d4[0], g.d4[1], g.d4[2], g.d4[3], g.d4[4], g.d4[5], g.d4[6], g.d4[7]
    )
}

unsafe fn guid_at(p: usize) -> Option<String> {
    if p == 0 || IsBadReadPtr(p as *const c_void, 16) != 0 {
        return None;
    }
    Some(fmt_guid(&*(p as *const Guid)))
}

/// Index (0 = this) of the REFIID argument for the slots where we want it decoded.
fn riid_index(slot: usize) -> Option<usize> {
    match slot {
        8 | 9 | 14 => Some(2), // (this, x, riid, ppv)
        36 => Some(3),         // CreateFence(this, value, flags, riid, ppv)
        _ => None,
    }
}

// Called from the naked forwarders. Win64: slot=rcx, a0=rdx, a1=r8, a2=r9, a3=[rsp+0x20].
// a0..a3 are the ORIGINAL rcx, rdx, r8, r9 of the intercepted call.
extern "system" fn log_call(slot: u32, a0: usize, a1: usize, a2: usize, a3: usize) {
    let s = slot as usize;
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    let name = NAMES.get(s).copied().unwrap_or("?");
    let w = WRAPPER.load(Relaxed);
    if SRET_SLOTS.contains(&s) {
        dlog!(
            "DEV slot={:#x} off={:#x} {} (#{}) SRET rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} | rcx_is_wrapper={} rdx_is_wrapper={}",
            s, s * 8, name, n, a0, a1, a2, a3, a0 == w, a1 == w
        );
    } else {
        dlog!(
            "DEV slot={:#x} off={:#x} {} (#{}) rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} | rcx_is_wrapper={}",
            s, s * 8, name, n, a0, a1, a2, a3, a0 == w
        );
        if let Some(i) = riid_index(s) {
            let p = [a0, a1, a2, a3][i];
            if let Some(g) = unsafe { guid_at(p) } {
                dlog!("DEV slot={:#x} riid={}", s, g);
            }
        }
    }
}

extern "system" fn log_nimpl(slot: u32) {
    let n = NIMPL_CALLS.fetch_add(1, Relaxed) + 1;
    dlog!(
        "DEV slot={:#x} off={:#x} (#{}) NOT IMPLEMENTED (Xbox-only slot?) -> E_NOTIMPL",
        slot, slot as usize * 8, n
    );
}

// ---------------------------------------------------------------- naked forwarders
//
// Per-slot stub:   mov r11d, SLOT ; jmp COMMON
// COMMON saves rcx rdx r8 r9 r11 xmm0-3, calls log_call, restores, then tail-jumps
// into the real vtable slot [rax + r11*8]. Stack arguments are untouched because
// the frame is removed before the jump.
//
// Frame: 0xA8 bytes = 8 (mod 16), so rsp is 16-aligned at the call.
//   [rsp+0x00..0x20) shadow space      [rsp+0x20) 5th arg of log_call
//   [rsp+0x30] rcx  [0x38] rdx  [0x40] r8  [0x48] r9  [0x50] r11
//   [rsp+0x60] xmm0 [0x70] xmm1 [0x80] xmm2 [0x90] xmm3

macro_rules! fwd_common {
    ($name:ident; $($tail:literal),+) => {
        #[unsafe(naked)]
        unsafe extern "system" fn $name() {
            core::arch::naked_asm!(
                "sub rsp, 0xA8",
                "mov [rsp+0x30], rcx",
                "mov [rsp+0x38], rdx",
                "mov [rsp+0x40], r8",
                "mov [rsp+0x48], r9",
                "mov [rsp+0x50], r11",
                "movups [rsp+0x60], xmm0",
                "movups [rsp+0x70], xmm1",
                "movups [rsp+0x80], xmm2",
                "movups [rsp+0x90], xmm3",
                "mov ecx, r11d",
                "mov rdx, [rsp+0x30]",
                "mov r8,  [rsp+0x38]",
                "mov r9,  [rsp+0x40]",
                "mov rax, [rsp+0x48]",
                "mov [rsp+0x20], rax",
                "call {log}",
                "mov rcx, [rsp+0x30]",
                "mov rdx, [rsp+0x38]",
                "mov r8,  [rsp+0x40]",
                "mov r9,  [rsp+0x48]",
                "mov r11, [rsp+0x50]",
                "movups xmm0, [rsp+0x60]",
                "movups xmm1, [rsp+0x70]",
                "movups xmm2, [rsp+0x80]",
                "movups xmm3, [rsp+0x90]",
                "add rsp, 0xA8",
                $($tail),+,
                log = sym log_call,
            );
        }
    };
}

// Normal COM call: this in rcx. Replace this with the real device, jump into its vtable.
fwd_common!(
    fwd_this_rcx;
    "mov rcx, [rcx + 8]",
    "mov rax, [rcx]",
    "jmp qword ptr [rax + r11*8]"
);

// IMG struct-return call: rcx = &ret, rdx = wrapper. Convert to the PC order:
// rcx = real, rdx = &ret.
fwd_common!(
    fwd_sret;
    "mov rax, [rdx + 8]",
    "mov rdx, rcx",
    "mov rcx, rax",
    "mov rax, [rax]",
    "jmp qword ptr [rax + r11*8]"
);

// Slots >= 44: log and return E_NOTIMPL (no forwarding: PC vtable has nothing there).
#[unsafe(naked)]
unsafe extern "system" fn nimpl_common() {
    core::arch::naked_asm!(
        "sub rsp, 0x28",
        "mov ecx, r11d",
        "call {log}",
        "mov eax, 0x80004001",
        "add rsp, 0x28",
        "ret",
        log = sym log_nimpl,
    );
}

type Stub = unsafe extern "system" fn();

macro_rules! stub_array {
    ($common:ident; $($n:literal)*) => {
        [ $( {
            #[unsafe(naked)]
            unsafe extern "system" fn s() {
                core::arch::naked_asm!(
                    "mov r11d, {n}",
                    "jmp {c}",
                    n = const $n,
                    c = sym $common,
                )
            }
            s as Stub
        } ),* ]
    };
}

static STUB_LO: [Stub; PC_SLOTS] = stub_array!(fwd_this_rcx;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43);

static STUB_SRET: [Stub; 2] = stub_array!(fwd_sret; 25 26);

static STUB_HI: [Stub; HI_N] = stub_array!(nimpl_common;
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);

// ---------------------------------------------------------------- wrapper object

#[repr(C)]
struct DevWrap {
    vtbl: *const usize, // +0
    real: *mut c_void,  // +8
    refs: AtomicU32,    // +16
    freed: AtomicU32,   // +20
}

static VTBL: [AtomicUsize; SLOT_COUNT] = [const { AtomicUsize::new(0) }; SLOT_COUNT];
static VTBL_ONCE: Once = Once::new();
static WRAPPER: AtomicUsize = AtomicUsize::new(0);

fn vtbl_ptr() -> *const usize {
    VTBL.as_ptr() as *const usize
}

fn ensure_vtbl() {
    VTBL_ONCE.call_once(|| {
        for i in 0..SLOT_COUNT {
            let p: usize = match i {
                0 => w_query_interface as usize,
                1 => w_add_ref as usize,
                2 => w_release as usize,
                25 => STUB_SRET[0] as usize,
                26 => STUB_SRET[1] as usize,
                i if i < PC_SLOTS => STUB_LO[i] as usize,
                i => STUB_HI[i - PC_SLOTS] as usize,
            };
            VTBL[i].store(p, Relaxed);
        }
    });
}

/// Replace one slot with your own translating function (call after or before
/// create; it is safe either way). Non-struct slots: PC order, this = wrapper in rcx.
/// Slots 25/26: IMG order (rcx = &ret, rdx = this).
pub fn set_override(slot: usize, f: usize) {
    ensure_vtbl();
    if slot < SLOT_COUNT {
        VTBL[slot].store(f, Relaxed);
    }
}

pub fn last_wrapper() -> usize {
    WRAPPER.load(Relaxed)
}

unsafe extern "system" fn w_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let g = *riid;
    if g == IID_UNKNOWN || g == IID_PC_DEV || g == IID_XBOX_DEV {
        w_add_ref(this);
        *out = this;
        dlog!("DEV QueryInterface iid={} -> wrapper", fmt_guid(&g));
        S_OK
    } else {
        // Do not hand out the raw PC interface: it would bypass the wrapper.
        dlog!("DEV QueryInterface iid={} -> E_NOINTERFACE", fmt_guid(&g));
        E_NOINTERFACE
    }
}

unsafe extern "system" fn w_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const DevWrap)).refs.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn w_release(this: *mut c_void) -> u32 {
    let w = &*(this as *const DevWrap);
    let prev = w.refs.fetch_sub(1, Relaxed);
    if prev == 0 {
        w.refs.store(0, Relaxed);
        return 0;
    }
    let now = prev - 1;
    if now == 0 && w.freed.swap(1, Relaxed) == 0 {
        // Release the real device once. The wrapper memory is leaked on purpose
        // (a stale pointer inside the image must not become a use-after-free).
        let vt = *(w.real as *const *const usize);
        let rel: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vt.add(2));
        rel(w.real);
    }
    now
}

// ---------------------------------------------------------------- creation

type CreateFn = unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;

static REAL_CREATE: AtomicUsize = AtomicUsize::new(0);

unsafe fn real_create() -> Option<CreateFn> {
    let c = REAL_CREATE.load(Relaxed);
    if c != 0 {
        return Some(core::mem::transmute(c));
    }
    // d3d12.dll from System32 only
    let name: Vec<u16> = "d3d12.dll\0".encode_utf16().collect();
    let h = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if h.is_null() {
        dlog!("LoadLibraryExW(d3d12.dll, SYSTEM32) failed");
        return None;
    }
    let p = GetProcAddress(h, b"D3D12CreateDevice\0".as_ptr());
    if p.is_null() {
        dlog!("GetProcAddress(D3D12CreateDevice) failed");
        return None;
    }
    REAL_CREATE.store(p as usize, Relaxed);
    Some(core::mem::transmute(p))
}

/// Body of the create export. Signature as the image calls it:
/// (adapter = null, params, iid, out).
pub unsafe extern "system" fn d3d12_xbox_create_device(
    adapter: *mut c_void,
    params: *const c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    ensure_vtbl();
    dlog!(
        "D3D12XboxCreateDevice adapter={:p} params={:p} iid={} out={:p}",
        adapter,
        params,
        if iid.is_null() { "null".to_string() } else { fmt_guid(&*iid) },
        out
    );
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    *out = null_mut();

    let g = *iid;
    if !(g == IID_XBOX_DEV || g == IID_PC_DEV || g == IID_UNKNOWN) {
        dlog!("create: unexpected iid -> E_NOINTERFACE");
        return E_NOINTERFACE;
    }

    let Some(create) = real_create() else { return E_FAIL };

    // `adapter` is an Xbox-side value, so we always ask the PC runtime for its default adapter.
    let mut real: *mut c_void = null_mut();
    let hr = create(null_mut(), FEATURE_LEVEL_12_0, &IID_PC_DEV, &mut real);
    dlog!("REAL D3D12CreateDevice level={:#x} dev={:p} -> {:#x}", FEATURE_LEVEL_12_0, real, hr as u32);
    if hr < 0 || real.is_null() {
        return if hr < 0 { hr } else { E_FAIL };
    }

    let w = Box::into_raw(Box::new(DevWrap {
        vtbl: vtbl_ptr(),
        real,
        refs: AtomicU32::new(1),
        freed: AtomicU32::new(0),
    }));
    WRAPPER.store(w as usize, Relaxed);
    dlog!("wrapper={:p} real={:p} vtbl={:p} (160 slots)", w, real, vtbl_ptr());

    self_test(w);

    *out = w as *mut c_void;
    S_OK
}

/// Slot 26 through the wrapper with the IMG order must give the same 20 bytes as
/// the real device called with the PC order. No image needed.
unsafe fn self_test(w: *mut DevWrap) {
    let real = (*w).real;
    let rvt = *(real as *const *const usize);

    type PcFn = unsafe extern "system" fn(*mut c_void, *mut HeapProps, u32, u32) -> *mut HeapProps;
    type ImgFn = unsafe extern "system" fn(*mut HeapProps, *mut c_void, u32, u32) -> *mut HeapProps;

    for heap_type in 1..=3u32 {
        let pc: PcFn = core::mem::transmute(*rvt.add(26));
        let mut a = SENTINEL;
        let ra = pc(real, &mut a, 1, heap_type);

        let img: ImgFn = core::mem::transmute(*(*w).vtbl.add(26));
        let mut b = SENTINEL;
        let rb = img(&mut b, w as *mut c_void, 1, heap_type);

        let ok = a == b && a != SENTINEL && ra == &mut a as *mut _ && rb == &mut b as *mut _;
        dlog!(
            "SELFTEST GetCustomHeapProperties(1,{}) pc={:?} via_wrapper={:?} -> {}",
            heap_type, a, b, if ok { "OK" } else { "MISMATCH" }
        );
    }
}
```

### How it plugs in

**UNKNOWN:** the contents of your `gfx_x` file. I did not see them and cannot give you a full replacement for it without risking the working contracts. The only change there is the body of the `D3D12XboxCreateDevice` export. Make it forward to the function above:

```rust
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D12XboxCreateDevice(
    adapter: *mut core::ffi::c_void,
    params: *const core::ffi::c_void,
    iid: *const devwrap::Guid,
    out: *mut *mut core::ffi::c_void,
) -> i32 {
    unsafe { devwrap::d3d12_xbox_create_device(adapter, params, iid, out) }
}
```

Your old wrapper code (`fwd_this_rdx!` and its table) is replaced by `devwrap.rs`. To hook your logger, call `devwrap::set_logger(your_fn)` once. Otherwise output goes to `OutputDebugString`.

---

## 7. What to run, and how to read it

1. **First line to look for after the build:** `SELFTEST GetCustomHeapProperties(1,N) … -> OK` for N = 1, 2, 3.
   - **OK:** the stub's `rcx`/`rdx` swap is correct against the real `MOD`. This is the first MEASURED fact for Q2.
   - **MISMATCH or a fault inside the self-test:** my Q2 hypothesis is wrong. Send the log line and the `VEH regs`.
2. **Then the image's first call.** Expect `DEV slot=0xd0 … SRET rcx=<stack address> rdx_is_wrapper=true`. If you instead see `rcx_is_wrapper=true`, the image used the PC order here and the swap in `fwd_sret` must be removed (use `fwd_this_rcx` for slot 26).
3. **Slot 8 (`CreateCommandQueue`).** The log prints the decoded `riid`. If the PC runtime answers `E_NOINTERFACE`, the image passed an Xbox queue IID. **HYPOTHESIS.** If the answer is `E_INVALIDARG`, look at `D3D12_COMMAND_QUEUE_DESC` flags. **HYPOTHESIS.**
4. **First `NOT IMPLEMENTED` line.** That slot is the first Xbox-only slot the image needs. Send its number, the log lines just before it, and the call-site disassembly if you can. That tells us whether the 44..159 range matches the third-party table (**REPORTED**).
5. **For non-struct slots, check the log** for `rcx_is_wrapper=true`. If the image calls them with `this` in `rdx` too, F1's order is general for this interface. That would change `fwd_this_rcx`. This is **UNKNOWN**.

### Open UNKNOWNs

- What the Xbox variant of `GetCustomHeapProperties` returns (F11).
- Which IID `{5405c344-…}` is, and whether any slot in 0..43 differs on the Xbox interface.
- Why `IMG` uses the `rcx = ret`, `rdx = this` order.
- Whether `devwrap.rs` compiles as written. I could not build it.
- The faulting address (F5). Log `ExceptionInformation[1]` in the VEH.
- Whether the PC runtime accepts the Xbox-side queue / allocator / list descriptors and IIDs. The slot 8 log answers this.
