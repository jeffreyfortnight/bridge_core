# P-0032 — the stop is a driver fail-fast on one DXIL program (and ADR-0007's premise is wrong)

Date: 2026-12-04. Status: diagnostic-only. No default change; every flag OFF.
Evidence: `docs/evidence/P-0032/`. Amends ADR-0007.

## Intent

P-0030/P-0031 left the wall as "the host `CreateComputePipeline` never returns". Name the module,
the exception and the trigger before writing any fix, and give the next session a way to test a
container in seconds instead of a full game boot.

## What changed

- `proxy/crates/rtc-proxy/src/typed_root_sig.rs`: `RTC_ROOT_SIG_DUMP=1` (DIAG, default OFF) writes
  each serialised root-signature blob to the trace directory as `rs-<n>-<size>.bin`, read through
  `ID3DBlob`'s documented vtable. Nothing else in the wrapper changed.
- `proxy/crates/rtc-pso-probe` (new bin crate): creates a PC device, optionally applies a dumped
  root signature, and calls `ID3D12Device::CreateComputePipelineState` on a container file, outside
  the image — the AGENTS §7 "measure from outside the process" path. Usage in its module header.
- `README.md`: the new flag and the probe command.

## MEASURED (see `docs/evidence/P-0032/`)

- The process dies by `__fastfail(FAST_FAIL_INVALID_ARG)` inside `nvwgf2umx` (NVIDIA 621.40,
  RTX 5070): `c0000409`, subcode `0x5`, `int 29h` in `nvwgf2umx!NVDEV_Thunk`. Not an access
  violation, no WER event, no dump — which is why P-0030 saw a call that "never returns".
- All 49 compute containers are `XboxBvhBuilder` DXIL programs (`dxcxbox 2504.2509.11601.10011`,
  `cs_6_5`, DXIL 1.5, validator 1.8). 48 compile on the host; the host really compiles them (P-0031).
- The root signature is validated first: a signature from another group gives a clean
  `E_INVALIDARG`; the shared signature lets the compile start and the driver dies inside it.
- The probe reproduces it: neighbour `S_OK`, failing container kills the probe. One earlier run of
  the same pair returned `E_OUTOFMEMORY` instead, so the driver either fails an allocation or
  fail-fasts.
- Container-level transforms do not help: swapping `STAT`/`ILDN`/`HASH`/`PSV0` still dies; patching
  the DXIL version or shader model in the chunk header, dropping a chunk or cutting the DXIL chunk at
  the end of the bitcode is rejected by the validator before the driver.
- No static pattern: the failing program uses no opcode the 48 do not, and no opcode count is an
  outlier. 1024 threads per group is not unique.

## The finding

The wall is a **fatal error in the NVIDIA DXIL compiler on one specific program**, not a contract we
can translate. ADR-0007 path A ("translate console GFX10 to DXIL") does not apply to this image: the
containers are DXIL already.

## Next

Owner decision, one of: (a) a DIAG placeholder PSO to measure whether the builder blocks the first
frame at all; (b) HLE-replace the builder (ADR-0007 path B); (c) keep hunting the driver trigger with
the probe. Recommendation and price go to the owner in the chat, not here.

## Rollback

Revert the single commit. `RTC_ROOT_SIG_DUMP` is OFF by default, the probe is a separate binary, and
no proxy behaviour changed.
