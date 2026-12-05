# HISTORY — one line per wall

The code history is `git log`; each line below names a commit subject prefix, so `git log --grep P-0021`
finds the change and its evidence. Newest first. Only walls that moved the image are listed;
diagnostics that found nothing are not.

| # | Wall (what stopped the image) | Cause and fix |
|---|---|---|
| P-0055 | `0xC0000005` at `IMG+0x2484133` (`mov rcx,[rbx]`, rbx=`0x100000000`) | The producer was console queue slot `0x12`: forwarded to PC slot 18 `GetDesc`, which wrote `Flags|NodeMask<<32` = `0x100000000` into the caller's saved rbx. Mapped the gen8 queue table per d3d12_xs.h (slot 0x12 -> PC 16 `GetTimestampFrequency`, Signal/Wait 0x10/0x11 -> PC 14/15 with fence unwrap, markers 0x0e/0x0f -> S_OK, ClockCalibration 0x13 -> PC 17, GetDesc 0x1c -> PC 18) and added the M8 frame clock (slot 80 `WaitFrameEventX` writes `E1K firsttick`). Run reaches `E1K firsttick`, then faults `0xC0000005` in the recorder/fence path: E1k stays open (survival is the gap). |
| P-0047 | command-list slots `0x47`/`0x48` `E_NOTIMPL` after `ResetX`; commands silently corrupted | The P-0042 shift-1 model was wrong: GDKX `d3d12_xs.h` shows the console GCL base is NOT a uniform shift of PC (slots 0..27 1:1, then BeginQuery/EndQuery/ResolveQueryData/SetPredication reordered to 28..31, console-only `…X` methods appended). Built a per-slot name map (`LIST_PC_MAP`, docs/evidence/P-0046) and a map-indexed forwarder; `ResetX` now targets PC `Reset` (slot 10, probe P-0044), not `Close` (9). `0x47`/`0x48` are console-only `Write32/64BitValueBottomOfPipeX` (not PC methods). Run measures `ResetX hr=0x0`; the wall moves forward to a gfx_x/D3D12Core AV (`d3d12_xs.dll+0x23742f` from `IMG+0x247fe6d`) after root signatures and font-atlas. |
| P-0042 | command-list slot `0x8b` (139) was answered `E_NOTIMPL` | GDKX `d3d12_xs.h` identifies it as `ID3D12GraphicsCommandList6::ResetX`. Translate to PC `Reset` (slot 9), unwrap allocator/PSO, and refuse non-zero console reset flags. The run measures `flags=0 -> S_OK`, then reaches command-list slots `0x47` and `0x48` (`E_NOTIMPL`); the next assertion is not yet captured. |
| P-0041 | `IMG+0xabfe1b`, `int3` on device slot `0x360` | The GDKX `d3d12_xs.h` function tables give the whole console vtable: slot 108 is `ID3D12Device8::GetResourceAllocationInfo2`, whose PC counterpart is slot **68**, not 108 (the raw forward called a different method, AV at 0x3). `D3D12_RESOURCE_DESC1`/`INFO1` are identical on both sides, so the call is forwarded unchanged to the real device's slot 68 (`RTC_DEV_ALLOC2=1`). The image then creates two 1x1 4x MSAA dummy targets; a cross-adapter heap is tiled and this adapter has no tiled 4x MSAA depth (`RTC_SLOT85_LAYOUT=swizzle`, `RTC_SLOT85_MSAA=committed`). Next wall: command-list slot `0x8b` (139), identified in P-0042 as `ResetX`. |
| P-0040 | `IMG+0xf2cc4b`, `int3` (scatter) and then `IMG+0xabfe1b` | The scatter map needs a placeholder, but the image's init rejects one. The 24 GiB `MAPPABLE` reservation is now converted at its first map (`RTC_MAP_PLACEHOLDER=late`), after init; `MapViewOfFile3` replaces split subranges. Then 3677 zlib reads: the queue now inflates RFC 1950 in-process (`inflate.rs`), `failures=0`. Next wall: device slot `0x360` `GetResourceAllocationInfo2`. |
| P-0039 | `IMG+0x28c95ce`, `int3` after `CreateQueue1` | The factory answered `E_NOTIMPL` to `CreateQueue1`, so the image had no queue. Real `IDStorageQueueX1`/`IDStorageStatusArrayX` objects now exist: the measured `DSTORAGE_QUEUE_DESC1` (0x20 bytes, options=1), `Submit` executes Win32 `ReadFile` in enqueue order, decompression/swizzle/physical pages are refused honestly. Also fixed the texture-computer copy: 32-bit stack arguments and a writable guard. Next wall: `XMemMapPhysicalPagesScatter` at `IMG+0xf2cc4b`. |
| P-0038 | `IMG+0x16f71fb`, `call [r10+0x40]` | Not the allocator: the image calls `xg_xs.dll!XGCreateTextureComputer` at `IMG+0x16f7141`, ignores the HRESULT, and dereferences the out-pointer. Our stub wrote nothing, so a stale return address was used as a vtable. An opt-in linear-copy object (`RTC_TEX_COMPUTER=linear`) passes it; the next wall is the DStorage `CreateQueue1` assert at `IMG+0x28c95ce`. |
| P-0036 | device removed (`0x887a0001`) right after the pool | the CBV was 128 bytes; the PC runtime requires a multiple of 256. Round the descriptor up and zero the padding. Also: a `BUFFER` desc needs `Layout = ROW_MAJOR`. |
| P-0035 | `XMemAllocatePhysicalPages(99776)` -> 0, assert `IMG+0x19f5291` | A `SEC_COMMIT` section charges 6.1 GiB at creation; the host does not have it. The pool now reserves page numbers and creates its section on first use. |
| P-0034 | device slot `0x250` -> `E_NOTIMPL` | `RegisterPagePoolX`/`UnregisterPagePoolX` translated (record + handle); console heap type 4 = `SAMPLER_UNBOUNDED` -> PC `SAMPLER`. Next wall: the device is removed right after the pool. |
| P-0033 | `CreateCommandSignature` with argument type 105 | `DISPATCH_L2` -> `DISPATCH` (12-byte payload unchanged); the BVH builder is passed with a placeholder PSO (DIAG, RT-only). |
| P-0032 | NVIDIA driver fail-fast on the 49th compute PSO | All 49 containers are DXIL; one program kills the compiler with `FAST_FAIL_INVALID_ARG`. Not a contract: no translation exists. |
| P-0031 | doubt about what the host compiles | `rtc-pso-probe` compiles a dumped container outside the image; the host really compiles the forwarded bytecode. |
| P-0030 | one BVH program faults the host | The boundary is exactly one program; 48 of 49 compile. |
| P-0029 | device slot `0x1f0` -> `E_NOTIMPL` | `CreateComputePipelineStateX` mapped to the PC `D3D12_COMPUTE_PIPELINE_STATE_DESC`. |
| P-0028 | `D3D12SerializeVersionedRootSignature` rejected | Console flag bits dropped from a copy of the blob; forward returns `S_OK`. |
| P-0027 | unhandled C++ throw from the serialiser path | The throw wraps an HRESULT; a raw forward is rejected, so the forward is opt-in. |
| P-0026 | `0xE06D7363` escaping through a Rust frame | The BVH builder throws on an `E_NOTIMPL` answer; the throw trace names the module. |
| P-0025 | assert on a 64 MiB span at `IMG+0x247af2d` | The check compares an inline `(offset, size, flags)` built from constants; skipping reproduces the passing path (`RTC_SPAN_SKIP_ASSERT`). |
| P-0024 | device slot `0x3f8` -> `E_NOTIMPL` | Console `CreateCommittedResource3` translated to the PC call. |
| P-0023 | `GetResourceAllocationInfo` mismatch | The console answer is computed from the description instead of asked from the PC runtime. |
| P-0022 | descriptor-heap console ABI | Console handle layout translated; the flag recipe is recorded. |
| P-0021 | slot `0x85` refused the buffer | The section follows the reservation offset (`RTC_PHYS_MAP_ALIGN`), and slot `0x85` creates the resource. |
| P-0020 | slot `0x85` `E_INVALIDARG` on a buffer | The refusal was the description, not the heap; the next wall was the heap offset. |
| P-0019 | slot `0x85` answered `E_NOTIMPL` | Honest translation of `CreatePlacedResourceX` through a section heap (cross-proxy symbol). |
| P-0014 | the image walked child-object vtables | Child objects are wrapped with SDK-header slot bounds (`objwrap`). |
| P-0013 | the device could not talk to the image | The `rcx`/`rdx` swap for struct-returning slots, integrated from RA-0007. |
| P-0012 | no real device behind the Xbox interface | A real `ID3D12Device` from the host GPU, behind the wrapper (diagnostic first). |
| P-0011 | `XMemAllocatePhysicalPages` had no backing | Real pagefile-backed sections with 16-frame page numbers. |
| P-0010 | `OpenFile` had no real file object | A real file object behind the factory. |
| P-0009 | the image could not find its archives | Console drive view (`G:`/`T:`) mapped inside the image process; file-access trace. |
| P-0008 | `DStorageGetFactory` returned `S_OK` with nothing written | An opt-in real factory object; a fake `S_OK` is never acceptable. |
| P-0007 | `DStorageGetFactory` answered `S_OK` | It now returns an honest failure HRESULT. |
