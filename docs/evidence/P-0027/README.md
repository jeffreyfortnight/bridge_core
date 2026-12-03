# P-0027 evidence — the serialiser forward: the throw wraps its HRESULT

Runs 2026-12-03, full reproduction stack from `docs/STATE.md` plus `RTC_DIAG_CPP_THROW=1`.
Raw extracts: `forward-vs-stub.txt`. Static signature source: GDKX reference page
`d3d12serializeversionedrootsignature_public.md` (read from the local GDKX docs archive, read-only).

## What changed

`D3D12SerializeVersionedRootSignature` is now a declared `fwd=d3d12.dll!…` slot, but forwarding is
**opt-in**: `RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1`. A declared forward with the
flag unset answers with its stub return (`E_NOTIMPL`) — the default path is unchanged.

Two supporting changes:

- `Slot::fwd_hits` (ABI both copies) counts calls that really took the forward path, and the
  `PFIRST` line prints it. Before this, `kind=forward` was printed even when the stub answered, so a
  log could claim a forward that never ran.
- Forwarding is gated by an env flag in `run()`; `forward_flag_accepts` is a pure, unit-tested
  function (only `1` enables it).

## The console signature is confirmed (REPORTED, not measured here)

The GDKX reference page gives:

    HRESULT D3D12SerializeVersionedRootSignature(
        const D3D12_VERSIONED_ROOT_SIGNATURE_DESC* pRootSignature,
        ID3DBlob** ppBlob,
        ID3DBlob** ppErrorBlob);

This matches the public PC shape. MEASURED argument sample from the caller at `IMG+0x2479455`:
`(a0, a1, 0, <ctx>)` = `(desc-ptr, ppBlob, ppErrorBlob=NULL, …)`, consistent with that prototype.

## The experiment (MEASURED)

| Run | Flag | PFIRST | Thrown object's first word | CPPTHROW lines |
|---|---|---|---|---|
| A | OFF | `kind=forward fwd_hits=0 ret=0x80004001` | `0x80004001` = `E_NOTIMPL` | 10 |
| B | ON  | `kind=forward fwd_hits=1 ret=0x80070057` | `0x80070057` = `E_INVALIDARG` | 12 |

Both runs reach the same stack (`… <- IMG+0x2479455 <- IMG+0x19f4f54 <- …`) and both still end in the
unhandled throw from `bvh_x`. The image never leaves system init.

## What this proves and what it does not

- MEASURED: the forward reaches `d3d12.dll` (the returned HRESULT changed from the stub's
  `E_NOTIMPL` to the runtime's `E_INVALIDARG`), and `fwd_hits` reflects it.
- MEASURED: the unhandled throw tracks the serialiser's return value — the object it carries changes
  from `E_NOTIMPL` to `E_INVALIDARG`. So the throw wraps the serialiser HRESULT. That part of the
  P-0026 hypothesis is confirmed.
- NOT solved: the forward is **not** the fix. A raw forward of the image's argument set is rejected by
  the PC runtime with `E_INVALIDARG` — the console desc this build passes is not the PC desc the
  runtime accepts (version/fields differ), the same class of mismatch P-0023 hit for slot 0xc8.
- UNKNOWN: which field of the passed `D3D12_VERSIONED_ROOT_SIGNATURE_DESC` the PC runtime rejects.

## Next (candidate, not yet done)

Decode the desc the image passes (its version word and sub-desc fields) and translate it to the PC
shape the runtime accepts, exactly as P-0023 does for allocation info — then re-run and check the
return is `S_OK` and the throw disappears. Keep the forward flag OFF until that translation exists.

## Addendum — what the image passes (`RTC_PROXY_FWD_DUMP=1`, MEASURED)

`forward-vs-stub.txt` name: `desc-dump.txt`. New opt-in flag `RTC_PROXY_FWD_DUMP=1` dumps the first
0x40 readable bytes of `args[0]` before a forward (reading the caller's own memory only, never probing
D3D — AGENTS.md §7):

    CALL gfx_x D3D12SerializeVersionedRootSignature arg0_dump=02000000ffffffff0300000000000000a0...
    CALL gfx_x D3D12SerializeVersionedRootSignature a0=0x…eef0 a1=0x…eee8 a2=0x0 a3=0x… ret=0x80070057

MEASURED facts from the dump:

- The first `u32` of the object passed in `RCX` is `2` = `D3D_ROOT_SIGNATURE_VERSION_1_1`
  (GDKX doc enum: 1 = 1_0, 2 = 1_1). So the image serialises a **version 1.1** root signature.
- The caller allocated a **0x18-byte** object (`mov ecx,0x18; call IMG+0x4f97130`) and passes its
  pointer in `RCX`, the context global in `RDX`, `0` in `R8`. The PC
  `D3D12_VERSIONED_ROOT_SIGNATURE_DESC` is at least 0x30 bytes (Version + union of Desc_1_0/Desc_1_1).

HYPOTHESIS: the console build's `D3D12_VERSIONED_ROOT_SIGNATURE_DESC` is laid out differently from
the PC one (a 0x18-byte object with `Version=2` where the PC runtime expects ≥0x30), and that is why
a raw forward returns `E_INVALIDARG`. The experiment that settles it: read `d3d12_xs.h` from the GDKX
archive and diff the struct, then translate the image's form into the PC form (the P-0023 pattern).

UNKNOWN: the exact field map beyond the leading version word; the dump is redacted to hex and the
sub-pointers are not followed (following them would be a separate, deliberate read).

## Rollback

Unset the forward flag (default OFF), or revert the commit. The `fwd_hits` field is a log-only
counter; removing it must touch both ABI copies together.
