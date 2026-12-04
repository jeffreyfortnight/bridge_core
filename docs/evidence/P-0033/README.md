# P-0033 evidence — the placeholder PSO works, the command signature is translated, the next wall is `0x250`

Runs 2026-12-04, full reproduction stack from `docs/STATE.md` plus
`RTC_DEV_COMPUTE_PSO=1 RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568 RTC_DEV_CMDSIG_XLAT=1`.
Raw extracts: `substitute-and-cmdsig.txt`, `next-wall.txt`. The 31 MB minidump stays local.

## What was asked

P-0032 left the builder's 49th pipeline as a driver fail-fast. The owner approved a temporary
placeholder **if it affects only ray tracing**. Two questions: does the builder block the first
frame at all, and what comes after it?

## What is MEASURED

1. **The placeholder is honest and works.** `RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568` answers the 49th
   call with a real PSO built from the last container that compiled against the *same* root signature
   (call #48, 0x1194 bytes). The trace records every hit:
   `n=49 size=0x9568 root=… cached_root=… -> hr=0x0 out=…`. The requested pipeline is not created and
   the log says so.

2. **The next wall is a console-only command signature.** The image then creates five command
   signatures. The third carries indirect-argument type `105` — `D3D12XBOX_INDIRECT_ARGUMENT_TYPE_
   DISPATCH_L2` (GDKX `d3d12_indirect_argument_type_xs.md`) with `DispatchL2.Flags = 0` — and the PC
   runtime rejects the unknown enum inside `ValidateCommandSignature` (cdb stack:
   `D3D12Core!CDevice::ValidateCommandSignature` → `ThrowFailure` → image handler, exit 3).
   With `RTC_DEV_CMDSIG_XLAT=1` type 105 becomes `DISPATCH` (2), the 12-byte payload is unchanged,
   and all five signatures return `hr=0x0`:
   `cmdsig #3 byte_stride=12 num=1: translated 1 DISPATCH_L2(flags=0) -> DISPATCH`.

3. **The wall after that is device slot `0x250`.** The image asserts at `IMG+0x1e6c2c5` with
   `rax=0x80004001` (`E_NOTIMPL`); the instruction before the `int3` is `call [rax+0x250]`, i.e. slot
   index 74. The reference layer names that slot `RegisterPagePoolX(address, page count, handle out)`
   (REPORTED: `darner-gpu/src/device.rs:1036`), and the call's registers match: `rdx` = address,
   `r8d` = page count, `r9` = handle out.

## What this proves

- MEASURED: the BVH builder does **not** block the first frame by itself — with a placeholder PSO the
  image proceeds to command signatures and then to a page-pool registration.
- MEASURED: the console command-signature enum differs from PC only at values >= 100; `DISPATCH_L2`
  with flags 0 is a plain dispatch and translates exactly.
- UNKNOWN: what the image does with the page-pool handle; the next patch must read the reference's
  `resource.rs` and decide whether a real handle can be produced (no fake success).

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568 RTC_DEV_CMDSIG_XLAT=1 \
    RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    rtc-launcher.exe rtc/config/layer.toml

## Limits

- The placeholder returns a pipeline for a different program. It is harmless only while the image
  does not dispatch it; with RT on it would compute garbage. It must not become a default and must be
  removed before E5.
- The command-signature translation covers `DISPATCH_L2` with flags 0 only; any other console type
  (or non-zero flags) is refused with `E_NOTIMPL`, not guessed.
- `RegisterPagePoolX` is identified from the reference layer (REPORTED), not from a local header; the
  argument reading is consistent with the registers but not proven by a signature document.
