//! alloc_info.rs — the console answer to `GetResourceAllocationInfo` (device slot 0xc8) and
//! `GetResourceAllocationInfo2` (device slot 0x360).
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
//!   * the size is rounded up to the resource's alignment — 64 KiB, or 4 MiB for a multisampled
//!     texture (MEASURED on the PC runtime: a 1x1 4x MSAA texture is a whole 4 MiB);
//!   * an input we cannot classify answers `{ size: u64::MAX, alignment: 0 }` — the documented
//!     failure value, never a plausible-looking number.
//!
//! The image checks the high dword of `size` and breaks on zero, i.e. it looks for that sentinel
//! (MEASURED at `IMG+0x344196`: `cmp dword [rsi+4],0; je; int3`).

#![allow(dead_code)]

const KIB_64: u64 = 64 << 10;
const MIB_4: u64 = 4 << 20;
const FAIL: u64 = u64::MAX;

/// The largest description array either slot answers. The image asks with one; a larger array is
/// refused honestly instead of being truncated.
pub const MAX_DESCS: usize = 8;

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

/// `D3D12_RESOURCE_DESC1`, 64 bytes. GDKX `d3d12_xs.h` (10.0.26100.9661) declares exactly the PC
/// fields, including the `D3D12_MIP_REGION SamplerFeedbackMipRegion` tail: 52 + 12 = 64
/// (MEASURED-reading, `docs/evidence/P-0041/`). The first 56 bytes are the base description, so
/// every rule in `for_desc` applies unchanged; the tail is carried but not interpreted.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ResourceDesc1 {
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
    pub sampler_feedback_mip_region: [u32; 3],
}

const _: () = assert!(core::mem::size_of::<ResourceDesc1>() == 64);

impl ResourceDesc1 {
    pub unsafe fn read(at: *const u8) -> Option<Self> {
        if at.is_null() || !crate::devwrap::readable(at as usize, 64) {
            return None;
        }
        let mut bytes = [0u8; 64];
        unsafe { core::ptr::copy_nonoverlapping(at, bytes.as_mut_ptr(), 64) };
        Some(Self::from_bytes(&bytes))
    }

    pub fn from_bytes(bytes: &[u8; 64]) -> Self {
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
            sampler_feedback_mip_region: [u32_at(52), u32_at(56), u32_at(60)],
        }
    }

    pub fn base(&self) -> ResourceDesc {
        ResourceDesc {
            dimension: self.dimension,
            alignment: self.alignment,
            width: self.width,
            height: self.height,
            depth_or_array_size: self.depth_or_array_size,
            mip_levels: self.mip_levels,
            format: self.format,
            sample_count: self.sample_count,
            sample_quality: self.sample_quality,
            layout: self.layout,
            flags: self.flags,
        }
    }
}

