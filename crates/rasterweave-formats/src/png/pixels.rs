//! PNG pixel/sample and palette editing + IDAT re-encode (F020; inventory
//! P26/P27; TASK categories J/K; W3C PNG §9/§10/§13).
//!
//! Layers:
//! - **Native sample access** ([`get_sample`], [`set_sample`], [`get_pixel`],
//!   [`set_pixel`]): exact 1/2/4/8/16-bit samples, packed sub-byte forms,
//!   palette indexes, no conversion — edits are lossless by construction.
//! - **Palette structures** ([`set_palette_entry`], [`set_palette_alpha`]):
//!   PLTE RGB entries and palette-form tRNS alphas through the op-log.
//! - **RGBA8 convenience** ([`rgba8`], [`set_rgba8`]): display-oriented
//!   projection; conversions that cannot represent the requested value
//!   exactly require [`Fidelity::AllowLossy`] and report `lossy = true`
//!   (TASK 3.5 explicit lossy/lossless choice).
//! - **Re-encode** ([`encode_stream`], [`edit_pixels`], [`reencode`]):
//!   chosen per-row filter strategy (fixed / adaptive / explicit) and zlib
//!   level, Adam7 layout preserved, IDAT run replaced by one generated
//!   chunk via a single `RawReplace` (one undo step). The tree is re-parsed
//!   afterwards, so structure editing continues on fresh spans.
//!
//! Decoding never gates raw/structural editing; pixel editing does need a
//! complete decode and refuses partial images rather than fabricating rows.
//! Encoding uses flate2 (rust_backend) for zlib output only (D020).

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, PathTarget, StructureTree};
use rasterweave_core::validation::Issue;

use crate::png::decode::{self, DecodedPng, Pass};
use crate::png::idat;
use crate::png::parse::parse_png;

/// Pixel-editing failures. All are reported, never panics.
#[derive(Debug, thiserror::Error)]
pub enum PixelError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error("image is not decodable: {0}")]
    NotDecodable(String),
    #[error("decode is incomplete ({done}/{total} rows); refusing to re-encode fabricated rows")]
    IncompleteDecode { done: usize, total: usize },
    #[error("pixel ({x},{y}) is outside {width}x{height}")]
    OutOfBounds { x: u32, y: u32, width: u32, height: u32 },
    #[error("channel {channel} out of range (image has {channels})")]
    NoSuchChannel { channel: u8, channels: u8 },
    #[error("pixel needs {expected} samples, got {got}")]
    WrongSampleCount { expected: u8, got: usize },
    #[error("sample value {value} exceeds {max} for {depth}-bit samples")]
    SampleOutOfRange { value: u16, max: u16, depth: u8 },
    #[error("palette index {index} out of range ({entries} entries)")]
    PaletteIndexOutOfRange { index: u16, entries: usize },
    #[error("palette entry {index} not found (PLTE has {entries} entries)")]
    PaletteEntryNotFound { index: usize, entries: usize },
    #[error("{what} needs an explicit lossy edit (Fidelity::AllowLossy)")]
    LossyNotAllowed { what: String },
    #[error("unsupported for this image: {0}")]
    Unsupported(String),
    #[error("invalid zlib compression level {0} (expected 0..=9)")]
    InvalidZlibLevel(u8),
    #[error("invalid PNG filter type {0} (expected 0..=4)")]
    InvalidFilter(u8),
    #[error("per-row filter list has {got} entries but the image needs {expected}")]
    FilterRowCount { expected: usize, got: usize },
    #[error("filtered row {row} out of range ({rows} rows)")]
    RowOutOfRange { row: usize, rows: usize },
    #[error("residual byte range {offset}+{requested} exceeds the row's {available} residual bytes")]
    ResidualOutOfRange { offset: usize, requested: usize, available: usize },
    #[error("inflated stream is {got} bytes but the scanline layout needs {expected}")]
    ShortFilteredStream { got: usize, expected: usize },
    #[error("zlib encoding failed: {0}")]
    Encode(String),
}

/// Whether a convenience conversion may discard information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fidelity {
    /// Refuse any edit that is not exactly representable (default-safe).
    LosslessOnly,
    /// Allow quantisation / channel conversion; the result reports `lossy`.
    AllowLossy,
}

/// Result of one convenience pixel edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelEdit {
    /// True when the requested RGBA8 value could not be represented exactly.
    pub lossy: bool,
}

// ---------------------------------------------------------------------------
// Native sample access (P26)
// ---------------------------------------------------------------------------

fn check_coords(img: &DecodedPng, x: u32, y: u32) -> Result<(), PixelError> {
    if x >= img.width || y >= img.height {
        return Err(PixelError::OutOfBounds { x, y, width: img.width, height: img.height });
    }
    if !img.ok {
        return Err(PixelError::NotDecodable(
            img.issues.first().map(|i| i.message.clone()).unwrap_or_else(|| "decode failed".into()),
        ));
    }
    Ok(())
}

fn max_sample(depth: u8) -> u16 {
    match depth {
        16 => u16::MAX,
        d => (1u16 << d) - 1,
    }
}

/// Native sample (channel `channel`) at (x, y): full precision, palette
/// indexes included (color type 3, channel 0).
pub fn get_sample(img: &DecodedPng, x: u32, y: u32, channel: u8) -> Result<u16, PixelError> {
    check_coords(img, x, y)?;
    if channel >= img.channels {
        return Err(PixelError::NoSuchChannel { channel, channels: img.channels });
    }
    Ok(decode::sample_at(img, x, y, channel))
}

