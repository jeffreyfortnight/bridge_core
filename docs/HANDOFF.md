# HANDOFF — bridge_core

Updated: 2026-12-04 04:30. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 047 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. ADR-0007 CORRECTED (P-0032): the 49 compute containers are DXIL already (`dxcxbox 2504.2509…`,
   `cs_6_5`); the 49th (`LeafRehydration`) kills the NVIDIA driver with `FAST_FAIL_INVALID_ARG`.
   `rtc-pso-probe` reproduces it outside the image in ~1 s.
2. Owner approved the P-0033 placeholder **because it costs nothing outside RT**: the slot answers a
   real PSO built from the last container that compiled with the same root signature; DIAG only, OFF,
   gone before E5. With it the image passes the builder and five command signatures.
3. The console command signature needed one enum translation (`DISPATCH_L2` 105 + flags 0 → `DISPATCH`),
   now behind `RTC_DEV_CMDSIG_XLAT`. The new wall is device slot `0x250` (`RegisterPagePoolX`).

## Open questions

- `RegisterPagePoolX(address, page count, handle out)` must be answered honestly: read the reference's
  `resource.rs` contract and the GDKX docs; UNKNOWN whether a real handle can be produced.
- Which construct the driver rejects is UNKNOWN; no opcode separates the failing program from the 48.

## Do not forget

- Sources of record: **GDKX** (`C:/unreal_project/GDKX/Xbox-DEV-2026-10-…zip`, 8 inner ZIPs, read
  without extracting) — FIRST for any console signature/flag; **Darner/VIctory** mirror — ideas only.
- `G:`/`T:` are the layer's console drive view (`docs/DRIVE-VIEW.md`); a reboot clears them.
- Observe-only: no game settings, payload read-only, no copies. Never paste
  `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All controls are env flags, default OFF, in the README table. Reach this path only with the full
  stack in STATE "Reproduction"; a missing `RTC_GFX_DEVICE=real` is a false wall.
- Rebuilding the library is not enough: run `cargo run -p rtc-proxy-build -- build --out ../proxy-out`.
- `dmp_exc.py` / `pe_rva.py` / `redact.py` before guessing; cdb (`-o -G -g -cfr <script>`) catches the
  child's fail-fast. Device slot 0xc8 stays *computed* (`RTC_SLOT25_ARGS`), never forwarded.
