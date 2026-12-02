//! iat_callsites.rs — РАЗОВЫЙ СТАТИЧЕСКИЙ помощник для RQ-0006 (std-only, один файл, без Cargo, без сети).
//!
//! Зачем: логи (ledger/code_bytes/backtrace) не называют нетипизированный вызов перед IMG+0x1d8e505. Это можно
//! выяснить БЕЗ нового запуска: найти в образе вызовы импортов (`call [rip+IAT]`, `call thunk`, `mov reg,[rip+IAT]`)
//! рядом с каждым кадром backtrace и сопоставить слот IAT с именем `dll!функция`. Реальные имена импортов proxy-модулей
//! (то, что в вашем exports/alloc_shim.txt и что мне неизвестно) тоже берутся отсюда: режим `--list`.
//!
//! Безопасность: образ открывается ТОЛЬКО на чтение (File::open), ничего не копируется и не пишется,
//! в вывод попадают только RVA, имена импортов и счётчики. Реальных имён модулей в этом файле НЕТ:
//! список proxy-модулей вы передаёте в командной строке (`--proxy a,b,c`; берите из локального proxy/modules.toml).
//!
//! Сборка:   rustc -O iat_callsites.rs            (тесты: rustc --test iat_callsites.rs && ./iat_callsites)
//! Запуск (PowerShell, пути — ваши локальные, в бриф их не вставляйте):
//!   iat_callsites.exe <image.exe> --list --proxy alloc_shim,gfx_x,apu_x,audio_x,chad_x,gfx_extra,cred_x
//!   iat_callsites.exe <image.exe> --bt 0x1d8e505,0x1d8e4b4,0x96866f,0x56eba8,0x56eb27 --back 0x140 --proxy <тот же список>
//!   iat_callsites.exe <image.exe> --range 0x1d8e3c0 0x1d8e510 --proxy <тот же список> [--calls]
//!
//! ЧЕСТНЫЕ ОГРАНИЧЕНИЯ (это байтовый поиск шаблонов, НЕ дизассемблер):
//! * Ищутся только: `ff 15 rel32` (call [rip+IAT]), `ff 25 rel32` (jmp [rip+IAT]), `48|4c 8b modrm(rip) rel32`
//!   (mov reg,[rip+IAT]) и `e8 rel32` на «import thunk» (`ff 25`). Попадание засчитывается только если адрес слота
//!   ТОЧНО совпал с слотом таблицы импорта — случайные совпадения практически исключены, но промахи возможны
//!   (вызовы через vtable/регистры/указатели, загруженные раньше).
//! * Окно поиска перед кадром — это байты ПЕРЕД адресом возврата в том же разделе; границы функций не определяются.
//! * Таблица импорта читается и обычная, и delay-import. PE32+ (x64) only.
//! * Метки результата: найденный импорт рядом = HYPOTHESIS (кандидат), не доказательство причины int3.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

// ---------------------------------------------------------------- чтение «по смещению»

pub trait ReadAt {
    /// Читает до `len` байт со смещения `off` (меньше — если файл короче).
    fn read_at(&mut self, off: u64, len: usize) -> io::Result<Vec<u8>>;
}

impl<T: Read + Seek> ReadAt for T {
    fn read_at(&mut self, off: u64, len: usize) -> io::Result<Vec<u8>> {
        self.seek(SeekFrom::Start(off))?;
        let mut v = Vec::with_capacity(len);
        self.by_ref().take(len as u64).read_to_end(&mut v)?;
        Ok(v)
    }
}

