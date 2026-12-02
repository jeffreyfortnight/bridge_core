//! Cross-module honest bridge for `alloc_range` policy.
//!
//! Each proxy DLL has its own static REGIONS table; a gfx_x DLL cannot observe allocations
//! recorded inside the xmem DLL. Returning None is honest and makes `decide()` fall back to its
//! documented behaviour instead of inventing a range.
#[cfg(rtc_module = "alloc_shim")]
pub fn regions_span() -> Option<(u64, u64)> {
    crate::typed_alloc_xmem::regions_span()
}

#[cfg(not(rtc_module = "alloc_shim"))]
pub fn regions_span() -> Option<(u64, u64)> {
    None
}
