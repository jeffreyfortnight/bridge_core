//! typed_observe.rs — RQ-0006: observe-only typed wrapper'ы для ОСТАВШИХСЯ экспортов `alloc_shim`,
//! которые до сих пор шли через argument-agnostic stub и поэтому были НЕВИДИМЫ в VEH-ledger.
//!
//! Что это и чем НЕ является
//! * Это НЕ починка. Каждый wrapper возвращает ровно то, что (по предположению, см. ниже) возвращал старый stub,
//!   и только пишет trace + кольцо последних вызовов. «Успех» нигде не имитируется.
//! * Файлы RA-0004/RA-0005 (typed_common/typed_alloc/typed_gfx/typed_gfx_device/typed_xmem_phys/diag_veh/build.rs)
//!   НЕ изменены и не заменяются. Модуль только ИСПОЛЬЗУЕТ их pub-API:
//!     typed_common::{ensure_init, trace, trace_try, current_tid, now_qpc, hex, read_bytes_guarded, readable_len, PROXY_ALIAS}
//!     typed_alloc::{Region, regions_snapshot}      typed_xmem_phys::{describe_region, find_region}
//!     diag_veh::{describe_addr, backtrace_string, is_fatalish}
//!   Если вы переименовали что-то из этого локально — правятся только строки `use` ниже.
//! * Собственное кольцо (`OBS ring`) + собственный VEH (ставится последним, first=0), чтобы НЕ трогать
//!   `LEDGER`/`CALL_*`/`call_name()` из typed_common. Порядок между typed- и observe-строками — порядок строк в общем trace-файле.
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.
//!
//! ЧТО ИЗВЕСТНО О ТАБЛИЦЕ ЭКСПОРТОВ
//! * MEASURED (docs/outbox/RQ-0003.md, SDK-заголовок): 12 импортов образа из alloc_shim, нейтральные имена из заголовка:
//!     alloc, alloc_default, free, free_default, virtual_alloc*, alloc_physical_pages*, free_physical_pages,
//!     map_physical_pages*, map_physical_pages_scatter*, transfer_memory*, get_ws_stats, is_tools_mem_available
//!   (* = уже typed в RA-0004/RA-0005). Здесь типизируются ОСТАВШИЕСЯ 7 + XMemVirtualQuery.
//! * UNKNOWN: реальные ИМЕНА ИМПОРТОВ этих 7 (F-5 из RQ-0005: имена импорта ≠ имена заголовка). Они в вашем локальном
//!   exports/alloc_shim.txt (строки без typed=) — привязка идёт по ним, см. exports/alloc_shim.txt в этом пакете.
//! * XMemVirtualQuery: имя — MEASURED (HANDOFF: добавлен в E1b), сигнатура — UNKNOWN (HYPOTHESIS: VirtualQuery-подобная).
//!   Поэтому wrapper берёт 4 «сырых» слова rcx/rdx/r8/r9 и НИЧЕГО не разыменовывает и не пишет.
//!
//! ПОВЕДЕНИЕ = СТАРЫЙ STUB (ПРЕДПОЛОЖЕНИЕ, UNKNOWN для alloc*/free*/ws/tools/query):
//!   см. `stub_ret()`: везде 0 (NULL / FALSE / void). Исходник proxy/runtime.rs мне не виден. ПРОВЕРЬТЕ по вашему
//!   per-module untyped-trace (там есть `ret=`): если старый stub возвращал не 0 — поправьте ТОЛЬКО `stub_ret()`.
//!   Last-error: wrapper сохраняет GetLastError на входе и восстанавливает на выходе (наш логгер его не портит).
//!
//! Нагрузка: alloc/free могут вызываться очень часто. В trace пишутся первые FULL_FIRST вызовов каждого символа,
//! далее каждый SAMPLE_EVERY-й; кольцо и счётчики пишутся ВСЕГДА (мьютекс + QPC), дамп кольца — при фатальном исключении.

use crate::diag_veh::backtrace_string;
use crate::typed_alloc::{regions_snapshot, Region};
use crate::typed_common::{current_tid, ensure_init, now_qpc, trace, PROXY_ALIAS};
use crate::typed_xmem_phys::describe_region;
use std::sync::Mutex;

