//! alloc_info.rs — the console answer to `GetResourceAllocationInfo` (device slot 0xc8).
//!
//! Why not forward it: the console method returns `D3D12_RESOURCE_ALLOCATION_INFO` by value
//! through a hidden first argument and takes `(out, device, visibleMask, count, descs)`
//! (MEASURED argument order, 2026-12-03; confirmed by the GDKX header
//! `D3D12_RESOURCE_ALLOCATION_INFO GetResourceAllocationInfo(ID3D12Device*, UINT VisibleMask,
//! UINT NumResourceDescs, const D3D12_RESOURCE_DESC*)`). Forwarding the same descs to the PC
//! runtime faulted inside `D3D12Core` (`+0x87fa2`, `+0x87fde`). The console rules are simple and
//! documented, so they are computed here instead — PRECEDENT, taken as an idea from the reference
//! project's own placement code, rewritten:
//!
//!   * a buffer takes `Width` bytes;
//!   * a texture takes whole mip levels over its array slices and sample count;
//!   * the size is rounded up to 64 KiB, the alignment is `max(desc.Alignment, 64 KiB)`,
//!     or 4 MiB for a multisampled texture;
//!   * an input we cannot classify answers `{ size: u64::MAX, alignment: 0 }` — the documented
//!     failure value, never a plausible-looking number.
//!
//! The image checks the high dword of `size` and breaks on zero, i.e. it looks for that sentinel
//! (MEASURED at `IMG+0x344196`: `cmp dword [rsi+4],0; je; int3`).

#![allow(dead_code)]

const KIB_64: u64 = 64 << 10;
const MIB_4: u64 = 4 << 20;
const FAIL: u64 = u64::MAX;

const DIMENSION_BUFFER: u32 = 1;

/// `D3D12_RESOURCE_DESC`, 56 bytes on both sides (console and PC agree field by field).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ResourceDesc {
    pub dimension: u32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth_or_array_size: u16,
    pub mip_levels: u16,
    pub format: u32,
    pub sample_count: u32,
    pub sample_quality: u32,
    pub layout: u32,
    pub flags: u32,
}

const _: () = assert!(core::mem::size_of::<ResourceDesc>() == 56);

impl ResourceDesc {
    /// Reads one description from the image's array. `None` when the pointer is not readable.
    pub unsafe fn read(at: *const u8) -> Option<Self> {
        if at.is_null() || !crate::devwrap::readable(at as usize, 56) {
            return None;
        }
        let mut bytes = [0u8; 56];
        unsafe { core::ptr::copy_nonoverlapping(at, bytes.as_mut_ptr(), 56) };
        Some(Self::from_bytes(&bytes))
    }

