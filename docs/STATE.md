# STATE — bridge_core

Updated: 2026-12-03 08:20. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — the image reaches the guarded boolean at `IMG+0x19f4f58` and stops there. Device slot `0x85`
is translated honestly (`RTC_DEV_SLOT85_IMPL=1`) and the real PC runtime rejects the call with
`E_INVALIDARG`. The wall has not moved.

## Current wall (MEASURED, run 21252)

`IMG+0x19f4f58`, `rax=0`, unchanged after the P-0019 translation.

Re-measured 2026-12-03 (runs 11740, 9484, 31080, 1880, 32560, 29732): the wall is still
`IMG+0x19f4f58`, `int3`, `rax=0`, `eflags=0x246`. What is new is the surrounding picture:

- The image survives initialization long enough to load all eight `.rpf` archives and to create
  the device (`D3D12XboxCreateDevice hr=0x0`), then dies. The layer's tick thread keeps logging
  through the death, so ticks are not proof that the main thread progressed.
- `PFIRST` now appears: `XMemFreePhysicalPages` at caller RVA `0x2473138`, `ret=0x0`.
- The image's own crash log is reachable: it wants a writable `T:`. Mapped to
  `%LOCALAPPDATA%\rtc\tmp`, the image writes `…crash.log` (`Game State: System Init`, `Frame: 0`)
  and a 26 MB minidump. The log records game state only, never the fault address.
- A first-chance VEH in the layer now reports faults with module names. With
  `RTC_DEV_SLOT85_IMPL=1` the image raises `0xE06D7363` (C++), chain
  `D3D12Core.dll -> d3d12_xs.dll -> IMG+0x1e86853` — the slot-0x85 call site. Without the flag
  that exception does not occur. So the opt-in translation does not move the wall and adds a
  crash of its own: keep it off.


Evidence: `docs/evidence/P-0019/rtc-21252.log`, `docs/evidence/P-0019/slot85-run.typed.log`
(redacted, reproducible with `tools/redact.py`).

- `va=0x2746a2b0000`, `riid` = `ID3D12Resource`, `state=0xffffffff`, `clear=0`, `out` writable.
- `OpenExistingHeapFromAddress hr=0x0`, real `CreatePlacedResource hr=0x80070057 (E_INVALIDARG)`.
- The description word 4 is `0xAE00000` = **182,452,224 bytes = 174.0 MiB** (MEASURED: the raw word in
  `docs/outbox/RQ-0014.md`; the decimal 174,483,456 that earlier docs quoted was a bad conversion in
  an external answer and is withdrawn).
- The VA is not a 64 KiB heap. It is one piece of a 185.0 MiB placeholder reservation at
  `0x274697b0000` (`0xb900000`), split into 10 + 1 + 27 + 47 + 100 MiB. Slot `0x85` receives the
  27.0 MiB piece. `VirtualQuery` reports `0x10000` because our own `MapViewOfFileEx` creates one
  64 KiB view per page: the view size is our mapping granularity, not the heap size.
- So the honest relation is 174.0 MiB requested against a 27.0 MiB piece (6.4×), and against a
  64 KiB view (2784×). Either way it cannot fit, but the model "place one resource into this piece"
  is itself doubtful: a 174 MiB resource cannot be placed in any single piece of that 185 MiB
  reservation. What slot `0x85` really is stays UNKNOWN.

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
- Unit tests (MEASURED 2026-12-03): `gfx_x` 60/60, `alloc_shim` 37/37, `rtc_layer` 4/4, 0 failed.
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

1. ADR-0004 measured: the section heap opens at **185.0 MiB** (`GetDesc` = `0xb900000`), the VA maps
   to section offset **158.0 MiB**, the resource needs **174.0 MiB** — 332 > 185, so `E_INVALIDARG`
   is again correct. NO_FIT is confirmed with a trusted heap size, and the "one placed resource in
   this heap" model is provably wrong.
2. Next hypothesis with a cheap test: the buffer is a **reserved (tiled) resource** backed by the
   pages the image just mapped. Try `CreateReservedResource` with the same description; if it
   succeeds where placement fails, the following call should be a tile update.
3. Keep `RTC_SLOT85_HEAP=section` off by default until it is proven; the section path itself works
   and is behind the flag.
4. One diagnostic run with `RTC_PHYS_MAP_RUNS=1` (ADR-0003) and the same slot-85 flags: expect
   `region_size=0x1b00000` instead of `0x10000`. If it holds, promote the flag to default.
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
- The resource object behind slot `0x85` is missing; the honest translation returns `E_INVALIDARG`.
- `OpenExistingHeapFromAddress` accepts a `MEM_MAPPED` region here (MEASURED); whether such a heap
  can back placed resources is a separate, still UNKNOWN question.
- Factory and file objects are real over Win32, but the queue/status-array side is still
  `E_NOTIMPL` — a later wall.
- Roadmap targets are REPORTED from a closed project, not measured here.
