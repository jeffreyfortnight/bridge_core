// crates/rtc-launcher/src/main.rs
#![allow(non_snake_case, non_camel_case_types)]
#[path = "../../shared/config.rs"]
mod config;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::time::Instant;

type HANDLE = *mut c_void;

#[repr(C)]
struct STARTUPINFOW {
    cb: u32, lpReserved: *mut u16, lpDesktop: *mut u16, lpTitle: *mut u16,
    dwX: u32, dwY: u32, dwXSize: u32, dwYSize: u32,
    dwXCountChars: u32, dwYCountChars: u32, dwFillAttribute: u32,
    dwFlags: u32, wShowWindow: u16, cbReserved2: u16, lpReserved2: *mut u8,
    hStdInput: HANDLE, hStdOutput: HANDLE, hStdError: HANDLE,
}
#[repr(C)]
struct PROCESS_INFORMATION { hProcess: HANDLE, hThread: HANDLE, dwProcessId: u32, dwThreadId: u32 }
#[repr(C)]
struct PROCESS_BASIC_INFORMATION {
    Reserved1: usize, PebBaseAddress: usize, Reserved2: [usize; 2], UniqueProcessId: usize, Reserved3: usize,
}
// x64 CONTEXT: ContextFlags @48, Rip @248, sizeof = 1232, align 16
#[repr(C, align(16))]
struct CONTEXT { buf: [u8; 1232] }
const CONTEXT_CONTROL: u32 = 0x0010_0001;

#[link(name = "kernel32")]
extern "system" {
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: *const c_void, ta: *const c_void, inherit: i32,
                      flags: u32, env: *const c_void, cwd: *const u16, si: *const STARTUPINFOW,
                      pi: *mut PROCESS_INFORMATION) -> i32;
    fn ResumeThread(h: HANDLE) -> u32;
    fn SuspendThread(h: HANDLE) -> u32;
    fn GetThreadContext(h: HANDLE, ctx: *mut CONTEXT) -> i32;
    fn ReadProcessMemory(p: HANDLE, addr: *const c_void, buf: *mut c_void, n: usize, read: *mut usize) -> i32;
    fn WriteProcessMemory(p: HANDLE, addr: *mut c_void, buf: *const c_void, n: usize, wrote: *mut usize) -> i32;
    fn VirtualProtectEx(p: HANDLE, addr: *mut c_void, n: usize, new: u32, old: *mut u32) -> i32;
    fn VirtualAllocEx(p: HANDLE, addr: *mut c_void, n: usize, ty: u32, prot: u32) -> *mut c_void;
    fn CreateRemoteThread(p: HANDLE, sa: *const c_void, stack: usize, start: *const c_void,
                          param: *mut c_void, flags: u32, tid: *mut u32) -> HANDLE;
    fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    fn GetExitCodeThread(h: HANDLE, code: *mut u32) -> i32;
    fn GetExitCodeProcess(h: HANDLE, code: *mut u32) -> i32;
    fn FlushInstructionCache(p: HANDLE, addr: *const c_void, n: usize) -> i32;
    fn TerminateProcess(h: HANDLE, code: u32) -> i32;
    fn CloseHandle(h: HANDLE) -> i32;
    fn GetModuleHandleW(name: *const u16) -> HANDLE;
    fn GetProcAddress(m: HANDLE, name: *const u8) -> *const c_void;
    fn GetLastError() -> u32;
    fn Sleep(ms: u32);
}
#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(h: HANDLE, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
}
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptHash(alg: *mut c_void, secret: *const u8, secret_len: u32, input: *const u8,
                  input_len: u32, output: *mut u8, output_len: u32) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

unsafe fn read_remote<T: Copy>(p: HANDLE, addr: usize) -> Result<T, String> {
    let mut v: T = zeroed();
    let mut n = 0usize;
    let ok = ReadProcessMemory(p, addr as *const c_void, &mut v as *mut T as *mut c_void, size_of::<T>(), &mut n);
    if ok == 0 || n != size_of::<T>() {
        return Err(format!("ReadProcessMemory @0x{addr:x} failed (err {})", GetLastError()));
    }
    Ok(v)
}

