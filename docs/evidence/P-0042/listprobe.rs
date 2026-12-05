// MEASURED: may one PC command allocator back a second command list after the first is closed?
#![allow(non_snake_case)]
use std::ffi::c_void;

#[repr(C)]
struct Guid { d1: u32, d2: u16, d3: u16, d4: [u8; 8] }
const IID_DEV: Guid = Guid { d1: 0x1898_19f1, d2: 0x1db6, d3: 0x4b57, d4: [0xbe,0x54,0x18,0x21,0x33,0x9b,0x85,0xf7] };
const IID_ALLOC: Guid = Guid { d1: 0x6102_dee4, d2: 0xaf59, d3: 0x4b09, d4: [0xb9,0x99,0xb4,0x4d,0x73,0xf0,0x9b,0x24] };
const IID_LIST: Guid = Guid { d1: 0x5b16_0d0f, d2: 0xac1b, d3: 0x4185, d4: [0x8b,0xa8,0xb3,0xae,0x42,0xa5,0xa4,0x55] };

#[link(name = "kernel32")] unsafe extern "system" {
    fn LoadLibraryW(n: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, n: *const u8) -> *mut c_void;
}
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

fn main() { unsafe {
    let dll = LoadLibraryW(wide("d3d12.dll").as_ptr());
    let create: unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32 =
        std::mem::transmute(GetProcAddress(dll, b"D3D12CreateDevice\0".as_ptr()));
    let mut dev: *mut c_void = std::ptr::null_mut();
    let hr = create(std::ptr::null_mut(), 0xC000, &IID_DEV, &mut dev);
    println!("device hr={hr:#x}");
    let vt = *(dev as *const *const usize);
    let mk_alloc: unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32 =
        std::mem::transmute(*vt.add(9));
    let mk_list: unsafe extern "system" fn(*mut c_void,u32,u32,*mut c_void,*mut c_void,*const Guid,*mut *mut c_void)->i32 =
        std::mem::transmute(*vt.add(12));
    let mut alloc: *mut c_void = std::ptr::null_mut();
    let h = mk_alloc(dev, 0, &IID_ALLOC, &mut alloc);
    println!("allocator hr={h:#x} p={alloc:p}");
    let mut l1: *mut c_void = std::ptr::null_mut();
    let h1 = mk_list(dev, 1, 0, alloc, std::ptr::null_mut(), &IID_LIST, &mut l1);
    println!("list1 hr={h1:#x} p={l1:p}");
    let lvt = *(l1 as *const *const usize);
    let close: unsafe extern "system" fn(*mut c_void)->i32 = std::mem::transmute(*lvt.add(8));
    let hc = close(l1);
    println!("close hr={hc:#x}");
    let mut l2: *mut c_void = std::ptr::null_mut();
    let h2 = mk_list(dev, 1, 0, alloc, std::ptr::null_mut(), &IID_LIST, &mut l2);
    println!("list2 (same allocator, first closed) hr={h2:#x} p={l2:p}");
    let rel: unsafe extern "system" fn(*mut c_void)->u32 = std::mem::transmute(*lvt.add(2));
    if !l1.is_null() { rel(l1); }
    if !l2.is_null() { let v2 = *(l2 as *const *const usize); let r2: unsafe extern "system" fn(*mut c_void)->u32 = std::mem::transmute(*v2.add(2)); r2(l2); }
    let mut l3: *mut c_void = std::ptr::null_mut();
    let h3 = mk_list(dev, 1, 0, alloc, std::ptr::null_mut(), &IID_LIST, &mut l3);
    println!("list3 (after releasing list1 and list2) hr={h3:#x} p={l3:p}");
} }
