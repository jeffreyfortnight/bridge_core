//! typed_cred.rs — `DStorageGetFactory` (module alias `cred_x`).
//!
//! MEASURED (run pid 29236, P-0007): the image calls this as
//! `HRESULT DStorageGetFactory(const GUID* iid, void** out)` with
//! `out = IMG+0x78f5e78` (`.data` BSS) and `iid = IMG+0x62fc7d8`.
//! The GUID read there is `{62959D11-D45F-4884-A0A3-F7862EA243AE}` = `IDStorageFactoryX2`.
//! The image then does `test rcx,rcx; je int3` on the out-pointer — it does not branch on
//! the HRESULT. Returning a failure cannot unblock it (A/B proven: 0x0 and 0x80004001 give
//! the same fault).
//!
//! This module therefore offers an **opt-in** object. Default is OFF and the export behaves
//! exactly like the P-0007 stub (E_NOTIMPL, out untouched) — no fabrication by default.
//!
//!   RTC_CRED_FACTORY=off     default. E_NOTIMPL, nothing written.
//!   RTC_CRED_FACTORY=object  DIAG-ONLY. S_OK + a static object whose method table is
//!                            logged slot by slot. It is NOT a storage factory: the three
//!                            slots that must create real objects return E_NOTIMPL, the
//!                            hint-only slots (affinity, debug flags, staging size, stats)
//!                            are honest no-ops and say so in the trace.
//!
//! Method order below is REPORTED from a working third-party layer (PRECEDENT), not read
//! from this image's headers: `0x18 CreateQueue`, `0x20 OpenFile`, `0x28 CreateStatusArray`,
//! `0x30 SetCpuAffinity`, `0x38 SetDebugFlags`, `0x40 SetStagingBufferSize`, `0x48 GetStats`,
//! `0x50 CreateQueue1`. Every call is logged with its offset, so a wrong guess is visible
//! in the trace rather than silently wrong.
//!
//! Rollback: `RTC_CRED_FACTORY=off`, or remove `typed=` from `exports/cred_x.txt`.

#![allow(non_snake_case)]

use core::ffi::c_void;
use std::ffi::c_void as cvoid;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::Mutex;

// ---------------------------------------------------------------- HRESULT
const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

// ---------------------------------------------------------------- GUID (PRECEDENT: guiddef.h layout)
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

impl Guid {
    const fn new(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        Guid { d1, d2, d3, d4 }
    }
    fn text(&self) -> String {
        format!(
            "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            self.d1,
            self.d2,
            self.d3,
            self.d4[0],
            self.d4[1],
            self.d4[2],
            self.d4[3],
            self.d4[4],
            self.d4[5],
            self.d4[6],
            self.d4[7]
        )
    }
}

/// `IDStorageFactoryX2` — MEASURED: this is the GUID the image passes.
const FACTORY_X2: Guid = Guid::new(0x6295_9d11, 0xd45f, 0x4884, [0xa0, 0xa3, 0xf7, 0x86, 0x2e, 0xa2, 0x43, 0xae]);
/// `IDStorageFactoryX` and `IDStorageFactoryX1` — REPORTED (third-party layer): older titles
/// ask for these and their slots are a prefix of ours.
const FACTORY_X: Guid = Guid::new(0xfb3b_54ac, 0xbf82, 0x463a, [0xb7, 0x77, 0x73, 0x19, 0x58, 0x37, 0x86, 0x4d]);
const FACTORY_X1: Guid = Guid::new(0xc74c_2a5b, 0x1e43, 0x46a5, [0xa2, 0x24, 0x91, 0x16, 0x35, 0x8e, 0x11, 0x18]);
const IUNKNOWN: Guid = Guid::new(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);

fn known_iid(g: &Guid) -> &'static str {
    if *g == FACTORY_X2 {
        "IDStorageFactoryX2"
    } else if *g == FACTORY_X {
        "IDStorageFactoryX"
    } else if *g == FACTORY_X1 {
        "IDStorageFactoryX1"
    } else if *g == IUNKNOWN {
        "IUnknown"
    } else {
        "UNKNOWN"
    }
}

// ---------------------------------------------------------------- mode
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Object,
}

fn mode() -> Mode {
    match std::env::var("RTC_CRED_FACTORY").as_deref() {
        Ok("object") => Mode::Object,
        _ => Mode::Off,
    }
}

