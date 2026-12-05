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
//!   RTC_CRED_FACTORY=object  S_OK + a static factory whose method table is logged slot by
//!                            slot. `OpenFile` opens the real file; `CreateStatusArray` and
//!                            `CreateQueue1` create real objects (P-0039). The queue executes
//!                            requests on `Submit` with Win32 `ReadFile` in enqueue order; it
//!                            refuses decompression/swizzle/physical-page requests with an
//!                            honest error instead of writing bytes it cannot produce.
//!
//! Method order is MEASURED-verified against the GDKX header
//! `Microsoft GDK/261000/xbox/include/gen9/dstorage_xs.h`: `0x18 CreateQueue`,
//! `0x20 OpenFile`, `0x28 CreateStatusArray`, `0x30 SetCpuAffinity`, `0x38 SetDebugFlags`,
//! `0x40 SetStagingBufferSize`, `0x48 GetStats` (X1), `0x50 CreateQueue1` (X2).
//! Queue order (dstorage_xs.h): `0x18 EnqueueRequest`, `0x20 EnqueueStatus`,
//! `0x28 EnqueueSignal`, `0x30 Submit`, `0x38 CancelRequestsWithTag`, `0x40 Close`,
//! `0x48 GetErrorEvent`, `0x50 RetrieveErrorRecord`, `0x58 Query`, `0x60 EnqueueSetEvent`
//! (X1), `0x68 Query1` (X2). The image asks for `IDStorageQueueX1`
//! {3C02CB0C-C050-4195-99A1-A1CE94BA33C5} — MEASURED in the trace, P-0039.
//!
//! `DSTORAGE_QUEUE_DESC1` (0x20 bytes) is MEASURED from the image code at
//! `IMG+0x28c9583..0x28c95bc`: SourceType @0x00, Capacity @0x08, Priority @0x0A, Name @0x10,
//! Options @0x18 (the image passes 1 = auto-submit disabled).
//!
//! Rollback: `RTC_CRED_FACTORY=off`, or remove `typed=` from `exports/cred_x.txt`.

#![allow(non_snake_case)]

use core::ffi::c_void;
use std::ffi::c_void as cvoid;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::*};
use std::sync::Mutex;

// ---------------------------------------------------------------- HRESULT
const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_PENDING: i32 = 0x8000_000A_u32 as i32;
// dstorageerr_win32.h / dstorage_xs.h, REPORTED (GDKX 261000 headers)
const E_DSTORAGE_END_OF_FILE: i32 = 0x8924_0007_u32 as i32;
const E_DSTORAGE_ACCESS_VIOLATION: i32 = 0x8924_0009_u32 as i32;
const E_DSTORAGE_FILE_NOT_OPEN: i32 = 0x8924_000B_u32 as i32;
const E_DSTORAGE_QUEUE_CLOSED: i32 = 0x8924_0010_u32 as i32;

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
/// MEASURED 2026-12-05: the image's `CreateQueue1` passes this IID (`IMG+0x62fc7f8`).
const QUEUE_X1: Guid = Guid::new(0x3c02_cb0c, 0xc050, 0x4195, [0x99, 0xa1, 0xa1, 0xce, 0x94, 0xba, 0x33, 0xc5]);
/// dstorage_xs.h, REPORTED (GDKX 261000): the base queue and X2 revisions.
const QUEUE_X: Guid = Guid::new(0xa3f6_649a, 0x8c2c, 0x4b3a, [0x8b, 0x6e, 0x10, 0x18, 0x6a, 0x04, 0xb9, 0xbc]);
const QUEUE_X2: Guid = Guid::new(0x3af5_c948, 0x6297, 0x426c, [0xbf, 0xfc, 0x8f, 0x18, 0x95, 0x9f, 0xb8, 0x7b]);
/// MEASURED in the trace: `CreateStatusArray` iid.
const STATUS_IID: Guid = Guid::new(0xcd66_d752, 0x2786, 0x44f7, [0x90, 0x70, 0xe2, 0xa6, 0xfd, 0xad, 0x3f, 0x1b]);
const IUNKNOWN: Guid = Guid::new(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);

