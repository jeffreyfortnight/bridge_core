#![allow(non_snake_case)]
use std::ffi::c_void;
#[repr(C)] struct Guid { d1: u32, d2: u16, d3: u16, d4: [u8; 8] }
const IID: Guid = Guid { d1: 0x1898_19f1, d2: 0x1db6, d3: 0x4b57, d4: [0xbe,0x54,0x18,0x21,0x33,0x9b,0x85,0xf7] };
#[link(name = "kernel32")] unsafe extern "system" {
    fn LoadLibraryW(n: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, n: *const u8) -> *mut c_void;
}
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }
#[repr(C)] struct MsaaQ { format: u32, samples: u32, flags: u32, levels: u32 }
fn main() { unsafe {
    let dll = LoadLibraryW(wide("d3d12.dll").as_ptr());
    let create: unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32 =
        std::mem::transmute(GetProcAddress(dll, b"D3D12CreateDevice\0".as_ptr()));
    let mut dev: *mut c_void = std::ptr::null_mut();
    let hr = create(std::ptr::null_mut(), 0xC000, &IID, &mut dev);
    println!("device hr={hr:#x}");
    let vt = *(dev as *const *const usize);
    let check: unsafe extern "system" fn(*mut c_void,u32,*mut c_void,u32)->i32 = std::mem::transmute(*vt.add(13));
    for (fmt,label) in [(28u32,"R8G8B8A8_UNORM"),(19,"R32G8X24_TYPELESS"),(20,"D32_FLOAT_S8X24_UINT")] {
        for flags in [0u32, 1u32] {
            let mut q = MsaaQ { format: fmt, samples: 4, flags, levels: 0xdead_beef };
            let hr = check(dev, 4, &mut q as *mut _ as *mut c_void, 16);
            println!("{label} samples=4 flags={flags} -> hr={hr:#x} levels={}", q.levels);
        }
    }
} }
