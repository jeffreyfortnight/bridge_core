//! typed_gfx_device.rs — typed wrapper для `D3D12XboxCreateDevice` (модуль-псевдоним `gfx_x`).   (RQ-0005)
//!
//! Сигнатура (MEASURED из локального SDK-заголовка, RQ-0005):
//!   HRESULT D3D12XboxCreateDevice(void* pAdapter, const CreateDeviceParameters* pParameters,
//!                                 GUID riid, void** ppDevice);
//!
//! ABI x64 Windows (PRECEDENT: публичная документация ABI): GUID — 16 байт, это не 1/2/4/8 → передаётся
//! ПО УКАЗАТЕЛЮ на копию. Поэтому в Rust `riid` объявлен как `*const Guid`, а не как значение:
//!   rcx=pAdapter, rdx=pParameters, r8=&riid, r9=ppDevice. Argument-agnostic stub видел в a2 указатель, а не GUID.
//!
//! ЧЕСТНОСТЬ (главное):
//!   * «Успешный» D3D12XboxCreateDevice на PC = настоящий объект с Xbox-ABI vtable (ID3D12Device + расширения).
//!     Такого объекта у нас нет. Будет ли «достаточно корректного HRESULT» — UNKNOWN. Успех НЕ имитируется.
//!   * Режимы (env `RTC_GFX_DEVICE`), по возрастанию вмешательства:
//!       fail          (по умолчанию) E_NOTIMPL, *ppDevice не трогаем. Поведение ИДЕНТИЧНО старому stub'у;
//!                     добавлены только декодирование аргументов, ledger и trace.
//!       fail_null     E_NOTIMPL + *ppDevice = NULL (COM-конвенция, PRECEDENT; не проверено на образе).
//!       tripwire      DIAG-ONLY. S_OK + указатель на ловушку; метод с индексом >= 3 → trace + завершение процесса
//!                     (код выхода 0x52540005). Отделяет «нужен реальный объект» от «хватает HRESULT».
//!       tripwire_log  DIAG-ONLY. То же, но после trace метод возвращает E_NOTIMPL и процесс живёт (только считает касания).
//!   * Ловушка — НЕ устройство: ничего не рисует, QueryInterface на любой IID честно возвращает E_NOINTERFACE.
//!
//! CreateDeviceParameters: layout в вашем заголовке (MEASURED локально), здесь он UNKNOWN → структура НЕ объявлена
//! целиком. Логируются первые 128 байт (guarded-чтением) и два первых u32 как `version`/`process_debug_flags`
//! (PRECEDENT: публичные образцы заполняют именно `Version`, затем `ProcessDebugFlags`; порядок на вашем образе
//! проверьте по заголовку — если не так, исправьте только метки в trace, байты в trace уже полные).
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.

#[cfg(windows)]
use core::ffi::c_void;
use core::mem::size_of;

use crate::typed_common::*;

// ---------------------------------------------------------------- GUID
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}
const _: () = assert!(size_of::<Guid>() == 16);

impl Guid {
    pub fn text(&self) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            self.d1, self.d2, self.d3, self.d4[0], self.d4[1], self.d4[2], self.d4[3], self.d4[4], self.d4[5], self.d4[6],
            self.d4[7]
        )
    }
}

// PRECEDENT: публичные PC-заголовки. Xbox-специфичные IID — UNKNOWN (в таблицу не вписываются).
pub const IID_IUNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };
pub const IID_ID3D12OBJECT: Guid =
    Guid { d1: 0xc4fe_c28f, d2: 0x7966, d3: 0x4e95, d4: [0x9f, 0x94, 0xf4, 0x31, 0xcb, 0x56, 0xc3, 0xb8] };
pub const IID_ID3D12DEVICECHILD: Guid =
    Guid { d1: 0x905d_b94b, d2: 0xa00c, d3: 0x4140, d4: [0x9d, 0xf5, 0x2b, 0x64, 0xca, 0x9e, 0xa3, 0x57] };
pub const IID_ID3D12DEVICE: Guid =
    Guid { d1: 0x1898_19f1, d2: 0x1db6, d3: 0x4b57, d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7] };
pub const IID_ID3D12DEVICE1: Guid =
    Guid { d1: 0x77ac_ce80, d2: 0x638e, d3: 0x4e65, d4: [0x88, 0x95, 0xc1, 0xf2, 0x33, 0x86, 0x86, 0x3e] };

