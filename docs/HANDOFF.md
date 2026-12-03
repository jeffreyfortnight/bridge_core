# HANDOFF — bridge_core

Updated: 2026-12-03 15:05. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 040 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. The root-signature desc is PC-layout; the typed wrapper drops the console flag bits (`& 0xff000000`)
   and forwards to System32 `d3d12.dll` behind `RTC_PROXY_FWD_GFX_X_…=1` (default OFF). MEASURED
   `S_OK` with a real blob (P-0028).
2. The reference layers to read before inventing anything: Darner/VIctory, local copy at
   `.workbuddy-ai/tmp/darner/darner` (mirror `git.gtahub.st/github/tyr0nsur--Darner`). Their
   `root.rs` gave the flag-mask answer; `pipeline.rs::create_compute_x` is the next read.
3. Descriptor-heap console ABI stays behind `RTC_DESC_HEAP_ABI` (P-0022); default path unchanged.

## Open questions

- Device slot `0x1f0` (`CreateComputePipelineStateX`, REPORTED) answers `E_NOTIMPL` and `bvh_x` throws;
  whether the console compute-PSO description has a PC-mappable form is UNKNOWN. Next patch.
- The exception's C++ type is UNKNOWN (`pType+0x10` is not a `.?A` string in this build).
- Do the nested root-signature arrays carry console-only bits too? Only the outer 0x40 bytes were read.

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
