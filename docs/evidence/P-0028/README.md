# P-0028 evidence — the desc is PC-layout; only console flag bits are dropped

Runs 2026-12-03, full reproduction stack from `docs/STATE.md` plus `RTC_DIAG_CPP_THROW=1`.
Raw extracts: `translation-ab.txt`.
Reference: the Darner/VIctory translation layers, `crates/darner-*/src/root.rs` (read locally).

## What was asked

`docs/STATE.md` "Next" #2: the image passes a console root-signature desc that the PC runtime rejects
with `E_INVALIDARG` (P-0027). Translate it, then check the return is `S_OK` and the throw disappears.

## The reference solution (PRECEDENT)

Darner's `root.rs` header states it outright: *"the description is laid out as on PC"*, and the only
translation between the console form and the host is to **drop the console-only flag bits**, mask
`0xff000000`, in a copy that is then forwarded to System32 `d3d12.dll`. Nothing else is rewritten.

## MEASURED: our desc *is* the PC layout (P-0027 `desc-dump.txt`, re-read here)

    Version            = 0x2   (D3D_ROOT_SIGNATURE_VERSION_1_1)
    NumParameters      = 3
    pParameters        = a valid pointer
    NumStaticSamplers  = 0
    pStaticSamplers    = NULL
    Flags              = 0x0300_0000   <- entirely inside the console-only mask 0xff000000

So the one field the PC runtime cannot accept is `Flags`; after masking it becomes `0x0`.

## The A/B (MEASURED, same flags, only the forward flag differs)

| Run | Flag | Typed call | Image advances? | Throw payload |
|---|---|---|---|---|
| A | OFF | `hr=0x80004001` (`E_NOTIMPL`), `forward=OFF` | no — `CreateRootSignature` never reached | `0x80004001` |
| B | ON  | `hr=0x00000000` (**`S_OK`**) with `blob_out` non-null, `flags 0x3000000->0x0` | **yes** — reaches `CreateRootSignature` (device slot 0x10) | `0x80004001` (a *different* call) |

Run B's full advance, in order:

    CALL typed D3D12SerializeVersionedRootSignature … flags=0x3000000->0x0 forward=ON hr=0x00000000 blob_out=…
    DEV slot=0x10 off=0x80 CreateRootSignature (#37) … rcx_is_wrapper=true
    DEV slot=0x3e off=0x1f0 (#2) … -> E_NOTIMPL (honest failure)
    CPPTHROW … throw_module=bvh_x …

## What this proves, and the new wall

- MEASURED: dropping the console flag bits is enough — the host `d3d12.dll` serialises the signature
  and returns `S_OK` **with a real blob**. The P-0027 `E_INVALIDARG` wall is closed.
- MEASURED: the image then creates the root signature (device slot 0x10) and **immediately** hits a
  new wall: device slot `off=0x1f0` answered `E_NOTIMPL`, and the same `bvh_x` throw follows.
- REPORTED (Darner/VIctory device table): `0x1f0` = `CreateComputePipelineStateX`, signature
  `(this, desc, extension count, extensions, iid, out)`. Console compute PSOs need their own
  translation, so `E_NOTIMPL` there is honest; the next patch is to implement it.
- The throw's payload stays `E_NOTIMPL` — but now it carries the value from slot `0x1f0`, not from the
  serialiser. The throw tracks the *last failing call's* HRESULT, not specifically the serialiser.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 \
    RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    rtc-launcher.exe rtc/config/layer.toml

## Limits

- The **nested** structures (`pParameters[3]`, and samplers — none here) were not read beyond the outer
  0x40 bytes. If a later fault traces back into root-signature data, dump and translate those.
- Whether the console compute-PSO description has a PC-mappable form at all is the next question;
  Darner's `pipeline::create_compute_x` is the place to read for that.
