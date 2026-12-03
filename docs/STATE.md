# STATE — bridge_core

Updated: 2026-12-03 09:55. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — the image passes the guarded boolean at `IMG+0x19f4f58` when the opt-in VA-aligned page model
is on; the stop moved to a descriptor-heap path. Default behaviour is unchanged.

## Current wall (MEASURED, runs 15184 / 24168)

Default (`RTC_PHYS_MAP_ALIGN` unset): `IMG+0x19f4f58`, `rax=0` — unchanged (run 24168). Slot 0x85
still places at the section offset `0x9e00000` and gets NO_FIT `hr=0x80070057`.

With `RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation` (run 15184):

- The section is 185.0 MiB (`0xb900000`, 2960 pages) and its five mapping runs are rebound 1:1 to
  their reservation offsets. `OpenExistingHeapFromFileMapping off=0xb00000 hr=0x0`.
- `CreatePlacedResource hr=0x0` for the 174.0 MiB buffer at 11.0 MiB; it ends exactly at the heap
  end. The old guard is passed.
- New stop: first-chance C++ `0xE06D7363` from `CreateDescriptorHeap` (`IMG+0x1cf32fd`, device slot
  `0xe`), then `0xc0000005` at `D3D12Core+0x5c0c7`, return address `IMG+0x1cf335b`, called through
  `[object+0x48]` on the raw PC descriptor heap. HYPOTHESIS: console ABI for the heap handle
  getters; the throw needs its own explanation first.

- The D3D12 debug layer is present and signed (MEASURED 2026-12-03). The slot-0x85 path raises
  `0xE06D7363` inside `D3D12SDKLayers` when `RTC_D3D12_DEBUG=1`; diagnostics only, not a run mode.
- Of the four `call rel32` candidates in the 96 bytes before the old `int3`, only the last is
  directly guarded: `IMG+0x2478440`, return address `IMG+0x19f4f54`, `test al,al; jne +1; int3`
  (`RQ-0011`). With the aligned model the guard is now passed.

Evidence: `docs/evidence/P-0021/` (redacted, reproducible with `tools/redact.py`), plus
`docs/evidence/P-0019/` and `docs/evidence/P-0020/` for the earlier walls.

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
- Unit tests (MEASURED 2026-12-03): `gfx_x` 62/62, `alloc_shim` 52/52, `rtc_layer` 4/4, 0 failed.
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

1. Owner accepts or rejects ADR-0005. The model is implemented behind `RTC_PHYS_MAP_ALIGN=reservation`
   and default OFF; do not make it default before that decision.
2. Explain the first-chance C++ `0xE06D7363` from `CreateDescriptorHeap` (`IMG+0x1cf32fd`) before
   wrapping anything: a debug-layer run on the slot path is the cheap probe, but the throw crosses a
   Rust frame (unwind hazard), so do not call the same shape twice from inside the proxy.
3. Then wrap the descriptor heap output of device slot `0xe` and translate the slot `0x48` handle
   getter path the image calls through `IMG+0x1cf335b`.
4. `RTC_DEV_SLOT85_IMPL`, `RTC_SLOT85_HEAP` and `RTC_PHYS_MAP_ALIGN` stay off in normal runs;
   `RTC_D3D12_DEBUG` is a diagnostic only.
5. Only when the process survives the first tick: E2 (present hook, `F` line, p50/p95/p99).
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
- The aligned binding is per first mapping: a page mapped into a second reservation cannot be 1:1
  with both. If the desired section index is taken or out of range, the page falls back to home or
  first free and a resource over that VA may again not fit (opt-in risk, ADR-0005).
- The C++ throw from `CreateDescriptorHeap` unwinds through a Rust frame without unwind tables; a
  repeated call of the same shape inside the proxy can corrupt the process (AGENTS §7).
- `OpenExistingHeapFromAddress` accepts a `MEM_MAPPED` region here (MEASURED); whether such a heap
  can back placed resources is a separate, still UNKNOWN question.
- Factory and file objects are real over Win32, but the queue/status-array side is still
  `E_NOTIMPL` — a later wall.
- Roadmap targets are REPORTED from a closed project, not measured here.
