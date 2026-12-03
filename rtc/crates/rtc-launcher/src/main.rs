#![allow(non_camel_case_types, non_snake_case)]

#[path = "../../shared/config.rs"]
mod config;
mod child_env;

use std::ffi::{c_void, OsStr};
use std::mem::{size_of, MaybeUninit};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Instant;

type HANDLE = *mut c_void;

const CREATE_SUSPENDED: u32 = 0x0000_0004;
const MEM_COMMIT_RESERVE: u32 = 0x0000_3000;
const MEM_RELEASE: u32 = 0x0000_8000;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const WAIT_OBJECT_0: u32 = 0;
const INFINITE: u32 = u32::MAX;
const CONTEXT_CONTROL: u32 = 0x0010_0001;

const PEB_LDR_OFFSET: usize = 0x18;
const LDR_IN_MEMORY_ORDER_OFFSET: usize = 0x20;
const LDR_ENTRY_IN_MEMORY_ORDER_OFFSET: usize = 0x10;
const LDR_ENTRY_DLL_BASE_OFFSET: usize = 0x30;
const LDR_ENTRY_BASE_NAME_OFFSET: usize = 0x58;

#[repr(C)]
struct STARTUPINFOW {
    cb: u32,
    lpReserved: *mut u16,
    lpDesktop: *mut u16,
    lpTitle: *mut u16,
    dwX: u32,
    dwY: u32,
    dwXSize: u32,
    dwYSize: u32,
    dwXCountChars: u32,
    dwYCountChars: u32,
    dwFillAttribute: u32,
    dwFlags: u32,
    wShowWindow: u16,
    cbReserved2: u16,
    lpReserved2: *mut u8,
    hStdInput: HANDLE,
    hStdOutput: HANDLE,
    hStdError: HANDLE,
}

#[repr(C)]
struct PROCESS_INFORMATION {
    hProcess: HANDLE,
    hThread: HANDLE,
    dwProcessId: u32,
    dwThreadId: u32,
}

#[repr(C)]
struct PROCESS_BASIC_INFORMATION {
    Reserved1: usize,
    PebBaseAddress: usize,
    Reserved2: [usize; 2],
    UniqueProcessId: usize,
    Reserved3: usize,
}