// ---------------------------------------------------------------- trace sink (same file as the other typed modules)
static SINK: Mutex<Option<File>> = Mutex::new(None);

fn trace(line: &str) {
    let mut g = SINK.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let path = match std::env::var_os("RTC_TYPED_TRACE") {
            Some(p) => std::path::PathBuf::from(p),
            None => std::env::temp_dir().join(format!("rtc-typed-{}.log", std::process::id())),
        };
        *g = OpenOptions::new().create(true).append(true).open(path).ok();
    }
    if let Some(f) = g.as_mut() {
        let _ = f.write_all(format!("{line}\n").as_bytes());
    }
}

// ---------------------------------------------------------------- guarded reads
#[cfg(windows)]
#[repr(C)]
struct Mbi {
    base: usize,
    alloc_base: usize,
    alloc_prot: u32,
    partition: u16,
    _p1: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    ty: u32,
    _p2: u32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualQuery(addr: *const c_void, out: *mut Mbi, len: usize) -> usize;
}

#[cfg(windows)]
const _: () = assert!(core::mem::size_of::<Mbi>() == 48);

fn readable_len(addr: usize, want: usize) -> usize {
    if addr == 0 || want == 0 {
        return 0;
    }
    let mut got = 0usize;
    let mut cur = addr;
    while got < want {
        let mut m: Mbi = unsafe { core::mem::zeroed() };
        let r = unsafe { VirtualQuery(cur as *const c_void, &mut m, core::mem::size_of::<Mbi>()) };
        if r == 0 {
            break;
        }
        let readable = m.state == 0x1000 && (m.protect & 0x101) == 0 && (m.protect & 0xEE) != 0;
        if !readable {
            break;
        }
        let end = m.base.saturating_add(m.region_size);
        if end <= cur {
            break;
        }
        let take = (want - got).min(end - cur);
        got += take;
        cur = cur.saturating_add(take);
    }
    got
}

fn guid_at(p: *const Guid) -> Option<Guid> {
    if p.is_null() || readable_len(p as usize, 16) < 16 {
        return None;
    }
    Some(unsafe { core::ptr::read_unaligned(p) })
}

/// Best-effort UTF-16 read for a path argument. Never trusts the pointer.
fn wide_at(p: *const u16, max: usize) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let bytes = readable_len(p as usize, max * 2);
    if bytes < 2 {
        return None;
    }
    let n = bytes / 2;
    let mut v = Vec::with_capacity(n);
    for i in 0..n {
        let c = unsafe { core::ptr::read_unaligned(p.add(i)) };
        if c == 0 {
            break;
        }
        v.push(c);
    }
    if v.is_empty() {
        return None;
    }
    Some(String::from_utf16_lossy(&v))
}

fn hex(v: usize) -> String {
    format!("{v:#x}")
}

// ---------------------------------------------------------------- method table
type SlotPtr = *const ();

static SLOT_CALLS: [AtomicU32; 16] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
static REFS: AtomicU32 = AtomicU32::new(1);

fn bump(idx: usize) -> u32 {
    SLOT_CALLS[idx].fetch_add(1, SeqCst) + 1
}

fn note(idx: usize, offset: &str, what: &str) {
    let n = bump(idx);
    if n <= 64 {
        trace(&format!("CRED factory {offset} {what} #{n}"));
    }
}

unsafe extern "system" fn qi(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let g = guid_at(iid);
    let name = g.map(|x| format!("{} [{}]", x.text(), known_iid(&x))).unwrap_or_else(|| "unreadable".into());
    let accept = matches!(g, Some(x) if x == FACTORY_X2 || x == FACTORY_X || x == FACTORY_X1 || x == IUNKNOWN);
    note(0, "0x00", &format!("QueryInterface iid={name} -> {}", if accept { "S_OK" } else { "E_NOINTERFACE" }));
    if !out.is_null() && readable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, if accept { this } else { core::ptr::null_mut() }) };
    }
    if accept {
        REFS.fetch_add(1, SeqCst);
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn addref(_this: *mut c_void) -> u32 {
    REFS.fetch_add(1, SeqCst) + 1
}

unsafe extern "system" fn release(_this: *mut c_void) -> u32 {
    // Static object: saturating, never freed.
    let mut cur = REFS.load(SeqCst);
    loop {
        let new = cur.saturating_sub(1).max(1);
        match REFS.compare_exchange(cur, new, SeqCst, SeqCst) {
            Ok(_) => return new,
            Err(v) => cur = v,
        }
    }
}

unsafe extern "system" fn create_queue(
    _this: *mut c_void,
    desc: *const c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let name = guid_at(iid).map(|g| format!("{} [{}]", g.text(), known_iid(&g))).unwrap_or_else(|| "unreadable".into());
    note(3, "0x18", &format!("CreateQueue desc={} iid={name} -> E_NOTIMPL (no queue object)", hex(desc as usize)));
    if !out.is_null() && readable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, core::ptr::null_mut()) };
    }
    E_NOTIMPL
}

