//! Tolerant PNG decoding (F019; inventory P21/P24/P25; TASK 3.6/3.12;
//! W3C PNG §13 filtering, §8 interlace; RFC 1950/1951).
//!
//! Layers, all total (issues, never panics):
//! - [`tolerant_inflate`]: own RFC 1951 decoder producing *partial output*
//!   on malformed/truncated streams (flate2 is a test oracle only, D008).
//!   Output capped by `Limits::max_inflate`; Adler-32 verified when reached.
//! - [`decode_png`]: scanline reconstruction — all 5 filter types, packed
//!   1/2/4/8/16-bit samples, Adam7 pass scatter ([`adam7_passes`], P24).
//!   Missing rows stay zero and are marked incomplete (transparent in
//!   previews per the F013 partial-render contract).
//! - [`to_rgba8`] / [`preview_png`]: preview conversion (palette/tRNS/gray
//!   forms, 16→8-bit preview downscale) + `PreviewLimits` clamping.
//!
//! Decoding never gates inspection/editing/export (TASK 3.12).

use rasterweave_core::checksum::adler32;
use rasterweave_core::limits::{to_usize, Limits};
use rasterweave_core::preview::{PreviewImage, PreviewLimits, PreviewOutcome};
use rasterweave_core::validation::{Issue, Severity};

use crate::png::zlib::{self, BitReader, Huff, DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};

// ---------------------------------------------------------------------------
// Tolerant inflate
// ---------------------------------------------------------------------------

/// Result of a tolerant zlib inflate: `data` is the (possibly partial)
/// uncompressed byte sequence — for PNG, the filtered scanline stream.
#[derive(Debug, Clone, Default)]
pub struct InflateOutcome {
    pub data: Vec<u8>,
    /// True when the final block *and* the Adler-32 trailer were reached
    /// without fatal stream errors (an Adler mismatch still counts as
    /// complete: the data is whole, the checksum is wrong).
    pub complete: bool,
    pub issues: Vec<Issue>,
}

fn trunc(out: &mut InflateOutcome, msg: &str) {
    out.issues.push(Issue::new(Severity::Error, "png.deflate_truncated", msg));
}

/// Decode one block's symbols into `out.data`. False = stop (issue added).
fn inflate_symbols(br: &mut BitReader, lit: &Huff, dist: &Huff, out: &mut InflateOutcome, limits: &Limits) -> bool {
    loop {
        let Some(sym) = lit.decode(br) else {
            trunc(out, "deflate stream ended mid-symbol");
            return false;
        };
        match sym {
            0..=255 => {
                if let Err(e) = limits.check_inflate(out.data.len() as u64 + 1) {
                    out.issues.push(e.into());
                    return false;
                }
                out.data.push(sym as u8);
            }
            256 => return true,
            257..=285 => {
                let i = (sym - 257) as usize;
                let Some(extra) = br.bits(LEN_EXTRA[i]) else {
                    trunc(out, "deflate stream ended in length extra bits");
                    return false;
                };
                let length = usize::from(LEN_BASE[i]) + extra as usize;
                let Some(d) = dist.decode(br) else {
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_distance", "invalid/missing distance code"));
                    return false;
                };
                if d >= 30 {
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_distance", format!("distance code {d} undefined")));
                    return false;
                }
                let Some(dextra) = br.bits(DIST_EXTRA[d as usize]) else {
                    trunc(out, "deflate stream ended in distance extra bits");
                    return false;
                };
                let distance = usize::from(DIST_BASE[d as usize]) + dextra as usize;
                if distance > out.data.len() {
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_distance", format!("back-reference distance {distance} exceeds {} decoded byte(s)", out.data.len())));
                    return false;
                }
                if let Err(e) = limits.check_inflate(out.data.len() as u64 + length as u64) {
                    out.issues.push(e.into());
                    return false;
                }
                for _ in 0..length {
                    // Overlapping LZ77 copy: distance <= len invariant holds
                    // as the output grows; still use get() (D012).
                    let Some(&b) = out.data.len().checked_sub(distance).and_then(|i| out.data.get(i)) else {
                        out.issues.push(Issue::new(Severity::Error, "png.deflate_distance", "back-reference underflow"));
                        return false;
                    };
                    out.data.push(b);
                }
            }
            _ => {
                out.issues.push(Issue::new(Severity::Error, "png.deflate_symbol", format!("invalid literal/length symbol {sym}")));
                return false;
            }
        }
    }
}

