//! BMP decoding (F026; inventory B17–B22; wingdi S22).
//!
//! Decoding is deliberately separate from editing: the parser accepts any
//! byte sequence and the editor never needs pixels, while this module turns a
//! structurally valid BMP into an RGBA8 view for previews and pixel edits.
//! It is total — malformed input yields a [`DecodeError`], never a panic, and
//! partial results are refused rather than fabricated (same policy as the PNG
//! decoder, D008).
//!
//! Supported: 1/4/8-bit palette indices (RGBQUAD and RGBTRIPLE), 16/24/32-bit
//! direct color (including BI_BITFIELDS/BI_ALPHABITFIELDS masks and the V2–V5
//! in-header masks), top-down (negative height) and bottom-up rows, 4-byte row
//! padding, and RLE4/RLE8 streams including EOL/EOF/delta escapes.

use rasterweave_core::limits::Limits;
use rasterweave_core::preview::{PreviewImage, PreviewLimits, PreviewOutcome};
use rasterweave_core::validation::{Issue, Severity};

use crate::bmp::fields::{self, DibVariant};

/// Decode failures. Values only: the caller keeps the original bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("not a BMP/DIB: {0}")]
    NotBmp(String),
    #[error("unsupported BMP variant: {0}")]
    Unsupported(String),
    #[error("truncated pixel data: {0}")]
    Truncated(String),
    #[error("invalid RLE stream: {0}")]
    Rle(String),
    #[error("invalid geometry: {0}")]
    Geometry(String),
}

/// A decoded BMP: RGBA8 in top-down row order plus the raw palette indices
/// for indexed images (same order), so index-level edits need no re-decode.
#[derive(Debug, Clone)]
pub struct DecodedBmp {
    pub width: u32,
    pub height: u32,
    pub bitcount: u16,
    pub compression: u32,
    /// Row 0 of `rgba` is the top visual row regardless of the file's
    /// bottom-up/top-down flag.
    pub top_down: bool,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Palette index per pixel (1/4/8bpp only).
    pub indices: Option<Vec<u8>>,
    /// Palette entries as RGBA (alpha 255 unless the RGBQUAD reserved byte is
    /// used as alpha in a 32bpp BI_ALPHABITFIELDS image).
    pub palette: Vec<[u8; 4]>,
    /// Effective RGB masks for 16/32bpp direct color (5-5-5 / 8-8-8
    /// defaults when the header carries none); `[0, 0, 0]` otherwise.
    pub masks: [u32; 3],
    /// Effective alpha mask (0 = no alpha channel; alpha reads as 255).
    pub alpha_mask: u32,
    /// Non-fatal decode notes (clamped samples, odd padding, …).
    pub issues: Vec<Issue>,
}

/// Everything the decoder needs from the headers.
struct Header {
    width: i32,
    height: i32,
    bitcount: u16,
    compression: u32,
    variant: DibVariant,
    palette_at: usize,
    palette_entries: usize,
    pixels_at: usize,
    pixels_end: usize,
    masks: Option<[u32; 3]>,
    alpha_mask: Option<u32>,
}