#[cfg(windows)]
use core::ffi::c_void;

// ---------------------------------------------------------------- наблюдаемые символы

pub const OBS_COUNT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obs {
    /// Имя импорта известно (MEASURED), сигнатура — UNKNOWN.
    VirtualQuery,
    /// void* alloc(size_t Size, uint64_t Attributes)           (SDK-имя без префикса; имя импорта UNKNOWN)
    Alloc,
    /// void* alloc_default(size_t Size, uint64_t Attributes)
    AllocDefault,
    /// void free(void* Address, uint64_t Attributes)
    Free,
    /// void free_default(void* Address, uint64_t Attributes)
    FreeDefault,
    /// BOOL free_physical_pages(uintptr_t NumberOfPages, const uintptr_t* PageArray)
    FreePhysicalPages,
    /// BOOL get_ws_stats(uint32_t WorkingSetFlags, void* Statistics)   // struct 120 B, align 8 (RQ-0003)
    GetWsStats,
    /// BOOL is_tools_mem_available(void)
    IsToolsMemAvailable,
}

impl Obs {
    pub const ALL: [Obs; OBS_COUNT] = [
        Obs::VirtualQuery,
        Obs::Alloc,
        Obs::AllocDefault,
        Obs::Free,
        Obs::FreeDefault,
        Obs::FreePhysicalPages,
        Obs::GetWsStats,
        Obs::IsToolsMemAvailable,
    ];
    pub const fn idx(self) -> usize {
        self as usize
    }
    pub const fn name(self) -> &'static str {
        match self {
            Obs::VirtualQuery => "XMemVirtualQuery",
            Obs::Alloc => "alloc",
            Obs::AllocDefault => "alloc_default",
            Obs::Free => "free",
            Obs::FreeDefault => "free_default",
            Obs::FreePhysicalPages => "free_physical_pages",
            Obs::GetWsStats => "get_ws_stats",
            Obs::IsToolsMemAvailable => "is_tools_mem_available",
        }
    }
}

/// ЕДИНСТВЕННОЕ место, где решается, что вернуть. UNKNOWN: значения старых stub'ов мне не видны; везде 0.
/// ADAPT HERE: если ваш per-module untyped-trace показывает у старого stub'а другой `ret=`, правьте только здесь.
pub fn stub_ret(_which: Obs) -> usize {
    0
}

pub const REASON: &str = "observe-only: returns what the old stub is ASSUMED to return (0); \
meaning of this result for the image: UNKNOWN";

// ---------------------------------------------------------------- кольцо вызовов (чистая логика)

pub const RING_LEN: usize = 64;
pub const FULL_FIRST: u64 = 32;
pub const SAMPLE_EVERY: u64 = 4096;

/// Писать ли строку в trace для n-го (с 1) вызова данного символа.
pub fn should_log(nth: u64) -> bool {
    nth <= FULL_FIRST || nth % SAMPLE_EVERY == 0
}

#[derive(Clone, Copy, Debug)]
pub struct ObsEntry {
    pub seq: u64,
    pub which: Obs,
    pub tid: u32,
    pub qpc: u64,
    pub args: [usize; 4],
    pub ret: usize,
}

const EMPTY: ObsEntry = ObsEntry { seq: 0, which: Obs::VirtualQuery, tid: 0, qpc: 0, args: [0; 4], ret: 0 };

#[derive(Debug)]
pub struct Ring {
    count: u64,
    buf: [ObsEntry; RING_LEN],
    per: [u64; OBS_COUNT],
}

impl Ring {
    pub const fn new() -> Self {
        Ring { count: 0, buf: [EMPTY; RING_LEN], per: [0; OBS_COUNT] }
    }

    /// Возвращает (глобальный seq, номер вызова этого символа).
    pub fn record(&mut self, which: Obs, tid: u32, qpc: u64, args: [usize; 4], ret: usize) -> (u64, u64) {
        self.count += 1;
        let seq = self.count;
        self.per[which.idx()] += 1;
        self.buf[((seq - 1) % RING_LEN as u64) as usize] = ObsEntry { seq, which, tid, qpc, args, ret };
        (seq, self.per[which.idx()])
    }

