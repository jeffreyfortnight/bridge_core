// G2 probe (P-0050): prove that a placed BUFFER on a pool (file-mapping) heap +
// WriteBufferImmediate MARKER_OUT writes into the section, and the CPU sees it.
// Slots derived from Windows SDK d3d12.h (see docs/evidence/P-0050/).
#![allow(non_snake_case)]
use std::ffi::c_void;

#[repr(C)]
struct Guid { d1: u32, d2: u16, d3: u16, d4: [u8; 8] }
const IID_DEV: Guid = Guid { d1: 0x1898_19f1, d2: 0x1db6, d3: 0x4b57, d4: [0xbe,0x54,0x18,0x21,0x33,0x9b,0x85,0xf7] };
const IID_ALLOC: Guid = Guid { d1: 0x6102_dee4, d2: 0xaf59, d3: 0x4b09, d4: [0xb9,0x99,0xb4,0x4d,0x73,0xf0,0x9b,0x24] };
const IID_LIST: Guid = Guid { d1: 0x5b16_0d0f, d2: 0xac1b, d3: 0x4185, d4: [0x8b,0xa8,0xb3,0xae,0x42,0xa5,0xa4,0x55] };
const IID_HEAP: Guid = Guid { d1: 0x6b3b_2502, d2: 0x6e51, d3: 0x45b3, d4: [0x90,0xee,0x98,0x84,0x26,0x5e,0x8d,0xf3] };
const IID_RES: Guid = Guid { d1: 0x6964_42be, d2: 0xa72e, d3: 0x4059, d4: [0xbc,0x79,0x5b,0x5c,0x98,0x04,0x0f,0xad] };
const IID_QUEUE: Guid = Guid { d1: 0x0ec8_70a6, d2: 0x5d7e, d3: 0x4c22, d4: [0x8c,0xfc,0x5b,0xaa,0xe0,0x76,0x16,0xed] };
const IID_FENCE: Guid = Guid { d1: 0x0a75_3dcf, d2: 0xc4d8, d3: 0x4b91, d4: [0xad,0xf6,0xbe,0x5a,0x60,0xd9,0x5a,0x76] };

#[link(name="kernel32")] unsafe extern "system" {
    fn LoadLibraryW(n:*const u16)->*mut c_void;
    fn GetProcAddress(m:*mut c_void,n:*const u8)->*mut c_void;
    fn CreateFileMappingW(h:*mut c_void,a:*const c_void,prot:u32,hi:u32,lo:u32,name:*const u16)->*mut c_void;
    fn MapViewOfFile(s:*mut c_void,access:u32,off_hi:u32,off_lo:u32,len:usize)->*mut c_void;
    fn CreateEventW(a:*const c_void,b:i32,c:i32,n:*const u16)->*mut c_void;
    fn WaitForSingleObject(h:*mut c_void,ms:u32)->u32;
    fn CloseHandle(h:*mut c_void)->i32;
}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(std::iter::once(0)).collect()}

#[repr(C)] struct WbiParam { dest: u64, value: u32, _pad: u32 }
const WBI_MARKER_OUT: u32 = 2;

unsafe fn call0(f:*mut c_void,this:*mut c_void)->u32{ let g:unsafe extern "system" fn(*mut c_void)->u32=std::mem::transmute(f); g(this) }

