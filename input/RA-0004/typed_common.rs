//! typed_common.rs — общие помощники для typed_alloc / typed_gfx / diag_veh.
//! std-only, без внешних crates, без сетевых вызовов.
//!
//! ТОЧКА ИНТЕГРАЦИИ: `trace()` ниже. Если у вас уже есть синхронный fail-fast трейсер,
//! замените тело `trace()`/`trace_try()` на вызов вашего (одна строка), остальное не меняется.
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN (как в RQ-0004).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, Once, OnceLock};

// ---------------------------------------------------------------- HRESULT / Win32 errors
pub const S_OK: i32 = 0;
pub const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
pub const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_NOT_FOUND: u32 = 1168;

// ---------------------------------------------------------------- «последний typed-вызов» (для VEH)
pub const CALL_NONE: u32 = 0;
pub const CALL_XMEM_VIRTUAL_ALLOC: u32 = 1;
pub const CALL_GFX_CONFIGURE_VM: u32 = 2;
pub static LAST_CALL: AtomicU32 = AtomicU32::new(CALL_NONE);

pub fn set_last_call(id: u32) {
    LAST_CALL.store(id, Ordering::SeqCst);
}

pub fn last_call_name() -> &'static str {
    match LAST_CALL.load(Ordering::SeqCst) {
        CALL_XMEM_VIRTUAL_ALLOC => "XMemVirtualAlloc",
        CALL_GFX_CONFIGURE_VM => "D3D12ConfigureVirtualMemoryX",
        _ => "none",
    }
}

// ---------------------------------------------------------------- трассировка (синхронная, fail-fast)
static SINK: Mutex<Option<File>> = Mutex::new(None);

fn open_sink() -> Option<File> {
    // Путь только вне папки образа: RTC_TYPED_TRACE или %TEMP%/rtc-typed-<pid>.log
    let path = match std::env::var_os("RTC_TYPED_TRACE") {
        Some(p) => std::path::PathBuf::from(p),
        None => std::env::temp_dir().join(format!("rtc-typed-{}.log", std::process::id())),
    };
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn emit(slot: &mut Option<File>, line: &str) {
    if slot.is_none() {
        *slot = open_sink();
    }
    if let Some(f) = slot.as_mut() {
        let mut s = String::with_capacity(line.len() + 1);
        s.push_str(line);
        s.push('\n');
        // File не буферизуется: после write_all строка уже у ОС и переживёт падение процесса.
        let _ = f.write_all(s.as_bytes());
    }
}

/// ADAPT HERE: замените тело на вызов существующего трейсера.
pub fn trace(line: &str) {
    let mut g = SINK.lock().unwrap_or_else(|e| e.into_inner());
    emit(&mut g, line);
}

/// Для обработчика исключений: не блокироваться, если лок занят этим же потоком.
pub fn trace_try(line: &str) {
    if let Ok(mut g) = SINK.try_lock() {
        emit(&mut g, line);
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

// ---------------------------------------------------------------- политики (env, читаются один раз)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page64k {
    /// Отбросить подсказку MEM_64K_PAGES (на PC VirtualAlloc её не поддерживает) и записать это в trace.
    Strip,
    /// Честно вернуть NULL (ERROR_NOT_SUPPORTED).
    Reject,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmemFlagsMode {
    /// Только декодировать/логировать XMemFlags; не отклонять (смысл битов — PRECEDENT, не MEASURED).
    Log,
    /// Дополнительно применить клиентские проверки консольного xmem (PRECEDENT, сторонний источник).
    Precedent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GfxVm {
    /// Значений для PC нет → E_NOTIMPL, output-поля не трогаем. Честный диагностический режим.
    Fail,
    /// S_OK + значения из стороннего прецедента (раскладка консоли, НЕ значения PC).
    Precedent,
    /// S_OK + диапазон из реально выданных XMemVirtualAlloc-регионов (HYPOTHESIS).
    AllocRange,
}

#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub page64k: Page64k,
    pub xmem_flags: XmemFlagsMode,
    pub gfx_vm: GfxVm,
    pub veh: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { page64k: Page64k::Strip, xmem_flags: XmemFlagsMode::Log, gfx_vm: GfxVm::Fail, veh: true }
    }
}

/// Чистая функция (тестируется без окружения): `get` — источник значений.
pub fn parse_policy(get: &dyn Fn(&str) -> Option<String>) -> (Policy, Vec<String>) {
    let mut p = Policy::default();
    let mut warn = Vec::new();
    if let Some(v) = get("RTC_XMEM_64K") {
        match v.as_str() {
            "strip" => p.page64k = Page64k::Strip,
            "reject" => p.page64k = Page64k::Reject,
            o => warn.push(format!("RTC_XMEM_64K={o:?} unknown (strip|reject); default kept")),
        }
    }
    if let Some(v) = get("RTC_XMEM_FLAGS") {
        match v.as_str() {
            "log" => p.xmem_flags = XmemFlagsMode::Log,
            "precedent" => p.xmem_flags = XmemFlagsMode::Precedent,
            o => warn.push(format!("RTC_XMEM_FLAGS={o:?} unknown (log|precedent); default kept")),
        }
    }
    if let Some(v) = get("RTC_GFX_VM") {
        match v.as_str() {
            "fail" => p.gfx_vm = GfxVm::Fail,
            "precedent" => p.gfx_vm = GfxVm::Precedent,
            "alloc_range" => p.gfx_vm = GfxVm::AllocRange,
            o => warn.push(format!("RTC_GFX_VM={o:?} unknown (fail|precedent|alloc_range); default kept")),
        }
    }
    if let Some(v) = get("RTC_DIAG_VEH") {
        match v.as_str() {
            "0" => p.veh = false,
            "1" => p.veh = true,
            o => warn.push(format!("RTC_DIAG_VEH={o:?} unknown (0|1); default kept")),
        }
    }
    (p, warn)
}

static POLICY: OnceLock<(Policy, Vec<String>)> = OnceLock::new();

pub fn policy() -> &'static Policy {
    &POLICY
        .get_or_init(|| parse_policy(&|k| std::env::var(k).ok()))
        .0
}

static INIT: Once = Once::new();

/// Вызывается первой строкой каждого typed-wrapper'а. НИКОГДА не из DllMain (loader lock).
pub fn ensure_init() -> &'static Policy {
    INIT.call_once(|| {
        let p = policy();
        trace(&format!("TYPED init policy={p:?}"));
        if let Some((_, warns)) = POLICY.get() {
            for w in warns {
                trace(&format!("TYPED policy-warning {w}"));
            }
        }
        if p.veh {
            crate::diag_veh::install();
        }
    });
    policy()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_honest_and_conservative() {
        let (p, w) = parse_policy(&|_| None);
        assert!(w.is_empty());
        assert_eq!(p.page64k, Page64k::Strip);
        assert_eq!(p.xmem_flags, XmemFlagsMode::Log);
        assert_eq!(p.gfx_vm, GfxVm::Fail);
        assert!(p.veh);
    }

    #[test]
    fn parses_and_warns() {
        let (p, w) = parse_policy(&|k| match k {
            "RTC_GFX_VM" => Some("alloc_range".into()),
            "RTC_XMEM_64K" => Some("bogus".into()),
            _ => None,
        });
        assert_eq!(p.gfx_vm, GfxVm::AllocRange);
        assert_eq!(p.page64k, Page64k::Strip);
        assert_eq!(w.len(), 1);
    }
}
