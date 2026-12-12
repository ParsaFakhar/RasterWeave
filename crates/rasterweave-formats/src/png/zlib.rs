//! zlib/deflate payload inspection (F018; inventory P19–P21; RFC 1950 zlib,
//! RFC 1951 deflate).
//!
//! Two layers, both total (issues, never panics):
//! - [`parse_zlib_header`]: CMF/FLG interpretation + check-bit validation.
//! - [`inspect_deflate`]: block-level walk — stored blocks with LEN/NLEN and
//!   data spans, fixed/dynamic blocks decoded symbol-by-symbol (canonical
//!   Huffman, RFC 1951 §3.2) to their end-of-block, dynamic tree headers
//!   (HLIT/HDIST/HCLEN) exposed. Malformed/truncated streams stop with an
//!   issue; the remaining bytes stay opaque. Full pixel reconstruction is
//!   F019; this module never gates editing.
//!
//! Block spans are in *IDAT-stream coordinates* (the concatenation of all
//! IDAT data payloads), not file coordinates.

use rasterweave_core::tree::Span;
use rasterweave_core::validation::{Issue, Severity};

/// Interpreted zlib header (RFC 1950 §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZlibHeader {
    pub cmf: u8,
    pub flg: u8,
    /// Compression method (8 = deflate; others invalid for PNG).
    pub cm: u8,
    /// Log2 window size minus 8 (≤ 7 for PNG).
    pub cinfo: u8,
    /// Check bits: (CMF×256 + FLG) must be a multiple of 31.
    pub fcheck: u8,
    /// Preset dictionary flag (forbidden in PNG).
    pub fdict: bool,
    /// Compression level hint (0–3).
    pub flevel: u8,
}

/// Parse + validate the 2-byte zlib header. Issues use `png.zlib_*` codes.
pub fn parse_zlib_header(stream: &[u8]) -> (Option<ZlibHeader>, Vec<Issue>) {
    let mut issues = Vec::new();
    let (Some(&cmf), Some(&flg)) = (stream.first(), stream.get(1)) else {
        issues.push(Issue::new(Severity::Error, "png.zlib_truncated", "zlib stream shorter than 2-byte header"));
        return (None, issues);
    };
    let h = ZlibHeader {
        cmf,
        flg,
        cm: cmf & 0x0F,
        cinfo: cmf >> 4,
        fcheck: flg & 0x1F,
        fdict: (flg >> 5) & 1 == 1,
        flevel: flg >> 6,
    };
    if h.cm != 8 {
        issues.push(Issue::new(Severity::Error, "png.zlib_method", format!("zlib compression method {} (8=deflate required)", h.cm)));
    }
    if h.cinfo > 7 {
        issues.push(Issue::new(Severity::Error, "png.zlib_window", format!("zlib window info {} (>7 invalid for PNG)", h.cinfo)));
    }
    if (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 {
        issues.push(Issue::new(Severity::Error, "png.zlib_check", "zlib header check bits invalid (CMF×256+FLG not divisible by 31)"));
    }
    if h.fdict {
        issues.push(Issue::new(Severity::Error, "png.zlib_dict", "zlib preset-dictionary flag set (not allowed in PNG)"));
    }
    (Some(h), issues)
}

/// One deflate block in stream coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeflateBlock {
    /// Bit offset of the block header from the start of the deflate stream
    /// (i.e. after the 2-byte zlib header).
    pub bit_offset: u64,
    pub is_final: bool,
    pub kind: BlockKind,
    /// Bit offset just past the block's last symbol.
    pub end_bit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    /// BTYPE=00: `data` is the byte span of the stored payload.
    Stored { len: u16, nlen_ok: bool, data: Span },
    /// BTYPE=01: fixed Huffman codes.
    Fixed,
    /// BTYPE=10: dynamic Huffman codes with the decoded header counts.
    Dynamic { hlit: u16, hdist: u16, hclen: u16 },
}

/// Result of a block-level deflate walk.
#[derive(Debug, Clone, Default)]
pub struct DeflateInspection {
    pub blocks: Vec<DeflateBlock>,
    /// Stored Adler-32 and its byte offset in the zlib stream, when reached.
    pub adler: Option<(u64, u32)>,
    pub issues: Vec<Issue>,
}