fn u16_le(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_le(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Decode a BMP/DIB byte buffer.
pub fn decode_bmp(bytes: &[u8], limits: &Limits) -> Result<DecodedBmp, DecodeError> {
    let mut issues = Vec::new();
    let h = read_header(bytes, &mut issues)?;
    if matches!(h.compression, 4 | 5) {
        return Err(DecodeError::Unsupported(
            "embedded PNG/JPEG payload (BI_PNG/BI_JPEG) is opaque".into(),
        ));
    }
    let out_bytes = u64::from(h.width.unsigned_abs()) * u64::from(h.height.unsigned_abs()) * 4;
    limits.check_alloc(out_bytes).map_err(|e| DecodeError::Unsupported(e.to_string()))?;
    limits
        .check_alloc(h.palette_entries as u64 * 4)
        .map_err(|e| DecodeError::Unsupported(e.to_string()))?;

    let width = h.width as u32;
    let height = h.height.unsigned_abs();
    let top_down = h.height < 0;
    let palette = read_palette(bytes, &h, &mut issues);

    let (indices, rgba) = if matches!(h.compression, 1 | 2) {
        let idx = decode_rle(bytes, &h, &mut issues)?;
        let rgba = palette_to_rgba(&idx, &palette);
        (Some(idx), rgba)
    } else if h.bitcount <= 8 {
        let idx = decode_indices(bytes, &h, &mut issues)?;
        let rgba = palette_to_rgba(&idx, &palette);
        (Some(idx), rgba)
    } else {
        (None, decode_direct(bytes, &h, &mut issues)?)
    };

    Ok(DecodedBmp {
        width,
        height,
        bitcount: h.bitcount,
        compression: h.compression,
        top_down,
        rgba,
        indices,
        palette,
        masks: h.masks.unwrap_or([0, 0, 0]),
        alpha_mask: h.alpha_mask.unwrap_or(0),
        issues,
    })
}

/// Preview through the same decoder, with deterministic downscaling.
pub fn preview_bmp(bytes: &[u8], lim: &PreviewLimits) -> PreviewOutcome {
    let limits = Limits::default();
    match decode_bmp(bytes, &limits) {
        Ok(img) => {
            let mut issues = img.issues.clone();
            let full = PreviewImage { width: img.width, height: img.height, rgba: img.rgba };
            match full.downscaled(lim) {
                Ok(image) => {
                    if issues.iter().any(|i| i.severity == Severity::Error) {
                        PreviewOutcome::partial(image, issues)
                    } else if issues.is_empty() {
                        PreviewOutcome::success(image)
                    } else {
                        PreviewOutcome::partial(image, issues)
                    }
                }
                Err(e) => {
                    issues.push(Issue::new(Severity::Error, "bmp.preview", e.to_string()));
                    PreviewOutcome::failed(issues)
                }
            }
        }
        Err(e) => PreviewOutcome::failed(vec![Issue::new(Severity::Error, "bmp.decode", e.to_string())]),
    }
}

fn read_header(bytes: &[u8], issues: &mut Vec<Issue>) -> Result<Header, DecodeError> {
    let len = bytes.len();
    let (dib_at, off_bits, bf_size) = if len >= 14 && (bytes.starts_with(b"BM") || bytes.starts_with(b"BA")) {
        (14usize, u32_le(bytes, 10), u32_le(bytes, 2))
    } else if len >= 4 && fields::dib_variant(u32_le(bytes, 0).unwrap_or(0)).is_some() {
        issues.push(Issue::new(Severity::Info, "bmp.decode", "headerless DIB: pixel array located after the palette"));
        (0usize, None, None)
    } else {
        return Err(DecodeError::NotBmp("no BM/BA signature and no known DIB header size".into()));
    };
    let size = u32_le(bytes, dib_at).ok_or_else(|| DecodeError::Truncated("missing DIB size dword".into()))?;
    let variant = fields::dib_variant(size).ok_or_else(|| DecodeError::Unsupported(format!("DIB header size {size}")))?;
    let hdr_end = dib_at
        .checked_add(size as usize)
        .filter(|end| *end <= len)
        .ok_or_else(|| DecodeError::Truncated(format!("DIB header declares {size} bytes")))?;

    let (width, height) = match variant {
        DibVariant::Core => (
            i32::from(u16_le(bytes, dib_at + 4).unwrap_or(0)),
            i32::from(u16_le(bytes, dib_at + 6).unwrap_or(0)),
        ),
        _ => (
            u32_le(bytes, dib_at + 4).unwrap_or(0) as i32,
            u32_le(bytes, dib_at + 8).unwrap_or(0) as i32,
        ),
    };
    if width <= 0 {
        return Err(DecodeError::Geometry(format!("width {width} is not positive")));
    }
    if height == 0 {
        return Err(DecodeError::Geometry("height 0".into()));
    }
    let bitcount_off = if variant == DibVariant::Core { 10 } else { 14 };
    let bitcount = u16_le(bytes, dib_at + bitcount_off).unwrap_or(0);
    let (compression, clrused) = if variant.has_info_fields() {
        (u32_le(bytes, dib_at + 16).unwrap_or(0), u32_le(bytes, dib_at + 32).unwrap_or(0))
    } else {
        (0, 0)
    };

    // BI_BITFIELDS / BI_ALPHABITFIELDS: a 12/16-byte mask block follows the
    // 40-byte INFO header. V2–V5 carry the masks inside the header instead.
    let mut palette_at = hdr_end;
    let mut masks = None;
    let mut alpha_mask = None;
    if variant == DibVariant::Info && matches!(compression, 3 | 6) {
        let mlen = if compression == 6 { 16 } else { 12 };
        let end = hdr_end + mlen;
        if end > len {
            return Err(DecodeError::Truncated("bitfields mask block".into()));
        }
        let mut m = [0u32; 3];
        for (k, slot) in m.iter_mut().enumerate() {
            *slot = u32_le(bytes, hdr_end + k * 4).unwrap_or(0);
        }
        masks = Some(m);
        alpha_mask = (compression == 6).then(|| u32_le(bytes, hdr_end + 12).unwrap_or(0));
        palette_at = end;
    } else if matches!(variant, DibVariant::V2 | DibVariant::V3 | DibVariant::V4 | DibVariant::V5) {
        let mut m = [0u32; 3];
        for (k, slot) in m.iter_mut().enumerate() {
            *slot = u32_le(bytes, dib_at + 40 + k * 4).unwrap_or(0);
        }
        masks = Some(m);
        if variant != DibVariant::V2 {
            alpha_mask = Some(u32_le(bytes, dib_at + 52).unwrap_or(0));
        }
    }

    // Palette: 1/4/8bpp use clrused or the 2^bitcount default.
    let palette_entries = if bitcount <= 8 {
        let default = 1usize << bitcount;
        if clrused > 0 { clrused as usize } else { default }
    } else {
        0
    };
    let entry_size = variant.entry_size() as usize;
    let palette_end = palette_at + palette_entries * entry_size;
    if palette_end > len {
        return Err(DecodeError::Truncated(format!("palette needs {} bytes, only {} present", palette_entries * entry_size, len - palette_at)));
    }

    // Pixel array: bfOffBits when present, else immediately after the palette.
    let mut pixels_at = palette_end;
    if let Some(off) = off_bits {
        let off = off as usize;
        if off < palette_end {
            issues.push(Issue::new(
                Severity::Error,
                "bmp.decode",
                format!("bfOffBits {off} points inside the palette; decoding from {palette_end}"),
            ));
        } else if off > len {
            return Err(DecodeError::Truncated(format!("bfOffBits {off} is beyond the {len}-byte file")));
        } else {
            pixels_at = off;
        }
    }
    let pixels_end = match bf_size {
        Some(bs) if bs > 0 => (bs as usize).min(len).max(pixels_at),
        _ => len,
    };
    if pixels_at > pixels_end {
        return Err(DecodeError::Truncated("pixel array offset beyond its end".into()));
    }

    // Effective masks for 16/32bpp (5-5-5 / 8-8-8 defaults when the header
    // carries none) so re-encoding needs no second header read.
    let masks = masks.or(match bitcount {
        16 => Some([0x7C00, 0x03E0, 0x001F]),
        32 => Some([0x00FF_0000, 0x0000_FF00, 0x0000_00FF]),
        _ => None,
    });

    Ok(Header { width, height, bitcount, compression, variant, palette_at, palette_entries, pixels_at, pixels_end, masks, alpha_mask })
}

fn read_palette(bytes: &[u8], h: &Header, issues: &mut Vec<Issue>) -> Vec<[u8; 4]> {
    let mut out = Vec::with_capacity(h.palette_entries);
    for i in 0..h.palette_entries {
        let at = h.palette_at + i * h.variant.entry_size() as usize;
        match bytes.get(at..at + 3) {
            Some(bgr) => out.push([bgr[2], bgr[1], bgr[0], 255]),
            None => {
                issues.push(Issue::new(Severity::Error, "bmp.palette", format!("palette entry {i} is truncated")));
                out.push([0, 0, 0, 255]);
            }
        }
    }
    out
}

/// Row stride: `((width * bitcount + 31) / 32) * 4` bytes.
fn stride_of(width: u32, bitcount: u16) -> Option<usize> {
    let bits = u64::from(width).checked_mul(u64::from(bitcount))?;
    let words = bits.checked_add(31)? / 32;
    usize::try_from(words.checked_mul(4)?).ok()
}

fn decode_indices(bytes: &[u8], h: &Header, issues: &mut Vec<Issue>) -> Result<Vec<u8>, DecodeError> {
    let width = h.width as u32;
    let height = h.height.unsigned_abs();
    let stride = stride_of(width, h.bitcount).ok_or_else(|| DecodeError::Geometry("stride overflow".into()))?;
    let need = stride.checked_mul(height as usize).ok_or_else(|| DecodeError::Geometry("pixel size overflow".into()))?;
    if h.pixels_at + need > bytes.len() {
        return Err(DecodeError::Truncated(format!("pixel array needs {need} bytes, only {} present", bytes.len() - h.pixels_at)));
    }
    let mut out = vec![0u8; (width as usize) * (height as usize)];
    let bpp = h.bitcount as u32;
    for y in 0..height as usize {
        let src_row = if h.height < 0 { y } else { height as usize - 1 - y };
        let row = &bytes[h.pixels_at + src_row * stride..];
        for x in 0..width as usize {
            let idx = match bpp {
                1 => (row[x / 8] >> (7 - (x % 8))) & 1,
                4 => (row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 0x0F,
                8 => row[x],
                _ => return Err(DecodeError::Unsupported(format!("{}bpp indexed", h.bitcount))),
            };
            out[y * width as usize + x] = idx;
        }
    }
    if h.palette_entries > 0 {
        for (i, idx) in out.iter().enumerate() {
            if *idx as usize >= h.palette_entries {
                issues.push(Issue::new(Severity::Warning, "bmp.palette_index", format!("pixel {i} references palette entry {idx} of {}", h.palette_entries)));
            }
        }
    }
    Ok(out)
}

fn palette_to_rgba(indices: &[u8], palette: &[[u8; 4]]) -> Vec<u8> {
    let mut out = vec![0u8; indices.len() * 4];
    for (i, idx) in indices.iter().enumerate() {
        let px = palette.get(*idx as usize).copied().unwrap_or([0, 0, 0, 255]);
        out[i * 4..i * 4 + 4].copy_from_slice(&px);
    }
    out
}

/// Shift and bit count of a color mask (masks are contiguous per channel).
pub(crate) fn mask_info(mask: u32) -> (u32, u32) {
    if mask == 0 {
        return (0, 0);
    }
    let shift = mask.trailing_zeros();
    let bits = mask.count_ones();
    (shift, bits)
}

pub(crate) fn scale(value: u32, bits: u32) -> u8 {
    if bits == 0 || bits >= 8 {
        value as u8
    } else {
        // Replicate the high bits into the low bits (standard 5/6-bit → 8-bit).
        let max = (1u32 << bits) - 1;
        ((value * 255 + max / 2) / max) as u8
    }
}

fn decode_direct(bytes: &[u8], h: &Header, issues: &mut Vec<Issue>) -> Result<Vec<u8>, DecodeError> {
    let width = h.width as u32;
    let height = h.height.unsigned_abs();
    let stride = stride_of(width, h.bitcount).ok_or_else(|| DecodeError::Geometry("stride overflow".into()))?;
    let need = stride.checked_mul(height as usize).ok_or_else(|| DecodeError::Geometry("pixel size overflow".into()))?;
    if h.pixels_at + need > bytes.len() {
        return Err(DecodeError::Truncated(format!("pixel array needs {need} bytes, only {} present", bytes.len() - h.pixels_at)));
    }
    let bytes_pp = (h.bitcount as usize) / 8;
    let mut out = vec![0u8; (width as usize) * (height as usize) * 4];
    // Default 5-5-5 for 16bpp without masks; 8888 for 32bpp.
    let masks = h.masks.unwrap_or(match h.bitcount {
        16 => [0x7C00, 0x03E0, 0x001F],
        32 => [0x00FF_0000, 0x0000_FF00, 0x0000_00FF],
        _ => [0, 0, 0],
    });
    let alpha_mask = h.alpha_mask.unwrap_or(0);
    let use_masks = h.masks.is_some() || matches!(h.bitcount, 16 | 32);
    for y in 0..height as usize {
        let src_row = if h.height < 0 { y } else { height as usize - 1 - y };
        let row = &bytes[h.pixels_at + src_row * stride..];
        for x in 0..width as usize {
            let at = x * bytes_pp;
            let px = match h.bitcount {
                24 => {
                    let b = row.get(at..at + 3).ok_or_else(|| DecodeError::Truncated("24bpp pixel".into()))?;
                    [b[2], b[1], b[0], 255]
                }
                16 | 32 if use_masks => {
                    let raw = if h.bitcount == 16 {
                        u32::from(u16::from_le_bytes([row[at], row[at + 1]]))
                    } else {
                        u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]])
                    };
                    let mut px = [0u8; 4];
                    for (k, mask) in masks.iter().enumerate() {
                        let (shift, bits) = mask_info(*mask);
                        px[k] = scale((raw & mask) >> shift, bits);
                    }
                    px[3] = if alpha_mask != 0 {
                        let (shift, bits) = mask_info(alpha_mask);
                        scale((raw & alpha_mask) >> shift, bits)
                    } else {
                        255
                    };
                    px
                }
                _ => return Err(DecodeError::Unsupported(format!("{}bpp direct color", h.bitcount))),
            };
            out[(y * width as usize + x) * 4..(y * width as usize + x) * 4 + 4].copy_from_slice(&px);
        }
    }
    let _ = issues;
    Ok(out)
}

