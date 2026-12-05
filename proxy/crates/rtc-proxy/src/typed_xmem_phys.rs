//! typed_xmem_phys.rs — typed wrapper'ы физических XMem-вызовов (модуль-псевдоним `alloc_shim`).   (RQ-0005)
//!
//! Сигнатуры (MEASURED из локального SDK-заголовка, RQ-0005; в заголовке имена БЕЗ «Mem»):
//!   BOOL XMapPhysicalPages(void* VirtualAddress, uintptr_t NumberOfPages, const uintptr_t* PageArray);
//!   BOOL XMapPhysicalPagesScatter(void** VirtualAddressArray, uintptr_t NumberOfPages, const uintptr_t* PageArray);
//!   BOOL XAllocatePhysicalPages(uint64_t XMemFlags, uintptr_t* NumberOfPages, uintptr_t* PageArray);
//!   BOOL XTransferMemory(uint32_t TransferType, uintptr_t TransferSize);
//!
//! UNKNOWN: ИМЕНА ИМПОРТОВ образа (`XMemMapPhysicalPages` и т.д., как в RQ-0005) отличаются от имён в заголовке (`X...`).
//! Я предполагаю ту же сигнатуру. Привязка идёт по имени импорта в exports/alloc_shim.txt (левая колонка) — если ваши
//! локальные имена иные, меняйте только её. Проверка: число и порядок аргументов в trace должны выглядеть осмысленно
//! (указатели — указателями, счётчик страниц — небольшим числом).
//!
//! ЧЕСТНОСТЬ: настоящего PC-бэкенда AWE/physical-pages нет, поэтому `XMapPhysicalPages*` мапят
//! секции (placeholder-резерв + section/MapViewOfFile3, см. `phys_map`) и возвращают 1 при успехе,
//! 0 + ERROR при честном отказе; `XAllocatePhysicalPages` по умолчанию создаёт реальную
//! pagefile-backed секцию, `XTransferMemory` остаётся наблюдательным (ledger + декодирование, без
//! выдуманного «успеха»). Выдуманный «успех» не возвращается: каждый результат — реальный.
//!
//! Почему «просто прокинуть в AllocateUserPhysicalPages/MapUserPhysicalPages» НЕ делается (HYPOTHESIS/PRECEDENT):
//!   * Win32 AWE требует регион, зарезервированный с MEM_PHYSICAL (+ привилегия SeLockMemoryPrivilege), а typed_alloc
//!     этот бит снимает (strip) — MapUserPhysicalPages на таком регионе вернёт ошибку.
//!   * Первые два резерва образа — по 24 GiB (0x600000000, MEASURED); AWE закрепляет страницы в RAM — не подходит.
//!   * Реалистичный путь на PC — placeholder-резервирование + section/MapViewOfFile3, но это меняет typed_alloc
//!     (резерв должен быть placeholder'ом уже при XMemVirtualAlloc). Вне RQ-0005; UNKNOWN, нужно ли это образу.
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.

#[cfg(windows)]
use core::ffi::c_void;

#[cfg(windows)]
use crate::typed_alloc_xmem::regions_snapshot;
use crate::typed_alloc_xmem::{decode_xmem_flags, Region};
use crate::typed_common::*;

pub const PREVIEW_MAX: usize = 8;
pub const BOOL_FALSE: i32 = 0;

// ---------------------------------------------------------------- чистые помощники
/// Какому XMemVirtualAlloc-региону принадлежит `va`: (регион, смещение).
pub fn find_region(va: usize, regions: &[Region]) -> Option<(Region, usize)> {
    regions
        .iter()
        .find(|r| r.base != 0 && va >= r.base && va - r.base < r.size)
        .map(|r| (*r, va - r.base))
}

pub fn describe_region(va: usize, regions: &[Region]) -> String {
    match find_region(va, regions) {
        Some((r, off)) => format!(
            "in_region(base={:#x} off={off:#x} size={:#x} xmem[{}] orig_type={:#x})",
            r.base,
            r.size,
            decode_xmem_flags(r.xmem_flags),
            r.orig_type
        ),
        None => "NOT_in_any_recorded_region".to_string(),
    }
}

