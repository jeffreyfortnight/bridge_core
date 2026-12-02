# STATE — bridge_core

Updated: 2026-12-02 18:40

## Current phase

Phase E1i: child objects are wrapped (P-0014). The image creates the device, queues, fences,
allocators and command lists successfully; console-only list slots `0x418`/`0x420` are answered
`S_OK` and the old `IMG+0x2478bd4` stop is gone. New stop: two Xbox-only **device** slots
return `E_NOTIMPL` and the image asserts. `RQ-0008` is prepared and published.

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

## Current stop (E1i, MEASURED, run 28720)

`IMG+0x2478dee`: `call [rax+0x278]; test eax,eax; jns +0x34; int3`. Immediately before, the
image called device slots `0x270` and `0x278`; our 160-slot device wrapper answered `E_NOTIMPL`
for both. `rax=0x80004001` at the fault, so the image asserts on that HRESULT.

A live executable-pointer vtable scan is NOT a safe bound (MEASURED: 160/41/30/160 for
list/queue/fence/allocator because it walks into adjacent tables). Bounds now come from the
local SDK header count: list 81, queue 19, fence 11, allocator 9.

## Next

1. Wait for `RA-0008`. It asks for the semantics of Xbox device slots `0x270`/`0x278` and the
   preceding `QueryInterface` result. The request is self-contained, alias-only and published
   to the neutral repository.
2. Do not guess those two slots locally. `E_NOTIMPL` is honest but the image asserts on it.
3. Only when the process survives the first tick: E2 (present hook, `F` line, p50/p95/p99).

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