unsafe extern "system" fn open_file(
    _this: *mut c_void,
    path: *const u16,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let name = guid_at(iid).map(|g| format!("{} [{}]", g.text(), known_iid(&g))).unwrap_or_else(|| "unreadable".into());
    let p = wide_at(path, 260).unwrap_or_else(|| format!("unreadable({})", hex(path as usize)));

    if mode() != Mode::Object {
        note(4, "0x20", &format!("OpenFile path=\"{p}\" iid={name} -> E_NOTIMPL (mode off)"));
        if !out.is_null() && readable_len(out as usize, 8) >= 8 {
            unsafe { core::ptr::write(out, core::ptr::null_mut()) };
        }
        return E_NOTIMPL;
    }

    // Real file, real handle. No fabricated content: if the image cannot open it, it gets the
    // Win32 error as an HRESULT, exactly as the console API would report it.
    let handle = unsafe { CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, core::ptr::null(), OPEN_EXISTING, 0, core::ptr::null_mut()) };
    if handle as usize == usize::MAX || handle.is_null() {
        let gle = unsafe { GetLastError() };
        let hr = (0x8007_0000u32 | (gle & 0xFFFF)) as i32;
        note(4, "0x20", &format!("OpenFile path=\"{p}\" iid={name} -> FAILED gle={gle} hr={hr:#010x}"));
        if !out.is_null() && readable_len(out as usize, 8) >= 8 {
            unsafe { core::ptr::write(out, core::ptr::null_mut()) };
        }
        return hr;
    }

    let obj = FileInstance::create(handle);
    if !out.is_null() && readable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, obj.cast()) };
        note(4, "0x20", &format!("OpenFile path=\"{p}\" iid={name} handle={:#x} obj={:#x} -> S_OK", handle as usize, obj as usize));
        S_OK
    } else {
        unsafe { CloseHandle(handle) };
        note(4, "0x20", &format!("OpenFile path=\"{p}\" iid={name} -> E_INVALIDARG (out not writable)"));
        E_INVALIDARG
    }
}

unsafe extern "system" fn create_status_array(
    _this: *mut c_void,
    capacity: u32,
    name_ptr: *const u8,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let name = guid_at(iid).map(|g| format!("{} [{}]", g.text(), known_iid(&g))).unwrap_or_else(|| "unreadable".into());
    note(5, "0x28", &format!("CreateStatusArray capacity={capacity} name={} iid={name} -> E_NOTIMPL", hex(name_ptr as usize)));
    if !out.is_null() && readable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, core::ptr::null_mut()) };
    }
    E_NOTIMPL
}

unsafe extern "system" fn set_cpu_affinity(_this: *mut c_void, affinity: u64) -> i32 {
    // Honest no-op: the hint is accepted and deliberately not applied.
    note(6, "0x30", &format!("SetCpuAffinity affinity={affinity:#x} -> S_OK (hint not applied)"));
    S_OK
}

unsafe extern "system" fn set_debug_flags(_this: *mut c_void, flags: u32) {
    note(7, "0x38", &format!("SetDebugFlags flags={flags:#x} -> void (not applied)"));
}

unsafe extern "system" fn set_staging_buffer_size(_this: *mut c_void, size: u32) -> i32 {
    note(8, "0x40", &format!("SetStagingBufferSize size={size} -> S_OK (hint not applied)"));
    S_OK
}

unsafe extern "system" fn get_stats(_this: *mut c_void, out: *mut u8) {
    // Declared "hint only" in the module header. The size of
    // D3D12XBOX_STORAGE_FACTORY_STATS is not measured here, so writing a guessed 0x100 bytes
    // would zero whatever follows the caller's struct. Leave the buffer untouched and say so.
    if !out.is_null() {
        note(9, "0x48", &format!("GetStats out={} -> void (layout UNKNOWN; out untouched)", hex(out as usize)));
    } else {
        note(9, "0x48", "GetStats out=null -> void");
    }
}

