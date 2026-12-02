// crates/rtc-layer/src/allocator.rs   (Phase 2+; not wired into the hooks in v0)
#![allow(dead_code)]
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::RwLock;

pub const TILE: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class { Unknown, StaticGpu, Stream, HotBig, Readback, AccelStruct }

#[derive(Clone, Copy, Debug)]
pub enum Backing {
    /// VirtualAlloc(MEM_RESERVE|MEM_COMMIT|MEM_WRITE_WATCH): VirtualFree-compatible, write-watch works.
    PrivateWriteWatch,
    /// view of a pagefile-backed section mapped with MapViewOfFile3 into a placeholder (64 KB granularity).
    SectionView { pool_off: u64 },
}

#[derive(Clone, Debug)]
pub struct Region {
    pub base: usize,
    pub size: usize,
    pub backing: Backing,
    pub class: Class,
    pub heat: u8,              // EWMA of "dirty" per frame, see update_heat
    pub last_dirty_frame: u64,
    pub frozen: bool,          // tracking dropped: copied once, considered static
}

pub struct Registry {
    regions: RwLock<BTreeMap<usize, Region>>,
}

impl Registry {
    pub const fn new() -> Self { Registry { regions: RwLock::new(BTreeMap::new()) } }

    pub fn insert(&self, r: Region) { self.regions.write().unwrap().insert(r.base, r); }
    pub fn remove(&self, base: usize) -> Option<Region> { self.regions.write().unwrap().remove(&base) }

    /// Region containing addr (range query: the last base <= addr).
    pub fn find(&self, addr: usize) -> Option<Region> {
        let g = self.regions.read().unwrap();
        g.range(..=addr).next_back().filter(|(_, r)| addr < r.base + r.size).map(|(_, r)| r.clone())
    }
}

/// Policy hook. The reference-equivalent conservative policy shadows everything.
pub trait Policy {
    fn on_alloc(&self, size: usize, align: usize, flags: u64) -> Backing;
    fn classify(&self, r: &Region) -> Class;
}
pub struct Conservative;
impl Policy for Conservative {
    fn on_alloc(&self, _s: usize, _a: usize, _f: u64) -> Backing { Backing::PrivateWriteWatch }
    fn classify(&self, _r: &Region) -> Class { Class::Unknown }
}

/// h' = h - h/4 + 48*dirty. Saturates at 192 when dirty every frame; decays below 12 in ~10 frames.
pub fn update_heat(h: u8, dirty: bool) -> u8 {
    h.saturating_sub(h >> 2).saturating_add(if dirty { 48 } else { 0 })
}
pub fn classify_by_heat(h: u8) -> Class {
    if h >= 128 { Class::Stream } else if h < 8 { Class::StaticGpu } else { Class::HotBig }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetWriteWatch(flags: u32, base: *mut c_void, size: usize, addrs: *mut *mut c_void,
                     count: *mut usize, gran: *mut u32) -> u32;
}

/// Drains the dirty pages of a MEM_WRITE_WATCH region (ascending order).
/// WRITE_WATCH_FLAG_RESET resets only the pages that were returned, so a write between
/// this call and the copy re-marks the page: nothing is lost. MUST run synchronously
/// before the submission that reads the memory (correctness), not lagged.
pub unsafe fn drain_dirty(base: usize, size: usize, out: &mut Vec<usize>) {
    let end = base + size;
    let mut cur = base;
    let mut buf: [*mut c_void; 4096] = [std::ptr::null_mut(); 4096];
    while cur < end {
        let mut count = buf.len();
        let mut gran = 0u32;
        let r = GetWriteWatch(1 /* RESET */, cur as *mut c_void, end - cur, buf.as_mut_ptr(), &mut count, &mut gran);
        if r != 0 { break; }
        for i in 0..count { out.push(buf[i] as usize); }
        if count < buf.len() { break; }
        cur = buf[count - 1] as usize + gran as usize;
    }
}

/// Merges ascending page addresses into (start, len) ranges; gaps up to "gap" bytes are bridged
/// (extra bytes are the price for fewer copy commands).
pub fn coalesce(pages: &[usize], page: usize, gap: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &p in pages {
        match out.last_mut() {
            Some((s, l)) if p <= *s + *l + gap => *l = p + page - *s,
            _ => out.push((p, page)),
        }
    }
    out
}