/// Set one native sample (lossless; value must fit the bit depth).
pub fn set_sample(img: &mut DecodedPng, x: u32, y: u32, channel: u8, value: u16) -> Result<(), PixelError> {
    check_coords(img, x, y)?;
    if channel >= img.channels {
        return Err(PixelError::NoSuchChannel { channel, channels: img.channels });
    }
    let max = max_sample(img.depth);
    if value > max {
        return Err(PixelError::SampleOutOfRange { value, max, depth: img.depth });
    }
    set_sample_unchecked(img, x, y, channel, value);
    Ok(())
}

/// Write without range checks (caller validated coordinates/value).
fn set_sample_unchecked(img: &mut DecodedPng, x: u32, y: u32, channel: u8, value: u16) {
    let rb = decode::row_bytes(img.width, img.channels, img.depth).unwrap_or(0) as usize;
    let row_off = y as usize * rb;
    let row_end = row_off + rb;
    let Some(row) = img.samples.get_mut(row_off..row_end) else { return };
    match img.depth {
        16 => {
            let off = (x as usize * img.channels as usize + channel as usize) * 2;
            if let Some(s) = row.get_mut(off..off + 2) {
                s.copy_from_slice(&value.to_be_bytes());
            }
        }
        8 => {
            let off = x as usize * img.channels as usize + channel as usize;
            if let Some(s) = row.get_mut(off) {
                *s = value as u8;
            }
        }
        d => {
            let bit_off = (x as usize * img.channels as usize + channel as usize) * d as usize;
            decode::set_packed(row, bit_off, d, value as u8);
        }
    }
}

/// All native samples of one pixel, channel order per color type.
pub fn get_pixel(img: &DecodedPng, x: u32, y: u32) -> Result<Vec<u16>, PixelError> {
    check_coords(img, x, y)?;
    Ok((0..img.channels).map(|c| decode::sample_at(img, x, y, c)).collect())
}

/// Set all native samples of one pixel. Values are validated before any
/// byte is written, so a failed call leaves the image unchanged.
pub fn set_pixel(img: &mut DecodedPng, x: u32, y: u32, samples: &[u16]) -> Result<(), PixelError> {
    check_coords(img, x, y)?;
    if samples.len() != img.channels as usize {
        return Err(PixelError::WrongSampleCount { expected: img.channels, got: samples.len() });
    }
    let max = max_sample(img.depth);
    for &v in samples {
        if v > max {
            return Err(PixelError::SampleOutOfRange { value: v, max, depth: img.depth });
        }
    }
    for (i, &v) in samples.iter().enumerate() {
        set_sample_unchecked(img, x, y, i as u8, v);
    }
    Ok(())
}

/// Set a palette index (color type 3 only); index must name an existing
/// PLTE entry. The index plane is edited exactly (no colour conversion).
pub fn set_palette_index(img: &mut DecodedPng, x: u32, y: u32, index: u16) -> Result<(), PixelError> {
    check_coords(img, x, y)?;
    if img.color_type != 3 {
        return Err(PixelError::Unsupported(format!(
            "palette index editing needs color type 3, image has {}",
            img.color_type
        )));
    }
    let entries = img.palette.as_ref().map(|p| p.len() / 3).unwrap_or(0);
    if usize::from(index) >= entries {
        return Err(PixelError::PaletteIndexOutOfRange { index, entries });
    }
    set_sample(img, x, y, 0, index)
}

// ---------------------------------------------------------------------------
// Palette structures (P15/P16, category K)
// ---------------------------------------------------------------------------

fn plte_entry_count(tree: &StructureTree) -> usize {
    let Some(PathTarget::Node(data)) = tree.resolve_path("png/PLTE[0]/data") else { return 0 };
    tree.node(data)
        .map(|n| n.children.iter().filter(|&&c| tree.node(c).is_some_and(|x| x.label == "entry")).count())
        .unwrap_or(0)
}

/// Set one PLTE entry's RGB values (three `SetField` ops as one atomic
/// transaction). Works for any PNG that carries a PLTE chunk, including
/// suggested palettes for truecolor images.
pub fn set_palette_entry(editor: &mut Editor, index: usize, rgb: [u8; 3]) -> Result<Vec<OpOutcome>, PixelError> {
    let entries = editor.tree().map(plte_entry_count).unwrap_or(0);
    if index >= entries {
        return Err(PixelError::PaletteEntryNotFound { index, entries });
    }
    let ops: Vec<MutationOp> = ["r", "g", "b"]
        .iter()
        .zip(rgb)
        .map(|(name, v)| MutationOp::SetField {
            target: format!("png/PLTE[0]/data/entry[{index}]/{name}"),
            value: FieldValue::U8(v),
        })
        .collect();
    Ok(editor.apply_many(&ops)?)
}

/// Set one palette-form tRNS alpha entry (per-pixel transparency, category
/// J). Adding/removing alpha entries is structural editing (P16) — this
/// helper edits an existing entry and reports a clear error otherwise.
pub fn set_palette_alpha(editor: &mut Editor, index: usize, alpha: u8) -> Result<OpOutcome, PixelError> {
    let path = format!("png/tRNS[0]/data/alpha[{index}]/value");
    let exists = editor.tree().is_some_and(|t| t.resolve_path(&path).is_some());
    if !exists {
        return Err(PixelError::Unsupported(format!(
            "no tRNS alpha entry for palette index {index}; add/remove entries with structural ops (P16)"
        )));
    }
    Ok(editor.apply(&MutationOp::SetField { target: path, value: FieldValue::U8(alpha) })?)
}

