# P-0030 — the P-0029 boundary is one BVH program; the host faults compiling it (diagnostics landed)

Date: 2026-12-03. Status: diagnostic-only. No default change; the boundary is characterized, not
fixed.
Evidence: `docs/evidence/P-0030/`.

## Intent

P-0029 left a boundary: the 49th `CreateComputePipelineStateX` container (`size=0x9568`) made the run
stop. Is it size, memory, or the program itself? Decide before writing any fix.

## What changed (diagnostics only, default OFF)

`proxy/crates/rtc-proxy/src/devwrap.rs`:

- `RTC_DEV_COMPUTE_PSO_DUMP=1`: write each compute container to the trace directory as
  `compute-<n>-<size>.bin` (reads only the image's memory; capped at 1 MiB).
- `RTC_DEV_COMPUTE_PSO_MEM=1`: log process/system commit around each host compile.
- `RTC_DEV_COMPUTE_PSO_SKIP=<sizes>`: answer `E_NOTIMPL` for listed container sizes instead of
  forwarding. Pure, unit-tested parser (`parse_skip_sizes`, hex or decimal).
- `SLOT_COMPUTE_PSO` fix from the P-0029 follow-up is retained (index `0x3e`, not offset `0x1f0`).

## MEASURED (see `docs/evidence/P-0030/wall-characterization.txt`)

- The fatal crash is **inside** the host `CreateComputePipeline` call: call #49 never returns; the
  process dies with no dump and no game `crash.log`; the launcher sees the child gone (exit 127).
- It is **not** memory: at the call, 10.3 GB of system commit is free.
- It is **not** size or shape: the container is byte-identical every run, is well-formed DXIL, and
  larger containers (0x1230c, 0xb1e4) build fine.
- The container is the BVH builder's `LeafRehydration` program (`bvh_x`).
- `RTC_DEV_COMPUTE_PSO_SKIP=0x9568` replaces the fatal crash with the image's own catchable throw but
  the image still stops — a needed pipeline cannot just be dropped.
- Turning off our exception handlers changes nothing.

## The finding

The wall is **one specific compute program the host runtime cannot compile**, not a translation or
resource limit. The console→PC mapping of P-0029 is correct for every other program (48/48).

## Next

Read the host's compile path or the reference's translated form for this program class; decide whether
the container must be reshaped for the host, or the host genuinely refuses/ faults on it.

## Rollback

No default change; all three flags are OFF and the `SLOT_COMPUTE_PSO`/desc code is unchanged from
P-0029. Revert the single commit to drop the diagnostics.
