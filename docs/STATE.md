# STATE — bridge_core

Updated: 2026-12-04 08:45. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — twenty walls named, none of them the last. With the P-0033 placeholder (DIAG, RT-only) the image
passes the BVH builder, creates five command signatures and reaches the console page pool. P-0035 made
the pool's section lazy, because a `SEC_COMMIT` section charges its whole 6.1 GiB at creation and the
host does not have it. No tick, no `PFIRST` — E1k is **not** closed.

## Reproduction (MEASURED 2026-12-04, `docs/evidence/P-0032/`)

- `RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    [RTC_DEV_COMPUTE_PSO_DUMP=1] [RTC_ROOT_SIG_DUMP=1] \
    [RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568] [RTC_DEV_CMDSIG_XLAT=1] \
    [RTC_DEV_PAGE_POOL=1] [RTC_DEV_SAMPLER_UNBOUNDED=1] \
    [RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1]`

Dropping `RTC_GFX_DEVICE=real` or `RTC_GFX_VM=precedent` stops the image at `IMG+0x1e1cfe9` with
`E_NOTIMPL` in `RAX` — a false wall.

## Current wall (MEASURED)

| Flags | Stop | Detail |
|---|---|---|
| heap ABI off → `RTC_SPAN_SKIP_ASSERT` | `D3D12Core+0x5c0c7` … `0xE06D7363` | five earlier stops, each closed by P-0022..P-0026 |
| + masked-flags wrapper ON | device slot `0x1f0` | serialiser `S_OK`, image advances, `0x1f0` = `E_NOTIMPL` (P-0028) |
| + `RTC_DEV_COMPUTE_PSO=1` | `nvwgf2umx` fail-fast | 48 PSOs built; `LeafRehydration` (0x9568) kills the driver (P-0032) |
| + `RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568` | `CreateCommandSignature` throw | builder bypassed; type 105 `DISPATCH_L2` rejected (P-0033) |
| + `RTC_DEV_CMDSIG_XLAT=1` | `IMG+0x1e6c2c5`, `rax=E_NOTIMPL` | slot `0x250` (`RegisterPagePoolX`) not implemented (P-0033) |
| + `RTC_DEV_PAGE_POOL=1` | `IMG+0x19f5291`, `rax=0` | `XMemAllocatePhysicalPages(99776)` failed with `ERROR_COMMITMENT_LIMIT`; image does not branch (P-0035) |
| + lazy sections (P-0035) | host, not a contract | 08:29 run died at `IMG+0x1e1d4e0` on a 2.3 GiB `VirtualAlloc2`: the probe sweep had pinned ~5.5 GiB of commit. Needs a host with commit back |

### Direct3D's rules for the pool backing (MEASURED 2026-12-04, `docs/evidence/P-0035/`)

- `OpenExistingHeapFromFileMapping` (device slot 49) takes a pagefile `SEC_COMMIT` section, 64..2048 MiB
  `hr=0x0`; it refuses `SEC_RESERVE` and refuses a file-backed section, both `0x80070057`.
- A section opened as a heap keeps its commit: 256 MiB did not return after heap + section + device
  release. HYPOTHESIS: held until reboot. The pool must therefore never be opened as a heap early.
- Consequence: the 6.1 GiB pool cannot be backed on a host with less than that free, and the section
  is created only when the image first maps a page or opens a heap over it.

The 2 MiB assert is **not** a resource size: `IMG+0x247ad10` writes an `(offset, size, flags)` struct
inline from two constants (64/82 MiB), the addend is 0, the `int3` is not a branch target and nothing
after it reads the span — so the skip reproduces the passing path (full decode: P-0025).

The 49th call is a **driver fatal error, not a contract** (P-0032): `c0000409` subcode `0x5`
(`FAST_FAIL_INVALID_ARG`), `int 29h` in `nvwgf2umx!NVDEV_Thunk`, no WER event, no dump. The root
signature is validated first (a wrong one returns a clean `E_INVALIDARG`), so the crash is in the
driver's DXIL compiler, after validation. Container transforms do not avoid it (P-0032), and no opcode
separates the failing program from the 48 that compile.

## Quality compromises (owner: nothing may cost picture quality)

- `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` is the **only** one that changes what the image computes: a PSO for a
  different program, so a dispatch of the BVH builder would write garbage. DIAG only, OFF by default,
  gone before E5. With RT off it is not expected to run — UNKNOWN until the image passes init.
- Everything else is an ABI translation or a diagnostic and does not alter output (heap ABI, committed
  resource, computed sizes, root-signature flags, command-signature types, storage factory, skips).
- Any new quality-affecting shim goes into this list in the same commit; there are none today.

## What is true locally (MEASURED)

- `target.exe` PE32+, base `0x140000000`, export `hook_export` at `0x6844380`, 587 imports from 68 DLLs.
- `check --exe` OK, 0 missing imports in 7 modules; both workspaces build `--locked`; tests `gfx_x`
  82/82, `alloc_shim` 57/57, `rtc` 6/6.
