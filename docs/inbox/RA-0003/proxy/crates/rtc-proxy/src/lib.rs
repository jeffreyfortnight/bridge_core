//! rtc-proxy: one source tree, one cdylib per missing module (selected by RTC_PROXY_MODULE).
//!
//! Loader-lock safety: there is NO DllMain and no code runs at DLL_PROCESS_ATTACH except the static-CRT
//! init. Everything (policy parsing, forwarder resolution, layer discovery) is lazy, on first call.
#![allow(non_snake_case, non_camel_case_types, dead_code)]

#[path = "../../../shared/proxy_abi.rs"]
pub mod abi;
pub mod runtime;

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated.rs"));
}

#[cfg(rtc_module = "alloc_shim")]
mod typed_alloc;

/// NUL-terminated alias, read by rtc_layer.dll.
const MODULE_C: &str = concat!(env!("RTC_PROXY_MODULE"), "\0");

static INFO: abi::Info = abi::Info {
    abi: abi::ABI_VERSION,
    n: generated::SLOTS.len() as u32,
    module: MODULE_C.as_ptr(),
    slots: generated::SLOTS.as_ptr(),
};

/// The only function the layer needs: pointer to this proxy's static slot table.
#[no_mangle]
pub extern "C" fn rtc_proxy_info() -> *const abi::Info {
    &INFO
}
