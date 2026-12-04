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

Outside the image, one compute container can be compiled on its own — the bench for any question
about the compute-PSO wall (P-0032):

    cd proxy && cargo run --release -p rtc-pso-probe -- <container.bin> --root <rs-blob.bin>
    rtc-pso-probe <container.bin> --root <rs-blob.bin> [--node N]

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
| `RTC_PHYS_MAP_RUNS` | one mapped view per contiguous page run instead of per 64 KiB page (ADR-0003) |
| `RTC_PHYS_MAP_ALIGN` | `reservation`: lay each section out 1:1 with the VA reservation (ADR-0005), default allocation order |
| `RTC_LAYER_UEF` | `0` disables the layer's exception report (`EXC`/`VEH` lines) |
| `RTC_GFX_VM` | `fail` (default) / `precedent` / `alloc_range` answer to `D3D12ConfigureVirtualMemoryX` |
| `RTC_CRED_FACTORY` | `object` serves `DStorageGetFactory` from a logging object; default `off` |
| `RTC_SLOT85_HEAP` | `section` opens the heap from the mapped section instead of the VA region |
| `RTC_DESC_HEAP_ABI` | translate the descriptor-heap console ABI: slot 14 wrapper and heap handle getters returned in RAX |
| `RTC_DEV_COMMITTED3` | translate device slot 0x3f8 (`CreateCommittedResource3`) to the PC call (P-0024) |
| `RTC_SLOT25_ARGS` | answer device slot 0xc8 (`GetResourceAllocationInfo`) with the computed console rules instead of forwarding (P-0023) |
| `RTC_SLOT25_TRACE` | log every slot 0xc8 answer to `slot25.log` in the trace directory |
| `RTC_DESC_HEAP_SKIP_ASSERT` | skip the console-only handle-base assert at `IMG+0x1cf336c`; logged on every hit |
| `RTC_DEV_COMPUTE_PSO` | translate device slot 0x1f0 (`CreateComputePipelineStateX`) to the PC compute pipeline (P-0029) |
| `RTC_DEV_COMPUTE_PSO_DUMP` | DIAG only: write each compute container to `compute-<n>-<size>.bin` in the trace dir (P-0030) |
| `RTC_DEV_COMPUTE_PSO_MEM` | DIAG only: log process/system commit around each compute-PSO host compile (P-0030) |
| `RTC_ROOT_SIG_DUMP` | DIAG only: write each serialised root-signature blob to `rs-<n>-<size>.bin` in the trace dir (P-0032) |
| `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` | DIAG only, never a fix: answer the listed container sizes with a real PSO built from the last container that compiled against the same root signature; a dispatch of that pipeline computes garbage (P-0033) |
| `RTC_DEV_CMDSIG_DUMP` | DIAG only: write each command-signature desc and its argument array to `cmdsig-<n>.bin` in the trace dir (P-0033) |
| `RTC_DEV_CMDSIG_XLAT` | translate console indirect-argument types in a command signature: `DISPATCH_L2` (105) with flags 0 becomes `DISPATCH`; anything else is refused (P-0033) |
| `RTC_DEV_PAGE_POOL` | translate `RegisterPagePoolX` (device `0x250`) / `UnregisterPagePoolX` (`0x258`): validate, record the range, hand out a handle (P-0034); the pool's section is created on the first mapped page or heap, not at registration (P-0035) |
| `RTC_DEV_SAMPLER_UNBOUNDED` | map the console-only descriptor heap type 4 (`SAMPLER_UNBOUNDED`) to a PC `SAMPLER` heap and its increment (P-0034) |
| `RTC_DEV_LIST_TRACE` | DIAG only: write every forwarded command-list call to the file trace (P-0034) |
| `RTC_D3D12_GBV` | DIAG only: enable GPU-based validation (very slow; patches shaders) (P-0034) |
| `RTC_DEV_COMPUTE_PSO_SKIP` | DIAG only: comma-separated container sizes (hex/dec) answered `E_NOTIMPL` instead of forwarded (P-0030) |
| `RTC_DEV_COMPUTE_PSO_CORRUPT` | DIAG only: zero the `DXBC` magic of the listed call's container before forwarding (proves the host compiles it, P-0031) |
| `RTC_DEV_COMPUTE_PSO_CORRUPT_TAIL` | DIAG only: zero the last 4 bytes of the listed call's container before forwarding (P-0031) |
| `RTC_SPAN_SKIP_ASSERT` | skip the console-only 2 MiB span check at `IMG+0x247af2d` (P-0025); logged on every hit |
| `RTC_DIAG_CPP_THROW` | `1` logs MSVC C++ throws (`0xE06D7363`) with the stack and the thrown type name, DIAG only |
| `RTC_DIAG_ROOT_SIG` | DIAG only: log every device slot 16 (`CreateRootSignature`) blob digest and device-removal reason; on a removed device return that HRESULT instead of forwarding into a C++ throw |
| `RTC_DEV_CBV_RAW` | DIAG bridge: a device slot 17 (`CreateConstantBufferView`) whose `BufferLocation` is a CPU-readable console VA is snapshotted into an upload arena and rewritten; correct only if the image writes the constant buffer before creating the view |
| `RTC_PROXY_RET_<MODULE>_<SYMBOL>` | temporary return override without rebuild |
| `RTC_PROXY_FWD_<MODULE>_<SYMBOL>` | `1` enables forwarding for that export — both a declared `fwd=` slot and the typed root-signature wrapper (default OFF) |
| `RTC_PROXY_FWD_DUMP` | `1` logs the first 0x40 bytes of `args[0]` before each forward (why a forward was rejected); DIAG only |
| `RTC_XMEM_64K` | `strip` (default) drops the console `MEM_64K_PAGES` hint and logs it; `reject` refuses the call (alloc_shim) |
| `RTC_XMEM_FLAGS` | `log` (default) strips console-only allocation flags and logs them; `precedent` keeps the third-party spelling (alloc_shim) |
| `RTC_XMEM_PHYS` | `off` restores observe-only `XMemAllocatePhysicalPages` (always FALSE); default allocates real backing (alloc_shim) |
| `RTC_TYPED_TRACE` | path of the typed call trace, default `%TEMP%\rtc-typed-<pid>.log` |
| `RTC_PROXY_ALIAS` | build-time only: the neutral module alias baked into a proxy DLL (`RTC_PROXY_ALIAS=gfx_x cargo build`) |
| `RTC_PROXY_DIR` | set by the launcher: where the child process finds the proxy DLLs |
| `RTC_DIAG_VEH` | `0` disables the vectored exception trace (`VEH` lines) |
| `RTC_DIAG_VEH_BYTES` | `1` prints the 128 code bytes around the faulting address |
| `RTC_DIAG_UEF` | `1` reports the unhandled-exception filter (`UEF reached` lines) |