fn u16le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64le(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

// ---------------------------------------------------------------- PE

#[derive(Debug, Clone)]
pub struct Section {
    pub va: u32,
    pub vsize: u32,
    pub raw: u32,
    pub rawsize: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub dll: String,
    pub func: String,
}

#[derive(Debug)]
pub struct Pe {
    pub image_base: u64,
    pub sections: Vec<Section>,
    pub headers_end: u32,
    /// RVA слота IAT → импорт
    pub slots: HashMap<u32, Import>,
}

impl Pe {
    pub fn rva_to_off(&self, rva: u32) -> Option<u64> {
        for s in &self.sections {
            if rva >= s.va && rva - s.va < s.rawsize.min(s.vsize.max(s.rawsize)) {
                return Some(s.raw as u64 + (rva - s.va) as u64);
            }
        }
        if rva < self.headers_end {
            return Some(rva as u64);
        }
        None
    }

    /// Сколько байт, начиная с `rva`, лежит в одном разделе файла.
    pub fn contiguous_len(&self, rva: u32) -> u32 {
        for s in &self.sections {
            if rva >= s.va && rva - s.va < s.rawsize {
                return s.rawsize - (rva - s.va);
            }
        }
        0
    }

    pub fn read_rva<R: ReadAt>(&self, r: &mut R, rva: u32, len: usize) -> Option<Vec<u8>> {
        let off = self.rva_to_off(rva)?;
        let v = r.read_at(off, len).ok()?;
        if v.is_empty() {
            None
        } else {
            Some(v)
        }
    }

    fn cstr<R: ReadAt>(&self, r: &mut R, rva: u32) -> Option<String> {
        let b = self.read_rva(r, rva, 256)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Some(String::from_utf8_lossy(&b[..end]).into_owned())
    }

    pub fn parse<R: ReadAt>(r: &mut R) -> Result<Pe, String> {
        let dos = r.read_at(0, 0x40).map_err(|e| e.to_string())?;
        if dos.get(0..2) != Some(b"MZ") {
            return Err("not an MZ file".into());
        }
        let e_lfanew = u32le(&dos, 0x3c).ok_or("short DOS header")? as u64;
        let nt = r.read_at(e_lfanew, 0x1000).map_err(|e| e.to_string())?;
        if nt.get(0..4) != Some(b"PE\0\0") {
            return Err("PE signature not found".into());
        }
        let machine = u16le(&nt, 4).ok_or("short")?;
        let nsec = u16le(&nt, 6).ok_or("short")? as usize;
        let opt_size = u16le(&nt, 20).ok_or("short")? as usize;
        let opt = 24usize;
        if u16le(&nt, opt) != Some(0x20b) {
            return Err(format!("PE32+ (x64) only; machine={machine:#x}"));
        }
        let image_base = u64le(&nt, opt + 24).ok_or("short")?;
        let headers_end = u32le(&nt, opt + 60).unwrap_or(0x400);
        let dir = |i: usize| -> (u32, u32) {
            let o = opt + 112 + 8 * i;
            (u32le(&nt, o).unwrap_or(0), u32le(&nt, o + 4).unwrap_or(0))
        };
        let mut sections = Vec::new();
        let st = opt + opt_size;
        for i in 0..nsec {
            let o = st + 40 * i;
            sections.push(Section {
                vsize: u32le(&nt, o + 8).ok_or("short section table")?,
                va: u32le(&nt, o + 12).ok_or("short section table")?,
                rawsize: u32le(&nt, o + 16).ok_or("short section table")?,
                raw: u32le(&nt, o + 20).ok_or("short section table")?,
            });
        }
        let mut pe = Pe { image_base, sections, headers_end, slots: HashMap::new() };

        // обычные импорты
        let (imp_rva, _imp_size) = dir(1);
        if imp_rva != 0 {
            let mut i = 0u32;
            loop {
                let Some(d) = pe.read_rva(r, imp_rva + 20 * i, 20) else { break };
                if d.len() < 20 {
                    break;
                }
                let (oft, name, ft) = (u32le(&d, 0).unwrap(), u32le(&d, 12).unwrap(), u32le(&d, 16).unwrap());
                if name == 0 && ft == 0 {
                    break;
                }
                let dll = pe.cstr(r, name).unwrap_or_else(|| "?".into());
                pe.read_thunks(r, &dll, if oft != 0 { oft } else { ft }, ft);
                i += 1;
                if i > 4096 {
                    break;
                }
            }
        }
        // delay-import (если есть)
        let (dly_rva, _) = dir(13);
        if dly_rva != 0 {
            let mut i = 0u32;
            loop {
                let Some(d) = pe.read_rva(r, dly_rva + 32 * i, 32) else { break };
                if d.len() < 32 {
                    break;
                }
                let attrs = u32le(&d, 0).unwrap();
                let (name, iat, int) = (u32le(&d, 4).unwrap(), u32le(&d, 12).unwrap(), u32le(&d, 16).unwrap());
                if name == 0 {
                    break;
                }
                let fix = |v: u32| if attrs & 1 == 0 { v.wrapping_sub(image_base as u32) } else { v };
                let dll = pe.cstr(r, fix(name)).unwrap_or_else(|| "?".into());
                pe.read_thunks(r, &format!("{dll}(delay)"), fix(int), fix(iat));
                i += 1;
                if i > 4096 {
                    break;
                }
            }
        }
        Ok(pe)
    }

    fn read_thunks<R: ReadAt>(&mut self, r: &mut R, dll: &str, int_rva: u32, iat_rva: u32) {
        let mut j = 0u32;
        loop {
            let Some(t) = self.read_rva(r, int_rva + 8 * j, 8) else { break };
            if t.len() < 8 {
                break;
            }
            let v = u64le(&t, 0).unwrap();
            if v == 0 {
                break;
            }
            let func = if v >> 63 == 1 {
                format!("#ordinal{}", v & 0xFFFF)
            } else {
                self.cstr(r, (v & 0x7FFF_FFFF) as u32 + 2).unwrap_or_else(|| "?".into())
            };
            self.slots.insert(iat_rva + 8 * j, Import { dll: dll.to_string(), func });
            j += 1;
            if j > 65536 {
                break;
            }
        }
    }
}

// ---------------------------------------------------------------- поиск шаблонов

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub rva: u32,
    pub kind: &'static str,
    pub import: Option<Import>,
    pub target: Option<u32>,
}

