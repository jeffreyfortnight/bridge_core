# P-0022 evidence — descriptor-heap console ABI

All runs 2026-12-03, same image, same config (`tick_ms=20`, neutral log dir). Each run is one
process; the launcher prints `target pid`, the layer writes `rtc-<pid>.log`, the proxy writes
`rtc-typed-<pid>.log`, and the image writes its own `*.dmp` + crash state log.

## Launch recipe (reproduce from here)

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    [RTC_DESC_HEAP_ABI=1] [RTC_DESC_HEAP_SKIP_ASSERT=1] \
    rtc-launcher.exe <copy of layer.toml>

Without `RTC_GFX_DEVICE=real` the device create returns `E_NOTIMPL` and the image stops at
`IMG+0x1e1cfe9`; without `RTC_GFX_VM=precedent` it stops at `IMG+0x1e1cfe9` as well (measured on
this build). Both are necessary to reach the descriptor-heap path.

## Stops (MEASURED, `python tools/dmp_exc.py <dmp>`)

| Run flags | Stop | Detail |
|---|---|---|
| heap ABI off (default) | `D3D12Core+0x5c0c7` | AV write to `0x7ff8d032cb50`, `rdx=0` |
| heap ABI on | `IMG+0x1cf336c` | int3, `rax=r14=0x2a3e1e30000`, `rbx=0x2a3cac30000`, `cmp r14,rbx` |
| heap ABI on + `RTC_DESC_HEAP_SKIP_ASSERT=1` | `D3D12Core+0x87fa2` | AV read `0x136633062`, `rax=0` |

## Code at `IMG+0x1cf336c` (read-only static read, 24 bytes before the int3)

    48 8b 01        mov  rax,[rcx]
    ff 50 48        call qword ptr [rax+0x48]     ; heap handle getter, console ABI
    49 89 c6        mov  r14,rax                  ; handle comes back in RAX
    48 89 46 20     mov  [rsi+0x20],rax
    48 85 db        test rbx,rbx                 ; rbx = base the image reserved
    74 06           je   +6
    49 39 de        cmp  r14,rbx                  ; handle base must equal it
    74 01           je   +1
    cc              int3                          ; <-- 0x1cf336c
    4c 01 f7        add  rdi,r14                  ; handle + size: plain pointer arithmetic
    48 89 7e 28     mov  [rsi+0x28],rdi

## What the numbers say

- The PC runtime returns `D3D12_CPU_DESCRIPTOR_HANDLE` through a hidden pointer in RDX; the image
  passes RDX=0 and reads RAX. That is the write-to-null AV at `D3D12Core+0x5c0c7`.
- With the wrapper the handle arrives in RAX and the image only (a) asserts it equals the base it
  reserved, (b) adds a size to it, (c) stores it. It never subtracts the reserved base, so a PC
  pointer survives the arithmetic. The assert is a console-only invariant, not a data dependency.
- `RTC_DESC_HEAP_SKIP_ASSERT` skips only that one instruction (`0xcc` at `0x1cf336c`, matched by
  the 10 bytes before it), logged on every hit. Default OFF.

## Limits of this evidence

- The next stop (`D3D12Core+0x87fa2`, reading `0x136633062`) is UNKNOWN: not yet decoded.
- Nothing here shows a frame, a present or a tick. `Game State: System Init`, `Frame: 0` in the
  image's own crash log.

## Stack at the last stop (MEASURED with `tools/dmp_exc.py`, same dump)

    D3D12Core.dll+0x41340        <- innermost return address on the stack
    d3d12_xs.dll+0x21568         <- proxy forwarding frame
    d3d12_xs.dll+0x33e8e
    D3D12Core.dll+0x412c0
    d3d12_xs.dll+0x6b870
    game_scarlett_master.exe+0x6a0ca

The fault is inside `D3D12Core`, below a proxy forwarder, not in our wrapper code. Which device call
is on that path is not established yet: the proxy offsets above are not mapped back to slot names.
