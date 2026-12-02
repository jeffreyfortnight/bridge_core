//! rtc-proxy-build: std-only helper for the mode-B proxy set.
//!
//!   gen   --exe <image> [--force]     fill exports/<alias>.txt from the image's real import table
//!   build [--out <dir>]               compile one cdylib per module, rename to the file name from modules.toml
//!   check --exe <image> [--out <dir>] census + verify every import of every proxied module is exported
//!   all   --exe <image> [--out <dir>] gen (no force) + build + check
//!
//! The image is only ever opened for reading. Default --out: <proxy workspace>/../proxy-out
mod pe;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn root() -> PathBuf {
    // <proxy>/crates/rtc-proxy-build -> <proxy>
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root").to_path_buf()
}

fn read_modules(root: &Path) -> Result<Vec<(String, String)>, String> {
    let p = root.join("modules.toml");
    let text = fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.push((k.trim().to_string(), v.trim().trim_matches('"').to_string()));
        }
    }
    if out.is_empty() {
        return Err("modules.toml has no entries".into());
    }
    Ok(out)
}

/// (name, ordinal) entries listed in an exports file; comments and `default` lines are ignored.
fn read_export_entries(text: &str) -> Vec<(Option<String>, Option<u32>)> {
    let mut v = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut toks = line.split_whitespace();
        let first = toks.next().unwrap();
        if first == "default" {
            continue;
        }
        let mut name = None;
        let mut ord = None;
        if let Some(o) = first.strip_prefix('@') {
            ord = o.parse().ok();
        } else {
            name = Some(first.to_string());
        }
        for t in toks {
            if let Some(o) = t.strip_prefix('@') {
                ord = o.parse().ok();
            }
        }
        v.push((name, ord));
    }
    v
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned()
}

fn out_dir(root: &Path, args: &[String]) -> PathBuf {
    arg_value(args, "--out").map(PathBuf::from).unwrap_or_else(|| root.join("..").join("proxy-out"))
}

fn is_apiset(dll: &str) -> bool {
    let l = dll.to_ascii_lowercase();
    l.starts_with("api-ms-win-") || l.starts_with("ext-ms-win-")
}

// ------------------------------------------------------------------------------------------------

fn cmd_gen(root: &Path, args: &[String]) -> Result<(), String> {
    let exe = arg_value(args, "--exe").ok_or("--exe <image> is required")?;
    let force = args.iter().any(|a| a == "--force");
    let data = fs::read(&exe).map_err(|e| format!("{exe}: {e}"))?;
    let pe = pe::Pe::parse(&data)?;
    let imports = pe.imports();
    for (alias, dll) in read_modules(root)? {
        let path = root.join("exports").join(format!("{alias}.txt"));
        let old = fs::read_to_string(&path).unwrap_or_default();
        let have = read_export_entries(&old);
        let mine: Vec<&pe::Import> = imports.iter().filter(|i| i.dll.eq_ignore_ascii_case(&dll)).collect();
        if old.contains("typed=") {
            println!("keep  {alias}: has typed= mappings, never rewritten (use `check` to compare with the image)");
            continue;
        }
        if !have.is_empty() && !force {
            println!("keep  {alias}: {} entries already listed, image imports {} (use --force to rewrite)", have.len(), mine.len());
            continue;
        }
        if mine.is_empty() {
            println!("note  {alias}: the image imports nothing from `{dll}` (check modules.toml spelling)");
            continue;
        }
        // keep comments/directives, drop old symbol lines
        let mut text = String::new();
        for line in old.lines() {
            let code = line.split('#').next().unwrap_or("").trim();
            if code.is_empty() || code.starts_with("default") {
                text.push_str(line);
                text.push('\n');
            }
        }
        let mut seen = BTreeSet::new();
        let mut n = 0;
        for i in &mine {
            let key = match (&i.name, i.ordinal) {
                (Some(nm), _) => nm.clone(),
                (None, Some(o)) => format!("@{o}"),
                _ => continue,
            };
            if !seen.insert(key.clone()) {
                continue;
            }
            text.push_str(&format!("{key}{}\n", if i.delay { "    # delay-load" } else { "" }));
            n += 1;
        }
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("wrote {alias}: {n} symbols -> {}", path.display());
    }
    Ok(())
}

