# P-0039 — the DStorage queue object, measured contracts

All facts below are MEASURED on 2026-12-05 against
`C:/unreal_project/jeff_alpha_project/game_scarlett_master.exe` (read-only) and the GDKX
header `Microsoft GDK/261000/xbox/include/gen9/dstorage_xs.h` (read from the archive, not extracted
into the tree).

## `DSTORAGE_QUEUE_DESC1` at `CreateQueue1` (`IMG+0x28c95c7`, `call [rax+0x50]`)

The caller builds the desc on its stack (`lea rdx, [rsp+0x30]`) and writes:

| store | offset | field |
|---|---|---|
| `mov qword ptr [rdx], rax` (rax = 0/1) | 0x00 | `SourceType` (UINT64) |
| `mov qword ptr [rdx+8], 0` | 0x08 | zeroes Capacity/Priority/padding |
| `mov word ptr [rdx+8], di` | 0x08 | `Capacity` (UINT16) |
| `mov byte ptr [rdx+0xa], cl` | 0x0A | `Priority` (INT8) |
| `mov qword ptr [rdx+0x10], r14` | 0x10 | `Name` |
| `mov qword ptr [rdx+0x18], 1` | 0x18 | `Options` = `AutoSubmitDisabled` |

=> the desc is **0x20 bytes** and the call is the `DSTORAGE_QUEUE_DESC1` revision. The image's
runtime values: `capacity=4159 (0x103F)`, `priority=2 (REALTIME)`, `options=1`,
`name="fiDeviceDirectStorage"`, `iid={3C02CB0C-C050-4195-99A1-A1CE94BA33C5}` =
`IDStorageQueueX1`.

`CreateStatusArray` is called immediately before each queue: `capacity=1`,
`iid={CD66D752-2786-44F7-9070-E2A6FDAD3F1B}` = `IDStorageStatusArrayX`.

## `XGCreateTextureComputer` copy slot — argument widths

At `IMG+0x16f71fb` the caller does:

    mov rcx, [rsp+0x38]      ; this
    add rax, [rsp+0x48]      ; 5th arg (src)
    mov rdx, [rsp+0x40]      ; 2nd arg (dst)
    xor r8d, r8d             ; 3rd arg (x = 0)
    mov r9d, r15d            ; 4th arg (y)
    mov [rsp+0x30], r12d     ; 7th arg (DWORD store)
    mov [rsp+0x28], ebx      ; 6th arg (DWORD store)
    mov [rsp+0x20], rax      ; 5th arg (QWORD store)
    call [r10+0x40]

The two stack arguments are written as DWORDs, so their upper halves are stale stack bytes.
Reading them as `u64` produced `row=0x7ff600000100`; with `u32` the measured call is
`row=0x100`, `total=0x8000`, `copied=0x8000` for the 256x128 font atlas.

## Host probe: PC DirectStorage

`C:\Windows\System32\dstorage.dll` is **absent** on this host (Windows 10.0.26300), and no
`*DirectStorage*` package is installed. Wrapping the PC `IDStorageFactory` is therefore not an
option here; the queue is implemented over Win32 `ReadFile`.

## Placeholder experiment (`RTC_MAP_PLACEHOLDER=1`, opt-in, default OFF)

- `VirtualAlloc2(MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, PAGE_READWRITE)` -> `NULL`, `gle=87`.
  `PAGE_NOACCESS` is accepted (measured in the probe test).
- `VirtualProtect` on a placeholder reservation -> fails, `gle=487`.
- With the MAPPABLE 24 GiB reservation created as a placeholder, the image's init
  (`IMG+0x2478440`, called from `IMG+0x19f4f4f`) returns FALSE and the image asserts at
  `IMG+0x19f4f58`, before the 6.1 GiB map. Without placeholders the same init passes and the run
  reaches the scatter call. The only measured difference is the reservation's kind/protection.
