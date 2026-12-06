//! typed_common.rs — общие помощники для typed_* / diag_veh.   (RQ-0005, ревизия поверх RA-0004)
//! std-only, без внешних crates, без сетевых вызовов.
//!
//! ТОЧКА ИНТЕГРАЦИИ (без изменений с RA-0004): `trace()` / `trace_try()`.
//! Если вы заменили их тело на вызов своего трейсера — сохраните эту замену, остальное не трогайте.
//!
//! Что добавлено в RQ-0005 (старый API сохранён, сигнатуры прежние):
//!   * новые id вызовов + имена (D3D12XboxCreateDevice, 4 физических XMem-вызова, TRIPWIRE);
//!   * LEDGER — кольцо последних 32 typed-вызовов (seq, id, tid, ret). `set_last_call()` теперь
//!     возвращает seq (старые вызовы `set_last_call(ID);` компилируются без изменений);
//!   * `readable_len()/read_bytes_guarded()` — чтение чужой памяти через VirtualQuery (никогда не падает);
//!   * `Rq5Policy` (env): RTC_GFX_DEVICE, RTC_DIAG_VEH_BYTES, RTC_DIAG_UEF. `Policy` из RA-0004 не менялась.
//!
//! ВАЖНО про состояние (PRECEDENT: семантика Rust cdylib; MEASURED: 7 DLL из одного дерева, region_bridge отдаёт None):
//! КАЖДАЯ proxy-DLL — отдельный cdylib со СВОИМИ статиками. Значит LAST_CALL, LEDGER, KEYS и VEH — по одному на DLL
//! (каждая DLL, где был вызван typed-wrapper, ставит свой VEH → на одно исключение может быть несколько строк `VEH`).
//! Поэтому `last_typed_call` в строке VEH — это «последний вызов В ЭТОЙ DLL», а НЕ глобально последний. Глобальный порядок:
//!   (а) порядок строк в общем trace-файле (синхронная запись, append) — основной способ;
//!   (б) поле `t=` (QPC-тики, общие для процесса) в записях ledger;
//!   (в) `veh_owner=<alias>` / `alias=` — компиляционный нейтральный алиас DLL (env RTC_PROXY_ALIAS при сборке).
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.

#[cfg(windows)]
use core::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, Once, OnceLock};

/// Нейтральный алиас этой DLL, зашитый при сборке (`RTC_PROXY_ALIAS=gfx_x cargo build --release`). "?" если не задан.
pub const PROXY_ALIAS: &str = match option_env!("RTC_PROXY_ALIAS") {
    Some(s) => s,
    None => "?",
};

// ---------------------------------------------------------------- HRESULT / Win32 errors
pub const S_OK: i32 = 0;
pub const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
pub const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_NOT_FOUND: u32 = 1168;

// ---------------------------------------------------------------- «последний typed-вызов» (для VEH)
pub const CALL_NONE: u32 = 0;
pub const CALL_XMEM_VIRTUAL_ALLOC: u32 = 1;
pub const CALL_GFX_CONFIGURE_VM: u32 = 2;
pub const CALL_GFX_CREATE_DEVICE: u32 = 3;
pub const CALL_XMEM_MAP_PHYSICAL_PAGES: u32 = 4;
pub const CALL_XMEM_MAP_PHYSICAL_PAGES_SCATTER: u32 = 5;
pub const CALL_XMEM_ALLOCATE_PHYSICAL_PAGES: u32 = 6;
pub const CALL_XMEM_TRANSFER_MEMORY: u32 = 7;
/// Не вызов экспорта, а касание vtable диагностического объекта (см. typed_gfx_device, режим tripwire).
pub const CALL_TRIPWIRE: u32 = 8;
pub const CALL_GFX_ROOT_SIG: u32 = 9;
pub const CALL_XG_TEX_COMPUTER: u32 = 10;

pub static LAST_CALL: AtomicU32 = AtomicU32::new(CALL_NONE);