    pub fn from_bytes(bytes: &[u8; 56]) -> Self {
        let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        let u64_at = |o: usize| u64::from_le_bytes(bytes[o..o + 8].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(bytes[o..o + 2].try_into().unwrap());
        Self {
            dimension: u32_at(0),
            alignment: u64_at(8),
            width: u64_at(16),
            height: u32_at(24),
            depth_or_array_size: u16_at(28),
            mip_levels: u16_at(30),
            format: u32_at(32),
            sample_count: u32_at(36),
            sample_quality: u32_at(40),
            layout: u32_at(44),
            flags: u32_at(48),
        }
    }

    fn mips(&self) -> u32 {
        // 0 means "the full chain" in D3D12; cap it the way the runtime does.
        if self.mip_levels == 0 { 32 } else { u32::from(self.mip_levels) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AllocInfo {
    pub size: u64,
    pub alignment: u64,
}

pub const FAILED: AllocInfo = AllocInfo { size: FAIL, alignment: 0 };

/// Bytes per block and block size for a DXGI format. `None` for a format this table does not know:
/// the caller must answer the documented failure value rather than guess.
pub fn texel_block(format: u32) -> Option<(u64, u64, u64)> {
    // (bytes per block, block width, block height)
    let block = match format {
        // 32-bit packed
        1 | 2 | 3 | 16 | 17 | 18 => (16, 1, 1),          // R32G32B32A32_*
        4 | 5 | 6 => (12, 1, 1),                          // R32G32B32_*
        7 | 8 | 9 => (8, 1, 1),                           // R16G16B16A16_UINT/SINT/UNORM
        10 | 11 | 12 | 13 | 14 | 15 => (8, 1, 1),         // R16G16B16A16_*
        19 | 20 | 21 | 22 => (8, 1, 1),                   // R32G32_*
        23 | 24 | 25 => (4, 1, 1),                        // R10G10B10A2_*
        26 => (4, 1, 1),                                  // R11G11B10_FLOAT
        27 | 28 | 29 => (4, 1, 1),                        // R8G8B8A8_*
        30 | 31 | 32 => (4, 1, 1),                        // R8G8B8A8 typeless family
        33 | 34 | 35 => (8, 1, 1),                        // R32G32_ (UNORM/SINT/UINT)
        36 | 37 | 38 | 39 => (4, 1, 1),                   // R16G16_*
        40 | 41 | 42 => (4, 1, 1),                        // D32_FLOAT, R32_*
        43 | 44 => (4, 1, 1),                             // R10G10B10_XR_BIAS_A2, R8G8_B8G8
        45 | 46 | 47 => (4, 1, 1),                        // D24S8, R8G8_*
        48 | 49 | 50 => (2, 1, 1),                        // R8G8_*
        51 | 52 | 53 | 54 | 55 => (4, 1, 1),              // R16G16_* / R16_FLOAT
        56 | 57 | 58 | 59 | 60 => (2, 1, 1),              // R16_*
        61 | 62 | 63 => (1, 1, 1),                        // R8_*
        64 | 65 => (8, 1, 1),                             // R9G9B9E5, R8G8_B8G8
        66 | 67 => (4, 1, 1),                             // BC1-style 4-byte
        68 | 69 => (4, 2, 1),                             // shared exponent pair
        70 | 71 | 72 => (8, 4, 4),                        // BC1
        73 | 74 | 75 => (16, 4, 4),                       // BC2
        76 | 77 | 78 => (16, 4, 4),                       // BC3
        79 | 80 | 81 => (8, 4, 4),                        // BC4
        82 | 83 | 84 => (16, 4, 4),                       // BC5
        94 | 95 | 96 => (16, 4, 4),                       // BC6H
        97 | 98 | 99 => (16, 4, 4),                       // BC7
        _ => return None,
    };
    Some(block)
}

fn round_up(value: u64, to: u64) -> Option<u64> {
    value.checked_add(to - 1).map(|v| v / to * to)
}

/// The console's answer for one description. Pure: no pointers, no FFI.
pub fn for_desc(desc: &ResourceDesc) -> Option<AllocInfo> {
    let bytes = if desc.dimension == DIMENSION_BUFFER {
        desc.width
    } else {
        let (element, block_w, block_h) = texel_block(desc.format)?;
        let (depth, slices) = if desc.dimension == 4 {
            (u64::from(desc.depth_or_array_size), 1u64) // TEXTURE3D
        } else {
            (1u64, u64::from(desc.depth_or_array_size.max(1)))
        };
        let height = u64::from(desc.height.max(1));
        let mut chain = 0u64;
        for mip in 0..desc.mips().min(32) {
            let w = (desc.width >> mip).max(1).div_ceil(block_w);
            let h = (height >> mip).max(1).div_ceil(block_h);
            let d = (depth >> mip).max(1);
            chain = chain.checked_add(w.checked_mul(h)?.checked_mul(d)?.checked_mul(element)?)?;
        }
        chain
            .checked_mul(slices)?
            .checked_mul(u64::from(desc.sample_count.max(1)))?
    };
    if bytes == 0 {
        return None;
    }
    let minimum = if desc.sample_count > 1 { MIB_4 } else { KIB_64 };
    let alignment = desc.alignment.max(minimum);
    if !alignment.is_power_of_two() {
        return None;
    }
    Some(AllocInfo { size: round_up(bytes, KIB_64)?, alignment })
}

/// The console's answer for an array of descriptions: one allocation holding all of them,
/// each starting at a multiple of its own alignment.
pub fn for_descs(descs: &[ResourceDesc]) -> AllocInfo {
    let mut total = 0u64;
    let mut alignment = 1u64;
    for desc in descs {
        let Some(one) = for_desc(desc) else { return FAILED };
        let offset = match round_up(total, one.alignment) {
            Some(v) => v,
            None => return FAILED,
        };
        total = match offset.checked_add(one.size) {
            Some(v) => v,
            None => return FAILED,
        };
        alignment = alignment.max(one.alignment);
    }
    if total == 0 { FAILED } else { AllocInfo { size: total, alignment } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(dimension: u32, width: u64, height: u32, format: u32, mips: u16, samples: u32) -> ResourceDesc {
        ResourceDesc {
            dimension,
            alignment: 0,
            width,
            height,
            depth_or_array_size: 1,
            mip_levels: mips,
            format,
            sample_count: samples,
            sample_quality: 0,
            layout: 0,
            flags: 0,
        }
    }

    #[test]
    fn layout_matches_the_header() {
        assert_eq!(core::mem::size_of::<ResourceDesc>(), 56);
        assert_eq!(core::mem::offset_of!(ResourceDesc, alignment), 8);
        assert_eq!(core::mem::offset_of!(ResourceDesc, width), 16);
        assert_eq!(core::mem::offset_of!(ResourceDesc, flags), 48);
    }

    #[test]
    fn a_buffer_rounds_up_to_64_kib() {
        // 174 MiB is not a whole number of 64 KiB blocks: the console rounds the allocation up.
        let one = for_desc(&desc(1, 174_483_456, 1, 0, 0, 1)).unwrap();
        assert_eq!(one.size, 174_522_368);
        assert_eq!(one.size % KIB_64, 0);
        assert_eq!(one.alignment, KIB_64);
    }

    #[test]
    fn a_small_buffer_still_gets_a_full_block() {
        let one = for_desc(&desc(1, 256, 1, 0, 0, 1)).unwrap();
        assert_eq!(one.size, KIB_64);
        assert_eq!(one.alignment, KIB_64);
    }

    #[test]
    fn a_2160p_rgba_texture_counts_its_pixels() {
        let one = for_desc(&desc(3, 3840, 2160, 28, 1, 1)).unwrap();
        let pixels = 3840 * 2160 * 4;
        assert!(one.size >= pixels && one.size - pixels < KIB_64);
        assert_eq!(one.size % KIB_64, 0);
        assert_eq!(one.alignment, KIB_64);
    }

    #[test]
    fn a_mip_chain_adds_its_levels() {
        let one = for_desc(&desc(3, 1024, 1024, 28, 11, 1)).unwrap();
        // 4/3 of the base level, rounded to 64 KiB
        let base = 1024 * 1024 * 4;
        assert!(one.size >= base + base / 3);
        assert!(one.size < base + base / 3 + KIB_64 + 1);
    }

    #[test]
    fn a_multisampled_texture_aligns_to_4_mib() {
        let one = for_desc(&desc(3, 1920, 1080, 28, 1, 4)).unwrap();
        assert_eq!(one.alignment, MIB_4);
        assert!(one.size >= 1920 * 1080 * 4 * 4);
    }

    #[test]
    fn an_unknown_format_is_a_documented_failure_not_a_guess() {
        assert!(for_desc(&desc(3, 64, 64, 9999, 1, 1)).is_none());
        assert_eq!(for_descs(&[desc(3, 64, 64, 9999, 1, 1)]), FAILED);
        assert_eq!(FAILED.size, u64::MAX);
    }

    #[test]
    fn an_empty_description_fails() {
        assert!(for_desc(&desc(1, 0, 1, 0, 0, 1)).is_none());
    }

    #[test]
    fn several_descriptions_stack_at_the_larger_alignment() {
        let a = desc(3, 3840, 2160, 28, 1, 1); // 64 KiB aligned
        let b = desc(3, 1920, 1080, 28, 1, 4); // 4 MiB aligned
        let total = for_descs(&[a, b]);
        let first = for_desc(&a).unwrap().size;
        assert_eq!(total.alignment, MIB_4);
        assert!(total.size >= round_up(first, MIB_4).unwrap() + for_desc(&b).unwrap().size);
    }

    #[test]
    fn the_failure_sentinel_has_a_nonzero_high_word() {
        // The image breaks when the high dword is zero (IMG+0x344196), so the sentinel passes it.
        assert_ne!((FAILED.size >> 32) as u32, 0);
    }
}
