# P-0024 evidence — the committed resource is created, the next assert is a span check

Run 2026-12-03, the recipe from `docs/evidence/P-0022/README.md` plus `RTC_SLOT25_ARGS=1
RTC_DEV_COMMITTED3=1`.

## Before (slot 0x3f8 answered E_NOTIMPL)

    DEV slot=0x7f off=0x3f8 … -> E_NOTIMPL (honest failure)
    stop IMG+0xcc2834, rax=0 — the image's `if (rax == 0) __debugbreak()`

The caller chain from the VEH backtrace: `IMG+0xcc2834 <- IMG+0x247aeb6 <- IMG+0x2479430 <-
IMG+0x19f4f54` — i.e. inside the device-init routine behind the guarded boolean.

## The call as measured

    DEV slot=0x3f8 layout=3 -> state=0x8 flags=0x8 hr=0x80070057 out=0x0
        heap=[1, 0, 0, 1, 1] desc14=[0x3,0,0,0,0xf00,0,0x870,0x10001,0x1c,1,0,0,0x300005,0]

Heap `Type=1` (DEFAULT), pool `UNKNOWN`, nodes 1/1; a 3840x2160 `format=28` texture, flags
`0x300005`. The PC runtime refused it.

## After the translation

    DEV slot=0x3f8 heap flag 0x8 (console allow-display) dropped: 0x8 -> 0x0
    DEV slot=0x3f8 layout=3 -> state=0x8 flags=0x0 hr=0x0 out=0x2a7f3726aa0

## New stop

`IMG+0x247af2d`:

    48 8b 44 24 78        mov rax,[rsp+0x78]
    48 2b 44 24 70        sub rax,[rsp+0x70]
    48 03 05 cb c0 16 05  add rax,[rip+0x516c0cb]
    48 3d ff ff 1f 00     cmp rax,0x1FFFFF
    76 01                 jbe +1
    cc                    int3            <-- rax = 0x4000000 (64 MiB)

A span of 64 MiB where the image allows 2 MiB. Which span is UNKNOWN: it is not the slot-25 answer
(that log holds one entry, `size=0x1fb0000`).