fn known_iid(g: &Guid) -> &'static str {
    if *g == FACTORY_X2 {
        "IDStorageFactoryX2"
    } else if *g == FACTORY_X {
        "IDStorageFactoryX"
    } else if *g == FACTORY_X1 {
        "IDStorageFactoryX1"
    } else if *g == QUEUE_X1 {
        "IDStorageQueueX1"
    } else if *g == QUEUE_X {
        "IDStorageQueueX"
    } else if *g == QUEUE_X2 {
        "IDStorageQueueX2"
    } else if *g == STATUS_IID {
        "IDStorageStatusArrayX"
    } else if *g == FILE_IID {
        "IDStorageFileX"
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

/// See `typed_common::writable_protect`; duplicated because this module is built without
/// `typed_common` (one cdylib per module, no cross-module statics).
fn writable_protect(protect: u32) -> bool {
    protect & 0x101 == 0 && protect & 0xCC != 0
}

fn writable_len(addr: usize, want: usize) -> usize {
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
        if m.state != 0x1000 || !writable_protect(m.protect) {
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
    let d = QueueDesc::read(desc);
    let text = d.map(|x| x.text()).unwrap_or_else(|| format!("unreadable({})", hex(desc as usize)));
    if mode() != Mode::Object {
        note(3, "0x18", &format!("CreateQueue desc={text} iid={name} -> E_NOTIMPL (mode off)"));
        write_out(out, core::ptr::null_mut());
        return E_NOTIMPL;
    }
    match d {
        None => {
            note(3, "0x18", &format!("CreateQueue desc={text} iid={name} -> E_INVALIDARG (desc unreadable)"));
            write_out(out, core::ptr::null_mut());
            E_INVALIDARG
        }
        Some(d) => make_queue(3, "0x18", d, None, &name, iid, out),
    }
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
    let obj_name = cstr_at(name_ptr as usize, 64).unwrap_or_else(|| format!("({})", hex(name_ptr as usize)));
    if mode() != Mode::Object {
        note(5, "0x28", &format!("CreateStatusArray capacity={capacity} name=\"{obj_name}\" iid={name} -> E_NOTIMPL (mode off)"));
        write_out(out, core::ptr::null_mut());
        return E_NOTIMPL;
    }
    if capacity == 0 {
        note(5, "0x28", &format!("CreateStatusArray capacity=0 name=\"{obj_name}\" iid={name} -> E_INVALIDARG"));
        write_out(out, core::ptr::null_mut());
        return E_INVALIDARG;
    }
    if !iid_accepts(iid, &[STATUS_IID]) {
        note(5, "0x28", &format!("CreateStatusArray capacity={capacity} name=\"{obj_name}\" iid={name} -> E_NOINTERFACE"));
        write_out(out, core::ptr::null_mut());
        return E_NOINTERFACE;
    }
    if !out_writable(out) {
        note(5, "0x28", &format!("CreateStatusArray capacity={capacity} name=\"{obj_name}\" iid={name} -> E_INVALIDARG (out not writable)"));
        return E_INVALIDARG;
    }
    let obj = StatusArray::create(capacity);
    write_out(out, obj.cast());
    note(5, "0x28", &format!("CreateStatusArray capacity={capacity} name=\"{obj_name}\" iid={name} obj={obj:p} -> S_OK"));
    S_OK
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
    let d = QueueDesc1::read(desc);
    let text = d.map(|x| x.text()).unwrap_or_else(|| format!("unreadable({})", hex(desc as usize)));
    if mode() != Mode::Object {
        note(10, "0x50", &format!("CreateQueue1 desc={text} iid={name} -> E_NOTIMPL (mode off)"));
        write_out(out, core::ptr::null_mut());
        return E_NOTIMPL;
    }
    match d {
        None => {
            note(10, "0x50", &format!("CreateQueue1 desc={text} iid={name} -> E_INVALIDARG (desc unreadable)"));
            write_out(out, core::ptr::null_mut());
            E_INVALIDARG
        }
        Some(d) => make_queue(10, "0x50", d.head, Some(d.options), &name, iid, out),
    }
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

// ---------------------------------------------------------------- out-params, IIDs, strings
fn out_writable(out: *mut *mut c_void) -> bool {
    !out.is_null() && writable_len(out as usize, 8) >= 8
}

fn write_out(out: *mut *mut c_void, v: *mut c_void) {
    if out_writable(out) {
        unsafe { core::ptr::write(out, v) };
    }
}

fn iid_accepts(iid: *const Guid, allowed: &[Guid]) -> bool {
    match guid_at(iid) {
        Some(g) => g == IUNKNOWN || allowed.iter().any(|a| *a == g),
        None => false,
    }
}

fn cstr_at(p: usize, max: usize) -> Option<String> {
    if p == 0 {
        return None;
    }
    let n = readable_len(p, max);
    if n == 0 {
        return None;
    }
    let mut v = Vec::new();
    for i in 0..n {
        let c = unsafe { core::ptr::read_unaligned((p + i) as *const u8) };
        if c == 0 {
            break;
        }
        v.push(c);
    }
    if v.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&v).into_owned())
    }
}

// ---------------------------------------------------------------- DSTORAGE_QUEUE_DESC / DESC1
/// `DSTORAGE_QUEUE_DESC`, dstorage_xs.h: 0x18 bytes (REPORTED: GDKX 261000 header).
#[repr(C)]
#[derive(Clone, Copy)]
struct QueueDesc {
    source_type: u64,
    capacity: u16,
    priority: i8,
    _pad: [u8; 5],
    name: usize,
}
const _: () = assert!(core::mem::size_of::<QueueDesc>() == 0x18);

/// `DSTORAGE_QUEUE_DESC1` = DESC + `DSTORAGE_QUEUE_OPTIONS` (UINT64), 0x20 bytes.
/// MEASURED: the image writes exactly these five fields at `IMG+0x28c9583..0x28c95bc`.
#[repr(C)]
#[derive(Clone, Copy)]
struct QueueDesc1 {
    head: QueueDesc,
    options: u64,
}
const _: () = assert!(core::mem::size_of::<QueueDesc1>() == 0x20);