fn rel_target(end_rva: u32, rel: i32) -> u32 {
    (end_rva as i64 + rel as i64) as u32
}

/// Ищет в [lo, hi) шаблоны вызовов импортов. `calls=true` — дополнительно выводить обычные `e8` вызовы.
pub fn scan<R: ReadAt>(pe: &Pe, r: &mut R, lo: u32, hi: u32, calls: bool) -> Vec<Hit> {
    let mut out = Vec::new();
    if hi <= lo {
        return out;
    }
    // Окно может начинаться до раздела (например, у самого начала .text): сдвигаем начало к первому отображённому байту.
    let mut lo = lo;
    if pe.rva_to_off(lo).is_none() {
        match pe.sections.iter().filter(|s| s.va > lo && s.va < hi).map(|s| s.va).min() {
            Some(v) => lo = v,
            None => return out,
        }
    }
    let avail = pe.contiguous_len(lo);
    let want = ((hi - lo) as usize + 8).min(avail as usize);
    let Some(b) = pe.read_rva(r, lo, want) else { return out };
    let imp = |slot: u32| pe.slots.get(&slot).cloned();
    for i in 0..b.len() {
        let rva = lo + i as u32;
        if rva >= hi {
            break;
        }
        let rest = &b[i..];
        if rest.len() >= 6 && rest[0] == 0xFF && (rest[1] == 0x15 || rest[1] == 0x25) {
            let rel = i32::from_le_bytes(rest[2..6].try_into().unwrap());
            let slot = rel_target(rva + 6, rel);
            if let Some(im) = imp(slot) {
                out.push(Hit { rva, kind: if rest[1] == 0x15 { "call [iat]" } else { "jmp [iat]" }, import: Some(im), target: Some(slot) });
            }
        } else if rest.len() >= 7 && (rest[0] == 0x48 || rest[0] == 0x4C) && rest[1] == 0x8B && (rest[2] & 0xC7) == 0x05 {
            let rel = i32::from_le_bytes(rest[3..7].try_into().unwrap());
            let slot = rel_target(rva + 7, rel);
            if let Some(im) = imp(slot) {
                out.push(Hit { rva, kind: "mov reg,[iat]", import: Some(im), target: Some(slot) });
            }
        } else if rest.len() >= 5 && rest[0] == 0xE8 {
            let rel = i32::from_le_bytes(rest[1..5].try_into().unwrap());
            let tgt = rel_target(rva + 5, rel);
            // import thunk: `ff 25 rel32` (1 уровень)
            let mut resolved = None;
            if let Some(t) = pe.read_rva(r, tgt, 6) {
                if t.len() >= 6 && t[0] == 0xFF && t[1] == 0x25 {
                    let r2 = i32::from_le_bytes(t[2..6].try_into().unwrap());
                    resolved = imp(rel_target(tgt + 6, r2));
                }
            }
            if resolved.is_some() {
                out.push(Hit { rva, kind: "call thunk->iat", import: resolved, target: Some(tgt) });
            } else if calls {
                out.push(Hit { rva, kind: "call rel32", import: None, target: Some(tgt) });
            }
        }
    }
    out
}

