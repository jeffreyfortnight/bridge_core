# STATE — bridge_core

Updated: 2026-12-03 05:20

## Current phase

Phase E1k: `RA-0012` supplied an opt-in hardware-breakpoint tracer, filed as UNTRUSTED and
integrated with local fixes as P-0018. Tests are green: 49/49 gfx_x and 29/29 alloc_shim;
`rtc-proxy-build build` + `check --exe` OK. The tracer installs and arms threads but produced
**no breakpoint hits** on this host, so the cause of that is UNKNOWN. Diagnostic A/B narrowed the
guarded `AL=0` to device slot `0x85` (`vtable+0x428`): honest `E_NOTIMPL` gives the known `int3`,
while a DIAG-ONLY `S_OK` without an out-parameter moves the fault to an AV. Frame pacing must be
`RTC_FRAMEPACE_X=1` to reach this wall; otherwise the older slots `0x4e`/`0x4f` stop first.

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

## Current stop (E1k, MEASURED, run 22484)

`IMG+0x19f4f58`, `rax=0`. All `XMemVirtualAlloc` placeholder reserve/split/replace calls and all
`XMemMapPhysicalPages` map/unmap calls now return success with `gle=0` (752, 1600, 160, 16 and
432 pages mapped in run 22484). The stop is therefore not a memory-contract failure.

Of the four `call rel32` candidates in the 96 bytes before `int3`, only the last one is directly
guarded: `IMG+0x2478440`, return address `IMG+0x19f4f54`, followed by
`test al,al; jne +1; int3`. Earlier wording that said "last three" was imprecise; corrected by
the local `code_scan` module and filed in `RQ-0011`.

MEASURED root-cause link (run 34368 + A/B 31012): the last decisive call inside that path is
`DEV slot=0x85 off=0x428 -> E_NOTIMPL`. The call site at `IMG+0x1e86853` is `call [r10+0x428]`;
after it the code does `test edi,edi; setns r15b; js`, so a negative HRESULT makes the helper
return false. With a DIAG-ONLY `S_OK` (no out-parameter written) the fault moves to
`MOD@0x7ff8d0290000+0x5c0c7`, `0xC0000005`. Therefore slot 0x85 needs an honest implementation,
not a forced success. The DIAG-only probe stays default off.

Frame pacing remains DIAG-ONLY: `SetFrameIntervalX(0,33333,3,0) -> S_OK` and
`ScheduleFrameEventX(type=0 ORIGIN and type=2 DISPLAY_FLIP,0,NULL,0) -> S_OK`. GDKX says
`SetFrameIntervalX` may return `S_FALSE`; keeping `S_OK` is deliberate for trace continuity and
could be wrong. Slot 80 is trace-only E_NOTIMPL and was never called.

A live executable-pointer vtable scan is NOT a safe bound (MEASURED: 160/41/30/160 for
list/queue/fence/allocator because it walks into adjacent tables). Bounds now come from the
local SDK header count: list 81, queue 19, fence 11, allocator 9.

## Next

1. Publish `docs/outbox/RQ-0013.md`: identify device slot `0x85` (`vtable+0x428`), its signature,
   required out-parameters, and an honest implementation. Do not accept a fake `S_OK`.
2. Keep all new controls off by default: `RTC_FRAMEPACE_X`, `RTC_HWBP_TRACE`,
   `RTC_DEV_EXPERIMENT_S_OK_85`. Use `RTC_FRAMEPACE_X=1` only to reproduce the current wall.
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
- Physical-page mapping is unimplemented; pages can be allocated but not yet mapped.
- The factory and file objects are real over real Win32 calls, but the queue/status-array side
  is still `E_NOTIMPL` — a later wall.
- Roadmap targets are REPORTED from a closed project, not our measurements.
