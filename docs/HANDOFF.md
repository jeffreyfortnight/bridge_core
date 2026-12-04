# HANDOFF — bridge_core

Updated: 2026-12-04 05:05. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 048 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. ADR-0007 CORRECTED (P-0032): the 49 compute containers are DXIL already (`dxcxbox 2504.2509…`,
   `cs_6_5`); the 49th (`LeafRehydration`) kills the NVIDIA driver with `FAST_FAIL_INVALID_ARG`.
   `rtc-pso-probe` reproduces it outside the image in ~1 s.
2. Owner approved the P-0033 placeholder **because it costs nothing outside RT**: the slot answers a
   real PSO built from the last container that compiled with the same root signature; DIAG only, OFF,
   gone before E5. With it the image passes the builder and five command signatures.
3. `RegisterPagePoolX`/`UnregisterPagePoolX` are translated like the reference (record + handle), and
   console heap type 4 (`SAMPLER_UNBOUNDED`, GDKX `d3d12_xs.h`) maps to PC `SAMPLER` (P-0034). The wall
   after them: the device is removed (`0x887A0005`) right after the pool registration, no call logged.

## Open questions

- Which call removes the device after the page pool is UNKNOWN; it is not a submission, not a console
  high slot, and not a resource/heap call we trace. Next: trace the remaining device slots.
- Which construct the driver rejects is UNKNOWN; no opcode separates the failing program from the 48.

## Do not forget

- Sources of record: **GDKX** archive — FIRST for any console signature/flag; the console headers live
  in `Files/…ExtractedforBuildSystems.ZIP` (`xbox/include/gen9/d3d12_xs.h`); **Darner/VIctory** — ideas only.
- `G:`/`T:` are the layer's console drive view; a reboot clears them. Observe-only: no game settings,
  payload read-only, no copies. Never paste `private/target-map.json`, `rtc/config/layer.toml`,
  `proxy/modules.toml`.
- All controls are env flags, default OFF, in the README table; a missing `RTC_GFX_DEVICE=real` is a
  false wall. Reach this path only with the full stack in STATE "Reproduction".
- Rebuild with `cargo run -p rtc-proxy-build -- build --out ../proxy-out`; a stale pack runs old code.
- `dmp_exc.py` / `pe_rva.py` / `redact.py` before guessing; cdb (`-o -G -g -cfr <script>`) catches the
  fail-fast. Slot 0xc8 stays *computed* (`RTC_SLOT25_ARGS`), never forwarded.
