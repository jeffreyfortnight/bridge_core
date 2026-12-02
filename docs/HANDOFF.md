# HANDOFF — bridge_core

Updated: 2026-12-02 17:15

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
| `proxy/exports/*.txt` | export lists + return policy; grammar in `build.rs` |
| `proxy-out/` | built proxy DLLs, git-ignored |
| `docs/inbox/RA-0001…0006/` | every external answer, `source.zip` + `NOTES.md` |
| `docs/outbox/RQ-0001…0006/` | every brief sent out |
| `docs/patches/P-0007…` | every local change on top of external answers |

## What is confirmed (MEASURED)

- Offline build of `rtc/` is green with rustc/cargo 1.98.0, x86_64-pc-windows-msvc.
- Proxy pack builds; `rtc-proxy-build check --exe <image>` = OK, 0 missing imports in all 7 modules.
- Child `PATH` injection works. Mode B is active; payload directory is not written.
- E1: before proxies, `0xC0000135` before entry point.
- E1b after proxies: `reached entry point after ~20-26 ms`.
- E1c-B (`RTC_GFX_VM=precedent`): configuration succeeds, seven allocations succeed, breakpoint at `IMG+0x1d8e505`.
- Run pid 29236: exactly one untyped proxy call — `cred_x DStorageGetFactory`, `ret=0x0`.

## Root cause of `IMG+0x1d8e505` (closed, MEASURED)

`code_bytes` decoded from the real function entry `IMG+0x1d8e4d0`:

```text
1d8e4f0  call [IMG+0x6793fb8]        ; single XCRDAPI.dll IAT slot = DStorageGetFactory
1d8e4f5  mov  rcx, [IMG+0x78f5e78]   ; the out-pointer the image passed in
1d8e4fc  test rcx, rcx
1d8e4ff  je   IMG+0x1d8e505          ; -> int3
1d8e505  cc                          ; exception address
```

`regs rcx=0 eflags=0x246` (`ZF=1`) → that branch is the one taken.
`IMG+0x78f5e78` is `.data` past `SizeOfRawData` (zero-initialised BSS).
Our stub returned without writing it, so the image kept a NULL factory.

A/B on the return value (runs 29236 / 29096 / 29756): `rax` at the fault follows the stub's
return (`0x0` ↔ `0x80004001`) but the fault never moves. **The image ignores the HRESULT and
requires a written out-pointer.** Returning a failure cannot unblock it.

## Local fixes made on top of external answers

- `build.rs`: explicit typed symbols (`typed=rtc_typed_...`); sets `RTC_PROXY_ALIAS`.
- `typed_alloc_xmem.rs`: `MEM_PHYSICAL|MEM_LARGE_PAGES` stripped under `Page64k::Strip`.
- `region_bridge.rs`: returns `None` honestly instead of inventing a range across DLLs.
- `proxy/runtime.rs`: synchronous fail-fast trace for untyped calls, one file per module.
- `exports/alloc_shim.txt`: real import names, plus `XMemVirtualQuery`.
- `exports/gfx_x.txt`: typed `D3D12ConfigureVirtualMemoryX`, `D3D12XboxCreateDevice`.
- `exports/cred_x.txt` (P-0007): `DStorageGetFactory ret=hr_notimpl` — no more `S_OK` without
  a written out-pointer.

## Current stop (E1h, MEASURED)

RA-0007 is integrated (P-0013). Its diagnosis replaced ours: the image calls struct-returning
slots as `rcx = &ret, rdx = this`; the PC runtime wants the opposite, and our stub only
replaced `rdx`. With `devwrap.rs` from the answer, the image now creates the device, four
queues, four fences, a command allocator and a command list — all `hr=0x0`, all PC IIDs.

New stop: `IMG+0x2478bd4` — `Close()` on the list returns `E_FAIL`, because just before it the
image called `[list+0x418]` and `[list+0x420]` on the **raw PC list**, where nothing exists.
That is RA-0007's predicted failure for handed-out objects.

## Next step

Wrap the objects handed to the image — list first, then queue, fence, allocator — the way the
device is wrapped: standard slots forward, Xbox-only slots answer `E_NOTIMPL` and log.
Measure each PC interface's real slot count before bounding the forward range; guessing it is
exactly what produced the `0x418` call.

Reproduce:

```bash
RTC_GFX_VM=precedent RTC_CRED_FACTORY=object RTC_GFX_DEVICE=real \
  ./rtc/target/x86_64-pc-windows-msvc/release/rtc-launcher.exe rtc/config/layer.toml
```

Runtime experiment without rebuilding (return policy is env-overridable):
`RTC_PROXY_RET_CRED_X_DSTORAGEGETFACTORY=<arg0|zero|true|0xHEX|decimal>`.

If a future fault is unexplained, decode `code_bytes` from the nearest 16-aligned function
entry before the `cc`, and resolve any `call IMG+...` thunk through its IAT slot — that is
what closed this one.

## Do not forget

- No game settings are applied: no resolution, FPS cap, DLSS, FG, RT or quality changes.
- Still observe-only.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, or `proxy/modules.toml`.
- Game directory remains read-only. No copies.
- `docs/inbox/RA-0006/source/src/typed_observe.rs` is a ready instrument, not integrated.
