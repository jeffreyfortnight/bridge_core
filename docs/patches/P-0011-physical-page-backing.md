# P-0011 — real backing for `XMemAllocatePhysicalPages`

Date: 2026-12-02
Status: applied, MEASURED (run pid 18168)

## Goal

The image asks for 11360 pages of 64 KiB (≈727 MB) in one call and asserts `result == 1`.
Refusing was honest but fatal — it does not branch on failure.

## What was measured first

`code_bytes` at `IMG+0x5eb27be`, decoded from the entry `IMG+0x5eb274e`:

```text
5eb27a7  call [IMG+0x6793a10]      ; XMemAllocatePhysicalPages
5eb27ac  cmp  eax, 1
5eb27af  jne  IMG+0x5eb27be        ; -> int3
5eb27b1  cmp  [rsp+0x28], rsi
5eb27b6  jne  IMG+0x5eb27be        ; -> int3
5eb27b8  add  rsp,0x30 ; pop rsi ; ret
5eb27be  cc
```

Both branches land on the same `int3`: `assert(result == 1 && count_unchanged)`.

## Change

New `proxy/crates/rtc-proxy/src/page_pool.rs`; `XMemAllocatePhysicalPages` uses it.

- one pagefile-backed **section** per allocation (`CreateFileMappingW` with
  `INVALID_HANDLE_VALUE`), `pages * 64 KiB`;
- page numbers count 4 KiB frames, so a 64 KiB page's number is a multiple of 16
  (PRECEDENT: the image keeps `number >> 4` in 21 bits);
- a table from page number to `(section, index)`, so a later `XMemMapPhysicalPages` can map
  the same page at a virtual address instead of copying;
- on failure the real Win32 error is logged and `0` is returned — no invented success.

`RTC_XMEM_PHYS=off` restores the old observe-only behaviour.

## Result (MEASURED)

```text
CALL typed XMemAllocatePhysicalPages a0=0x280 pages=11360 bytes=744488960
     first_page=0x10 | ret=1
```

The assert is gone; the image proceeded to create a graphics device.

## Not implemented

`XMemMapPhysicalPages` still answers failure. Mapping needs the target range to be free or a
placeholder; our `XMemVirtualAlloc` currently reserves plainly. That is the next step after
the device work, not a lie in the meantime.

## Rollback

`RTC_XMEM_PHYS=off`, or revert the `page_pool` branch in `typed_xmem_phys.rs`.