pub fn known_iid_name(g: &Guid) -> &'static str {
    if *g == IID_IUNKNOWN {
        "IUnknown"
    } else if *g == IID_ID3D12OBJECT {
        "ID3D12Object"
    } else if *g == IID_ID3D12DEVICECHILD {
        "ID3D12DeviceChild"
    } else if *g == IID_ID3D12DEVICE {
        "ID3D12Device"
    } else if *g == IID_ID3D12DEVICE1 {
        "ID3D12Device1"
    } else {
        "unknown-iid(UNKNOWN: Xbox/newer interface?)"
    }
}

// ---------------------------------------------------------------- параметры (opaque + голова)
pub const PARAMS_DUMP_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamsHead {
    pub version: u32,
    pub process_debug_flags: u32,
}

/// PRECEDENT: первые два u32 = Version, ProcessDebugFlags. Остальное — UNKNOWN (см. заголовок образа).
pub fn decode_params_head(bytes: &[u8]) -> Option<ParamsHead> {
    if bytes.len() < 8 {
        return None;
    }
    Some(ParamsHead {
        version: u32::from_le_bytes(bytes[0..4].try_into().ok()?),
        process_debug_flags: u32::from_le_bytes(bytes[4..8].try_into().ok()?),
    })
}

// ---------------------------------------------------------------- чистое решение
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutWrite {
    Untouched,
    Null,
    Tripwire,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceOutcome {
    pub hr: i32,
    pub out: OutWrite,
    pub grade: &'static str,
    pub reason: &'static str,
}

pub fn decide(mode: DeviceMode, has_out: bool) -> DeviceOutcome {
    if !has_out {
        // На PC D3D12CreateDevice допускает ppDevice==NULL как проверку возможности; для X-варианта — UNKNOWN.
        return DeviceOutcome {
            hr: E_NOTIMPL,
            out: OutWrite::Untouched,
            grade: "UNKNOWN",
            reason: "ppDevice==NULL: semantics for the Xbox variant UNKNOWN; not fabricating success",
        };
    }
    match mode {
        DeviceMode::Fail => DeviceOutcome {
            hr: E_NOTIMPL,
            out: OutWrite::Untouched,
            grade: "UNKNOWN",
            reason: "no real Xbox-ABI device object exists; identical to the old stub (observe-only)",
        },
        DeviceMode::FailNull => DeviceOutcome {
            hr: E_NOTIMPL,
            out: OutWrite::Null,
            grade: "PRECEDENT",
            reason: "COM convention: out-parameter nulled on failure (not verified on this image)",
        },
        DeviceMode::Tripwire | DeviceMode::TripwireLog => DeviceOutcome {
            hr: S_OK,
            out: OutWrite::Tripwire,
            grade: "DIAG-ONLY",
            reason: "S_OK with a tripwire object that is NOT a device; any vtable call (slot>=3) is logged",
        },
        // Handled before this function is reached; the real HRESULT comes from D3D12CreateDevice.
        DeviceMode::Real => DeviceOutcome {
            hr: E_NOTIMPL,
            out: OutWrite::Untouched,
            grade: "UNKNOWN",
            reason: "real device path is handled by real::create; this arm is unreachable",
        },
    }
}

// ---------------------------------------------------------------- экспортируемый wrapper
/// Экспортируется под именем `D3D12XboxCreateDevice` через `typed=` в exports/gfx_x.txt (см. build.rs).
/// 4 параметра = 4 реальных аргумента; `riid` — УКАЗАТЕЛЬ (см. шапку).
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_d3d12_xbox_create_device(
    adapter: *mut c_void,
    params: *const c_void,
    riid: *const Guid,
    pp_device: *mut *mut c_void,
) -> i32 {
    let _pol = ensure_init();
    let rp = rq5_policy();
    let seq = set_last_call(CALL_GFX_CREATE_DEVICE);

    let riid_txt = if readable_len(riid as usize, size_of::<Guid>()) >= size_of::<Guid>() {
        let g: Guid = unsafe { core::ptr::read_unaligned(riid) };
        format!("{} [{}]", g.text(), known_iid_name(&g))
    } else {
        format!("unreadable({:#x})", riid as usize)
    };

    let pbytes = read_bytes_guarded(params as usize, PARAMS_DUMP_BYTES);
    let head = match decode_params_head(&pbytes) {
        Some(h) => format!("version={:#x} process_debug_flags={:#x}", h.version, h.process_debug_flags),
        None => "unreadable_or_short".to_string(),
    };

    let out_ok = !pp_device.is_null() && readable_len(pp_device as usize, size_of::<usize>()) >= size_of::<usize>();
    let out_before: usize = if out_ok { unsafe { core::ptr::read_unaligned(pp_device as *const usize) } } else { 0 };

    // Real device path: an actual ID3D12Device on the host GPU, behind a 160-slot wrapper.
    // RA-0007: the image calls struct-returning slots as `rcx = &ret, rdx = this`, the PC
    // runtime expects `rcx = this, rdx = &ret`; devwrap swaps them per slot.
    if rp.gfx_device == DeviceMode::Real {
        let hr = if out_ok {
            crate::devwrap::set_logger(crate::hwbp_trace::logger());
            crate::objwrap::set_logger(crate::hwbp_trace::logger());
            unsafe {
                crate::devwrap::d3d12_xbox_create_device(
                    adapter,
                    params,
                    riid as *const crate::devwrap::Guid,
                    pp_device,
                )
            }
        } else {
            E_INVALIDARG
        };
        let out_after: usize = if out_ok { unsafe { core::ptr::read_unaligned(pp_device as *const usize) } } else { 0 };
        ledger_ret(seq, hr as i64);
        trace(&format!(
            "CALL typed D3D12XboxCreateDevice a0={:#x} a1={:#x} a2={:#x} a3={:#x} | riid={riid_txt} | \
             params[{} bytes; {head}] | mode=Real grade=MEASURED out_before={out_before:#x} \
             out_after={out_after:#x} hr={hr:#010x} reason=\"real ID3D12Device from the host GPU; \
             Xbox-only methods past the base interface are UNKNOWN\" | caller={}",
            adapter as usize,
            params as usize,
            riid as usize,
            pp_device as usize,
            pbytes.len(),
            crate::diag_veh::backtrace_string(0, 6),
        ));
        return hr;
    }

    let o = decide(rp.gfx_device, out_ok);

    match o.out {
        OutWrite::Untouched => {}
        OutWrite::Null => unsafe { core::ptr::write(pp_device, core::ptr::null_mut()) },
        OutWrite::Tripwire => unsafe { core::ptr::write(pp_device, tripwire::object_ptr()) },
    }
    let out_after: usize = if out_ok { unsafe { core::ptr::read_unaligned(pp_device as *const usize) } } else { 0 };

    ledger_ret(seq, o.hr as u32 as i64);
    trace(&format!(
        "CALL typed D3D12XboxCreateDevice a0={:#x} a1={:#x} a2={:#x} a3={:#x} | riid={riid_txt} | \
         params[{} bytes read; {head}]={} | mode={:?} grade={} out={:?} out_before={out_before:#x} \
         out_after={out_after:#x} hr={:#010x} reason=\"{}\" | caller={}",
        adapter as usize,
        params as usize,
        riid as usize,
        pp_device as usize,
        pbytes.len(),
        hex(&pbytes),
        rp.gfx_device,
        o.grade,
        o.out,
        o.hr as u32,
        o.reason,
        crate::diag_veh::backtrace_string(0, 6),
    ));
    o.hr
}

// ---------------------------------------------------------------- tripwire (только Windows)
#[cfg(windows)]
mod tripwire {
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{known_iid_name, Guid};
    use crate::typed_common::*;

    /// Число слотов vtable ловушки. HYPOTHESIS: хватает для ID3D12Device..Device12 + Xbox-расширений; если образ
    /// выйдет за границу — это будет обычный AV внутри чужой памяти, в trace останется `VEH ... AV` (диагностируемо).
    pub const N_SLOTS: usize = 160;
    pub const EXIT_CODE: u32 = 0x5254_0005;

    static REFS: AtomicU32 = AtomicU32::new(1);
    static TOUCHES: AtomicU32 = AtomicU32::new(0);
    static QI_CALLS: AtomicU32 = AtomicU32::new(0);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn TerminateProcess(h: isize, code: u32) -> i32;
    }

    unsafe extern "system" fn tw_qi(_this: *mut c_void, riid: *const Guid, out: *mut *mut c_void) -> i32 {
        set_last_call(CALL_TRIPWIRE);
        let n = QI_CALLS.fetch_add(1, Ordering::SeqCst) + 1;
        let iid = if readable_len(riid as usize, 16) >= 16 {
            let g: Guid = unsafe { core::ptr::read_unaligned(riid) };
            format!("{} [{}]", g.text(), known_iid_name(&g))
        } else {
            format!("unreadable({:#x})", riid as usize)
        };
        if !out.is_null() && readable_len(out as usize, 8) >= 8 {
            unsafe { core::ptr::write(out, core::ptr::null_mut()) };
        }
        if n <= 64 {
            trace(&format!(
                "TRIPWIRE QueryInterface #{n} riid={iid} -> E_NOINTERFACE (honest: tripwire implements no interface) caller={}",
                crate::diag_veh::backtrace_string(0, 6)
            ));
        }
        E_NOINTERFACE
    }

    unsafe extern "system" fn tw_addref(_this: *mut c_void) -> u32 {
        REFS.fetch_add(1, Ordering::SeqCst) + 1
    }

    unsafe extern "system" fn tw_release(_this: *mut c_void) -> u32 {
        // Насыщающее: объект статический и никогда не освобождается.
        let mut cur = REFS.load(Ordering::SeqCst);
        loop {
            let new = cur.saturating_sub(1).max(1);
            match REFS.compare_exchange(cur, new, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return new,
                Err(v) => cur = v,
            }
        }
    }

    /// Любой метод vtable с индексом N >= 3 (индекс считается так же, как в заголовке: IUnknown = 0..2).
    unsafe extern "system" fn tw_slot<const N: usize>(_this: *mut c_void) -> usize {
        set_last_call(CALL_TRIPWIRE);
        let t = TOUCHES.fetch_add(1, Ordering::SeqCst) + 1;
        let stop = rq5_policy().gfx_device == DeviceMode::Tripwire;
        if stop || t <= 64 {
            trace(&format!(
                "TRIPWIRE slot={N} touched (touch #{t}; vtable index — сопоставьте с методом по локальному заголовку) \
                 action={} caller={}",
                if stop { "terminate" } else { "return E_NOTIMPL" },
                crate::diag_veh::backtrace_string(0, 8)
            ));
        }
        if stop {
            unsafe { TerminateProcess(GetCurrentProcess(), EXIT_CODE) };
            // TerminateProcess на себя не возвращается; на всякий случай не продолжаем исполнение.
            loop {
                core::hint::spin_loop();
            }
        }
        E_NOTIMPL as u32 as usize
    }

    #[repr(C)]
    struct FakeVtbl([*const c_void; N_SLOTS]);
    unsafe impl Sync for FakeVtbl {}

    #[repr(C)]
    struct FakeObj {
        vtbl: *const FakeVtbl,
        tag: u64,
    }
    unsafe impl Sync for FakeObj {}

    // Таблица сгенерирована скриптом: слоты 3..=159 = tw_slot::<N>.
    static FAKE_VTBL: FakeVtbl = FakeVtbl([
        tw_qi as *const c_void,
        tw_addref as *const c_void,
        tw_release as *const c_void,
        tw_slot::<3> as *const c_void,
        tw_slot::<4> as *const c_void,
        tw_slot::<5> as *const c_void,
        tw_slot::<6> as *const c_void,
        tw_slot::<7> as *const c_void,
        tw_slot::<8> as *const c_void,
        tw_slot::<9> as *const c_void,
        tw_slot::<10> as *const c_void,
        tw_slot::<11> as *const c_void,
        tw_slot::<12> as *const c_void,
        tw_slot::<13> as *const c_void,
        tw_slot::<14> as *const c_void,
        tw_slot::<15> as *const c_void,
        tw_slot::<16> as *const c_void,
        tw_slot::<17> as *const c_void,
        tw_slot::<18> as *const c_void,
        tw_slot::<19> as *const c_void,
        tw_slot::<20> as *const c_void,
        tw_slot::<21> as *const c_void,
        tw_slot::<22> as *const c_void,
        tw_slot::<23> as *const c_void,
        tw_slot::<24> as *const c_void,
        tw_slot::<25> as *const c_void,
        tw_slot::<26> as *const c_void,
        tw_slot::<27> as *const c_void,
        tw_slot::<28> as *const c_void,
        tw_slot::<29> as *const c_void,
        tw_slot::<30> as *const c_void,
        tw_slot::<31> as *const c_void,
        tw_slot::<32> as *const c_void,
        tw_slot::<33> as *const c_void,
        tw_slot::<34> as *const c_void,
        tw_slot::<35> as *const c_void,
        tw_slot::<36> as *const c_void,
        tw_slot::<37> as *const c_void,
        tw_slot::<38> as *const c_void,
        tw_slot::<39> as *const c_void,
        tw_slot::<40> as *const c_void,
        tw_slot::<41> as *const c_void,
        tw_slot::<42> as *const c_void,
        tw_slot::<43> as *const c_void,
        tw_slot::<44> as *const c_void,
        tw_slot::<45> as *const c_void,
        tw_slot::<46> as *const c_void,
        tw_slot::<47> as *const c_void,
        tw_slot::<48> as *const c_void,
        tw_slot::<49> as *const c_void,
        tw_slot::<50> as *const c_void,
        tw_slot::<51> as *const c_void,
        tw_slot::<52> as *const c_void,
        tw_slot::<53> as *const c_void,
        tw_slot::<54> as *const c_void,
        tw_slot::<55> as *const c_void,
        tw_slot::<56> as *const c_void,
        tw_slot::<57> as *const c_void,
        tw_slot::<58> as *const c_void,
        tw_slot::<59> as *const c_void,
        tw_slot::<60> as *const c_void,
        tw_slot::<61> as *const c_void,
        tw_slot::<62> as *const c_void,
        tw_slot::<63> as *const c_void,
        tw_slot::<64> as *const c_void,
        tw_slot::<65> as *const c_void,
        tw_slot::<66> as *const c_void,
        tw_slot::<67> as *const c_void,
        tw_slot::<68> as *const c_void,
        tw_slot::<69> as *const c_void,
        tw_slot::<70> as *const c_void,
        tw_slot::<71> as *const c_void,
        tw_slot::<72> as *const c_void,
        tw_slot::<73> as *const c_void,
        tw_slot::<74> as *const c_void,
        tw_slot::<75> as *const c_void,
        tw_slot::<76> as *const c_void,
        tw_slot::<77> as *const c_void,
        tw_slot::<78> as *const c_void,
        tw_slot::<79> as *const c_void,
        tw_slot::<80> as *const c_void,
        tw_slot::<81> as *const c_void,
        tw_slot::<82> as *const c_void,
        tw_slot::<83> as *const c_void,
        tw_slot::<84> as *const c_void,
        tw_slot::<85> as *const c_void,
        tw_slot::<86> as *const c_void,
        tw_slot::<87> as *const c_void,
        tw_slot::<88> as *const c_void,
        tw_slot::<89> as *const c_void,
        tw_slot::<90> as *const c_void,
        tw_slot::<91> as *const c_void,
        tw_slot::<92> as *const c_void,
        tw_slot::<93> as *const c_void,
        tw_slot::<94> as *const c_void,
        tw_slot::<95> as *const c_void,
        tw_slot::<96> as *const c_void,
        tw_slot::<97> as *const c_void,
        tw_slot::<98> as *const c_void,
        tw_slot::<99> as *const c_void,
        tw_slot::<100> as *const c_void,
        tw_slot::<101> as *const c_void,
        tw_slot::<102> as *const c_void,
        tw_slot::<103> as *const c_void,
        tw_slot::<104> as *const c_void,
        tw_slot::<105> as *const c_void,
        tw_slot::<106> as *const c_void,
        tw_slot::<107> as *const c_void,
        tw_slot::<108> as *const c_void,
        tw_slot::<109> as *const c_void,
        tw_slot::<110> as *const c_void,
        tw_slot::<111> as *const c_void,
        tw_slot::<112> as *const c_void,
        tw_slot::<113> as *const c_void,
        tw_slot::<114> as *const c_void,
        tw_slot::<115> as *const c_void,
        tw_slot::<116> as *const c_void,
        tw_slot::<117> as *const c_void,
        tw_slot::<118> as *const c_void,
        tw_slot::<119> as *const c_void,
        tw_slot::<120> as *const c_void,
        tw_slot::<121> as *const c_void,
        tw_slot::<122> as *const c_void,
        tw_slot::<123> as *const c_void,
        tw_slot::<124> as *const c_void,
        tw_slot::<125> as *const c_void,
        tw_slot::<126> as *const c_void,
        tw_slot::<127> as *const c_void,
        tw_slot::<128> as *const c_void,
        tw_slot::<129> as *const c_void,
        tw_slot::<130> as *const c_void,
        tw_slot::<131> as *const c_void,
        tw_slot::<132> as *const c_void,
        tw_slot::<133> as *const c_void,
        tw_slot::<134> as *const c_void,
        tw_slot::<135> as *const c_void,
        tw_slot::<136> as *const c_void,
        tw_slot::<137> as *const c_void,
        tw_slot::<138> as *const c_void,
        tw_slot::<139> as *const c_void,
        tw_slot::<140> as *const c_void,
        tw_slot::<141> as *const c_void,
        tw_slot::<142> as *const c_void,
        tw_slot::<143> as *const c_void,
        tw_slot::<144> as *const c_void,
        tw_slot::<145> as *const c_void,
        tw_slot::<146> as *const c_void,
        tw_slot::<147> as *const c_void,
        tw_slot::<148> as *const c_void,
        tw_slot::<149> as *const c_void,
        tw_slot::<150> as *const c_void,
        tw_slot::<151> as *const c_void,
        tw_slot::<152> as *const c_void,
        tw_slot::<153> as *const c_void,
        tw_slot::<154> as *const c_void,
        tw_slot::<155> as *const c_void,
        tw_slot::<156> as *const c_void,
        tw_slot::<157> as *const c_void,
        tw_slot::<158> as *const c_void,
        tw_slot::<159> as *const c_void,
    ]);

    static FAKE_OBJ: FakeObj = FakeObj { vtbl: &FAKE_VTBL, tag: 0x5254_5749_5245_0001 };

    pub fn object_ptr() -> *mut c_void {
        let _ = FAKE_OBJ.tag;
        &FAKE_OBJ as *const FakeObj as *mut c_void
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_text_matches_known_iids() {
        assert_eq!(IID_ID3D12DEVICE.text(), "189819f1-1db6-4b57-be54-1821339b85f7");
        assert_eq!(IID_IUNKNOWN.text(), "00000000-0000-0000-c000-000000000046");
        assert_eq!(known_iid_name(&IID_ID3D12DEVICE), "ID3D12Device");
        assert!(known_iid_name(&Guid { d1: 1, d2: 2, d3: 3, d4: [0; 8] }).starts_with("unknown-iid"));
    }

    #[test]
    fn params_head_is_prefix_only() {
        let mut b = vec![0u8; 16];
        b[0..4].copy_from_slice(&0x2au32.to_le_bytes());
        b[4..8].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(decode_params_head(&b), Some(ParamsHead { version: 0x2a, process_debug_flags: 7 }));
        assert_eq!(decode_params_head(&b[..7]), None);
        assert_eq!(decode_params_head(&[]), None);
    }

    #[test]
    fn default_mode_is_stub_identical() {
        let o = decide(DeviceMode::Fail, true);
        assert_eq!(o.hr, E_NOTIMPL);
        assert_eq!(o.out, OutWrite::Untouched);
        assert_eq!(o.grade, "UNKNOWN");
    }

    #[test]
    fn fail_null_still_fails() {
        let o = decide(DeviceMode::FailNull, true);
        assert!(o.hr < 0);
        assert_eq!(o.out, OutWrite::Null);
    }

    #[test]
    fn success_exists_only_as_loudly_labelled_diag() {
        for m in [DeviceMode::Tripwire, DeviceMode::TripwireLog] {
            let o = decide(m, true);
            assert_eq!(o.hr, S_OK);
            assert_eq!(o.out, OutWrite::Tripwire);
            assert_eq!(o.grade, "DIAG-ONLY");
        }
        // ни один режим не возвращает S_OK, если выходной указатель непригоден
        for m in [DeviceMode::Fail, DeviceMode::FailNull, DeviceMode::Tripwire, DeviceMode::TripwireLog] {
            let o = decide(m, false);
            assert_eq!(o.hr, E_NOTIMPL);
            assert_eq!(o.out, OutWrite::Untouched);
        }
    }
}
