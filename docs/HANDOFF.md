# HANDOFF — bridge_core

Updated: 2026-12-03 10:05. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, next action, risks.
3. `docs/JOURNAL.md` — append-only history.
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Layout in one line each

`rtc/` launcher + layer · `proxy/` seven DLLs from one source tree · `proxy/exports/*.txt` data-only
export lists · `docs/` outbox, inbox, evidence, patches · `tools/` reproducible measurements.

## Last three decisions

1. The section follows the reservation: on a page's first map its section index is the VA offset
   inside the enclosing reservation, else its allocation-order home, else first free. Opt-in via
   `RTC_PHYS_MAP_ALIGN=reservation`; ADR-0005 is PROPOSED, owner acceptance pending (P-0021).
2. Slot 0x85 stays opt-in; the description is translated (P-0020, ADR-0002). With the aligned
   section heap the 174.0 MiB buffer is created at 11.0 MiB with `hr=0` (run 15184).
3. Evidence is committed as redacted text; license MIT (ADR-0001); the public tree is generated.

## Open questions

- The new stop is a first-chance C++ `0xE06D7363` from `CreateDescriptorHeap` followed by an AV at
  `D3D12Core+0x5c0c7`. Is the throw the same console-ABI mismatch as the later slot `0x48` call, or
  a separate fault? A debug-layer trace of the heap path would settle it (unwind hazard: one call).
- Does the image require the descriptor heap handle getters from device slot `0xe` to be translated,
  or does it accept the raw PC heap? UNKNOWN; the call through `[object+0x48]` suggests the former.

## Do not forget

- No game settings are applied: no resolution, FPS cap, DLSS, FG, RT or quality changes.
- Still observe-only. Payload root stays read-only, no copies.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF.
- Reproduce the current wall only with `RTC_FRAMEPACE_X=1`; without it the image stops earlier.