// ---------------------------------------------------------------------------
// RGBA8 convenience (explicit lossy/lossless)
// ---------------------------------------------------------------------------

fn luma8(rgba: &[u8; 4]) -> u8 {
    ((299 * u32::from(rgba[0]) + 587 * u32::from(rgba[1]) + 114 * u32::from(rgba[2]) + 500) / 1000) as u8
}

fn value8_to_native(v: u8, depth: u8) -> u16 {
    match depth {
        16 => u16::from(v) * 257,
        8 => u16::from(v),
        d => {
            let max = u32::from(max_sample(d));
            ((u32::from(v) * max + 127) / 255) as u16
        }
    }
}

fn representable8(v: u8, depth: u8) -> bool {
    match depth {
        8 | 16 => true,
        d => decode::scale8(value8_to_native(v, d), d) == v,
    }
}

/// tRNS-derived alpha for gray/RGB color types (0 or 255).
fn trns_alpha(img: &DecodedPng, samples: &[u16]) -> u8 {
    match img.color_type {
        0 => {
            let v = img.trns.as_ref().filter(|t| t.len() >= 2).map(|t| u16::from_be_bytes([t[0], t[1]]));
            if v == samples.first().copied() { 0 } else { 255 }
        }
        2 => {
            let v = img.trns.as_ref().filter(|t| t.len() >= 6).map(|t| {
                [u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]]), u16::from_be_bytes([t[4], t[5]])]
            });
            if v == Some([samples[0], samples[1], samples[2]]) { 0 } else { 255 }
        }
        _ => 255,
    }
}

/// RGBA8 projection of one pixel (palette and tRNS aware). 16-bit samples
/// keep their high byte, matching the preview contract.
pub fn rgba8(img: &DecodedPng, x: u32, y: u32) -> Result<[u8; 4], PixelError> {
    check_coords(img, x, y)?;
    let px = get_pixel(img, x, y)?;
    match img.color_type {
        0 => {
            let g = decode::scale8(px[0], img.depth);
            Ok([g, g, g, trns_alpha(img, &px)])
        }
        2 => Ok([
            decode::scale8(px[0], img.depth),
            decode::scale8(px[1], img.depth),
            decode::scale8(px[2], img.depth),
            trns_alpha(img, &px),
        ]),
        3 => {
            let idx = usize::from(px[0]);
            let entries = img.palette.as_ref().map(|p| p.len() / 3).unwrap_or(0);
            if idx >= entries {
                return Err(PixelError::PaletteIndexOutOfRange { index: px[0], entries });
            }
            let e = img.palette.as_ref().and_then(|p| p.get(idx * 3..idx * 3 + 3)).unwrap_or(&[0, 0, 0]);
            let a = img.trns.as_ref().and_then(|t| t.get(idx)).copied().unwrap_or(255);
            Ok([e[0], e[1], e[2], a])
        }
        4 => Ok([
            decode::scale8(px[0], img.depth),
            decode::scale8(px[0], img.depth),
            decode::scale8(px[0], img.depth),
            decode::scale8(px[1], img.depth),
        ]),
        6 => Ok([
            decode::scale8(px[0], img.depth),
            decode::scale8(px[1], img.depth),
            decode::scale8(px[2], img.depth),
            decode::scale8(px[3], img.depth),
        ]),
        other => Err(PixelError::Unsupported(format!("color type {other} has no RGBA projection"))),
    }
}