#[repr(C, align(16))]
struct CONTEXT {
    buf: [u8; 1232],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LIST_ENTRY64 {
    Flink: usize,
    Blink: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UNICODE_STRING64 {
    Length: u16,
    MaximumLength: u16,
    Padding: u32,
    Buffer: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        pa: *const c_void,
        ta: *const c_void,
        inherit: i32,
        flags: u32,
        env: *const c_void,
        cwd: *const u16,
        si: *const STARTUPINFOW,
        pi: *mut PROCESS_INFORMATION,
    ) -> i32;
    fn ResumeThread(h: HANDLE) -> u32;
    fn SuspendThread(h: HANDLE) -> u32;
    fn GetThreadContext(h: HANDLE, ctx: *mut CONTEXT) -> i32;
    fn ReadProcessMemory(
        p: HANDLE,
        addr: *const c_void,
        buf: *mut c_void,
        n: usize,
        read: *mut usize,
    ) -> i32;
    fn WriteProcessMemory(
        p: HANDLE,
        addr: *mut c_void,
        buf: *const c_void,
        n: usize,
        wrote: *mut usize,
    ) -> i32;
    fn VirtualProtectEx(
        p: HANDLE,
        addr: *mut c_void,
        n: usize,
        new: u32,
        old: *mut u32,
    ) -> i32;
    fn VirtualAllocEx(
        p: HANDLE,
        addr: *mut c_void,
        n: usize,
        ty: u32,
        prot: u32,
    ) -> *mut c_void;
    fn VirtualFreeEx(p: HANDLE, addr: *mut c_void, n: usize, ty: u32) -> i32;
    fn CreateRemoteThread(
        p: HANDLE,
        sa: *const c_void,
        stack: usize,
        start: *const c_void,
        param: *mut c_void,
        flags: u32,
        tid: *mut u32,
    ) -> HANDLE;
    fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    fn GetExitCodeThread(h: HANDLE, code: *mut u32) -> i32;
    fn GetExitCodeProcess(h: HANDLE, code: *mut u32) -> i32;
    fn FlushInstructionCache(p: HANDLE, addr: *const c_void, n: usize) -> i32;
    fn TerminateProcess(h: HANDLE, code: u32) -> i32;
    fn CloseHandle(h: HANDLE) -> i32;
    fn GetModuleHandleW(name: *const u16) -> HANDLE;
    fn LoadLibraryW(name: *const u16) -> HANDLE;
    fn FreeLibrary(module: HANDLE) -> i32;
    fn GetProcAddress(m: HANDLE, name: *const u8) -> *const c_void;
    fn GetLastError() -> u32;
    fn Sleep(ms: u32);
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        h: HANDLE,
        class: u32,
        info: *mut c_void,
        len: u32,
        ret: *mut u32,
    ) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

// The console drive view (`[target] map_drive`) is created inside the game process by the
// layer, not here: `DefineDosDeviceW` without SeTcbPrivilege is process-local, so a mapping
// made by the launcher is invisible to its child (MEASURED). See crates/rtc-layer/src/dosdev.rs.

unsafe fn read_remote<T: Copy>(process: HANDLE, address: usize) -> Result<T, String> {
    let mut value = MaybeUninit::<T>::uninit();
    let mut read = 0usize;
    let ok = ReadProcessMemory(
        process,
        address as *const c_void,
        value.as_mut_ptr() as *mut c_void,
        size_of::<T>(),
        &mut read,
    );
    if ok == 0 || read != size_of::<T>() {
        return Err(format!(
            "ReadProcessMemory @0x{address:x} failed (err {})",
            GetLastError()
        ));
    }
    Ok(value.assume_init())
}

unsafe fn read_remote_bytes(
    process: HANDLE,
    address: usize,
    bytes: &mut [u8],
) -> Result<(), String> {
    let mut read = 0usize;
    let ok = ReadProcessMemory(
        process,
        address as *const c_void,
        bytes.as_mut_ptr() as *mut c_void,
        bytes.len(),
        &mut read,
    );
    if ok == 0 || read != bytes.len() {
        return Err(format!(
            "ReadProcessMemory @0x{address:x} failed (err {})",
            GetLastError()
        ));
    }
    Ok(())
}

unsafe fn write_remote(process: HANDLE, address: usize, data: &[u8]) -> Result<(), String> {
    let mut wrote = 0usize;
    let ok = WriteProcessMemory(
        process,
        address as *mut c_void,
        data.as_ptr() as *const c_void,
        data.len(),
        &mut wrote,
    );
    if ok == 0 || wrote != data.len() {
        return Err(format!(
            "WriteProcessMemory @0x{address:x} failed (err {})",
            GetLastError()
        ));
    }
    Ok(())
}

unsafe fn remote_module_base(
    process: HANDLE,
    peb: usize,
    wanted: &str,
) -> Result<usize, String> {
    let ldr_ptr = peb
        .checked_add(PEB_LDR_OFFSET)
        .ok_or("PEB loader pointer overflow")?;
    let ldr: usize = read_remote(process, ldr_ptr)?;
    if ldr == 0 {
        return Err("remote PEB has no loader data".into());
    }
    let head = ldr
        .checked_add(LDR_IN_MEMORY_ORDER_OFFSET)
        .ok_or("loader list address overflow")?;
    let mut link = read_remote::<LIST_ENTRY64>(process, head)?.Flink;

    for _ in 0..256 {
        if link == head {
            break;
        }
        if link == 0 || link < LDR_ENTRY_IN_MEMORY_ORDER_OFFSET {
            return Err("invalid remote loader list link".into());
        }

        let entry = link - LDR_ENTRY_IN_MEMORY_ORDER_OFFSET;
        let base: usize = read_remote(
            process,
            entry
                .checked_add(LDR_ENTRY_DLL_BASE_OFFSET)
                .ok_or("loader entry address overflow")?,
        )?;
        let name: UNICODE_STRING64 = read_remote(
            process,
            entry
                .checked_add(LDR_ENTRY_BASE_NAME_OFFSET)
                .ok_or("loader name address overflow")?,
        )?;

        if name.Length != 0
            && name.Length % 2 == 0
            && name.Length <= 1024
            && name.Buffer != 0
        {
            let mut bytes = vec![0u8; name.Length as usize];
            read_remote_bytes(process, name.Buffer, &mut bytes)?;
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            if String::from_utf16_lossy(&units).eq_ignore_ascii_case(wanted) {
                return Ok(base);
            }
        }

        link = read_remote::<LIST_ENTRY64>(process, link)?.Flink;
    }

    Err(format!("remote module {wanted} was not found"))
}

unsafe fn load_remote_layer(
    pi: &PROCESS_INFORMATION,
    peb: usize,
    dll_path: &str,
    timeout_ms: u32,
) -> Result<(), String> {
    let dll_w = wide(dll_path);
    let dll_bytes = dll_w.len() * size_of::<u16>();
    let remote_path = VirtualAllocEx(
        pi.hProcess,
        null_mut(),
        dll_bytes,
        MEM_COMMIT_RESERVE,
        PAGE_READWRITE,
    );
    if remote_path.is_null() {
        return Err(format!("VirtualAllocEx failed (err {})", GetLastError()));
    }
    if let Err(error) = write_remote(
        pi.hProcess,
        remote_path as usize,
        std::slice::from_raw_parts(dll_w.as_ptr() as *const u8, dll_bytes),
    ) {
        VirtualFreeEx(pi.hProcess, remote_path, 0, MEM_RELEASE);
        return Err(error);
    }

    let kernel32 = GetModuleHandleW(wide("kernel32.dll").as_ptr());
    let load_library = GetProcAddress(kernel32, b"LoadLibraryW\0".as_ptr());
    if load_library.is_null() {
        VirtualFreeEx(pi.hProcess, remote_path, 0, MEM_RELEASE);
        return Err(format!("GetProcAddress(LoadLibraryW) failed (err {})", GetLastError()));
    }

    let load_thread = CreateRemoteThread(
        pi.hProcess,
        null(),
        0,
        load_library,
        remote_path,
        0,
        null_mut(),
    );
    if load_thread.is_null() {
        VirtualFreeEx(pi.hProcess, remote_path, 0, MEM_RELEASE);
        return Err(format!("CreateRemoteThread(LoadLibraryW) failed (err {})", GetLastError()));
    }
    if WaitForSingleObject(load_thread, timeout_ms) != WAIT_OBJECT_0 {
        CloseHandle(load_thread);
        return Err("remote LoadLibraryW timed out or failed".into());
    }
    CloseHandle(load_thread);
    VirtualFreeEx(pi.hProcess, remote_path, 0, MEM_RELEASE);

    let module_name = Path::new(dll_path)
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("layer DLL has no Unicode file name")?;
    let remote_module = remote_module_base(pi.hProcess, peb, module_name)?;

    // The launcher resolves the export RVA locally, then applies it to the remote image base.
    let local_module = LoadLibraryW(wide(dll_path).as_ptr());
    if local_module.is_null() {
        return Err(format!("LoadLibraryW in launcher failed (err {})", GetLastError()));
    }
    let bootstrap = GetProcAddress(local_module, b"rtc_layer_bootstrap\0".as_ptr());
    if bootstrap.is_null() {
        FreeLibrary(local_module);
        return Err("rtc_layer_bootstrap export is missing".into());
    }
    let bootstrap_rva = match (bootstrap as usize).checked_sub(local_module as usize) {
        Some(rva) => rva,
        None => {
            FreeLibrary(local_module);
            return Err("bootstrap export is below the local module base".into());
        }
    };
    let remote_bootstrap = remote_module
        .checked_add(bootstrap_rva)
        .ok_or("remote bootstrap address overflow")?;

    // This call is deliberately after LoadLibraryW returns, outside the loader lock.
    let init_thread = CreateRemoteThread(
        pi.hProcess,
        null(),
        0,
        remote_bootstrap as *const c_void,
        null_mut(),
        0,
        null_mut(),
    );
    if init_thread.is_null() {
        FreeLibrary(local_module);
        return Err(format!("CreateRemoteThread(rtc_layer_bootstrap) failed (err {})", GetLastError()));
    }
    if WaitForSingleObject(init_thread, timeout_ms) != WAIT_OBJECT_0 {
        CloseHandle(init_thread);
        FreeLibrary(local_module);
        return Err("layer bootstrap timed out".into());
    }
    let mut init_status = 0u32;
    let got_init_status = GetExitCodeThread(init_thread, &mut init_status);
    CloseHandle(init_thread);
    FreeLibrary(local_module);
    if got_init_status == 0 || init_status == 0 {
        return Err("rtc_layer_bootstrap failed; target will not be resumed".into());
    }

    Ok(())
}

fn process_dead(process: HANDLE) -> Option<u32> {
    unsafe {
        if WaitForSingleObject(process, 0) == WAIT_OBJECT_0 {
            let mut code = 0u32;
            if GetExitCodeProcess(process, &mut code) != 0 {
                return Some(code);
            }
            return Some(u32::MAX);
        }
    }
    None
}

unsafe fn inject_at_entry(
    pi: &PROCESS_INFORMATION,
    dll_path: &str,
    timeout_ms: u32,
) -> Result<(), String> {
    let mut pbi: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
    let status = NtQueryInformationProcess(
        pi.hProcess,
        0,
        &mut pbi as *mut _ as *mut c_void,
        size_of::<PROCESS_BASIC_INFORMATION>() as u32,
        null_mut(),
    );
    if status != 0 {
        return Err(format!("NtQueryInformationProcess failed: 0x{status:x}"));
    }

    let image_base: usize = read_remote(pi.hProcess, pbi.PebBaseAddress + 0x10)?;
    if image_base == 0 {
        return Err("remote PEB has a null image base".into());
    }
    let lfanew: u32 = read_remote(pi.hProcess, image_base + 0x3c)?;
    let nt = image_base
        .checked_add(lfanew as usize)
        .ok_or("remote PE header address overflow")?;
    let signature: u32 = read_remote(pi.hProcess, nt)?;
    if signature != 0x0000_4550 {
        return Err("bad remote PE signature".into());
    }
    let optional = nt + 24;
    let magic: u16 = read_remote(pi.hProcess, optional)?;
    if magic != 0x020b {
        return Err("target is not a PE32+ image".into());
    }
    let entry_rva: u32 = read_remote(pi.hProcess, optional + 0x10)?;
    if entry_rva == 0 {
        return Err("target has no entry point".into());
    }
    let entry = image_base
        .checked_add(entry_rva as usize)
        .ok_or("entry point address overflow")?;

    println!("image base 0x{image_base:x}, entry point 0x{entry:x}");
    let saved: [u8; 2] = read_remote(pi.hProcess, entry)?;
    let mut old_protect = 0u32;
    if VirtualProtectEx(
        pi.hProcess,
        entry as *mut c_void,
        saved.len(),
        PAGE_EXECUTE_READWRITE,
        &mut old_protect,
    ) == 0
    {
        return Err(format!(
            "VirtualProtectEx on entry point failed (err {}): mitigation may block the entry spin",
            GetLastError()
        ));
    }
    write_remote(pi.hProcess, entry, &[0xEB, 0xFE])?;
    if FlushInstructionCache(pi.hProcess, entry as *const c_void, 2) == 0 {
        return Err(format!("FlushInstructionCache failed (err {})", GetLastError()));
    }
    if ResumeThread(pi.hThread) == u32::MAX {
        return Err(format!("ResumeThread failed (err {})", GetLastError()));
    }

    let started = Instant::now();
    loop {
        Sleep(1);
        if let Some(code) = process_dead(pi.hProcess) {
            let extra = child_env::explain_exit(code)
                .map(|text| format!(": {text}"))
                .unwrap_or_default();
            return Err(format!(
                "process exited before entry point, code 0x{code:08X}{extra}"
            ));
        }
        if SuspendThread(pi.hThread) == u32::MAX {
            return Err(format!("SuspendThread failed (err {})", GetLastError()));
        }

        let mut context: CONTEXT = std::mem::zeroed();
        context.buf[48..52].copy_from_slice(&CONTEXT_CONTROL.to_le_bytes());
        if GetThreadContext(pi.hThread, &mut context) != 0 {
            let rip = u64::from_le_bytes(context.buf[248..256].try_into().unwrap()) as usize;
            if rip == entry {
                break;
            }
        }
        if ResumeThread(pi.hThread) == u32::MAX {
            return Err(format!("ResumeThread failed while waiting (err {})", GetLastError()));
        }
        if started.elapsed().as_millis() as u32 > timeout_ms {
            return Err("timeout waiting for the entry point".into());
        }
    }

    println!("reached entry point after {} ms", started.elapsed().as_millis());
    load_remote_layer(pi, pbi.PebBaseAddress, dll_path, timeout_ms)?;

    write_remote(pi.hProcess, entry, &saved)?;
    let mut ignored_protect = 0u32;
    if VirtualProtectEx(
        pi.hProcess,
        entry as *mut c_void,
        saved.len(),
        old_protect,
        &mut ignored_protect,
    ) == 0
    {
        return Err(format!("restoring entry point protection failed (err {})", GetLastError()));
    }
    if FlushInstructionCache(pi.hProcess, entry as *const c_void, saved.len()) == 0 {
        return Err(format!("FlushInstructionCache after restore failed (err {})", GetLastError()));
    }
    if ResumeThread(pi.hThread) == u32::MAX {
        return Err(format!("final ResumeThread failed (err {})", GetLastError()));
    }
    Ok(())
}

fn run() -> Result<i32, String> {
    let config_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "config/layer.toml".into());
    let config_abs = std::fs::canonicalize(&config_path)
        .map_err(|e| format!("config {config_path}: {e}"))?;
    let text = std::fs::read_to_string(&config_abs).map_err(|e| e.to_string())?;
    let cfg = config::Config::parse(&text);