/// Tolerant zlib inflate (RFC 1950 header + RFC 1951 blocks + Adler-32).
/// Malformed input yields partial output plus issues, never a panic.
/// Header check-bit failures are reported but do not stop decoding
/// (lenient); wrong compression method / preset dictionary cannot be
/// decoded at all.
pub fn tolerant_inflate(stream: &[u8], limits: &Limits) -> InflateOutcome {
    let mut out = InflateOutcome::default();
    let (header, mut issues) = zlib::parse_zlib_header(stream);
    out.issues.append(&mut issues);
    let Some(h) = header else { return out };
    if h.cm != 8 || h.fdict {
        return out;
    }
    let deflate = stream.get(2..).unwrap_or(&[]);
    let mut br = BitReader::new(deflate, 0);
    loop {
        let (Some(bfinal), Some(btype)) = (br.bits(1), br.bits(2)) else {
            trunc(&mut out, "deflate stream ended before block header");
            return out;
        };
        match btype {
            0 => {
                br.align_byte();
                let (Some(len), Some(nlen)) = (br.bits(16), br.bits(16)) else {
                    trunc(&mut out, "stored block missing LEN/NLEN");
                    return out;
                };
                let len = len as u16;
                if len != !(nlen as u16) {
                    // Tolerant: report, but trust LEN and continue.
                    out.issues.push(Issue::new(Severity::Error, "png.deflate_nlen", format!("stored block NLEN check failed (LEN {len}, NLEN {nlen})")));
                }
                let start = to_usize(br.byte_pos()).unwrap_or(usize::MAX);
                let Some(data) = start.checked_add(usize::from(len)).and_then(|end| deflate.get(start..end)) else {
                    trunc(&mut out, "stored block data beyond stream end");
                    return out;
                };
                if let Err(e) = limits.check_inflate(out.data.len() as u64 + u64::from(len)) {
                    out.issues.push(e.into());
                    return out;
                }
                out.data.extend_from_slice(data);
                br.seek_byte(br.byte_pos() + u64::from(len));
            }
            1 => {
                let (lit, dist) = zlib::fixed_trees();
                if !inflate_symbols(&mut br, &lit, &dist, &mut out, limits) {
                    return out;
                }
            }
            2 => {
                let Some((lit, dist, ..)) = zlib::read_dynamic_trees(&mut br, &mut out.issues) else {
                    return out;
                };
                if !inflate_symbols(&mut br, &lit, &dist, &mut out, limits) {
                    return out;
                }
            }
            _ => {
                out.issues.push(Issue::new(Severity::Error, "png.deflate_type", "reserved deflate block type 3"));
                return out;
            }
        }
        if bfinal == 1 {
            break;
        }
    }
    // Adler-32 trailer (byte-aligned after the final block).
    br.align_byte();
    let at = to_usize(br.byte_pos() + 2).unwrap_or(usize::MAX);
    match at.checked_add(4).and_then(|end| stream.get(at..end)) {
        Some(b) => {
            let stored = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
            let computed = adler32(&out.data);
            if stored != computed {
                out.issues.push(Issue::new(Severity::Error, "png.adler_mismatch", format!("Adler-32 mismatch: stored {stored:#010x}, computed {computed:#010x}")));
            }
            if at + 4 < stream.len() {
                out.issues.push(Issue::new(Severity::Warning, "png.zlib_trailing", format!("{} byte(s) after the zlib trailer", stream.len() - at - 4)));
            }
            out.complete = true;
        }
        None => trunc(&mut out, "zlib stream missing Adler-32 trailer"),
    }
    out
}

// ---------------------------------------------------------------------------
// Adam7 pass layout (P24)
// ---------------------------------------------------------------------------

/// One non-empty Adam7 pass: starting pixel, steps, and pass dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    pub xstart: u32,
    pub ystart: u32,
    pub xstep: u32,
    pub ystep: u32,
    pub width: u32,
    pub height: u32,
}

/// The Adam7 starting/step table (PNG §8.2).
const ADAM7: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
    (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2),
];

/// Non-empty Adam7 passes for an image, in transmission order.
pub fn adam7_passes(width: u32, height: u32) -> Vec<Pass> {
    let mut out = Vec::new();
    for (xstart, ystart, xstep, ystep) in ADAM7 {
        if width <= xstart || height <= ystart {
            continue;
        }
        let pw = (width - xstart).div_ceil(xstep);
        let ph = (height - ystart).div_ceil(ystep);
        out.push(Pass { xstart, ystart, xstep, ystep, width: pw, height: ph });
    }
    out
}

// ---------------------------------------------------------------------------
// Scanline reconstruction
// ---------------------------------------------------------------------------

/// A tolerantly decoded PNG: unfiltered packed samples in row-major order
/// (interlaced passes scattered), plus the palette/tRNS needed for display.
#[derive(Debug, Clone, Default)]
pub struct DecodedPng {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub depth: u8,
    pub color_type: u8,
    /// Adam7 interlacing flag from IHDR (needed for re-encode layout, F020).
    pub interlace: bool,
    /// Unfiltered packed samples, `rowbytes * height` bytes when `ok`.
    pub samples: Vec<u8>,
    pub palette: Option<Vec<u8>>,
    pub trns: Option<Vec<u8>>,
    /// Per-row completeness (partial renders mark missing rows).
    pub row_complete: Vec<bool>,
    /// False = fatal problem (no usable image); issues explain.
    pub ok: bool,
    pub partial: bool,
    pub issues: Vec<Issue>,
}

/// IHDR-only image description (no inflation or unfiltering), used by raw
/// filtered-stream editing (F021) and available to any caller that needs
/// the reconstruction parameters without a full decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHeader {
    pub width: u32,
    pub height: u32,
    pub depth: u8,
    pub color_type: u8,
    pub channels: u8,
    pub interlace: bool,
}

/// Channels implied by a PNG color type (`None` for undefined types).
pub fn channels_for(color_type: u8) -> Option<u8> {
    match color_type {
        0 => Some(1),
        2 => Some(3),
        3 => Some(1),
        4 => Some(2),
        6 => Some(4),
        _ => None,
    }
}

/// Read the image header without touching image data. `None` when the
/// signature, IHDR completeness, color type, or dimensions are unusable;
/// interlace values other than 1 are treated as none (same as `decode_png`).
pub fn image_header(bytes: &[u8]) -> Option<ImageHeader> {
    if !bytes.starts_with(&crate::png::parse::PNG_SIGNATURE) {
        return None;
    }
    let (ihdr, _, _, _) = scan_chunks(bytes);
    let ihdr = ihdr.filter(|d| d.len() == 13)?;
    let be32 = |at: usize| u32::from_be_bytes([ihdr[at], ihdr[at + 1], ihdr[at + 2], ihdr[at + 3]]);
    let (width, height) = (be32(0), be32(4));
    if width == 0 || height == 0 {
        return None;
    }
    let depth = ihdr[8];
    let color_type = ihdr[9];
    Some(ImageHeader {
        width,
        height,
        depth,
        color_type,
        channels: channels_for(color_type)?,
        interlace: ihdr[12] == 1,
    })
}

fn err(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Error, code, msg)
}

