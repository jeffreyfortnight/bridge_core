# P-0021 — VA-aligned page binding, A/B evidence

Runs on 2026-12-03, offline build, `x86_64-pc-windows-msvc`. PIDs 15184 (flag on) and 24168
(control). Both runs used the same base flags; only `RTC_PHYS_MAP_ALIGN` differs.

Command (neutral form; the real config path is local and git-ignored):

    RTC_GFX_VM=precedent RTC_CRED_FACTORY=object RTC_GFX_DEVICE=real \
    RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section \
    RTC_SLOT85_DIAG=1 RTC_PHYS_MAP_ALIGN=reservation \
    rtc-launcher.exe <layer.toml>

## Files

| File | Run | What it proves |
|---|---|---|
| `game-slot85-aligned.txt` | 15184 | typed proxy trace: five mapped runs, slot 0x85, resource created, AV |
| `launcher-aligned.txt` | 15184 | layer trace: `IDENT`, `PATCH`, file view, C++ throw and AV |
| `game-slot85-control.txt` | 24168 | typed proxy trace: same runs in allocation order, NO_FIT, old stop |
| `launcher-control.txt` | 24168 | layer trace of the control run |

## Facts (MEASURED)

Aligned run:

- allocation `2960` pages / `193986560` bytes; one 185.0 MiB section;
- `OpenExistingHeapFromFileMapping … off=0xb00000 hr=0x0`; heap desc `size=0xb900000 flags=0x421`;
- `desc flags 0x20004 -> 0x14` (the P-0020 translation);
- `REAL CreatePlacedResource hr=0x0 res=… off=0xb00000` — 174.0 MiB at 11.0 MiB in 185.0 MiB;
- next: first-chance C++ `0xE06D7363` from `IMG+0x1cf32fd` (`CreateDescriptorHeap`), then
  `0xc0000005` at `D3D12Core+0x5c0c7`, return address `IMG+0x1cf335b`, `rcx=0x128aa25b280`,
  `rdx=0x7ff8d032cb50`, write target `0x7ff8d032cb50`.

Control run:

- `OpenExistingHeapFromFileMapping … off=0x9e00000`;
- `CreatePlacedResource hr=0x80070057` (NO_FIT);
- stop `IMG+0x19f4f58`, `rax=0`, the unchanged default wall.

## Redaction

All four files were produced by `tools/redact.py` from the raw logs. The tool substitutes the
payload root, executable name and stem, image hash, real module names and the Windows user name,
and refuses to write an artifact where a declared string survives. `G:\…`, `T:\…` and `IMG+0x…`
are target-internal evidence and are kept deliberately (same decision as P-0019).

Raw logs are not committed. Addresses and handles in the traces are per-process and carry no
personal identifier.