fn main(){ unsafe {
    // 1. pagefile SEC_COMMIT section + view
    let section = CreateFileMappingW(std::ptr::null_mut(), std::ptr::null(), 0x0800_0004, 0, 0x10000, std::ptr::null());
    println!("section={section:p} gle={}", std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
    let cpu = MapViewOfFile(section, 0x06, 0, 0, 0x10000);
    println!("cpu={cpu:p}");
    (cpu as *mut u32).write(0xDEAD_BEEF);
    println!("cpu init = {:#x}", (cpu as *mut u32).read());

    // 2. device
    let dll = LoadLibraryW(wide("d3d12.dll").as_ptr());
    let create:unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32=
        std::mem::transmute(GetProcAddress(dll,b"D3D12CreateDevice\0".as_ptr()));
    let mut dev:*mut c_void=std::ptr::null_mut();
    println!("device hr={:#x}", create(std::ptr::null_mut(),0xC000,&IID_DEV,&mut dev));
    let vt=*(dev as *const *const usize);

    // 3. OpenExistingHeapFromFileMapping (device slot 49)
    let open_heap:unsafe extern "system" fn(*mut c_void,*const c_void,*const Guid,*mut *mut c_void)->i32=
        std::mem::transmute(*vt.add(49));
    let mut heap:*mut c_void=std::ptr::null_mut();
    let hr_heap=open_heap(dev,section,&IID_HEAP,&mut heap);
    println!("OpenExistingHeapFromFileMapping hr={:#x} heap={heap:p}", hr_heap);

    // 4. CreatePlacedResource (device slot 29) — BUFFER on the pool heap
    let mut desc=[0u8;56];
    desc[0..4].copy_from_slice(&1u32.to_le_bytes());      // Dimension = BUFFER
    desc[16..24].copy_from_slice(&0x10000u64.to_le_bytes()); // Width
    desc[24..28].copy_from_slice(&1u32.to_le_bytes());    // Height
    desc[28..30].copy_from_slice(&1u16.to_le_bytes());    // DepthOrArraySize
    desc[30..32].copy_from_slice(&1u16.to_le_bytes());    // MipLevels
    desc[44..48].copy_from_slice(&1u32.to_le_bytes());    // Layout = ROW_MAJOR
    let place:unsafe extern "system" fn(*mut c_void,*mut c_void,u64,*const u8,u32,*const c_void,*const Guid,*mut *mut c_void)->i32=
        std::mem::transmute(*vt.add(29));
    let mut res:*mut c_void=std::ptr::null_mut();
    let hr_place=place(dev,heap,0,desc.as_ptr(),0,std::ptr::null(),&IID_RES,&mut res);
    println!("CreatePlacedResource(BUFFER) hr={:#x} res={res:p}", hr_place);
    // DIAG: heap desc flags (slot 8) + retry with ALLOW_UNORDERED_ACCESS
    let hvt=*(heap as *const *const usize);
    let get_desc:unsafe extern "system" fn(*mut c_void,*mut u64)=std::mem::transmute(*hvt.add(8));
    let mut hw=[0u64;6]; get_desc(heap,hw.as_mut_ptr());
    println!("heap desc size={:#x} align={:#x} flags={:#x}", hw[0],hw[4],hw[5]);
    if hr_place<0 {
        let mut d2=desc; d2[48..52].copy_from_slice(&4u32.to_le_bytes()); // ALLOW_UNORDERED_ACCESS
        let mut r2:*mut c_void=std::ptr::null_mut();
        let hr2=place(dev,heap,0,d2.as_ptr(),0,std::ptr::null(),&IID_RES,&mut r2);
        println!("CreatePlacedResource(BUFFER,UAV) hr={:#x} res={r2:p}", hr2);
        if hr2>=0 && !r2.is_null(){ res=r2; }
    }
    if res.is_null(){ println!("RESULT: placed buffer refused -> G-alt (no pool GPU VA)"); return; }

    // 5. GetGPUVirtualAddress (resource slot 11)
    let get_va:unsafe extern "system" fn(*mut c_void)->u64=std::mem::transmute(*(res as *const *const usize).add(11));
    let gpu_va=get_va(res);
    println!("GetGPUVirtualAddress = {gpu_va:#x}");

    // 6. allocator(9) + list(12) + Reset(10) + WriteBufferImmediate(66) + Close(9)
    let mk_alloc:unsafe extern "system" fn(*mut c_void,u32,*const Guid,*mut *mut c_void)->i32=std::mem::transmute(*vt.add(9));
    let mut alloc:*mut c_void=std::ptr::null_mut();
    println!("alloc hr={:#x}", mk_alloc(dev,0,&IID_ALLOC,&mut alloc));
    let mk_list:unsafe extern "system" fn(*mut c_void,u32,u32,*mut c_void,*mut c_void,*const Guid,*mut *mut c_void)->i32=std::mem::transmute(*vt.add(12));
    let mut l:*mut c_void=std::ptr::null_mut();
    println!("list hr={:#x}", mk_list(dev,1,0,alloc,std::ptr::null_mut(),&IID_LIST,&mut l));
    let lvt=*(l as *const *const usize);
    let reset:unsafe extern "system" fn(*mut c_void,*mut c_void,*mut c_void)->i32=std::mem::transmute(*lvt.add(10));
    println!("Reset hr={:#x}", reset(l,alloc,std::ptr::null_mut()));
    let param=WbiParam{dest:gpu_va,value:0,_pad:0};
    let mode=WBI_MARKER_OUT;
    let wbi:unsafe extern "system" fn(*mut c_void,u32,*const WbiParam,*const u32)=std::mem::transmute(*lvt.add(66));
    wbi(l,1,&param,&mode);
    let close:unsafe extern "system" fn(*mut c_void)->i32=std::mem::transmute(*lvt.add(9));
    println!("Close hr={:#x}", close(l));

    // 7. queue(8) + ExecuteCommandLists(10) + fence(36) + Signal(14) + SetEventOnCompletion(9) + wait
    let mut qdesc=[0u32;4]; qdesc[0]=0; qdesc[1]=0; qdesc[2]=0; qdesc[3]=1; // type=DIRECT(0),prio=0,flags=0,node=1
    let mk_queue:unsafe extern "system" fn(*mut c_void,*const u32,*const Guid,*mut *mut c_void)->i32=std::mem::transmute(*vt.add(8));
    let mut q:*mut c_void=std::ptr::null_mut();
    println!("queue hr={:#x}", mk_queue(dev,qdesc.as_ptr(),&IID_QUEUE,&mut q));
    let qvt=*(q as *const *const usize);
    let exec:unsafe extern "system" fn(*mut c_void,u32,*const *mut c_void)=std::mem::transmute(*qvt.add(10));
    exec(q,1,&l);
    let mk_fence:unsafe extern "system" fn(*mut c_void,u64,u32,*const Guid,*mut *mut c_void)->i32=std::mem::transmute(*vt.add(36));
    let mut fence:*mut c_void=std::ptr::null_mut();
    println!("fence hr={:#x}", mk_fence(dev,0,0,&IID_FENCE,&mut fence));
    let signal:unsafe extern "system" fn(*mut c_void,*mut c_void,u64)=std::mem::transmute(*qvt.add(14));
    signal(q,fence,1);
    let ev=CreateEventW(std::ptr::null(),1,0,std::ptr::null());
    let set_ev:unsafe extern "system" fn(*mut c_void,*mut c_void,u64)=std::mem::transmute(*(fence as *const *const usize).add(9));
    set_ev(fence,ev,1);
    println!("wait={:#x}", WaitForSingleObject(ev,5000));

    // 8. CPU sees the write?
    let v=(cpu as *mut u32).read();
    println!("cpu after = {v:#x} (expected 0)");
    println!("RESULT: {}", if v==0 {"PASS - WBI MARKER_OUT wrote the section"} else {"FAIL"});
    let _=call0; let _=CloseHandle;
}}