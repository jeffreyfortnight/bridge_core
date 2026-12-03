# STATE — bridge_core

Updated: 2026-12-03 06:55

## Current phase

Phase E1k: `RA-0013` supplied a complete opt-in device-slot-0x85 translation. It was filed as
UNTRUSTED, locally verified and integrated as P-0019 (271 added lines, 4 comment/format lines
changed; 52/52 gfx_x + 29/29 alloc_shim tests green; proxy build + `check --exe` OK). A diagnostic
run with `RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1` captured the real arguments: `riid` is
`ID3D12Resource`, the region is `MEM_MAPPED`, `OpenExistingHeapFromAddress` succeeds, but the real
PC `CreatePlacedResource` returns `E_INVALIDARG (0x80070057)`. The process still stops at the same
`int3`. The authoritative console contract for slot `0x85` and the reason for `E_INVALIDARG` are
UNKNOWN; `docs/outbox/RQ-0014.md` is prepared as the next external brief. All new controls stay
default off. `RA-0012`'s hardware-breakpoint tracer remains opt-in and still produced no hits.

## What is true locally (MEASURED)

- Payload root read successfully; Windows-store style bundle with a console profile.
- `target.exe`: PE32+, image base `0x140000000`, virtual image 185 MB, 10 sections.
- Exactly one export: `hook_export` at RVA `0x6844380`. 587 imports from 68 DLLs.
- Proxy pack rebuilds clean; `check --exe` = OK, 0 missing imports in all 7 modules.
- Layer builds; note the artifact path is `rtc/target/x86_64-pc-windows-msvc/release/`
  (the `.cargo` config sets a build target), not `rtc/target/release/`.
- File trace works: `FILE <api> path=… ret=… gle=…` lines in the layer log.

## Chain of walls, all closed this session

| # | Stop | Cause | Fix |
|---|---|---|---|
| 1 | `IMG+0x1d8e505` | `DStorageGetFactory` returned without writing the out-pointer; image asserts on the null factory | P-0008 factory object |
| 2 | `IMG+0x2237178` | image checks `G:\<archive>.rpf`, gets `ERROR_PATH_NOT_FOUND` (3) | P-0009 console drive view inside the game process |
| 3 | `OpenFile` → `E_NOTIMPL` | image asks the factory to open the archive | P-0010 real file object over `CreateFileW` |
| 4 | `IMG+0x5eb27be` | `XMemAllocatePhysicalPages` refused; image asserts `result == 1` | P-0011 real pagefile-backed pages |
| 5 | `IMG+0x19f4f58` | `D3D12XboxCreateDevice` returned `E_NOTIMPL`; image asserts | P-0012/RA-0007 real device + 160-slot wrapper |
| 6 | `d3d12.dll+0x2430e` | our stub swapped the wrong register: `rcx`/`rdx` carry return-slot/`this` in the opposite order on the PC side | P-0013 |

## Current stop (E1k, MEASURED, run 21252)

`IMG+0x19f4f58`, `rax=0`, unchanged after the honest P-0019 translation. All memory calls still
return success with `gle=0`; the stop is not a memory-contract failure.

Of the four `call rel32` candidates in the 96 bytes before `int3`, only the last one is directly
guarded: `IMG+0x2478440`, return address `IMG+0x19f4f54`, followed by
`test al,al; jne +1; int3` (see `RQ-0011`).

MEASURED slot-0x85 call in run 21252 (`RTC_DEV_SLOT85_IMPL=1`, `RTC_FRAMEPACE_X=1`):
`va=0x2746a2b0000`, `desc=0xf9675ff1f0`, `state=0xffffffff`, `clear=0x0`,
`riid={696442be-a72e-4059-bc79-5b5c98040fad}` = **ID3D12Resource** (identified locally in d3d12.h),
`out=0xf9675ff238`. `VirtualQuery` reports `alloc_base=0x2746a2b0000`, `region_size=0x10000`,
`type=0x40000` (`MEM_MAPPED`), heap offset `0x0`.

`OpenExistingHeapFromAddress` returned `hr=0x0` (so the RQ-0013 prediction that MEM_MAPPED would be
refused was wrong), but the real PC `CreatePlacedResource` returned
`hr=0x80070057 (E_INVALIDARG)`, `res=0x0`. P-0019 returns that HRESULT honestly; no `S_OK` is
invented. The DIAG-only `RTC_DEV_EXPERIMENT_S_OK_85` probe stays default off. The reason for
`E_INVALIDARG` and the authoritative console signature of slot `0x85` are UNKNOWN — see `RQ-0014`.
Evidence: `docs/inbox/RA-0013/slot85-run.typed.log` and `docs/inbox/RA-0013/rtc-21252.log`.

Frame pacing remains DIAG-ONLY: `SetFrameIntervalX(0,33333,3,0) -> S_OK` and
`ScheduleFrameEventX(type=0 ORIGIN and type=2 DISPLAY_FLIP,0,NULL,0) -> S_OK`. GDKX says
`SetFrameIntervalX` may return `S_FALSE`; keeping `S_OK` is deliberate for trace continuity and
could be wrong. Slot 80 is trace-only E_NOTIMPL and was never called.

A live executable-pointer vtable scan is NOT a safe bound (MEASURED: 160/41/30/160 for
list/queue/fence/allocator because it walks into adjacent tables). Bounds now come from the
local SDK header count: list 81, queue 19, fence 11, allocator 9.

## Next

1. Send `docs/outbox/RQ-0014.md`: ask for the authoritative slot-0x85 contract and why the real
   `CreatePlacedResource` rejected the measured heap/desc/state with `E_INVALIDARG`. Keep the honest
   failure; do not accept a fake `S_OK`. The copy-paste message is at the end of the file.
2. Keep all new controls off by default: `RTC_FRAMEPACE_X`, `RTC_HWBP_TRACE`,
   `RTC_DEV_EXPERIMENT_S_OK_85`, `RTC_DEV_SLOT85_IMPL`. Use `RTC_FRAMEPACE_X=1` only to reproduce
   the current wall.
3. Only when the process survives the first tick: E2 (present hook, `F` line, p50/p95/p99).
   Routine builds/tests and diagnostic launches are authorized by the user; no further ask is needed.

## Decisions

- Separate neutral directory, outside payload and outside reference project.
- External AI receives aliases only; real mapping stays git-ignored.
- Rust-first, rebuild from pinned source, no foreign prebuilt binaries.
- Reference project is a source of verified patterns, not files: read, rewrite, never copy.
- Diagnostics stay opt-in and default off (`RTC_CRED_FACTORY=object`, `[file_trace]`).
- The console drive view is created in the game process, not the launcher (MEASURED: a
  launcher-local mapping is not usable by the child).

## Risks

- The device may need a real translating object, not forwarding — the largest subsystem so far.
- Physical-page mapping now works (MEASURED, run 21252), but the resource object behind slot `0x85`
  is still missing: the honest PC translation returns `E_INVALIDARG`. Cause UNKNOWN.
- `OpenExistingHeapFromAddress` accepts a `MEM_MAPPED` region here (MEASURED); this contradicts the
  RQ-0013 prediction and may mean the heap properties do not match what placed resources require.
- The factory and file objects are real over real Win32 calls, but the queue/status-array side
  is still `E_NOTIMPL` — a later wall.
- Roadmap targets are REPORTED from a closed project, not our measurements.
