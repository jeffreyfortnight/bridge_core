// MEASURED ground truth for the two DESC1s the image asks slot 0x360 about:
// create a real PC ID3D12Device and call ID3D12Device8::GetResourceAllocationInfo2 (PC vtable
// slot 69) with the exact console descriptions. Prints the returned allocation and INFO1.
#![allow(non_snake_case)]
use std::ffi::c_void;

#[repr(C)]
struct Guid { d1: u32, d2: u16, d3: u16, d4: [u8; 8] }
const IID_ID3D12_DEVICE: Guid = Guid {
    d1: 0x1898_19f1, d2: 0x1db6, d3: 0x4b57,
    d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Desc1 {
    dimension: u32,
    alignment: u64,
    width: u64,
    height: u32,
    depth_or_array_size: u16,
    mip_levels: u16,
    format: u32,
    sample_count: u32,
    sample_quality: u32,
    layout: u32,
    flags: u32,
    mip: [u32; 3],
}
const _: () = assert!(std::mem::size_of::<Desc1>() == 64);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    unsafe {
        let dll = LoadLibraryW(wide("d3d12.dll").as_ptr());
        assert!(!dll.is_null(), "d3d12.dll");
        let create: unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32 =
            std::mem::transmute(GetProcAddress(dll, b"D3D12CreateDevice\0".as_ptr()));
        let mut dev: *mut c_void = std::ptr::null_mut();
        let hr = create(std::ptr::null_mut(), 0xC000, &IID_ID3D12_DEVICE, &mut dev);
        println!("D3D12CreateDevice hr={hr:#x} dev={dev:p}");
        if hr < 0 { return; }
        let vt = *(dev as *const *const usize);
        // PC ID3D12Device8::GetResourceAllocationInfo2 = slot 68 (base 44 + D1 3 + D2 1 + D3 3 + D4 6 + D5 8 + D6 1 + D7 2).
        let f: unsafe extern "system" fn(*mut c_void, *mut [u64; 2], u32, u32, *const Desc1, *mut u64) -> *mut [u64; 2] =
            std::mem::transmute(*vt.add(68));
        // (dimension, width, height, format, mips, samples, flags, label)
        let cases: &[(u32, u64, u32, u32, u16, u32, u32, &str)] = &[
            (3, 1, 1, 28, 1, 4, 1, "1x1 RGBA 4x RT"),
            (3, 1, 1, 19, 1, 4, 2, "1x1 R32G32 4x DS"),
            (3, 1, 1, 28, 1, 1, 1, "1x1 RGBA 1x RT"),
            (3, 1920, 1080, 28, 1, 1, 1, "1920x1080 RGBA 1x"),
            (3, 1920, 1080, 28, 1, 4, 1, "1920x1080 RGBA 4x"),
            (3, 1024, 1024, 61, 1, 1, 0, "1024x1024 R8"),
            (3, 1024, 1024, 71, 1, 1, 0, "1024x1024 BC1"),
            (1, 174_483_456, 1, 0, 0, 1, 0, "174MiB buffer"),
            (1, 256, 1, 0, 0, 1, 0, "256B buffer"),
            (3, 1024, 1024, 28, 11, 1, 0, "1024x1024 RGBA 11 mips"),
            (3, 1920, 1081, 28, 1, 1, 1, "1920x1081 RGBA 1x"),
            (3, 1000, 1000, 28, 1, 1, 1, "1000x1000 RGBA 1x"),
            (3, 64, 64, 28, 1, 1, 1, "64x64 RGBA 1x"),
            (3, 65, 65, 28, 1, 1, 1, "65x65 RGBA 1x"),
            (3, 8, 8, 28, 1, 1, 1, "8x8 RGBA 1x"),
            (3, 3840, 2160, 28, 1, 1, 1, "3840x2160 RGBA 1x"),
            (3, 1920, 1080, 28, 2, 1, 1, "1920x1080 RGBA 2 mips"),
            (3, 1920, 1080, 71, 1, 1, 0, "1920x1080 BC1"),
            (3, 1920, 1080, 71, 2, 1, 0, "1920x1080 BC1 2 mips"),
            (3, 100, 100, 71, 1, 1, 0, "100x100 BC1"),
        ];
        for (i, (dim, w, h, format, mips, samples, flags, label)) in cases.iter().enumerate() {
            let d = Desc1 {
                dimension: *dim, alignment: 0, width: *w, height: *h,
                depth_or_array_size: 1, mip_levels: *mips, format: *format,
                sample_count: *samples, sample_quality: 0, layout: 0, flags: *flags, mip: [0; 3],
            };
            let mut ret = [0u64; 2];
            let mut info1 = [0u64; 3];
            let p = f(dev, &mut ret, 1, 1, &d, info1.as_mut_ptr());
            println!(
                "{:>26} -> size={:#x} align={:#x} | info1 off={:#x} align={:#x} size={:#x} rax={p:p}",
                label, ret[0], ret[1], info1[0], info1[1], info1[2]
            );
        }
    }
}
