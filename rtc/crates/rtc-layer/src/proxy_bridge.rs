//! crates/rtc-layer/src/proxy_bridge.rs  (NEW file, mode B)
//!
//! Central dispatcher, PULL side. The proxies only bump atomics; this module, called from the
//! layer's existing writer thread on every tick, reads them through `rtc_proxy_info()` and prints
//! extra log lines next to the existing `T`/`ARGS` lines. No counters or logger are duplicated.
//!
//! Needs next to it:  crates/shared/proxy_abi.rs  (byte-identical copy of proxy/shared/proxy_abi.rs)
//! Config (layer.toml):
//!     [proxy]
//!     modules   = "alloc_shim,gfx_x,apu_x,audio_x,chad_x,gfx_extra,cred_x"
//!     alloc_shim = "alloc_shim.dll"      # optional per-alias file name (default: <alias>.dll)
//!
//! Log lines produced (all prefixed with P so they never collide with the v0 vocabulary):
//!   PROXY  module= dll= abi= n=                    once, when the proxy is first seen loaded
//!   PFIRST module= symbol= kind= caller_rva= ret= a=   first observed call of each export
//!   PT     t= module= calls=sym:delta,...         per-tick call deltas (only non-zero)
//!   PARGS  module= symbol= n= a= caller_rva= ret= once, with the layer's own ARGS dump
//!   PMISS  module= dll=                            module not loaded after 2 s (never imported / not found)
//!   PERR   module= ...                             ABI mismatch
#![allow(non_snake_case, dead_code)]

use crate::config::Config;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::Ordering::Relaxed;

#[path = "../../shared/proxy_abi.rs"]
mod abi;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, name: *const u8) -> *const c_void;
}

struct Mod {
    alias: String,
    dll: String,
    wide: Vec<u16>,
    info: *const abi::Info,
    announced: bool,
    bad_abi: bool,
    missing_reported: bool,
    seen: Vec<bool>,
    prev: Vec<u64>,
}

pub struct Bridge {
    mods: Vec<Mod>,
}

// `info` points into a proxy DLL's static data; the Bridge is only used from the writer thread.
unsafe impl Send for Bridge {}

fn cstr(p: *const u8) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0usize;
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned()
    }
}

fn kind_name(k: u32) -> &'static str {
    match k {
        abi::KIND_TYPED => "typed",
        abi::KIND_STUB => "stub",
        abi::KIND_FORWARD => "forward",
        _ => "?",
    }
}

