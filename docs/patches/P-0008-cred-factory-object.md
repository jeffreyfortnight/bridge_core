# P-0008 — opt-in storage factory object for `cred_x!DStorageGetFactory`

Date: 2026-12-02
Status: applied, MEASURED by one run (pid 7244)

## Goal

The image requires a non-null factory and ignores the HRESULT (P-0007). Return an object,
but only when explicitly asked for, and make it honest about what it cannot do.

## Evidence

- MEASURED: `iid = IMG+0x62fc7d8` reads `{62959D11-D45F-4884-A0A3-F7862EA243AE}` =
  `IDStorageFactoryX2`. (An earlier note in P-0007 said the first argument was a `.text`
  code pointer — that was an arithmetic slip; corrected here.)
- MEASURED, run pid 7244 with `RTC_CRED_FACTORY=object`:
  - `CRED DStorageGetFactory iid={62959D11-…} out=0x7ff649625e78 before=0x0 after=0x7ff949c896f8 hr=0x00000000`
  - the image immediately called `0x40 SetStagingBufferSize size=33554432` — the slot guess
    for that offset is correct;
  - the assert at `IMG+0x1d8e505` is gone. New stop: `IMG+0x2237178`.

## Change

New `proxy/crates/rtc-proxy/src/typed_cred.rs`, compiled only for `rtc_module = "cred_x"`.

- `RTC_CRED_FACTORY=off` (default): `E_NOTIMPL`, out-pointer untouched — identical to P-0007.
- `RTC_CRED_FACTORY=object`: `S_OK` + a static 16-slot object.
  - `QueryInterface` answers `IDStorageFactoryX2/X/X1` and `IUnknown`, else `E_NOINTERFACE`.
  - `0x18 CreateQueue`, `0x20 OpenFile`, `0x28 CreateStatusArray`, `0x50 CreateQueue1`
    return `E_NOTIMPL` — no fake queue, file or status array is produced.
  - `0x30 SetCpuAffinity`, `0x38 SetDebugFlags`, `0x40 SetStagingBufferSize`, `0x48 GetStats`
    are honest no-ops: the hint is logged and not applied, stats are zeroed (this object
    does no I/O, so zero counters are true).
  - every call logs its offset, arguments and result.

Slot order is REPORTED from a working third-party layer (PRECEDENT), not from this image's
headers. The `0x40` hit confirms at least that part; a wrong offset would show up as an
unmapped slot in the trace rather than as silent misbehaviour.

## Rollback

`RTC_CRED_FACTORY=off` at runtime, or remove `typed=rtc_typed_dstorage_get_factory` from
`proxy/exports/cred_x.txt` and rebuild.

## What it does not do

It is not a storage factory. Any code that actually reads a file through it will get
`E_NOTIMPL`. It exists to answer "what does the image ask of this interface, in what order".

## New stop after the change

`IMG+0x2237178`, `regs rax=0 rcx=0 rdx=0x66`. Decoded from `code_bytes`:
`mov ecx,[rsi+0xc]; call IMG+0x6170; test al,al; jne +1; int3` where `IMG+0x6170` is
`test ecx,ecx; setne al; ret` — i.e. `if (obj->field_0xc == 0) __debugbreak()`.

The reference project documents this exact address (`+0x2237178`) as the package-mount step:
"the game opens `<archive>.rpf` and one step failed"; the register signature `rax=rbx=rcx=0,
rdx=0x66` is what a missing/unreadable `<archive>.rpf` gives. Our registers match exactly.

`<archive>.rpf` is present in the payload (8880 bytes, valid `RPF9` header), and the launcher
already sets the child's working directory to the payload folder. Whether the image opens it
through a `G:` path is UNKNOWN — the reference maps `G:` to the executable's folder, and this
host has no `G:`.