/// Minimal chunk scan for decoding (independent of the structure tree so
/// previews work even when the tree hit node caps). Total: stops at the
/// first untrustworthy header; never panics.
fn scan_chunks(bytes: &[u8]) -> (Option<&[u8]>, Option<&[u8]>, Option<&[u8]>, Vec<&[u8]>) {
    let (mut ihdr, mut plte, mut trns) = (None, None, None);
    let mut idat: Vec<&[u8]> = Vec::new();
    let mut off: usize = 8;
    while off.checked_add(8).map(|e| e <= bytes.len()).unwrap_or(false) {
        let len = u32::from_be_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize;
        let ty = &bytes[off + 4..off + 8];
        if !ty.iter().all(u8::is_ascii_alphabetic) {
            break;
        }
        let Some(end) = off.checked_add(12).and_then(|s| s.checked_add(len)) else { break };
        if end > bytes.len() {
            break; // truncated chunk: stop (partial decode of prior IDATs)
        }
        let data = &bytes[off + 8..off + 8 + len];
        match ty {
            b"IHDR" if ihdr.is_none() => ihdr = Some(data),
            b"PLTE" if plte.is_none() => plte = Some(data),
            b"tRNS" if trns.is_none() => trns = Some(data),
            b"IDAT" => idat.push(data),
            b"IEND" => break,
            _ => {}
        }
        off = end;
    }
    (ihdr, plte, trns, idat)
}

/// Paeth predictor (PNG §13.4).
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

/// Reverse one row's filter in place. `prev` is the previous *unfiltered*
/// row of the same pass (empty for the first row). Invalid filter types
/// are flagged by the caller and treated as None.
fn unfilter_row(filter: u8, cur: &mut [u8], prev: &[u8], bpp: usize) {
    match filter {
        1 => {
            for i in bpp..cur.len() {
                let a = cur.get(i - bpp).copied().unwrap_or(0);
                cur[i] = cur[i].wrapping_add(a);
            }
        }
        2 => {
            for i in 0..cur.len() {
                let b = prev.get(i).copied().unwrap_or(0);
                cur[i] = cur[i].wrapping_add(b);
            }
        }
        3 => {
            for i in 0..cur.len() {
                let a = u16::from(if i >= bpp { cur.get(i - bpp).copied().unwrap_or(0) } else { 0 });
                let b = u16::from(prev.get(i).copied().unwrap_or(0));
                cur[i] = cur[i].wrapping_add(((a + b) / 2) as u8);
            }
        }
        4 => {
            for i in 0..cur.len() {
                let a = if i >= bpp { cur.get(i - bpp).copied().unwrap_or(0) } else { 0 };
                let b = prev.get(i).copied().unwrap_or(0);
                let c = if i >= bpp { prev.get(i - bpp).copied().unwrap_or(0) } else { 0 };
                cur[i] = cur[i].wrapping_add(paeth(a, b, c));
            }
        }
        _ => {} // None (0) or invalid (treated as None, flagged)
    }
}

/// Read a packed sub-byte sample (MSB-first within each byte).
pub(crate) fn get_packed(row: &[u8], bit_off: usize, depth: u8) -> u8 {
    let byte = row.get(bit_off / 8).copied().unwrap_or(0);
    let shift = 8u8.saturating_sub(depth).saturating_sub((bit_off % 8) as u8);
    (byte >> shift) & ((1u16 << depth) - 1) as u8
}

/// Write a packed sub-byte sample (MSB-first).
pub(crate) fn set_packed(row: &mut [u8], bit_off: usize, depth: u8, val: u8) {
    if let Some(b) = row.get_mut(bit_off / 8) {
        let shift = 8u8.saturating_sub(depth).saturating_sub((bit_off % 8) as u8);
        let mask = (((1u16 << depth) - 1) as u8) << shift;
        *b = (*b & !mask) | ((val << shift) & mask);
    }
}

/// Row bytes for `width` pixels at `channels` × `depth` bits (checked).
pub(crate) fn row_bytes(width: u32, channels: u8, depth: u8) -> Option<u64> {
    let bits = u64::from(width).checked_mul(u64::from(channels))?.checked_mul(u64::from(depth))?;
    Some(bits.div_ceil(8))
}