    /// От старых к новым.
    pub fn snapshot(&self) -> Vec<ObsEntry> {
        let first = self.count.saturating_sub(RING_LEN as u64) + 1;
        (first..=self.count).map(|s| self.buf[((s - 1) % RING_LEN as u64) as usize]).collect()
    }

    pub fn counts(&self) -> [u64; OBS_COUNT] {
        self.per
    }

    pub fn total(&self) -> u64 {
        self.count
    }
}

static RING: Mutex<Ring> = Mutex::new(Ring::new());

pub fn counts_string(c: &[u64; OBS_COUNT]) -> String {
    Obs::ALL.iter().map(|o| format!("{}={}", o.name(), c[o.idx()])).collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- форматирование (чистая логика)

/// Человекочитаемые аргументы. Ничего не разыменовывает (кроме поиска адреса в таблице уже выданных регионов).
pub fn describe_args(which: Obs, a: [usize; 4], regions: &[Region]) -> String {
    match which {
        Obs::VirtualQuery => format!(
            "a0={:#x} a1={:#x} a2={:#x} a3={:#x} (signature UNKNOWN; VirtualQuery-like is HYPOTHESIS) a0 {}",
            a[0], a[1], a[2], a[3], describe_region(a[0], regions)
        ),
        Obs::Alloc | Obs::AllocDefault => format!("size={:#x} attributes={:#x}", a[0], a[1]),
        Obs::Free | Obs::FreeDefault => format!(
            "addr={:#x} {} attributes={:#x}",
            a[0],
            describe_region(a[0], regions),
            a[1]
        ),
        Obs::FreePhysicalPages => format!("pages={:#x} page_array={:#x}", a[0], a[1]),
        Obs::GetWsStats => format!("flags={:#x} stats_ptr={:#x}", a[0] as u32, a[1]),
        Obs::IsToolsMemAvailable => "(no args)".to_string(),
    }
}

/// `qpf` — QueryPerformanceFrequency (0 = неизвестна → показываем только тики).
pub fn fmt_entry(e: &ObsEntry, fault_tid: u32, now: u64, qpf: u64) -> String {
    let age = now.saturating_sub(e.qpc);
    let age_txt = if qpf > 0 {
        format!("age_us={}", (age as u128 * 1_000_000u128 / qpf as u128) as u64)
    } else {
        format!("age_ticks={age}")
    };
    format!(
        "#{} {} tid={}({}) {} a=[{:#x},{:#x},{:#x},{:#x}] ret={:#x}",
        e.seq,
        e.which.name(),
        e.tid,
        if e.tid == fault_tid { "fault-thread" } else { "other-thread" },
        age_txt,
        e.args[0],
        e.args[1],
        e.args[2],
        e.args[3],
        e.ret
    )
}

/// Главный вывод дампа: что кольцо говорит про фатальное исключение.
pub fn fault_hint(entries: &[ObsEntry], total: u64, fault_tid: u32) -> String {
    if total == 0 {
        return "NONE of the 8 observed exports was called before this exception \
(MEASURED by this ring, if the line is present). The culprit is NOT one of them: look at the image itself, \
at the other proxy DLLs (apu_x/audio_x/chad_x/gfx_extra/cred_x/gfx_x 3rd export) or at a non-call cause"
            .to_string();
    }
    match entries.iter().rev().find(|e| e.tid == fault_tid) {
        Some(e) => format!(
            "last observed call on the FAULT thread = {} (#{}); calls observed in total={total}. \
Whether it is the cause: HYPOTHESIS — compare with the typed lines above it in the trace file",
            e.which.name(),
            e.seq
        ),
        None => format!(
            "observed calls exist (total={total}) but NONE on the fault thread within the last {RING_LEN}: \
they came from other threads; an observed export is unlikely to be the direct predecessor on this thread"
        ),
    }
}

/// Анализ байт вокруг int3. `pre` — до адреса исключения (до 8 байт), `at` — начиная с адреса. PRECEDENT-идиомы MSVC.
pub fn idiom_from_bytes(pre: &[u8], at: &[u8], address: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    match at.first() {
        Some(0xCC) => out.push("byte@address=cc(int3)".into()),
        Some(b) => out.push(format!("byte@address={b:02x}(NOT cc: ExceptionAddress semantics differ, UNKNOWN)")),
        None => out.push("byte@address=unreadable".into()),
    }
    let n = pre.len();
    let short_jcc_over_1 = n >= 2 && (0x70..=0x7F).contains(&pre[n - 2]) && pre[n - 1] == 0x01;
    let near_jcc_over_1 = n >= 6
        && pre[n - 6] == 0x0F
        && (0x80..=0x8F).contains(&pre[n - 5])
        && pre[n - 4..] == [0x01, 0x00, 0x00, 0x00];
    if short_jcc_over_1 {
        out.push(format!(
            "idiom=short jcc({:02x}) over this 1-byte int3 — consistent with `if(cond) __debugbreak()` (HYPOTHESIS)",
            pre[n - 2]
        ));
    } else if near_jcc_over_1 {
        out.push(format!(
            "idiom=near jcc(0f {:02x}) over this 1-byte int3 — consistent with `if(cond) __debugbreak()` (HYPOTHESIS)",
            pre[n - 5]
        ));
    } else if pre.last() == Some(&0xCC) {
        out.push("idiom=preceded by another cc (padding run or multiple int3)".into());
    } else {
        out.push("idiom=no jcc-over-int3 right before it".into());
    }
    // Если cc — межфункциональный паддинг, следующая функция начинается с 16-выровненного адреса (PRECEDENT: MSVC).
    if (address + 1) % 16 == 0 {
        out.push("next_byte_16_aligned=yes (inter-function padding NOT excluded)".into());
    } else {
        out.push("next_byte_16_aligned=no (not inter-function padding under 16-byte function alignment, PRECEDENT)".into());
    }
    out.join(" | ")
}

/// ZF/CF/SF из EFLAGS. Нужно, чтобы проверить `test rax,rax; jne +1; int3` (ZF=1 → прыжок не взят → int3).
pub fn flag_summary(eflags: u32) -> String {
    format!(
        "CF={} ZF={} SF={} OF={}",
        eflags & 1,
        (eflags >> 6) & 1,
        (eflags >> 7) & 1,
        (eflags >> 11) & 1
    )
}

// ---------------------------------------------------------------- системные мелочи (last-error)

#[cfg(windows)]
mod sys {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
        fn SetLastError(code: u32);
    }
    pub fn last_error() -> u32 {
        unsafe { GetLastError() }
    }
    pub fn set_last_error(c: u32) {
        unsafe { SetLastError(c) }
    }
}
#[cfg(not(windows))]
#[allow(dead_code)]
mod sys {
    pub fn last_error() -> u32 {
        0
    }
    pub fn set_last_error(_c: u32) {}
}