    let exe = cfg
        .get("target", "exe")
        .ok_or("target.exe is missing from config")?
        .to_string();
    let cwd = cfg.get("target", "cwd").unwrap_or("").to_string();
    let dll_rel = config::expand_env(cfg.get("layer", "dll").ok_or("layer.dll is missing")?);
    let dll_path = std::fs::canonicalize(&dll_rel)
        .map_err(|e| format!("layer DLL {dll_rel}: {e}"))?;
    let dll_path = dll_path.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let timeout_ms = cfg.get_u64("layer", "inject_timeout_ms").unwrap_or(15000) as u32;

    if cfg.get("target", "export_name").is_none()
        || cfg.get_u64("target", "expect_export_rva").is_none()
    {
        return Err("target export_name and expect_export_rva are required for v0 identity".into());
    }

    // V0 deliberately avoids BCrypt hashing. It checks the configured size here and the
    // configured export RVA inside the target before the IAT is changed.
    let metadata = std::fs::metadata(&exe).map_err(|e| format!("{exe}: {e}"))?;
    if let Some(expected_size) = cfg.get_u64("target", "expect_size") {
        if expected_size != 0 && expected_size != metadata.len() {
            return Err(format!(
                "size mismatch: {} != {expected_size}",
                metadata.len()
            ));
        }
    }
    if matches!(cfg.get("target", "expect_sha256"), Some(hash) if !hash.is_empty()) {
        eprintln!("WARN: expect_sha256 is ignored in v0; no hash is claimed as verified");
    }