/// Tolerant full decode: inflate + unfilter + Adam7 scatter. Fatal problems
/// set `ok = false`; truncation yields partial samples + `partial = true`.
pub fn decode_png(bytes: &[u8], limits: &Limits) -> DecodedPng {
    let mut img = DecodedPng::default();
    if !bytes.starts_with(&crate::png::parse::PNG_SIGNATURE) {
        img.issues.push(err("png.signature", "not a PNG signature; decode aborted"));
        return img;
    }
    let (ihdr, plte, trns, idats) = scan_chunks(bytes);
    let Some(ihdr) = ihdr.filter(|d| d.len() == 13) else {
        img.issues.push(err("png.ihdr_missing", "no complete 13-byte IHDR; decode aborted"));
        return img;
    };
    let be32 = |at: usize| u32::from_be_bytes([ihdr[at], ihdr[at + 1], ihdr[at + 2], ihdr[at + 3]]);
    img.width = be32(0);
    img.height = be32(4);
    img.depth = ihdr[8];
    img.color_type = ihdr[9];
    let (compression, filter_method, interlace) = (ihdr[10], ihdr[11], ihdr[12]);
    if img.width == 0 || img.height == 0 {
        img.issues.push(err("png.ihdr_dims", "zero width/height; nothing to decode"));
        return img;
    }
    let Some(channels) = (match img.color_type {
        0 => Some(1u8), 2 => Some(3), 3 => Some(1), 4 => Some(2), 6 => Some(4), _ => None,
    }) else {
        img.issues.push(err("png.ihdr_color", format!("undefined color type {}", img.color_type)));
        return img;
    };
    img.channels = channels;
    let depth_ok = match img.color_type {
        0 => matches!(img.depth, 1 | 2 | 4 | 8 | 16),
        2 | 4 | 6 => matches!(img.depth, 8 | 16),
        3 => matches!(img.depth, 1 | 2 | 4 | 8),
        _ => false,
    };
    if !depth_ok {
        img.issues.push(err("png.ihdr_combo", format!("bit depth {} not allowed for color type {} (decoding best-effort)", img.depth, img.color_type)));
    }
    if compression != 0 {
        img.issues.push(err("png.ihdr_compression", format!("compression method {compression} (only 0 defined; attempting zlib)")));
    }
    if filter_method != 0 {
        img.issues.push(err("png.ihdr_filter", format!("filter method {filter_method} (only 0 defined; attempting adaptive filters)")));
    }
    let interlaced = match interlace {
        0 => false,
        1 => true,
        _ => {
            img.issues.push(err("png.ihdr_interlace", format!("interlace {interlace} undefined; treating as none")));
            false
        }
    };
    img.interlace = interlaced;
    img.palette = plte.map(|p| p.to_vec());
    img.trns = trns.map(|t| t.to_vec());
    if img.color_type == 3 && img.palette.is_none() {
        img.issues.push(err("png.plte_missing", "palette color type without PLTE"));
    }

    // Inflate the concatenated IDAT stream.
    let mut stream: Vec<u8> = Vec::new();
    for d in &idats {
        stream.extend_from_slice(d);
    }
    let inf = tolerant_inflate(&stream, limits);
    img.issues.extend(inf.issues.iter().cloned());
    if !inf.complete {
        img.partial = true;
    }

    // Layout: one full-image "pass" or the Adam7 passes.
    let Some(full_rb) = row_bytes(img.width, channels, img.depth) else {
        img.issues.push(err("png.rowbytes", "row byte count overflow"));
        return img;
    };
    let passes: Vec<Pass> = if interlaced {
        adam7_passes(img.width, img.height)
    } else {
        vec![Pass { xstart: 0, ystart: 0, xstep: 1, ystep: 1, width: img.width, height: img.height }]
    };
    let Some(total) = full_rb.checked_mul(u64::from(img.height)) else {
        img.issues.push(err("png.rowbytes", "sample buffer size overflow"));
        return img;
    };
    if let Err(e) = limits.check_alloc(total) {
        img.issues.push(e.into());
        return img;
    }
    let mut samples = Vec::new();
    if samples.try_reserve_exact(total as usize).is_err() {
        img.issues.push(err("png.alloc", "sample buffer allocation failed"));
        return img;
    }
    samples.resize(total as usize, 0u8);
    // Row completeness: a row is complete when every pass covering it
    // delivered its row (≤7 passes, so u8 counters). Guard the per-row
    // bookkeeping allocation too (hostile heights).
    if let Err(e) = limits.check_alloc(u64::from(img.height).saturating_mul(3)) {
        img.issues.push(e.into());
        return img;
    }
    let mut needed = vec![0u8; img.height as usize];
    for p in &passes {
        let mut y = p.ystart;
        while y < img.height {
            needed[y as usize] += 1;
            y += p.ystep;
        }
    }
    let mut got = vec![0u8; img.height as usize];
    let bpp = usize::from(((u16::from(channels) * u16::from(img.depth)).div_ceil(8)).max(1));
    let bytes_per_pixel = bpp; // byte-aligned pixels for depth >= 8
    let mut pos: usize = 0;
    let mut stopped = false;
    for p in &passes {
        let Some(prb) = row_bytes(p.width, channels, img.depth) else { continue };
        let prb = prb as usize;
        let mut prev = vec![0u8; prb];
        for py in 0..p.height {
            if stopped {
                break;
            }
            if pos.checked_add(1 + prb).map(|e| e > inf.data.len()).unwrap_or(true) {
                img.issues.push(err("png.scanlines_truncated", format!("filtered data ends at byte {pos}; remaining rows zero-filled")));
                img.partial = true;
                stopped = true;
                break;
            }
            let filter = inf.data[pos];
            pos += 1;
            if filter > 4 {
                img.issues.push(err("png.filter_type", format!("invalid filter type {filter} on pass row {py}; treated as None")));
            }
            let mut cur = inf.data[pos..pos + prb].to_vec();
            pos += prb;
            unfilter_row(filter, &mut cur, &prev, bpp);
            // Scatter into the full image.
            let y = p.ystart + py * p.ystep;
            if img.depth >= 8 {
                for x in 0..p.width {
                    let fx = p.xstart + x * p.xstep;
                    let src = x as usize * bytes_per_pixel;
                    let dst = (y as usize * full_rb as usize) + fx as usize * bytes_per_pixel;
                    if let (Some(s), Some(d)) = (cur.get(src..src + bytes_per_pixel), samples.get_mut(dst..dst + bytes_per_pixel)) {
                        d.copy_from_slice(s);
                    }
                }
            } else {
                for x in 0..p.width {
                    let fx = p.xstart + x * p.xstep;
                    let v = get_packed(&cur, x as usize * img.depth as usize, img.depth);
                    let row = &mut samples[y as usize * full_rb as usize..(y as usize + 1) * full_rb as usize];
                    set_packed(row, fx as usize * img.depth as usize, img.depth, v);
                }
            }
            got[y as usize] += 1;
            prev = cur;
        }
    }
    if !stopped && pos < inf.data.len() {
        img.issues.push(Issue::new(Severity::Warning, "png.scanlines_trailing", format!("{} inflated byte(s) beyond the expected scanline layout", inf.data.len() - pos)));
    }
    img.row_complete = needed.iter().zip(&got).map(|(n, g)| g >= n).collect();
    if img.row_complete.iter().any(|c| !c) {
        img.partial = true;
    }
    img.samples = samples;
    img.ok = true;
    img
}

// ---------------------------------------------------------------------------
// RGBA8 conversion + preview
// ---------------------------------------------------------------------------

/// Native sample value at (x, y, channel) — full precision (u16 for 16-bit).
pub(crate) fn sample_at(img: &DecodedPng, x: u32, y: u32, chan: u8) -> u16 {
    let rb = row_bytes(img.width, img.channels, img.depth).unwrap_or(0) as usize;
    let row = img.samples.get(y as usize * rb..(y as usize + 1) * rb).unwrap_or(&[]);
    if img.depth == 16 {
        let off = (x as usize * img.channels as usize + chan as usize) * 2;
        match row.get(off..off + 2) {
            Some(b) => u16::from_be_bytes([b[0], b[1]]),
            None => 0,
        }
    } else if img.depth == 8 {
        let off = x as usize * img.channels as usize + chan as usize;
        u16::from(row.get(off).copied().unwrap_or(0))
    } else {
        let off = (x as usize * img.channels as usize + chan as usize) * img.depth as usize;
        u16::from(get_packed(row, off, img.depth))
    }
}

/// Scale a native sample to 8-bit preview precision.
pub(crate) fn scale8(v: u16, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        d => {
            let max = (1u32 << d) - 1;
            ((u32::from(v) * 255) / max) as u8
        }
    }
}