/// One resource's place in the combined allocation (`D3D12_RESOURCE_ALLOCATION_INFO1`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Placement {
    pub offset: u64,
    pub alignment: u64,
    pub size: u64,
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
    // (bytes per block, block width in pixels, block height in pixels), read from the
    // `DXGI_FORMAT` enum in dxgiformat.h (Windows SDK 10.0.22621). A wrong entry here either
    // under-allocates (the image places a bigger resource than it reserved) or wastes commit.
    // Formats that are not one block (R1 is one bit per pixel, the video formats are planar or
    // subsampled) answer None: the caller must return the documented failure value, not a guess.
    let block = match format {
        1..=4 => (16, 1, 1),     // R32G32B32A32_*
        5..=8 => (12, 1, 1),     // R32G32B32_*
        9..=14 => (8, 1, 1),     // R16G16B16A16_*
        15..=22 => (8, 1, 1),    // R32G32_*, R32G8X24_*, D32_FLOAT_S8X24
        23..=26 => (4, 1, 1),    // R10G10B10A2_*, R11G11B10_FLOAT
        27..=32 => (4, 1, 1),    // R8G8B8A8_*
        33..=38 => (4, 1, 1),    // R16G16_*
        39..=43 => (4, 1, 1),    // R32_*, D32_FLOAT
        44..=47 => (4, 1, 1),    // R24G8_*, D24_UNORM_S8_UINT
        48..=52 => (2, 1, 1),    // R8G8_*
        53..=59 => (2, 1, 1),    // R16_*, D16_UNORM
        60..=65 => (1, 1, 1),    // R8_*, A8_UNORM
        67 => (4, 1, 1),         // R9G9B9E5_SHAREDEXP
        68 | 69 => (4, 2, 1),    // R8G8_B8G8 / G8R8_G8B8: 4 bytes per 2 pixels
        70..=72 => (8, 4, 4),    // BC1_*
        73..=75 => (16, 4, 4),   // BC2_*
        76..=78 => (16, 4, 4),   // BC3_*
        79..=81 => (8, 4, 4),    // BC4_*
        82..=84 => (16, 4, 4),   // BC5_*
        85 | 86 => (2, 1, 1),    // B5G6R5_UNORM, B5G5R5A1_UNORM
        87..=93 => (4, 1, 1),    // B8G8R8A8 / B8G8R8X8 family, XR_BIAS_A2
        94..=96 => (16, 4, 4),   // BC6H_*
        97..=99 => (16, 4, 4),   // BC7_*
        115 => (2, 1, 1),        // B4G4R4A4_UNORM
        // 0 UNKNOWN, 66 R1_UNORM, 100..=114 and 130..=132 video formats: not one block.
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
        let (mut w, mut h) = (desc.width.max(1), height);
        let mut d = depth;
        for _ in 0..desc.mips().min(32) {
            let bw = w.div_ceil(block_w);
            let bh = h.div_ceil(block_h);
            chain = chain.checked_add(bw.checked_mul(bh)?.checked_mul(d)?.checked_mul(element)?)?;
            // The chain ends at 1x1x1; further shifts would add phantom levels (a 1x1 BC block
            // is still 8..16 bytes each) and only inflate the answer.
            if w == 1 && h == 1 && d == 1 {
                break;
            }
            w = (w >> 1).max(1);
            h = (h >> 1).max(1);
            d = (d >> 1).max(1);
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
    // The allocation is rounded to the resource's own alignment, not merely to 64 KiB: the PC
    // runtime answers a 1x1 4x MSAA texture with 4 MiB (MEASURED 2026-12-05, `alloc2probe`),
    // and a placed resource cannot live in a smaller heap.
    Some(AllocInfo { size: round_up(bytes, alignment)?, alignment })
}

/// The console's answer for an array of descriptions: one allocation holding all of them,
/// each starting at a multiple of its own alignment. `out[i]` receives resource `i`'s place;
/// `None` (and a caller-visible failure) when a description cannot be classified or the array
/// does not fit the caller's slice.
pub fn place_descs(descs: &[ResourceDesc], out: &mut [Placement]) -> Option<AllocInfo> {
    if out.len() < descs.len() {
        return None;
    }
    let mut total = 0u64;
    let mut alignment = 1u64;
    for (i, desc) in descs.iter().enumerate() {
        let one = for_desc(desc)?;
        let offset = round_up(total, one.alignment)?;
        out[i] = Placement { offset, alignment: one.alignment, size: one.size };
        total = offset.checked_add(one.size)?;
        alignment = alignment.max(one.alignment);
    }
    let size = round_up(total, KIB_64)?;
    if size == 0 { None } else { Some(AllocInfo { size, alignment }) }
}

/// The same answer without the per-resource offsets (slot `0xc8` does not ask for them).
pub fn for_descs(descs: &[ResourceDesc]) -> AllocInfo {
    let mut places = [Placement::default(); MAX_DESCS];
    if descs.len() > MAX_DESCS {
        return FAILED;
    }
    match place_descs(descs, &mut places[..descs.len()]) {
        Some(answer) => answer,
        None => FAILED,
    }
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
    fn a_tiny_multisampled_texture_takes_a_whole_4_mib() {
        // MEASURED 2026-12-05 (`alloc2probe`, real PC device): 1x1 R8G8B8A8 4x MSAA answers
        // { size: 0x400000, alignment: 0x400000 }, not 64 KiB.
        let one = for_desc(&desc(3, 1, 1, 28, 1, 4)).unwrap();
        assert_eq!(one, AllocInfo { size: MIB_4, alignment: MIB_4 });
    }

    #[test]
    fn texture_formats_match_the_header() {
        // dxgiformat.h 10.0.22621: four 32-bit channels are 16 bytes, three are 12, two are 8,
        // one 32-bit is 4, R16 is 2, R8 is 1. These are the entries the old table shifted.
        assert_eq!(texel_block(4), Some((16, 1, 1))); // R32G32B32A32_SINT
        assert_eq!(texel_block(7), Some((12, 1, 1))); // R32G32B32_UINT
        assert_eq!(texel_block(16), Some((8, 1, 1))); // R32G32_FLOAT
        assert_eq!(texel_block(34), Some((4, 1, 1))); // R16G16_FLOAT
        assert_eq!(texel_block(54), Some((2, 1, 1))); // R16_FLOAT
        assert_eq!(texel_block(60), Some((1, 1, 1))); // R8_TYPELESS
        assert_eq!(texel_block(87), Some((4, 1, 1))); // B8G8R8A8_UNORM
        assert_eq!(texel_block(115), Some((2, 1, 1))); // B4G4R4A4_UNORM
        // Not one block: R1 is one bit per pixel, video formats are planar/subsampled.
        assert_eq!(texel_block(66), None);
        assert_eq!(texel_block(103), None); // NV12
    }

    #[test]
    fn block_compressed_formats_match_the_header() {
        assert_eq!(texel_block(71), Some((8, 4, 4))); // BC1_UNORM
        assert_eq!(texel_block(74), Some((16, 4, 4))); // BC2_UNORM
        assert_eq!(texel_block(77), Some((16, 4, 4))); // BC3_UNORM
        assert_eq!(texel_block(80), Some((8, 4, 4))); // BC4_UNORM
        assert_eq!(texel_block(83), Some((16, 4, 4))); // BC5_UNORM
        assert_eq!(texel_block(95), Some((16, 4, 4))); // BC6H_UF16
        assert_eq!(texel_block(98), Some((16, 4, 4))); // BC7_UNORM
    }

    #[test]
    fn a_bc_texture_counts_bytes_per_block() {
        // 1024x1024 BC1 = 256x256 blocks x 8 = 512 KiB, already 64 KiB aligned.
        assert_eq!(for_desc(&desc(3, 1024, 1024, 71, 1, 1)).unwrap().size, 512 * 1024);
        // BC7 is 16 bytes per block: twice that.
        assert_eq!(for_desc(&desc(3, 1024, 1024, 98, 1, 1)).unwrap().size, 1024 * 1024);
    }

    #[test]
    fn a_1024_texture_uses_its_texel_size() {
        assert_eq!(for_desc(&desc(3, 1024, 1024, 34, 1, 1)).unwrap().size, 4 * 1024 * 1024);
        assert_eq!(for_desc(&desc(3, 1024, 1024, 61, 1, 1)).unwrap().size, 1024 * 1024);
    }

    #[test]
    fn a_full_mip_chain_stops_at_one_pixel() {
        // 8x8 BC1 with mip_levels=0: 4x4 + 2x2 + 1x1 blocks = 4+1+1 blocks * 8 bytes = 48,
        // rounded to one 64 KiB block. Phantom levels would not change this answer, but the
        // chain itself must end at 1x1x1.
        let one = for_desc(&desc(3, 8, 8, 71, 0, 1)).unwrap();
        assert_eq!(one.size, KIB_64);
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

    #[test]
    fn desc1_layout_matches_the_gdkx_header() {
        // GDKX d3d12_xs.h: Dimension, Alignment, Width, Height, DepthOrArraySize, MipLevels,
        // Format, SampleDesc, Layout, Flags, D3D12_MIP_REGION — 52 + 12 = 64.
        assert_eq!(core::mem::size_of::<ResourceDesc1>(), 64);
        assert_eq!(core::mem::offset_of!(ResourceDesc1, flags), 48);
        assert_eq!(core::mem::offset_of!(ResourceDesc1, sampler_feedback_mip_region), 52);
        let mut bytes = [0u8; 64];
        bytes[0..4].copy_from_slice(&3u32.to_le_bytes());
        bytes[16..24].copy_from_slice(&3840u64.to_le_bytes());
        bytes[24..28].copy_from_slice(&2160u32.to_le_bytes());
        bytes[32..36].copy_from_slice(&28u32.to_le_bytes());
        bytes[52..56].copy_from_slice(&7u32.to_le_bytes());
        let d = ResourceDesc1::from_bytes(&bytes);
        assert_eq!(d.base().dimension, 3);
        assert_eq!(d.base().width, 3840);
        assert_eq!(d.base().height, 2160);
        assert_eq!(d.base().format, 28);
        assert_eq!(d.sampler_feedback_mip_region[0], 7);
    }

    #[test]
    fn a_single_description_starts_at_zero() {
        let mut places = [Placement::default(); 1];
        let total = place_descs(&[desc(1, 4096, 1, 0, 0, 1)], &mut places).unwrap();
        assert_eq!(places[0], Placement { offset: 0, alignment: KIB_64, size: KIB_64 });
        assert_eq!(total, AllocInfo { size: KIB_64, alignment: KIB_64 });
    }

    #[test]
    fn each_placement_lands_on_its_own_alignment() {
        let a = desc(3, 3840, 2160, 28, 1, 1); // 64 KiB aligned
        let b = desc(3, 1920, 1080, 28, 1, 4); // 4 MiB aligned
        let mut places = [Placement::default(); 2];
        let total = place_descs(&[a, b], &mut places).unwrap();
        assert_eq!(places[0].offset, 0);
        assert_eq!(places[0].size % KIB_64, 0);
        assert_eq!(places[1].offset % MIB_4, 0);
        assert!(places[1].offset >= places[0].size);
        assert_eq!(total.size, places[1].offset + places[1].size);
        assert_eq!(total.alignment, MIB_4);
    }

    #[test]
    fn a_short_placement_slice_is_refused() {
        let mut places = [Placement::default(); 1];
        assert!(place_descs(&[desc(1, 64, 1, 0, 0, 1); 2], &mut places).is_none());
    }

    #[test]
    fn more_descriptions_than_the_slot_answers_are_refused() {
        let one = desc(1, 64, 1, 0, 0, 1);
        assert_eq!(for_descs(&[one; MAX_DESCS + 1]), FAILED);
    }
}
