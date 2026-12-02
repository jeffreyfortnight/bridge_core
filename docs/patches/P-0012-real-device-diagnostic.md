# P-0012 — real `ID3D12Device` behind the Xbox device interface (diagnostic)

Date: 2026-12-02
Status: applied, opt-in (`RTC_GFX_DEVICE=real`), NOT working yet

## Goal

The image asserts when `D3D12XboxCreateDevice` returns `E_NOTIMPL` (MEASURED: ledger
`#2 D3D12XboxCreateDevice ret=0x80004001`, then `int3` at `IMG+0x19f4f58` with `rcx=0x80004001`).
The tripwire showed it then touches vtable slots `0x26` (three times) and `0x08`.

## What was done

1. `RTC_GFX_DEVICE=real` creates a real device:
   `D3D12CreateDevice(nullptr, 12_0 → 11_0, IID_ID3D12Device)` from System32 only.
   MEASURED: `dev=0x… → S_OK` on an RTX 5070.
2. The raw pointer is handed over through a logging wrapper (`devwrap.rs`): 160 slots, each
   logging its byte offset and tail-jumping into the real vtable; slots ≥ 44 return
   `E_NOTIMPL` instead of jumping into memory that may not be a method.

## What was learned (MEASURED)

- The image asks for `IID {5405c344-d457-444e-b4dd-2366e45aee39}` — the Xbox device
  interface. A working third-party layer (REPORTED) shows its table matches `ID3D12Device`
  at least to `0xd8 CreateCommittedResource`, so forwarding standard slots is sound.
- The first device call is `0xd0` — `GetCustomHeapProperties`.
- The call site `IMG+0x24786ef` is:
  `lea rcx,[rsp+0xd0]; mov r8d,1; mov r9d,1; mov rdx,[device]; mov rax,[rdx]; call [rax+0xd0]`
  → `rcx` is the **hidden struct-return slot**, `this` is in **`rdx`**. Reading `this` from
  `rcx` crashed inside our own stub; that is fixed with a separate `fwd_this_rdx!` variant.

## Current failure (UNRESOLVED)

After the ABI fix the stub forwards correctly (`DEV slot=0xd0 (#1)`, `rdi` = the real device),
and then `d3d12.dll+0x2430e` raises an access violation reading `rsp+0x11f8`.

`GetCustomHeapProperties(nodeMask=1, heapType=1)` on a freshly created `ID3D12Device` should
not fault. Two candidate explanations, both UNKNOWN:
1. the slot is not `GetCustomHeapProperties` on this device's actual vtable;
2. the Xbox variant of the method has a different shape than the PC one, and the image's
   arguments (or the expected return size) do not match what `d3d12.dll` expects.

`docs/outbox/RQ-0007.md` asks exactly this. No further guessing until it is answered.

## Rollback

`RTC_GFX_DEVICE=real` is opt-in; unset it and the previous `fail` behaviour returns.