/// Convert decoded samples to RGBA8 for display. Incomplete rows become
/// transparent black (F013 partial-render contract). Palette/tRNS forms
/// per PNG §11.3/§11.4; 16-bit previews keep the high byte (flagged once).
pub fn to_rgba8(img: &DecodedPng, issues: &mut Vec<Issue>) -> Vec<u8> {
    let n = (u64::from(img.width) * u64::from(img.height)).saturating_mul(4) as usize;
    let mut rgba = vec![0u8; n];
    if img.depth == 16 {
        issues.push(Issue::new(Severity::Info, "png.preview_depth", "16-bit samples shown at 8-bit preview precision (high byte); editing/export keep full depth"));
    }
    let trns_gray: Option<u16> = img.trns.as_ref().filter(|t| t.len() >= 2).map(|t| u16::from_be_bytes([t[0], t[1]]));
    let trns_rgb: Option<[u16; 3]> = img.trns.as_ref().filter(|t| t.len() >= 6).map(|t| {
        [u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]]), u16::from_be_bytes([t[4], t[5]])]
    });
    let mut bad_index = false;
    for y in 0..img.height {
        let complete = img.row_complete.get(y as usize).copied().unwrap_or(false);
        for x in 0..img.width {
            let off = (y as usize * img.width as usize + x as usize) * 4;
            let Some(px) = rgba.get_mut(off..off + 4) else { continue };
            if !complete {
                continue; // transparent black zero-fill
            }
            let (r, g, b, a) = match img.color_type {
                0 => {
                    let v = sample_at(img, x, y, 0);
                    let g8 = scale8(v, img.depth);
                    let a = if trns_gray == Some(v) { 0 } else { 255 };
                    (g8, g8, g8, a)
                }
                2 => {
                    let (rv, gv, bv) = (sample_at(img, x, y, 0), sample_at(img, x, y, 1), sample_at(img, x, y, 2));
                    let a = if trns_rgb == Some([rv, gv, bv]) { 0 } else { 255 };
                    (scale8(rv, img.depth), scale8(gv, img.depth), scale8(bv, img.depth), a)
                }
                3 => {
                    let idx = sample_at(img, x, y, 0) as usize;
                    let pal = img.palette.as_deref().unwrap_or(&[]);
                    let (r, g, b) = match pal.get(idx * 3..idx * 3 + 3) {
                        Some(e) => (e[0], e[1], e[2]),
                        None => {
                            bad_index = true;
                            (0, 0, 0)
                        }
                    };
                    let a = img.trns.as_ref().and_then(|t| t.get(idx)).copied().unwrap_or(255);
                    (r, g, b, a)
                }
                4 => {
                    let (v, av) = (sample_at(img, x, y, 0), sample_at(img, x, y, 1));
                    let g8 = scale8(v, img.depth);
                    (g8, g8, g8, scale8(av, img.depth))
                }
                6 => {
                    (scale8(sample_at(img, x, y, 0), img.depth), scale8(sample_at(img, x, y, 1), img.depth),
                     scale8(sample_at(img, x, y, 2), img.depth), scale8(sample_at(img, x, y, 3), img.depth))
                }
                _ => (0, 0, 0, 0),
            };
            px.copy_from_slice(&[r, g, b, a]);
        }
    }
    if bad_index {
        issues.push(err("png.palette_index", "palette index beyond PLTE entries; affected pixels shown black"));
    }
    rgba
}