// ---------------------------------------------------------------- CLI

fn stem(s: &str) -> String {
    let l = s.to_ascii_lowercase();
    l.strip_suffix(".dll").unwrap_or(&l).trim_end_matches("(delay)").trim_end_matches(".dll").to_string()
}

fn is_proxy(dll: &str, proxy: &[String]) -> bool {
    let s = stem(dll);
    proxy.iter().any(|p| *p == s)
}

pub fn parse_num(s: &str) -> Option<u32> {
    let t = s.trim().trim_start_matches("IMG+").trim_start_matches("img+");
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn fmt_hit(h: &Hit, frame: Option<u32>, proxy: &[String]) -> String {
    let who = match &h.import {
        Some(im) => format!("{}{}!{}", if is_proxy(&im.dll, proxy) { "*" } else { "" }, im.dll, im.func),
        None => format!("(internal) -> IMG+{:#x}", h.target.unwrap_or(0)),
    };
    let dist = match frame {
        Some(f) if h.rva <= f => format!(" (-{:#x})", f - h.rva),
        Some(f) => format!(" (+{:#x})", h.rva - f),
        None => String::new(),
    };
    format!("  IMG+{:#x}{dist} {:<15} {who}", h.rva, h.kind)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: iat_callsites <image> (--list | --range LO HI | --bt RVA,RVA,.. [--back N]) [--proxy a,b,c] [--calls]");
        std::process::exit(2);
    }
    let path = &args[0];
    let mut mode = String::new();
    let (mut lo, mut hi, mut back) = (0u32, 0u32, 0x100u32);
    let mut bt: Vec<u32> = Vec::new();
    let mut proxy: Vec<String> = Vec::new();
    let mut calls = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list" => mode = "list".into(),
            "--range" => {
                mode = "range".into();
                lo = parse_num(args.get(i + 1).map(|s| s.as_str()).unwrap_or("")).unwrap_or(0);
                hi = parse_num(args.get(i + 2).map(|s| s.as_str()).unwrap_or("")).unwrap_or(0);
                i += 2;
            }
            "--bt" => {
                mode = "bt".into();
                bt = args.get(i + 1).map(|s| s.split(',').filter_map(parse_num).collect()).unwrap_or_default();
                i += 1;
            }
            "--back" => {
                back = parse_num(args.get(i + 1).map(|s| s.as_str()).unwrap_or("")).unwrap_or(0x100);
                i += 1;
            }
            "--proxy" => {
                proxy = args.get(i + 1).map(|s| s.split(',').map(stem).collect()).unwrap_or_default();
                i += 1;
            }
            "--calls" => calls = true,
            other => {
                eprintln!("unknown arg {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let mut f = match File::open(path) {
        Ok(f) => f, // только чтение
        Err(e) => {
            eprintln!("open: {e}");
            std::process::exit(1);
        }
    };
    let pe = match Pe::parse(&mut f) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("parse: {e}");
            std::process::exit(1);
        }
    };
    println!("# image_base={:#x} sections={} import_slots={}", pe.image_base, pe.sections.len(), pe.slots.len());
    match mode.as_str() {
        "list" => {
            let mut by: std::collections::BTreeMap<String, Vec<(u32, String)>> = Default::default();
            for (slot, im) in &pe.slots {
                by.entry(im.dll.clone()).or_default().push((*slot, im.func.clone()));
            }
            for (dll, mut v) in by {
                v.sort();
                let p = is_proxy(&dll, &proxy);
                println!("{}{dll}: {} imports", if p { "*" } else { " " }, v.len());
                if p {
                    for (slot, func) in v {
                        println!("    {func}    (iat_rva={slot:#x})");
                    }
                }
            }
            if proxy.is_empty() {
                println!("# pass --proxy a,b,c to print the import names of those modules");
            }
        }
        "range" => {
            for h in scan(&pe, &mut f, lo, hi, calls) {
                println!("{}", fmt_hit(&h, None, &proxy));
            }
        }
        "bt" => {
            for (k, fr) in bt.iter().enumerate() {
                let from = fr.saturating_sub(back);
                println!("frame {k}: IMG+{fr:#x}  window [IMG+{from:#x}, IMG+{fr:#x}]");
                let hits = scan(&pe, &mut f, from, *fr + 1, calls);
                if hits.is_empty() {
                    println!("  (no import call patterns in window; HYPOTHESIS: calls are internal or indirect)");
                }
                for h in &hits {
                    println!("{}", fmt_hit(h, Some(*fr), &proxy));
                }
                if let Some(last) = hits.iter().rev().find(|h| h.import.is_some()) {
                    let im = last.import.as_ref().unwrap();
                    println!("  nearest import call before this frame: {}!{}{}", im.dll, im.func, if is_proxy(&im.dll, &proxy) { "   <== PROXY MODULE" } else { "" });
                }
            }
        }
        _ => eprintln!("choose --list, --range or --bt"),
    }
}

