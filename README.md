# bridge_core

Offline Rust research workspace for a read-only compatibility layer around a console-profile
Windows PE image. Goal: honest observability plus a small, auditable shim that lets the image run
in place, without copying or modifying it.

## Invariants

- The target image root is read only. No copies, writes, renames or ACL changes.
- No network, telemetry, keys, entitlements, anticheat work, or third-party binaries in the repo.
- External answers are UNTRUSTED until reproduced locally.
- No success value without the required out-parameter. Unknown contract => honest failure, flag off.
- External materials use neutral aliases only; the real mapping stays local and git-ignored.

## Layout

    AGENTS.md                     operating contract for an AI agent or a human
    README.md                     this file
    config/target.aliases.json    external alias catalog
    config/contracts/             data-only contract tables: slot -> meaning -> return policy
    docs/STATE.md                 single source of truth: phase, wall, next action
    docs/HANDOFF.md               <= 40 lines pointer for a new session
    docs/JOURNAL.md               append-only history
    docs/ROADMAP.md               phases and exit criteria
    docs/REFERENCES.md            sources we learn from and what we take
    docs/evidence/                committed, redacted text evidence
    docs/outbox/                  self-contained external requests (RQ-####)
    docs/inbox/                   external answers, UNTRUSTED (RA-####)
    docs/patches/                 one file per landed change: intent, commit, rollback, evidence
    docs/adr/                     decisions with alternatives and consequences
    proxy/                        proxy-DLL workspace: one source tree, seven modules
    proxy/exports/*.txt           data-only export lists and return policy (grammar in build.rs)
    rtc/                          launcher + layer workspace (in-process IAT hooks, frame log)
    tools/                        reproducible measurements and redaction

## Toolchain

Both workspaces pin rustc/cargo 1.98.0 (`rtc/rust-toolchain.toml`, `proxy/rust-toolchain.toml`),
target `x86_64-pc-windows-msvc`, `[net] offline = true`, static CRT. A Windows host is required.

## Build and test

    cd rtc   && cargo build --release --locked
    cd rtc   && cargo test  --release --locked
    cd proxy && RTC_PROXY_MODULE=alloc_shim cargo test -p rtc-proxy --release --locked
    cd proxy && RTC_PROXY_MODULE=gfx_x      cargo test -p rtc-proxy --release --locked
    cd proxy && cargo run --release -p rtc-proxy-build -- build --out ../proxy-out
    cd proxy && cargo run --release -p rtc-proxy-build -- check --exe <target.exe>

`cargo build` at the `proxy/` root only builds the helper tool: `default-members` is
`rtc-proxy-build`. The seven DLLs are produced by the `build` verb above. Likewise `cargo test`
without `-p rtc-proxy` reports 0 tests and proves nothing.

## Runtime

Copy `rtc/config/layer.example.toml` to `rtc/config/layer.toml` (git-ignored) and fill in the real
values. The example carries every key the parser reads, with neutral placeholders: `target.exe`,
`target.export_name`, `target.expect_export_rva`, `layer.tick_ms`, per-module `[<module>]` and
`[<module>.fn]` sections, `file_trace.enabled`. A config that lacks them starts the layer with no
hooks and skips the image identity check — a silent no-op, not a success.

## Opt-in flags (all default OFF)

| Flag | Effect |
|---|---|
| `RTC_CONFIG` | path to the layer config, required by the layer |
| `RTC_PROXY_MODULE` | build-time module selector for the shared proxy crate |
| `RTC_PROXY_TRACE_DIR` | directory for the proxy fail-fast trace, default `%LOCALAPPDATA%\rtc\logs` |
| `RTC_GFX_DEVICE` | `real` forwards the device wrapper to the PC device |
| `RTC_FRAMEPACE_X` | frame-pacing translation, DIAG only |
| `RTC_DEV_SLOT85_IMPL` | device slot 0x85 translation; returns the real HRESULT |
| `RTC_SLOT85_DIAG` | slot 0x85 extra diagnostics (heap desc, size fit) |
| `RTC_D3D12_DEBUG` | enable the PC D3D12 debug layer before device creation; log info-queue messages on a failed placement |
| `RTC_HWBP_TRACE` | hardware-breakpoint tracer, DIAG only |
| `RTC_PHYS_MAP_RUNS` | one mapped view per contiguous page run instead of per 64 KiB page (ADR-0003) |
| `RTC_PHYS_MAP_ALIGN` | `reservation`: lay each section out 1:1 with the VA reservation (ADR-0005), default allocation order |
| `RTC_LAYER_UEF` | `0` disables the layer's exception report (`EXC`/`VEH` lines) |
| `RTC_DEV_EXPERIMENT_S_OK_85` | DIAG probe, never a fix |
| `RTC_PROXY_RET_<MODULE>_<SYMBOL>` | temporary return override without rebuild |

## Status

REPORTED from `docs/STATE.md`: offline builds are green; the proxy pack loads and the layer runs in
observe mode. The image stops before its first tick at an `int3` guarded by a boolean, reached from
`IMG+0x19f4f58`. Device slot `0x85` is translated honestly; the PC runtime names its refusals
(MEASURED with the debug layer): the console-only flag bit `0x20000` is dropped and
`ALLOW_CROSS_ADAPTER` follows the heap. The remaining refusal is the heap model: the code places a
174 MiB buffer at the section page offset (158 MiB) of a 185 MiB heap. All new controls stay off by
default.

## Non-goals

No online features, anticheat, DRM or entitlement work; no redistribution of the target image or
its assets; no performance claims without a local frame log with p50/p95/p99.

## License

No license file exists yet, so no rights are granted to third parties. See
`docs/adr/ADR-0001-license.md`; the choice belongs to the repository owner. Do not copy third-party
code until that decision exists.
