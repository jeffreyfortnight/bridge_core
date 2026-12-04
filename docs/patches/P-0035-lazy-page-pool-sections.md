# P-0035 — the page pool stops charging 6.1 GiB before it is used

Date: 2026-12-04. Status: page pool changed; no new flag (behaviour is the pool's only shape).
E1k is **not** closed. Evidence: `docs/evidence/P-0035/`.

## Intent

P-0034 left the image asserting right after `RegisterPagePoolX` with `0x887A0005`. The run at 05:44
showed that assert was the *second* wall: `XMemAllocatePhysicalPages(99776)` had already failed with
`ERROR_COMMITMENT_LIMIT`, and the image does not branch on that failure. Remove the host-commit
dependency first, because it hides everything behind it.

## What changed

- `page_pool::allocate` no longer creates a section. It reserves page numbers only; the section is
  created on the first `bind` (a page is mapped) or `lookup` (a heap is opened over it), and the
  creation is logged with the free commit before and after.
- The section stays `PAGE_READWRITE` (`SEC_COMMIT`): Direct3D refuses `SEC_RESERVE` and refuses
  file-backed sections, both with `0x80070057` (MEASURED, probe in the evidence file). Lazy commit
  inside one section is therefore impossible; lazy *section creation* is the only honest way.
- `Pool` keeps `allocations` (page counts) and `sections` (`Option<Section>`) in parallel, and the
  page table maps a page number to its allocation instead of to a section index.
- `phys_map` drops the `VirtualAlloc(MEM_COMMIT)` step that the `SEC_RESERVE` experiment needed.

## MEASURED (see `docs/evidence/P-0035/`)

- `CreateFileMappingW(6.1 GiB, SEC_COMMIT)` -> `err=1455` with 5.5 GiB free commit; the image then
  asserts at `IMG+0x19f5291` (`XMemAllocatePhysicalPages` returned 0).
- `OpenExistingHeapFromFileMapping` takes a pagefile `SEC_COMMIT` section from 64 MiB to 2048 MiB
  (`hr=0x0`) and refuses `SEC_RESERVE` and file-backed sections (`0x80070057`).
- A section opened as a heap keeps its commit: 256 MiB measured, −279 MiB still missing after the
  heap, the section and the device were released.
- Unit tests: `alloc_shim` 57/57 (new: sections are created lazily and are per allocation),
  `gfx_x` 82/82; both workspaces build `--locked`.

## What this means

- Registering the 6.1 GiB pool now costs nothing on the host; the pool only becomes real memory when
  the image maps a page or opens a heap over it, and a failure there is logged with the free commit
  that caused it instead of arriving as an unexplained device removal.
- The 1755-list pool, the command signatures and the first placed resources no longer compete with a
  6.1 GiB charge that is never used during init.
- Still open: whether the image places anything in the 6.1 GiB pool before the first tick. If it
  does, the host cannot back it (UNKNOWN until measured on a host with free commit).

## Next

Re-run on a host with commit available (the probe sweep above consumed 5.5 GiB until reboot), then
name the call that removes the device after the pool — the P-0034 wall — with the root-signature and
CBV diagnostics that are already in place.

## Rollback

Revert the single commit; the pool returns to one section per allocation, created at registration.
