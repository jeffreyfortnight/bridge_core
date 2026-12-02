# HANDOFF — bridge_core

Updated: 2026-12-02 16:02

## If the session changes, read this first

1. `docs/HANDOFF.md` — this file.
2. `docs/STATE.md` — current phase.
3. `docs/JOURNAL.md` — how we got here.
4. `AGENTS.md` — rules (read-only payload, alias discipline, permission gates).
5. `private/target-map.json` — LOCAL ONLY, git-ignored, never paste into external briefs.

The new session follows the same alias discipline and report format because they are written in `AGENTS.md`, not stored in chat history. If an external request is needed, write a self-contained `docs/outbox/RQ-####.md`, mirror its neutral version to the GitHub repo, and give the user a short copy-paste message. Do not expect the user to reconstruct prompts.

## Layout

| Path | Role |
|---|---|
| `rtc/` | launcher + layer workspace (Rust, offline) |
| `rtc/config/layer.toml` | real local config, git-ignored |
| `proxy/` | proxy DLL workspace (7 cdylibs from one source tree) |
| `proxy/modules.toml` | real DLL names, git-ignored |
| `proxy/exports/*.txt` | export lists; `alloc_shim` and `gfx_x` have typed mappings |
| `proxy-out/` | built proxy DLLs, git-ignored |
| `docs/inbox/RA-0001…0004/` | every external answer, with source archives |
| `docs/outbox/RQ-0001…0004/` | every brief sent out |

## What is confirmed (MEASURED)

- Offline build of `rtc/` is green with rustc/cargo 1.98.0, x86_64-pc-windows-msvc.
- Proxy pack builds and `rtc-proxy-build check` = OK; recursive import/export check over 33 modules = OK.
- Child `PATH` injection works. Mode B is active; payload directory is not written.
- E1: before proxies, `0xC0000135` before entry point.
- E1b after proxies: `reached entry point after ~20-26 ms`.
- E1c-0 (default `RTC_GFX_VM=fail`): VEH shows breakpoint at `IMG+0x1e1cfe9`, immediately after `D3D12ConfigureVirtualMemoryX` returned `E_NOTIMPL` with untouched output.
- E1c-B (`RTC_GFX_VM=precedent`): configuration succeeds, two large reservations succeed, then a large-page allocation failed; after locally stripping `MEM_PHYSICAL/MEM_LARGE_PAGES`, seven allocations succeed. New breakpoint at `IMG+0x1d8e505`, much later in startup. Many `0xe0000001` first-chance exceptions observed from a non-image module before the final breakpoint.

## Local fixes made on top of external answers

- `build.rs`: explicit typed symbols (`typed=rtc_typed_...`) are used as-is; old `typed=<key>` still works.
- `typed_alloc_xmem.rs`: `MEM_PHYSICAL|MEM_LARGE_PAGES` are stripped under `Page64k::Strip`, with reason written to trace. This was necessary because the third allocation failed with GLE 1314.
- `region_bridge.rs`: gfx_x cannot see xmem's static region table across DLLs; returns `None` honestly instead of inventing a range.
- `proxy/runtime.rs`: synchronous fail-fast trace for untyped calls, one file per module in `%LOCALAPPDATA%\rtc\logs`.
- `exports/alloc_shim.txt`: real import names, plus `XMemVirtualQuery` for `xboxbvhbuilder.dll`.
- `exports/gfx_x.txt`: typed `D3D12ConfigureVirtualMemoryX`.

## Current blocker (E1d-0)

The image reaches entry point and runs through seven successful `XMemVirtualAlloc` calls, then hits `0x80000003` at `IMG+0x1d8e505`. RA-0005 typed five new contracts, but the new ledger shows **none of them** before the breakpoint:

```text
VEH ledger[last 12]:
  dll=alloc_shim: #1..#7 XMemVirtualAlloc
  dll=gfx_x:      #1 D3D12ConfigureVirtualMemoryX
```

`UEF reached` did not appear. `0xe0000001` is confirmed app-defined from `KERNELBASE+0xc569a` with `SOFTWARE_ORIGINATE`, and is not the fatal event. `code_bytes` at the breakpoint shows `cc` followed by valid instructions, not padding.

Locally fixed: `build.rs` now sets `RTC_PROXY_ALIAS`, so `veh_owner=` will be filled on the next run.

## Next step

Send RQ-0006 (`docs/outbox/RQ-0006.md`): find/type the untyped call that actually precedes the breakpoint, most likely `XMemVirtualQuery` or another stub.

Reproduce with:
```bash
RTC_GFX_VM=precedent ./rtc/target/release/rtc-launcher.exe rtc/config/layer.toml
```

## Do not forget

- No game settings are applied: no resolution, FPS cap, DLSS, FG, RT or quality changes.
- Still observe-only.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, or `proxy/modules.toml` into external briefs.
- Game directory remains read-only. No copies.
