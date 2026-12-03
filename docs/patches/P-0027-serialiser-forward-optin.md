# P-0027 — the serialiser forward is opt-in; the throw wraps its HRESULT, but a raw forward is rejected

Date: 2026-12-03. Status: forward landed behind `RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE`,
default OFF; the throw is not yet resolved.
Evidence: `docs/evidence/P-0027/`.

## Intent

`docs/STATE.md` "Next" #2: forward `D3D12SerializeVersionedRootSignature` to `d3d12.dll` behind its
own opt-in flag, verify the argument order, and re-run to see whether the throw (P-0026) disappears.

## What changed

- The export is declared `fwd=d3d12.dll!D3D12SerializeVersionedRootSignature`, but a declared forward
  no longer forwards by default: `run()` gates it on `RTC_PROXY_FWD_<MODULE>_<SYMBOL>=1`.
  `forward_flag_accepts` is pure and unit-tested (only `1` enables). Default = stub `E_NOTIMPL`.
- `Slot::fwd_hits` (both ABI copies) counts real forwards; `PFIRST` prints it, so `kind=forward` can
  no longer appear next to a stub's return value.
- The console signature is confirmed from the local GDKX reference
  (`HRESULT (const D3D12_VERSIONED_ROOT_SIGNATURE_DESC*, ID3DBlob**, ID3DBlob**)`), REPORTED.

## MEASURED (A/B, `docs/evidence/P-0027/forward-vs-stub.txt`)

    A  flag OFF  PFIRST … kind=forward fwd_hits=0 ret=0x80004001   object word 0x80004001 E_NOTIMPL
    B  flag ON   PFIRST … kind=forward fwd_hits=1 ret=0x80070057   object word 0x80070057 E_INVALIDARG

Both runs keep the same stack and both still throw from `bvh_x`.

## Interpretation (labelled)

- MEASURED: the forward reaches `d3d12.dll`; the HRESULT and the thrown payload both change with it.
- MEASURED: the unhandled throw wraps the serialiser HRESULT (P-0026 hypothesis, throw part).
- MEASURED: a raw forward is **rejected** by the PC runtime (`E_INVALIDARG`) — not a fix.
- HYPOTHESIS: the console `D3D12_VERSIONED_ROOT_SIGNATURE_DESC` differs from the PC one the runtime
  accepts (version/fields), the same class of mismatch P-0023 handles for `GetResourceAllocationInfo`.
  The experiment that settles it: decode the passed desc and translate it, then re-run.

## Rollback

Unset the flag (default OFF) or revert. `fwd_hits` must be removed from both ABI copies together; the
`abi_copies_are_byte_identical` test enforces that.