fn cmd_build(root: &Path, args: &[String]) -> Result<(), String> {
    let out = out_dir(root, args);
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for (alias, dll) in read_modules(root)? {
        let ex = root.join("exports").join(format!("{alias}.txt"));
        let text = fs::read_to_string(&ex).map_err(|e| format!("{}: {e}", ex.display()))?;
        if read_export_entries(&text).is_empty() {
            return Err(format!("{alias}: exports/{alias}.txt lists no symbols; run `gen --exe <image>` first"));
        }
        let td = root.join("target").join(format!("proxy-{alias}"));
        println!("build {alias} -> {dll}");
        let st = Command::new(&cargo)
            .current_dir(root)
            .args(["build", "--release", "-p", "rtc-proxy", "--target-dir"])
            .arg(&td)
            .env("RTC_PROXY_MODULE", &alias)
            .status()
            .map_err(|e| format!("cannot run cargo: {e}"))?;
        if !st.success() {
            return Err(format!("{alias}: cargo build failed ({st})"));
        }
        let built = td.join("release").join("rtc_proxy.dll");
        let dst = out.join(&dll);
        fs::copy(&built, &dst).map_err(|e| format!("copy {} -> {}: {e}", built.display(), dst.display()))?;
    }
    println!("done: {}", out.display());
    Ok(())
}

fn cmd_check(root: &Path, args: &[String]) -> Result<(), String> {
    let exe = arg_value(args, "--exe").ok_or("--exe <image> is required")?;
    let out = out_dir(root, args);
    let data = fs::read(&exe).map_err(|e| format!("{exe}: {e}"))?;
    let pe = pe::Pe::parse(&data)?;
    let imports = pe.imports();
    let modules = read_modules(root)?;
    let mut bad = 0usize;

    // 1. census: which imported DLLs can nobody resolve (neither apiset, image dir, System32, nor a proxy)?
    let exe_dir = Path::new(&exe).parent().map(Path::to_path_buf).unwrap_or_default();
    let sys32 = env::var("SystemRoot").map(|s| PathBuf::from(s).join("System32")).ok();
    let mut dlls: Vec<String> = imports.iter().map(|i| i.dll.clone()).collect();
    dlls.sort_by_key(|s| s.to_ascii_lowercase());
    dlls.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    println!("census: {} distinct imported modules ({} api-set, ignored)", dlls.len(), dlls.iter().filter(|d| is_apiset(d)).count());
    for d in &dlls {
        if is_apiset(d) {
            continue;
        }
        let proxied = modules.iter().any(|(_, f)| f.eq_ignore_ascii_case(d));
        let near = exe_dir.join(d).exists();
        let sys = sys32.as_ref().map(|s| s.join(d).exists()).unwrap_or(false);
        if !(proxied || near || sys) {
            println!("  UNRESOLVED {d}   <- not api-set, not next to the image, not in System32, not in modules.toml");
            bad += 1;
        }
    }

    // 2. each proxy exports everything the image imports from it
    for (alias, dll) in &modules {
        let need: Vec<&pe::Import> = imports.iter().filter(|i| i.dll.eq_ignore_ascii_case(dll)).collect();
        if need.is_empty() {
            println!("{alias}: image does not import `{dll}`, nothing to check");
            continue;
        }
        let path = out.join(dll);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                println!("{alias}: MISSING FILE {} ({e})", path.display());
                bad += 1;
                continue;
            }
        };
        let ppe = match pe::Pe::parse(&bytes) {
            Ok(p) => p,
            Err(e) => {
                println!("{alias}: {} is not a valid PE: {e}", path.display());
                bad += 1;
                continue;
            }
        };
        if ppe.machine != 0x8664 || !ppe.is64 {
            println!("{alias}: BAD ARCH machine=0x{:x} (expected x64) -> would give 0xC000007B", ppe.machine);
            bad += 1;
        }
        let (names, ords) = ppe.exports();
        let mut miss = 0;
        for i in &need {
            let ok = match (&i.name, i.ordinal) {
                (Some(n), _) => names.iter().any(|x| x == n),
                (None, Some(o)) => ords.contains(&o),
                _ => true,
            };
            if !ok {
                miss += 1;
                println!("  {alias}: MISSING export {}{}", i.name.clone().unwrap_or_else(|| format!("@{}", i.ordinal.unwrap_or(0))), if i.delay { " (delay-load)" } else { "" });
            }
        }
        bad += miss;
        println!("{alias}: {} imports, {} missing in {}", need.len(), miss, path.display());
    }
    if bad > 0 {
        return Err(format!("{bad} problem(s)"));
    }
    println!("check: OK");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let root = root();
    let res = match args.first().map(String::as_str) {
        Some("gen") => cmd_gen(&root, &args[1..]),
        Some("build") => cmd_build(&root, &args[1..]),
        Some("check") => cmd_check(&root, &args[1..]),
        Some("all") => cmd_gen(&root, &args[1..]).and_then(|_| cmd_build(&root, &args[1..])).and_then(|_| cmd_check(&root, &args[1..])),
        _ => Err("usage: rtc-proxy-build <gen|build|check|all> [--exe <image>] [--out <dir>] [--force]".into()),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rtc-proxy-build: {e}");
            ExitCode::from(2)
        }
    }
}
