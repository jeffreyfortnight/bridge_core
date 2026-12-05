# P-0040 — review fixes, the placeholder conversion, and zlib

All MEASURED on 2026-12-05 against `game_scarlett_master.exe` (read-only) and the Windows SDK
header `10.0.22621.0/um/d3d12.h`.

## Fence signal slot (external review C2)

`d3d12.h` inheritance: `ID3D12Fence : ID3D12Pageable : ID3D12DeviceChild : ID3D12Object : IUnknown`.
`ID3D12Object` declares `GetPrivateData`/`SetPrivateData`/`SetPrivateDataInterface`/`SetName`
(3..6), `ID3D12DeviceChild` `GetDevice` (7), `ID3D12Fence` `GetCompletedValue` (8),
`SetEventOnCompletion` (9), **`Signal` (10)**. The queue used slot 8, which is
`GetCompletedValue`; it now uses 10. Unit test: a mock vtable where slot 8 counts calls and slot 10
stores the value — the test asserts slot 10 got the value and slot 8 was never called.

## Placeholder split (external review M1)

Probe (`phys_map::tests::placeholder_mapping_requires_the_split`): a 2-page placeholder, a 1-page
section.

    without split: MapViewOfFile3(MEM_REPLACE_PLACEHOLDER) -> NULL, gle=487
    with    split: VirtualFree(base, PAGE, MEM_RELEASE|MEM_PRESERVE_PLACEHOLDER) -> 1
                   MapViewOfFile3(MEM_REPLACE_PLACEHOLDER) -> view, gle=0

So a placeholder must be split to exactly the view size first; the mapping path now splits.

## Q1 probe: what the image's init accepts

`RTC_PROBE_PROT` overrides the protection of a plain reserve-only allocation (DIAG):

| reservation | init | stop |
|---|---|---|
| plain `MEM_RESERVE` + `PAGE_READWRITE` | passes | scatter 487 |
| plain `MEM_RESERVE` + `PAGE_READONLY` | **passes** | scatter 487 |
| placeholder (`PAGE_NOACCESS`) | **fails** | `IMG+0x19f4f58` |
| placeholder + committed RW head page | **fails** | `IMG+0x19f4f58` |

So the init does not require a write bit, and it is not a probe of the base page's protection.
`VirtualAlloc2(MEM_RESERVE_PLACEHOLDER, PAGE_READWRITE)` is refused with 87; `VirtualProtect` on a
placeholder is refused with 487.

## Path (B): convert at the first map

`RTC_MAP_PLACEHOLDER=late` keeps the reservation plain at `XMemVirtualAlloc` and converts the
enclosing recorded region to a placeholder on the first `map_contiguous` into it:

    PHYS convert base=0x... size=0x600000000 -> placeholder
    XMemMapPhysicalPagesScatter ... ret=1 gle=0 mapped=6720

The conversion refuses with `ERROR_BUSY` if a mapping or a recorded child region already lies inside
the region, and with `ERROR_INVALID_ADDRESS` if the re-reserve lands elsewhere.

## zlib

The image's requests: `options=0x1` (ZlibDecompress), `dst_size=0x10000`, `src_size` ~0x45xx,
file-sourced. `inflate.rs` decodes RFC 1950/1951 (stored, fixed, dynamic blocks, Adler-32). Tests:
four zlib-generated vectors (stored/fixed/dynamic/binary), corrupt checksum, truncated stream.
The run inflates **3677** requests with `failures=0`.

## New wall

`DEV slot=0x6c off=0x360 ... -> E_NOTIMPL`, then `int3` at `IMG+0xabfe1b` with `rax=0x80004001`.
Console slot `0x360` = `GetResourceAllocationInfo2` (REPORTED: Darner's console device map; the
image's arguments match: `visibleMask=1`, `numDescs=1`, DESC1 array at `[rsp+0x20]`, out array at
`[rsp+0x28]`). A blind forward to the real device's slot 108 crashed (AV at `0x3`), so it needs the
console DESC1 translation, like slot `0xc8`.