unsafe extern "system" fn create_queue1(
    _this: *mut c_void,
    desc: *const c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let name = guid_at(iid).map(|g| format!("{} [{}]", g.text(), known_iid(&g))).unwrap_or_else(|| "unreadable".into());
    note(10, "0x50", &format!("CreateQueue1 desc={} iid={name} -> E_NOTIMPL (no queue object)", hex(desc as usize)));
    if !out.is_null() && readable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, core::ptr::null_mut()) };
    }
    E_NOTIMPL
}

unsafe extern "system" fn missing<const N: usize>(_this: *mut c_void) -> usize {
    note(N, "0x??", "unmapped slot touched -> E_NOTIMPL");
    E_NOTIMPL as u32 as usize
}

#[repr(C)]
struct Vtbl {
    slots: [SlotPtr; 16],
}
unsafe impl Sync for Vtbl {}

#[repr(C)]
struct FactoryObject {
    vtbl: *const Vtbl,
}
unsafe impl Sync for FactoryObject {}

static VTBL: Vtbl = Vtbl {
    slots: [
        qi as SlotPtr,
        addref as SlotPtr,
        release as SlotPtr,
        create_queue as SlotPtr,
        open_file as SlotPtr,
        create_status_array as SlotPtr,
        set_cpu_affinity as SlotPtr,
        set_debug_flags as SlotPtr,
        set_staging_buffer_size as SlotPtr,
        get_stats as SlotPtr,
        create_queue1 as SlotPtr,
        missing::<11> as SlotPtr,
        missing::<12> as SlotPtr,
        missing::<13> as SlotPtr,
        missing::<14> as SlotPtr,
        missing::<15> as SlotPtr,
    ],
};

static OBJECT: FactoryObject = FactoryObject { vtbl: &VTBL };

// ---------------------------------------------------------------- file object
// MEASURED (run pid 11372): after the archive became visible the image called
// `0x20 OpenFile("G:\appdata0.rpf", iid={43704F9F-27C6-4A9F-8815-D16527894DF4})`.
// Slot order REPORTED from the working third-party layer: 0x18 Close, 0x20 GetHandle.
// Only those two are implemented; everything else says E_NOTIMPL.

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const OPEN_EXISTING: u32 = 3;
const DUPLICATE_SAME_ACCESS: u32 = 0x0000_0002;

/// The interface the image asked for when opening a file.
const FILE_IID: Guid = Guid::new(0x4370_4f9f, 0x27c6, 0x4a9f, [0x88, 0x15, 0xd1, 0x65, 0x27, 0x89, 0x4d, 0xf4]);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: *const c_void,
        creation: u32,
        flags: u32,
        tmpl: *mut c_void,
    ) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn DuplicateHandle(
        src: *mut c_void,
        h: *mut c_void,
        dst: *mut c_void,
        out: *mut *mut c_void,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetLastError() -> u32;
}

#[repr(C)]
struct FileVtbl {
    slots: [SlotPtr; 12],
}
unsafe impl Sync for FileVtbl {}

#[repr(C)]
struct FileInstance {
    vtbl: *const FileVtbl,
    refs: AtomicU32,
    handle: *mut c_void,
    closed: AtomicU32,
}

impl FileInstance {
    fn create(handle: *mut c_void) -> *mut FileInstance {
        let b = Box::new(FileInstance {
            vtbl: &FILE_VTBL,
            refs: AtomicU32::new(1),
            handle,
            closed: AtomicU32::new(0),
        });
        Box::into_raw(b)
    }
}

unsafe extern "system" fn f_qi(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let g = guid_at(iid);
    let accept = matches!(g, Some(x) if x == FILE_IID || x == IUNKNOWN);
    let name = g.map(|x| format!("{} [{}]", x.text(), known_iid(&x))).unwrap_or_else(|| "unreadable".into());
    note(4, "0x20/qi", &format!("File::QueryInterface iid={name} -> {}", if accept { "S_OK" } else { "E_NOINTERFACE" }));
    if !out.is_null() && readable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, if accept { this } else { core::ptr::null_mut() }) };
    }
    if accept {
        unsafe { (*(this as *const FileInstance)).refs.fetch_add(1, SeqCst) };
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn f_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *const FileInstance)).refs.fetch_add(1, SeqCst) + 1 }
}

