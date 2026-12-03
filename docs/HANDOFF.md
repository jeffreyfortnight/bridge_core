# HANDOFF — bridge_core

Updated: 2026-12-03 13:55. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 036 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. ADR-0005 ACCEPTED: section pages follow the reservation, opt-in via `RTC_PHYS_MAP_ALIGN`; the flag
   stays OFF until E1k closes. The owner delegated engineering decisions on 2026-12-03.
2. Descriptor-heap console ABI is translated behind `RTC_DESC_HEAP_ABI` (slot 14 wrapper, handle
   getters return in RAX). Default path unchanged (P-0022).
3. The 2 MiB span assert is skipped behind `RTC_SPAN_SKIP_ASSERT` (P-0025): the span is two inline
   constants (64/82 MiB), the addend is 0, the `int3` gates nothing, and the skip lands on exactly
   the instruction the passing branch would execute.
## Open questions

- Exception's C++ type: UNKNOWN. `ThrowInfo.pCatchableTypeArray` decodes (`+0xd2528`, `n=1`), but the
  `TypeDescriptor` at `pType+0x10` is not a `.?A` string in this build, so only the neighbour cluster
  is visible. Module and payload (`0x80004001`) are MEASURED.
- `D3D12SerializeVersionedRootSignature` is a declared opt-in forward
  (`RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1`, default OFF). MEASURED (P-0027): the
  forward reaches `d3d12.dll` but the PC runtime answers `E_INVALIDARG`, and the throw remains (now
  carrying `0x80070057`). A raw forward is not the fix; the next step is to translate the console
  desc, as P-0023 does for slot 0xc8.
- Does anything downstream assume the console descriptor layout (base equality) rather than plain
  pointer arithmetic? The skip would hide it until it faults.

## Do not forget

- Observe-only: no game settings (resolution, FPS cap, DLSS, FG, RT, quality), payload root
  read-only, no copies.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF, listed in the README table.
- Reach this path only with the full stack in STATE "Reproduction"; a missing `RTC_GFX_DEVICE=real`
  looks like a brand-new wall at `IMG+0x1e1cfe9`.
- `python tools/dmp_exc.py` / `python tools/pe_rva.py` before guessing: WER misses runs, the crash
  log has no fault address, hand-decoding by eye already misled us once.
- Device slot 0xc8 must stay *computed* (`RTC_SLOT25_ARGS`), never forwarded: both orders fault
  inside `D3D12Core`.
