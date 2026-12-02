//! typed_gfx.rs — typed wrapper для `D3D12ConfigureVirtualMemoryX` (модуль-псевдоним `gfx_x`).
//!
//! Сигнатура (MEASURED из SDK-заголовка, RQ-0004):
//!   HRESULT D3D12ConfigureVirtualMemoryX(D3D12XBOX_VIRTUAL_MEMORY_CONFIGURATION* p);
//!
//! Это ОДИН аргумент (rcx). В trace `a1=a2=a3=0` — мусор регистров, не аргументы.
//!
//! Что здесь про значения (главное):
//!   * Input-поля: читаем и логируем. Никаких проверок «допустимости» — их допустимые значения UNKNOWN
//!     для PC; только предупреждения при выходе за диапазон из PRECEDENT.
//!   * Output-поля (MinimumValidGraphicsAddress / MaximumValidGraphicsAddress): на PC/D3D12 НЕТ
//!     эквивалента — GPU VA на PC непрозрачны и выдаются ID3D12Resource::GetGPUVirtualAddress.
//!     Поэтому «правильных для PC» значений: UNKNOWN. Три режима (RTC_GFX_VM):
//!       fail        (по умолчанию) E_NOTIMPL, output НЕ трогаем. Не выдумываем успех.
//!       precedent   S_OK + Min=2 GiB, Max=159.375 GiB. PRECEDENT: сторонний слой, описывающий консольную
//!                   раскладку (одиночный источник, не проверено); Max там «оценка по умолчанию».
//!                   Это НЕ значения PC.
//!       alloc_range S_OK + [min base, max end] реально выданных XMemVirtualAlloc-регионов.
//!                   HYPOTHESIS: на консоли GPU-валидный диапазон — это окно, где лежат GPU-видимые XMem-регионы.
//!   * PRECEDENT (тот же сторонний источник): вызывающий проверяет SUCCEEDED(hr) и НЕ читает output обратно.
//!     Если верно — для образа важен только знак HRESULT, значения вторичны. Проверяется экспериментом E1c-B/E1c-C.
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.

use core::mem::{align_of, offset_of, size_of};

use crate::typed_common::*;

/// Раскладка 32 байта, align 8 (MEASURED из заголовка, RQ-0004).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VmConfig {
    pub flags: u32,                   // input
    pub page_table_4mb_pages: u32,    // input: PageTableMemory4MBPageCount
    pub fb_preserve_bytes: u32,       // input: FrameBufferPreserveMemorySizeBytes
    pub _pad: u32,                    // выравнивание; не трогаем
    pub min_valid_gpu_addr: u64,      // OUTPUT
    pub max_valid_gpu_addr: u64,      // OUTPUT
}

const _: () = {
    assert!(size_of::<VmConfig>() == 32);
    assert!(align_of::<VmConfig>() == 8);
    assert!(offset_of!(VmConfig, flags) == 0);
    assert!(offset_of!(VmConfig, page_table_4mb_pages) == 4);
    assert!(offset_of!(VmConfig, fb_preserve_bytes) == 8);
    assert!(offset_of!(VmConfig, min_valid_gpu_addr) == 16);
    assert!(offset_of!(VmConfig, max_valid_gpu_addr) == 24);
};

pub const GIB: u64 = 1 << 30;
/// PRECEDENT (сторонний слой): минимум 2 GiB.
pub const PRECEDENT_MIN: u64 = 2 * GIB;
/// PRECEDENT (сторонний слой): максимум 159.375 GiB «при размере по умолчанию» (= 159 GiB + 3·2^27).
pub const PRECEDENT_MAX: u64 = 159 * GIB + 3 * (1 << 27);
/// PRECEDENT: размер page-table клампится на 33 (единицы по 4 MiB); fb-preserve ≤ 64 MiB, 0xFFFFFFFF = legacy.
pub const PRECEDENT_PAGE_TABLE_MAX: u32 = 33;
pub const PRECEDENT_FB_PRESERVE_MAX: u32 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub hr: i32,
    /// Some → записать (min, max) в output-поля; None → output не трогать.
    pub outputs: Option<(u64, u64)>,
    pub grade: &'static str,
    pub reason: &'static str,
}

/// Чистая функция выбора результата. `span` — (min base, max end включительно) из реестра XMem-регионов.
pub fn decide(mode: GfxVm, span: Option<(u64, u64)>) -> Outcome {
    match mode {
        GfxVm::Fail => Outcome {
            hr: E_NOTIMPL,
            outputs: None,
            grade: "UNKNOWN",
            reason: "no PC-derived values exist; refusing to fabricate success; output untouched",
        },
        GfxVm::Precedent => Outcome {
            hr: S_OK,
            outputs: Some((PRECEDENT_MIN, PRECEDENT_MAX)),
            grade: "PRECEDENT",
            reason: "console-layout numbers from a third-party layer (single source, max is an estimate); NOT PC values",
        },
        GfxVm::AllocRange => match span {
            Some((lo, hi)) if lo <= hi => Outcome {
                hr: S_OK,
                outputs: Some((lo, hi)),
                grade: "HYPOTHESIS",
                reason: "range of XMemVirtualAlloc regions actually handed out (CPU VA, not a real GPU VA)",
            },
            _ => Outcome {
                hr: E_NOTIMPL,
                outputs: None,
                grade: "UNKNOWN",
                reason: "alloc_range requested but no XMem regions recorded yet; output untouched",
            },
        },
    }
}