// ---------------------------------------------------------------- тесты на синтетическом PE

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn w16(b: &mut [u8], o: usize, v: u16) {
        b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn w32(b: &mut [u8], o: usize, v: u32) {
        b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn w64(b: &mut [u8], o: usize, v: u64) {
        b[o..o + 8].copy_from_slice(&v.to_le_bytes());
    }

    /// .text VA 0x1000 raw 0x400; .idata VA 0x2000 raw 0x600. Импорты: shim.dll!XMemVirtualQuery, shim.dll!XMemFoo.
    fn synthetic() -> Vec<u8> {
        let mut b = vec![0u8; 0x800];
        b[0..2].copy_from_slice(b"MZ");
        w32(&mut b, 0x3c, 0x80);
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        w16(&mut b, 0x84, 0x8664);
        w16(&mut b, 0x86, 2); // sections
        w16(&mut b, 0x80 + 20, 240); // size of optional header
        let opt = 0x80 + 24;
        w16(&mut b, opt, 0x20b);
        w64(&mut b, opt + 24, 0x1_4000_0000);
        w32(&mut b, opt + 60, 0x400);
        w32(&mut b, opt + 112 + 8, 0x2000); // import dir RVA
        w32(&mut b, opt + 112 + 12, 40);
        let st = opt + 240;
        // .text
        w32(&mut b, st + 8, 0x200);
        w32(&mut b, st + 12, 0x1000);
        w32(&mut b, st + 16, 0x200);
        w32(&mut b, st + 20, 0x400);
        // .idata
        w32(&mut b, st + 40 + 8, 0x200);
        w32(&mut b, st + 40 + 12, 0x2000);
        w32(&mut b, st + 40 + 16, 0x200);
        w32(&mut b, st + 40 + 20, 0x600);
        let id = 0x600usize; // файловое смещение .idata, RVA = 0x2000 + (off - 0x600)
        w32(&mut b, id, 0x2080); // OFT
        w32(&mut b, id + 12, 0x20c0); // Name
        w32(&mut b, id + 16, 0x20a0); // FT
        w64(&mut b, id + 0x80, 0x20d0);
        w64(&mut b, id + 0x88, 0x20f0);
        w64(&mut b, id + 0xa0, 0x20d0);
        w64(&mut b, id + 0xa8, 0x20f0);
        b[id + 0xc0..id + 0xc0 + 9].copy_from_slice(b"shim.dll\0");
        b[id + 0xd2..id + 0xd2 + 17].copy_from_slice(b"XMemVirtualQuery\0");
        b[id + 0xf2..id + 0xf2 + 8].copy_from_slice(b"XMemFoo\0");
        // .text
        let t = 0x400usize;
        b[t] = 0xFF; // 0x1000: call [rip+..] -> slot 0x20a8 (XMemFoo)
        b[t + 1] = 0x15;
        w32(&mut b, t + 2, (0x20a8i64 - 0x1006) as u32);
        b[t + 0x10] = 0xE8; // 0x1010: call thunk@0x1040
        w32(&mut b, t + 0x11, (0x1040i64 - 0x1015) as u32);
        b[t + 0x20] = 0x48; // 0x1020: mov rax,[rip+..] -> 0x20a8
        b[t + 0x21] = 0x8B;
        b[t + 0x22] = 0x05;
        w32(&mut b, t + 0x23, (0x20a8i64 - 0x1027) as u32);
        b[t + 0x30] = 0xCC;
        b[t + 0x40] = 0xFF; // 0x1040: jmp [rip+..] -> slot 0x20a0 (XMemVirtualQuery)
        b[t + 0x41] = 0x25;
        w32(&mut b, t + 0x42, (0x20a0i64 - 0x1046) as u32);
        b[t + 0x50] = 0xE8; // 0x1050: обычный e8 внутрь .text (не thunk)
        w32(&mut b, t + 0x51, (0x1030i64 - 0x1055) as u32);
        b
    }

    /// Не проверка, а удобство: `RTC_DUMP_SYNTH=synth.exe ./iat_callsites` сохраняет синтетический образ для проверки CLI.
    #[test]
    fn dump_synthetic_if_requested() {
        if let Some(p) = std::env::var_os("RTC_DUMP_SYNTH") {
            std::fs::write(p, synthetic()).unwrap();
        }
    }

    #[test]
    fn parses_import_slots() {
        let mut c = Cursor::new(synthetic());
        let pe = Pe::parse(&mut c).unwrap();
        assert_eq!(pe.image_base, 0x1_4000_0000);
        assert_eq!(pe.slots.len(), 2);
        assert_eq!(pe.slots[&0x20a0], Import { dll: "shim.dll".into(), func: "XMemVirtualQuery".into() });
        assert_eq!(pe.slots[&0x20a8].func, "XMemFoo");
    }

    #[test]
    fn finds_all_four_patterns_and_skips_internal_calls() {
        let mut c = Cursor::new(synthetic());
        let pe = Pe::parse(&mut c).unwrap();
        let hits = scan(&pe, &mut c, 0x1000, 0x1060, false);
        let got: Vec<(u32, &str, &str)> = hits.iter().map(|h| (h.rva, h.kind, h.import.as_ref().unwrap().func.as_str())).collect();
        assert_eq!(
            got,
            vec![
                (0x1000, "call [iat]", "XMemFoo"),
                (0x1010, "call thunk->iat", "XMemVirtualQuery"),
                (0x1020, "mov reg,[iat]", "XMemFoo"),
                (0x1040, "jmp [iat]", "XMemVirtualQuery"),
            ]
        );
        let with_calls = scan(&pe, &mut c, 0x1000, 0x1060, true);
        assert!(with_calls.iter().any(|h| h.kind == "call rel32" && h.rva == 0x1050 && h.target == Some(0x1030)));
    }

    #[test]
    fn window_before_frame_only() {
        let mut c = Cursor::new(synthetic());
        let pe = Pe::parse(&mut c).unwrap();
        // окно [0x1015, 0x1031): виден только mov @0x1020
        let hits = scan(&pe, &mut c, 0x1015, 0x1031, false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rva, 0x1020);
    }

    #[test]
    fn window_starting_before_section_is_clamped() {
        let mut c = Cursor::new(synthetic());
        let pe = Pe::parse(&mut c).unwrap();
        let hits = scan(&pe, &mut c, 0xff0, 0x1011, false);
        assert_eq!(hits.iter().map(|h| h.rva).collect::<Vec<_>>(), vec![0x1000, 0x1010]);
    }

    #[test]
    fn unresolvable_rva_is_empty_not_panic() {
        let mut c = Cursor::new(synthetic());
        let pe = Pe::parse(&mut c).unwrap();
        assert!(scan(&pe, &mut c, 0x9000_0000, 0x9000_0100, true).is_empty());
        assert!(scan(&pe, &mut c, 0x1100, 0x1000, true).is_empty());
    }

    #[test]
    fn rejects_non_pe_and_pe32() {
        let mut c = Cursor::new(vec![0u8; 0x200]);
        assert!(Pe::parse(&mut c).is_err());
        let mut b = synthetic();
        w16(&mut b, 0x80 + 24, 0x10b); // PE32
        assert!(Pe::parse(&mut Cursor::new(b)).unwrap_err().contains("PE32+"));
    }

    #[test]
    fn numbers_and_proxy_names() {
        assert_eq!(parse_num("0x1d8e505"), Some(0x1d8e505));
        assert_eq!(parse_num("IMG+0x1d8e505"), Some(0x1d8e505));
        assert_eq!(parse_num("123"), Some(123));
        assert_eq!(parse_num("zz"), None);
        let p = vec![stem("Alloc_Shim.DLL"), stem("gfx_x")];
        assert!(is_proxy("alloc_shim.dll", &p));
        assert!(is_proxy("GFX_X.dll(delay)", &p));
        assert!(!is_proxy("kernel32.dll", &p));
    }
}