impl QueueDesc {
    fn read(p: *const c_void) -> Option<Self> {
        if p.is_null() || readable_len(p as usize, 0x18) < 0x18 {
            return None;
        }
        Some(unsafe { core::ptr::read_unaligned(p as *const QueueDesc) })
    }
    fn from_bytes(b: &[u8; 0x18]) -> Self {
        unsafe { core::ptr::read_unaligned(b.as_ptr() as *const QueueDesc) }
    }
    fn text(&self) -> String {
        format!(
            "source={} capacity={} priority={} name={}",
            self.source_type,
            self.capacity,
            self.priority,
            cstr_at(self.name, 64).unwrap_or_else(|| format!("{:#x}", self.name))
        )
    }
}

impl QueueDesc1 {
    fn read(p: *const c_void) -> Option<Self> {
        if p.is_null() || readable_len(p as usize, 0x20) < 0x20 {
            return None;
        }
        Some(unsafe { core::ptr::read_unaligned(p as *const QueueDesc1) })
    }
    fn from_bytes(b: &[u8; 0x20]) -> Self {
        unsafe { core::ptr::read_unaligned(b.as_ptr() as *const QueueDesc1) }
    }
    fn text(&self) -> String {
        format!("{} options={:#x}", self.head.text(), self.options)
    }
}

// ---------------------------------------------------------------- DSTORAGE_REQUEST
/// The console request (dstorage_xs.h, 0x48 bytes). The destination union is 0x10 bytes because
/// of `{ PULONG_PTR; UINT16; }`, so `DestinationSize` sits at 0x18, not 0x10.
#[repr(C)]
#[derive(Clone, Copy)]
struct DestUnion {
    ptr: usize,
    page_offset: u16,
    _pad: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ConsoleRequest {
    options: u64,
    dest: DestUnion,
    dest_size: u32,
    _pad0: u32,
    file: usize,
    file_offset: u64,
    source_size: u32,
    intermediate: u32,
    tag: u64,
    name: usize,
}
const _: () = assert!(core::mem::size_of::<ConsoleRequest>() == 0x48);

impl ConsoleRequest {
    fn from_bytes(b: &[u8; 0x48]) -> Self {
        unsafe { core::ptr::read_unaligned(b.as_ptr() as *const ConsoleRequest) }
    }
    fn read(p: *const c_void) -> Option<Self> {
        if p.is_null() || readable_len(p as usize, 0x48) < 0x48 {
            return None;
        }
        Some(unsafe { core::ptr::read_unaligned(p as *const ConsoleRequest) })
    }
    fn source_type(&self) -> u64 {
        (self.options >> 22) & 1
    }
    fn text(&self) -> String {
        format!(
            "options={:#x} dst={:#x} dst_size={:#x} file={:#x} off={:#x} src_size={:#x} tag={:#x}",
            self.options, self.dest.ptr, self.dest_size, self.file, self.file_offset, self.source_size, self.tag
        )
    }
}

// ---------------------------------------------------------------- IDStorageStatusArrayX
#[repr(C)]
struct StatusArray {
    vtbl: *const StatusVtbl,
    refs: AtomicU32,
    capacity: u32,
    entries: Box<[AtomicI32]>,
}

#[repr(C)]
struct StatusVtbl {
    slots: [SlotPtr; 5],
}
unsafe impl Sync for StatusVtbl {}

impl StatusArray {
    fn create(capacity: u32) -> *mut StatusArray {
        let entries: Vec<AtomicI32> = (0..capacity).map(|_| AtomicI32::new(E_PENDING)).collect();
        let b = Box::new(StatusArray {
            vtbl: &STATUS_VTBL,
            refs: AtomicU32::new(1),
            capacity,
            entries: entries.into_boxed_slice(),
        });
        Box::into_raw(b)
    }
    fn set(&self, index: u32, hr: i32) {
        if index < self.capacity {
            self.entries[index as usize].store(hr, SeqCst);
        } else {
            trace(&format!("CRED status array set index={index} >= capacity={} ignored", self.capacity));
        }
    }
}

unsafe extern "system" fn s_qi(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let g = guid_at(iid);
    let name = g.map(|x| format!("{} [{}]", x.text(), known_iid(&x))).unwrap_or_else(|| "unreadable".into());
    let accept = matches!(g, Some(x) if x == STATUS_IID || x == IUNKNOWN);
    if !out_writable(out) {
        return E_INVALIDARG;
    }
    write_out(out, if accept { this } else { core::ptr::null_mut() });
    if accept {
        unsafe { (*(this as *const StatusArray)).refs.fetch_add(1, SeqCst) };
        S_OK
    } else {
        trace(&format!("CRED status array QueryInterface iid={name} -> E_NOINTERFACE"));
        E_NOINTERFACE
    }
}

unsafe extern "system" fn s_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *const StatusArray)).refs.fetch_add(1, SeqCst) + 1 }
}