/// LSB-first bit reader over a byte slice (deflate bit order).
pub(crate) struct BitReader<'a> {
    bytes: &'a [u8],
    /// Absolute bit position.
    pos: u64,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(bytes: &'a [u8], start_bit: u64) -> Self {
        Self { bytes, pos: start_bit }
    }
    pub(crate) fn bits(&mut self, n: u8) -> Option<u32> {
        let mut out = 0u32;
        for i in 0..n {
            let p = self.pos.checked_add(u64::from(i))?;
            let byte = self.bytes.get(usize::try_from(p / 8).ok()?)?;
            let bit = (byte >> (p % 8)) & 1;
            out |= u32::from(bit) << i;
        }
        self.pos += u64::from(n);
        Some(out)
    }
    pub(crate) fn align_byte(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
    pub(crate) fn byte_pos(&self) -> u64 {
        self.pos / 8
    }
    pub(crate) fn seek_byte(&mut self, byte: u64) {
        self.pos = byte.saturating_mul(8);
    }
}

/// Base lengths for length codes 257–285 (RFC 1951 §3.2.5).
pub(crate) const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
/// Base distances for distance codes 0–29.
pub(crate) const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];

/// Canonical Huffman decoder (RFC 1951 §3.2.2; counts/symbols layout as in
/// zlib's reference "puff" decoder).
pub(crate) struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huff {
    /// Build from per-symbol code lengths. `None` on oversubscribed or
    /// incomplete code sets (incomplete single-code sets are allowed by
    /// RFC 1951 for the distance tree; `allow_incomplete` permits that).
    pub(crate) fn new(lengths: &[u8], allow_incomplete: bool) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        // Oversubscription check.
        let mut left: i32 = 1;
        for len in 1..=15 {
            left <<= 1;
            left -= i32::from(counts[len]);
            if left < 0 {
                return None;
            }
        }
        if left > 0 && !allow_incomplete {
            return None;
        }
        let mut offsets = [0u16; 16];
        for len in 1..15 {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l != 0).count()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offsets[l as usize] as usize] = sym as u16;
                offsets[l as usize] += 1;
            }
        }
        Some(Self { counts, symbols })
    }

    pub(crate) fn decode(&self, br: &mut BitReader) -> Option<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=15 {
            code |= br.bits(1)? as i32; // single bit: 0 or 1
            let count = i32::from(self.counts[len]);
            if code - first < count {
                return self.symbols.get((index + (code - first)) as usize).copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}

/// Extra bits for length codes 257–285 (RFC 1951 §3.2.5).
pub(crate) const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
/// Extra bits for distance codes 0–29.
pub(crate) const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
/// Code-length alphabet permutation (RFC 1951 §3.2.7).
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

pub(crate) fn fixed_trees() -> (Huff, Huff) {
    let mut lit = [0u8; 288];
    for (i, l) in lit.iter_mut().enumerate() {
        *l = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dist = [5u8; 32];
    (Huff::new(&lit, false).expect("fixed lit tree is complete"), Huff::new(&dist, true).expect("fixed dist tree"))
}

/// Decode symbols until end-of-block (256). Issues on invalid codes.
fn skip_symbols(br: &mut BitReader, lit: &Huff, dist: &Huff, issues: &mut Vec<Issue>) -> bool {
    loop {
        let Some(sym) = lit.decode(br) else {
            issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "deflate stream ended mid-symbol"));
            return false;
        };
        match sym {
            0..=255 => {}
            256 => return true,
            257..=285 => {
                let extra = LEN_EXTRA[(sym - 257) as usize];
                if br.bits(extra).is_none() {
                    issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "deflate stream ended in length extra bits"));
                    return false;
                }
                let Some(d) = dist.decode(br) else {
                    issues.push(Issue::new(Severity::Error, "png.deflate_distance", "invalid/missing distance code"));
                    return false;
                };
                if d >= 30 {
                    issues.push(Issue::new(Severity::Error, "png.deflate_distance", format!("distance code {d} undefined")));
                    return false;
                }
                if br.bits(DIST_EXTRA[d as usize]).is_none() {
                    issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "deflate stream ended in distance extra bits"));
                    return false;
                }
            }
            _ => {
                issues.push(Issue::new(Severity::Error, "png.deflate_symbol", format!("invalid literal/length symbol {sym}")));
                return false;
            }
        }
    }
}

