# HANDOFF — bridge_core

Updated: 2026-12-02 18:20

## If the session changes, read this first

1. `docs/HANDOFF.md` — this file.
2. `docs/STATE.md` — current phase.
3. `docs/JOURNAL.md` — how we got here.
4. `AGENTS.md` — rules (read-only payload, alias discipline, permission gates).
5. `private/target-map.json` — LOCAL ONLY, git-ignored, never paste into external briefs.

The new session follows the same alias discipline and report format because they are written in `AGENTS.md`, not stored in chat history. If an external request is needed, write a self-contained `docs/outbox/RQ-####.md`, mirror it here, and give the user a short copy-paste message. Do not expect the user to reconstruct prompts.

## Layout

| Path | Role |
|---|---|
| `rtc/` | launcher + layer workspace (Rust, offline) |
| `rtc/config/layer.toml` | real local config, git-ignored |
| `proxy/` | proxy DLL workspace (7 cdylibs from one source tree) |
| `proxy/modules.toml` | real DLL names, git-ignored |
| `proxy/exports/*.txt` | export lists + return policy |
| `proxy-out/` | built proxy DLLs, git-ignored |
| `docs/inbox/RA-*` | every external answer |
| `docs/outbox/RQ-*` | every brief sent out |
| `docs/patches/P-*` | every local change on top of external answers |

## Walls closed so far (all MEASURED)

| # | Symptom | Cause | Fix |
|---|---|---|---|
| 1 | `int3` after seven allocations | storage factory answered without writing its out-pointer | P-0008 opt-in factory object |
| 2 | `int3` at package mount | image checks an archive through a console drive letter that does not exist on the host | P-0009 drive view created inside the game process |
| 3 | factory `OpenFile` returned `E_NOTIMPL` | image asks the factory to open its archives | P-0010 real file objects over `CreateFileW` |
| 4 | `int3` on physical pages | image asserts `result == 1` | P-0011 real pagefile-backed page pool |
| 5 | `int3` on device creation | image asserts on any non-success | P-0012/RA-0007 real device behind a 160-slot wrapper |

## Current stop

The image creates the device, four command queues, four fences, a command allocator and a
command list — all successful — and then calls command-list methods at offsets `0x418` and
`0x420` on a **real PC list**, whose table has nothing there. The next step is to wrap the
handed-out objects (list, queue, fence, allocator) the same way the device is wrapped, so
Xbox-only slots answer honestly instead of jumping into unrelated memory.

## Two traps worth remembering

- Build artifacts land in `rtc/target/<triple>/release/`. A stale DLL silently ignores new
  code — check the timestamp before blaming the code.
- `DefineDosDeviceW` without `SeTcbPrivilege` is process-local: a mapping made by the launcher
  is not usable by its child; it must be created inside the game process.

## Next step

Generalize the wrapper to the handed-out objects. If the Xbox list slots stay unclear after
one attempt, `docs/outbox/RQ-0008.md` will ask about `0x418` / `0x420` and the wrapper strategy.