/// Set one pixel from RGBA8, refusing lossy conversions unless
/// [`Fidelity::AllowLossy`] is passed. Returns whether the edit was lossy.
///
/// Exactness is evaluated per representation: channel equality for gray,
/// bit-depth representability for packed samples, palette entry match
/// (including tRNS alpha) for indexed images, and effective alpha for
/// tRNS-based transparency (a color type without an alpha channel cannot
/// store arbitrary alpha).
pub fn set_rgba8(
    img: &mut DecodedPng,
    x: u32,
    y: u32,
    rgba: [u8; 4],
    fidelity: Fidelity,
) -> Result<PixelEdit, PixelError> {
    check_coords(img, x, y)?;
    let mut writes: Vec<(u8, u16)> = Vec::new();
    let mut exact = true;
    match img.color_type {
        0 | 4 => {
            let gray8 = if rgba[0] == rgba[1] && rgba[1] == rgba[2] {
                rgba[0]
            } else {
                exact = false;
                luma8(&rgba)
            };
            let g = value8_to_native(gray8, img.depth);
            exact &= representable8(gray8, img.depth);
            writes.push((0, g));
            if img.color_type == 4 {
                exact &= representable8(rgba[3], img.depth);
                writes.push((1, value8_to_native(rgba[3], img.depth)));
            } else {
                let eff = trns_alpha(img, &[g]);
                if eff != rgba[3] {
                    exact = false;
                }
            }
        }
        2 | 6 => {
            for (c, &v) in rgba.iter().take(3).enumerate() {
                exact &= representable8(v, img.depth);
                writes.push((c as u8, value8_to_native(v, img.depth)));
            }
            if img.color_type == 6 {
                exact &= representable8(rgba[3], img.depth);
                writes.push((3, value8_to_native(rgba[3], img.depth)));
            } else {
                let eff = trns_alpha(img, &[
                    value8_to_native(rgba[0], img.depth),
                    value8_to_native(rgba[1], img.depth),
                    value8_to_native(rgba[2], img.depth),
                ]);
                if eff != rgba[3] {
                    exact = false;
                }
            }
        }
        3 => {
            let pal = img.palette.clone().unwrap_or_default();
            let entries = pal.len() / 3;
            if entries == 0 {
                return Err(PixelError::Unsupported("palette image has no PLTE entries".into()));
            }
            let alpha_of = |i: usize| img.trns.as_ref().and_then(|t| t.get(i)).copied().unwrap_or(255);
            let exact_idx = (0..entries).find(|&i| {
                pal.get(i * 3..i * 3 + 3) == Some(&rgba[..3]) && alpha_of(i) == rgba[3]
            });
            let idx = match exact_idx {
                Some(i) => i,
                None => {
                    exact = false;
                    // Nearest entry by squared RGBA distance; lowest index wins.
                    let mut best = (u64::MAX, 0usize);
                    for i in 0..entries {
                        let e = &pal[i * 3..i * 3 + 3];
                        let a = alpha_of(i);
                        let mut d = (0..3).map(|k| {
                            let dv = i64::from(e[k]) - i64::from(rgba[k]);
                            (dv * dv) as u64
                        }).sum::<u64>();
                        let da = i64::from(a) - i64::from(rgba[3]);
                        d += (da * da) as u64;
                        if d < best.0 {
                            best = (d, i);
                        }
                    }
                    best.1
                }
            };
            writes.push((0, idx as u16));
        }
        other => return Err(PixelError::Unsupported(format!("color type {other} has no editable samples"))),
    }
    if !exact && fidelity == Fidelity::LosslessOnly {
        return Err(PixelError::LossyNotAllowed {
            what: format!(
                "RGBA8 {rgba:?} on color type {} at depth {}",
                img.color_type, img.depth
            ),
        });
    }
    for &(c, v) in &writes {
        set_sample(img, x, y, c, v)?;
    }
    Ok(PixelEdit { lossy: !exact })
}

// ---------------------------------------------------------------------------
// Re-encode (P27)
// ---------------------------------------------------------------------------

/// Per-row filter choice for re-encoding.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FilterStrategy {
    /// Same filter selector on every row.
    Fixed(u8),
    /// libpng-style minimum-sum-of-absolute-differences heuristic per row.
    #[default]
    Adaptive,
    /// Explicit selectors in encoded row order (pass by pass for Adam7).
    PerRow(Vec<u8>),
}

/// IDAT re-encode parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeOptions {
    pub filter: FilterStrategy,
    /// zlib compression level 0..=9.
    pub zlib_level: u8,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        Self { filter: FilterStrategy::Adaptive, zlib_level: 6 }
    }
}

/// A freshly encoded zlib stream plus the filter selectors actually used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedStream {
    pub stream: Vec<u8>,
    pub filters: Vec<u8>,
    pub rows: usize,
}

