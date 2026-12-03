//! rtc-probe — ask Direct3D one question per process, outside the game.
//!
//! Why a separate process: `D3D12Core` answers some argument sets by throwing a C++ exception, and a
//! throw that unwinds through our proxy's Rust frame corrupts the game process (MEASURED 2026-12-03).
//! Here a throw only kills this probe, which is the whole point.
//!
//! What it does, in order: create a D3D12 device, create a `SEC_COMMIT` section of `--heap-mb`
//! megabytes, open a heap from it (`OpenExistingHeapFromFileMapping`), then place one buffer with the
//! description given on the command line and print every HRESULT.
//!
//! Usage:
//!   rtc-probe [--heap-mb N] [--width N] [--offset N] [--flags N] [--layout N] [--state N]
//! Defaults reproduce the measured in-game call: 185 MiB heap, 174.0 MiB buffer, offset 0,
//! flags 0x20004, layout ROW_MAJOR, state COMMON.
//!
//! Nothing here touches the game, the payload, or the network.

use core::ffi::c_void;
use std::ptr::null_mut;

const PAGE_READWRITE: u32 = 0x04;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

const PC_CREATE_PLACED_RESOURCE: usize = 29;
const PC_OPEN_EXISTING_HEAP_FROM_FILE_MAPPING: usize = 49;
const PC_HEAP_GET_DESC: usize = 8;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const IID_ID3D12DEVICE: Guid = Guid {
    d1: 0x1898_19f1,
    d2: 0x1db6,
    d3: 0x4b57,
    d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};
const IID_ID3D12DEVICE3: Guid = Guid {
    d1: 0x81da_dc15,
    d2: 0x2bad,
    d3: 0x4392,
    d4: [0x93, 0xc5, 0x10, 0x13, 0x45, 0xc4, 0xaa, 0x98],
};
const IID_ID3D12HEAP: Guid = Guid {
    d1: 0x6b3b_2502,
    d2: 0x6e51,
    d3: 0x45b3,
    d4: [0x90, 0xee, 0x98, 0x84, 0x26, 0x5e, 0x8d, 0xf3],
};
const IID_ID3D12RESOURCE: Guid = Guid {
    d1: 0x6964_42be,
    d2: 0xa72e,
    d3: 0x4059,
    d4: [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad],
};
const IID_ID3D12DEBUG: Guid = Guid {
    d1: 0x3444_88b7,
    d2: 0x6846,
    d3: 0x474b,
    d4: [0xb9, 0x89, 0xf0, 0x27, 0x44, 0x82, 0x45, 0xe0],
};
const IID_ID3D12INFOQUEUE: Guid = Guid {
    d1: 0x0742_a90b,
    d2: 0xc387,
    d3: 0x483f,
    d4: [0xb9, 0x46, 0x30, 0xa7, 0xe4, 0xe6, 0x14, 0x58],
};
const IID_ID3D12COMMANDQUEUE: Guid = Guid {
    d1: 0x0ec8_70a6,
    d2: 0x5d7e,
    d3: 0x4c22,
    d4: [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
};

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    fn CreateFileMappingW(
        file: *mut c_void,
        attrs: *const c_void,
        protect: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> *mut c_void;
}

type D3D12CreateDeviceFn =
    unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;
type QiFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
type OpenFromMappingFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut *mut c_void) -> i32;
type PlacedFn = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    u64,
    *const c_void,
    u32,
    *const c_void,
    *const Guid,
    *mut *mut c_void,
) -> i32;

struct Args {
    heap_mb: u64,
    width: u64,
    offset: u64,
    flags: u32,
    layout: u32,
    state: u32,
    /// Control: a heap created by the device instead of one opened from a section.
    control: bool,
    /// D3D12_HEAP_TYPE for the control heap and the sanity call: 1 default, 2 upload, 3 readback.
    heap_type: u32,
    /// Build a TEXTURE2D description instead of a buffer, to separate buffer rules from the device.
    texture: bool,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            heap_mb: 185,
            width: 0xAE0_0000,
            offset: 0,
            flags: 0x2_0004,
            layout: 1,
            state: 0,
            control: false,
            heap_type: 1,
            texture: false,
        }
    }
}