pub fn call_name(id: u32) -> &'static str {
    match id {
        CALL_XMEM_VIRTUAL_ALLOC => "XMemVirtualAlloc",
        CALL_GFX_CONFIGURE_VM => "D3D12ConfigureVirtualMemoryX",
        CALL_GFX_CREATE_DEVICE => "D3D12XboxCreateDevice",
        CALL_XMEM_MAP_PHYSICAL_PAGES => "XMemMapPhysicalPages",
        CALL_XMEM_MAP_PHYSICAL_PAGES_SCATTER => "XMemMapPhysicalPagesScatter",
        CALL_XMEM_ALLOCATE_PHYSICAL_PAGES => "XMemAllocatePhysicalPages",
        CALL_XMEM_TRANSFER_MEMORY => "XMemTransferMemory",
        CALL_TRIPWIRE => "TRIPWIRE(vtable)",
        CALL_GFX_ROOT_SIG => "D3D12SerializeVersionedRootSignature",
        CALL_XG_TEX_COMPUTER => "XGCreateTextureComputer",
        _ => "none",
    }
}

pub fn last_call_name() -> &'static str {
    call_name(LAST_CALL.load(Ordering::SeqCst))
}

/// Первая строка каждого typed-wrapper'а. Возвращает seq записи в LEDGER (старые wrapper'ы его игнорируют).
pub fn set_last_call(id: u32) -> u64 {
    LAST_CALL.store(id, Ordering::SeqCst);
    ledger_enter(id)
}

