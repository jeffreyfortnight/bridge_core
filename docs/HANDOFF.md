# HANDOFF — bridge_core

Updated: 2026-12-03 11:52. Budget: 40 lines. Pointer only; facts live in STATE.

## Read in this order

1. `AGENTS.md` — operating contract, truth labels, permission gates.
2. `docs/STATE.md` — phase, wall, reproduction stack, next action, risks.
3. `docs/JOURNAL.md` — append-only history (entry 029 is this session).
4. `private/target-map.json` — LOCAL ONLY, git-ignored, never pasted anywhere.

## Last three decisions

1. ADR-0005 ACCEPTED: section pages follow the reservation, opt-in via `RTC_PHYS_MAP_ALIGN`; the flag
   stays OFF until E1k closes. The owner delegated engineering decisions on 2026-12-03.
2. Descriptor-heap console ABI is translated behind `RTC_DESC_HEAP_ABI` (slot 14 wrapper, handle
   getters return in RAX). Default path unchanged (P-0022).
3. One console-only assert is skipped behind `RTC_DESC_HEAP_SKIP_ASSERT` (`IMG+0x1cf336c`), because
   measured code shows the image only adds a size to the handle and stores it.

## Open questions

- `IMG+0x247af2d` is the current stop: `sub rax,end-start; add bias; cmp rax,0x1FFFFF; jbe; int3`
  with `rax=0x4000000`. Some span is 64 MiB where the image allows 2 MiB — name it before patching.
- Does anything downstream assume the console descriptor layout (base equality) rather than plain
  pointer arithmetic? The skip would hide it until it faults.

## Do not forget

- No game settings are applied: no resolution, FPS cap, DLSS, FG, RT or quality changes.
- Still observe-only. Payload root read-only, no copies.
- Never paste `private/target-map.json`, `rtc/config/layer.toml`, `proxy/modules.toml`.
- All new controls are environment flags, default OFF, listed in the README table.
- Reach the descriptor-heap path only with the full stack in STATE "Reproduction"; a missing
  `RTC_GFX_DEVICE=real` looks like a brand-new wall at `IMG+0x1e1cfe9`.
- `python tools/dmp_exc.py <dmp>` before guessing: WER misses runs and the image's crash log has no
  fault address.
- Device slot 0xc8 must stay *computed* (`RTC_SLOT25_ARGS`), never forwarded: both forwarded argument
  orders fault inside `D3D12Core`.
