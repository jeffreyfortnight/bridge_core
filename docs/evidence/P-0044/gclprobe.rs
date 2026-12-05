// Доказательство PC-слотов GCL поведением: 9=Close, 10=Reset, 8=GetType.
#![allow(non_snake_case)]
use std::ffi::c_void;
#[repr(C)] struct Guid{d1:u32,d2:u16,d3:u16,d4:[u8;8]}
const IID_DEV:Guid=Guid{d1:0x1898_19f1,d2:0x1db6,d3:0x4b57,d4:[0xbe,0x54,0x18,0x21,0x33,0x9b,0x85,0xf7]};
const IID_ALLOC:Guid=Guid{d1:0x6102_dee4,d2:0xaf59,d3:0x4b09,d4:[0xb9,0x99,0xb4,0x4d,0x73,0xf0,0x9b,0x24]};
const IID_LIST:Guid=Guid{d1:0x5b16_0d0f,d2:0xac1b,d3:0x4185,d4:[0x8b,0xa8,0xb3,0xae,0x42,0xa5,0xa4,0x55]};
#[link(name="kernel32")] unsafe extern "system" { fn LoadLibraryW(n:*const u16)->*mut c_void; fn GetProcAddress(m:*mut c_void,n:*const u8)->*mut c_void; }
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(std::iter::once(0)).collect()}
fn main(){ unsafe {
    let dll=LoadLibraryW(wide("d3d12.dll").as_ptr());
    let create:unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32=
        std::mem::transmute(GetProcAddress(dll,b"D3D12CreateDevice\0".as_ptr()));
    let mut dev:*mut c_void=std::ptr::null_mut();
    println!("device hr={:#x}",create(std::ptr::null_mut(),0xC000,&IID_DEV,&mut dev));
    let vt=*(dev as *const *const usize);
    let mk_alloc:unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32=std::mem::transmute(*vt.add(9));
    let mk_list:unsafe extern "system" fn(*mut c_void,u32,u32,*mut c_void,*mut c_void,*const Guid,*mut *mut c_void)->i32=std::mem::transmute(*vt.add(12));
    let mut alloc:*mut c_void=std::ptr::null_mut();
    println!("alloc hr={:#x}",mk_alloc(dev,0,&IID_ALLOC,&mut alloc));
    let mut l:*mut c_void=std::ptr::null_mut();
    println!("list hr={:#x}",mk_list(dev,1,0,alloc,std::ptr::null_mut(),&IID_LIST,&mut l));
    let lvt=*(l as *const *const usize);
    let get_type:unsafe extern "system" fn(*mut c_void)->u32=std::mem::transmute(*lvt.add(8));
    let close:unsafe extern "system" fn(*mut c_void)->i32=std::mem::transmute(*lvt.add(9));
    let reset:unsafe extern "system" fn(*mut c_void,*mut c_void,*mut c_void)->i32=std::mem::transmute(*lvt.add(10));
    println!("slot8 GetType -> {} (ожидается 0=DIRECT)", get_type(l));
    println!("slot9 Close (open)   hr={:#x} (ожидается 0)", close(l));
    println!("slot9 Close (again)  hr={:#x} (ожидается <0: уже закрыт => 9=Close)", close(l));
    println!("slot10 Reset(alloc)  hr={:#x} (ожидается 0: список снова открыт => 10=Reset)", reset(l,alloc,std::ptr::null_mut()));
    println!("slot9 Close (after Reset) hr={:#x} (ожидается 0)", close(l));
}}