// Generates, for the module named in env RTC_PROXY_MODULE:
//   $OUT_DIR/generated.rs  - static SLOTS table + one `rtc_x_<i>` thunk per non-typed export
//   /EXPORT:<real>=<internal> link args - map the real export names (incl. `free`, which would clash with
//                            the CRT symbol, and ordinal-only exports) to those internal symbols
// Input: ../../exports/<module>.txt (grammar: see exports/alloc_shim.txt).
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

const KIND_TYPED: u32 = 0;
const KIND_STUB: u32 = 1;
const KIND_FORWARD: u32 = 2;
const RET_CONST: u32 = 0;
const RET_ARG0: u32 = 1;

struct Export {
    name: Option<String>,
    ordinal: Option<u32>,
    typed: Option<String>,
    fwd: String,
    ret: Option<(u32, u64)>,
}

fn parse_ret(s: &str, ctx: &str) -> (u32, u64) {
    match s {
        "zero" | "null" | "false" | "void" => (RET_CONST, 0),
        "true" => (RET_CONST, 1),
        "arg0" => (RET_ARG0, 0),
        "hr_notimpl" => (RET_CONST, 0x8000_4001),
        "hr_fail" => (RET_CONST, 0x8000_4005),
        _ => {
            let v = if let Some(h) = s.strip_prefix("0x") {
                u64::from_str_radix(h, 16).ok()
            } else if s.starts_with('-') {
                s.parse::<i64>().ok().map(|x| x as u64)
            } else {
                s.parse::<u64>().ok()
            };
            match v {
                Some(v) => (RET_CONST, v),
                None => panic!("{ctx}: bad ret value `{s}`"),
            }
        }
    }
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-env-changed=RTC_PROXY_MODULE");
    println!("cargo:rerun-if-changed=build.rs");

    let alias = match env::var("RTC_PROXY_MODULE") {
        Ok(v) if !v.is_empty() => v,
        _ => {
            println!("cargo:warning=RTC_PROXY_MODULE not set, using `alloc_shim` (use rtc-proxy-build)");
            "alloc_shim".to_string()
        }
    };
    if !alias.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        panic!("RTC_PROXY_MODULE must match [a-z0-9_]+, got `{alias}`");
    }

    let exports_path = manifest.join("../../exports").join(format!("{alias}.txt"));
    println!("cargo:rerun-if-changed={}", exports_path.display());
    let text = fs::read_to_string(&exports_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", exports_path.display()));

    // ---- parse ----
    let mut default_ret: (u32, u64) = (RET_CONST, 0);
    let mut list: Vec<Export> = Vec::new();
    for (ln, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let ctx = format!("{}:{}", exports_path.display(), ln + 1);
        let mut toks = line.split_whitespace();
        let first = toks.next().unwrap();
        if first == "default" {
            for t in toks {
                if let Some(r) = t.strip_prefix("ret=") {
                    default_ret = parse_ret(r, &ctx);
                } else {
                    panic!("{ctx}: unknown token `{t}` in `default`");
                }
            }
            continue;
        }
        let mut e = Export { name: None, ordinal: None, typed: None, fwd: String::new(), ret: None };
        if let Some(o) = first.strip_prefix('@') {
            e.ordinal = Some(o.parse().unwrap_or_else(|_| panic!("{ctx}: bad ordinal `{first}`")));
        } else {
            e.name = Some(first.to_string());
        }
        for t in toks {
            if let Some(o) = t.strip_prefix('@') {
                e.ordinal = Some(o.parse().unwrap_or_else(|_| panic!("{ctx}: bad ordinal `{t}`")));
            } else if let Some(r) = t.strip_prefix("ret=") {
                e.ret = Some(parse_ret(r, &ctx));
            } else if let Some(k) = t.strip_prefix("typed=") {
                e.typed = Some(k.to_string());
            } else if let Some(f) = t.strip_prefix("fwd=") {
                if !f.contains('!') {
                    panic!("{ctx}: fwd must be <dll>!<function>");
                }
                e.fwd = f.to_string();
            } else {
                panic!("{ctx}: unknown token `{t}`");
            }
        }
        if e.typed.is_some() && e.name.is_none() {
            panic!("{ctx}: typed export needs a name");
        }
        list.push(e);
    }
    if list.is_empty() {
        panic!(
            "{}: no exports listed. Run `rtc-proxy-build gen --exe <image>` first.",
            exports_path.display()
        );
    }

    // ---- generated.rs + /EXPORT link args ----
    // /EXPORT is used instead of a second /DEF: rustc itself drives the MSVC linker with an export
    // list, and /EXPORT arguments combine with it freely (HYPOTHESIS: a second /DEF would not).
    let mut rs = String::new();
    let mut link_args: Vec<String> = Vec::new();
    writeln!(rs, "// @generated by build.rs for module `{alias}`. Do not edit.").unwrap();
    writeln!(rs, "use crate::abi::*;\n").unwrap();
    writeln!(rs, "pub static SLOTS: [Slot; {}] = [", list.len()).unwrap();
    for e in &list {
        let kind = if e.typed.is_some() {
            KIND_TYPED
        } else if !e.fwd.is_empty() {
            KIND_FORWARD
        } else {
            KIND_STUB
        };
        let (rk, rv) = e.ret.unwrap_or(default_ret);
        let shown = match (&e.name, e.ordinal) {
            (Some(n), _) => n.clone(),
            (None, Some(o)) => format!("#ord{o}"),
            _ => unreachable!(),
        };
        writeln!(
            rs,
            "    Slot::new(b\"{}\\0\", b\"{}\\0\", {kind}, {rk}, {rv}u64),",
            shown.escape_default(),
            e.fwd.escape_default()
        )
        .unwrap();
    }
    writeln!(rs, "];\n").unwrap();

    for (i, e) in list.iter().enumerate() {
        if let Some(k) = &e.typed {
            writeln!(rs, "pub const SLOT_{}: usize = {i};", sanitize(k).to_uppercase()).unwrap();
        }
    }
    writeln!(rs).unwrap();

    for (i, e) in list.iter().enumerate() {
        let internal = match &e.typed {
            // Explicit Rust symbol from a typed_* module (RA-0004 format).
            Some(k) if k.starts_with("rtc_") => k.clone(),
            Some(k) => format!("rtc_t_{}", sanitize(k)),
            None => format!("rtc_x_{i}"),
        };
        match (&e.name, e.ordinal) {
            (Some(n), None) => link_args.push(format!("/EXPORT:{n}={internal}")),
            (Some(n), Some(o)) => link_args.push(format!("/EXPORT:{n}={internal},@{o}")),
            // Unique entry name + NONAME: exported by ordinal only, no clash with rustc's own /EXPORT.
            (None, Some(o)) => link_args.push(format!("/EXPORT:rtc_ord_{o}={internal},@{o},NONAME")),
            _ => unreachable!(),
        }
        if e.typed.is_none() {
            writeln!(
                rs,
                "#[no_mangle]\n#[inline(never)]\npub extern \"system\" fn rtc_x_{i}(a: u64, b: u64, c: u64, d: u64) -> u64 {{\n    crate::runtime::dispatch({i}, [a, b, c, d])\n}}"
            )
            .unwrap();
        }
    }

    fs::write(out.join("generated.rs"), rs).unwrap();
    // Human-readable copy of what is being exported (for debugging only, not used by the linker).
    fs::write(out.join("exports.link-args.txt"), link_args.join("\n")).unwrap();

    println!("cargo:rustc-cfg=rtc_module=\"{alias}\"");
    println!("cargo:rustc-check-cfg=cfg(rtc_module, values(any()))");
    println!("cargo:rustc-env=RTC_PROXY_MODULE={alias}");
    // RA-0005 diagnostics expect this name for `veh_owner=`.
    println!("cargo:rustc-env=RTC_PROXY_ALIAS={alias}");
    for a in &link_args {
        println!("cargo:rustc-cdylib-link-arg={a}");
    }
}