unsafe extern "system" fn s_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let inst = this as *mut StatusArray;
    let left = unsafe { (*inst).refs.fetch_sub(1, SeqCst) } - 1;
    if left == 0 {
        unsafe { drop(Box::from_raw(inst)) };
    }
    left
}

unsafe extern "system" fn s_is_complete(this: *mut c_void, index: u32) -> u8 {
    if this.is_null() {
        return 0;
    }
    let a = &*(this as *const StatusArray);
    if index >= a.capacity {
        trace(&format!("CRED status array IsComplete index={index} >= capacity={} -> false", a.capacity));
        return 0;
    }
    (a.entries[index as usize].load(SeqCst) != E_PENDING) as u8
}

unsafe extern "system" fn s_get_hresult(this: *mut c_void, index: u32) -> i32 {
    if this.is_null() {
        return E_INVALIDARG;
    }
    let a = &*(this as *const StatusArray);
    if index >= a.capacity {
        trace(&format!("CRED status array GetHResult index={index} >= capacity={} -> E_INVALIDARG", a.capacity));
        return E_INVALIDARG;
    }
    a.entries[index as usize].load(SeqCst)
}

static STATUS_VTBL: StatusVtbl = StatusVtbl {
    slots: [
        s_qi as SlotPtr,
        s_addref as SlotPtr,
        s_release as SlotPtr,
        s_is_complete as SlotPtr,
        s_get_hresult as SlotPtr,
    ],
};

// ---------------------------------------------------------------- IDStorageQueueX / X1 / X2
const Q_SLOT_QI: usize = 0;
const Q_SLOT_REQ: usize = 3;
const Q_SLOT_STATUS: usize = 4;
const Q_SLOT_SIGNAL: usize = 5;
const Q_SLOT_SUBMIT: usize = 6;
const Q_SLOT_CANCEL: usize = 7;
const Q_SLOT_CLOSE: usize = 8;
const Q_SLOT_EVENT: usize = 9;
const Q_SLOT_RECORD: usize = 10;
const Q_SLOT_QUERY: usize = 11;
const Q_SLOT_SETE: usize = 12;
const Q_SLOT_QUERY1: usize = 13;

static Q_CALLS: [AtomicU32; 14] = [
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

fn q_bump(idx: usize) -> u32 {
    Q_CALLS[idx].fetch_add(1, SeqCst) + 1
}

fn q_note(idx: usize, what: &str) {
    let n = q_bump(idx);
    if n <= 64 || n % 256 == 0 {
        trace(&format!("CRED queue {what} #{n}"));
    }
}

enum Entry {
    Request(ConsoleRequest),
    Status { array: *mut StatusArray, index: u32 },
    Signal { fence: *mut c_void, value: u64 },
    SetEvent { handle: *mut c_void },
}

struct QueueState {
    entries: Vec<Entry>,
    failures: u32,
}

#[repr(C)]
struct Queue {
    vtbl: *const QueueVtbl,
    refs: AtomicU32,
    closed: AtomicU32,
    desc: QueueDesc,
    options: u64,
    error_event: *mut c_void,
    state: Mutex<QueueState>,
}

#[repr(C)]
struct QueueVtbl {
    slots: [SlotPtr; 14],
}
unsafe impl Sync for QueueVtbl {}

impl Queue {
    fn create(desc: QueueDesc, options: u64) -> *mut Queue {
        let ev = unsafe { CreateEventW(core::ptr::null(), 0, 0, core::ptr::null()) };
        let b = Box::new(Queue {
            vtbl: &QUEUE_VTBL,
            refs: AtomicU32::new(1),
            closed: AtomicU32::new(0),
            desc,
            options,
            error_event: ev,
            state: Mutex::new(QueueState { entries: Vec::new(), failures: 0 }),
        });
        Box::into_raw(b)
    }
}

fn make_queue(
    note_idx: usize,
    off: &str,
    desc: QueueDesc,
    options: Option<u64>,
    iid_name: &str,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let options = options.unwrap_or(0);
    if desc.source_type > 1 {
        note(note_idx, off, &format!("CreateQueue desc={} options={options:#x} iid={iid_name} -> E_INVALIDARG (source type)", desc.text()));
        write_out(out, core::ptr::null_mut());
        return E_INVALIDARG;
    }
    if !iid_accepts(iid, &[QUEUE_X, QUEUE_X1, QUEUE_X2]) {
        note(note_idx, off, &format!("CreateQueue desc={} options={options:#x} iid={iid_name} -> E_NOINTERFACE", desc.text()));
        write_out(out, core::ptr::null_mut());
        return E_NOINTERFACE;
    }
    if !out_writable(out) {
        note(note_idx, off, &format!("CreateQueue desc={} options={options:#x} iid={iid_name} -> E_INVALIDARG (out not writable)", desc.text()));
        return E_INVALIDARG;
    }
    let obj = Queue::create(desc, options);
    write_out(out, obj.cast());
    note(
        note_idx,
        off,
        &format!(
            "CreateQueue desc={} options={options:#x} iid={iid_name} obj={obj:p} -> S_OK",
            desc.text()
        ),
    );
    S_OK
}

unsafe extern "system" fn q_qi(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let g = guid_at(iid);
    let name = g.map(|x| format!("{} [{}]", x.text(), known_iid(&x))).unwrap_or_else(|| "unreadable".into());
    let accept = matches!(g, Some(x) if x == QUEUE_X || x == QUEUE_X1 || x == QUEUE_X2 || x == IUNKNOWN);
    q_note(Q_SLOT_QI, &format!("QueryInterface iid={name} -> {}", if accept { "S_OK" } else { "E_NOINTERFACE" }));
    if !out_writable(out) {
        return E_INVALIDARG;
    }
    write_out(out, if accept { this } else { core::ptr::null_mut() });
    if accept {
        unsafe { (*(this as *const Queue)).refs.fetch_add(1, SeqCst) };
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn q_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *const Queue)).refs.fetch_add(1, SeqCst) + 1 }
}

