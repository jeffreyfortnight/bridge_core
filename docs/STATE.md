# STATE — bridge_core

Updated: 2026-12-03 09:55. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — the image reaches the guarded boolean at `IMG+0x19f4f58` and stops there. Device slot `0x85`
is translated honestly (`RTC_DEV_SLOT85_IMPL=1`). Its `E_INVALIDARG` now has a MEASURED cause
(description flags) and the next refusal has a MEASURED message (heap offset). The wall has not moved.

## Current wall (MEASURED, run 19268)

`IMG+0x19f4f58`, `rax=0`, unchanged after the P-0020 translation.

Re-measured 2026-12-03 (runs 11740, 9484, 31080, 1880, 32560, 29732): the wall is still
`IMG+0x19f4f58`, `int3`, `rax=0`, `eflags=0x246`. What is new is the surrounding picture:

- The image survives initialization long enough to load all eight `.rpf` archives and to create
  the device (`D3D12XboxCreateDevice hr=0x0`), then dies. The layer's tick thread keeps logging
  through the death, so ticks are not proof that the main thread progressed.
- `PFIRST` now appears: `XMemFreePhysicalPages` at caller RVA `0x2473138`, `ret=0x0`.
- The image's own crash log is reachable: it wants a writable `T:`. Mapped to
  `%LOCALAPPDATA%\rtc\tmp`, the image writes `…crash.log` (`Game State: System Init`, `Frame: 0`)
  and a 26 MB minidump. The log records game state only, never the fault address.
- The D3D12 debug layer is available and signed (MEASURED 2026-12-03). The earlier "unavailable"
  verdict was a wrong `IID_ID3D12InfoQueue` in `rtc-probe`; it now names every refusal.
- Slot 0x85 (`va=0x21dc6da0000`, `riid=ID3D12Resource`, `state=0xffffffff`, 174.0 MiB buffer): the
  original description is rejected for console-only flag `0x20000` and a missing
  `ALLOW_CROSS_ADAPTER` (the section heap reports `SHARED_CROSS_ADAPTER`, flags `0x421`). With
  flags `0x14` a 174 MiB buffer places at offset 0 **and at `0xb00000`** with `hr=0`.
- The VA is at offset `0xb00000` in a `0xb900000` reservation; `0xb00000 + 0xae00000 = 0xb900000`.
  The code opens the whole section as a 185.0 MiB heap but places at the **section page offset**
  `0x9e00000` (158.0 MiB): `The resource doesn't fit … HeapOffset 165675008`. The section layout is
  not 1:1 with the reservation (158 vs 11 MiB), so placing at 11 MiB would alias other bytes.
  Whether the image needs VA/resource byte identity is UNKNOWN.
- With `RTC_DEV_SLOT85_IMPL=1` the image raises `0xE06D7363` (C++) inside `D3D12SDKLayers` after the
  refusal; without the flag that exception does not occur. Keep the flag off outside diagnostics.

Evidence: `docs/evidence/P-0019/`, `docs/evidence/P-0020/` (redacted, reproducible with
`tools/redact.py`).

Of the four `call rel32` candidates in the 96 bytes before the `int3`, only the last is directly
guarded: `IMG+0x2478440`, return address `IMG+0x19f4f54`, `test al,al; jne +1; int3` (`RQ-0011`).

## What is true locally (MEASURED)

- Payload root reads successfully; Windows-store style bundle with a console profile.
- `target.exe`: PE32+, image base `0x140000000`, virtual image 185 MB, 10 sections.
- Exactly one export: `hook_export` at RVA `0x6844380`; 587 imports from 68 DLLs.
- Proxy pack rebuilds clean; `check --exe` = OK, 0 missing imports in all 7 modules.
- Layer builds; artifacts land in `rtc/target/x86_64-pc-windows-msvc/release/` (the `.cargo`
  config pins the target), not `rtc/target/release/`.
- File trace works: `FILE <api> path=… ret=… gle=…` lines in the layer log.
- Placeholder reserve/split/replace via `VirtualAlloc2`; physical pages via `MapViewOfFileEx`;
  all map/unmap calls returned `1` with `gle=0`.
- Unit tests (MEASURED 2026-12-03): `gfx_x` 62/62, `alloc_shim` 46/46, `rtc_layer` 4/4, 0 failed.
  `rtc_launcher` still has none.

## Closed walls

| # | Stop | Cause | Fix |
|---|---|---|---|
| 1 | `IMG+0x1d8e505` | `DStorageGetFactory` returned without writing the out-pointer | P-0008 factory object |
| 2 | `IMG+0x2237178` | image checks `G:\<archive>.rpf`, gets `ERROR_PATH_NOT_FOUND` | P-0009 console drive view |
| 3 | `OpenFile` → `E_NOTIMPL` | image asks the factory to open the archive | P-0010 real file object |
| 4 | `IMG+0x5eb27be` | `XMemAllocatePhysicalPages` refused; image asserts `result == 1` | P-0011 pagefile-backed pages |
| 5 | `IMG+0x19f4f58` | `D3D12XboxCreateDevice` returned `E_NOTIMPL` | P-0012/RA-0007 real device |
| 6 | `d3d12.dll+0x2430e` | our stub swapped `rcx`/`rdx` | P-0013 |

## Next

1. Decide the heap model (new ADR): (a) lay the page pool out 1:1 with each reservation, (b) place
   at the reservation offset and accept the section bytes, (c) give slot 0x85 a device heap with no
   VA identity. The description is no longer the blocker; the backing layout is.
2. `RTC_DEV_SLOT85_IMPL` and `RTC_SLOT85_HEAP` stay off; `RTC_D3D12_DEBUG` is a diagnostic only.
3. Only when the process survives the first tick: E2 (present hook, `F` line, p50/p95/p99).
   Routine builds, unit tests and diagnostic launches are pre-authorized.

## Decisions

- License: MIT (`LICENSE`, ADR-0001). Owner asked for the recommended option.
- Local repository is the source of truth; the public mirror is generated, never hand-edited.
- External AI receives aliases only; the real mapping stays git-ignored.
- Rust first, rebuild from pinned source, no foreign prebuilt binaries.
- Reference project is a source of patterns: read, rewrite, never copy.
- Diagnostics are opt-in and default off.
- The console drive view is created in the game process, not the launcher (MEASURED).
- `G:\…` paths and `IMG+0x…` offsets are treated as neutral evidence and stay in committed logs.
  Personal paths, user names, image hashes and real module names are redacted by `tools/redact.py`.

## Risks

- The device may need a real translating object, not forwarding — the largest subsystem so far.
- A placement at the reservation offset (11 MiB) would succeed but alias section bytes that are not
  the VA's bytes until the pool is 1:1 with the reservation. Do not enable it as a fix.
- `OpenExistingHeapFromAddress` accepts a `MEM_MAPPED` region here (MEASURED); whether such a heap
  can back placed resources is a separate, still UNKNOWN question.
- Factory and file objects are real over Win32, but the queue/status-array side is still
  `E_NOTIMPL` — a later wall.
- Roadmap targets are REPORTED from a closed project, not measured here.
