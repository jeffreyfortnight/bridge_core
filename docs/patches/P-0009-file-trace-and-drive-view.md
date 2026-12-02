# P-0009 — file-access tracing and the console drive view

Date: 2026-12-02
Status: applied, MEASURED

## Goal

Stop guessing where the image looks for its data. Answer it with the image's own calls.

## Instrument: `crates/rtc-layer/src/filetrace.rs`

The layer patches the image's file imports and wraps them, so both the path and the result are
visible (the generic trampolines jump to the original and never see the return value).

Patched (MEASURED slot RVAs): `CreateFileW` 0x6793900, `FindFirstFileW` 0x6793920,
`GetFileAttributesExW` 0x6793948, `GetFileAttributesW` 0x6793950, `_wfopen` 0x6794418.
Opt-in: `[file_trace] enabled = "true"` in the layer config. Lines are `FILE <api> path=… ret=… gle=…`.

Paths are read only after a `VirtualQuery` readability check, capped at 512 wide chars.

## What it showed (MEASURED)

First attempt hooked `CreateFileW` only and caught nothing but the crash-dump write. Adding the
attribute/find APIs found the real call:

```text
FILE GetFileAttributesW path="G:\<archive>.rpf" ret=0xffffffff gle=3
```

`gle=3` is `ERROR_PATH_NOT_FOUND`. The image is a console build and names its archives through
`G:`; this host has no `G:`.

## Fix: `crates/rtc-layer/src/dosdev.rs`

`DefineDosDeviceW("G:", "\??\<image dir>")` — created **inside the game process**.

Why not in the launcher: `DefineDosDeviceW` without `SeTcbPrivilege` creates a *local* MS-DOS
device. A mapping made by the launcher is not usable by its child — MEASURED: with the
launcher's mapping in place the child still got `ERROR_PATH_NOT_FOUND`.

Config: `[target] map_drive = "G:"`. Lifetime is the process; nothing is written to disk and
nothing is left behind. A `QueryDosDeviceW` probe reported the letter as "already present"
while the path still failed, so the code always redefines and then reads the target back into
the log (`resolved="\??\C:\…"`).

## Result (MEASURED, run pid 30780)

```text
FILE GetFileAttributesW path="G:\<archive>.rpf" ret=0x20 gle=0
CRED factory 0x20 OpenFile path="G:\<archive>.rpf" … -> S_OK
… 12 archives opened: appdata0, common, movies, shaders, anim, data, levels,
  navmeshes, packs, textures, audio, script
```

The package-mount assert at `IMG+0x2237178` is gone.

## Rollback

`[file_trace] enabled = "false"`, `[target] map_drive = ""`.
