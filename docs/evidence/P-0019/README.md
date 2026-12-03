# P-0019 — slot 0x85 honest translation, measured evidence

Run: pid 21252, 2026-12-03, offline build `rtc` 1.98.0, `x86_64-pc-windows-msvc`.

Command (neutral form; the real config path is local and git-ignored):

    RTC_GFX_VM=precedent RTC_CRED_FACTORY=object RTC_GFX_DEVICE=real \
    RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1 \
    rtc-launcher.exe <layer.toml>

## Files

| File | What it proves |
|---|---|
| `rtc-21252.log` | layer trace: IDENT ok, seven `PATCH` lines, `FILE` opens, frame pacing, the stop |
| `slot85-run.typed.log` | typed proxy trace: device/virtual-memory arguments and results |

## Redaction

Both files were produced by `tools/redact.py`, which substitutes every string declared local in
`private/target-map.json` (payload root, executable name, image hash, hook export, real module
names, Windows user name). The tool refuses to write an artifact in which a declared local string
survives, so these copies are reproducible:

    python tools/redact.py docs/inbox/RA-0013/rtc-21252.log docs/evidence/P-0019/rtc-21252.log

What is deliberately NOT redacted: `G:\<archive>.rpf` paths and `IMG+0x…` offsets. They are
target-internal facts measured by this project, they do not identify the host, and the whole
evidence is worthless without them. This is a decision recorded in `docs/STATE.md`, not an
oversight.

## Facts these logs support (MEASURED)

- `IDENT export_rva=0x6844380 expected=0x6844380 ok=true`
- `OpenExistingHeapFromAddress hr=0x0` for a `MEM_MAPPED` region of `0x10000` bytes
- real `CreatePlacedResource hr=0x80070057 (E_INVALIDARG)`, `res=0x0`
- the process still stops at `IMG+0x19f4f58`, `rax=0`