// ---------------------------------------------------------------- общее ядро wrapper'ов

#[inline(never)]
#[cfg_attr(not(windows), allow(dead_code))] // на не-Windows вызывается только wrapper'ами, которых там нет
fn observe(which: Obs, args: [usize; 4]) -> usize {
    let gle = sys::last_error(); // сохранить ДО нашей инициализации/логгера
    let _ = ensure_init();
    probe::install_once();
    let ret = stub_ret(which);
    let tid = current_tid();
    let qpc = now_qpc();
    let (seq, nth) = {
        let mut g = RING.lock().unwrap_or_else(|e| e.into_inner());
        g.record(which, tid, qpc, args, ret)
    };
    if should_log(nth) {
        let regions = regions_snapshot();
        trace(&format!(
            "CALL observe {} alias={PROXY_ALIAS} #{seq} n={nth} tid={tid} t={qpc} | {} | ret={ret:#x} grade=UNKNOWN reason=\"{REASON}\" | caller={}",
            which.name(),
            describe_args(which, args, &regions),
            backtrace_string(0, 6)
        ));
    }
    sys::set_last_error(gle);
    ret
}

// ---------------------------------------------------------------- экспортируемые wrapper'ы

/// XMemVirtualQuery: имя — MEASURED, сигнатура — UNKNOWN. Четыре сырых слова; никаких разыменований и записей.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xmem_virtual_query(a0: usize, a1: usize, a2: usize, a3: usize) -> usize {
    observe(Obs::VirtualQuery, [a0, a1, a2, a3])
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_alloc(size: usize, attributes: u64) -> *mut c_void {
    observe(Obs::Alloc, [size, attributes as usize, 0, 0]) as *mut c_void
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_alloc_default(size: usize, attributes: u64) -> *mut c_void {
    observe(Obs::AllocDefault, [size, attributes as usize, 0, 0]) as *mut c_void
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_free(address: *mut c_void, attributes: u64) {
    let _ = observe(Obs::Free, [address as usize, attributes as usize, 0, 0]);
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_free_default(address: *mut c_void, attributes: u64) {
    let _ = observe(Obs::FreeDefault, [address as usize, attributes as usize, 0, 0]);
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_free_physical_pages(number_of_pages: usize, page_array: *const usize) -> i32 {
    observe(Obs::FreePhysicalPages, [number_of_pages, page_array as usize, 0, 0]) as i32
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_get_ws_stats(flags: u32, statistics: *mut c_void) -> i32 {
    observe(Obs::GetWsStats, [flags as usize, statistics as usize, 0, 0]) as i32
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_alloc_is_tools_mem_available() -> i32 {
    observe(Obs::IsToolsMemAvailable, [0; 4]) as i32
}

// ---------------------------------------------------------------- свой VEH (только Windows)

#[cfg(not(windows))]
mod probe {
    pub fn install_once() {}
}

#[cfg(windows)]
mod probe {
    use super::{counts_string, fault_hint, flag_summary, fmt_entry, idiom_from_bytes, RING, RING_LEN};
    use crate::diag_veh::{describe_addr, is_fatalish};
    use crate::typed_alloc::regions_snapshot;
    use crate::typed_common::{current_tid, hex, now_qpc, read_bytes_guarded, readable_len, trace, trace_try, PROXY_ALIAS};
    use crate::typed_xmem_phys::{describe_region, find_region};
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Once;

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        num_params: u32,
        info: [usize; 15],
    }
    #[repr(C)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }
    type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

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
    const _: () = assert!(core::mem::size_of::<Mbi>() == 48);

    // diag_veh.rs объявляет тот же импорт со СВОИМ типом ExceptionPointers — это безвредно (тот же ABI).
    #[allow(clashing_extern_declarations)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: Filter) -> *mut c_void;
        fn VirtualQuery(addr: *const c_void, out: *mut Mbi, len: usize) -> usize;
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
        fn QueryPerformanceFrequency(out: *mut i64) -> i32;
    }

    static INSTALLED: Once = Once::new();
    static BP_DUMPS: AtomicU32 = AtomicU32::new(0);
    static OTHER_DUMPS: AtomicU32 = AtomicU32::new(0);

    /// Вызывается из observe() (НЕ из DllMain). first=0 → наш VEH вызывается ПОСЛЕ VEH из diag_veh (тот ставит first=1).
    pub fn install_once() {
        INSTALLED.call_once(|| {
            // Уважаем RTC_DIAG_VEH=0 (Policy.veh из RA-0004): тогда никакой диагностики исключений не ставим.
            if !crate::typed_common::policy().veh {
                trace("OBS veh skipped (RTC_DIAG_VEH=0)");
                return;
            }
            let h = unsafe { AddVectoredExceptionHandler(0, handler) };
            trace(&format!("OBS veh installed ok={} owner={PROXY_ALIAS}", !h.is_null()));
        });
    }

    /// Классификация значения регистра/слота стека. Диагностика, не гарантия (значение могло устареть).
    fn classify(v: usize, rsp: usize) -> String {
        if v == 0 {
            return "null".into();
        }
        if v < 0x10000 {
            return format!("small({v:#x})");
        }
        let d = describe_addr(v);
        if !d.ends_with("(no-module)") {
            return format!("{v:#x}={d}");
        }
        let (mut lo, mut hi) = (0usize, 0usize);
        unsafe { GetCurrentThreadStackLimits(&mut lo, &mut hi) };
        if lo != 0 && v >= lo && v < hi {
            return if v >= rsp {
                format!("{v:#x}=stack(rsp+{:#x})", v - rsp)
            } else {
                format!("{v:#x}=stack(rsp-{:#x})", rsp - v)
            };
        }
        let mut m: Mbi = unsafe { core::mem::zeroed() };
        let r = unsafe { VirtualQuery(v as *const c_void, &mut m, core::mem::size_of::<Mbi>()) };
        if r == 0 {
            return format!("{v:#x}=unqueryable");
        }
        let st = match m.state {
            0x1000 => "COMMIT",
            0x2000 => "RESERVE",
            0x10000 => "FREE",
            _ => "?",
        };
        let ty = match m.ty {
            0x20000 => "PRIVATE",
            0x40000 => "MAPPED",
            0x100_0000 => "IMAGE",
            0 => "-",
            _ => "?",
        };
        let regions = regions_snapshot();
        let xm = if find_region(v, &regions).is_some() {
            describe_region(v, &regions)
        } else {
            "not_in_xmem_regions_of_this_dll".to_string()
        };
        format!(
            "{v:#x}=vq(alloc_base={:#x} region={:#x}+{:#x} state={st} type={ty} prot={:#x}) {xm}",
            m.alloc_base,
            m.base,
            m.region_size,
            m.protect
        )
    }

    unsafe extern "system" fn handler(info: *mut ExceptionPointers) -> i32 {
        if info.is_null() {
            return 0;
        }
        let rec = unsafe { (*info).record };
        if rec.is_null() {
            return 0;
        }
        let (code, address) = unsafe { ((*rec).code, (*rec).address as usize) };
        if !is_fatalish(code) {
            return 0;
        }
        // Шумные first-chance AV образа не должны съесть дамп финального int3.
        let (ctr, limit) = if code == 0x8000_0003 { (&BP_DUMPS, 8) } else { (&OTHER_DUMPS, 2) };
        if ctr.fetch_add(1, Ordering::Relaxed) >= limit {
            return 0;
        }
        unsafe { dump(info, code, address) };
        0 // EXCEPTION_CONTINUE_SEARCH: поведение образа не меняется
    }

    unsafe fn dump(info: *mut ExceptionPointers, code: u32, address: usize) {
        let tid = current_tid();
        let now = now_qpc();
        let mut qpf: i64 = 0;
        unsafe { QueryPerformanceFrequency(&mut qpf) };
        let qpf = qpf.max(0) as u64;
        let (entries, counts, total) = match RING.try_lock() {
            Ok(g) => (g.snapshot(), g.counts(), g.total()),
            Err(_) => {
                trace_try(&format!("OBS fatal code={code:#010x} ring-busy owner={PROXY_ALIAS}"));
                return;
            }
        };
        trace_try(&format!(
            "OBS fatal code={code:#010x} at={} tid={tid} owner={PROXY_ALIAS} total_observed={total} counts=[{}]",
            describe_addr(address),
            counts_string(&counts)
        ));
        trace_try(&format!("OBS hint: {}", fault_hint(&entries, total, tid)));
        if let Some(e) = entries.iter().rev().find(|e| e.tid == tid) {
            trace_try(&format!("OBS last_on_fault_thread: {}", fmt_entry(e, tid, now, qpf)));
        }
        let skip = entries.len().saturating_sub(16);
        let lines: Vec<String> = entries[skip..].iter().map(|e| fmt_entry(e, tid, now, qpf)).collect();
        trace_try(&format!(
            "OBS ring[last {} of {RING_LEN}]: {}",
            lines.len(),
            if lines.is_empty() { "(empty)".to_string() } else { lines.join(" | ") }
        ));

        // Регистры и стек. Смещения x64 CONTEXT — PRECEDENT (как в diag_veh).
        let ctx = unsafe { (*info).context } as *const u8;
        if !ctx.is_null() {
            let r = |off: usize| unsafe { core::ptr::read_unaligned(ctx.add(off) as *const u64) } as usize;
            let eflags = unsafe { core::ptr::read_unaligned(ctx.add(0x44) as *const u32) };
            let rsp = r(0x98);
            let mut slots = Vec::new();
            for k in 0..4usize {
                let a = rsp.wrapping_add(k * 8);
                let v = if readable_len(a, 8) >= 8 { Some(unsafe { core::ptr::read_unaligned(a as *const u64) } as usize) } else { None };
                slots.push(match v {
                    Some(v) => format!("[rsp+{:#x}]={}", k * 8, classify(v, rsp)),
                    None => format!("[rsp+{:#x}]=unreadable", k * 8),
                });
            }
            trace_try(&format!(
                "OBS ptrs eflags[{}] rax={} rcx={} rdx={} r8={} r9={} | {}",
                flag_summary(eflags),
                classify(r(0x78), rsp),
                classify(r(0x80), rsp),
                classify(r(0x88), rsp),
                classify(r(0xB8), rsp),
                classify(r(0xC0), rsp),
                slots.join(" ")
            ));
        }

        // Байты вокруг адреса исключения: идиома «jcc через 1 байт + int3» и проверка паддинга.
        let pre = read_bytes_guarded(address.saturating_sub(8), 8);
        let pre = if pre.len() == 8 { pre } else { Vec::new() };
        let at = read_bytes_guarded(address, 8);
        trace_try(&format!(
            "OBS code pre8={} at8={} {}",
            hex(&pre),
            hex(&at),
            idiom_from_bytes(&pre, &at, address)
        ));
    }
}

// ---------------------------------------------------------------- тесты (чистая логика, на любом хосте)

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(base: usize, size: usize) -> Region {
        Region { base, size, xmem_flags: 0x21, orig_type: 0x2040_2000, host_type: 0x2000 }
    }

    #[test]
    fn every_stub_return_is_zero_and_documented() {
        // Контракт RQ-0006 п.4: по умолчанию = старый stub (предположительно 0); менять только stub_ret().
        for o in Obs::ALL {
            assert_eq!(stub_ret(o), 0, "{}", o.name());
        }
    }

    #[test]
    fn names_are_unique_and_indexes_dense() {
        let mut seen = std::collections::HashSet::new();
        for (i, o) in Obs::ALL.iter().enumerate() {
            assert_eq!(o.idx(), i);
            assert!(seen.insert(o.name()));
        }
        assert_eq!(seen.len(), OBS_COUNT);
    }

    #[test]
    fn sampling_logs_head_then_every_nth() {
        assert!(should_log(1) && should_log(FULL_FIRST));
        assert!(!should_log(FULL_FIRST + 1));
        assert!(!should_log(SAMPLE_EVERY - 1));
        assert!(should_log(SAMPLE_EVERY) && should_log(2 * SAMPLE_EVERY));
    }

    #[test]
    fn ring_orders_counts_and_wraps() {
        let mut r = Ring::new();
        assert!(r.snapshot().is_empty());
        assert_eq!(r.record(Obs::Alloc, 7, 10, [1, 2, 0, 0], 0), (1, 1));
        assert_eq!(r.record(Obs::Free, 7, 20, [3, 0, 0, 0], 0), (2, 1));
        assert_eq!(r.record(Obs::Alloc, 8, 30, [4, 0, 0, 0], 0), (3, 2));
        let s = r.snapshot();
        assert_eq!(s.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
        for _ in 0..100 {
            r.record(Obs::GetWsStats, 1, 0, [0; 4], 0);
        }
        let s = r.snapshot();
        assert_eq!(s.len(), RING_LEN);
        assert_eq!(s.last().unwrap().seq, 103);
        assert_eq!(s.first().unwrap().seq, 103 - RING_LEN as u64 + 1);
        assert_eq!(r.counts()[Obs::Alloc.idx()], 2);
        assert_eq!(r.counts()[Obs::GetWsStats.idx()], 100);
        assert_eq!(r.total(), 103);
        assert!(counts_string(&r.counts()).contains("alloc=2"));
    }

    #[test]
    fn describe_args_names_regions_and_never_derefs() {
        let rs = [reg(0x1000_0000, 0x1000)];
        assert_eq!(describe_args(Obs::Alloc, [0x40, 0x7, 0, 0], &rs), "size=0x40 attributes=0x7");
        let f = describe_args(Obs::Free, [0x1000_0010, 0, 0, 0], &rs);
        assert!(f.contains("in_region(base=0x10000000 off=0x10"), "{f}");
        assert!(describe_args(Obs::Free, [0x5, 0, 0, 0], &rs).contains("NOT_in_any_recorded_region"));
        // Сигнатура VirtualQuery UNKNOWN: ни один указатель не читается, адрес только ищется в таблице.
        let q = describe_args(Obs::VirtualQuery, [0xdead_0000, 0xbeef_0000, 0x30, 0], &rs);
        assert!(q.contains("signature UNKNOWN") && q.contains("a1=0xbeef0000"));
        assert_eq!(describe_args(Obs::IsToolsMemAvailable, [0; 4], &rs), "(no args)");
        assert_eq!(describe_args(Obs::GetWsStats, [0x1_0000_0003, 0x20, 0, 0], &rs), "flags=0x3 stats_ptr=0x20");
    }

    #[test]
    fn idiom_detects_assert_pattern_from_measured_bytes() {
        // MEASURED из RQ-0006: `cc` затем `48 8b 0d ...`. Адрес IMG+0x1d8e505 → следующий байт ...506 не 16-выровнен.
        let at = [0xCC, 0x48, 0x8B, 0x0D, 0, 0, 0, 0];
        let with_jcc = [0x48, 0x85, 0xC0, 0x75, 0x01];
        let s = idiom_from_bytes(&with_jcc, &at, 0x7ff6_0000_0000 + 0x1d8e505);
        assert!(s.contains("short jcc(75)"), "{s}");
        assert!(s.contains("next_byte_16_aligned=no"), "{s}");
        let near = [0x0F, 0x85, 0x01, 0x00, 0x00, 0x00];
        assert!(idiom_from_bytes(&near, &at, 0x1005).contains("near jcc(0f 85)"));
        assert!(idiom_from_bytes(&[0x90, 0x90], &at, 0x1005).contains("no jcc-over-int3"));
        assert!(idiom_from_bytes(&[0x90, 0xCC], &at, 0x1005).contains("another cc"));
        assert!(idiom_from_bytes(&[], &[0x90], 0x100f).contains("NOT cc"));
        // padding-кейс: следующий байт 16-выровнен — паддинг не исключён.
        assert!(idiom_from_bytes(&[], &at, 0x100f).contains("next_byte_16_aligned=yes"));
    }

    #[test]
    fn flags_decode() {
        assert_eq!(flag_summary(0x246), "CF=0 ZF=1 SF=0 OF=0");
        assert_eq!(flag_summary(0x0A87), "CF=1 ZF=0 SF=1 OF=1");
    }

    #[test]
    fn hint_distinguishes_none_other_thread_and_same_thread() {
        let h = fault_hint(&[], 0, 1);
        assert!(h.contains("NONE of the 8"));
        let mut r = Ring::new();
        r.record(Obs::Alloc, 5, 1, [0; 4], 0);
        let s = r.snapshot();
        assert!(fault_hint(&s, r.total(), 9).contains("NONE on the fault thread"));
        let h = fault_hint(&s, r.total(), 5);
        assert!(h.contains("last observed call on the FAULT thread = alloc"), "{h}");
    }

    #[test]
    fn entry_format_shows_thread_and_age() {
        let e = ObsEntry { seq: 3, which: Obs::Free, tid: 4, qpc: 1_000, args: [0x10, 0, 0, 0], ret: 0 };
        let s = fmt_entry(&e, 4, 11_000, 10_000_000);
        assert!(s.contains("#3 free tid=4(fault-thread) age_us=1000"), "{s}");
        assert!(fmt_entry(&e, 9, 11_000, 0).contains("other-thread) age_ticks=10000"));
    }
}
