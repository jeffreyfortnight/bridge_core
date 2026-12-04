# HANDOFF — bridge_core

Updated: 2026-12-04 04:25. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 046 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. ADR-0007 CORRECTED (P-0032): the 49 compute containers are DXIL already (`dxcxbox 2504.2509…`,
   `cs_6_5`), so there is no GFX10→DXIL translation to build. The 49th program (`LeafRehydration`)
   kills the NVIDIA user-mode driver with `__fastfail(FAST_FAIL_INVALID_ARG)`; 48 compile.
2. The stop is a driver fatal error, not a contract: the root signature is validated first (a wrong
   one gives a clean `E_INVALIDARG`), the crash follows validation, and no metadata-level container
   transform avoids it. `rtc-pso-probe` (new) reproduces it outside the image in ~1 s.

## Open questions

- Which corrected ADR-0007 path: A′ (hunt the driver trigger), B (HLE-replace the builder), C (DIAG
  placeholder PSO). Owner call. Which construct the driver rejects is UNKNOWN; no opcode separates it.

## Do not forget

- Sources of record: **GDKX** (`C:/unreal_project/GDKX/Xbox-DEV-2026-10-…zip`, 8 inner ZIPs, read
  without extracting) — FIRST for any console signature/flag; **Darner/VIctory** mirror — ideas only.
- `G:`/`T:` are the layer's session-local console drive view (`docs/DRIVE-VIEW.md`); a reboot clears
  them; `[target] map_drive=""` stops recreating them.
- Observe-only: no game settings, payload root read-only, no copies. Never paste
  `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF, listed in the README table. Reach this path
  only with the full stack in STATE "Reproduction"; a missing `RTC_GFX_DEVICE=real` is a false wall.
- Rebuilding the proxy library is not enough: run
  `cargo run -p rtc-proxy-build -- build --out ../proxy-out`, or a stale pack silently runs old code.
- `python tools/dmp_exc.py` / `pe_rva.py` / `tools/redact.py` before guessing; cdb from the Windows SDK
  (`-o -G -g -cfr <script>`) catches the child's fail-fast.
- Device slot 0xc8 stays *computed* (`RTC_SLOT25_ARGS`), never forwarded.