pub fn now_qpc() -> u64 {
    #[cfg(windows)]
    {
        let mut v: i64 = 0;
        unsafe { QueryPerformanceCounter(&mut v) };
        v as u64
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn current_tid() -> u32 {
    #[cfg(windows)]
    {
        unsafe { GetCurrentThreadId() }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

// ---------------------------------------------------------------- LEDGER: последние typed-вызовы
// ВАЖНО (MEASURED-ограничение RA-0004): `last_typed_call` в VEH видит ТОЛЬКО typed-экспорты. Все
// argument-agnostic stub'ы (остальные 11 из alloc_shim и 2 из gfx_x) в нём невидимы. Поэтому в RQ-0005
// все пять кандидатов типизированы с поведением, ИДЕНТИЧНЫМ старым stub'ам (E_NOTIMPL / FALSE), и пишутся сюда.

pub const LEDGER_LEN: usize = 32;
pub const RET_PENDING: i64 = i64::MIN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    pub seq: u64,
    pub id: u32,
    pub tid: u32,
    /// QPC-тики (общие для всех DLL процесса) — для сопоставления порядка между DLL. 0 на не-Windows.
    pub qpc: u64,
    /// RET_PENDING, пока wrapper не записал результат (старые wrapper'ы RA-0004 его не записывают).
    pub ret: i64,
}

#[derive(Debug)]
pub struct Ledger {
    count: u64,
    buf: [LedgerEntry; LEDGER_LEN],
}

impl Ledger {
    pub const fn new() -> Self {
        Ledger { count: 0, buf: [LedgerEntry { seq: 0, id: 0, tid: 0, qpc: 0, ret: RET_PENDING }; LEDGER_LEN] }
    }
    pub fn enter(&mut self, id: u32, tid: u32, qpc: u64) -> u64 {
        self.count += 1;
        let seq = self.count;
        self.buf[((seq - 1) % LEDGER_LEN as u64) as usize] = LedgerEntry { seq, id, tid, qpc, ret: RET_PENDING };
        seq
    }
    pub fn set_ret(&mut self, seq: u64, ret: i64) {
        if seq == 0 {
            return;
        }
        let i = ((seq - 1) % LEDGER_LEN as u64) as usize;
        if self.buf[i].seq == seq {
            self.buf[i].ret = ret;
        }
    }
    /// От старых к новым.
    pub fn snapshot(&self) -> Vec<LedgerEntry> {
        let first = self.count.saturating_sub(LEDGER_LEN as u64) + 1;
        (first..=self.count).map(|s| self.buf[((s - 1) % LEDGER_LEN as u64) as usize]).collect()
    }
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger::new());

pub fn ledger_enter(id: u32) -> u64 {
    let tid = current_tid();
    let qpc = now_qpc();
    LEDGER.lock().unwrap_or_else(|e| e.into_inner()).enter(id, tid, qpc)
}

pub fn ledger_ret(seq: u64, ret: i64) {
    LEDGER.lock().unwrap_or_else(|e| e.into_inner()).set_ret(seq, ret);
}

pub fn ledger_format(entries: &[LedgerEntry], max: usize) -> String {
    let skip = entries.len().saturating_sub(max);
    let v: Vec<String> = entries[skip..]
        .iter()
        .map(|e| {
            let r = if e.ret == RET_PENDING { "?".to_string() } else { format!("{:#x}", e.ret as u64) };
            format!("#{} {} tid={} t={} ret={}", e.seq, call_name(e.id), e.tid, e.qpc, r)
        })
        .collect();
    if v.is_empty() {
        "(empty)".into()
    } else {
        v.join(" | ")
    }
}

/// Для обработчика исключений: не блокируется.
pub fn ledger_dump_try(max: usize) -> String {
    match LEDGER.try_lock() {
        Ok(g) => format!("dll={PROXY_ALIAS} {}", ledger_format(&g.snapshot(), max)),
        Err(_) => format!("dll={PROXY_ALIAS} ledger-busy"),
    }
}

// ---------------------------------------------------------------- guarded-чтение чужой памяти (Windows)
#[cfg(windows)]
#[repr(C)]
struct Mbi {
    base: usize,
    alloc_base: usize,
    alloc_prot: u32,
    partition: u16,
    _p1: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    ty: u32,
    _p2: u32,
}
#[cfg(windows)]
const _: () = assert!(core::mem::size_of::<Mbi>() == 48); // x86_64 MEMORY_BASIC_INFORMATION

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn QueryPerformanceCounter(out: *mut i64) -> i32;
    fn VirtualQuery(addr: *const c_void, out: *mut Mbi, len: usize) -> usize;
}

/// Сколько байт начиная с `addr` (не больше `want`) читаемы СЕЙЧАС (MEM_COMMIT, есть бит чтения, не GUARD/NOACCESS).
/// Это диагностическая защита от падения в нашем собственном логгере, а не гарантия против гонок.
pub fn readable_len(addr: usize, want: usize) -> usize {
    #[cfg(windows)]
    {
        if addr == 0 || want == 0 {
            return 0;
        }
        let mut got = 0usize;
        let mut cur = addr;
        while got < want {
            let mut m: Mbi = unsafe { core::mem::zeroed() };
            let r = unsafe { VirtualQuery(cur as *const c_void, &mut m, core::mem::size_of::<Mbi>()) };
            if r == 0 {
                break;
            }
            let readable = m.state == 0x1000 && (m.protect & 0x101) == 0 && (m.protect & 0xEE) != 0;
            if !readable {
                break;
            }
            let end = m.base.saturating_add(m.region_size);
            if end <= cur {
                break;
            }
            let take = (want - got).min(end - cur);
            got += take;
            cur = cur.saturating_add(take);
        }
        got
    }
    #[cfg(not(windows))]
    {
        let _ = (addr, want);
        0
    }
}

/// Копия до `n` читаемых байт (может вернуть меньше или пусто).
pub fn read_bytes_guarded(addr: usize, n: usize) -> Vec<u8> {
    let k = readable_len(addr, n);
    if k == 0 {
        return Vec::new();
    }
    unsafe { core::slice::from_raw_parts(addr as *const u8, k).to_vec() }
}

/// Чистый предикат защиты: страница закоммичена и в PROTECT есть бит записи.
/// PAGE_GUARD (0x100) и PAGE_NOACCESS (0x01) исключены; RW/WRITECOPY/EXECUTE_RW/EXECUTE_WRITECOPY = 0xCC.
pub fn writable_protect(protect: u32) -> bool {
    const EXCLUDED: u32 = 0x101;
    const WRITE_BITS: u32 = 0xCC;
    protect & EXCLUDED == 0 && protect & WRITE_BITS != 0
}

/// Сколько байт начиная с `addr` (не больше `want`) ЗАПИСЫВАЕМЫ сейчас (MEM_COMMIT, есть бит записи).
/// Диагностическая защита от AV в нашем же обработчике; гонку с чужим VirtualProtect не исключает.
pub fn writable_len(addr: usize, want: usize) -> usize {
    #[cfg(windows)]
    {
        if addr == 0 || want == 0 {
            return 0;
        }
        let mut got = 0usize;
        let mut cur = addr;
        while got < want {
            let mut m: Mbi = unsafe { core::mem::zeroed() };
            let r = unsafe { VirtualQuery(cur as *const c_void, &mut m, core::mem::size_of::<Mbi>()) };
            if r == 0 {
                break;
            }
            if m.state != 0x1000 || !writable_protect(m.protect) {
                break;
            }
            let end = m.base.saturating_add(m.region_size);
            if end <= cur {
                break;
            }
            let take = (want - got).min(end - cur);
            got += take;
            cur = cur.saturating_add(take);
        }
        got
    }
    #[cfg(not(windows))]
    {
        let _ = (addr, want);
        0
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

// ---------------------------------------------------------------- политики RA-0004 (БЕЗ ИЗМЕНЕНИЙ)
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

// ---------------------------------------------------------------- политики RQ-0005 (отдельная структура)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceMode {
    /// ПО УМОЛЧАНИЮ. Идентично старому stub'у: E_NOTIMPL, *ppDevice НЕ трогаем. Чистое наблюдение.
    Fail,
    /// E_NOTIMPL + *ppDevice = NULL (COM-конвенция «на ошибке out-параметр обнулён», PRECEDENT; не проверено на образе).
    FailNull,
    /// DIAG-ONLY: S_OK + указатель на tripwire-объект. Любой вызов метода (slot>=3) пишет trace и ЗАВЕРШАЕТ процесс.
    Tripwire,
    /// DIAG-ONLY: как Tripwire, но после записи trace метод возвращает E_NOTIMPL и процесс продолжает (HYPOTHESIS: падения
    /// после этого могут быть вторичными; режим нужен только чтобы посчитать касания).
    TripwireLog,
    /// Создать НАСТОЯЩИЙ `ID3D12Device` на GPU хоста и отдать его образу.
    /// MEASURED (run pid 12808): образ трогает слоты 26 и 8 — это стандартные методы `ID3D12Device`
    /// (`GetCustomHeapProperties`, `CreateCommandQueue`), а не Xbox-расширения. Значит префикс vtable
    /// совпадает и настоящий девайс подходит. Xbox-методы за пределами базового интерфейса — UNKNOWN.
    Real,
}

#[derive(Clone, Copy, Debug)]
pub struct Rq5Policy {
    pub gfx_device: DeviceMode,
    /// Дампить 128 байт кода вокруг фатального исключения в trace (внешний файл). RTC_DIAG_VEH_BYTES=0 отключает.
    pub veh_bytes: bool,
    /// Установить наблюдающий UnhandledExceptionFilter (цепочка к предыдущему). RTC_DIAG_UEF=0 отключает.
    pub veh_uef: bool,
    /// Логировать MSVC C++ throw (`0xE06D7363`) со стеком и именем типа. RTC_DIAG_CPP_THROW=1 включает.
    /// По умолчанию выключено: throw — обычный поток управления, а не сбой.
    pub cpp_throw: bool,
}

impl Default for Rq5Policy {
    fn default() -> Self {
        Rq5Policy { gfx_device: DeviceMode::Fail, veh_bytes: true, veh_uef: true, cpp_throw: false }
    }
}

pub fn parse_rq5_policy(get: &dyn Fn(&str) -> Option<String>) -> (Rq5Policy, Vec<String>) {
    let mut p = Rq5Policy::default();
    let mut warn = Vec::new();
    if let Some(v) = get("RTC_GFX_DEVICE") {
        match v.as_str() {
            "fail" => p.gfx_device = DeviceMode::Fail,
            "fail_null" => p.gfx_device = DeviceMode::FailNull,
            "tripwire" => p.gfx_device = DeviceMode::Tripwire,
            "real" => p.gfx_device = DeviceMode::Real,
            "tripwire_log" => p.gfx_device = DeviceMode::TripwireLog,
            o => warn.push(format!("RTC_GFX_DEVICE={o:?} unknown (fail|fail_null|tripwire|tripwire_log); default kept")),
        }
    }
    if let Some(v) = get("RTC_DIAG_VEH_BYTES") {
        match v.as_str() {
            "0" => p.veh_bytes = false,
            "1" => p.veh_bytes = true,
            o => warn.push(format!("RTC_DIAG_VEH_BYTES={o:?} unknown (0|1); default kept")),
        }
    }
    if let Some(v) = get("RTC_DIAG_UEF") {
        match v.as_str() {
            "0" => p.veh_uef = false,
            "1" => p.veh_uef = true,
            o => warn.push(format!("RTC_DIAG_UEF={o:?} unknown (0|1); default kept")),
        }
    }
    if let Some(v) = get("RTC_DIAG_CPP_THROW") {
        match v.as_str() {
            "0" => p.cpp_throw = false,
            "1" => p.cpp_throw = true,
            o => warn.push(format!("RTC_DIAG_CPP_THROW={o:?} unknown (0|1); default kept")),
        }
    }
    (p, warn)
}

static POLICY5: OnceLock<(Rq5Policy, Vec<String>)> = OnceLock::new();

pub fn rq5_policy() -> &'static Rq5Policy {
    &POLICY5
        .get_or_init(|| parse_rq5_policy(&|k| std::env::var(k).ok()))
        .0
}

static INIT: Once = Once::new();

/// `RTC_APU=1|heap` turns on the DIAG audio memory/object bridge; `RTC_APU=2|nullcodec|silent`
/// additionally answers ACP SubmitCommand with a diagnostic sink (NO decode, NO messages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApuMode {
    Off,
    Heap,
    NullCodec,
}

pub fn parse_apu_mode(value: Option<&str>) -> ApuMode {
    match value.map(str::trim) {
        Some("1") | Some("heap") => ApuMode::Heap,
        Some("2") | Some("nullcodec") | Some("silent") => ApuMode::NullCodec,
        _ => ApuMode::Off,
    }
}

pub fn apu_mode() -> ApuMode {
    static M: OnceLock<ApuMode> = OnceLock::new();
    *M.get_or_init(|| parse_apu_mode(std::env::var("RTC_APU").ok().as_deref()))
}

pub fn apu_bridge_enabled() -> bool {
    apu_mode() != ApuMode::Off
}

pub fn apu_nullcodec() -> bool {
    apu_mode() == ApuMode::NullCodec
}

/// Вызывается первой строкой каждого typed-wrapper'а. НИКОГДА не из DllMain (loader lock).
pub fn ensure_init() -> &'static Policy {
    INIT.call_once(|| {
        let p = policy();
        trace(&format!("TYPED init alias={PROXY_ALIAS} tid={} qpc={}", current_tid(), now_qpc()));
        trace(&format!("TYPED init policy={p:?}"));
        if let Some((_, warns)) = POLICY.get() {
            for w in warns {
                trace(&format!("TYPED policy-warning {w}"));
            }
        }
        let p5 = rq5_policy();
        trace(&format!("TYPED init rq5={p5:?}"));
        if let Some((_, warns)) = POLICY5.get() {
            for w in warns {
                trace(&format!("TYPED rq5 policy-warning {w}"));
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
    fn apu_mode_parses_only_the_documented_values() {
        assert_eq!(parse_apu_mode(Some("1")), ApuMode::Heap);
        assert_eq!(parse_apu_mode(Some(" heap ")), ApuMode::Heap);
        assert_eq!(parse_apu_mode(Some("2")), ApuMode::NullCodec);
        assert_eq!(parse_apu_mode(Some("nullcodec")), ApuMode::NullCodec);
        assert_eq!(parse_apu_mode(Some("silent")), ApuMode::NullCodec);
        assert_eq!(parse_apu_mode(Some("0")), ApuMode::Off);
        assert_eq!(parse_apu_mode(None), ApuMode::Off);
    }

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

    #[test]
    fn rq5_defaults_are_stub_identical() {
        let (p, w) = parse_rq5_policy(&|_| None);
        assert!(w.is_empty());
        assert_eq!(p.gfx_device, DeviceMode::Fail); // поведение = старый stub
        assert!(p.veh_bytes && p.veh_uef);
        assert!(!p.cpp_throw); // throw-трасса — только по запросу
    }

    #[test]
    fn cpp_throw_flag_is_opt_in_only() {
        let (p, _) = parse_rq5_policy(&|k| (k == "RTC_DIAG_CPP_THROW").then(|| "1".to_string()));
        assert!(p.cpp_throw);
        let (p, w) = parse_rq5_policy(&|k| (k == "RTC_DIAG_CPP_THROW").then(|| "yes".to_string()));
        assert!(!p.cpp_throw);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn rq5_parses_modes_and_warns() {
        for (s, m) in [
            ("fail", DeviceMode::Fail),
            ("fail_null", DeviceMode::FailNull),
            ("tripwire", DeviceMode::Tripwire),
            ("tripwire_log", DeviceMode::TripwireLog),
        ] {
            let (p, w) = parse_rq5_policy(&|k| (k == "RTC_GFX_DEVICE").then(|| s.to_string()));
            assert_eq!(p.gfx_device, m);
            assert!(w.is_empty());
        }
        let (p, w) = parse_rq5_policy(&|k| match k {
            "RTC_GFX_DEVICE" => Some("success".into()), // «success» намеренно не существует
            "RTC_DIAG_UEF" => Some("0".into()),
            _ => None,
        });
        assert_eq!(p.gfx_device, DeviceMode::Fail);
        assert!(!p.veh_uef);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn ledger_orders_and_wraps() {
        let mut l = Ledger::new();
        assert!(l.snapshot().is_empty());
        let a = l.enter(CALL_XMEM_VIRTUAL_ALLOC, 7, 100);
        let b = l.enter(CALL_GFX_CREATE_DEVICE, 7, 200);
        assert_eq!((a, b), (1, 2));
        l.set_ret(b, 0x8000_4001);
        let s = l.snapshot();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].ret, RET_PENDING);
        assert_eq!(s[1].ret, 0x8000_4001);
        assert_eq!((s[0].qpc, s[1].qpc), (100, 200));
        for _ in 0..40 {
            l.enter(CALL_XMEM_TRANSFER_MEMORY, 1, 0);
        }
        let s = l.snapshot();
        assert_eq!(s.len(), LEDGER_LEN);
        // всего 2 + 40 = 42 записи; окно из 32 последних = seq 11..=42
        assert_eq!(s.first().unwrap().seq, 42 - LEDGER_LEN as u64 + 1);
        assert_eq!(s.last().unwrap().seq, 42);
        l.set_ret(1, 5); // давно вытеснена — не должна испортить чужую запись
        assert!(l.snapshot().iter().all(|e| e.ret == RET_PENDING));
    }

    #[test]
    fn ledger_format_is_readable() {
        let e = [
            LedgerEntry { seq: 1, id: CALL_XMEM_VIRTUAL_ALLOC, tid: 4, qpc: 11, ret: RET_PENDING },
            LedgerEntry { seq: 2, id: CALL_GFX_CREATE_DEVICE, tid: 4, qpc: 22, ret: 0x8000_4001 },
        ];
        let s = ledger_format(&e, 8);
        assert!(s.contains("#1 XMemVirtualAlloc tid=4 t=11 ret=?"));
        assert!(s.contains("#2 D3D12XboxCreateDevice tid=4 t=22 ret=0x80004001"));
        assert_eq!(ledger_format(&[], 8), "(empty)");
    }

    #[test]
    fn call_names_cover_all_ids() {
        for id in 1..=10 {
            assert_ne!(call_name(id), "none");
        }
        assert_eq!(call_name(0), "none");
    }

    #[test]
    fn writable_protect_accepts_only_write_bits() {
        for p in [0x04u32, 0x08, 0x40, 0x80, 0x44, 0x88] {
            assert!(writable_protect(p), "{p:#x} must be writable");
        }
        for p in [0x00u32, 0x01, 0x02, 0x20, 0x10, 0x104, 0x101] {
            assert!(!writable_protect(p), "{p:#x} must not be writable");
        }
    }
}
