# HANDOFF — bridge_core

Updated: 2026-12-03 09:55. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, next action, risks.
3. `docs/JOURNAL.md` — append-only history.
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Layout in one line each

`rtc/` launcher + layer workspace · `proxy/` seven proxy DLLs from one source tree ·
`proxy/exports/*.txt` data-only export lists · `docs/outbox/` briefs · `docs/inbox/` untrusted
answers · `docs/evidence/` committed redacted logs · `docs/patches/` one file per landed change ·
`tools/` reproducible measurements.

## Last three decisions

1. Slot 0x85 stays opt-in; the description is translated (drop console flag `0x20000`, make
   `ALLOW_CROSS_ADAPTER` follow the heap), never faked (P-0020, ADR-0002).
2. The heap model is the next decision (new ADR), not the next patch: section layout is not 1:1.
3. Evidence is committed as redacted text; license MIT (ADR-0001); the public tree is generated.

## Open questions

- Does the guarded boolean at `IMG+0x19f4f54` come from slot 0x85 at all? Trace before patching.
- The VA is at `0xb00000` in a 185 MiB reservation, resource 174 MiB; the probe places it with
  `hr=0`, but the section page offset is 158 MiB. Is VA/resource byte identity required? UNKNOWN.
- With the debug layer, the slot path raises `0xE06D7363` inside `D3D12SDKLayers` after the NO_FIT
  message. Is that the layer's response to the same refusal or a second fault? UNKNOWN.

## Do not forget

- No game settings are applied: no resolution, FPS cap, DLSS, FG, RT or quality changes.
- Still observe-only. Payload root stays read-only, no copies.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF.
- Reproduce the current wall only with `RTC_FRAMEPACE_X=1`; without it the image stops earlier.
