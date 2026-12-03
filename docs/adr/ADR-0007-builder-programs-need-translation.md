# ADR-0007 — the BVH-builder compute programs must be translated, not forwarded

Date: 2026-12-03. Status: PROPOSED (owner to confirm the direction).
Evidence: P-0029, P-0030.

## Context

P-0029 mapped the console `CreateComputePipelineStateX` head to a PC
`D3D12_COMPUTE_PIPELINE_STATE_DESC` and 48 of 49 compute pipelines built. P-0030 showed the one
failure is the console BVH builder's programs (`bvh_x`, e.g. `LeafRehydration`): the container is
byte-identical every run, well-formed `DXBC` + `DXIL`, larger containers build, and there is no
memory shortage — yet the host `CreateComputePipeline` call **faults inside** (no dump, child exits
127). The container embeds an RDNA2 `...\XboxBvhBuilder\...LeafRehydration.pdb` path.

## What the reference does (REPORTED, Darner `pipeline/host.rs`, `pipeline.rs`, `spill.rs`,
`docs/fork-ray-tracing.md`)

- Darner **never hands the title's container to the host device**. It translates the container's
  GFX10 code to host DXIL and passes *its own* `dxil.as_ptr()` as `CS`.
- It flags exactly these programs by the **spilled user-data table** (a compute program whose root
  parameters live in a table read by `s_load_dword`, because the root signature needs more regs than
  the program has): "every compute program of `XboxBvhBuilder.dll` is of this kind". It translated
  **all 52/53** of the title's builder pipelines.
- Its rule — a builder dispatch runs only while **every** builder pipeline has a host pipeline,
  otherwise none run — is a *post-translation* safety rule: a partly-translating builder wrote garbage
  bounds into title memory and crashed. It is not the fix for creation.
- Dominant cost named: raw-address title memory from shaders (a per-64-KiB directory, the host side of
  `memory.rs`), on top of the translator itself (`darner-shader`, ~4 MB source, plus a shader test
  harness). Hardware OC instruction emulation lives there too.

## What the GDKX reference confirms (MEASURED, read-only)

`id3d12device_createcomputepipelinestatex.md` gives the console signature
`CreateComputePipelineStateX(const D3D12_COMPUTE_PIPELINE_STATE_DESC* pBaseDesc, UINT NumExtendedDescs,
const D3D12XBOX_EXTENDED_COMPUTE_PIPELINE_STATE_DESC* pExtendedDescs, REFIID, void**)`. So our P-0029
mapping is right: the head is an ordinary **PC** `D3D12_COMPUTE_PIPELINE_STATE_DESC`, and the only
console extra is the shader-limits extension list (our image passes none). The description says nothing
about translating the bytecode: the console takes console GPU instructions. The serializer contract
(`D3D12XBOX_DESERIALIZE_SHADER`: `pGpuInstructions`, raw and 256-aligned, executed in place) confirms
the `CS` of a console PSO is **console GPU code**, not PC DXIL — which is why the host faults on it.

## Decision

Do **not** forward the BVH-builder compute programs raw to the host (the current path: it faults the
host). They need a form the host accepts. Two paths:

- **A — adopt a console-shader translation (recommended).** Translate the console container's GFX10
  code to host DXIL before `CreateComputePipelineState`, and flag the builder programs by the spilled
  user-data table. This is what the reference does and it is the only path that also serves the
  traversal programs later (E5, ray-traced image). It is the larger build.
- **B — HLE-replace the builder.** Serve `bvh_x`'s exports from a host-side builder (DXR/D3D12), as
  the reference's `darner-hle`/`hwrt` do. It bypasses the compute pipelines but removes the builder's
  own behavior from the measured run and is not a smaller task in the end.

Until A is begun, `RTC_DEV_COMPUTE_PSO` stays opt-in, the builder programs are a known wall, and
`RTC_DEV_COMPUTE_PSO_SKIP` remains diagnostic only.

## Consequences

- A new subsystem (console→DXIL translation + resource tracking) enters the project; it is a
  prerequisite for E5, not a side quest.
- The console→PC description mapping of P-0029 stands and is reused; only the `CS` bytecode changes
  from "the console container" to "the translated host DXIL".
- Verify first, cheaply, whether the 48 pipelines that *did* build are host-valid by construction or
  coincidental, so the translation scope is known (one experiment, next session).

## Alternatives considered

- Keep forwarding raw: MEASURED to fault the host on the builder programs (P-0030). Rejected.
- Fabricate/return a dummy PSO: violates AGENTS §1 (no fake success). Rejected.
- Drop the builder pipelines and continue: MEASURED the image stops on the missing pipeline (P-0030).
  Rejected.
