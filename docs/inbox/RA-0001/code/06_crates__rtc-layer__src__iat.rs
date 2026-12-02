// crates/rtc-layer/src/iat.rs
use crate::tramp;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

#[link(name = "kernel32")]
extern "system" {
    fn VirtualProtect(addr: *mut c_void, n: usize, new: u32, old: *mut u32) -> i32;
}

pub struct Patched {
    pub symbol: String,
    pub slot_rva: u32,
    pub orig: usize,
    pub idx: usize,
}

unsafe fn rd32(p: usize) -> u32 { *(p as *const u32) }
unsafe fn rd64(p: usize) -> u64 { *(p as *const u64) }
unsafe fn cstr(p: usize) -> &'static [u8] {
    let mut n = 0;
    while *((p + n) as *const u8) != 0 { n += 1; }
    std::slice::from_raw_parts(p as *const u8, n)
}

/// Walks the import directory of the main image, finds the descriptor for "dll" and swaps
/// every matching slot for rtc_tramp_<idx>. dry = true -> only report, patch nothing.
pub unsafe fn patch_module(base: usize, dll: &str, syms: &[(String, String)], first_idx: usize, dry: bool)
    -> Result<Vec<Patched>, String>
{
    let nt = base + rd32(base + 0x3C) as usize;
    if rd32(nt) != 0x0000_4550 { return Err("bad NT signature".into()); }
    // OptionalHeader (PE32+) starts at nt+24, DataDirectory[1] (imports) at +112+8
    let imp_rva = rd32(nt + 24 + 120) as usize;
    if imp_rva == 0 { return Err("no import directory".into()); }

    let mut out = Vec::new();
    let mut desc = base + imp_rva;                     // IMAGE_IMPORT_DESCRIPTOR, 20 bytes each
    loop {
        let name_rva = rd32(desc + 12) as usize;
        if name_rva == 0 { break; }
        if cstr(base + name_rva).eq_ignore_ascii_case(dll.as_bytes()) {
            let oft = rd32(desc) as usize;             // OriginalFirstThunk (names)
            let ft = rd32(desc + 16) as usize;         // FirstThunk (the IAT itself)
            let int_base = base + if oft != 0 { oft } else { ft };
            let iat_base = base + ft;
            let mut i = 0usize;
            loop {
                let ent = rd64(int_base + i * 8);
                if ent == 0 { break; }
                if ent >> 63 == 0 {                    // by name (ordinals are skipped)
                    let sym = cstr(base + (ent as usize & 0x7FFF_FFFF) + 2); // skip 2-byte hint
                    if let Some(pos) = syms.iter().position(|(k, m)| k.as_bytes() == sym && m != "off") {
                        let slot = iat_base + i * 8;
                        let idx = first_idx + pos;
                        let orig = rd64(slot) as usize;
                        if !dry {
                            let t = tramp::tramp_addr(idx).ok_or("more hooks than trampolines (raise MAX_HOOKS)")?;
                            tramp::RTC_ORIG[idx].store(orig, Ordering::SeqCst);   // 1) remember original
                            let mut old = 0u32;
                            if VirtualProtect(slot as *mut c_void, 8, 0x04, &mut old) == 0 {
                                return Err(format!("VirtualProtect failed on slot 0x{:x}", slot - base));
                            }
                            (*(slot as *const AtomicUsize)).swap(t, Ordering::SeqCst); // 2) swap atomically
                            let mut tmp = 0u32;
                            VirtualProtect(slot as *mut c_void, 8, old, &mut tmp);
                        }
                        out.push(Patched {
                            symbol: String::from_utf8_lossy(sym).into_owned(),
                            slot_rva: (slot - base) as u32,
                            orig,
                            idx,
                        });
                    }
                }
                i += 1;
            }
        }
        desc += 20;
    }
    Ok(out)
}
