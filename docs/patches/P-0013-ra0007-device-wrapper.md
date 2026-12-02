# P-0013 — RA-0007 integrated: the device talks to the image

Date: 2026-12-02
Status: applied, MEASURED (runs 30100, 21196, 16448)

## What the answer got right, and what it cost us

RA-0007 identified the real bug in one line: the image calls struct-returning methods as
`rcx = &return_slot, rdx = this`, while the PC runtime expects `rcx = this, rdx = &return_slot`.
Our stub replaced `rdx` and left `rcx` alone, so `d3d12.dll` treated a stack address as `this`.

That also corrects a claim we had written down: "`rdi` holds the device, so `this` arrived
correctly" was wrong — `rdi` held whatever came in `rdx`, which under the PC ABI is the return
buffer. The answer's reading is the correct one.

## Change

`proxy/crates/rtc-proxy/src/devwrap.rs` replaced with the answer's complete file, plus:

- logging routed into our trace through `set_logger(trace)`;
- `install_overrides()` registering two slots that are ours, not forwards:
  - `0x180` `CreateCommandQueueX` → PC `CreateCommandQueue` with the console description
    translated (`kind` → `Type`, `flags` → `Flags`, priority 0, one node) and the PC queue IID
    substituted;
  - `0x248` `CreateCommandListX` → PC `CreateCommandList` with `(nodeMask=1, type=desc.kind)`
    and the PC list IID substituted.

`typed_gfx_device.rs` calls `devwrap::d3d12_xbox_create_device` in `RTC_GFX_DEVICE=real`; the
old hand-written `real` module is removed.

## Result (MEASURED)

```text
REAL D3D12CreateDevice level=0xc000 -> 0x0
SELFTEST GetCustomHeapProperties(1,1..3) pc == via_wrapper     (all three OK)
DEV slot=0x1a off=0xd0 GetCustomHeapProperties rcx_is_wrapper=false rdx_is_wrapper=true
DEV slot=0x8  CreateCommandQueue   riid={0ec870a6-…} ID3D12CommandQueue
DEV slot=0x24 CreateFence          riid={0a753dcf-…} ID3D12Fence
DEV slot=0x9  CreateCommandAllocator riid={6102dee4-…} ID3D12CommandAllocator
DEV CreateCommandQueueX  x4  hr=0x0
DEV CreateCommandListX       hr=0x0
```

The device, four queues, four fences, an allocator and a list are all created successfully.
Every IID the image asked for is a **PC** IID — no Xbox-specific interface ids so far.

## New stop (MEASURED)

`IMG+0x2478bd4`: `call [rax+0x48]; test eax,eax; jns +1; int3` — the image asserts that
`Close()` on the command list succeeded. Immediately before it, the same object was called at
`[rax+0x418]` and `[rax+0x420]`. That object is the **raw PC list**, whose table ends long
before `0x418`, so those two calls went into unrelated memory and left the list unusable;
`Close()` then failed with `E_FAIL`.

This is exactly the failure mode RA-0007 predicted for handed-out objects (its section 5.2).

## Next

Wrap the objects we hand out (list first, then queue, fence, allocator) the same way the device
is wrapped: standard slots forward, Xbox-only slots answer `E_NOTIMPL` and log. Then the image
either accepts the honest refusal or tells us which Xbox list method it actually needs.

## Rollback

`RTC_GFX_DEVICE=real` is opt-in; unset it and the previous `fail` behaviour returns.