    std::env::set_var("RTC_CONFIG", &config_abs);
    let log_dir = config::expand_env(
        cfg.get("layer", "log_dir")
            .unwrap_or("%LOCALAPPDATA%/rtc/logs"),
    );
    std::fs::create_dir_all(&log_dir)
        .map_err(|e| format!("log directory {log_dir}: {e}"))?;

    let exe_w = wide(&exe);
    let mut command = wide(&format!("\"{exe}\" {}", cfg.get("target", "args").unwrap_or("")));
    let cwd_w = wide(&cwd);

    let (env_block, process_flags) = match cfg.get("layer", "proxy_dir") {
        Some(dir) if !dir.is_empty() => {
            let dir = Path::new(dir);
            let mut proxy_files: Vec<String> = cfg
                .section("proxy")
                .filter(|(key, _)| *key != "modules")
                .map(|(_, value)| value.to_string())
                .collect();
            if proxy_files.is_empty() {
                for name in cfg
                    .get("proxy", "modules")
                    .unwrap_or("")
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    proxy_files.push(format!("{name}.dll"));
                }
            }
            proxy_files.sort();
            proxy_files.dedup();
            for line in child_env::preflight(dir, &proxy_files)? {
                println!("{line}");
            }
            let block = child_env::proxy_env_block(dir, Some(Path::new(&cwd)))?;
            (Some(block), CREATE_SUSPENDED | child_env::CREATE_UNICODE_ENVIRONMENT)
        }
        _ => (None, CREATE_SUSPENDED),
    };
    let env_ptr = env_block
        .as_ref()
        .map(|block| block.as_ptr() as *const c_void)
        .unwrap_or(null());

    unsafe {
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        let mut process: PROCESS_INFORMATION = std::mem::zeroed();
        let created = CreateProcessW(
            exe_w.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            process_flags,
            env_ptr,
            if cwd.is_empty() { null() } else { cwd_w.as_ptr() },
            &startup,
            &mut process,
        );
        if created == 0 {
            return Err(format!("CreateProcessW failed (err {})", GetLastError()));
        }
        println!("target pid {}", process.dwProcessId);

        if let Err(error) = inject_at_entry(&process, &dll_path, timeout_ms) {
            TerminateProcess(process.hProcess, 1);
            CloseHandle(process.hThread);
            CloseHandle(process.hProcess);
            return Err(error);
        }

        let wait = WaitForSingleObject(process.hProcess, INFINITE);
        if wait != WAIT_OBJECT_0 {
            CloseHandle(process.hThread);
            CloseHandle(process.hProcess);
            return Err("waiting for target process failed".into());
        }
        let mut exit_code = 0u32;
        let got_exit_code = GetExitCodeProcess(process.hProcess, &mut exit_code);
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        if got_exit_code == 0 {
            return Err(format!("GetExitCodeProcess failed (err {})", GetLastError()));
        }
        Ok(exit_code as i32)
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("rtc-launcher: {error}");
            std::process::exit(2);
        }
    }
}