/// Best-effort preview for the PNG adapter (F013 contract: partial renders,
/// issues, preview-only clamping to `lim`).
pub fn preview_png(bytes: &[u8], lim: &PreviewLimits) -> PreviewOutcome {
    let limits = Limits::default();
    let img = decode_png(bytes, &limits);
    let mut issues = img.issues.clone();
    if !img.ok {
        return PreviewOutcome::failed(issues);
    }
    let out_bytes = u64::from(img.width).saturating_mul(u64::from(img.height)).saturating_mul(4);
    if let Err(e) = limits.check_alloc(out_bytes) {
        issues.push(e.into());
        return PreviewOutcome::failed(issues);
    }
    let rgba = to_rgba8(&img, &mut issues);
    // Full-size image, then deterministic preview-only downscale to `lim`.
    let full = PreviewImage { width: img.width, height: img.height, rgba };
    let image = match full.downscaled(lim) {
        Ok(i) => i,
        Err(e) => {
            issues.push(err("png.preview", e.to_string()));
            return PreviewOutcome::failed(issues);
        }
    };
    if img.partial {
        PreviewOutcome::partial(image, issues)
    } else {
        PreviewOutcome { image: Some(image), partial: false, issues }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::fixture::{chunk, ihdr_data, palette_png, scanlines_2x2_rgb, valid_png, zlib_stream, SIGNATURE};
    use crate::png::parse::{parse_png, PngAdapter};
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::document::Document;
    use rasterweave_core::ops::Editor;
    use rasterweave_core::validation::RecalcPolicy;
    use std::sync::Arc;

    fn png(ihdr: Vec<u8>, extra: &[(&[u8; 4], Vec<u8>)], filtered: &[u8]) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        out.extend_from_slice(&chunk(b"IHDR", &ihdr));
        for (ty, data) in extra {
            out.extend_from_slice(&chunk(ty, data));
        }
        out.extend_from_slice(&chunk(b"IDAT", &zlib_stream(filtered, 6)));
        out.extend_from_slice(&chunk(b"IEND", &[]));
        out
    }

    // Independent test-side filter *encoder* (own Paeth copy).
    fn paeth_ref(a: u8, b: u8, c: u8) -> u8 {
        let p = a as i32 + b as i32 - c as i32;
        let (pa, pb, pc) = ((p - a as i32).abs(), (p - b as i32).abs(), (p - c as i32).abs());
        if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
    }
    fn encode_filter(f: u8, row: &[u8], prev: &[u8], bpp: usize) -> Vec<u8> {
        let mut out = vec![f];
        for i in 0..row.len() {
            let a = if i >= bpp { row[i - bpp] } else { 0 };
            let b = prev.get(i).copied().unwrap_or(0);
            let c = if i >= bpp { prev.get(i - bpp).copied().unwrap_or(0) } else { 0 };
            let pred = match f { 1 => a, 2 => b, 3 => ((a as u16 + b as u16) / 2) as u8, 4 => paeth_ref(a, b, c), _ => 0 };
            out.push(row[i].wrapping_sub(pred));
        }
        out
    }

    #[test]
    fn inflate_matches_flate2_all_levels() {
        let mut big = Vec::new();
        for i in 0..5000u32 {
            big.extend_from_slice(format!("row {i}: the quick brown fox jumps\n").as_bytes());
        }
        let cases: Vec<&[u8]> = vec![b"", b"a", b"abcabcabcabc", &big, &[0u8; 100_000]];
        for data in cases {
            for level in [0u32, 1, 6, 9] {
                let stream = zlib_stream(data, level);
                let out = tolerant_inflate(&stream, &Limits::default());
                assert!(out.complete, "level {level}: {:?}", out.issues);
                assert!(out.issues.is_empty(), "level {level}: {:?}", out.issues);
                assert_eq!(out.data, data, "level {level}");
                // flate2 oracle agreement.
                let mut oracle = Vec::new();
                {
                    use flate2::read::ZlibDecoder;
                    use std::io::Read;
                    ZlibDecoder::new(&stream[..]).read_to_end(&mut oracle).unwrap();
                }
                assert_eq!(out.data, oracle);
            }
        }
    }

    #[test]
    fn inflate_truncation_yields_prefix() {
        let data: Vec<u8> = (0..2000u32).map(|i| (i % 251) as u8).collect();
        let stream = zlib_stream(&data, 6);
        for n in 0..stream.len() {
            let out = tolerant_inflate(&stream[..n], &Limits::default());
            assert!(data.starts_with(&out.data), "truncation {n}: output is not a prefix");
            assert!(!out.complete || n == stream.len());
        }
        let full = tolerant_inflate(&stream, &Limits::default());
        assert!(full.complete);
        assert_eq!(full.data, data);
    }

    #[test]
    fn inflate_garbage_and_caps_total() {
        // Garbage with a valid zlib header: never panics.
        let mut state = 0x1234_5678_9ABC_DEF0u64;
        for len in [2usize, 3, 9, 64, 513] {
            let mut g = vec![0x78, 0x9C];
            for _ in 2..len {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                g.push((state >> 33) as u8);
            }
            let out = tolerant_inflate(&g, &Limits::default());
            assert!(out.data.len() <= 512 << 20);
        }
        // Output cap.
        let stream = zlib_stream(&vec![0xABu8; 300], 0);
        let limits = Limits { max_inflate: 10, ..Limits::default() };
        let out = tolerant_inflate(&stream, &limits);
        assert!(out.data.len() <= 10);
        assert!(!out.complete);
        assert!(out.issues.iter().any(|i| i.code.contains("inflate") || i.code.contains("limit")), "{:?}", out.issues);
        // Adler mismatch detected; data still complete.
        let mut bad = zlib_stream(b"hello", 6);
        let n = bad.len();
        bad[n - 1] ^= 0xFF;
        let out = tolerant_inflate(&bad, &Limits::default());
        assert!(out.complete);
        assert_eq!(out.data, b"hello");
        assert!(out.issues.iter().any(|i| i.code == "png.adler_mismatch"));
        // Wrong method: no decode.
        let mut m = zlib_stream(b"hello", 6);
        m[0] = (m[0] & 0xF0) | 7;
        assert!(tolerant_inflate(&m, &Limits::default()).data.is_empty());
    }

    #[test]
    fn all_five_filters_roundtrip() {
        // 5x4 RGB8 image; row r uses filter r % 5.
        let (w, h) = (5u32, 4u32);
        let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i * 7 % 256) as u8).collect();
        let rb = (w * 3) as usize;
        let mut filtered = Vec::new();
        let mut prev = vec![0u8; rb];
        for y in 0..h as usize {
            let row = &pixels[y * rb..(y + 1) * rb];
            filtered.extend_from_slice(&encode_filter((y % 5) as u8, row, &prev, 3));
            prev = row.to_vec();
        }
        let bytes = png(ihdr_data(w, h, 8, 2, 0, 0, 0), &[], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        assert!(img.issues.is_empty(), "{:?}", img.issues);
        assert_eq!(img.samples, pixels);
        // Invalid filter type 7: flagged, treated as None.
        let mut bad = filtered.clone();
        bad[0] = 7;
        let bytes = png(ihdr_data(w, h, 8, 2, 0, 0, 0), &[], &bad);
        let img = decode_png(&bytes, &Limits::default());
        assert!(img.ok);
        assert!(img.issues.iter().any(|i| i.code == "png.filter_type"));
    }

    #[test]
    fn preview_rgb8_exact() {
        let out = preview_png(&valid_png(), &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial, "{:?}", out.issues);
        let im = out.image.unwrap();
        assert_eq!((im.width, im.height), (2, 2));
        // pixels (1,2,3) (4,5,6) / (7,8,9) (10,11,12), alpha 255
        let mut expect = Vec::new();
        for p in [1u8, 4, 7, 10] {
            expect.extend_from_slice(&[p, p + 1, p + 2, 255]);
        }
        assert_eq!(im.rgba, expect);
    }

    #[test]
    fn preview_palette_trns() {
        let out = preview_png(&palette_png(), &PreviewLimits::default());
        assert!(out.succeeded(), "{:?}", out.issues);
        assert!(!out.partial);
        let im = out.image.unwrap();
        assert_eq!(im.rgba, vec![
            10, 20, 30, 128,  40, 50, 60, 255,
            70, 80, 90, 255,  10, 20, 30, 128,
        ]);
    }

    #[test]
    fn gray_subbyte_and_trns() {
        // 4x1 gray2: samples 0,1,2,3 → scaled 0,85,170,255; tRNS gray=2.
        let filtered = vec![0, 0b00_01_10_11];
        let bytes = png(ihdr_data(4, 1, 2, 0, 0, 0, 0), &[(b"tRNS", vec![0, 2])], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        let mut issues = Vec::new();
        let rgba = to_rgba8(&img, &mut issues);
        assert_eq!(rgba, vec![0, 0, 0, 255, 85, 85, 85, 255, 170, 170, 170, 0, 255, 255, 255, 255]);
        // 4x1 gray4 with tRNS.
        let filtered = vec![0, 0x01, 0x23];
        let bytes = png(ihdr_data(4, 1, 4, 0, 0, 0, 0), &[(b"tRNS", vec![0, 3])], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        let mut issues = Vec::new();
        let rgba = to_rgba8(&img, &mut issues);
        assert_eq!(rgba[0..4], [0, 0, 0, 255]);
        assert_eq!(rgba[4..8], [17, 17, 17, 255]);
        assert_eq!(rgba[8..12], [34, 34, 34, 255]);
        assert_eq!(rgba[12..16], [51, 51, 51, 0]);
    }

    #[test]
    fn gray16_and_rgb_trns() {
        // 2x1 gray16: 0x1234, 0x5678; tRNS 0x1234 → first transparent.
        let filtered = vec![0, 0x12, 0x34, 0x56, 0x78];
        let bytes = png(ihdr_data(2, 1, 16, 0, 0, 0, 0), &[(b"tRNS", vec![0x12, 0x34])], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        let mut issues = Vec::new();
        let rgba = to_rgba8(&img, &mut issues);
        assert_eq!(rgba, vec![0x12, 0x12, 0x12, 0, 0x56, 0x56, 0x56, 255]);
        assert!(issues.iter().any(|i| i.code == "png.preview_depth"));
        // RGB8 tRNS exact match.
        let filtered = vec![0, 1, 2, 3, 4, 5, 6];
        let bytes = png(ihdr_data(2, 1, 8, 2, 0, 0, 0), &[(b"tRNS", vec![0, 1, 0, 2, 0, 3])], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        let mut issues = Vec::new();
        let rgba = to_rgba8(&img, &mut issues);
        assert_eq!(rgba, vec![1, 2, 3, 0, 4, 5, 6, 255]);
    }

    #[test]
    fn adam7_layout_and_roundtrip() {
        // Pass layout for 2x2: passes 1, 6, 7 non-empty.
        let p = adam7_passes(2, 2);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].width, p[0].height), (1, 1));
        assert_eq!((p[1].xstart, p[1].ystart), (1, 0));
        assert_eq!((p[2].xstart, p[2].ystart), (0, 1));
        // 8x8 RGB8 interlaced round-trip via an independent test encoder.
        let (w, h) = (8u32, 8u32);
        let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i * 13 % 256) as u8).collect();
        let rb = (w * 3) as usize;
        let mut filtered = Vec::new();
        for pass in adam7_passes(w, h) {
            let prb = pass.width as usize * 3;
            let mut prev = vec![0u8; prb];
            for py in 0..pass.height {
                let mut row = Vec::with_capacity(prb);
                for px in 0..pass.width {
                    let fx = (pass.xstart + px * pass.xstep) as usize;
                    let fy = (pass.ystart + py * pass.ystep) as usize;
                    row.extend_from_slice(&pixels[fy * rb + fx * 3..fy * rb + fx * 3 + 3]);
                }
                filtered.extend_from_slice(&encode_filter(0, &row, &prev, 3));
                prev = row;
            }
        }
        let bytes = png(ihdr_data(w, h, 8, 2, 0, 0, 1), &[], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        assert_eq!(img.samples, pixels);
        // Interlaced sub-byte: 8x8 gray1, all pixels alternating.
        let mut full = vec![0u8; 8];
        for y in 0..8usize {
            for x in 0..8usize {
                if (x + y) % 2 == 0 {
                    full[y] |= 0x80 >> x;
                }
            }
        }
        let mut filtered = Vec::new();
        for pass in adam7_passes(8, 8) {
            let prb = (pass.width as usize + 7) / 8;
            for py in 0..pass.height {
                let mut row = vec![0u8; prb];
                for px in 0..pass.width {
                    let fx = (pass.xstart + px * pass.xstep) as usize;
                    let fy = (pass.ystart + py * pass.ystep) as usize;
                    let v = (full[fy] >> (7 - fx)) & 1;
                    row[px as usize / 8] |= v << (7 - (px as usize % 8));
                }
                filtered.push(0);
                filtered.extend_from_slice(&row);
            }
        }
        let bytes = png(ihdr_data(8, 8, 1, 0, 0, 0, 1), &[], &filtered);
        let img = decode_png(&bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        assert_eq!(img.samples, full);
    }

    #[test]
    fn partial_render_transparent_rows() {
        // 8x8 RGB8 gradient, IDAT stream cut in half.
        let (w, h) = (8u32, 8u32);
        let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i % 256) as u8).collect();
        let rb = (w * 3) as usize;
        let mut filtered = Vec::new();
        let mut prev = vec![0u8; rb];
        for y in 0..h as usize {
            let row = &pixels[y * rb..(y + 1) * rb];
            filtered.extend_from_slice(&encode_filter(2, row, &prev, 3));
            prev = row.to_vec();
        }
        // Case A: complete zlib stream carrying only the first 4 rows.
        let stream = zlib_stream(&filtered[..4 * (rb + 1)], 6);
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(w, h, 8, 2, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IDAT", &stream));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = preview_png(&bytes, &PreviewLimits::default());
        assert!(out.succeeded());
        assert!(out.partial);
        assert!(out.issues.iter().any(|i| i.code == "png.scanlines_truncated"), "{:?}", out.issues);
        let im = out.image.unwrap();
        // First row decoded correctly; last row transparent black.
        assert_eq!(&im.rgba[0..4], &[0, 1, 2, 255]);
        let last = (7 * 8 + 7) * 4;
        assert_eq!(&im.rgba[last..last + 4], &[0, 0, 0, 0]);
        // Case B: stream cut mid-deflate — total, and partial when renderable.
        let full = zlib_stream(&filtered, 6);
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(w, h, 8, 2, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IDAT", &full[..full.len() / 2]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = preview_png(&bytes, &PreviewLimits::default());
        if let Some(im) = out.image {
            assert!(out.partial);
            assert_eq!(im.rgba.len(), (w * h * 4) as usize);
        }
    }

    #[test]
    fn hostile_dims_and_garbage_total() {
        // 65535x65535 RGB8: sample buffer ~12.9 GiB > max_alloc → failed, no OOM.
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(65535, 65535, 8, 2, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&[0; 16], 6)));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = preview_png(&bytes, &PreviewLimits::default());
        assert!(!out.succeeded());
        assert!(out.issues.iter().any(|i| i.code.contains("alloc") || i.code.contains("limit")), "{:?}", out.issues);
        // Garbage never panics.
        let mut state = 0xDEAD_BEEF_1234_5678u64;
        for len in [0usize, 1, 8, 33, 129, 1024] {
            let mut g = Vec::new();
            for _ in 0..len {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                g.push((state >> 33) as u8);
            }
            let _ = preview_png(&g, &PreviewLimits::default());
            let _ = decode_png(&g, &Limits::default());
        }
        // Every truncation of a valid file is total.
        let good = valid_png();
        for n in 0..good.len() {
            let _ = preview_png(&good[..n], &PreviewLimits::default());
        }
    }

    #[test]
    fn preview_clamping_and_adapter_hook() {
        // Adapter preview goes through the same path (Document-based).
        let bytes = valid_png();
        let doc = Document::from_vec(bytes.clone());
        let out = PngAdapter.preview(&doc, &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial);
        // Tiny caps force a downscale (preview-only clamping).
        let lim = PreviewLimits { max_side: 1, max_pixels: 1, max_output_bytes: 4 };
        let out = preview_png(&bytes, &lim);
        assert!(out.succeeded());
        let im = out.image.unwrap();
        assert_eq!((im.width, im.height), (1, 1));
        assert_eq!(im.rgba.len(), 4);
        // Document bytes untouched by preview.
        assert_eq!(doc.materialize().unwrap(), bytes);
    }

    #[test]
    fn adler_recalculate_policy_now_works() {
        let bytes = valid_png();
        // Corrupt the stored Adler-32 (last 4 bytes of the IDAT payload).
        let out0 = parse_png(&bytes, &Limits::default());
        let rasterweave_core::tree::PathTarget::Field(nid, fi) = out0.tree.resolve_path("png/IDAT[0]/adler32").unwrap() else { panic!() };
        let span = out0.tree.node(nid).unwrap().fields[fi].span;
        let mut bad = bytes.clone();
        let at = span.start as usize;
        bad[at] ^= 0xFF;
        let out = parse_png(&bad, &Limits::default());
        let mut ed = Editor::new(Arc::from(bad.clone())).with_tree(out.tree);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Recalculate);
        let exported = PngAdapter.serialize(&ed).unwrap();
        assert_eq!(&exported[at..at + 4], &bytes[at..at + 4], "recalc restores the true Adler-32");
        assert_eq!(ed.materialize().unwrap(), bad, "document untouched");
        // Incomplete stream: clear policy error, never a guessed value.
        let mut cut = bytes.clone();
        let idat_len = u32::from_be_bytes([cut[33], cut[34], cut[35], cut[36]]) as usize;
        cut.truncate(33 + 8 + idat_len / 2); // mid-IDAT (no IEND either)
        let out = parse_png(&cut, &Limits::default());
        let mut ed = Editor::new(Arc::from(cut.clone())).with_tree(out.tree);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Recalculate);
        // Truncated IDAT → no adler field → policy has nothing to locate → noop.
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), cut);
    }

    #[test]
    fn decode_matches_parse_tree_ihdr() {
        // Cross-check: decode dimensions agree with the structural parse.
        let bytes = valid_png();
        let out = parse_png(&bytes, &Limits::default());
        let img = decode_png(&bytes, &Limits::default());
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        assert_eq!((img.width, img.height, img.channels, img.depth), (2, 2, 3, 8));
        let want: Vec<u8> = scanlines_2x2_rgb().chunks(7).flat_map(|r| r[1..].to_vec()).collect();
        assert_eq!(img.samples, want);
    }

    /// Differential oracle: our samples vs the `png` crate on valid files
    /// (feature `oracle-png`; D003 — oracle never gates editing).
    #[cfg(feature = "oracle-png")]
    #[test]
    fn oracle_png_crate_agreement() {
        let mut cases: Vec<Vec<u8>> = vec![valid_png(), palette_png()];
        // gray16 + interlaced rgb8 + gray4
        let filtered = vec![0, 0x12, 0x34, 0x56, 0x78];
        cases.push(png(ihdr_data(2, 1, 16, 0, 0, 0, 0), &[], &filtered));
        let (w, h) = (9u32, 7u32);
        let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i * 11 % 256) as u8).collect();
        let rb = (w * 3) as usize;
        let mut filtered = Vec::new();
        for pass in adam7_passes(w, h) {
            let prb = pass.width as usize * 3;
            let mut prev = vec![0u8; prb];
            for py in 0..pass.height {
                let mut row = Vec::with_capacity(prb);
                for px in 0..pass.width {
                    let fx = (pass.xstart + px * pass.xstep) as usize;
                    let fy = (pass.ystart + py * pass.ystep) as usize;
                    row.extend_from_slice(&pixels[fy * rb + fx * 3..fy * rb + fx * 3 + 3]);
                }
                filtered.extend_from_slice(&encode_filter(4, &row, &prev, 3));
                prev = row;
            }
        }
        cases.push(png(ihdr_data(w, h, 8, 2, 0, 0, 1), &[], &filtered));
        for bytes in cases {
            let img = decode_png(&bytes, &Limits::default());
            assert!(img.ok && !img.partial, "{:?}", img.issues);
            let decoder = ::png::Decoder::new(std::io::Cursor::new(&bytes));
            let mut reader = decoder.read_info().unwrap();
            let mut buf = vec![0u8; reader.output_buffer_size().expect("output buffer size")];
            let info = reader.next_frame(&mut buf).unwrap();
            buf.truncate(info.buffer_size());
            assert_eq!(img.samples, buf, "oracle disagreement");
        }
    }
}