unsafe extern "system" fn q_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let inst = this as *mut Queue;
    let left = unsafe { (*inst).refs.fetch_sub(1, SeqCst) } - 1;
    if left == 0 {
        unsafe {
            let ev = (*inst).error_event;
            if !ev.is_null() {
                CloseHandle(ev);
            }
            drop(Box::from_raw(inst));
        }
    }
    left
}

unsafe extern "system" fn q_enqueue_request(this: *mut c_void, request: *const c_void) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    let n = q_bump(Q_SLOT_REQ);
    let Some(req) = ConsoleRequest::read(request) else {
        if n <= 64 {
            trace(&format!("CRED queue EnqueueRequest #{n} request={} -> unreadable, dropped", hex(request as usize)));
        }
        return;
    };
    if n <= 64 || n % 256 == 0 {
        trace(&format!("CRED queue EnqueueRequest #{n} {}", req.text()));
    }
    let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
    st.entries.push(Entry::Request(req));
    let auto = q.options & 1 == 0;
    let cap = q.desc.capacity.max(1) as usize;
    let submit_now = auto && cap > 1 && st.entries.len() >= cap / 2;
    drop(st);
    if submit_now {
        q_submit(this);
    }
}

unsafe extern "system" fn q_enqueue_status(this: *mut c_void, array: *mut c_void, index: u32) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    q_note(Q_SLOT_STATUS, &format!("EnqueueStatus array={array:p} index={index}"));
    if array.is_null() || readable_len(array as usize, core::mem::size_of::<StatusArray>()) < core::mem::size_of::<StatusArray>() {
        trace("CRED queue EnqueueStatus -> array unreadable, entry dropped");
        return;
    }
    let sa = array as *const StatusArray;
    if unsafe { core::ptr::read_unaligned(core::ptr::addr_of!((*sa).vtbl)) } as usize
        != core::ptr::addr_of!(STATUS_VTBL) as usize
    {
        trace("CRED queue EnqueueStatus -> not our IDStorageStatusArrayX, entry dropped");
        return;
    }
    q.state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .push(Entry::Status { array: array as *mut StatusArray, index });
}

unsafe extern "system" fn q_enqueue_signal(this: *mut c_void, fence: *mut c_void, value: u64) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    q_note(Q_SLOT_SIGNAL, &format!("EnqueueSignal fence={fence:p} value={value:#x}"));
    q.state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .push(Entry::Signal { fence, value });
}

unsafe extern "system" fn q_submit(this: *mut c_void) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    if q.closed.load(SeqCst) != 0 {
        q_note(Q_SLOT_SUBMIT, "Submit on a closed queue -> ignored");
        return;
    }
    let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
    let entries: Vec<Entry> = st.entries.drain(..).collect();
    let count = entries.len();
    let mut first_error = S_OK;
    let mut any_error = S_OK;
    let mut failures = 0u32;
    for e in entries {
        match e {
            Entry::Request(r) => {
                let hr = execute_request(&r, q.desc.source_type);
                if hr != S_OK {
                    if first_error == S_OK {
                        first_error = hr;
                    }
                    if any_error == S_OK {
                        any_error = hr;
                    }
                    failures += 1;
                }
            }
            Entry::Status { array, index } => {
                if !array.is_null() {
                    unsafe { (*array).set(index, first_error) };
                }
                first_error = S_OK;
            }
            Entry::Signal { fence, value } => {
                unsafe { signal_fence(fence, value) };
                first_error = S_OK;
            }
            Entry::SetEvent { handle } => {
                if !handle.is_null() {
                    unsafe { SetEvent(handle) };
                }
            }
        }
    }
    if failures != 0 {
        st.failures = st.failures.saturating_add(failures);
        trace(&format!(
            "CRED queue Submit entries={count} failures={failures} first={any_error:#010x} total={} (error event not signalled: record layout not filled)",
            st.failures
        ));
    } else if count != 0 {
        trace(&format!("CRED queue Submit entries={count} failures=0"));
    }
}

