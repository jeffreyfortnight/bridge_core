//! build.rs — читает `exports/<alias>.txt` и для строк с `typed=<rust_symbol>` выдаёт
//!   cargo:rustc-cdylib-link-arg=/EXPORT:<ExportName>=<rust_symbol>
//! Строки БЕЗ `typed=` этот build.rs не трогает (их обслуживает ваш существующий механизм).
//!
//! Алиас крейта: env RTC_PROXY_ALIAS, иначе CARGO_PKG_NAME. Пример: RTC_PROXY_ALIAS=gfx_x cargo build --release
//!
//! Формат строки (UNKNOWN: ваш текущий формат exports/*.txt мне не виден — это предположение):
//!   # комментарий
//!   ExportName
//!   ExportName typed=rust_symbol
//! Если ваш существующий парсер падает на лишнем токене, пусть игнорирует токены, содержащие '='.
//!
//! Проверки (fail-fast на этапе сборки):
//!   * символ из typed= должен быть объявлен как `fn <symbol>` в src/typed_*.rs;
//!   * имя экспорта — только [A-Za-z0-9_?@$].
//! Если у вас уже есть свой build.rs — перенесите функцию `emit_typed_exports()` и вызов в main().
//!
//! HYPOTHESIS (линкер MSVC): при дубле /EXPORT для одного имени используется первая спецификация (LNK4197).
//! Поэтому надёжный путь — убрать старые stub'ы с теми же именами, а не полагаться на порядок.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=RTC_PROXY_ALIAS");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=exports");
    emit_typed_exports();
}

fn emit_typed_exports() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let alias = env::var("RTC_PROXY_ALIAS")
        .or_else(|_| env::var("CARGO_PKG_NAME"))
        .expect("alias");

    let mut path = None;
    for cand in [alias.clone(), alias.replace('-', "_")] {
        let p = manifest.join("exports").join(format!("{cand}.txt"));
        if p.exists() {
            path = Some(p);
            break;
        }
    }
    let Some(path) = path else {
        println!("cargo:warning=typed-fix: exports/{alias}.txt not found; no typed exports emitted");
        return;
    };
    println!("cargo:rerun-if-changed={}", path.display());

    // Исходники typed_*.rs — для проверки существования символов.
    let mut typed_src = String::new();
    if let Ok(rd) = fs::read_dir(manifest.join("src")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("typed_") && n.ends_with(".rs") {
                typed_src.push_str(&fs::read_to_string(e.path()).unwrap_or_default());
                typed_src.push('\n');
            }
        }
    }

    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").map(|v| v == "msvc").unwrap_or(false);
    let text = fs::read_to_string(&path).expect("read exports file");
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let name = it.next().unwrap();
        let typed = it.find_map(|t| t.strip_prefix("typed="));
        let Some(sym) = typed else { continue };

        if !name.chars().all(|c| c.is_ascii_alphanumeric() || "_?@$".contains(c)) {
            panic!("{}:{}: bad export name {name:?}", path.display(), i + 1);
        }
        if sym.is_empty() || !typed_src.contains(&format!("fn {sym}(")) {
            panic!(
                "{}:{}: typed={sym:?} not found as `fn {sym}(` in src/typed_*.rs",
                path.display(),
                i + 1
            );
        }
        if is_msvc {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={sym}");
        } else {
            println!("cargo:warning=typed-fix: non-msvc target, /EXPORT:{name}={sym} not emitted");
        }
    }
}
