# HANDOFF — bridge_core

Updated: 2026-12-04 08:50. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 049 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. P-0035: the pool section is created on the first mapped page or heap, not at registration. A
   `SEC_COMMIT` section charges its whole size at creation, and the image registers 6.1 GiB it does
   not use during init.
2. Direct3D's rules, measured and now binding for any pool design: `OpenExistingHeapFromFileMapping`
   takes a pagefile `SEC_COMMIT` section only (`SEC_RESERVE` and file-backed both `0x80070057`), and
   a section opened as a heap keeps its commit (256 MiB measured, not returned after release).
3. P-0033 placeholder PSO stays DIAG, OFF, RT-only, gone before E5 — unchanged this session.

## Open questions

- Which call removes the device after the pool is UNKNOWN; the diagnostics (`RTC_DIAG_ROOT_SIG`,
  `RTC_DEV_CBV_RAW`) are in place and need a run on a host with commit.
- Whether the image places anything in the 6.1 GiB pool before the first tick is UNKNOWN.

## Do not forget

- **A run costs host commit that a reboot is the only way to get back.** Check
  `Win32_PerfRawData_PerfOS_Memory` (CommitLimit − CommittedBytes) before a series of runs; below
  ~3 GiB the image dies at `IMG+0x1e1d4e0` on its own 2.3 GiB `VirtualAlloc2`, which is not a contract.
- Sources of record: **GDKX** archive — FIRST for any console signature/flag; the console headers live
  in `Files/…ExtractedforBuildSystems.ZIP` (`xbox/include/gen9/d3d12_xs.h`); **Darner/VIctory** — ideas only.
- `G:`/`T:` are the layer's console drive view; a reboot clears them. Observe-only: no game settings,
  payload read-only, no copies. Never paste `private/target-map.json`, `layer.toml`, `modules.toml`.
- All controls are env flags, default OFF, in the README table; a missing `RTC_GFX_DEVICE=real` is a
  false wall. Reach this path only with the full stack in STATE "Reproduction".
- Rebuild with `cargo run -p rtc-proxy-build -- build --out ../proxy-out`; a stale pack runs old code.
- `dmp_exc.py` / `pe_rva.py` / `redact.py` before guessing; cdb (`-o -G -g -cfr <script>`) catches the
  fail-fast. Slot 0xc8 stays *computed* (`RTC_SLOT25_ARGS`), never forwarded.