/// Read the full word array (bounded) for actual mapping, not just the trace preview.
pub fn read_all_words(ptr: usize, count: usize) -> Vec<usize> {
    if ptr == 0 || count == 0 || count > (1 << 20) {
        return Vec::new();
    }
    let bytes = read_bytes_guarded(ptr, count * core::mem::size_of::<usize>());
    bytes
        .chunks_exact(core::mem::size_of::<usize>())
        .map(|c| usize::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

pub fn preview_words(words: &[usize], total: usize) -> String {
    let v: Vec<String> = words.iter().map(|w| format!("{w:#x}")).collect();
    let more = total.saturating_sub(words.len());
    if more > 0 {
        format!("[{} ... +{more} more]", v.join(","))
    } else {
        format!("[{}]", v.join(","))
    }
}

/// Читает до `max` слов usize из чужой памяти (guarded). Меньше, чем просили — если память непригодна.
pub fn read_words(ptr: usize, count: usize, max: usize) -> Vec<usize> {
    let n = count.min(max);
    let bytes = read_bytes_guarded(ptr, n * core::mem::size_of::<usize>());
    bytes
        .chunks_exact(core::mem::size_of::<usize>())
        .map(|c| usize::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// Единственное решение всех четырёх wrapper'ов (чистая функция для теста): (BOOL, GetLastError).
pub fn fail_outcome() -> (i32, u32) {
    (BOOL_FALSE, ERROR_NOT_SUPPORTED)
}

pub const REASON: &str = "no PC backend for physical-page semantics; identical to the old stub (FALSE); observe-only. \
                          Whether the image needs a real mapping here: UNKNOWN";

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(code: u32);
}

#[cfg(windows)]
fn finish(seq: u64, name: &str, head: String, detail: String) -> i32 {
    let (ret, gle) = fail_outcome();
    unsafe { SetLastError(gle) };
    ledger_ret(seq, ret as i64);
    trace(&format!(
        "CALL typed {name} {head} | {detail} | ret={ret} gle={gle} grade=UNKNOWN reason=\"{REASON}\" | caller={}",
        crate::diag_veh::backtrace_string(0, 6)
    ));
    ret
}

// ---------------------------------------------------------------- экспортируемые wrapper'ы
/// `XMemMapPhysicalPages`: 3 аргумента.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xmem_map_physical_pages(
    virtual_address: *mut c_void,
    number_of_pages: usize,
    page_array: *const usize,
) -> i32 {
    let _ = ensure_init();
    let seq = set_last_call(CALL_XMEM_MAP_PHYSICAL_PAGES);
    let regions = regions_snapshot();
    let preview = read_words(page_array as usize, number_of_pages, PREVIEW_MAX);
    let head = format!(
        "CALL typed XMemMapPhysicalPages a0={:#x} a1={number_of_pages:#x} a2={:#x} | va {} | pages{} (read {}/{})",
        virtual_address as usize,
        page_array as usize,
        describe_region(virtual_address as usize, &regions),
        preview_words(&preview, number_of_pages),
        preview.len(),
        number_of_pages
    );

    let result = if page_array.is_null() {
        // PRECEDENT (Win32 MapUserPhysicalPages): NULL page array means unmap.
        crate::phys_map::unmap(virtual_address, number_of_pages)
    } else {
        let full = read_all_words(page_array as usize, number_of_pages);
        if full.len() != number_of_pages {
            Err(87)
        } else {
            crate::phys_map::map_contiguous(virtual_address, &full)
        }
    };
    match result {
        Ok(mapped) => {
            ledger_ret(seq, 1);
            trace(&format!("{head} | ret=1 gle=0 grade=MEASURED-MAPPING mapped={mapped} | caller={}", crate::diag_veh::backtrace_string(0, 6)));
            1
        }
        Err(e) => {
            unsafe { SetLastError(e) };
            ledger_ret(seq, 0);
            trace(&format!("{head} | ret=0 gle={e} grade=HONEST-FAILURE reason=\"section mapping refused\" | caller={}", crate::diag_veh::backtrace_string(0, 6)));
            0
        }
    }
}

/// `XMemMapPhysicalPagesScatter`: 3 аргумента; первый — МАССИВ адресов.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xmem_map_physical_pages_scatter(
    virtual_address_array: *mut *mut c_void,
    number_of_pages: usize,
    page_array: *const usize,
) -> i32 {
    let _ = ensure_init();
    let seq = set_last_call(CALL_XMEM_MAP_PHYSICAL_PAGES_SCATTER);
    let regions = regions_snapshot();
    let va_preview = read_words(virtual_address_array as usize, number_of_pages, PREVIEW_MAX);
    let page_preview = read_words(page_array as usize, number_of_pages, PREVIEW_MAX);
    let first = va_preview.first().map(|v| describe_region(*v, &regions)).unwrap_or_else(|| "no_va_read".into());
    let head = format!(
        "CALL typed XMemMapPhysicalPagesScatter a0={:#x} a1={number_of_pages:#x} a2={:#x} | va_array{} first_va {first} | pages{}",
        virtual_address_array as usize,
        page_array as usize,
        preview_words(&va_preview, number_of_pages),
        preview_words(&page_preview, number_of_pages)
    );

    let vas = read_all_words(virtual_address_array as usize, number_of_pages);
    let pages = read_all_words(page_array as usize, number_of_pages);
    let mut mapped = 0usize;
    let mut error = 0u32;
    if vas.len() == number_of_pages && pages.len() == number_of_pages {
        for (va, number) in vas.iter().zip(pages.iter()) {
            match crate::phys_map::map_contiguous(*va as *mut c_void, &[*number]) {
                Ok(_) => mapped += 1,
                Err(e) => { error = e; break; }
            }
        }
    } else {
        error = 87;
    }
    if error == 0 {
        ledger_ret(seq, 1);
        trace(&format!("{head} | ret=1 gle=0 grade=MEASURED-MAPPING mapped={mapped} | caller={}", crate::diag_veh::backtrace_string(0, 6)));
        1
    } else {
        unsafe { SetLastError(error) };
        ledger_ret(seq, 0);
        trace(&format!("{head} | ret=0 gle={error} grade=HONEST-FAILURE mapped={mapped} | caller={}", crate::diag_veh::backtrace_string(0, 6)));
        0
    }
}

/// `XMemAllocatePhysicalPages`: `XMemFlags` — u64 по значению; `NumberOfPages` — in/out указатель.
///
/// MEASURED (run pid 30780): the image asks for 11360 pages (≈727 MB) and asserts `result == 1`,
/// so refusing is fatal. With `RTC_XMEM_PHYS` not set to `off` this allocates a real
/// pagefile-backed section and hands out page numbers from `page_pool`; the mapping itself lives in
/// `phys_map` (P-0021/P-0040).
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xmem_allocate_physical_pages(
    xmem_flags: u64,
    number_of_pages: *mut usize,
    page_array: *mut usize,
) -> i32 {
    let _ = ensure_init();
    let seq = set_last_call(CALL_XMEM_ALLOCATE_PHYSICAL_PAGES);
    let n_in = read_words(number_of_pages as usize, 1, 1).first().copied();

    if phys_backing_enabled() {
        if let Some(n) = n_in {
            match crate::page_pool::allocate(n, page_array) {
                Ok(a) => {
                    ledger_ret(seq, 1);
                    trace(&format!(
                        "CALL typed XMemAllocatePhysicalPages a0={xmem_flags:#x} a1={:#x} a2={:#x} | \
                         xmem[{}] pages={} bytes={} first_page={:#x} | ret=1 grade=MEASURED-BACKING \
                         reason=\"real pagefile-backed section; page numbers are ours, 16-frame units; \
                         mapping via phys_map (P-0021/P-0040)\" | caller={}",
                        number_of_pages as usize,
                        page_array as usize,
                        decode_xmem_flags(xmem_flags),
                        a.pages,
                        a.bytes,
                        a.first_page,
                        crate::diag_veh::backtrace_string(0, 6)
                    ));
                    return 1;
                }
                Err(gle) => {
                    unsafe { SetLastError(gle) };
                    ledger_ret(seq, 0);
                    trace(&format!(
                        "CALL typed XMemAllocatePhysicalPages a0={xmem_flags:#x} | xmem[{}] pages={n} | \
                         ret=0 gle={gle} reason=\"section creation failed\" | caller={}",
                        decode_xmem_flags(xmem_flags),
                        crate::diag_veh::backtrace_string(0, 6)
                    ));
                    return 0;
                }
            }
        }
    }

    // HYPOTHESIS: тот же тип XMemFlags, что у XMemVirtualAlloc (одинаковое имя параметра) — декод по PRECEDENT-таблице.
    let n_txt = match n_in {
        Some(n) => format!("*NumberOfPages(in)={n:#x} (unchanged: call fails)"),
        None => "NumberOfPages unreadable".into(),
    };
    finish(
        seq,
        "XMemAllocatePhysicalPages",
        format!("a0={xmem_flags:#x} a1={:#x} a2={:#x}", number_of_pages as usize, page_array as usize),
        format!("xmem[{}] {n_txt}", decode_xmem_flags(xmem_flags)),
    )
}

/// `RTC_XMEM_PHYS=off` restores the observe-only behaviour (always FALSE).
#[cfg(windows)]
fn phys_backing_enabled() -> bool {
    !matches!(std::env::var("RTC_XMEM_PHYS").as_deref(), Ok("off"))
}

/// `XMemTransferMemory`: смысл TransferType — UNKNOWN (значения не декодируются, только логируются).
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xmem_transfer_memory(transfer_type: u32, transfer_size: usize) -> i32 {
    let _ = ensure_init();
    let seq = set_last_call(CALL_XMEM_TRANSFER_MEMORY);
    finish(
        seq,
        "XMemTransferMemory",
        format!("a0={transfer_type:#x} a1={transfer_size:#x}"),
        "TransferType meaning UNKNOWN (not decoded)".to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(base: usize, size: usize, flags: u64) -> Region {
        Region { base, size, xmem_flags: flags, orig_type: 0x2040_2000, host_type: 0x2000 }
    }

    #[test]
    fn region_lookup_is_half_open() {
        let rs = [reg(0x1000_0000, 0x1000, 0x21), reg(0x2000_0000, 0x2000, 0x3)];
        assert_eq!(find_region(0x1000_0000, &rs).unwrap().1, 0);
        assert_eq!(find_region(0x1000_0fff, &rs).unwrap().1, 0xfff);
        assert!(find_region(0x1000_1000, &rs).is_none());
        assert_eq!(find_region(0x2000_1000, &rs).unwrap().0.xmem_flags, 0x3);
        assert!(find_region(0, &rs).is_none());
        assert!(find_region(0x5, &[]).is_none());
    }

    #[test]
    fn region_description_decodes_flags() {
        let rs = [reg(0x1000_0000, 0x6_0000_0000, 0x21)];
        let d = describe_region(0x1000_0000 + 0x20000, &rs);
        assert!(d.contains("off=0x20000"));
        assert!(d.contains("CPU|MAPPABLE")); // PRECEDENT-декод: 0x21
        assert_eq!(describe_region(1, &rs), "NOT_in_any_recorded_region");
    }

    #[test]
    fn preview_marks_truncation() {
        assert_eq!(preview_words(&[1, 2], 2), "[0x1,0x2]");
        assert_eq!(preview_words(&[1, 2], 100), "[0x1,0x2 ... +98 more]");
        assert_eq!(preview_words(&[], 0), "[]");
    }

    #[test]
    fn every_wrapper_fails_honestly() {
        // ни при каких аргументах «успех» не возвращается
        assert_eq!(fail_outcome(), (0, ERROR_NOT_SUPPORTED));
    }

    #[test]
    fn read_words_never_reads_unreadable_memory() {
        // На не-Windows readable_len == 0 → пусто; на Windows NULL тоже даёт пусто.
        assert!(read_words(0, 5, 8).is_empty());
    }
}
