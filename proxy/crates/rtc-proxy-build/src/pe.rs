//! Minimal read-only PE parser (std only): import table, delay-import table, export table.
//! Used to (a) generate exports/<alias>.txt from the image's real imports, (b) verify that a built
//! proxy exports everything the image imports BEFORE launching (avoids a blind 0xC0000139).

pub struct Import {
    pub dll: String,
    pub name: Option<String>,
    pub ordinal: Option<u32>,
    pub delay: bool,
}

struct Sec {
    va: u32,
    vsize: u32,
    raw: u32,
    rsize: u32,
}

pub struct Pe<'a> {
    d: &'a [u8],
    secs: Vec<Sec>,
    dirs: Vec<(u32, u32)>,
    pub is64: bool,
    pub machine: u16,
}

fn rd16(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn rd32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn rd64(d: &[u8], o: usize) -> Option<u64> {
    d.get(o..o + 8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

impl<'a> Pe<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Pe<'a>, String> {
        let t = || "truncated PE".to_string();
        if d.get(0..2) != Some(&b"MZ"[..]) {
            return Err("not an MZ file".into());
        }
        let lf = rd32(d, 0x3C).ok_or_else(t)? as usize;
        if d.get(lf..lf + 4) != Some(&b"PE\0\0"[..]) {
            return Err("PE signature not found".into());
        }
        let machine = rd16(d, lf + 4).ok_or_else(t)?;
        let nsec = rd16(d, lf + 6).ok_or_else(t)? as usize;
        let osz = rd16(d, lf + 20).ok_or_else(t)? as usize;
        let opt = lf + 24;
        let magic = rd16(d, opt).ok_or_else(t)?;
        let (is64, dd_off, cnt_off) = match magic {
            0x20b => (true, opt + 112, opt + 108),
            0x10b => (false, opt + 96, opt + 92),
            _ => return Err(format!("unknown optional header magic 0x{magic:x}")),
        };
        let ndirs = rd32(d, cnt_off).ok_or_else(t)? as usize;
        let mut dirs = Vec::new();
        for i in 0..ndirs.min(16) {
            let rva = rd32(d, dd_off + 8 * i).ok_or_else(t)?;
            let size = rd32(d, dd_off + 8 * i + 4).ok_or_else(t)?;
            dirs.push((rva, size));
        }
        let mut secs = Vec::new();
        for i in 0..nsec {
            let o = opt + osz + 40 * i;
            secs.push(Sec {
                vsize: rd32(d, o + 8).ok_or_else(t)?,
                va: rd32(d, o + 12).ok_or_else(t)?,
                rsize: rd32(d, o + 16).ok_or_else(t)?,
                raw: rd32(d, o + 20).ok_or_else(t)?,
            });
        }
        Ok(Pe { d, secs, dirs, is64, machine })
    }

    fn off(&self, rva: u32) -> Option<usize> {
        for s in &self.secs {
            let sz = s.vsize.max(s.rsize);
            if rva >= s.va && rva < s.va.wrapping_add(sz) {
                return Some((rva - s.va + s.raw) as usize);
            }
        }
        None
    }

    fn cstr(&self, rva: u32) -> Option<String> {
        let o = self.off(rva)?;
        let tail = self.d.get(o..)?;
        let end = tail.iter().position(|&b| b == 0)?;
        Some(String::from_utf8_lossy(&tail[..end]).into_owned())
    }

    pub fn imports(&self) -> Vec<Import> {
        let mut out = Vec::new();
        if let Some(&(rva, _)) = self.dirs.get(1) {
            if rva != 0 {
                self.walk(rva, false, &mut out);
            }
        }
        if let Some(&(rva, _)) = self.dirs.get(13) {
            if rva != 0 {
                self.walk(rva, true, &mut out);
            }
        }
        out
    }

    fn walk(&self, rva: u32, delay: bool, out: &mut Vec<Import>) {
        let d = self.d;
        let Some(mut o) = self.off(rva) else { return };
        let step = if delay { 32 } else { 20 };
        loop {
            let (name_rva, thunk_rva) = if delay {
                let Some(attrs) = rd32(d, o) else { break };
                if attrs & 1 == 0 {
                    break; // VA-based (very old) delay descriptors: not supported
                }
                (rd32(d, o + 4), rd32(d, o + 16)) // DllNameRVA, ImportNameTableRVA
            } else {
                let oft = rd32(d, o);
                let ft = rd32(d, o + 16);
                (rd32(d, o + 12), match oft {
                    Some(v) if v != 0 => Some(v),
                    _ => ft,
                })
            };
            let (Some(name_rva), Some(thunk_rva)) = (name_rva, thunk_rva) else { break };
            if name_rva == 0 {
                break;
            }
            let Some(dll) = self.cstr(name_rva) else { break };
            if let Some(mut t) = self.off(thunk_rva) {
                loop {
                    let v = if self.is64 {
                        match rd64(d, t) {
                            Some(v) => v,
                            None => break,
                        }
                    } else {
                        match rd32(d, t) {
                            Some(v) => v as u64,
                            None => break,
                        }
                    };
                    if v == 0 {
                        break;
                    }
                    let by_ord = if self.is64 { (v >> 63) & 1 == 1 } else { (v >> 31) & 1 == 1 };
                    if by_ord {
                        out.push(Import { dll: dll.clone(), name: None, ordinal: Some((v & 0xFFFF) as u32), delay });
                    } else if let Some(n) = self.cstr((v as u32).wrapping_add(2)) {
                        out.push(Import { dll: dll.clone(), name: Some(n), ordinal: None, delay });
                    }
                    t += if self.is64 { 8 } else { 4 };
                }
            }
            o += step;
        }
    }

    /// (exported names, exported ordinals)
    pub fn exports(&self) -> (Vec<String>, Vec<u32>) {
        let d = self.d;
        let mut names = Vec::new();
        let mut ords = Vec::new();
        let Some(&(rva, _)) = self.dirs.first() else { return (names, ords) };
        if rva == 0 {
            return (names, ords);
        }
        let Some(o) = self.off(rva) else { return (names, ords) };
        let base = rd32(d, o + 16).unwrap_or(0);
        let nfunc = rd32(d, o + 20).unwrap_or(0) as usize;
        let nnames = rd32(d, o + 24).unwrap_or(0) as usize;
        let funcs = rd32(d, o + 28).unwrap_or(0);
        let nametab = rd32(d, o + 32).unwrap_or(0);
        if let Some(fo) = self.off(funcs) {
            for i in 0..nfunc {
                if rd32(d, fo + 4 * i).unwrap_or(0) != 0 {
                    ords.push(base + i as u32);
                }
            }
        }
        if let Some(no) = self.off(nametab) {
            for i in 0..nnames {
                if let Some(nr) = rd32(d, no + 4 * i) {
                    if let Some(n) = self.cstr(nr) {
                        names.push(n);
                    }
                }
            }
        }
        (names, ords)
    }
}
