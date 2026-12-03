# HANDOFF — bridge_core

Updated: 2026-12-03 15:40. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 045 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. ADR-0007 (PROPOSED): the console BVH-builder compute programs must be **translated** to host DXIL,
   not forwarded. The reference never gives the title's container to the host; it translates GFX10 →
   DXIL and flags the builder by the spilled user-data table (REPORTED, Darner `pipeline/host.rs`,
   `spill.rs`). Handing the raw container to the host faults it (P-0030).
2. The P-0029 boundary is **one class of program** (BVH builder), not size/shape/memory: its container
   is byte-identical every run, an RDNA2 `DXBC`+`DXIL` blob, and the host faults *inside* the call with
   10 GB free (P-0030).
3. Console compute-PSO translation for device slot 0x1f0 lands behind `RTC_DEV_COMPUTE_PSO` (default
   OFF): the `{root,{code,size}}` head maps to a PC `D3D12_COMPUTE_PIPELINE_STATE_DESC` (P-0029).

## Open questions

- Which ADR-0007 path to take: A (console→DXIL translation) or B (HLE-replace the builder). Owner call.
- The 48 "ok" compute pipelines are **real compilations** (REFUTED the acceptance-only doubt, P-0031:
  corrupting the container's magic gives `E_FAIL`, its DXIL tail `E_INVALIDARG`). Which builder programs
  the host compiler refuses, and why, is UNKNOWN — the call fail-fasts before returning an HRESULT.
- The `SLOT_COMPUTE_PSO` trap is recorded: it is the vtable INDEX `0x3e`, not the byte offset `0x1f0`.
- The exception's C++ type is UNKNOWN (`pType+0x10` is not a `.?A` string in this build).

## Do not forget

- Sources of record: **GDKX** (`C:/unreal_project/GDKX/Xbox-DEV-2026-10-Microsoft-GDKX-10.0.26100.9661.zip`,
  outer container of 8 inner ZIPs; the API reference is `Files/2026.10-GDKX-MarkdownDocsOnly.ZIP`; read
  without extracting) — check it FIRST for any console signature/struct/flag. **Darner/VIctory** mirror
  `git.gtahub.st/github/tyr0nsur--Darner` (local `.workbuddy-ai/tmp/darner/darner`, long-term the
  `Darner-main.zip` next to the repo root) — ideas only. Details in `docs/REFERENCES.md`.
- `G:` and `T:` are the layer's session-local console drive view (`docs/DRIVE-VIEW.md`); both are plain
  mirrors of `C:` folders. A logoff/reboot clears them; `[target] map_drive=""` stops recreating them.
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
