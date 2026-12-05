//! inflate.rs — RFC 1950 (zlib) / RFC 1951 (deflate) decoder, std-only.
//!
//! P-0040: the image's DStorage requests carry `ZlibDecompress=1` (MEASURED: 3677 requests,
//! `dst_size=0x10000`, `src_size` ~0x45xx, options=0x1). The console decompresses in hardware;
//! on PC the queue has to do it or refuse. This is the decompressor.
//!
//! The decoder is the classic canonical-Huffman one (same structure as zlib's `puff`): bit reader,
//! stored/fixed/dynamic blocks, 32 KiB window is the output buffer itself, Adler-32 verified.
//! Errors are honest `Err` values; nothing is zero-filled or guessed.

const MAX_BITS: usize = 15;

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

#[derive(Debug, PartialEq, Eq)]
pub enum InflateError {
    Header,
    Truncated,
    BadBlockType,
    BadHuffman,
    BadLength,
    BadDistance,
    OutputOverflow,
    Adler,
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits { data, pos: 0, bit: 0, nbits: 0 }
    }

    fn get(&mut self, n: u32) -> Result<u32, InflateError> {
        while self.nbits < n {
            let Some(&b) = self.data.get(self.pos) else {
                return Err(InflateError::Truncated);
            };
            self.bit |= (b as u32) << self.nbits;
            self.pos += 1;
            self.nbits += 8;
        }
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let v = self.bit & mask;
        self.bit >>= n;
        self.nbits -= n;
        Ok(v)
    }

    /// Drop the remaining bits of the current byte (stored blocks are byte-aligned).
    fn align(&mut self) {
        self.bit = 0;
        self.nbits = 0;
    }
}

struct Huff {
    counts: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
}

/// Which alphabet a code is built for. zlib's `inflate_table` (`inftrees.c`) rejects an
/// incomplete code for the 19-symbol code-length alphabet, and for a literal/length or distance
/// alphabet accepts it only in the RFC 1951 §3.2.7 single-code case (one symbol of length 1).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tree {
    CodeLengths,
    Data,
    /// The fixed tables of RFC 1951 §3.2.6. The fixed distance alphabet is 30 codes of 5 bits out
    /// of 32 — incomplete by construction, with two invalid codes; zlib ships it precomputed
    /// (`inffixed.h`) and never runs the completeness check on it.
    Fixed,
}

