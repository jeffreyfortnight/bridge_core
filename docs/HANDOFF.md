# HANDOFF — bridge_core

Updated: 2026-12-03 15:30. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 042 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. The P-0029 boundary is **one specific program** (BVH `LeafRehydration`), not size/shape/memory: its
   container is byte-identical every run, well-formed DXIL, and the host faults *inside* the call with
   10 GB free. Diagnostic-only patch; `RTC_DEV_COMPUTE_PSO_SKIP` is not a fix (P-0030).
2. Console compute-PSO translation for device slot 0x1f0 lands behind `RTC_DEV_COMPUTE_PSO` (default
   OFF): the `{root,{code,size}}` head maps to a PC `D3D12_COMPUTE_PIPELINE_STATE_DESC`. MEASURED:
   48/48 ordinary programs build; the `LeafRehydration` container faults the host (P-0029).
3. The root-signature desc is PC-layout; the typed wrapper drops the console flag bits (`& 0xff000000`)
   and forwards behind `RTC_PROXY_FWD_GFX_X_…=1` (default OFF). MEASURED `S_OK` (P-0028).

## Open questions

- Why does the host fault compiling the BVH `LeafRehydration` DXIL container when 48 others (and larger
  ones) build? UNKNOWN. Next patch.
- The `SLOT_COMPUTE_PSO` trap is recorded: it is the vtable INDEX `0x3e`, not the byte offset `0x1f0`.
- The exception's C++ type is UNKNOWN (`pType+0x10` is not a `.?A` string in this build).

## Do not forget

- Observe-only: no game settings (resolution, FPS cap, DLSS, FG, RT, quality), payload root
  read-only, no copies.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF, listed in the README table.
- Reach this path only with the full stack in STATE "Reproduction"; a missing `RTC_GFX_DEVICE=real`
  looks like a brand-new wall at `IMG+0x1e1cfe9`.
- Rebuilding the proxy library is not enough: run
  `cargo run -p rtc-proxy-build -- build --out ../proxy-out`, or a stale pack silently runs old code.
- `python tools/dmp_exc.py` / `python tools/pe_rva.py` / `tools/redact.py` before guessing.
- Device slot 0xc8 must stay *computed* (`RTC_SLOT25_ARGS`), never forwarded.