/// Decode an RLE4/RLE8 stream into palette indices (bottom-up order).
fn decode_rle(bytes: &[u8], h: &Header, issues: &mut Vec<Issue>) -> Result<Vec<u8>, DecodeError> {
    let width = h.width as usize;
    let height = h.height.unsigned_abs() as usize;
    let mut out = vec![0u8; width * height];
    let (mut x, mut y) = (0usize, 0usize);
    let mut at = h.pixels_at;
    let end = h.pixels_end;
    let bpp = h.bitcount;
    let mut eof = false;

    while at + 1 < end {
        let count = bytes[at];
        let value = bytes[at + 1];
        at += 2;
        if count > 0 {
            // Encoded run: RLE8 repeats one index, RLE4 repeats a nibble pair.
            if y >= height {
                return Err(DecodeError::Rle("run past the last row".into()));
            }
            for k in 0..count as usize {
                if x >= width {
                    break;
                }
                let idx = if bpp == 8 {
                    value
                } else if k % 2 == 0 {
                    value >> 4
                } else {
                    value & 0x0F
                };
                out[y * width + x] = idx;
                x += 1;
            }
        } else {
            match value {
                0 => {
                    // End of line.
                    x = 0;
                    y += 1;
                }
                1 => {
                    eof = true;
                    break;
                }
                2 => {
                    // Delta: the next two bytes move the cursor.
                    let (dx, dy) = match bytes.get(at..at + 2) {
                        Some(d) => (d[0] as usize, d[1] as usize),
                        None => return Err(DecodeError::Rle("truncated delta escape".into())),
                    };
                    at += 2;
                    x += dx;
                    y += dy;
                    if x > width || y > height {
                        return Err(DecodeError::Rle(format!("delta escape moves to ({x},{y}) outside {width}x{height}")));
                    }
                }
                n => {
                    // Absolute run: n indices (nibbles for RLE4), word padded.
                    let byte_count = if bpp == 8 { n as usize } else { (n as usize + 1) / 2 };
                    let data = bytes.get(at..at + byte_count).ok_or_else(|| DecodeError::Rle("truncated absolute run".into()))?;
                    at += byte_count + (byte_count % 2);
                    for k in 0..n as usize {
                        if x >= width {
                            break;
                        }
                        let idx = if bpp == 8 {
                            data[k]
                        } else if k % 2 == 0 {
                            data[k / 2] >> 4
                        } else {
                            data[k / 2] & 0x0F
                        };
                        out[y * width + x] = idx;
                        x += 1;
                    }
                }
            }
        }
    }
    if !eof {
        issues.push(Issue::new(Severity::Warning, "bmp.rle", "RLE stream ended without an EOF marker"));
    }
    // RLE is always bottom-up: flip into top-down order.
    let mut flipped = vec![0u8; out.len()];
    for row in 0..height {
        flipped[row * width..(row + 1) * width].copy_from_slice(&out[(height - 1 - row) * width..(height - row) * width]);
    }
    Ok(flipped)
}
