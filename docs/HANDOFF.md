# HANDOFF — neutral input package

This repository is the input package for the browser agent. The real build tree is local and is NOT committed here. All names in this repository are neutral aliases.

## What this repository is for

The browser agent cannot read local files. It reads `AGENT_TASK.md`, `docs/outbox/RQ-*.md`, and the files under `input/`, then returns complete source files. The local agent integrates them into a separate workspace and verifies by building/running.

## Current state (reported by the local agent)

- Phase E0: offline Rust build green (rustc/cargo 1.98.0, x86_64-pc-windows-msvc).
- Mode B: 7 proxy DLLs built from one source tree; static export check OK; recursive check over 33 modules OK.
- The target now reaches its entry point after ~20-26 ms.
- With `RTC_GFX_VM=precedent` and local stripping of unsupported large-page hints, startup gets much further. Final observed breakpoint is at `IMG+0x1d8e505` after several successful `XMemVirtualAlloc` calls.
- VEH diagnostics are installed and writing to an external trace file. No payload directory writes.

## Local adaptations already made (do not contradict them)

- `exports/alloc_shim.txt` uses real imported names and includes the extra `XMemVirtualQuery` needed by a transitive dependency.
- `exports/gfx_x.txt` has a typed `D3D12ConfigureVirtualMemoryX` mapping.
- The build script accepts explicit typed symbols (`typed=rtc_typed_...`) as well as the old `typed=<key>` form.
- A neutral `region_bridge` returns `None` across DLLs instead of inventing a shared allocation range.
- Large-page allocation hints are stripped with a written reason, because passing them through caused a failed reservation.

## Next expected task

RQ-0005: type the next contract after the later breakpoint, most likely a graphics device creator or physical-page mapping function. The browser agent should ask for complete files and mark every uncertain value as UNKNOWN.

## Rules

- Do not ask for real product names, real paths, publisher names, or keys.
- Do not propose lowering resolution/quality as a fix.
- No network, telemetry, anticheat, or payload modification.
- If a safe return value is unknown, say UNKNOWN and propose a cheap experiment.
