# STATUS — bridge_core

Updated: 2026-12-06 (P-0062). This file wins over every other document. One line per closed wall lives in
`docs/HISTORY.md`; the code history is `git log`.

## Phase

E1k — the image must live past its first tick. A distinct first-tick marker in the log is the exit
criterion (see Next); the per-export `PFIRST` line is NOT it — that line already appears in every
crashing run. `IDENT` and `PATCH` are confirmed.
Thirty walls are closed, one line each in `docs/HISTORY.md`. The M8 marker `E1K firsttick` now fires
(P-0055), but the process faults 18 ms later, so **E1k is not closed** (survival is the gap).

## Current wall

| Step | Stop | Detail |
|---|---|---|
| pool registered, no commit charge (P-0035) | device removed after the pool | a CBV of 128 bytes: the PC runtime requires a multiple of 256 (P-0036) |
| + CBV size rounded to 256 (P-0036) | `IMG+0x16f71fb`, `call [r10+0x40]` | NOT the allocator: the image calls `xg_xs.dll!XGCreateTextureComputer` at `IMG+0x16f7141` and ignores the HRESULT; our stub left the out-pointer untouched, so the image used a stale return address (P-0038) |
| + linear `XGCreateTextureComputer` (`RTC_TEX_COMPUTER=linear`, P-0038) | `IMG+0x28c95ce`, `int3` | the image's DStorage factory (`IDStorageFactoryX2`) answered `E_NOTIMPL` to `CreateQueue1`; the image asserts on a failed queue creation |
| + real queue and status-array objects (`RTC_CRED_FACTORY=object`, P-0039) | `IMG+0xf2cc4b`, `int3` | `XMemMapPhysicalPagesScatter` maps 6720 single pages into the 24 GiB `MAPPABLE` reservation and returns `FALSE`/487: the reservation is a plain `MEM_RESERVE`, so a section view cannot claim a 64 KiB page inside it |
| + late placeholder conversion (`RTC_MAP_PLACEHOLDER=late`, P-0040) | `IMG+0xabfe1b`, `int3` | the scatter map succeeds (`ret=1`), 3677 zlib reads are inflated (`failures=0`), then the image calls device slot `0x360` = `GetResourceAllocationInfo2` and asserts on our `E_NOTIMPL` |
| + `ResetX` translation (P-0042) | child-list slots `0x47` and `0x48` | P-0042 translated `ResetX` but used a wrong shift-1 model; P-0047 proves the console GCL base is not a uniform shift of PC. |
| + per-slot GCL map (P-0047) | gfx_x / D3D12Core AV at `d3d12_xs.dll+0x23742f` | GDKX `d3d12_xs.h` (docs/evidence/P-0046) refutes shift 0/-1: slots 0..27 are 1:1, the query methods are reordered (console 28..31 = PC 52..55), and console-only `…X` methods are appended. A per-slot name map (`LIST_PC_MAP`) + map-indexed forwarder replaces the shift; `ResetX` now calls PC `Reset` (slot 10, probe P-0044). MEASURED: `ResetX hr=0x0`, list slots forward; the run reaches root signatures #23-32, MSAA, font-atlas, then a C++ throw / AV inside D3D12Core reached via the gfx_x proxy from `IMG+0x247fe6d`. |
| + object-arg unwrap (P-0048) | list slots `0x47` and `0x48` | The map forwarded `SetDescriptorHeaps` (0x20) our heap WRAPPERS; D3D12Core read the wrapper's layout → C++ throw 0xE06D7363 → fatal AV. `list_set_descriptor_heaps`/`list_execute_bundle` unwrap object args (heapwrap magic + unwrap). MEASURED: fatal AV GONE, `SetDescriptorHeaps unwrapped=2 -> PC28`. |
| + Phase F (P-0049) | `0x47`/`0x48` `E_NOTIMPL` → image asserts (int3) | `0x47`/`0x48` = `Write32/64BitValueBottomOfPipeX` (console-only), both write value=0 to pool CPU VAs. The image ASSERTS on E_NOTIMPL → E_NOTIMPL is NOT safe. A `WriteBufferImmediate` translation needs a console-GPU-VA→PC-GPU-VA mapping; a blind write risks silent GPU corruption (§1/§6). Honest wall recorded. |
| + G2 probe (P-0050) | no pool GPU-VA | A placed BUFFER on the pool (file-mapping / cross-adapter, flags 0x421) heap is REFUSED (E_INVALIDARG) even with ALLOW_UNORDERED_ACCESS (docs/evidence/P-0050). So the pool page has no GPU-VA via a placed buffer → G3 blocked. |
| + G-alt (P-0051) | image asserts (int3) at `IMG+0x2482b37` before submit | Deferring the marker value + flushing after the queue fence does NOT satisfy the image: it asserts BEFORE ExecuteCommandLists. |
| + G-fix-1 + M2 (P-0052) | image asserts (int3) in tail-called `0xf77e4f` | d3d12_xs.h declares Write*BottomOfPipeX `void` (header refutes "HRESULT"); the wrapper now returns 0 in EAX (defensive). MEASURED: still asserts. Full disasm: after `call [rax+0x240]` the image does NOT test EAX — it tail-calls `0xf77e4f`. init=0=value=0, so not a value check. |
| + red herring (P-0053) | real wall is the recorder path (imprecise) | M2 showed `0x2482b37..52` is a straight-line unconditional `jmp 0xf77e4f` (no branch on the marker). P-0049 (E_NOTIMPL) and P-0052 (S_OK) both exit 0x80000003 -> the 0x47/0x48 markers do NOT cause the exit. The 0x47/0x48 translation line is closed as a red herring. |
| + real fault (P-0054) | 0xC0000005 at `IMG+0x2484133`, rbx=0x100000000 | The exit code 0x80000003 is the image crash-handler's code, NOT an int3. The image's own dump (dmp_exc.py): 0xC0000005 reading 0x100000000 at `IMG+0x2484133` (`mov rcx,[rbx]`, rbx=0x100000000). Preceded by `call 0xf77e60` (recorder). rbx (callee-saved) = 0x100000000 was set by earlier image code / an earlier translation that returned 0x100000000 where the image expects a CPU pointer. R-candidate-1 (descriptor clamp 0xF4240) does NOT match 0x100000000 -> deprioritized. Next: trace the producer of rbx=0x100000000. |
| + queue table + frame clock (P-0055) | 0xC0000005 after the first tick | The P-0054 producer is console queue slot `0x12`: it was forwarded to PC slot 18 `GetDesc`, which wrote `Flags|NodeMask<<32` = `0x100000000` into the caller's saved rbx. Mapped to PC slot 16 `GetTimestampFrequency` (same `(this,u64*)` shape); the gen8 queue table (markers 0x0e/0x0f, Signal/Wait 0x10/0x11, ClockCalibration 0x13, GetDesc 0x1c) is translated per d3d12_xs.h (docs/evidence/P-0055). The image now records command lists, reaches the M8 marker `E1K firsttick` (slot 80 frame clock), then faults `0xC0000005` in its recorder/fence path. The process does not live past the first tick -> E1k stays open. |
| + fence model (P-0056, corrected P-0057) | 0xC0000005 reading `0xc0007` in `d3d12_xs.dll` | The image creates real fences via device `CreateFence` (slot 36, flags=0x1) which we wrap and Signal through queue `0x10` (hr=0x0). After `E1K firsttick` it calls fence slot `0xc`. RE-READ of GDKX `d3d12_xs.h` (line 18196, `D3D12Fence1_Function_Table`): slot 0xb = `GetCreationFlags`, **slot 0xc = `GetGpuAddressX`** (returns the GPU VA of the fence's value word; the title spins on it — console unified memory). The earlier "slot 0xc is OOB" note was WRONG (read only the base table). The `0xc0007` is the UNWRITTEN out-param: our E_NOTIMPL (0x80004001) is dereferenced as the value address (MEASURED: image `call [rax+0x60]` then `mov rdx,[rdi]`, rdi=0x80004001; docs/evidence/P-0057/fault-disasm.txt). |
| + fence value mirror (P-0057) | NULL write in a `list slot=0x9` descriptor loop | Fix (clean-room, our objwrap idiom): `fence_get_gpu_address` (slot 0xc) returns a per-fence CPU value mirror (stored in `aux`); `fence_get_creation_flags` (0xb) forwards; `fence_signal` (0xa) and `queue_signal` (0x10) update the mirror. MEASURED: the fence `0xc` crash is GONE, the image reaches real texture streaming (3840x2160, 2560x1440 RT). A second fix (texture fallback commits GPU-rendered RT/UAV/DS textures, refuses only CPU-uploaded) cleared the RT-texture assert. The wall is now a `mov dword ptr [0],0` NULL write at `IMG+0x2215c35` on a descriptor-loop thread (0:028) — a different thread from the fence crash (0:042). E1k needs ALL threads past the first tick -> stays open. |
| + BOP flush fix, completion-driven fence mirror, heap QI (P-0058) | `ApuCreateHeap` returns `E_NOTIMPL`; image aborts at `IMG+0x43ad94e` | Qwen review P0-1/P0-2/P1-2 integrated: BOP flush now uses queue `GetDevice` (PC slot 7), `SetEventOnCompletion(value, event)` order, 32/64-bit widths and an honest timeout; `GetGpuAddressX` is now fed by a `GetCompletedValue` poller (500 us), not by the enqueue; heap QI returns the wrapper for IUnknown/ID3D12Object/DeviceChild/Pageable/DescriptorHeap and `E_NOINTERFACE` otherwise (real IIDs from the local d3d12.h). MEASURED: the `IMG+0x2215c35` NULL write did NOT recur; disasm shows it was a deliberate abort after a NULL callback pointer at `IMG+0x2db96348`. The same thread now stops 18 ms after `E1K firsttick` at the first `ApuCreateHeap(size=0x1c700000, arg2=0x226e00)` call: acphal answers the honest `E_NOTIMPL`, the image tests `eax` with `js` and hits `int3` (docs/evidence/P-0058). The APU heap contract was UNKNOWN then and is measured in P-0059, so no fake S_OK was returned. E1k stays open. |
| + audio contract (P-0059, evidence only) | same wall, no code change | Local GDKX `apu.h`/`acphal.h`/`mf_x/xapu.h` (MEASURED by extraction from the owner's archive): `ApuCreateHeap(UINT32 cached, UINT32 noncached) -> HRESULT`, one process heap, no out-param; APU_ADDRESS is 32-bit; `ApuAlloc` returns a VA and a physical token; `ApuHeapGetState` exists. The image's `(0x1c700000, 0x226e00)` matches exactly. Disasm of the success path: after the heap, the image calls `AcpHalAllocateShapeContexts` (import slot 0x6794170) and then `XApuConnect` (0x6794140), and aborts on either failure. `XApuConnect` must return `baseData`, an event and a hardware-server handle; commands are decoded by the APU hardware, so a PC translation is a silent-audio subsystem, not one ABI fix. docs/evidence/P-0059. |
| + RTC_APU audio memory/object bridge (P-0060) | `AcpHal::SubmitCommand` E_NOTIMPL; abort `IMG+0x43ad94e` | DIAG (`RTC_APU=1`, default OFF): real `VirtualAlloc` cached/noncached APU arenas with 32-bit offset tokens; `ApuAlloc` accepts a NULL physical-address out (the image passes one); `AcpHalAllocateShapeContexts` fills the packed 96-byte `SHAPE_CONTEXTS` from the non-cached arena; `AcpHalCreate` returns a real `IAcpHal` object (Connect/Disconnect/PopMessage/GetNumMessages/Release); `XApuConnect` returns real `baseData` sized from `baseDataLength`, an event and a handle. MEASURED: the image now passes the heap, 350 XMA contexts, its 0x222e00 non-cached `ApuAlloc`, `AcpHalCreate` and `Connect(4096,4096)`, then stops at the first ACP command (`SubmitCommand type=2`) because no decode server exists. `XApuConnect` was not reached on this path. E1k stays open. docs/evidence/P-0060. |
| + null-codec DIAG + 64K heap rounding (P-0061) | `chad_x XDspConnectWithMaximumStreamLimit` E_NOTIMPL; abort `IMG+0x43ad94e` | `RTC_APU=2` answers ACP `SubmitCommand` with S_OK and a bounded black box (no decode, no messages); PopMessage/GetNumMessages count calls and log a SPIN line at 1k/10k/100k/1M, so a wait is visible. MEASURED: no SPIN; the title does not wait for an ACP message in the window. It proceeds to `XApuConnect` (baseData 0x104000, options=1, no event) and then to `chad_x!XDspConnectWithMaximumStreamLimit`, where the honest E_NOTIMPL aborts the process. Heap sizes now round to 64 KiB (HYPOTHESIS, `apu.h` states no rule) and a loud `ApuAlloc OVERFLOW` line reports in_use=0x228580 > declared=0x226e00. E1k stays open. docs/evidence/P-0061. |
| + chad_x dry-DSP bridge (P-0062) | worker/job assert `IMG+0x1d52fa1` after `XDspConnect` S_OK | GDKX `mf_x/xdspaudio.h` measured (packed): `XDspConnectWithMaximumStreamLimit(base, len, ir_seconds, max_streams, max_channels, handle*)`, `XDspActivate(client, params, status**, stream*)`, `XDspSubmitCommand(stream, command, u32*)`; activation params 28 bytes, command 32 bytes, status 16. `RTC_APU=1|2` returns a real client/stream object and status block; `RTC_APU=2` SubmitCommand is a dry sink (zero output, sequences advanced, no reverb). MEASURED: the image's `XDspConnect(base=0x…, len=0x60000, ir=30, max=128, ch=1)` now returns S_OK, and the run stops later in an audio worker/job assert at `IMG+0x1d52fa1` before `XDspActivate` is called. larp is GPL and is not used as code; only GDKX + local disasm. E1k stays open. docs/evidence/P-0062. |

What the image does before the stop, all MEASURED: allocates 99776 pages, reserves 6.1 GiB
`MAPPABLE`, maps every page into it (`ret=1`), creates one CBV, creates root signature #19, builds a
256x128 8-bpp font atlas through `XGCreateTextureComputer` (`row=0x100`, `copied=0x8000`), creates
**17 `IDStorageQueueX1` objects and 17 `IDStorageStatusArrayX` objects** (`capacity=4159`,
`priority=2`, `options=1` = auto-submit disabled, name `"fiDeviceDirectStorage"`), then scatter-maps
6720 pages into the 24 GiB `MAPPABLE` reservation, enqueues **3677 zlib-compressed file reads**
(`dst_size=0x10000`, `src_size` ~0x45xx) and inflates all of them (`failures=0`), asks
`GetResourceAllocationInfo2` twice for 1x1 4x MSAA render-target/depth descriptions, creates both
dummy targets (committed fallback), then resets and records command lists (`ResetX` S_OK, P-0047/48),
reaches the first frame wait (`E1K firsttick`, slot 80, P-0055) and faults `0xC0000005` in its
recorder/fence path just after. `RTC_PHYS_MAP_RUNS=1` does not move the stop.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_SLOT85_LAYOUT=swizzle \
    RTC_SLOT85_MSAA=committed RTC_PHYS_MAP_ALIGN=reservation RTC_DEV_ALLOC2=1 \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568 RTC_DEV_CMDSIG_XLAT=1 RTC_DEV_PAGE_POOL=1 \
    RTC_DEV_SAMPLER_UNBOUNDED=1 RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    RTC_DIAG_ROOT_SIG=1 RTC_DEV_CBV_RAW=1 RTC_TEX_COMPUTER=linear RTC_MAP_PLACEHOLDER=late \
    [RTC_DEV_ALLOC2=model] [RTC_DEV_ALLOC2_TRACE=1] [RTC_PHYS_MAP_RUNS=1] [RTC_DIAG_ALLOC_TABLE=1] \
    [RTC_D3D12_DEBUG=1|2]

Dropping `RTC_GFX_DEVICE=real` or `RTC_GFX_VM=precedent` stops at `IMG+0x1e1cfe9` with `E_NOTIMPL` — a
false wall. Run with `.workbuddy-ai/tmp/run2.ps1`; logs: `%LOCALAPPDATA%/rtc/logs` (`substitute.log` is
the interesting one) and `%TEMP%/rtc-typed-<pid>.log`.

## Direct3D's rules for the pool backing (MEASURED 2026-12-04, `docs/evidence/P-0035/`)

- `OpenExistingHeapFromFileMapping` (device slot 49) takes a pagefile `SEC_COMMIT` section, 64..2048 MiB
  `hr=0x0`; it refuses `SEC_RESERVE` and refuses a file-backed section, both `0x80070057`.
- A section opened as a heap keeps its commit: 256 MiB did not return after heap + section + device
  release. HYPOTHESIS: held until reboot. Never open a pool as a heap before the image needs it.
- Therefore the pool's section is created on the first mapped page or heap (P-0035), not at registration.

## What is true locally (MEASURED)

- `target.exe` PE32+, base `0x140000000`, export `__XMemAllocationHooks__` at `0x6844380`, 587 imports from 68 DLLs.
- `check --exe`: 0 missing imports in 7 modules. Tests: `gfx_x` 91/91, `alloc_shim` 62/62,
  `gfx_extra` 30/30, `apu_x` 33/33, `audio_x` 28/28, `chad_x` 28/28, `cred_x` 28/28, `rtc` 6/6
  (`tools/verify.ps1` ALL PASS, 2026-12-06).
- All 49 dumped compute containers are `XboxBvhBuilder` DXIL (`dxcxbox 2504.2509.11601.10011`, `cs_6_5`);
  48 compile on the host, the 49th kills the NVIDIA compiler with `FAST_FAIL_INVALID_ARG` (P-0032). The
  `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` placeholder is the only way past it: DIAG, OFF, RT-only, gone before E5.
- Slot `0x1f0` is called `(this, desc, ext_count, ext, iid, out)`, `desc = { root, { code, size } }`,
  `ext_count=0`, `iid` = PC `ID3D12PipelineState`; it maps to `D3D12_COMPUTE_PIPELINE_STATE_DESC`.
- Slots `0x85`, `0x3f8`, `0xc8` are MEASURED in P-0022/P-0023/P-0024; their console descs are never
  forwarded unchanged.
- Tools: `python tools/dmp_exc.py <dmp>`, `python tools/pe_rva.py <image> <rva> [--len N] [--calls]`,
  `python tools/redact.py <in> <out>`.

## Quality compromises (owner: nothing may cost picture quality)

- `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` is the only shim that changes what the image computes: a PSO for a
  different program, so a dispatch of the BVH builder would write garbage. DIAG only, OFF, RT-only,
  gone before E5.
- `RTC_DEV_CBV_RAW` snapshots a console constant buffer into an upload buffer when the view is created.
  Correct only if the image writes that buffer before creating the view; a later update through the
  original VA is not seen. DIAG only, OFF by default, replaced before E5.
- `RTC_TEX_COMPUTER=linear` replaces the console texture computer's swizzle with a row-major copy
  (P-0038). Correct while every resource the image fills this way is linear on our side, which is the
  case today; a tiled/placed resource would make it visible as a distorted texture, not as a crash.
  OFF by default; honest `E_NOTIMPL` without it.
- `RTC_FRAMEPACE_X=1` serves slot 80 `WaitFrameEventX` with a LOCAL frame clock: token =
  `elapsed_us/period_us + 1` from QPC (interval from slot 78, default 60 Hz), and a non-zero
  timeout blocks the calling thread until the next token. The console token contract is NOT
  measured (HYPOTHESIS); this alters timing, not just ABI. It lets the image enter its loop for
  E1k; real Present pacing is E2. Verify against GDKX WaitFrameEventX before trusting the cadence.
- Everything else is an ABI translation or a diagnostic; the slot-80 frame clock above is the one
  timing emulation (heap ABI, committed resource, computed sizes, root-signature flags,
  command-signature types, pool bookkeeping, skips do not alter output).

## Next

1. The wall (P-0062): `XDspConnectWithMaximumStreamLimit` now answers S_OK with a real handle;
   the image then aborts at `IMG+0x1d52fa1` in a audio worker/job assert (`IMG+0x5b1b738` ->
   `IMG+0x1d52ec0`), before `XDspActivate`. Characterise that assert (register `rax=0x7694`,
   two 0x40-byte audio objects built at `IMG+0x5b1b6fe`) and decide whether it is a job-pool
   limit or an audio object contract. No DSP command has been submitted yet, so the dry sink is
   unexercised. E1k exit = the process living ≥2 s past `E1K firsttick` on ALL threads.
2. The 32x 0xE06D7363 D3D12Core throws are non-fatal but unexplained — likely root-signature
   nested-bits (RTC_ROOT_SIG_DUMP) or another caught exception; investigate separately (Phase H).
3. Then E2: present hook, `F` line, p50/p95/p99.

## Risks

- The DStorage queue does plain file/memory copies and zlib (RFC 1950) decompression. BCPack,
  swizzle and physical-page arrays are refused with an honest error in the status entry.
- The inflate is new code: verified against zlib-generated vectors and 3677 real requests with
  `failures=0`, but a corrupt stream returns `E_FAIL` and the image asserts — there is no fallback.
- The zlib path allocates a temporary buffer per request (capped at 64 MiB); a burst of large
  requests costs memory.
- G-alt BOP flush (`objwrap.rs`) now waits on a real fence after `ExecuteCommandLists` when
  deferred writes exist and drops the writes honestly on timeout. The run so far reaches the
  audio wall before any submit drains them, so the fixed path is unit/build verified but not
  run-exercised (P-0058). A submit-thread cost of up to 5 s remains when it does run; remove
  before E2/E3.
- The fence value mirror is now written by a 500 us `GetCompletedValue` poller thread, not by the
  queue enqueue (P-0058). That is the console bottom-of-pipe semantics, but it adds one polling
  thread and up to ~0.5 ms latency on a title spin; the real-fence reference is held until process
  exit (policy, like other wrappers). Remeasure any run that depends on fence timing.
- `heapwrap` QI now answers the wrapper for IUnknown/ID3D12Object/DeviceChild/Pageable/
  DescriptorHeap and `E_NOINTERFACE` for every other IID instead of forwarding to the real PC
  heap. An image that needs a PC-side interface on the heap now sees a failure where it used to
  get a raw pointer; no such failure appears in the P-0058 run, but its causal role in clearing
  the old NULL wall is not isolated (HYPOTHESIS).
- The audio heap contract (`ApuCreateHeap`) is UNKNOWN; the stub returns `E_NOTIMPL` and the image
  aborts. Answering S_OK without a real APU heap is forbidden (P-0007), so the wall is honest.
- `RTC_APU=1|2` is a DIAG silent-audio bridge, not audio support. `1` backs APU memory and the
  `IAcpHal`/`XDspClient` objects with real allocations; `2` adds the null-codec sink and the dry
  DSP sink. No audio is decoded, no reverb is computed, no ACP message is produced. Default OFF.
  `XDspActivate`/`XDspSubmitCommand` are built from the GDKX header (`mf_x/xdspaudio.h`), not from
  GPL code; larp/VIctory/XCL stay UNTRUSTED behavioural references only.
- Heap sizes round up to 64 KiB: the measured image asks for 0x226e00 non-cached but allocates
  0x228580 (350 XMA contexts + one ApuAlloc). `apu.h` states no granularity, so the rounding is a
  HYPOTHESIS; the `ApuAlloc OVERFLOW` trace line exposes the real difference on every run.
- The live write breakpoint on the NULL-callback global `IMG+0x2db96348` did not fire even with
  the breakpoint installed at child module load; it is not written before the `IMG+0x1d52fa1`
  audio-worker stop. Whether later audio init registers it is UNKNOWN
  (docs/evidence/P-0062/callback-writer.txt).
- The heap `GetDevice` (slot 7) still returns the raw PC device, not a device wrapper: an image
  that calls console device slots on it can still mismatch the vtable (P-0058, not fixed).
- The slot-80 frame clock blocks the image's frame thread (sleep-loop up to TimeOutInMs). Wrong
  cadence or token semantics can stall or mis-time the loop; the post-first-tick fault (P-0055)
  must be checked for dependence on it. `firsttick.log` showed token=1 on a 1000 ms wait — confirm
  the token actually advances.
- `RTC_MAP_PLACEHOLDER=late` frees and re-reserves the whole 24 GiB reservation at its first map.
  It refuses (`ERROR_BUSY`) if anything is already mapped inside or a recorded child region exists,
  but a thread that grabs the VA between free and re-reserve makes the map fail honestly.
- `RTC_MAP_PLACEHOLDER=1|head` stays an experiment: the image's init rejects a placeholder-backed
  reservation at `IMG+0x19f4f58`, even with a committed RW head page.
- `RTC_SLOT85_MSAA=committed` answers a texture the cross-adapter (tiled) heap refuses with a
  committed resource: the pool VA stays unused for it, so a title that later reads that VA on the CPU
  would see nothing. The resources measured on this path are 1x1 dummy render targets, not pool data;
  a real texture filled through the pool would make the unused VA observable.
- The gen8 queue table (`objwrap.rs`, P-0055) maps console slots 0x0e-0x13/0x1c to PC queue methods
  by shape (d3d12_xs.h + d3d12.h). Slot 0x12 is `GetTimestampFrequency`-shaped; forwarding it to PC
  slot 18 `GetDesc` was the P-0054 producer (it wrote `0x100000000` into rbx). The marker slots
  0x0e/0x0f answer S_OK (no PC call); a title that depends on their side effect would diverge.
- `RTC_SLOT85_LAYOUT=swizzle` declares `64KB_STANDARD_SWIZZLE` where the console description says
  UNKNOWN, only in a cross-adapter heap. On the 1x1 1-mip targets measured the layout is not
  observable; a larger texture filled through the pool would be.
- `RTC_DEV_ALLOC2=1` asks the real PC device for the allocation answer. That is the answer a placed
  resource on this host must satisfy, but it is adapter-specific: the console may answer differently,
  and the image's own heap arithmetic would then differ (it is the image's only source, so it stays
  self-consistent).
- The computed allocation model (`RTC_DEV_ALLOC2=model`) rounds MSAA sizes to 4 MiB (MEASURED on the
  PC runtime) but does not reproduce the PC runtime's texture padding for odd heights
  (`1920x1080` -> `0x870000`, the model -> `0x7F0000`). Do not use it to size a heap on this host.
- Two console asserts are skipped (`RTC_DESC_HEAP_SKIP_ASSERT`, `RTC_SPAN_SKIP_ASSERT`); each skip is
  logged, but a later fault that depends on either invariant surfaces far from the skip.
- `RTC_GFX_VM=precedent` writes third-party console GPU VA bounds (`0x80000000`..`0x27d8000000`).
  PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- The computed allocation sizes (P-0023) are a model; the image accepts them, which is not proof.
- The root-signature fix reads only the outer 0x40 bytes; nested structs may carry console bits — UNKNOWN.
- `heapwrap` slot 8 (`GetDesc`) still logs the raw arguments and writes nothing: the console order for
  this object is not measured. Forwarding with the PC order (an external review's suggestion) is the
  exact guess the module header warns about and could overwrite the wrapper.
- `RTC_TEX_COMPUTER=linear` leaks one small object per texture (shortcut in the source). Measured
  textures so far: one font atlas. Not a problem for a session; revisit if a long run grows.
- A run that opens a heap over a pool section costs the host that section's commit until reboot.
  Check free commit (`CommitLimit − CommittedBytes`) before a series of runs; below ~3 GiB the image
  dies at `IMG+0x1e1d4e0` on its own allocation, which is not a contract.

## Decisions

- ADR-0002: slot `0x85` `E_INVALIDARG` was arithmetic, not a translation bug.
- ADR-0004: the page pool lives in `alloc_shim`; `gfx_x` asks it through an exported symbol.
- ADR-0005: pages bind to the reservation offset (`RTC_PHYS_MAP_ALIGN=reservation`).
- ADR-0007: there is no GFX10→DXIL translation to do; one DXIL program the NVIDIA compiler refuses.
- P-0039: the storage queue is a Win32 `ReadFile` queue, not a wrapper over PC DirectStorage —
  `dstorage.dll` is absent on this host (MEASURED). `DSTORAGE_QUEUE_DESC1` is 0x20 bytes; the
  console request is 0x48 bytes (dstorage_xs.h, MEASURED layout).
- P-0040: zlib inflate lives in the proxy (`inflate.rs`, std-only) because the engine's requests are
  zlib and PC DirectStorage is absent. The 24 GiB `MAPPABLE` reservation is converted to a
  placeholder at its first map (`RTC_MAP_PLACEHOLDER=late`), not at reserve time: the image's init
  rejects placeholders.
- P-0041: the console device vtable is exactly the GDKX `d3d12_xs.h` function tables after the 7
  `IUnknown`/`ID3D12Object` entries. Console slot 108 = `GetResourceAllocationInfo2`; its PC
  counterpart is slot 68. `D3D12_RESOURCE_DESC1` and `D3D12_RESOURCE_ALLOCATION_INFO1` are identical
  on both sides, so the call is forwarded with unchanged arguments to PC slot 68, not to PC slot 108
  (that raw forward was the AV). The computed model stays as `RTC_DEV_ALLOC2=model`.
- P-0041: a cross-adapter heap is a tiled resource; this adapter has no tiled 4x MSAA for
  `R32G8X24_TYPELESS` (MEASURED: quality levels 0 with the tiled flag, 1 without). Multisampled
  placed resources that the heap refuses are created as committed resources (`RTC_SLOT85_MSAA`).
- MIT licence; the local repository is the source of truth and is published as-is. Real project,
  image and module names are tracked; only personal account paths and secrets stay out. The generated
  mirror and `tools/publish.py` are retired (owner decision, 2026-12-05).
- Rust first, offline, no foreign prebuilt binaries; reference projects are patterns, never copies.

## Targets for later phases (REPORTED, another machine)

Normalised frame metrics from a working third-party layer: submit-thread 63.7 → 26.2 ms, copies in card
memory 12.8 → 1.7 ms, result 14.7 → 22.2 fps. Our target: ≥ 22.2 fps in a comparable scene, then 1440p
DLSS Quality with RT off, then frame generation. STRETCH is a goal, never a measurement.
