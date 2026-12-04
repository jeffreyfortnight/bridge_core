# P-0032 evidence — the stop is a driver fail-fast on one DXIL program, not a host access violation

Runs 2026-12-04, full reproduction stack from `docs/STATE.md` plus `RTC_DEV_COMPUTE_PSO=1` and
`RTC_DEV_COMPUTE_PSO_DUMP=1`; one run also with `RTC_ROOT_SIG_DUMP=1` and one under cdb.
Raw extracts: `driver-failfast.txt`, `probe.txt`. Raw logs and containers stay local (binaries are
not committed).

## What was asked

P-0030/P-0031 left the wall as "the host `CreateComputePipeline` call never returns". Which module
kills the process, and with what exception? Is the container itself the trigger, or the state of the
call (root signature, node mask, memory)?

## What is MEASURED

1. **The process dies by `__fastfail(FAST_FAIL_INVALID_ARG)` inside `nvwgf2umx`** (the NVIDIA
   user-mode driver, 621.40 on an RTX 5070), not by an access violation: cdb reports
   `code c0000409`, `Subcode: 0x5 FAST_FAIL_INVALID_ARG`, and the faulting instruction is
   `int 29h` in `nvwgf2umx!NVDEV_Thunk`. No WER event and no dump are produced — consistent with
   P-0030's "the call never returns".

2. **All 49 containers are DXIL, not console GPU ISA.** Every one is an `XboxBvhBuilder` compute
   program built by `dxcxbox 2504.2509.11601.10011`, `cs_6_5`, DXIL 1.5, validator 1.8, with the
   same nine chunks. 48 compile on the host. This corrects ADR-0007's premise ("the `CS` of a
   console PSO is console GPU code"): for this image the bytecode is already the PC form, and 48 of
   49 programs prove the host accepts it.

3. **The root signature is validated before the driver compiles.** The image creates seven root
   signatures; the failing container and its passing neighbour share one. Handing the same container
   a root signature from another group returns a clean `E_INVALIDARG` (`0x80070057`), so the crash is
   *after* validation, inside the driver's shader compiler.

4. **The stop reproduces outside the image.** `rtc-pso-probe` (new, this patch) creates a device,
   applies the dumped root signature and calls `ID3D12Device::CreateComputePipelineState`: the
   passing neighbour returns `S_OK`, the failing container kills the probe the same way. One earlier
   run of the same pair returned `E_OUTOFMEMORY` (`0x8007000e`) instead — the driver's compiler
   either fails its own allocation or fail-fasts, depending on the run.

5. **No container-level transform avoids it.** Replacing `STAT`, `ILDN`, `HASH` or `PSV0` with the
   passing container's copy still dies. Patching the DXIL version or the shader model in the DXIL
   chunk header, removing a chunk, or cutting the chunk at the end of the bitcode are all rejected
   by the validator (`E_INVALIDARG`/`E_FAIL`) before the driver is reached. Node mask 0 and 1 both
   die; node 2 is rejected cleanly.

6. **No static pattern separates the failing program.** It uses no opcode the 48 do not use, and no
   opcode count is an outlier (>= 2x the passing maximum). It declares 1024 threads per group, which
   another passing container also does.

## What this proves, and the new wall

- MEASURED: the wall is a **fatal error inside the NVIDIA DXIL compiler** on one specific program.
  It is not memory, not the wrapper, not the root signature, not the container's metadata chunks.
- MEASURED: ADR-0007 path A as written (translate console GFX10 to DXIL) does not apply to this
  image; the programs are DXIL already.
- UNKNOWN: which construct in the bitcode the driver rejects. No metadata-level workaround exists,
  so the next step is a decision, not another guess: a placeholder-PSO diagnostic (does the builder
  block the first frame at all?), an HLE replacement of the builder, or deeper driver-bug hunting.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_DEV_COMPUTE_PSO_DUMP=1 RTC_ROOT_SIG_DUMP=1 \
    RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    rtc-launcher.exe rtc/config/layer.toml

    rtc-pso-probe compute-48-0x1194.bin --root rs-15-0xa4.bin   # S_OK
    rtc-pso-probe compute-49-0x9568.bin --root rs-15-0xa4.bin   # dies inside the call

## Limits

- The probe runs on the same GPU and driver as the game; a different driver or GPU may behave
  differently, and this machine cannot test that.
- The failing container's bitcode was not decoded further: the disassembly shows ordinary DXIL, and
  no instruction-level experiment was attempted (patching bitcode records is not supported here).
- The seven root signatures are dumped but their serialised layout was not parsed; only the
  "different signature -> clean E_INVALIDARG" property is used.