unsafe extern "system" fn q_cancel(this: *mut c_void, mask: u64, value: u64) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
    let before = st.entries.len();
    st.entries.retain(|e| match e {
        Entry::Request(r) => (r.tag & mask) != value,
        _ => true,
    });
    let after = st.entries.len();
    q_note(Q_SLOT_CANCEL, &format!("CancelRequestsWithTag mask={mask:#x} value={value:#x} cancelled={}", before - after));
}

unsafe extern "system" fn q_close(this: *mut c_void) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    q.closed.store(1, SeqCst);
    let mut st = q.state.lock().unwrap_or_else(|e| e.into_inner());
    let dropped = st.entries.len();
    st.entries.clear();
    q_note(Q_SLOT_CLOSE, &format!("Close dropped={dropped} pending entries"));
}

unsafe extern "system" fn q_get_error_event(this: *mut c_void) -> *mut c_void {
    if this.is_null() {
        return core::ptr::null_mut();
    }
    q_note(Q_SLOT_EVENT, "GetErrorEvent");
    unsafe { (*(this as *const Queue)).error_event }
}

unsafe extern "system" fn q_retrieve_error_record(this: *mut c_void, record: *mut c_void) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    let failures = q.state.lock().unwrap_or_else(|e| e.into_inner()).failures;
    if !record.is_null() && writable_len(record as usize, 4) >= 4 {
        unsafe { core::ptr::write_unaligned(record as *mut u32, failures) };
    }
    q_note(
        Q_SLOT_RECORD,
        &format!("RetrieveErrorRecord record={record:p} failures={failures} (detail not filled: layout size UNKNOWN)"),
    );
}

unsafe extern "system" fn q_query(this: *mut c_void, info: *mut c_void) {
    if this.is_null() || info.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    if writable_len(info as usize, 0x1C) < 0x1C {
        q_note(Q_SLOT_QUERY, &format!("Query info={info:p} -> not writable, nothing written"));
        return;
    }
    let pending = q.state.lock().unwrap_or_else(|e| e.into_inner()).entries.len() as u16;
    let empty = q.desc.capacity.saturating_sub(pending.saturating_add(1));
    unsafe {
        core::ptr::write_unaligned(info as *mut QueueDesc, q.desc);
        core::ptr::write_unaligned((info as *mut u8).add(0x18) as *mut u16, empty);
        core::ptr::write_unaligned((info as *mut u8).add(0x1A) as *mut u16, 0);
    }
    q_note(Q_SLOT_QUERY, &format!("Query info={info:p} pending={pending} empty={empty}"));
}

unsafe extern "system" fn q_enqueue_set_event(this: *mut c_void, handle: *mut c_void) {
    if this.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    q_note(Q_SLOT_SETE, &format!("EnqueueSetEvent handle={handle:p}"));
    q.state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .push(Entry::SetEvent { handle });
}

unsafe extern "system" fn q_query1(this: *mut c_void, info: *mut c_void) {
    if this.is_null() || info.is_null() {
        return;
    }
    let q = &*(this as *const Queue);
    if writable_len(info as usize, 0x24) < 0x24 {
        q_note(Q_SLOT_QUERY1, &format!("Query1 info={info:p} -> not writable, nothing written"));
        return;
    }
    let pending = q.state.lock().unwrap_or_else(|e| e.into_inner()).entries.len() as u16;
    let empty = q.desc.capacity.saturating_sub(pending.saturating_add(1));
    unsafe {
        core::ptr::write_unaligned(info as *mut QueueDesc1, QueueDesc1 { head: q.desc, options: q.options });
        core::ptr::write_unaligned((info as *mut u8).add(0x20) as *mut u16, empty);
        core::ptr::write_unaligned((info as *mut u8).add(0x22) as *mut u16, 0);
    }
    q_note(Q_SLOT_QUERY1, &format!("Query1 info={info:p} pending={pending} empty={empty}"));
}

static QUEUE_VTBL: QueueVtbl = QueueVtbl {
    slots: [
        q_qi as SlotPtr,
        q_addref as SlotPtr,
        q_release as SlotPtr,
        q_enqueue_request as SlotPtr,
        q_enqueue_status as SlotPtr,
        q_enqueue_signal as SlotPtr,
        q_submit as SlotPtr,
        q_cancel as SlotPtr,
        q_close as SlotPtr,
        q_get_error_event as SlotPtr,
        q_retrieve_error_record as SlotPtr,
        q_query as SlotPtr,
        q_enqueue_set_event as SlotPtr,
        q_query1 as SlotPtr,
    ],
};