fn encode_options_check(opts: &EncodeOptions) -> Result<(), PixelError> {
    if opts.zlib_level > 9 {
        return Err(PixelError::InvalidZlibLevel(opts.zlib_level));
    }
    if let FilterStrategy::Fixed(f) = opts.filter {
        if f > 4 {
            return Err(PixelError::InvalidFilter(f));
        }
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

fn filtered_byte(filter: u8, x: u8, a: u8, b: u8, c: u8) -> u8 {
    match filter {
        1 => x.wrapping_sub(a),
        2 => x.wrapping_sub(b),
        3 => x.wrapping_sub(((u16::from(a) + u16::from(b)) / 2) as u8),
        4 => x.wrapping_sub(paeth(a, b, c)),
        _ => x,
    }
}

fn filter_score(filter: u8, cur: &[u8], prev: &[u8], bpp: usize) -> u64 {
    let mut sum = 0u64;
    for (i, &x) in cur.iter().enumerate() {
        let a = if i >= bpp { cur[i - bpp] } else { 0 };
        let b = prev.get(i).copied().unwrap_or(0);
        let c = if i >= bpp { prev.get(i - bpp).copied().unwrap_or(0) } else { 0 };
        sum += u64::from(filtered_byte(filter, x, a, b, c).cast_signed().unsigned_abs());
    }
    sum
}

/// Extract one pass row from the full-image sample buffer. For depths 8/16
/// pixels are byte-aligned; sub-byte samples are repacked per pass row.
fn extract_pass_row(img: &DecodedPng, p: &Pass, row: u32, full_rb: usize) -> Result<Vec<u8>, PixelError> {
    let Some(pass_rb) = decode::row_bytes(p.width, img.channels, img.depth) else {
        return Err(PixelError::Unsupported("pass row size overflow".into()));
    };
    let pass_rb = pass_rb as usize;
    let y = p.ystart + row * p.ystep;
    let start = y as usize * full_rb;
    let Some(src) = img.samples.get(start..start + full_rb) else {
        return Err(PixelError::Unsupported("decoded sample buffer is shorter than the row layout".into()));
    };
    let px_bits = img.channels as usize * img.depth as usize;
    let mut out = vec![0u8; pass_rb];
    if px_bits % 8 == 0 {
        let px_bytes = px_bits / 8;
        for x in 0..p.width as usize {
            let sx = p.xstart as usize + x * p.xstep as usize;
            let Some(s) = src.get(sx * px_bytes..sx * px_bytes + px_bytes) else {
                return Err(PixelError::Unsupported("pixel outside the decoded row".into()));
            };
            out[x * px_bytes..(x + 1) * px_bytes].copy_from_slice(s);
        }
    } else {
        if img.channels != 1 {
            return Err(PixelError::Unsupported("sub-byte samples with multiple channels".into()));
        }
        for x in 0..p.width as usize {
            let sx = p.xstart as usize + x * p.xstep as usize;
            let v = decode::get_packed(src, sx * img.depth as usize, img.depth);
            decode::set_packed(&mut out, x * img.depth as usize, img.depth, v);
        }
    }
    Ok(out)
}

/// Encode the decoded samples as a complete zlib stream in PNG scanline
/// order (filter selector + filtered row, pass by pass).
pub fn encode_stream(img: &DecodedPng, opts: &EncodeOptions) -> Result<EncodedStream, PixelError> {
    encode_options_check(opts)?;
    if !img.ok {
        return Err(PixelError::NotDecodable(
            img.issues.first().map(|i| i.message.clone()).unwrap_or_else(|| "decode failed".into()),
        ));
    }
    if img.width == 0 || img.height == 0 {
        return Err(PixelError::Unsupported("zero-sized image".into()));
    }
    let Some(full_rb) = decode::row_bytes(img.width, img.channels, img.depth) else {
        return Err(PixelError::Unsupported("row size overflow".into()));
    };
    let full_rb = full_rb as usize;
    let Some(expected) = full_rb.checked_mul(img.height as usize) else {
        return Err(PixelError::Unsupported("image size overflow".into()));
    };
    let done = img.row_complete.iter().filter(|&&b| b).count();
    if img.partial || done != img.height as usize || img.samples.len() != expected {
        return Err(PixelError::IncompleteDecode { done, total: img.height as usize });
    }
    let passes: Vec<Pass> = if img.interlace {
        decode::adam7_passes(img.width, img.height)
    } else {
        vec![Pass { xstart: 0, ystart: 0, xstep: 1, ystep: 1, width: img.width, height: img.height }]
    };
    let rows: usize = passes.iter().map(|p| p.height as usize).sum();
    if let FilterStrategy::PerRow(list) = &opts.filter {
        if list.len() != rows {
            return Err(PixelError::FilterRowCount { expected: rows, got: list.len() });
        }
        if let Some(&bad) = list.iter().find(|&&f| f > 4) {
            return Err(PixelError::InvalidFilter(bad));
        }
    }
    let bpp = ((img.channels as usize * img.depth as usize).div_ceil(8)).max(1);
    let mut filtered = Vec::new();
    let mut used = Vec::with_capacity(rows);
    let mut row_i = 0usize;
    for p in &passes {
        let Some(pass_rb) = decode::row_bytes(p.width, img.channels, img.depth) else {
            return Err(PixelError::Unsupported("pass row size overflow".into()));
        };
        let pass_rb = pass_rb as usize;
        let mut prev = vec![0u8; pass_rb];
        for r in 0..p.height {
            let cur = extract_pass_row(img, p, r, full_rb)?;
            let filter = match &opts.filter {
                FilterStrategy::Fixed(f) => *f,
                FilterStrategy::Adaptive => (0..=4u8).min_by_key(|&f| filter_score(f, &cur, &prev, bpp)).unwrap_or(0),
                FilterStrategy::PerRow(list) => list[row_i],
            };
            used.push(filter);
            filtered.push(filter);
            for (i, &x) in cur.iter().enumerate() {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let b = prev.get(i).copied().unwrap_or(0);
                let c = if i >= bpp { prev.get(i - bpp).copied().unwrap_or(0) } else { 0 };
                filtered.push(filtered_byte(filter, x, a, b, c));
            }
            prev = cur;
            row_i += 1;
        }
    }
    let stream = zlib_encode(&filtered, opts.zlib_level)?;
    Ok(EncodedStream { stream, filters: used, rows })
}

/// zlib-compress a byte stream (PNG IDAT payload). Level must be 0..=9.
/// Shared with raw filtered-stream editing (F021).
pub fn zlib_encode(data: &[u8], level: u8) -> Result<Vec<u8>, PixelError> {
    if level > 9 {
        return Err(PixelError::InvalidZlibLevel(level));
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::new(u32::from(level)));
    enc.write_all(data).map_err(|e| PixelError::Encode(e.to_string()))?;
    enc.finish().map_err(|e| PixelError::Encode(e.to_string()))
}

/// Re-parse the document after a byte-level edit and install fresh spans
/// (D015). Shared by pixel and filtered-stream editing.
pub(crate) fn resync_tree(editor: &mut Editor, limits: &Limits) -> Result<(), PixelError> {
    let fresh = editor.materialize()?;
    let parsed = parse_png(&fresh, limits);
    editor.set_tree(parsed.tree);
    Ok(())
}

/// Result of a high-level pixel edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixelEditOutcome {
    pub outcome: OpOutcome,
    /// True when the edit used an explicitly permitted lossy conversion.
    pub lossy: bool,
    pub filters: Vec<u8>,
}

/// Decode the current document, let `edit` mutate the samples, re-encode
/// the IDAT stream with `opts`, and replace it in one undoable step. The
/// structure tree is re-parsed afterwards (fresh spans; D015).
pub fn edit_pixels<F>(
    editor: &mut Editor,
    opts: &EncodeOptions,
    limits: &Limits,
    edit: F,
) -> Result<PixelEditOutcome, PixelError>
where
    F: FnOnce(&mut DecodedPng) -> Result<bool, PixelError>,
{
    let bytes = editor.materialize()?;
    let mut img = decode::decode_png(&bytes, limits);
    if !img.ok {
        return Err(PixelError::NotDecodable(
            img.issues.first().map(|i| i.message.clone()).unwrap_or_else(|| "decode failed".into()),
        ));
    }
    let lossy = edit(&mut img)?;
    let enc = encode_stream(&img, opts)?;
    let outcome = idat::replace_stream(editor, &enc.stream)?;
    resync_tree(editor, limits)?;
    Ok(PixelEditOutcome { outcome, lossy, filters: enc.filters })
}

/// Re-encode the existing samples without changing any pixel (filter/zlib
/// parameters only). Still one undoable `RawReplace`.
pub fn reencode(editor: &mut Editor, opts: &EncodeOptions, limits: &Limits) -> Result<PixelEditOutcome, PixelError> {
    edit_pixels(editor, opts, limits, |_| Ok(false))
}

/// Issues worth surfacing to a caller that displays decode warnings.
pub fn decode_issues(img: &DecodedPng) -> &[Issue] {
    &img.issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::decode::decode_png;
    use crate::png::fixture::{chunk, ihdr_data, minimal_png, palette_png, valid_png, zlib_stream, SIGNATURE};
    use crate::png::parse::PngAdapter;
    use rasterweave_core::adapter::FormatAdapter;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    fn build_png(ihdr: Vec<u8>, extra: &[(&[u8; 4], Vec<u8>)], stream: &[u8]) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        out.extend_from_slice(&chunk(b"IHDR", &ihdr));
        for (ty, data) in extra {
            out.extend_from_slice(&chunk(ty, data));
        }
        out.extend_from_slice(&chunk(b"IDAT", stream));
        out.extend_from_slice(&chunk(b"IEND", &[]));
        out
    }

    fn decode(bytes: &[u8]) -> DecodedPng {
        let img = decode_png(bytes, &Limits::default());
        assert!(img.ok, "{:?}", img.issues);
        assert!(!img.partial, "{:?}", img.issues);
        img
    }

    #[test]
    fn native_sample_edit_end_to_end() {
        let bytes = minimal_png();
        let mut ed = editor_for(&bytes);
        let out = edit_pixels(&mut ed, &EncodeOptions::default(), &Limits::default(), |img| {
            assert_eq!(get_pixel(img, 0, 0).unwrap(), vec![1, 2, 3]);
            set_sample(img, 0, 0, 1, 200)?;
            set_pixel(img, 1, 1, &[9, 8, 7])?;
            Ok(false)
        })
        .unwrap();
        assert!(!out.lossy);
        assert_eq!(out.filters.len(), 2);
        let edited = ed.materialize().unwrap();
        let img = decode(&edited);
        assert_eq!(get_pixel(&img, 0, 0).unwrap(), vec![1, 200, 3]);
        assert_eq!(get_pixel(&img, 1, 1).unwrap(), vec![9, 8, 7]);
        assert_eq!(get_sample(&img, 1, 0, 2).unwrap(), 6);
        // Fresh tree: adapter serialize round-trips the edited bytes exactly.
        let adapter = PngAdapter;
        assert_eq!(adapter.serialize(&ed).unwrap(), edited);
        assert!(ed.tree().unwrap().resolve_path("png/IDAT[0]/zlib_header").is_some());
    }

    #[test]
    fn palette_index_entry_and_alpha_edits() {
        let bytes = palette_png();
        let mut ed = editor_for(&bytes);
        set_palette_entry(&mut ed, 1, [1, 2, 3]).unwrap();
        set_palette_alpha(&mut ed, 0, 77).unwrap();
        let mid = ed.materialize().unwrap();
        let img = decode(&mid);
        assert_eq!(img.palette.as_deref().unwrap(), &[10, 20, 30, 1, 2, 3, 70, 80, 90]);
        assert_eq!(img.trns.as_deref().unwrap(), &[77, 255]);

        edit_pixels(&mut ed, &EncodeOptions::default(), &Limits::default(), |img| {
            set_palette_index(img, 0, 0, 2)?;
            set_palette_index(img, 0, 1, 1)?;
            Ok(false)
        })
        .unwrap();
        let edited = ed.materialize().unwrap();
        let img = decode(&edited);
        assert_eq!(get_sample(&img, 0, 0, 0).unwrap(), 2);
        assert_eq!(get_sample(&img, 0, 1, 0).unwrap(), 1);
        // Palette bytes untouched by the index edit.
        assert_eq!(img.palette.as_deref().unwrap(), &[10, 20, 30, 1, 2, 3, 70, 80, 90]);

        // Non-palette images reject palette-index editing clearly.
        let rgb = decode(&minimal_png());
        let mut rgb2 = rgb.clone();
        assert!(matches!(
            set_palette_index(&mut rgb2, 0, 0, 1),
            Err(PixelError::Unsupported(_))
        ));
        let mut ed2 = editor_for(&valid_png());
        assert!(matches!(set_palette_entry(&mut ed2, 5, [0, 0, 0]), Err(PixelError::PaletteEntryNotFound { .. })));
        assert!(matches!(set_palette_alpha(&mut ed2, 0, 1), Err(PixelError::Unsupported(_))));
    }

    #[test]
    fn rgba8_exact_and_lossy_paths() {
        // Palette pixel (0,0) = entry 0 = (10,20,30,128).
        let mut img = decode(&palette_png());
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [10, 20, 30, 128]);
        let ok = set_rgba8(&mut img, 0, 0, [10, 20, 30, 128], Fidelity::LosslessOnly).unwrap();
        assert!(!ok.lossy);
        assert!(matches!(
            set_rgba8(&mut img, 0, 0, [11, 20, 30, 128], Fidelity::LosslessOnly),
            Err(PixelError::LossyNotAllowed { .. })
        ));
        let near = set_rgba8(&mut img, 0, 0, [11, 20, 30, 128], Fidelity::AllowLossy).unwrap();
        assert!(near.lossy);
        assert_eq!(get_sample(&img, 0, 0, 0).unwrap(), 0, "nearest entry is index 0");

        // RGB8 without alpha: exact only for opaque values.
        let mut rgb = decode(&minimal_png());
        let exact = set_rgba8(&mut rgb, 0, 0, [5, 6, 7, 255], Fidelity::LosslessOnly).unwrap();
        assert!(!exact.lossy);
        assert!(matches!(
            set_rgba8(&mut rgb, 0, 0, [5, 6, 7, 4], Fidelity::LosslessOnly),
            Err(PixelError::LossyNotAllowed { .. })
        ));
        assert!(set_rgba8(&mut rgb, 0, 0, [5, 6, 7, 4], Fidelity::AllowLossy).unwrap().lossy);

        // Sub-byte gray: arbitrary 8-bit values are not representable.
        let gray4 = build_png(ihdr_data(1, 1, 4, 0, 0, 0, 0), &[], &zlib_stream(&[0, 0x30], 6));
        let mut g = decode(&gray4);
        assert_eq!(rgba8(&g, 0, 0).unwrap(), [51, 51, 51, 255]);
        let rep = set_rgba8(&mut g, 0, 0, [51, 51, 51, 255], Fidelity::LosslessOnly).unwrap();
        assert!(!rep.lossy);
        assert!(matches!(
            set_rgba8(&mut g, 0, 0, [52, 52, 52, 255], Fidelity::LosslessOnly),
            Err(PixelError::LossyNotAllowed { .. })
        ));
        let l = set_rgba8(&mut g, 0, 0, [52, 52, 52, 255], Fidelity::AllowLossy).unwrap();
        assert!(l.lossy);
        assert_eq!(get_sample(&g, 0, 0, 0).unwrap(), 3);

        // Out-of-range samples stay rejected.
        assert!(matches!(set_sample(&mut rgb, 0, 0, 0, 256), Err(PixelError::SampleOutOfRange { .. })));
        assert!(matches!(get_sample(&rgb, 9, 0, 0), Err(PixelError::OutOfBounds { .. })));
        assert!(matches!(get_sample(&rgb, 0, 0, 3), Err(PixelError::NoSuchChannel { .. })));
    }

    #[test]
    fn sixteen_bit_samples_preserved() {
        let samples: Vec<u8> = vec![0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0];
        let bytes = build_png(ihdr_data(1, 1, 16, 6, 0, 0, 0), &[], &zlib_stream(&samples, 6));
        let mut img = decode(&bytes);
        assert_eq!(get_pixel(&img, 0, 0).unwrap(), vec![0x1234, 0x5678, 0x9ABC, 0xDEF0]);
        set_sample(&mut img, 0, 0, 3, 0x0102).unwrap();
        let opts = EncodeOptions::default();
        let enc = encode_stream(&img, &opts).unwrap();
        let rebuilt = build_png(ihdr_data(1, 1, 16, 6, 0, 0, 0), &[], &enc.stream);
        let mut img2 = decode(&rebuilt);
        assert_eq!(get_pixel(&img2, 0, 0).unwrap(), vec![0x1234, 0x5678, 0x9ABC, 0x0102]);
        // 16-bit RGBA8 projection uses the high byte and is flagged lossy
        // for the low byte, but value 255 expands exactly.
        assert_eq!(rgba8(&img2, 0, 0).unwrap(), [0x12, 0x56, 0x9A, 0x01]);
        let e = set_rgba8(&mut img2, 0, 0, [0x12, 0x56, 0x9A, 0x01], Fidelity::LosslessOnly).unwrap();
        assert!(!e.lossy);
    }

    #[test]
    fn all_filter_strategies_roundtrip() {
        let source = decode(&valid_png());
        for level in [0u8, 1, 6, 9] {
            for strategy in [
                FilterStrategy::Fixed(0),
                FilterStrategy::Fixed(1),
                FilterStrategy::Fixed(2),
                FilterStrategy::Fixed(3),
                FilterStrategy::Fixed(4),
                FilterStrategy::Adaptive,
            ] {
                let opts = EncodeOptions { filter: strategy.clone(), zlib_level: level };
                let enc = encode_stream(&source, &opts).unwrap();
                assert_eq!(enc.rows, 2);
                if let FilterStrategy::Fixed(f) = strategy {
                    assert!(enc.filters.iter().all(|&v| v == f));
                }
                let rebuilt = build_png(ihdr_data(2, 2, 8, 2, 0, 0, 0), &[], &enc.stream);
                let img = decode(&rebuilt);
                assert_eq!(img.samples, source.samples, "level {level} strategy {strategy:?}");
            }
        }
        // Deterministic output.
        let opts = EncodeOptions::default();
        assert_eq!(encode_stream(&source, &opts).unwrap(), encode_stream(&source, &opts).unwrap());
    }

    #[test]
    fn per_row_filters_and_parameter_errors() {
        let img = decode(&valid_png());
        let per_row = FilterStrategy::PerRow(vec![0, 4]);
        let enc = encode_stream(&img, &EncodeOptions { filter: per_row, zlib_level: 6 }).unwrap();
        assert_eq!(enc.filters, vec![0, 4]);
        let rebuilt = build_png(ihdr_data(2, 2, 8, 2, 0, 0, 0), &[], &enc.stream);
        assert_eq!(decode(&rebuilt).samples, img.samples);

        assert!(matches!(
            encode_stream(&img, &EncodeOptions { filter: FilterStrategy::PerRow(vec![0]), zlib_level: 6 }),
            Err(PixelError::FilterRowCount { expected: 2, got: 1 })
        ));
        assert!(matches!(
            encode_stream(&img, &EncodeOptions { filter: FilterStrategy::Fixed(9), zlib_level: 6 }),
            Err(PixelError::InvalidFilter(9))
        ));
        assert!(matches!(
            encode_stream(&img, &EncodeOptions { filter: FilterStrategy::Adaptive, zlib_level: 10 }),
            Err(PixelError::InvalidZlibLevel(10))
        ));
    }

    #[test]
    fn adam7_reencode_roundtrip() {
        // Build an interlaced 9x7 RGB8 fixture with a test-side encoder.
        let (w, h) = (9u32, 7u32);
        let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i * 11 % 256) as u8).collect();
        let stride = (w * 3) as usize;
        let paeth_ref = |a: u8, b: u8, c: u8| {
            let p = a as i32 + b as i32 - c as i32;
            let (pa, pb, pc) = ((p - a as i32).abs(), (p - b as i32).abs(), (p - c as i32).abs());
            if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
        };
        let mut filtered = Vec::new();
        for pass in decode::adam7_passes(w, h) {
            let prb = pass.width as usize * 3;
            let mut prev = vec![0u8; prb];
            for py in 0..pass.height {
                let mut row = Vec::with_capacity(prb);
                for px in 0..pass.width {
                    let fx = (pass.xstart + px * pass.xstep) as usize;
                    let fy = (pass.ystart + py * pass.ystep) as usize;
                    row.extend_from_slice(&pixels[fy * stride + fx * 3..fy * stride + fx * 3 + 3]);
                }
                filtered.push(4);
                for i in 0..row.len() {
                    let a = if i >= 3 { row[i - 3] } else { 0 };
                    let b = prev.get(i).copied().unwrap_or(0);
                    let c = if i >= 3 { prev.get(i - 3).copied().unwrap_or(0) } else { 0 };
                    filtered.push(row[i].wrapping_sub(paeth_ref(a, b, c)));
                }
                prev = row;
            }
        }
        let src = build_png(ihdr_data(w, h, 8, 2, 0, 0, 1), &[], &zlib_stream(&filtered, 6));
        let decoded = decode(&src);
        assert!(decoded.interlace);
        assert_eq!(decoded.samples, pixels, "decode scatter sanity");
        for strategy in [FilterStrategy::Fixed(0), FilterStrategy::Fixed(4), FilterStrategy::Adaptive] {
            let enc = encode_stream(&decoded, &EncodeOptions { filter: strategy, zlib_level: 6 }).unwrap();
            let rebuilt = build_png(ihdr_data(w, h, 8, 2, 0, 0, 1), &[], &enc.stream);
            let img = decode(&rebuilt);
            assert!(img.interlace);
            assert_eq!(img.samples, pixels);
        }
    }

    #[test]
    fn incomplete_decode_is_refused() {
        let full = zlib_stream(&crate::png::fixture::scanlines_2x2_rgb(), 6);
        let truncated = &full[..full.len() / 2];
        let bytes = build_png(ihdr_data(2, 2, 8, 2, 0, 0, 0), &[], truncated);
        let mut ed = editor_for(&bytes);
        let err = edit_pixels(&mut ed, &EncodeOptions::default(), &Limits::default(), |_| Ok(false)).unwrap_err();
        assert!(matches!(err, PixelError::IncompleteDecode { .. } | PixelError::NotDecodable(_)), "{err}");
    }

    #[test]
    fn edit_pixels_reports_stale_tree_fixups() {
        // Structural edit then pixel edit: the high-level helper re-parses,
        // so tree-derived spans stay usable afterwards.
        let bytes = minimal_png();
        let mut ed = editor_for(&bytes);
        crate::png::idat::merge_idats(&mut ed).ok(); // single IDAT: clear error, no change
        reencode(&mut ed, &EncodeOptions::default(), &Limits::default()).unwrap();
        let after = ed.materialize().unwrap();
        assert_eq!(decode(&after).samples, decode(&bytes).samples);
        assert!(ed.tree().unwrap().resolve_path("png/IDAT[0]").is_some());
    }

    #[cfg(feature = "oracle-png")]
    #[test]
    fn oracle_agrees_after_pixel_edit() {
        let bytes = minimal_png();
        let mut ed = editor_for(&bytes);
        edit_pixels(&mut ed, &EncodeOptions::default(), &Limits::default(), |img| {
            set_sample(img, 0, 0, 0, 250)?;
            Ok(false)
        })
        .unwrap();
        let edited = ed.materialize().unwrap();
        let ours = decode(&edited);
        let decoder = ::png::Decoder::new(std::io::Cursor::new(&edited));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().expect("output buffer size")];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        assert_eq!(ours.samples, buf, "oracle disagreement after pixel edit");
    }
}