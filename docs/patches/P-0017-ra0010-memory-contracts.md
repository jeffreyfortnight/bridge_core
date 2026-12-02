# P-0017 — RA-0010 diagnostics, GDKX memory contracts, repository review

Date: 2026-12-02
Status: applied, MEASURED (runs 22484, 28720, 31188, 4016)
Exit criterion: NOT MET — the process still asserts before the first tick; see `RQ-0011`.

## Trust and sources

`implement-rq-0010-rust-files.zip` was filed under `docs/inbox/RA-0010/` with `source.zip`,
`source/`, `ANSWER.md`, `NOTES.md`. Per the user's standing instruction, external ZIPs are safe
files and were not treated as malware. Claims inside were still verified before application.

The user also authorized the local GDKX archive and reference project. GDKX Markdown docs were
read through a seekable nested-ZIP view, without extracting 20 GB. `docs/REPOSITORY_REVIEW.md`
records the four external repositories, their issues/PRs and which ideas we adopt.

## What was integrated

- Rewrote `framepace.rs` from RA-0010 + GDKX: slot 80 is trace-only E_NOTIMPL; no invented sleep
  or token. Slots 78/79 record; `plan_for` maps a recorded interval to a future Present sync
  interval. GDKX event types are named (ORIGIN / DISPLAY_VBLANK / DISPLAY_FLIP).
- Added `code_scan.rs` (rewritten from RA-0010) to re-derive call candidates and the asserted
  guard. It corrected our earlier wording: only the last call, target `IMG+0x2478440`, is directly
  tested by `test al,al; jne +1; int3`.
- Added `stop_ring.rs` (rewritten from RA-0010) and wired it into the high-slot logger as
  `ring=FirstSeen|FirstFailure|Routine`.
- `typed_alloc_xmem.rs`: implemented `MEM_RESERVE_PLACEHOLDER` and `MEM_REPLACE_PLACEHOLDER`
  through `VirtualAlloc2`, resolved dynamically from the memory API-set / kernelbase because
  kernel32.dll on this host does not export it. Placeholder subranges are split with
  `VirtualFree(MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER)` before replacement.
- Added `phys_map.rs`: maps pagefile-backed sections at exact VAs with `MapViewOfFileEx` and
  unmaps them with `UnmapViewOfFile`. `typed_xmem_phys.rs` now reads the full page array and
  returns real BOOL results instead of the old honest failure.

## Results (MEASURED)

- Unit tests: alloc_shim 29 passed, gfx_x 35 passed, 0 failed.
- `check --exe target.exe` = OK, 0 missing imports in all 7 modules.
- Runs 4016/31188: placeholder reserve and split/replace succeed with `gle=0`; the previous
  `ERROR_NOT_SUPPORTED` rejections are gone.
- Run 22484: all `XMemMapPhysicalPages` calls return `1`, including 752, 1600, 160, 16, 432
  pages, and all unmap calls return `1` with `gle=0`.
- Stop remains `IMG+0x19f4f58`, `rax=0`. Last typed call is a successful unmap. Guarded call is
  `IMG+0x2478440` (return address `IMG+0x19f4f54`).

## Next

`RQ-0011` is prepared, alias-only and published (commit `77d4a39`). It asks what the guarded call
is and whether `S_OK` instead of GDKX `S_FALSE` from `SetFrameIntervalX` is wrong.

## Rollback

- Frame-pacing stays opt-in (`RTC_FRAMEPACE_X`), default Off.
- Placeholder/mapping paths are deterministic translations of documented GDKX contracts; to
  disable them, restore the old rejection in `typed_alloc_xmem.rs` and the old `finish()` path in
  `typed_xmem_phys.rs`. Payload directory is never touched.
