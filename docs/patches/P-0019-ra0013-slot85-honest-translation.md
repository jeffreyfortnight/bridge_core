# P-0019 — RA-0013 opt-in honest slot 0x85 translation

## Goal

File RA-0013 as UNTRUSTED, verify its claims locally, and integrate only an opt-in, fail-closed
translation for device slot `0x85` (`vtable+0x428`). Default behaviour must stay byte-identical:
the slot still logs raw arguments and returns honest `E_NOTIMPL`. No fake `S_OK`, no payload writes.

## Changes

- `proxy/crates/rtc-proxy/src/devwrap.rs`:
  - new default-off flag `RTC_DEV_SLOT85_IMPL` / `BRIDGE_SLOT85_IMPL`;
  - `install_overrides()` installs `create_placed_resource_x` on slot `0x85` **only** when the flag is `1`;
  - new translation: `VirtualQuery(va)` → `ID3D12Device3::OpenExistingHeapFromAddress(allocation_base)`
    → `ID3D12Device::CreatePlacedResource(heap, va - allocation_base, desc, state', clear, riid, out)`;
  - out-pointer is validated, nulled first, and receives a real resource only on success;
    every failure returns the real HRESULT (or `E_INVALIDARG`/`E_POINTER`/`E_NOINTERFACE`), never invented `S_OK`;
  - `VirtualQuery` layout assertion (48 bytes), IIDs and vtable indices 29/48, `sizeof(D3D12_RESOURCE_DESC)=56`;
  - three unit tests for pure helpers; the existing DIAG-only `RTC_DEV_EXPERIMENT_S_OK_85` probe is preserved.
- `docs/inbox/RA-0013/`: `source.zip`, `source/`, `ANSWER.md`, `NOTES.md`, `DIFF-vs-local.txt`,
  plus the captured diagnostic logs `slot85-run.typed.log` and `rtc-21252.log`.

## Verification (MEASURED)

- Local diff against the pre-patch source (after CRLF→LF normalization): 271 added lines,
  4 removed lines (two comment lines and one reformatted expression). No existing logic was deleted.
- `Windows Kits 10.0.22621.0\um\d3d12.h` locally confirms:
  `IID_ID3D12Device3 = 81dadc15-...`, `IID_ID3D12Heap = 6b3b2502-...`,
  `IID_ID3D12Resource = 696442be-...`, `OpenExistingHeapFromAddress` right after `CreatePipelineState`,
  and the `D3D12_RESOURCE_DESC` field order used for the 56-byte read.
- `RTC_PROXY_MODULE=gfx_x cargo test -p rtc-proxy --lib`: **52 passed, 0 failed** (49 previous + 3 new).
- `RTC_PROXY_MODULE=alloc_shim cargo test -p rtc-proxy --lib`: **29 passed, 0 failed**.
- `rtc-proxy-build build` → 7 DLLs; `check --exe <image>` → **OK**, 0 missing imports in all 7 modules.
- Diagnostic run (pid 21252), `RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1 RTC_GFX_DEVICE=real`,
  typed trace captured in `docs/evidence/P-0019/slot85-run.typed.log`:
  - slot call: `va=0x2746a2b0000`, `desc=0xf9675ff1f0`, `state=0xffffffff`, `clear=0x0`,
    `riid={696442be-a72e-4059-bc79-5b5c98040fad}` (**ID3D12Resource**, confirmed locally in d3d12.h),
    `out=0xf9675ff238`;
  - `desc words=[1, 0, 0, 0, ae00000, 0, 1, 10001, 0, 1, 0, 1, 20004, 0]`;
  - `VirtualQuery`: `alloc_base=0x2746a2b0000`, `region_size=0x10000`, `type=0x40000` (`MEM_MAPPED`),
    `protect=0x4`, heap offset `0x0`;
  - `OpenExistingHeapFromAddress hr=0x0 heap=0x27464cec2e0` — the external author's prediction that
    MEM_MAPPED would be refused was **wrong**;
  - `state 0xffffffff -> 0x0`, then `REAL CreatePlacedResource hr=0x80070057 (E_INVALIDARG) res=0x0`;
  - the process still stops at `IMG+0x19f4f58`, `rax=0` (`rtc-21252.log`, VEH `int3`).
  This upgrades the argument-shape hypothesis to MEASURED for this run; the authoritative GDKX
  signature and the reason for `E_INVALIDARG` remain UNKNOWN.

## Rollback

1. Remove `slot85_impl_enabled()`, the opt-in override in `install_overrides()`, the win32 imports
   `IsBadWritePtr`/`VirtualQuery`, `MemoryBasicInformation`, `E_INVALIDARG`, and the whole
   `slot 0x85` section with its three tests from `devwrap.rs`.
2. Restore the original two comment lines and the original `experiment` expression in `high_slot_hit()`.
3. Rebuild the proxy pack with `rtc-proxy-build build`.
4. Delete `docs/inbox/RA-0013/` only if the evidence is no longer needed (keep the answers by protocol).

## Notes

- `RTC_DEV_SLOT85_IMPL` and `RTC_DEV_EXPERIMENT_S_OK_85` stay off by default.
- `RTC_FRAMEPACE_X=1` is still required to reach this wall.
- The translation is honest but does **not** unblock the image: the real PC runtime returns `E_INVALIDARG`.
- Next question for an external brief: why `CreatePlacedResource` rejects this heap/desc/state, and
  what the authoritative console slot-133 contract is. Filed as `docs/outbox/RQ-0014.md`.
