//! rtc-pso-probe — compile one compute-shader container on the host D3D12 runtime, **outside** the
//! target process (AGENTS §7: a Direct3D probe is only allowed when measured from outside).
//!
//! Why this exists: the image's 49th `CreateComputePipelineStateX` container kills the process inside
//! the host call, so every hypothesis about it used to cost a full game boot and returned only
//! "alive / dead". This probe creates a device, optionally a root signature, and calls the same
//! `ID3D12Device::CreateComputePipelineState` the proxy calls, so one container can be tested in a
//! second and a variant can be bisected.
//!
//! It never fabricates a result: it prints the HRESULT the host returned, or it dies the same way the
//! game does (the shell then reports a non-zero exit code).
//!
//! Usage:
//!     rtc-pso-probe <container.bin> [--root <serialised-root-signature.bin>] [--null-root] [--node N]
//!
//! Default: null root signature (the runtime then uses the container's embedded `RTS0`), node mask 1
//! (the mask the proxy passes, P-0029).
//!
//! Labels: MEASURED / PRECEDENT (public d3d12.h vtable order) / UNKNOWN.

#![cfg(windows)]

use std::ffi::c_void;
use std::io::Write as _;

type Hr = i32;

const S_OK: Hr = 0;
const FEATURE_LEVEL_12_0: u32 = 0xC000;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const IID_ID3D12_DEVICE: Guid = Guid {
    d1: 0x1898_19f1,
    d2: 0x1db6,
    d3: 0x4b57,
    d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};
