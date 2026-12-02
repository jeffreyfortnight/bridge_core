# STATE — bridge_core

Updated: 2026-12-02 17:45

## Current phase

Phase E1h: RA-0007 integrated. The image creates the device, four command queues, four fences,
a command allocator and a command list, all successfully. It now calls Xbox-only methods on a
**raw** PC list, which is the next thing to fix.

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

## Current stop (E1h, MEASURED)

`IMG+0x2478bd4`: `call [rax+0x48]; test eax,eax; jns +1; int3` — `Close()` on the command list
returned `E_FAIL`. Immediately before, the same object was called at `[rax+0x418]` and
`[rax+0x420]`; that object is the raw PC list, whose table ends far below `0x418`, so those
calls went into unrelated memory and left the list unusable.

REPORTED (third-party layer): `0x418` is `SyncTopOfPipeX`, `0x420` is `SyncBottomOfPipeX` —
console-only pipe synchronisation markers, not PC D3D12 methods.

## Next

1. Wrap the command list: forward its real PC range, and answer `0x418`/`0x420` as no-ops
   (`S_OK`) since they carry no data.
2. Measure the real list's slot count before bounding the forward range: create it with the
   highest `ID3D12GraphicsCommandListN` the runtime accepts and count that vtable. Guessing the
   bound is what produced the `0x418` call in the first place.
3. Then queue, fence and allocator the same way.
4. Only when the process survives the first tick: E2 (present hook, `F` line, p50/p95/p99).

## Decisions

- Separate neutral directory, outside payload and outside reference project.
- External AI receives aliases only; real mapping stays git-ignored.
- Rust-first, rebuild from pinned source, no foreign prebuilt binaries.
- Reference project is a source of verified patterns, not files: read, rewrite, never copy.
- Diagnostics stay opt-in and default off (`RTC_CRED_FACTORY=object`, `[file_trace]`).
- The console drive view is created in the game process, not the launcher (MEASURED: a
  launcher-local mapping is not usable by the child).

## Next

1. Wait for RA-0007. Do not guess further on the device ABI.
2. In parallel, `XMemMapPhysicalPages` can be implemented (pages exist, mapping does not).
3. Only when the process survives the first tick: E2 (present hook, `F` line, p50/p95/p99).

## Risks

- The device may need a real translating object, not forwarding — the largest subsystem so far.
- Physical-page mapping is unimplemented; pages can be allocated but not yet mapped.
- The factory and file objects are real over real Win32 calls, but the queue/status-array side
  is still `E_NOTIMPL` — a later wall.
- Roadmap targets are REPORTED from a closed project, not our measurements.
