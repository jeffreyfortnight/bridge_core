# The `G:` and `T:` drive view (what it is, how to remove it)

## What it is

The console build reaches its data through `G:` and writes its crash logs through `T:`. Our layer
creates those letters **inside the game process** with `DefineDosDeviceW`
(`rtc/crates/rtc-layer/src/dosdev.rs`), driven by `[target] map_drive` / `temp_drive` in
`rtc/config/layer.toml` (and `layer.example.toml`):

- `G:` → the image's own folder (the read-only payload root; e.g. the folder that holds the archives).
- `T:` → the proxy temp directory (`%LOCALAPPDATA%\rtc\tmp`, where crash dumps and logs land).

MEASURED 2026-12-03: both are **plain mirrors of folders on `C:`**. Writing a file to `G:\x` lands at
`<image folder>\x`; `T:\y.dmp` is the same file as `%LOCALAPPDATA%\rtc\tmp\y.dmp`. **No data lives on
`G:` or `T:`; nothing is lost by removing them.** They are not real volumes (`Get-Volume` shows only
`C:`; `GetLogicalDrives` still lists them because a session has a device mapping for the letter).

## Why they are still present after a run

`DefineDosDeviceW` makes a DOS-device mapping for the calling **logon session**. It survives the
process, so it is still there after the launcher exits; it does **not** survive a logoff/reboot. The
letters are not in any persistent registry location (`HKLM\SYSTEM\MountedDevices` no `\DosDevices\G:`,
no `HKCU\...\Explorer\DOS Devices`, no `Session Manager\DOS Devices`) and `subst` lists nothing, so a
reboot clears them.

## How to remove them

1. **Simplest: sign out and back in, or reboot.** The mapping is session-local and is gone.
2. In-place, from an elevated session (admin), any one of:
   - `subst G: /D` (and `subst T: /D`) if they were created by `subst`;
   - PowerShell: `Remove-PSDrive G` (best effort — only removes the PS view);
   - the kernel call the layer uses, `DefineDosDeviceW(DDD_REMOVE_DEFINITION, "G:", NULL)` and same for
     `"T:"`, from a process in the same session with enough rights.
   From a **non-elevated** session the removal can report success and not take effect (observed
   2026-12-03): the mapping was made by a process with more rights than the remover.
3. **To stop recreating them:** set `[target] map_drive = ""` and `temp_drive = ""` in
   `rtc/config/layer.toml` before a run (the layer logs `drive map: disabled`). Rollback noted in
   `dosdev.rs`.

## Do not

- Do not delete anything through `G:` or `T:` thinking it is a scratch disk: it is `C:`.
- Do not treat the letters as a sign of a second physical disk; there is none.
