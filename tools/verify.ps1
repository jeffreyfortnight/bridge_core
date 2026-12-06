# tools/verify.ps1 — everything the definition of done requires, in one command.
# Usage: powershell -NoProfile -File tools/verify.ps1 [-Exe <target.exe>]
# Stops at the first stage whose exit code is not 0 and prints one PASS line per stage.
param(
    [string]$Exe = "C:/unreal_project/jeff_alpha_project/game_scarlett_master.exe"
)
# Native stderr (cargo warnings) must not abort the script; exit codes decide.
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot

function Step($name, [scriptblock]$body) {
    Write-Host "== $name" -ForegroundColor Cyan
    & $body
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAIL: $name (exit $LASTEXITCODE)" -ForegroundColor Red
        exit 1
    }
    Write-Host "PASS: $name" -ForegroundColor Green
}

Push-Location "$root/rtc"
Step 'rtc build' { cargo build --release --locked }
Step 'rtc test' { cargo test --release --locked }
Pop-Location

Push-Location "$root/proxy"
$env:RTC_PROXY_MODULE = 'alloc_shim'
Step 'proxy test (alloc_shim)' { cargo test -p rtc-proxy --release --locked }
$env:RTC_PROXY_MODULE = 'gfx_x'
Step 'proxy test (gfx_x)' { cargo test -p rtc-proxy --release --locked }
$env:RTC_PROXY_MODULE = 'gfx_extra'
Step 'proxy test (gfx_extra)' { cargo test -p rtc-proxy --release --locked }
$env:RTC_PROXY_MODULE = 'apu_x'
Step 'proxy test (apu_x)' { cargo test -p rtc-proxy --release --locked }
$env:RTC_PROXY_MODULE = 'audio_x'
Step 'proxy test (audio_x)' { cargo test -p rtc-proxy --release --locked }
$env:RTC_PROXY_MODULE = 'chad_x'
Step 'proxy test (chad_x)' { cargo test -p rtc-proxy --release --locked }
$env:RTC_PROXY_MODULE = 'cred_x'
Step 'proxy test (cred_x)' { cargo test -p rtc-proxy --release --locked }
Remove-Item Env:RTC_PROXY_MODULE
Step 'proxy build' { cargo run --release -p rtc-proxy-build -- build --out ../proxy-out }
Step 'proxy check' { cargo run --release -p rtc-proxy-build -- check --exe $Exe }
Pop-Location

Write-Host "ALL PASS" -ForegroundColor Green