impl Huff {
    fn build(lengths: &[u8], tree: Tree) -> Result<Self, InflateError> {
        let mut counts = [0u16; MAX_BITS + 1];
        for &l in lengths {
            if l as usize > MAX_BITS {
                return Err(InflateError::BadHuffman);
            }
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let max = (1..=MAX_BITS).rev().find(|&i| counts[i] != 0).unwrap_or(0);
        // zlib's checks: an over-subscribed set always fails; an incomplete one only when it is
        // not the single one-bit symbol of a data tree. An empty tree (max == 0) is accepted and
        // fails at the first decode, which is zlib's `max == 0` branch.
        if max != 0 {
            let mut left: i32 = 1;
            for len in 1..=MAX_BITS {
                left = (left << 1) - i32::from(counts[len]);
                if left < 0 {
                    return Err(InflateError::BadHuffman);
                }
            }
            if left > 0 {
                let allowed = match tree {
                    Tree::Fixed => true,
                    Tree::Data => max == 1,
                    Tree::CodeLengths => false,
                };
                if !allowed {
                    return Err(InflateError::BadHuffman);
                }
            }
        }
        let mut offs = [0u16; MAX_BITS + 1];
        for i in 1..=MAX_BITS {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Huff { counts, symbols })
    }

    fn decode(&self, br: &mut Bits<'_>) -> Result<u16, InflateError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=MAX_BITS {
            code |= br.get(1)? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                let i = (index + (code - first)) as usize;
                return self.symbols.get(i).copied().ok_or(InflateError::BadHuffman);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(InflateError::BadHuffman)
    }
}

fn fixed_tables() -> (Huff, Huff) {
    let mut lit = [0u8; 288];
    for (i, l) in lit.iter_mut().enumerate() {
        *l = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dist = [5u8; 30];
    (
        Huff::build(&lit, Tree::Fixed).expect("fixed literal table"),
        Huff::build(&dist, Tree::Fixed).expect("fixed distance table"),
    )
}

fn inflate_block(
    lit: &Huff,
    dist: &Huff,
    br: &mut Bits<'_>,
    out: &mut [u8],
    out_len: &mut usize,
) -> Result<(), InflateError> {
    loop {
        let sym = lit.decode(br)?;
        match sym {
            0..=255 => {
                if *out_len >= out.len() {
                    return Err(InflateError::OutputOverflow);
                }
                out[*out_len] = sym as u8;
                *out_len += 1;
            }
            256 => return Ok(()),
            257..=285 => {
                let i = (sym - 257) as usize;
                let len = LENGTH_BASE[i] as usize + br.get(LENGTH_EXTRA[i] as u32)? as usize;
                let dsym = dist.decode(br)? as usize;
                if dsym >= DIST_BASE.len() {
                    return Err(InflateError::BadDistance);
                }
                let d = DIST_BASE[dsym] as usize + br.get(DIST_EXTRA[dsym] as u32)? as usize;
                if d > *out_len || *out_len + len > out.len() {
                    return Err(InflateError::BadDistance);
                }
                for _ in 0..len {
                    out[*out_len] = out[*out_len - d];
                    *out_len += 1;
                }
            }
            _ => return Err(InflateError::BadHuffman),
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    // zlib's NMAX: the largest n for which 255*n*(n+1)/2 + (n+1)*(MOD-1) fits in u32, so the
    // sums cannot overflow between reductions. Reduces twice per 5552 bytes instead of twice
    // per byte.
    const MOD: u32 = 65521;
    const NMAX: usize = 5552;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(NMAX) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// Decompress a zlib stream (RFC 1950) into `out`. Returns the number of bytes written.
/// The whole input must be present; the Adler-32 in the stream is verified against the output.
pub fn zlib_decompress(src: &[u8], out: &mut [u8]) -> Result<usize, InflateError> {
    if src.len() < 6 {
        return Err(InflateError::Header);
    }
    let cmf = src[0];
    let flg = src[1];
    if cmf & 0x0F != 8 || ((cmf as u16) << 8 | flg as u16) % 31 != 0 || flg & 0x20 != 0 {
        return Err(InflateError::Header);
    }
    let body = &src[2..];
    let mut br = Bits::new(body);
    let mut out_len = 0usize;
    loop {
        let last = br.get(1)?;
        let btype = br.get(2)?;
        match btype {
            0 => {
                br.align();
                let len = br.get(16)? as usize;
                let nlen = br.get(16)? as usize;
                if len != (!nlen & 0xFFFF) {
                    return Err(InflateError::BadLength);
                }
                for _ in 0..len {
                    let b = br.get(8)? as u8;
                    if out_len >= out.len() {
                        return Err(InflateError::OutputOverflow);
                    }
                    out[out_len] = b;
                    out_len += 1;
                }
            }
            1 => {
                let (lit, dist) = fixed_tables();
                inflate_block(&lit, &dist, &mut br, out, &mut out_len)?;
            }
            2 => {
                let hlit = br.get(5)? as usize + 257;
                let hdist = br.get(5)? as usize + 1;
                let hclen = br.get(4)? as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return Err(InflateError::BadHuffman);
                }
                let mut cl = [0u8; 19];
                for i in 0..hclen {
                    cl[CL_ORDER[i]] = br.get(3)? as u8;
                }
                let clh = Huff::build(&cl, Tree::CodeLengths)?;
                let mut lengths = vec![0u8; hlit + hdist];
                let mut i = 0usize;
                while i < lengths.len() {
                    let sym = clh.decode(&mut br)?;
                    match sym {
                        0..=15 => {
                            lengths[i] = sym as u8;
                            i += 1;
                        }
                        16 => {
                            if i == 0 {
                                return Err(InflateError::BadHuffman);
                            }
                            let prev = lengths[i - 1];
                            let rep = 3 + br.get(2)? as usize;
                            if i + rep > lengths.len() {
                                return Err(InflateError::BadHuffman);
                            }
                            for _ in 0..rep {
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let rep = 3 + br.get(3)? as usize;
                            if i + rep > lengths.len() {
                                return Err(InflateError::BadHuffman);
                            }
                            i += rep;
                        }
                        18 => {
                            let rep = 11 + br.get(7)? as usize;
                            if i + rep > lengths.len() {
                                return Err(InflateError::BadHuffman);
                            }
                            i += rep;
                        }
                        _ => return Err(InflateError::BadHuffman),
                    }
                }
                let lit = Huff::build(&lengths[..hlit], Tree::Data)?;
                let dist = Huff::build(&lengths[hlit..], Tree::Data)?;
                inflate_block(&lit, &dist, &mut br, out, &mut out_len)?;
            }
            _ => return Err(InflateError::BadBlockType),
        }
        if last == 1 {
            break;
        }
    }
    // Adler-32 is the last 4 bytes, big-endian. The bit reader may have consumed whole bytes past
    // the deflate data, so read the checksum from the tail of `src`, not from the reader.
    if src.len() < 4 {
        return Err(InflateError::Truncated);
    }
    let want = u32::from_be_bytes([src[src.len() - 4], src[src.len() - 3], src[src.len() - 2], src[src.len() - 1]]);
    if adler32(&out[..out_len]) != want {
        return Err(InflateError::Adler);
    }
    Ok(out_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(hex: &str, expect: &[u8]) {
        let src: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let mut out = vec![0u8; expect.len().max(1)];
        let n = zlib_decompress(&src, &mut out).expect("inflate");
        assert_eq!(n, expect.len());
        assert_eq!(&out[..n], expect);
    }

    #[test]
    fn stored_block() {
        run(
            "7801013c00c3ff73746f72656420626c6f636b207061796c6f616473746f72656420626c6f636b207061796c6f616473746f72656420626c6f636b207061796c6f6164c9401753",
            &b"stored block payloadstored block payloadstored block payload"[..],
        );
    }

    #[test]
    fn fixed_block() {
        run(
            "78dacb48cdc9c95728cf2fca49d151c8c0c10100038c0dad",
            b"hello world, hello world, hello world",
        );
    }

    #[test]
    fn dynamic_block() {
        let expect: Vec<u8> = b"The quick brown fox jumps over the lazy dog. ".repeat(40);
        run(
            "78da0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb29848c2a1e553caa7854f1a8e251c5c34b3100880a8637",
            &expect,
        );
    }

    #[test]
    fn binary_dynamic_block() {
        let expect: Vec<u8> = (0..8).flat_map(|_| (0..256u16).map(|b| b as u8)).collect();
        run(
            "78da6360646266616563e7e0e4e2e6e1e5e3171014121611151397909492969195935750545256515553d7d0d4d2d6d1d5d33730343236313533b7b0b4b2b6b1b5b37770747276717573f7f0f4f2f6f1f5f30f080c0a0e090d0b8f888c8a8e898d8b4f484c4a4e494d4bcfc8cccacec9cdcb2f282c2a2e292d2bafa8acaaaea9adab6f686c6a6e696d6befe8eceaeee9edeb9f3071d2e42953a74d9f3173d6ec3973e7cd5fb070d1e2254b972d5fb172d5ea356bd7addfb071d3e62d5bb76ddfb173d7ee3d7bf7ed3f70f0d0e123478f1d3f71f2d4e93367cf9dbf70f1d2e52b57af5dbf71f3d6ed3b77efdd7ff0f0d1e3274f9f3d7ff1f2d5eb376fdfbdfff0f1d3e72f5fbf7dfff1f3d7ef3f7ffffd6718f5ffa8ff47fd3feaff51ff8ffa7f04fa1f004138fc2e",
            &expect,
        );
    }

    #[test]
    fn corrupt_checksum_is_an_error() {
        let src = hex("78dacb48cdc9c95728cf2fca49d151c8c0c10100038c0dad");
        let mut bad = src.clone();
        let n = bad.len();
        bad[n - 1] ^= 0xFF;
        let mut out = [0u8; 64];
        assert_eq!(zlib_decompress(&bad, &mut out), Err(InflateError::Adler));
    }

    #[test]
    fn truncated_stream_is_an_error() {
        let src = hex("78da0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb29848c2a1e553caa7854f1a8e251c5c34b3100880a8637");
        let mut out = [0u8; 4096];
        assert!(matches!(
            zlib_decompress(&src[..src.len() / 2], &mut out),
            Err(InflateError::Truncated) | Err(InflateError::Adler) | Err(InflateError::BadHuffman)
        ));
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    // The two vectors below are hand-built dynamic blocks. Both were checked against zlib 1.2.x
    // (Python `zlib.decompress`): the first decodes to zero bytes, the second is rejected with
    // "invalid literal/length code". RFC 1951 §3.2.7: a single code is written with one bit.
    const SINGLE_SYMBOL_EOB: &str = "780105c081000000000090ff6b0000000001";
    const SINGLE_SYMBOL_UNUSED_BIT: &str = "780105c081000000000090ff6b0200000001";

    #[test]
    fn a_single_symbol_literal_tree_uses_its_one_bit() {
        let src = hex(SINGLE_SYMBOL_EOB);
        let mut out = [0u8; 16];
        assert_eq!(zlib_decompress(&src, &mut out), Ok(0));
    }

    #[test]
    fn the_unused_code_of_a_single_symbol_tree_is_rejected() {
        let src = hex(SINGLE_SYMBOL_UNUSED_BIT);
        let mut out = [0u8; 16];
        assert_eq!(zlib_decompress(&src, &mut out), Err(InflateError::BadHuffman));
    }

    #[test]
    fn a_literal_decodes_with_an_empty_distance_tree() {
        // Lit tree: 'A' and EOB, both length 1. Distance tree: every length zero.
        let src = hex("780105c0010500000000a06dfd3f150100420042");
        let mut out = [0u8; 16];
        assert_eq!(zlib_decompress(&src, &mut out), Ok(1));
        assert_eq!(out[0], b'A');
    }

    #[test]
    fn an_over_subscribed_tree_is_rejected_at_build() {
        // Three codes of length 1 do not fit in one bit.
        assert!(Huff::build(&[1, 1, 1], Tree::Data).is_err());
        assert!(Huff::build(&[1, 1, 1], Tree::CodeLengths).is_err());
    }

    #[test]
    fn an_incomplete_data_tree_is_rejected_beyond_the_single_code_case() {
        // One code of length 2 leaves three of the four two-bit words unassigned; zlib refuses
        // the code, and so do we.
        assert!(Huff::build(&[2], Tree::Data).is_err());
        // One code of length 1 is the RFC 1951 single-code case and must build.
        assert!(Huff::build(&[1], Tree::Data).is_ok());
        // An empty distance tree builds (it fails only if a distance is decoded).
        assert!(Huff::build(&[0, 0, 0], Tree::Data).is_ok());
    }

    #[test]
    fn the_code_length_tree_must_be_complete() {
        // Three codes of length 2 leave one word unassigned: zlib refuses a CODES tree like this.
        assert!(Huff::build(&[2, 2, 2], Tree::CodeLengths).is_err());
    }

    #[test]
    fn adler32_matches_zlib_on_a_long_input() {
        // zlib.adler32(bytes(range(256)) * 391 first 100000 bytes) == 0x61657a0f.
        let data: Vec<u8> = (0..100_000).map(|i| (i % 256) as u8).collect();
        assert_eq!(adler32(&data), 0x6165_7a0f);
        assert_eq!(adler32(&[]), 1);
    }
}