/// Read a dynamic block's code-length header and build both Huffman trees
/// (RFC 1951 §3.2.7). Shared by the inspector and the tolerant decoder.
/// Returns `(lit_tree, dist_tree, HLIT, HDIST, HCLEN)`; `None` + issue on
/// malformed/truncated headers.
pub(crate) fn read_dynamic_trees(br: &mut BitReader, issues: &mut Vec<Issue>) -> Option<(Huff, Huff, u16, u16, u16)> {
    let (Some(hlit), Some(hdist), Some(hclen)) = (br.bits(5), br.bits(5), br.bits(4)) else {
        issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "dynamic block header truncated"));
        return None;
    };
    let (hlit, hdist, hclen) = (hlit as u16 + 257, hdist as u16 + 1, hclen as u16 + 4);
    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen as usize {
        let Some(v) = br.bits(3) else {
            issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "code-length table truncated"));
            return None;
        };
        cl_lengths[CL_ORDER[i]] = v as u8;
    }
    let Some(cl_tree) = Huff::new(&cl_lengths, false) else {
        issues.push(Issue::new(Severity::Error, "png.deflate_tree", "oversubscribed code-length tree"));
        return None;
    };
    let total = hlit as usize + hdist as usize;
    let mut lengths = vec![0u8; total];
    let mut i = 0;
    while i < total {
        let Some(sym) = cl_tree.decode(br) else {
            issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "code-length stream ended mid-symbol"));
            return None;
        };
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    issues.push(Issue::new(Severity::Error, "png.deflate_tree", "repeat code 16 with no previous length"));
                    return None;
                }
                let Some(extra) = br.bits(2) else {
                    issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "repeat-16 extra bits truncated"));
                    return None;
                };
                let prev = lengths[i - 1];
                for _ in 0..extra + 3 {
                    if i >= total {
                        issues.push(Issue::new(Severity::Error, "png.deflate_tree", "code-length repeat overruns table"));
                        return None;
                    }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 | 18 => {
                let (nbits, base) = if sym == 17 { (3u8, 3u32) } else { (7, 11) };
                let Some(extra) = br.bits(nbits) else {
                    issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "zero-run extra bits truncated"));
                    return None;
                };
                for _ in 0..extra + base {
                    if i >= total {
                        issues.push(Issue::new(Severity::Error, "png.deflate_tree", "code-length zero-run overruns table"));
                        return None;
                    }
                    lengths[i] = 0;
                    i += 1;
                }
            }
            _ => {
                issues.push(Issue::new(Severity::Error, "png.deflate_tree", format!("invalid code-length symbol {sym}")));
                return None;
            }
        }
    }
    if lengths[256] == 0 {
        issues.push(Issue::new(Severity::Error, "png.deflate_tree", "dynamic tree lacks end-of-block code"));
        return None;
    }
    let Some(lit) = Huff::new(&lengths[..hlit as usize], false) else {
        issues.push(Issue::new(Severity::Error, "png.deflate_tree", "oversubscribed/incomplete literal/length tree"));
        return None;
    };
    let Some(dist) = Huff::new(&lengths[hlit as usize..], true) else {
        issues.push(Issue::new(Severity::Error, "png.deflate_tree", "oversubscribed distance tree"));
        return None;
    };
    Some((lit, dist, hlit, hdist, hclen))
}

