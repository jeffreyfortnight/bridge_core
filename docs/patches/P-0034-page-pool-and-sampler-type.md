# P-0034 — console page pool, unbounded sampler heap, and the wall right after them

Date: 2026-12-04. Status: translations opt-in (default OFF); three DIAG traces. E1k is **not** closed.
Evidence: `docs/evidence/P-0034/`.

## Intent

After P-0033 the image stopped at device slot `0x250` (`RegisterPagePoolX`) with `E_NOTIMPL`. Close
that and whatever follows, using GDKX (`d3d12_xs.h`, the extracted console header) and the reference.

## What changed

- `RTC_DEV_PAGE_POOL=1`: `RegisterPagePoolX` (`0x250`) and `UnregisterPagePoolX` (`0x258`) as the
  reference does it (REPORTED, `darner-gpu/src/resource.rs`): validate address/64 KiB/count, record the
  range, hand out a unique handle, unregister on request. Nothing is pinned or faked; the pages are
  already real host memory (P-0011/P-0021).
- `RTC_DEV_SAMPLER_UNBOUNDED=1`: descriptor heap type `4` is console-only —
  `D3D12XBOX_DESCRIPTOR_HEAP_TYPE_SAMPLER_UNBOUNDED` (MEASURED, GDKX `d3d12_xs.h:16585`). It maps to
  the PC `SAMPLER` type in `GetDescriptorHandleIncrementSize` (32 bytes) and in `CreateDescriptorHeap`.
- `objwrap`: an object now answers, in `QueryInterface`, **the IID the image created it with** (COM
  contract; the PC object only knows PC IIDs). This is a correctness fix, always on.
- DIAG traces (all default OFF or file-only): heap, committed resource, committed resource 3, placed
  resource, descriptor increment, device-removal reason, and `RTC_DEV_LIST_TRACE` for every forwarded
  command-list call.

## MEASURED (see `docs/evidence/P-0034/`)

- The page pool registers: `address=… pages=99776 -> handle=0x1` (≈6.1 GiB of console pages), and the
  device is **alive** at that moment (`GetDeviceRemovedReason` = 0).
- Before the pool the image builds a large list pool: 1755 `Close/Reset/ClearState`-path calls, with the
  device alive through list #576 (the last sampled check).
- Five command signatures `hr=0x0`; four `CreateCommittedResource` calls `hr=0x0`.
- **The wall**: immediately after the page-pool registration the image asserts at `IMG+0x2474606` with
  `rsi = 0x887A0005` (`DXGI_ERROR_DEVICE_REMOVED`). No further device call of ours, no console high
  slot, no submission is logged in between; the debug layer reports no validation error at that point.

## What this means

- The page-pool contract itself is closed; the console-only sampler heap type is identified and mapped.
- The device is removed by something after the pool that we do not see yet: either a driver-level
  failure from the pool registration (6.1 GiB of pages the image expects to be GPU-usable) or a call
  through a device slot we still do not trace. UNKNOWN which.
- E1k stays open: no tick, no `PFIRST`.

## Next

Trace the remaining device slots (or break on the first `DXGI_ERROR_DEVICE_REMOVED` return) to name the
call that removes the device; then decide whether the page pool needs real GPU backing (the reference's
page mapper) rather than bookkeeping.

## Rollback

Revert the single commit; every translation is OFF by default and the traces are DIAG only.
