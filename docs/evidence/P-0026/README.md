# P-0026 evidence — the unhandled C++ throw names its module

Run 2026-12-03: the full reproduction stack from `docs/STATE.md` plus `RTC_DIAG_CPP_THROW=1`.
Raw trace: `cppthrow.txt` (redacted; the thrown type symbol is masked, see below).

## What was asked

`docs/STATE.md` "Next" #1: the process ends with an unhandled C++ exception (`0xe06d7363`) after the
root-signature stub, and the throw site was UNKNOWN because `diag_veh` treated that code as noise.
This run logs it behind a new opt-in flag and names the module and the stack.

## The flag

`RTC_DIAG_CPP_THROW=1` (default OFF). MSVC uses `0xE06D7363` as ordinary control flow, so the default
path stays silent. When on, the VEH logs, for the first 8 throws then on counts 10/100/1000…:

- the record parameters (`magic=0x19930520`, `object`, `ThrowInfo` pointer, `image_base`);
- the module that owns the record (`throw_module=`), by basename;
- the first 0x20 bytes of the thrown object;
- the decoded `ThrowInfo`: its four 32-bit RVAs, `pCatchableTypeArray`, and the descriptor cluster;
- a 32-frame RtlCaptureStackBackTrace.

## MEASURED (this run)

    CPPTHROW code=0xe06d7363 magic=0x19930520 nparam=4 object=0xec191feaa0
             throw_info=MOD@0x7ff8cb2c0000+0xd2538 veh_owner=alloc_shim n=1
    CPPTHROW object_bytes=0140008095020000...        ; first word = 0x80004001
    CPPTHROW throw_module=bvh_x.dll                  ; the module that owns the ThrowInfo
    CPPTHROW info=[0x0,0x0,0x0,0xd2528] cta=+0xd2528 n=1 pType0=+0xd4208 ...
    CPPTHROW bt[19]: PROXY+0x90e8 <- NTDLL+0xc6df6 <- ... <- IMG+0x2479455 <- IMG+0x19f4f54 <- ...

Facts that follow, all from this single run:

1. **The throw's first stack frame above the runtime is the proxy, then `bvh_x.dll`, then the image.**
   The image frames are `IMG+0x2479455` (the root-signature caller) and `IMG+0x19f4f54` (device
   init). So the throw happens on the same path as the `PFIRST ... SerializeVersionedRootSignature`
   event, not somewhere unrelated.
2. **The thrown object's first word is `0x80004001` = `E_NOTIMPL`.** That is exactly the return value
   the `gfx_x` stub gave in the same run (`ret=0x80004001`). The module wraps that HRESULT into a
   C++ object and throws it.
3. **The module that owns the throw is `bvh_x` (the BVH builder).** It is the consumer of the
   serialised root signature, and it is where the exception is raised.

## What the type-name decoder does and does not claim

`ThrowInfo` is decoded as **32-bit RVAs from the module base** (MEASURED: `pCatchableTypeArray`
`+0xc` = `0xd2528`, which resolves inside the throwing module). The array has `n=1` and one
`CatchableType`; its `pType` RVA is `0xd4208`. The bytes at `pType+0x10` are **not** a valid `.?A`
string, so the decoder reports `type0=UNKNOWN` and prints the descriptor *cluster* it found nearby
instead. The neighbouring name belongs to a different RTTI record, so it is **not** presented as this
throw's type. The exact type of the exception stays UNKNOWN; its module and its payload
(`0x80004001`) do not.

## Why the raw name is masked in this artifact

The descriptor cluster contains a full MSVC decorated name (a target-module class and function
name). AGENTS.md §1 forbids target symbol names in the repository, and `redact.py` did not cover
them before this run. The tool now masks decorated names (`.?A…`) in addition to the declared map,
so `cppthrow.txt` carries `<SYMBOL_REDACTED>` where the symbol was and keeps the shape.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 \
    rtc-launcher.exe rtc/config/layer.toml

The trace lands in `%TEMP%/rtc-typed-<pid>.log` (`RTC_TYPED_TRACE` overrides it). No frame, no
present, no tick — the image still stops in system init.

## Static cross-check (read-only)

`tools/pe_rva.py` on the throwing module: the `CatchableTypeArray` at RVA `0xd2528` is
`{n=1, rva=0xd2500}`; `0xd2500` is a `CatchableType` whose `pType` RVA is `0xd4208`. `0xd4208` is a
`TypeDescriptor` (`spare=0x18024318, name=.J…` pattern); the valid `.?A` string sits at `0xd4230`,
i.e. the *next* descriptor. This is why the decoder refuses to name the type from `pType+0x10`.