unsafe fn write_remote(p: HANDLE, addr: usize, data: &[u8]) -> Result<(), String> {
    let mut n = 0usize;
    if WriteProcessMemory(p, addr as *mut c_void, data.as_ptr() as *const c_void, data.len(), &mut n) == 0 {
        return Err(format!("WriteProcessMemory @0x{addr:x} failed (err {})", GetLastError()));
    }
    Ok(())
}

fn sha256_hex(path: &str) -> Result<String, String> {
    // read-only open; the whole image (~185 MB) fits in RAM
    let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let mut out = [0u8; 32];
    // BCRYPT_SHA256_ALG_HANDLE pseudo handle = 0x41 (verify against bcrypt.h)
    let st = unsafe { BCryptHash(0x41 as *mut c_void, null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    if st != 0 {
        return Err(format!("BCryptHash status 0x{st:x}"));
    }
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}

fn process_dead(h: HANDLE) -> Option<u32> {
    unsafe {
        if WaitForSingleObject(h, 0) == 0 {
            let mut c = 0u32;
            GetExitCodeProcess(h, &mut c);
            return Some(c);
        }
    }
    None
}

/// Run the suspended process up to its entry point, inject the layer, restore, resume.
unsafe fn inject_at_entry(pi: &PROCESS_INFORMATION, dll: &str, timeout_ms: u32) -> Result<(), String> {
    let mut pbi: PROCESS_BASIC_INFORMATION = zeroed();
    let st = NtQueryInformationProcess(pi.hProcess, 0, &mut pbi as *mut _ as *mut c_void,
                                       size_of::<PROCESS_BASIC_INFORMATION>() as u32, null_mut());
    if st != 0 {
        return Err(format!("NtQueryInformationProcess 0x{st:x}"));
    }
    let base: usize = read_remote(pi.hProcess, pbi.PebBaseAddress + 0x10)?; // PEB.ImageBaseAddress
    let lfanew: u32 = read_remote(pi.hProcess, base + 0x3C)?;
    let ep_rva: u32 = read_remote(pi.hProcess, base + lfanew as usize + 0x28)?; // OptionalHeader.AddressOfEntryPoint
    let ep = base + ep_rva as usize;
    println!("image base 0x{base:x}, entry point 0x{ep:x}");

    let saved: [u8; 2] = read_remote(pi.hProcess, ep)?;
    let mut old = 0u32;
    if VirtualProtectEx(pi.hProcess, ep as *mut c_void, 2, 0x40, &mut old) == 0 {
        return Err(format!("VirtualProtectEx(RWX) on entry point failed (err {}): ACG/mitigation?", GetLastError()));
    }
    write_remote(pi.hProcess, ep, &[0xEB, 0xFE])?; // jmp $
    FlushInstructionCache(pi.hProcess, ep as *const c_void, 2);
    ResumeThread(pi.hThread);

    let t0 = Instant::now();
    loop {
        Sleep(1);
        if let Some(code) = process_dead(pi.hProcess) {
            return Err(format!("process exited before entry point, code 0x{code:08X} (0xC0000135 = missing DLL, see mode B)"));
        }
        SuspendThread(pi.hThread);
        let mut ctx: CONTEXT = zeroed();
        ctx.buf[48..52].copy_from_slice(&CONTEXT_CONTROL.to_le_bytes());
        if GetThreadContext(pi.hThread, &mut ctx) != 0 {
            let rip = u64::from_le_bytes(ctx.buf[248..256].try_into().unwrap()) as usize;
            if rip == ep {
                break; // thread is suspended, spinning on the entry point
            }
        }
        ResumeThread(pi.hThread);
        if t0.elapsed().as_millis() as u32 > timeout_ms {
            return Err("timeout waiting for the entry point".into());
        }
    }
    println!("reached entry point after {} ms", t0.elapsed().as_millis());

    // --- inject: LoadLibraryW(dll) in a remote thread ---
    let w = wide(dll);
    let bytes = w.len() * 2;
    let remote = VirtualAllocEx(pi.hProcess, null_mut(), bytes, 0x3000, 0x04);
    if remote.is_null() {
        return Err("VirtualAllocEx failed".into());
    }
    write_remote(pi.hProcess, remote as usize, std::slice::from_raw_parts(w.as_ptr() as *const u8, bytes))?;
    let k32 = GetModuleHandleW(wide("kernel32.dll").as_ptr());
    let load = GetProcAddress(k32, b"LoadLibraryW\0".as_ptr());
    let th = CreateRemoteThread(pi.hProcess, null(), 0, load, remote, 0, null_mut());
    if th.is_null() {
        return Err(format!("CreateRemoteThread failed (err {})", GetLastError()));
    }
    if WaitForSingleObject(th, timeout_ms) != 0 {
        return Err("layer LoadLibrary timed out".into());
    }
    let mut code = 0u32;
    GetExitCodeThread(th, &mut code);
    CloseHandle(th);
    if code == 0 {
        return Err("LoadLibraryW returned NULL (DllMain failed or DLL not found)".into());
    }
    println!("layer loaded");

    // --- restore entry point and resume ---
    write_remote(pi.hProcess, ep, &saved)?;
    let mut tmp = 0u32;
    VirtualProtectEx(pi.hProcess, ep as *mut c_void, 2, old, &mut tmp);
    FlushInstructionCache(pi.hProcess, ep as *const c_void, 2);
    ResumeThread(pi.hThread);
    Ok(())
}

fn run() -> Result<i32, String> {
    let cfg_path = std::env::args().nth(1).unwrap_or_else(|| "config/layer.toml".into());
    let cfg_abs = std::fs::canonicalize(&cfg_path).map_err(|e| format!("config {cfg_path}: {e}"))?;
    let text = std::fs::read_to_string(&cfg_abs).map_err(|e| e.to_string())?;
    let cfg = config::Config::parse(&text);

    let exe = cfg.get("target", "exe").ok_or("target.exe missing")?.to_string();
    let cwd = cfg.get("target", "cwd").unwrap_or("").to_string();
    let dll_rel = config::expand_env(cfg.get("layer", "dll").ok_or("layer.dll missing")?);
    let dll = std::fs::canonicalize(&dll_rel).map_err(|e| format!("layer dll {dll_rel}: {e}"))?;
    let dll = dll.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let timeout = cfg.get_u64("layer", "inject_timeout_ms").unwrap_or(15000) as u32;

    // 1. identity of the payload (read-only access only)
    let meta = std::fs::metadata(&exe).map_err(|e| format!("{exe}: {e}"))?;
    if let Some(sz) = cfg.get_u64("target", "expect_size") {
        if sz != 0 && sz != meta.len() {
            return Err(format!("size mismatch: {} != {sz}", meta.len()));
        }
    }
    match cfg.get("target", "expect_sha256") {
        Some(h) if !h.is_empty() => {
            let got = sha256_hex(&exe)?;
            if !got.eq_ignore_ascii_case(h) {
                return Err(format!("sha256 mismatch: {got}"));
            }
            println!("sha256 ok");
        }
        _ => eprintln!("WARN: expect_sha256 is empty, image identity is NOT verified"),
    }

    // 2. environment for the layer + log directory (outside the payload dir)
    std::env::set_var("RTC_CONFIG", &cfg_abs);
    let log_dir = config::expand_env(cfg.get("layer", "log_dir").unwrap_or("%LOCALAPPDATA%/rtc/logs"));
    std::fs::create_dir_all(&log_dir).map_err(|e| format!("log dir {log_dir}: {e}"))?;

    // 3. spawn suspended
    let exe_w = wide(&exe);
    let mut cmd = wide(&format!("\"{exe}\" {}", cfg.get("target", "args").unwrap_or("")));
    let cwd_w = wide(&cwd);
    unsafe {
        let mut si: STARTUPINFOW = zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = zeroed();
        let ok = CreateProcessW(exe_w.as_ptr(), cmd.as_mut_ptr(), null(), null(), 0, 0x4 /* CREATE_SUSPENDED */,
                                null(), if cwd.is_empty() { null() } else { cwd_w.as_ptr() }, &si, &mut pi);
        if ok == 0 {
            return Err(format!("CreateProcessW failed (err {})", GetLastError()));
        }
        if let Err(e) = inject_at_entry(&pi, &dll, timeout) {
            TerminateProcess(pi.hProcess, 1);
            return Err(e);
        }
        WaitForSingleObject(pi.hProcess, 0xFFFF_FFFF);
        let mut code = 0u32;
        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        Ok(code as i32)
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("rtc-launcher: {e}");
            std::process::exit(2);
        }
    }
}