### Reaching the descriptor-heap path

The phase below needs more than one flag; this is the measured combination (see
`docs/evidence/P-0022/README.md`):

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    [RTC_DESC_HEAP_ABI=1] [RTC_DESC_HEAP_SKIP_ASSERT=1] [RTC_SLOT25_ARGS=1] [RTC_DEV_COMMITTED3=1] \
    [RTC_SPAN_SKIP_ASSERT=1] [RTC_DIAG_CPP_THROW=1] \
    [RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1]

The last line is what carries the image past the root-signature wall (P-0028): without it the serialiser
answers `E_NOTIMPL`; with it the console flag bits are dropped and the host `d3d12.dll` returns `S_OK`.

Drop `RTC_GFX_DEVICE=real` and the image stops at `IMG+0x1e1cfe9` with `E_NOTIMPL` in `RAX`.

## Status

REPORTED from `docs/STATE.md`: offline builds are green, the proxy pack loads, the layer runs in
observe mode, and the image reaches the descriptor-heap path with the opt-in flag stack below.

MEASURED 2026-12-03: the 174 MiB buffer of device slot `0x85` is created (`hr=0`) once the section
follows the reservation (`RTC_PHYS_MAP_ALIGN=reservation`, ADR-0005), and the next wall is the
descriptor-heap console ABI — the image reads the heap handle from `RAX`, the PC runtime writes it
through a hidden pointer in `RDX`. `RTC_DESC_HEAP_ABI` translates that shape, and slot 0xc8 answers with computed console allocation
rules (P-0023). The current stop is `IMG+0x247af2d` (a 64 MiB span where the image allows 2 MiB); it is a range
from 0 to 64 MiB (`docs/adr/ADR-0006-*.md` records the refuted descriptor-arena guess).
No frame has been produced yet. Every new control is off by
default.

## Non-goals

No online features, anticheat, DRM or entitlement work; no redistribution of the target image or
its assets; no performance claims without a local frame log with p50/p95/p99.

## License

No license file exists yet, so no rights are granted to third parties. See
`docs/adr/ADR-0001-license.md`; the choice belongs to the repository owner. Do not copy third-party
code until that decision exists.