/// Execute one request in enqueue order. Returns the HRESULT the status entry must carry.
/// Only plain file/memory copies are performed; anything that needs console hardware
/// (decompression, swizzle, physical-page arrays) is refused, not approximated.
fn execute_request(r: &ConsoleRequest, queue_source: u64) -> i32 {
    let dest_phys = (r.options >> 21) & 1 != 0;
    let src_phys = (r.options >> 23) & 1 != 0;
    let decomp = r.options & 1 != 0;
    let bcpack = (r.options >> 1) & 0xF != 0;
    let swizzle = (r.options >> 5) & 0xFFFF;
    if dest_phys || src_phys {
        trace(&format!(
            "CRED queue request dest_phys={dest_phys} src_phys={src_phys} -> E_NOTIMPL (page-array translation not implemented)"
        ));
        return E_NOTIMPL;
    }
    if decomp || bcpack || swizzle != 0 {
        trace(&format!(
            "CRED queue request zlib={decomp} bcpack={bcpack} swizzle=0x{swizzle:x} -> E_NOTIMPL (no console decompressor here)"
        ));
        return E_NOTIMPL;
    }
    if r.source_type() != queue_source {
        trace(&format!(
            "CRED queue request source={} but queue source={queue_source} -> E_INVALIDARG",
            r.source_type()
        ));
        return E_INVALIDARG;
    }
    let n = (r.dest_size as usize).min(r.source_size as usize);
    if n == 0 {
        return S_OK;
    }
    if writable_len(r.dest.ptr, n) < n {
        trace(&format!(
            "CRED queue request dst={:#x} n={n:#x} -> E_DSTORAGE_ACCESS_VIOLATION (destination not writable)",
            r.dest.ptr
        ));
        return E_DSTORAGE_ACCESS_VIOLATION;
    }
    if r.source_type() == 1 {
        let src = r.file; // the same union slot holds Source for a memory-sourced request
        if readable_len(src, n) < n {
            trace(&format!("CRED queue request src={src:#x} n={n:#x} -> E_DSTORAGE_ACCESS_VIOLATION"));
            return E_DSTORAGE_ACCESS_VIOLATION;
        }
        unsafe { core::ptr::copy_nonoverlapping(src as *const u8, r.dest.ptr as *mut u8, n) };
        return S_OK;
    }
    read_file(r, n)
}

fn read_file(r: &ConsoleRequest, n: usize) -> i32 {
    let size = core::mem::size_of::<FileInstance>();
    if r.file == 0 || readable_len(r.file, size) < size {
        trace(&format!("CRED queue read file={:#x} -> E_INVALIDARG (object unreadable)", r.file));
        return E_INVALIDARG;
    }
    let inst = r.file as *const FileInstance;
    let vt = unsafe { core::ptr::read_unaligned(core::ptr::addr_of!((*inst).vtbl)) };
    if vt as usize != core::ptr::addr_of!(FILE_VTBL) as usize {
        trace(&format!("CRED queue read file={:#x} -> E_INVALIDARG (not our IDStorageFileX)", r.file));
        return E_INVALIDARG;
    }
    if unsafe { (*inst).closed.load(SeqCst) } != 0 {
        trace("CRED queue read -> E_DSTORAGE_FILE_NOT_OPEN (Close was called)");
        return E_DSTORAGE_FILE_NOT_OPEN;
    }
    let handle = unsafe { (*inst).handle };
    if handle.is_null() || handle as usize == usize::MAX {
        return E_DSTORAGE_FILE_NOT_OPEN;
    }
    unsafe {
        if SetFilePointerEx(handle, r.file_offset as i64, core::ptr::null_mut(), FILE_BEGIN) == 0 {
            let gle = GetLastError();
            let hr = (0x8007_0000u32 | (gle & 0xFFFF)) as i32;
            trace(&format!("CRED queue read offset={:#x} -> SetFilePointerEx gle={gle} hr={hr:#010x}", r.file_offset));
            return hr;
        }
        let mut done = 0usize;
        while done < n {
            let want = (n - done).min(u32::MAX as usize) as u32;
            let mut got = 0u32;
            let ok = ReadFile(handle, (r.dest.ptr + done) as *mut c_void, want, &mut got, core::ptr::null_mut());
            if ok == 0 {
                let gle = GetLastError();
                let hr = (0x8007_0000u32 | (gle & 0xFFFF)) as i32;
                trace(&format!("CRED queue read offset={:#x} done={done:#x} -> ReadFile gle={gle} hr={hr:#010x}", r.file_offset));
                return hr;
            }
            if got == 0 {
                trace(&format!("CRED queue read offset={:#x} done={done:#x} of {n:#x} -> E_DSTORAGE_END_OF_FILE", r.file_offset));
                return E_DSTORAGE_END_OF_FILE;
            }
            done += got as usize;
        }
    }
    trace(&format!("CRED queue read file={:#x} offset={:#x} n={n:#x} -> S_OK", r.file, r.file_offset));
    S_OK
}

