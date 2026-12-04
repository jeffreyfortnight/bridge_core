# ADR-0007 — the BVH-builder compute programs: the console→DXIL premise is corrected

Date: 2026-12-03, corrected 2026-12-04 (P-0032). Status: PROPOSED, scope rewritten.
Evidence: P-0029, P-0030, P-0031, P-0032.

## Context

P-0029 mapped the console `CreateComputePipelineStateX` head to a PC
`D3D12_COMPUTE_PIPELINE_STATE_DESC`; 48 of 49 compute pipelines built. P-0030 showed the one failure
is the BVH builder's `LeafRehydration` container, and P-0031 proved the host really compiles the
forwarded bytecode (corrupting the magic gives `E_FAIL`, the DXIL tail `E_INVALIDARG`).

## Correction (MEASURED, P-0032)

The original text assumed the console `CS` is console GPU code and that ADR-0007 path A
(console GFX10 → host DXIL translation) was the way forward. That premise is **wrong for this
image**: all 49 dumped containers are `XboxBvhBuilder` programs built by
`dxcxbox 2504.2509.11601.10011`, `cs_6_5`, DXIL 1.5, validator 1.8 — DXIL already. The host
compiles 48 of them, so no GFX10→DXIL translation is involved anywhere on this path.

The one failure is a **fatal error inside the NVIDIA user-mode driver** (`nvwgf2umx`,
`__fastfail(FAST_FAIL_INVALID_ARG)`) raised while compiling that program. The root signature is
validated first (a different signature returns a clean `E_INVALIDARG`), so the crash is in the
driver's compiler, after validation. No metadata-level transform of the container avoids it
(chunk swaps, DXIL version/shader-model patches, chunk removal, bitcode truncation: P-0032).

## Decision

Do not forward the failing container raw *and do not start a GFX10 translator*. The open question is
now which of three paths to take:

- **A′ — driver-trigger hunt.** Keep bisecting with `rtc-pso-probe` (one container in ~1 s) to find
  a byte-level form the NVIDIA compiler accepts. Cheapest to try, no lead yet, may not exist.
- **B — HLE-replace the builder.** Serve `bvh_x`'s exports from a host-side builder (DXR/D3D12), as
  the reference's `darner-hle`/`hwrt` do. Bypasses the pipelines but removes the builder's own
  behaviour from the measured run; a large subsystem either way.
- **C — placeholder-PSO diagnostic.** Answer the failing call with a real PC PSO built from another
  container, loudly logged, default OFF, to measure whether the builder blocks the first frame at
  all. Not a fix; a dispatch of that pipeline would compute garbage.

`RTC_DEV_COMPUTE_PSO` stays opt-in, `RTC_DEV_COMPUTE_PSO_SKIP` stays diagnostic only.

## Consequences

- The "new subsystem" the original text announced (console→DXIL translation + resource tracking) is
  **not** required by this image; it would have been built on a false premise.
- The console→PC description mapping of P-0029 stands and is reused unchanged.
- The blocker is now a driver-level failure on a single program; any fix is either a workaround for
  that program or a replacement of the builder, not a general translation layer.
- `rtc-pso-probe` becomes the standard bench for container questions.

## Alternatives considered

- Keep forwarding raw: MEASURED to kill the host on this program (P-0030/P-0032). Rejected.
- Fabricate/return a dummy PSO as a fix: violates AGENTS §1 (no fake success). Rejected as a fix;
  allowed only as the labelled DIAG in C.
- Drop the builder pipelines and continue: MEASURED the image stops on the missing pipeline (P-0030).
  Rejected.
