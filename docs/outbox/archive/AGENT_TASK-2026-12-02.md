# AGENT_TASK — corrected v0 files for the compatibility layer

You are a senior runtime-compatibility engineer. The user does not write code; another local agent will build and run everything. You are working in a browser session, so this repository is your only source of local material.

## First, read these files in this repository

- `input/RA-0001/REVIEW.md` — what was accepted and what was rejected.
- `input/RA-0001/code/01_Cargo.toml` ... `09_crates__rtc-layer__src__allocator.rs` — the previous code skeletons.
- `input/RA-0001/response.txt` — the full previous answer, including Q1–Q12 and E0–E9.
- `input/target.aliases.json` — neutral aliases. Do not ask for real names, paths, product names, or publisher names.

The previous answer was never compiled or run. Treat it as UNTRUSTED design material, not as truth.

## Local toolchain (MEASURED)

- `rustc 1.98.0 (88d9e12ae 2026-08-18)`
- `cargo 1.98.0 (797e8a9bc 2026-08-05)`
- host `x86_64-pc-windows-msvc`
- Windows 11 Pro build 26300, RTX 5070 12 GB driver 621.40, 31.6 GB RAM
- Strictly offline. No external crates. No network. No telemetry.

## What was accepted from the previous design

- Two Rust artifacts: `rtc-launcher.exe` and `rtc_layer.dll`.
- Payload directory stays read-only: no copies, no writes, no attribute changes.
- Suspended process + entry-spin injection, then IAT patch before the image executes its own CRT.
- Observe-only trampolines for 16 slots first: 12 allocator-shim, 3 graphics, 1 audio-heap.
- Tick log first, Present-based frame log later.
- E0–E9 experiment order and v0 acceptance criteria are usable.

## Blocking issue 1 — initialization under loader lock

In `input/RA-0001/code/05_crates__rtc-layer__src__lib.rs`:

```rust
#[no_mangle]
pub extern "system" fn DllMain(_inst: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == 1 { return unsafe { attach() } as i32; }
    1
}

unsafe fn attach() -> bool {
    let Ok(path) = std::env::var("RTC_CONFIG") else { return false };
    let Ok(text) = std::fs::read_to_string(&path) else { return false };
    let cfg = config::Config::parse(&text);
    let log_dir = config::expand_env(cfg.get("layer", "log_dir").unwrap_or("%LOCALAPPDATA%/rtc/logs"));
    framelog::init(&log_dir, cfg.get_u64("layer", "tick_ms").unwrap_or(1000));
    let base = GetModuleHandleW(std::ptr::null()) as usize;
    // ... GetProcAddress, iat::patch_module, CFG.set(cfg) ...
    true
}
```

In `input/RA-0001/code/08_crates__rtc-layer__src__framelog.rs`:

```rust
pub fn init(dir: &str, tick_ms: u64) {
    let path = format!("{dir}/rtc-{}.log", std::process::id());
    let Ok(file) = File::create(&path) else { return };
    let (tx, rx) = mpsc::channel::<Msg>();
    TX.set(tx).ok();
    let _ = GetCurrentThreadId;
    std::thread::spawn(move || writer(BufWriter::new(file), rx, tick_ms));
}
```

This spawns a thread and does file I/O inside `DLL_PROCESS_ATTACH`; that can deadlock on loader lock. Redesign with deferred initialization: `DllMain` only calls `DisableThreadLibraryCalls` and sets a flag; real work (read config, start logger, patch IAT) happens on the first trampoline call, outside loader lock. Early `note()` messages and the first sampled calls must not be lost.

## Blocking issue 2 — wrong BCrypt handle

In `input/RA-0001/code/04_crates__rtc-launcher__src__main.rs`:

```rust
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptHash(alg: *mut c_void, secret: *const u8, secret_len: u32, input: *const u8,
                  input_len: u32, output: *mut u8, output_len: u32) -> i32;
}

let st = unsafe { BCryptHash(0x41 as *mut c_void, null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
```

`0x41` is not a real `BCRYPT_ALG_HANDLE`. Either implement the correct sequence `BCryptOpenAlgorithmProvider` -> `BCryptCreateHash` -> `BCryptHashData` -> `BCryptFinishHash` -> close handles, or drop hashing from v0 and keep only size + export-RVA identity. Recommend one and provide the complete `main.rs`.

## Blocking issue 3 — trampoline assembly

In `input/RA-0001/code/07_crates__rtc-layer__src__tramp.rs`:

```rust
concat!("jmp qword ptr [rip + {orig} + ", $n, "*8]"),
on_call = sym on_call,
orig = sym RTC_ORIG,
```

This may not assemble under `rustc 1.98.0` / LLVM 22 / MSVC. Provide a form that is known to assemble in `global_asm!`, or replace it with a jump table without `global_asm!`. Semantics must stay: count the call, sample the first 4 integer arguments, tail-jump to `RTC_ORIG[idx]`.

## Blocking issue 4 — split manifests

The previous `01_Cargo.toml` contains the crate manifests and `.cargo/config.toml` as comments. Provide complete separate files:

- `Cargo.toml`
- `crates/rtc-launcher/Cargo.toml`
- `crates/rtc-layer/Cargo.toml`
- `.cargo/config.toml`
- `rust-toolchain.toml` pinned to `1.98.0`

## Output requirements

For each blocking issue: first a short "what was fixed and why", then the complete file content in a code block. If you can write to this repository, put the corrected files under `output/v0/` and commit them; otherwise paste the complete files in chat.

Keep all neutral aliases. Do not ask for real product names, real paths, or publisher names. If you are unsure whether the assembly will compile, say so and give an alternative. Mark claims as MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.