/// `ID3D12Fence::Signal` is vtable slot 8 (d3d12.h: ID3D12Pageable -> GetCompletedValue,
/// SetEventOnCompletion, Signal). The fence is the proxy's wrapper, whose slot 8 forwards to the
/// real PC fence. A fence we cannot read is logged and skipped, never guessed.
unsafe fn signal_fence(fence: *mut c_void, value: u64) {
    if fence.is_null() {
        return;
    }
    if readable_len(fence as usize, 8) < 8 {
        trace(&format!("CRED queue signal fence={fence:p} -> unreadable, skipped"));
        return;
    }
    let vt = core::ptr::read_unaligned(fence as *const *const usize);
    if vt.is_null() || readable_len(vt as usize, 9 * 8) < 9 * 8 {
        trace(&format!("CRED queue signal fence={fence:p} vtbl={vt:p} -> unreadable, skipped"));
        return;
    }
    let slot = core::ptr::read_unaligned(vt.add(8));
    if slot == 0 {
        return;
    }
    let f: unsafe extern "system" fn(*mut c_void, u64) -> i32 = core::mem::transmute(slot);
    let hr = f(fence, value);
    trace(&format!("CRED queue signal fence={fence:p} value={value:#x} -> hr={hr:#010x}"));
}


// ---------------------------------------------------------------- file object
// MEASURED (run pid 11372): after the archive became visible the image called
// `0x20 OpenFile("G:\appdata0.rpf", iid={43704F9F-27C6-4A9F-8815-D16527894DF4})`.
// Slot order REPORTED from the working third-party layer: 0x18 Close, 0x20 GetHandle.
// Only those two are implemented; everything else says E_NOTIMPL.

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const OPEN_EXISTING: u32 = 3;
const DUPLICATE_SAME_ACCESS: u32 = 0x0000_0002;
const FILE_BEGIN: u32 = 0;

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
    fn SetFilePointerEx(h: *mut c_void, dist: i64, out: *mut i64, method: u32) -> i32;
    fn ReadFile(h: *mut c_void, buf: *mut c_void, n: u32, read: *mut u32, ov: *mut c_void) -> i32;
    fn CreateEventW(sa: *const c_void, manual: i32, initial: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(h: *mut c_void) -> i32;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_desc1_layout_matches_the_measured_image_stores() {
        let mut b = [0u8; 0x20];
        b[0..8].copy_from_slice(&1u64.to_le_bytes()); // SourceType = MEMORY
        b[8..10].copy_from_slice(&0xBFu16.to_le_bytes()); // Capacity
        b[10] = 2; // Priority = REALTIME
        b[16..24].copy_from_slice(&0x1234_5678usize.to_le_bytes()); // Name
        b[24..32].copy_from_slice(&1u64.to_le_bytes()); // Options = auto-submit disabled
        let d = QueueDesc1::from_bytes(&b);
        assert_eq!(d.head.source_type, 1);
        assert_eq!(d.head.capacity, 0xBF);
        assert_eq!(d.head.priority, 2);
        assert_eq!(d.head.name, 0x1234_5678);
        assert_eq!(d.options, 1);
    }

    #[test]
    fn request_layout_matches_dstorage_xs_h() {
        let mut b = [0u8; 0x48];
        b[8..16].copy_from_slice(&0x1000usize.to_le_bytes()); // Destination
        b[24..28].copy_from_slice(&0x8000u32.to_le_bytes()); // DestinationSize @0x18
        b[32..40].copy_from_slice(&0x2000usize.to_le_bytes()); // File @0x20
        b[40..48].copy_from_slice(&0x30u64.to_le_bytes()); // FileOffset @0x28
        b[48..52].copy_from_slice(&0x8000u32.to_le_bytes()); // SourceSize @0x30
        b[56..64].copy_from_slice(&0xABu64.to_le_bytes()); // CancellationTag @0x38
        let r = ConsoleRequest::from_bytes(&b);
        assert_eq!(r.dest.ptr, 0x1000);
        assert_eq!(r.dest_size, 0x8000);
        assert_eq!(r.file, 0x2000);
        assert_eq!(r.file_offset, 0x30);
        assert_eq!(r.source_size, 0x8000);
        assert_eq!(r.tag, 0xAB);
        assert_eq!(r.source_type(), 0);
    }

    #[test]
    fn request_option_bits_match_the_header() {
        let mut b = [0u8; 0x48];
        // ZlibDecompress=1, BcpackMode=3, SwizzleMode=4, DestPhys=1, SourceType=1, SourcePhys=1
        let options: u64 = 1 | (3 << 1) | (4 << 5) | (1 << 21) | (1 << 22) | (1 << 23);
        b[0..8].copy_from_slice(&options.to_le_bytes());
        let r = ConsoleRequest::from_bytes(&b);
        assert_eq!(r.options & 1, 1);
        assert_eq!((r.options >> 1) & 0xF, 3);
        assert_eq!((r.options >> 5) & 0xFFFF, 4);
        assert_eq!((r.options >> 21) & 1, 1);
        assert_eq!(r.source_type(), 1);
        assert_eq!((r.options >> 23) & 1, 1);
    }

    #[test]
    fn writable_protect_matches_the_page_rules() {
        assert!(writable_protect(0x04));
        assert!(writable_protect(0x40));
        assert!(!writable_protect(0x02));
        assert!(!writable_protect(0x104));
    }
}