const IID_ID3D12_ROOT_SIGNATURE: Guid = Guid {
    d1: 0xc54a_6b66,
    d2: 0x72df,
    d3: 0x4ee8,
    d4: [0x8b, 0xe5, 0xa9, 0x46, 0xa1, 0x42, 0x92, 0x14],
};
const IID_ID3D12_PIPELINE_STATE: Guid = Guid {
    d1: 0x765a_30f3,
    d2: 0xf624,
    d3: 0x4c6f,
    d4: [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
};

/// `D3D12_COMPUTE_PIPELINE_STATE_DESC`, PC layout (PRECEDENT: public d3d12.h, 0x38 bytes). Byte for
/// byte the same shape the proxy hands the host (P-0029), so a difference here is a difference there.
#[repr(C)]
struct ComputePsoDesc {
    root: *mut c_void,
    code: *const u8,
    code_size: usize,
    node_mask: u32,
    cached: *const c_void,
    cached_size: usize,
    flags: u32,
}

const _: () = {
    assert!(core::mem::size_of::<ComputePsoDesc>() == 0x38);
    assert!(core::mem::offset_of!(ComputePsoDesc, root) == 0x00);
    assert!(core::mem::offset_of!(ComputePsoDesc, code) == 0x08);
    assert!(core::mem::offset_of!(ComputePsoDesc, code_size) == 0x10);
    assert!(core::mem::offset_of!(ComputePsoDesc, node_mask) == 0x18);
    assert!(core::mem::offset_of!(ComputePsoDesc, cached) == 0x20);
    assert!(core::mem::offset_of!(ComputePsoDesc, cached_size) == 0x28);
    assert!(core::mem::offset_of!(ComputePsoDesc, flags) == 0x30);
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

type CreateDeviceFn =
    unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> Hr;
type CreateRootSignatureFn =
    unsafe extern "system" fn(*mut c_void, u32, *const u8, usize, *const Guid, *mut *mut c_void) -> Hr;
type CreateComputePsoFn =
    unsafe extern "system" fn(*mut c_void, *const ComputePsoDesc, *const Guid, *mut *mut c_void) -> Hr;

/// PRECEDENT (public d3d12.h method order): `ID3D12Device::CreateRootSignature` is vtable index 16,
/// `CreateComputePipelineState` index 11 (IUnknown 3 + ID3D12Object 4 + the device's first methods).
const VT_CREATE_COMPUTE_PSO: usize = 11;
const VT_CREATE_ROOT_SIGNATURE: usize = 16;

fn say(s: &str) {
    println!("{s}");
    let _ = std::io::stdout().flush();
}

fn system32_export(dll: &str, name: &str) -> Option<usize> {
    let wide: Vec<u16> = dll.encode_utf16().chain(core::iter::once(0)).collect();
    let h = unsafe { LoadLibraryExW(wide.as_ptr(), core::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if h.is_null() {
        return None;
    }
    let mut cname = name.as_bytes().to_vec();
    cname.push(0);
    let p = unsafe { GetProcAddress(h, cname.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(p as usize)
    }
}

fn usage() -> ! {
    say(
        "usage: rtc-pso-probe <container.bin> [--root <serialised-root-signature.bin>] \
         [--null-root] [--node N]",
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut container: Option<String> = None;
    let mut root_blob: Option<String> = None;
    let mut node_mask: u32 = 1;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                root_blob = Some(args[i].clone());
            }
            "--null-root" => {}
            "--node" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                node_mask = args[i].parse().unwrap_or(1);
            }
            other if other.starts_with("--") => usage(),
            other => {
                if container.is_some() {
                    usage();
                }
                container = Some(other.to_string());
            }
        }
        i += 1;
    }
    let Some(container_path) = container else { usage() };

    let code = match std::fs::read(&container_path) {
        Ok(c) => c,
        Err(e) => {
            say(&format!("read {container_path} failed: {e}"));
            std::process::exit(2);
        }
    };
    if code.len() < 4 || &code[0..4] != b"DXBC" {
        say(&format!("{container_path}: not a DXBC container ({} bytes)", code.len()));
        std::process::exit(2);
    }
    say(&format!(
        "container={container_path} size={:#x} head={}",
        code.len(),
        hex(&code[..code.len().min(0x20)])
    ));

    let Some(create_addr) = system32_export("d3d12.dll", "D3D12CreateDevice") else {
        say("D3D12CreateDevice not found in System32 d3d12.dll");
        std::process::exit(2);
    };
    let create: CreateDeviceFn = unsafe { core::mem::transmute(create_addr) };

    let mut dev: *mut c_void = core::ptr::null_mut();
    say("creating device (feature level 12_0, default adapter) ...");
    let hr = unsafe { create(core::ptr::null_mut(), FEATURE_LEVEL_12_0, &IID_ID3D12_DEVICE, &mut dev) };
    say(&format!("D3D12CreateDevice hr={:#010x} dev={dev:p}", hr as u32));
    if hr != S_OK || dev.is_null() {
        std::process::exit(1);
    }

    let vt = unsafe { *(dev as *const *const usize) };

    let mut root: *mut c_void = core::ptr::null_mut();
    if let Some(path) = root_blob {
        let blob = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                say(&format!("read {path} failed: {e}"));
                std::process::exit(2);
            }
        };
        let f: CreateRootSignatureFn = unsafe { core::mem::transmute(*vt.add(VT_CREATE_ROOT_SIGNATURE)) };
        say(&format!("creating root signature from {path} ({} bytes) ...", blob.len()));
        let hr = unsafe { f(dev, 0, blob.as_ptr(), blob.len(), &IID_ID3D12_ROOT_SIGNATURE, &mut root) };
        say(&format!("CreateRootSignature hr={:#010x} root={root:p}", hr as u32));
        if hr != S_OK || root.is_null() {
            std::process::exit(1);
        }
    } else {
        say("root signature: NULL (the container's embedded RTS0 is used)");
    }

    let desc = ComputePsoDesc {
        root,
        code: code.as_ptr(),
        code_size: code.len(),
        node_mask,
        cached: core::ptr::null(),
        cached_size: 0,
        flags: 0,
    };
    let f: CreateComputePsoFn = unsafe { core::mem::transmute(*vt.add(VT_CREATE_COMPUTE_PSO)) };
    say(&format!(
        "CreateComputePipelineState: code={:p} size={:#x} root={root:p} node={node_mask} ...",
        code.as_ptr(),
        code.len()
    ));
    let mut pso: *mut c_void = core::ptr::null_mut();
    let hr = unsafe { f(dev, &desc, &IID_ID3D12_PIPELINE_STATE, &mut pso) };
    say(&format!("CreateComputePipelineState hr={:#010x} pso={pso:p}", hr as u32));
    std::process::exit(if hr == S_OK { 0 } else { 1 });
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