fn parse_u64(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn parse_args() -> Args {
    let mut a = Args::default();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        if argv[i] == "--control" {
            a.control = true;
            i += 1;
            continue;
        }
        if argv[i] == "--texture" {
            a.texture = true;
            i += 1;
            continue;
        }
        if i + 1 >= argv.len() {
            eprintln!("missing value for {}", argv[i]);
            std::process::exit(2);
        }
        let v = parse_u64(&argv[i + 1]).unwrap_or(0);
        match argv[i].as_str() {
            "--heap-mb" => a.heap_mb = v,
            "--width" => a.width = v,
            "--offset" => a.offset = v,
            "--flags" => a.flags = v as u32,
            "--layout" => a.layout = v as u32,
            "--state" => a.state = v as u32,
            "--heap-type" => a.heap_type = v as u32,
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 2;
    }
    a
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn main() {
    let args = parse_args();
    unsafe { run(&args) }
}

unsafe fn run(a: &Args) {
    let d3d12 = LoadLibraryW(wide("d3d12.dll").as_ptr());
    if d3d12.is_null() {
        eprintln!("d3d12.dll not loaded");
        std::process::exit(3);
    }
    let create = GetProcAddress(d3d12, b"D3D12CreateDevice\0".as_ptr());
    if create.is_null() {
        eprintln!("D3D12CreateDevice not found");
        std::process::exit(3);
    }
    let create: D3D12CreateDeviceFn = std::mem::transmute(create);

    // Debug layer first: without it the runtime returns E_INVALIDARG and says nothing. With it the
    // reason lands in the info queue below.
    let get_debug = GetProcAddress(d3d12, b"D3D12GetDebugInterface\0".as_ptr());
    if !get_debug.is_null() {
        let get_debug: unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32 =
            std::mem::transmute(get_debug);
        let mut dbg: *mut c_void = null_mut();
        let hr = get_debug(&IID_ID3D12DEBUG, &mut dbg);
        if hr >= 0 && !dbg.is_null() {
            let dvt = *(dbg as *const *const usize);
            let enable: unsafe extern "system" fn(*mut c_void) = std::mem::transmute(*dvt.add(3));
            enable(dbg);
            println!("debug layer enabled hr=0x{:08x}", hr as u32);
        }
    }

    let mut device: *mut c_void = null_mut();
    let hr = create(null_mut(), 0xB000, &IID_ID3D12DEVICE, &mut device);
    println!("D3D12CreateDevice hr=0x{:08x} device={:p}", hr as u32, device);
    if hr < 0 || device.is_null() {
        std::process::exit(1);
    }

    // SEC_COMMIT section of the requested size.
    let bytes = a.heap_mb * 1024 * 1024;
    let section = CreateFileMappingW(
        INVALID_HANDLE_VALUE,
        std::ptr::null(),
        PAGE_READWRITE,
        (bytes >> 32) as u32,
        bytes as u32,
        std::ptr::null(),
    );
    println!("CreateFileMappingW {} MiB section={:p}", a.heap_mb, section);
    if section.is_null() {
        std::process::exit(1);
    }

    let vt = *(device as *const *const usize);

    let heap: *mut c_void;
    if a.control {
        // Control: a normal device heap, same size. If placement works here and not in the section
        // heap, the harness is correct and the section heap is the blocker.
        #[repr(C)]
        struct HeapProps {
            ty: u32,
            cpu_page: u32,
            pool: u32,
            creation_node: u32,
            visible_node: u32,
        }
        #[repr(C)]
        struct HeapDesc {
            size: u64,
            props: HeapProps,
            alignment: u64,
            flags: u32,
        }
        let desc = HeapDesc {
            size: bytes,
            props: HeapProps {
                ty: a.heap_type,
                cpu_page: 0,
                pool: 0,
                creation_node: 1,
                visible_node: 1,
            },
            alignment: 0,
            flags: 0,
        };
        let create_heap: unsafe extern "system" fn(*mut c_void, *const c_void, *const Guid, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vt.add(28));
        let mut h: *mut c_void = null_mut();
        let hr = create_heap(device, &desc as *const HeapDesc as *const c_void, &IID_ID3D12HEAP, &mut h);
        println!("CreateHeap({} MiB) hr=0x{:08x} heap={:p}", a.heap_mb, hr as u32, h);
        if hr < 0 || h.is_null() {
            std::process::exit(1);
        }
        heap = h;
    } else {
        // SEC_COMMIT section of the requested size.
        let section = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            PAGE_READWRITE,
            (bytes >> 32) as u32,
            bytes as u32,
            std::ptr::null(),
        );
        println!("CreateFileMappingW {} MiB section={:p}", a.heap_mb, section);
        if section.is_null() {
            std::process::exit(1);
        }

        let qi: QiFn = std::mem::transmute(*vt);
        let mut device3: *mut c_void = null_mut();
        let hr = qi(device, &IID_ID3D12DEVICE3, &mut device3);
        println!("QueryInterface(ID3D12Device3) hr=0x{:08x}", hr as u32);
        if hr < 0 {
            std::process::exit(1);
        }

        let vt3 = *(device3 as *const *const usize);
        let open: OpenFromMappingFn =
            std::mem::transmute(*vt3.add(PC_OPEN_EXISTING_HEAP_FROM_FILE_MAPPING));
        let mut h: *mut c_void = null_mut();
        let hr = open(device3, section, &IID_ID3D12HEAP, &mut h);
        println!("OpenExistingHeapFromFileMapping hr=0x{:08x} heap={:p}", hr as u32, h);
        if hr < 0 || h.is_null() {
            std::process::exit(1);
        }
        heap = h;
    }

    let hvt = *(heap as *const *const usize);
    let get_desc: unsafe extern "system" fn(*mut c_void, *mut u8) =
        std::mem::transmute(*hvt.add(PC_HEAP_GET_DESC));
    let mut words = [0u64; 6];
    get_desc(heap, words.as_mut_ptr() as *mut u8);
    println!("heap desc size={} align=0x{:x} flags=0x{:x}", words[0], words[4], words[5] as u32);

    // D3D12_RESOURCE_DESC as 14 dwords (PRECEDENT: public layout).
    let mut desc = [0u32; 14];
    if a.texture {
        desc[0] = 3; // DIMENSION_TEXTURE2D
        desc[4] = 1024;
        desc[6] = 1024;
        desc[7] = 1 | (1 << 16); // DepthOrArraySize = 1, MipLevels = 1
        desc[8] = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
        desc[9] = 1;
        desc[10] = 0;
        desc[11] = 0;
        desc[12] = 0;
    } else {
        desc[0] = 1; // DIMENSION_BUFFER
        desc[4] = a.width as u32;
        desc[5] = (a.width >> 32) as u32;
        desc[6] = 1; // Height
        desc[7] = 1 | (1 << 16); // DepthOrArraySize = 1, MipLevels = 1
        desc[8] = 0; // DXGI_FORMAT_UNKNOWN
        desc[9] = 1; // SampleDesc.Count
        desc[10] = 0; // SampleDesc.Quality
        desc[11] = a.layout;
        desc[12] = a.flags;
    }

    // Sanity: what the runtime actually receives, and whether the device is alive at all.
    let nodes: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vt.add(7));
    println!("GetNodeCount={} desc bytes={:08x?}", nodes(device), desc);

    if a.control {
        #[repr(C)]
        struct QueueDesc {
            ty: u32,
            priority: u32,
            flags: u32,
            node_mask: u32,
        }
        let qd = QueueDesc { ty: 0, priority: 0, flags: 0, node_mask: 0 };
        let create_queue: unsafe extern "system" fn(
            *mut c_void,
            *const c_void,
            *const Guid,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(*vt.add(8));
        let mut q: *mut c_void = null_mut();
        let hr_q = create_queue(device, &qd as *const QueueDesc as *const c_void, &IID_ID3D12COMMANDQUEUE, &mut q);
        println!("CreateCommandQueue (sanity) -> hr=0x{:08x} queue={:p}", hr_q as u32, q);
    }

    let place: PlacedFn = std::mem::transmute(*vt.add(PC_CREATE_PLACED_RESOURCE));
    let mut res: *mut c_void = null_mut();
    let hr = place(
        device,
        heap,
        a.offset,
        desc.as_ptr() as *const c_void,
        a.state,
        std::ptr::null(),
        &IID_ID3D12RESOURCE,
        &mut res,
    );
    println!(
        "CreatePlacedResource offset=0x{:x} width={} layout={} flags=0x{:x} -> hr=0x{:08x} res={:p}",
        a.offset, a.width, a.layout, a.flags, hr as u32, res
    );

    // Sanity check of the device and the description, independent of any heap: a committed
    // resource. If this fails too, the harness is wrong, not the heap.
    if a.control {
        #[repr(C)]
        struct HeapProps {
            ty: u32,
            cpu_page: u32,
            pool: u32,
            creation_node: u32,
            visible_node: u32,
        }
        let props = HeapProps { ty: a.heap_type, cpu_page: 0, pool: 0, creation_node: 1, visible_node: 1 };
        let committed: unsafe extern "system" fn(
            *mut c_void,
            *const c_void,
            u32,
            *const c_void,
            u32,
            *const c_void,
            *const Guid,
            *mut *mut c_void,
        ) -> i32 = std::mem::transmute(*vt.add(27));
        let mut r: *mut c_void = null_mut();
        let hr_c = committed(
            device,
            &props as *const HeapProps as *const c_void,
            0,
            desc.as_ptr() as *const c_void,
            a.state,
            std::ptr::null(),
            &IID_ID3D12RESOURCE,
            &mut r,
        );
        println!("CreateCommittedResource (sanity) -> hr=0x{:08x} res={:p}", hr_c as u32, r);
    }

    dump_messages(device);
}

/// Read what the debug layer recorded. `GetMessage` is vtable slot 5, `GetNumStoredMessages` slot 8
/// on ID3D12InfoQueue (IUnknown + 12 methods before them, PRECEDENT: d3d12sdklayers.h).
unsafe fn dump_messages(device: *mut c_void) {
    let vt = *(device as *const *const usize);
    let qi: QiFn = std::mem::transmute(*vt);
    let mut queue: *mut c_void = null_mut();
    let hr = qi(device, &IID_ID3D12INFOQUEUE, &mut queue);
    if hr < 0 || queue.is_null() {
        println!("info queue unavailable hr=0x{:08x}", hr as u32);
        return;
    }
    let qvt = *(queue as *const *const usize);
    let count: unsafe extern "system" fn(*mut c_void) -> u64 = std::mem::transmute(*qvt.add(8));
    let get: unsafe extern "system" fn(*mut c_void, u64, *mut u8, *mut usize) -> i32 =
        std::mem::transmute(*qvt.add(5));
    let n = count(queue);
    println!("info queue: {n} message(s)");
    let mut i = 0u64;
    while i < n.min(8) {
        let mut size = 0usize;
        get(queue, i, std::ptr::null_mut(), &mut size);
        if size == 0 {
            i += 1;
            continue;
        }
        let mut buf = vec![0u8; size];
        if get(queue, i, buf.as_mut_ptr(), &mut size) >= 0 {
            // D3D12_MESSAGE: Category u32, Severity u32, ID u32, pad, pDescription, len
            let p_desc = *(buf.as_ptr().add(16) as *const *const u8);
            let len = *(buf.as_ptr().add(24) as *const usize);
            if !p_desc.is_null() && len > 0 {
                let text = core::slice::from_raw_parts(p_desc, len.saturating_sub(1));
                println!("  [{}] {}", i, String::from_utf8_lossy(text));
            }
        }
        i += 1;
    }
}