pub fn input_warnings(c: &VmConfig) -> Vec<&'static str> {
    let mut w = Vec::new();
    if c.page_table_4mb_pages > PRECEDENT_PAGE_TABLE_MAX {
        w.push("page_table_4mb_pages > 33 (outside PRECEDENT clamp)");
    }
    if c.fb_preserve_bytes > PRECEDENT_FB_PRESERVE_MAX && c.fb_preserve_bytes != u32::MAX {
        w.push("fb_preserve_bytes > 64 MiB and != 0xFFFFFFFF (outside PRECEDENT clamp)");
    }
    if c._pad != 0 {
        w.push("_pad != 0 (caller garbage; left untouched)");
    }
    w
}

/// Экспортируется под именем `D3D12ConfigureVirtualMemoryX` через `typed=` в exports/gfx_x.txt (см. build.rs).
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_d3d12_configure_virtual_memory_x(p: *mut VmConfig) -> i32 {
    let pol = ensure_init();
    set_last_call(CALL_GFX_CONFIGURE_VM);

    if p.is_null() {
        trace("CALL typed D3D12ConfigureVirtualMemoryX a0=0x0 | E_POINTER (null config)");
        return E_POINTER;
    }
    if (p as usize) % align_of::<VmConfig>() != 0 {
        trace(&format!(
            "CALL typed D3D12ConfigureVirtualMemoryX a0={:#x} | E_INVALIDARG (not 8-aligned)",
            p as usize
        ));
        return E_INVALIDARG;
    }

    // Считываем вход целиком до записи (по ТЗ — 32 байта, MEASURED из заголовка).
    let cfg: VmConfig = unsafe { core::ptr::read(p) };
    let pre: [u8; 32] = unsafe { core::ptr::read_unaligned(p as *const [u8; 32]) };
    let warns = input_warnings(&cfg);

    let out = decide(pol.gfx_vm, crate::region_bridge::regions_span());

    if let Some((lo, hi)) = out.outputs {
        // Пишем ТОЛЬКО output-поля. Input и _pad не трогаем.
        unsafe {
            core::ptr::write(core::ptr::addr_of_mut!((*p).min_valid_gpu_addr), lo);
            core::ptr::write(core::ptr::addr_of_mut!((*p).max_valid_gpu_addr), hi);
        }
    }
    let post: [u8; 32] = unsafe { core::ptr::read_unaligned(p as *const [u8; 32]) };

    trace(&format!(
        "CALL typed D3D12ConfigureVirtualMemoryX a0={:#x} | in: flags={:#x} pt4mb={} fb_preserve={:#x} pad={:#x} \
         | out_pre: min={:#x} max={:#x} | policy={:?} grade={} hr={:#010x} reason=\"{}\" warn=[{}] \
         | out_post: min={:#x} max={:#x} | pre={} post={}",
        p as usize,
        cfg.flags,
        cfg.page_table_4mb_pages,
        cfg.fb_preserve_bytes,
        cfg._pad,
        cfg.min_valid_gpu_addr,
        cfg.max_valid_gpu_addr,
        pol.gfx_vm,
        out.grade,
        out.hr as u32,
        out.reason,
        warns.join("; "),
        u64::from_le_bytes(post[16..24].try_into().unwrap()),
        u64::from_le_bytes(post[24..32].try_into().unwrap()),
        hex(&pre),
        hex(&post),
    ));
    out.hr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_header() {
        assert_eq!(size_of::<VmConfig>(), 32);
        assert_eq!(align_of::<VmConfig>(), 8);
    }

    #[test]
    fn precedent_max_is_159_375_gib() {
        assert_eq!(PRECEDENT_MAX, 171_127_603_200);
        assert_eq!(PRECEDENT_MAX as f64 / GIB as f64, 159.375);
    }

    #[test]
    fn fail_mode_does_not_fabricate() {
        let o = decide(GfxVm::Fail, Some((1, 2)));
        assert_eq!(o.hr, E_NOTIMPL);
        assert!(o.outputs.is_none());
        assert_eq!(o.grade, "UNKNOWN");
    }

    #[test]
    fn precedent_mode_is_labelled() {
        let o = decide(GfxVm::Precedent, None);
        assert_eq!(o.hr, S_OK);
        assert_eq!(o.outputs, Some((PRECEDENT_MIN, PRECEDENT_MAX)));
        assert_eq!(o.grade, "PRECEDENT");
    }

    #[test]
    fn alloc_range_requires_data() {
        assert_eq!(decide(GfxVm::AllocRange, None).hr, E_NOTIMPL);
        let o = decide(GfxVm::AllocRange, Some((0x2381_1360_000, 0x2381_1360_000 + 0x6_0000_0000 - 1)));
        assert_eq!(o.hr, S_OK);
        assert_eq!(o.grade, "HYPOTHESIS");
        assert!(decide(GfxVm::AllocRange, Some((5, 1))).outputs.is_none());
    }

    #[test]
    fn warnings() {
        let c = VmConfig { flags: 0, page_table_4mb_pages: 34, fb_preserve_bytes: 0x1000_0000, _pad: 0, min_valid_gpu_addr: 0, max_valid_gpu_addr: 0 };
        assert_eq!(input_warnings(&c).len(), 2);
        let c = VmConfig { fb_preserve_bytes: u32::MAX, page_table_4mb_pages: 33, ..c };
        assert!(input_warnings(&c).is_empty());
    }
}