unsafe extern "system" fn f_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let inst = this as *mut FileInstance;
    let left = unsafe { (*inst).refs.fetch_sub(1, SeqCst) } - 1;
    if left == 0 {
        unsafe {
            let h = (*inst).handle;
            if !h.is_null() && h as usize != usize::MAX {
                CloseHandle(h);
            }
            drop(Box::from_raw(inst));
        }
    }
    left
}

unsafe extern "system" fn f_close(this: *mut c_void) {
    // The title may not use the file in requests after this. The handle itself stays until
    // the last reference goes, so an in-flight read cannot be pulled out from under us.
    if this.is_null() {
        return;
    }
    unsafe { (*(this as *const FileInstance)).closed.store(1, SeqCst) };
    note(4, "0x20/close", "File::Close");
}

unsafe extern "system" fn f_get_handle(this: *mut c_void) -> *mut c_void {
    if this.is_null() {
        return core::ptr::null_mut();
    }
    let inst = this as *const FileInstance;
    let mut dup: *mut c_void = core::ptr::null_mut();
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            (*inst).handle,
            GetCurrentProcess(),
            &mut dup,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    let gle = if ok == 0 { unsafe { GetLastError() } } else { 0 };
    note(4, "0x20/handle", &format!("File::GetHandle ok={ok} dup={:#x} gle={gle}", dup as usize));
    dup
}

unsafe extern "system" fn f_missing<const N: usize>(_this: *mut c_void) -> usize {
    note(4, "0x20/??", &format!("File slot {N} touched -> E_NOTIMPL"));
    E_NOTIMPL as u32 as usize
}

static FILE_VTBL: FileVtbl = FileVtbl {
    slots: [
        f_qi as SlotPtr,
        f_addref as SlotPtr,
        f_release as SlotPtr,
        f_close as SlotPtr,
        f_get_handle as SlotPtr,
        f_missing::<5> as SlotPtr,
        f_missing::<6> as SlotPtr,
        f_missing::<7> as SlotPtr,
        f_missing::<8> as SlotPtr,
        f_missing::<9> as SlotPtr,
        f_missing::<10> as SlotPtr,
        f_missing::<11> as SlotPtr,
    ],
};

// ---------------------------------------------------------------- exported wrapper
/// Exported as `DStorageGetFactory` via `typed=rtc_typed_dstorage_get_factory` in
/// `exports/cred_x.txt`. Two real arguments; no stack arguments.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_dstorage_get_factory(iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let m = mode();
    let g = guid_at(iid);
    let iid_txt = g.map(|x| format!("{} [{}]", x.text(), known_iid(&x))).unwrap_or_else(|| format!("unreadable({})", hex(iid as usize)));
    let out_ok = !out.is_null() && readable_len(out as usize, 8) >= 8;
    let before: usize = if out_ok { unsafe { core::ptr::read_unaligned(out as *const usize) } } else { 0 };

    let hr = match m {
        Mode::Off => {
            // Identical to the P-0007 stub: honest failure, out untouched.
            E_NOTIMPL
        }
        Mode::Object => {
            if !out_ok {
                E_INVALIDARG
            } else {
                match g {
                    Some(x) if x == FACTORY_X2 || x == FACTORY_X || x == FACTORY_X1 => {
                        unsafe { core::ptr::write(out, core::ptr::from_ref(&OBJECT).cast_mut().cast()) };
                        S_OK
                    }
                    _ => {
                        unsafe { core::ptr::write(out, core::ptr::null_mut()) };
                        E_NOINTERFACE
                    }
                }
            }
        }
    };

    let after: usize = if out_ok { unsafe { core::ptr::read_unaligned(out as *const usize) } } else { 0 };
    trace(&format!(
        "CRED DStorageGetFactory iid={iid_txt} out={} out_ok={out_ok} before={before:#x} after={after:#x} \
         mode={m:?} hr={:#010x}",
        hex(out as usize),
        hr as u32
    ));
    hr
}

/// Keeps `cvoid` referenced on non-Windows builds where the FFI block is absent.
#[allow(dead_code)]
fn _unused(_: *mut cvoid) {}