- All 49 dumped compute containers are `XboxBvhBuilder` DXIL programs (`dxcxbox 2504.2509.11601.10011`,
  `cs_6_5`, DXIL 1.5, validator 1.8); 48 declare wave ops, the failing one does not.
- `rtc-pso-probe <container> [--root <blob>] [--node N]` compiles one container outside the image in
  ~1 s; `RTC_ROOT_SIG_DUMP=1` dumps the root signatures. The image's 49th program still kills the
  NVIDIA compiler (P-0032); the placeholder is the only way past it.
- Device slot `0x1f0` (`CreateComputePipelineStateX`) is called `(this, desc, ext_count, ext, iid,
  out)`; `desc` is a `{ root, { code, size } }` head, `iid` is the PC `ID3D12PipelineState`, every call
  carries `ext_count=0`. The head maps to a PC `D3D12_COMPUTE_PIPELINE_STATE_DESC` (`CS` = container).
- Slots 0x85, 0x3f8 and 0xc8 are MEASURED in P-0022/P-0024/P-0023; do not forward their console descs.
- Tools: `python tools/dmp_exc.py <dmp>`, `python tools/pe_rva.py <image> <rva> [--len N] [--calls] [--xref]`,
  `python tools/redact.py <in> <out>` (required before any evidence commit). The image's crash log still
  says `Game State: System Init`, `Frame: 0`; no tick, no present.

## Closed walls

Twenty-one stops are closed (P-0008..P-0026, P-0028..P-0030, P-0033..P-0035): storage factory, drive
view, file object, physical pages, real device, the `rcx`/`rdx` swap, the aligned page model, the heap
ABI and its two console asserts, the computed allocation, `CreateCommittedResource3`, the span skip,
the throw trace, the masked root-signature flags, the compute-PSO mapping, the placeholder that passes
the BVH builder, the command-signature translation, the page pool, the sampler heap type and the
6.1 GiB commit charge. Fixes live in the patch files; the open one is P-0035's successor.

## Sources of record (read before inventing)

- **GDKX** `C:/unreal_project/GDKX/Xbox-DEV-2026-10-Microsoft-GDKX-10.0.26100.9661.zip` — the Xbox API
  reference and headers; outer container of 8 inner ZIPs, read without extracting. Check it FIRST for
  any console signature/struct/flag. See `docs/REFERENCES.md`.
- **Darner/VIctory** (mirror `git.gtahub.st/github/tyr0nsur--Darner`; local copy
  `.workbuddy-ai/tmp/darner/darner`) — the console-shader/D3D12 layer that gave P-0028/P-0029/P-0030.
  Ideas only, never code.

## Next

1. Re-run on a host with commit available (a reboot returns the ~5.5 GiB the probes pinned), then name
   the call that removes the device after the pool — P-0034's wall — with `RTC_DIAG_ROOT_SIG` and
   `RTC_DEV_CBV_RAW` in place.
2. If the image places resources in the 6.1 GiB pool before the tick, decide with the free-commit log
   line whether that pool can exist on this host at all.
3. Then E1k: first tick, `PFIRST`; then E2 (present hook, `F` line, p50/p95/p99). Placeholder gone before E5.

## Decisions

- ADR-0005 ACCEPTED (owner delegated): the aligned page model; flag opt-in until E1k closes.
- ADR-0007 CORRECTED 2026-12-04: no GFX10→DXIL translator; one program the NVIDIA compiler refuses.
- License MIT; the local repository is the source of truth, the public mirror is generated.
- Rust first, offline, no foreign prebuilt binaries; reference projects are patterns, never copies.

## Risks

- Two console asserts are skipped (`RTC_DESC_HEAP_SKIP_ASSERT`, `RTC_SPAN_SKIP_ASSERT`); each skip is
  logged, but a later fault depending on either invariant surfaces far from the skip.
- The heap wrapper hands out a PC heap; `GetDesc` is logged, not translated. Slot 25 answers `u64::MAX`
  for an unknown format.
- `RTC_GFX_VM=precedent` writes third-party console-layout GPU VA bounds (`0x80000000`..`0x27d8000000`).
  PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- The computed allocation sizes (P-0023) are a *model*. The image accepts them; acceptance is not
  proof. If a resource is placed at the wrong offset later, check these numbers first.
- The root-signature fix reads only the outer 0x40 bytes; nested structs may carry console bits —
  UNKNOWN. A different signature is rejected cleanly, so this has not bitten yet.
- The failing program's trigger inside the bitcode is UNKNOWN: the driver gives no error, only a
  fail-fast. Any workaround is empirical, and a placeholder PSO would compute garbage if dispatched.
- `RTC_DEV_COMPUTE_PSO_SKIP` is diagnostic: it trades a fatal driver crash for the image's catchable
  throw, and the image still stops. It must not become a default.
- A section opened as a D3D12 heap keeps its commit until reboot (MEASURED at 256 MiB). Every run that
  opens a heap over a pool section permanently costs the host that much: check free commit before a
  long series of runs, and prefer runs that do not reach `0x85`.