/// Walk the deflate blocks of a full zlib stream (header included).
/// `max_blocks` caps the walk (resource limit); the rest stays opaque.
pub fn inspect_deflate(stream: &[u8], max_blocks: u64) -> DeflateInspection {
    let mut out = DeflateInspection::default();
    let (header, mut issues) = parse_zlib_header(stream);
    out.issues.append(&mut issues);
    let Some(h) = header else { return out };
    if h.cm != 8 || h.fdict {
        return out; // cannot walk a non-deflate / preset-dict stream
    }
    let deflate = &stream[2..];
    let mut br = BitReader::new(deflate, 0);
    loop {
        if out.blocks.len() as u64 >= max_blocks {
            out.issues.push(Issue::new(Severity::Warning, "png.deflate_cap", format!("block walk stopped at cap {max_blocks}")));
            return out;
        }
        let bit_offset = br.pos;
        let (Some(bfinal), Some(btype)) = (br.bits(1), br.bits(2)) else {
            out.issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "deflate stream ended before block header"));
            return out;
        };
        let is_final = bfinal == 1;
        let kind = match btype {
            0 => {
                br.align_byte();
                let (Some(len), Some(nlen)) = (br.bits(16), br.bits(16)) else {
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_truncated", "stored block missing LEN/NLEN"));
                    return out;
                };
                let len = len as u16;
                let nlen_ok = len == !(nlen as u16);
                if !nlen_ok {
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_nlen", format!("stored block NLEN check failed (LEN {len}, NLEN {nlen})")));
                }
                let start = br.byte_pos();
                let data = Span::new(start + 2, u64::from(len)); // +2: stream coords include zlib header
                if data.checked_end().map(|e| e > stream.len() as u64).unwrap_or(true) {
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_truncated", format!("stored block declares {len} bytes beyond stream end")));
                    return out;
                }
                br.pos = (start + u64::from(len)) * 8;
                BlockKind::Stored { len, nlen_ok, data }
            }
            1 => {
                let (lit, dist) = fixed_trees();
                if !skip_symbols(&mut br, &lit, &dist, &mut out.issues) {
                    return out;
                }
                BlockKind::Fixed
            }
            2 => {
                let Some((lit, dist, hlit, hdist, hclen)) = read_dynamic_trees(&mut br, &mut out.issues) else {
                    return out;
                };
                if !skip_symbols(&mut br, &lit, &dist, &mut out.issues) {
                    return out;
                }
                BlockKind::Dynamic { hlit, hdist, hclen }
            }
            _ => {
                out.issues.push(Issue::new(Severity::Error, "png.deflate_type", "reserved deflate block type 3"));
                return out;
            }
        };
        out.blocks.push(DeflateBlock { bit_offset, is_final, kind, end_bit: br.pos });
        if is_final {
            break;
        }
    }
    // Adler-32 trailer (byte-aligned after the final block).
    br.align_byte();
    let at = br.byte_pos() + 2; // stream coords
    if let Some(b) = stream.get(at as usize..at as usize + 4) {
        out.adler = Some((at, u32::from_be_bytes([b[0], b[1], b[2], b[3]])));
        let end = at + 4; // get() succeeded: end <= stream.len()
        if (end as usize) < stream.len() {
            out.issues.push(Issue::new(Severity::Warning, "png.zlib_trailing", format!("{} byte(s) after the zlib trailer in the IDAT stream", stream.len() as u64 - end)));
        }
    } else {
        out.issues.push(Issue::new(Severity::Error, "png.adler_truncated", "zlib stream missing Adler-32 trailer"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use rasterweave_core::checksum::adler32;
    use std::io::Write;

    fn zlib(data: &[u8], level: u32) -> Vec<u8> {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::new(level));
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn header_fields_and_checks() {
        let stream = zlib(b"hello hello hello", 6);
        let (h, issues) = parse_zlib_header(&stream);
        let h = h.unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(h.cm, 8);
        assert!(h.cinfo <= 7);
        assert!(!h.fdict);
        // Corrupt check bits.
        let mut bad = stream.clone();
        bad[1] ^= 0x01;
        let (_, issues) = parse_zlib_header(&bad);
        assert!(issues.iter().any(|i| i.code == "png.zlib_check"));
        // FDICT set (recompute FLG check bits so only the dict issue fires).
        let mut dict = stream.clone();
        dict[1] |= 0x20;
        while (u16::from(dict[0]) * 256 + u16::from(dict[1])) % 31 != 0 {
            dict[1] = dict[1].wrapping_add(1) & 0x1F | (dict[1] & 0xE0);
        }
        let (_, issues) = parse_zlib_header(&dict);
        assert!(issues.iter().any(|i| i.code == "png.zlib_dict"));
        // Wrong method.
        let mut meth = stream.clone();
        meth[0] = (meth[0] & 0xF0) | 7;
        let (_, issues) = parse_zlib_header(&meth);
        assert!(issues.iter().any(|i| i.code == "png.zlib_method"));
        assert!(parse_zlib_header(&[0x78]).1.iter().any(|i| i.code == "png.zlib_truncated"));
    }

    #[test]
    fn stored_blocks_inspected() {
        let data = vec![0xABu8; 300];
        let stream = zlib(&data, 0); // level 0 → stored blocks
        let out = inspect_deflate(&stream, 1000);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        assert!(!out.blocks.is_empty());
        assert!(out.blocks.last().unwrap().is_final);
        let mut total = 0u64;
        for b in &out.blocks {
            match &b.kind {
                BlockKind::Stored { len, nlen_ok, data } => {
                    assert!(nlen_ok);
                    total += u64::from(*len);
                    let s = data.start as usize;
                    assert_eq!(&stream[s..s + *len as usize], &vec![0xABu8; *len as usize][..]);
                }
                other => panic!("expected stored, got {other:?}"),
            }
        }
        assert_eq!(total, 300);
        let (at, stored) = out.adler.unwrap();
        assert_eq!(stored, adler32(&data));
        assert_eq!(at as usize + 4, stream.len());
    }

    #[test]
    fn fixed_and_dynamic_blocks_inspected() {
        // Small input at fast level → fixed Huffman; larger repetitive → dynamic.
        let small = zlib(b"abcabcabcabc", 1);
        let out = inspect_deflate(&small, 1000);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        assert!(out.blocks.iter().any(|b| matches!(b.kind, BlockKind::Fixed) || matches!(b.kind, BlockKind::Dynamic { .. })));
        assert!(out.blocks.last().unwrap().is_final);
        assert_eq!(out.adler.unwrap().1, adler32(b"abcabcabcabc"));

        let mut big = Vec::new();
        for i in 0..2000u32 {
            big.extend_from_slice(format!("line {i}: the quick brown fox\n").as_bytes());
        }
        let stream = zlib(&big, 9);
        let out = inspect_deflate(&stream, 1000);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        assert!(out.blocks.iter().any(|b| matches!(b.kind, BlockKind::Dynamic { hlit, hdist, .. } if hlit >= 257 && hdist >= 1)));
        assert_eq!(out.adler.unwrap().1, adler32(&big));
        // Blocks tile the stream: end of last block aligns before adler.
        let last = out.blocks.last().unwrap();
        assert!(last.is_final);
        assert_eq!((last.end_bit + 7) / 8 + 2 + 4, stream.len() as u64);
    }

    #[test]
    fn malformed_streams_total() {
        let good = zlib(b"some data to compress", 6);
        // Every truncation: never panics; issues or clean prefix.
        for n in 0..good.len() {
            let out = inspect_deflate(&good[..n], 1000);
            let _ = out.blocks.len();
        }
        // Reserved block type 3: header 0x78 0x9C then bits 1,11.
        let bad = [0x78, 0x9C, 0x07];
        let out = inspect_deflate(&bad, 1000);
        assert!(out.issues.iter().any(|i| i.code == "png.deflate_type" || i.code == "png.deflate_truncated"));
        // Stored NLEN corruption.
        let mut s = zlib(b"stored payload", 0);
        // first stored block: header bits at byte 2, LEN at byte 3..5, NLEN 5..7
        s[5] ^= 0xFF;
        let out = inspect_deflate(&s, 1000);
        assert!(out.issues.iter().any(|i| i.code == "png.deflate_nlen"));
        // Block cap.
        let many = zlib(&vec![0u8; 100_000], 0);
        let out = inspect_deflate(&many, 2);
        assert!(out.issues.iter().any(|i| i.code == "png.deflate_cap"));
        assert_eq!(out.blocks.len(), 2);
        // Garbage never panics.
        let mut state = 0xABCDEF0123456789u64;
        for len in [2usize, 3, 8, 33, 129] {
            let mut g = vec![0x78, 0x9C];
            for _ in 2..len {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                g.push((state >> 33) as u8);
            }
            let _ = inspect_deflate(&g, 100);
        }
    }
}
