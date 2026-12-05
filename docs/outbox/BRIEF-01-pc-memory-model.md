# External brief — PC memory model for a console page pool

You are helping with a **compatibility layer** that runs a console build of a game on Windows. The
console image is read-only; the layer translates its D3D12 calls to the PC runtime and fails honestly
when a contract is unknown. No piracy, no keys, no anti-cheat work — only API translation.

I have no ability to give you the binary, and I am not asking you to guess about it. What I need is
**D3D12 knowledge and design judgement**: the console contracts are documented (GDKX headers), the PC
rules are documented, but the *mapping between the two memory models* is the part I have to design.

## What already works (measured on this machine, not guessed)

- The layer intercepts the image's device, heap, resource, command-list and command-signature calls and
  translates console structures to PC ones. ~26 such walls are closed; the image now reaches the point
  where it sets up its streaming memory.
- The image calls `RegisterPagePoolX(address, 99776 pages, &handle)` — 6.1 GiB of 64 KiB pages.
  The console contract: "the address must be 64 KiB aligned and in graphics memory; the range must
  specify fully mapped memory". We answer `S_OK` and hand out a handle.
- Immediately after, the image reserves a 6.1 GiB `MAPPABLE` VA range and calls
  `XMemMapPhysicalPages(base, 99776, page_numbers)` — it maps **every** pool page into that range.
- Then it creates one constant-buffer view whose `BufferLocation` is a console VA (we bridge it by
  copying the bytes into an upload buffer), creates a root signature, and continues.

## What we do with the pool today, and why it is probably wrong

The console model is "one memory": the CPU writes at a VA, the GPU reads the same bytes; there is no
upload copy. On PC the only way to get that is a **section** whose pages appear at the title's VAs,
plus a D3D12 **heap that aliases that section** so a resource can be placed at an arbitrary offset.

Measured on this host (standalone probes, `ID3D12Device3`):

- `OpenExistingHeapFromFileMapping` accepts a **pagefile-backed `SEC_COMMIT`** section (64..2048 MiB
  tested `S_OK`); it refuses `SEC_RESERVE` and refuses a file-backed section, both `0x80070057`.
- A `SEC_COMMIT` section charges its whole size as commit at creation. 6.1 GiB does not fit when the
  host has ~5 GiB free, and the title asserts when the allocation fails.
- A section opened as a heap keeps its commit: 256 MiB did not come back after heap + section + device
  release. Hypothesis: held until reboot.
- `OpenExistingHeapFromAddress` takes the base of a whole `VirtualAlloc` allocation, every page
  committed, and pins it (256 MiB untouched: 70 ms, 256 MB working set).
- `OpenExistingHeapFromAddress1` (`ID3D12Device13`) takes "any committed part of an allocation", and a
  committed view of a section.
- Tile mappings into a heap opened from a file mapping are refused and **remove the device** (this is
  from a third-party layer's notes, not my measurement).

## Questions

**Q1 — the core one.** The title maps N pool pages at arbitrary VAs and later places resources at
offsets inside them. Which PC shape is least lossy, and what breaks in each?

  a) one big `SEC_COMMIT` section + `OpenExistingHeapFromFileMapping` (whole pool as one heap);
  b) a `SEC_RESERVE` section (lazy commit) + `OpenExistingHeapFromAddress1` over each committed view,
      one heap per view/run;
  c) plain `VirtualAlloc` memory + `OpenExistingHeapFromAddress`, giving up aliasing between views;
  d) something else I have not thought of.

For each: what is the real constraint on size, residency, aliasing and cost per heap open? Is there a
documented maximum heap size for the section-based path (I saw a 6.1 GiB section refused while 2 GiB
was accepted, with the section created successfully — the refusal may be size, not commit).

**Q2 — `OpenExistingHeapFromAddress1`.** Exact rules: alignment of the address and the length, whether
the pages must be committed at open time, what happens if the title later commits/decommits inside the
opened part, whether the heap may overlap another heap, and whether resources placed in it can be
tiled. Is there a limit on how many such heaps can be open at once?

**Q3 — tile mappings.** The console uses `CopyPageMappingsX(destination, rangeCount, ranges,
sourcePoolAddress, sourcePageCount, flags)` on a command queue: it edits GPU page tables on the GPU
timeline, with `INCREMENTING_PAGE_INDICES` / `CONSTANT_PAGE_INDEX` range types. The PC equivalent is a
reserved resource plus `UpdateTileMappings`/`CopyTileMappings`. Questions: is a 1:1 translation
possible when the console page is 64 KiB and the PC tile is 64 KiB; what must be true about the
resource (dimension, mip count, `D3D12_RESOURCE_FLAG_*`) for the tile count to match; what exactly
makes the PC runtime **remove the device** in this area; and how do people emulate "map pool pages into
a VA range" when the destination is a plain buffer rather than a texture?

**Q4 — console pipeline state.** The image calls device method `0x2b0` with a 0x2b0-byte serialized
stream (`{stream pointer, size}` plus an IID and an out pointer). GDKX documents
`CD3DX12XBOX_PIPELINE_STATE_STREAM`. Is this stream the same format as PC
`D3D12_PIPELINE_STATE_STREAM_DESC` plus Xbox-only subobjects? If so: which subobject types are
Xbox-only, what are their sizes, and which of them can be dropped when translating to a PC stream
without changing what the GPU computes? I need a table: subobject type -> size -> keep/drop/translate.

**Q5 — console sampler.** `CreateSamplerX(const D3D12XBOX_SAMPLER_DESC*, handle)` with fields
`Flags, FilterMag, FilterMin, FilterMip, FilterZ, FilterMode, AddressUVW, MinLOD, MaxLOD, MipLODBias,
MipLODBiasSecondary, MaxAnisotropy, AnisotropyBias, AnisotropyThreshold, ComparisonFunc, BorderColor[4],
PerformanceMip, PerformanceZ`. What is the faithful mapping to PC `D3D12_FILTER` /
`D3D12_SAMPLER_DESC`? In particular the console's separate Z filter and `FilterMode`, the secondary LOD
bias, and the anisotropy threshold — which of them have no PC equivalent, and what is the closest
behaviour that does not change the picture?

**Q6 — a diagnostic question.** In the image's own code, an allocation wrapper returns a pointer into
its `.text` section, and the next call dereferences it as a vtable (`call [ptr+0x40]`). The wrapper is
called with `(VA, low32(VA), 0x10000, 0x10000)` right after the pool is mapped. Ignoring the binary
(you cannot see it): in the Xbox D3D12 runtime, is there a documented object that the platform is
expected to fill in — a page-table or memory-manager structure with function pointers — that a
compatibility layer must provide? If such a structure exists, what is its shape?

**Q7 — review.** Given the sequence above, what would you do next, and what do you think we are
missing? If public documentation, talks or open-source layers solved any of this, name them.

## What I will do with the answer

I verify every claim locally before it becomes a default: a probe outside the image, a run with the
flag off, a log line. So please mark what you are sure of versus what you are inferring, and prefer
"this is the rule, here is the doc" over "try this".