impl Bridge {
    /// None when the config has no [proxy] modules (mode A): the bridge costs nothing then.
    pub fn from_cfg(cfg: &Config) -> Option<Bridge> {
        let list = cfg.get("proxy", "modules")?;
        let mut mods = Vec::new();
        for alias in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let dll = cfg.get("proxy", alias).map(str::to_string).unwrap_or_else(|| format!("{alias}.dll"));
            let wide: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
            mods.push(Mod {
                alias: alias.to_string(),
                dll,
                wide,
                info: std::ptr::null(),
                announced: false,
                bad_abi: false,
                missing_reported: false,
                seen: Vec::new(),
                prev: Vec::new(),
            });
        }
        if mods.is_empty() {
            None
        } else {
            Some(Bridge { mods })
        }
    }

    /// Call from the writer thread on every tick. `t` = seconds since logger start.
    pub fn tick<W: Write>(&mut self, w: &mut W, t: f64) {
        for m in self.mods.iter_mut() {
            let ip = unsafe { resolve(m) };
            let Some(ip) = ip else {
                if !m.missing_reported && t > 2.0 {
                    m.missing_reported = true;
                    let _ = writeln!(w, "PMISS module={} dll={}", m.alias, m.dll);
                }
                continue;
            };
            let info = unsafe { &*ip };
            if info.abi != abi::ABI_VERSION {
                if !m.bad_abi {
                    m.bad_abi = true;
                    let _ = writeln!(w, "PERR module={} abi={} expected={}", m.alias, info.abi, abi::ABI_VERSION);
                }
                continue;
            }
            let n = info.n as usize;
            if !m.announced {
                m.announced = true;
                m.seen = vec![false; n];
                m.prev = vec![0; n];
                let _ = writeln!(w, "PROXY module={} dll={} abi={} n={}", m.alias, m.dll, info.abi, n);
            }
            let mut s = String::new();
            for i in 0..n.min(m.seen.len()) {
                let slot = unsafe { &*info.slots.add(i) };
                let calls = slot.calls.load(Relaxed);
                if calls > m.prev[i] {
                    s.push_str(&format!("{}:{},", cstr(slot.name), calls - m.prev[i]));
                    m.prev[i] = calls;
                }
                if calls > 0 && !m.seen[i] {
                    m.seen[i] = true;
                    let sm = &slot.samples[0];
                    // `kind=` is the *declared* slot type; `fwd_hits` is how many calls really took
                    // the forward path. A declared `fwd=` slot with the gate OFF has fwd_hits=0 and
                    // its return is the stub's, so the log never claims a forward that did not run.
                    let _ = writeln!(
                        w,
                        "PFIRST module={} symbol={} kind={} fwd_hits={} caller_rva=0x{:x} ret=0x{:x} a=0x{:x},0x{:x},0x{:x},0x{:x}",
                        m.alias,
                        cstr(slot.name),
                        kind_name(slot.kind),
                        slot.fwd_hits.load(Relaxed),
                        sm.caller_rva.load(Relaxed),
                        sm.ret.load(Relaxed),
                        sm.args[0].load(Relaxed),
                        sm.args[1].load(Relaxed),
                        sm.args[2].load(Relaxed),
                        sm.args[3].load(Relaxed),
                    );
                }
            }
            if !s.is_empty() {
                let _ = writeln!(w, "PT t={t:.3} module={} calls={s}", m.alias);
            }
        }
    }

    /// Call once at the same moment the layer dumps its own sampled ARGS (~10 ticks).
    pub fn dump_args<W: Write>(&mut self, w: &mut W) {
        for m in self.mods.iter_mut() {
            let Some(ip) = (unsafe { resolve(m) }) else { continue };
            let info = unsafe { &*ip };
            if info.abi != abi::ABI_VERSION {
                continue;
            }
            for i in 0..info.n as usize {
                let slot = unsafe { &*info.slots.add(i) };
                let calls = slot.calls.load(Relaxed);
                let k = (calls as usize).min(abi::SAMPLES);
                for j in 0..k {
                    let sm = &slot.samples[j];
                    let _ = writeln!(
                        w,
                        "PARGS module={} symbol={} calls={} n={} a=0x{:x},0x{:x},0x{:x},0x{:x} caller_rva=0x{:x} ret=0x{:x}",
                        m.alias,
                        cstr(slot.name),
                        calls,
                        j,
                        sm.args[0].load(Relaxed),
                        sm.args[1].load(Relaxed),
                        sm.args[2].load(Relaxed),
                        sm.args[3].load(Relaxed),
                        sm.caller_rva.load(Relaxed),
                        sm.ret.load(Relaxed),
                    );
                }
            }
        }
    }
}

/// GetModuleHandleW does not load anything and does not add a reference: if the image never
/// imported this module the answer is simply "not there".
unsafe fn resolve(m: &mut Mod) -> Option<*const abi::Info> {
    if m.info.is_null() {
        let h = GetModuleHandleW(m.wide.as_ptr());
        if h.is_null() {
            return None;
        }
        let p = GetProcAddress(h, b"rtc_proxy_info\0".as_ptr());
        if p.is_null() {
            return None;
        }
        let f: extern "C" fn() -> *const abi::Info = std::mem::transmute(p);
        m.info = f();
    }
    if m.info.is_null() {
        None
    } else {
        Some(m.info)
    }
}
