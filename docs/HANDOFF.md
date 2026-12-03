# HANDOFF — bridge_core

Updated: 2026-12-03 08:20. Budget: 40 lines. Pointer only; facts live in STATE.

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

1. Slot 0x85 stays an honest `E_INVALIDARG`; no fake `S_OK`, no invented object (P-0019).
2. Evidence is committed as redacted text; archives and screenshots are not tracked.
3. The proxy trace directory comes from `RTC_PROXY_TRACE_DIR`, default `%LOCALAPPDATA%\rtc\logs`.

## Open questions

- Is `NO_FIT` (166.4 MiB into 64 KiB) the accepted cause of `E_INVALIDARG`? See ADR-0002.
- Does the guarded boolean at `IMG+0x19f4f54` come from slot 0x85 at all? Trace before patching.
- License is undecided (ADR-0001). Do not accept outside contributions before it is settled.

## Do not forget

- No game settings are applied: no resolution, FPS cap, DLSS, FG, RT or quality changes.
- Still observe-only. Payload root stays read-only, no copies.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF.
- Reproduce the current wall only with `RTC_FRAMEPACE_X=1`; without it the image stops earlier.
