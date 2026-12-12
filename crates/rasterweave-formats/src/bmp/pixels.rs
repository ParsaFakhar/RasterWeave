//! BMP pixel/sample editing and re-encoding (F026; inventory B15, B17–B22).
//!
//! Mirrors `png::pixels`: decoding stays separate from editing, convenience
//! setters refuse lossy conversions unless [`Fidelity::AllowLossy`] is given,
//! and re-encoding replaces the pixel-array payload in one undoable
//! transaction. Dependent header values (`bfSize`, `biSizeImage`) are updated
//! explicitly inside that transaction so the logical document stays
//! decode-consistent for chained edits — the BMP analog of PNG's `build_chunk`
//! writing length+CRC into the replaced bytes (D024). Export-time recalc
//! policies (F025) still govern user-chosen inconsistencies (D021).
//!
//! RLE4/RLE8 streams are decoded by [`crate::bmp::decode`] (encoded runs,
//! absolute mode, EOL/EOF/delta escapes) and re-encoded here with encoded
//! runs + absolute mode + EOL/EOF. Delta escapes are never emitted because
//! re-encoding writes every pixel; streams that use them decode and
//! re-encode to the same image. Embedded PNG/JPEG payloads stay opaque:
//! pixel editing them is refused, never guessed.
//!
//! Palette entry insert/delete keeps `biClrUsed`, `bfOffBits` and `bfSize`
//! consistent in the same transaction (INFO and later variants only; CORE /
//! OS22X-short palettes have an implicit `2^bitcount` entry count).

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{NodeKind, PathTarget, Span};
use rasterweave_core::validation::Severity;

use crate::bmp::decode::{self, DecodeError, DecodedBmp};
use crate::bmp::fields;
use crate::bmp::parse::parse_bmp;
use crate::bmp::policy;

/// Errors from pixel/sample editing. All are values; a failed edit changes
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PixelError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error(transparent)]
    Decode(#[from] DecodeError),
    #[error("image is not decodable: {0}")]
    NotDecodable(String),
    #[error("pixel ({x},{y}) is outside {width}x{height}")]
    OutOfBounds { x: u32, y: u32, width: u32, height: u32 },
    #[error("palette index {index} out of range ({entries} entries)")]
    PaletteIndexOutOfRange { index: u16, entries: usize },
    #[error("{what} needs an explicit lossy edit (Fidelity::AllowLossy)")]
    LossyNotAllowed { what: String },
    #[error("unsupported for this image: {0}")]
    Unsupported(String),
    #[error("no pixel-array payload node in the tree; parse the document first")]
    NoPayload,
    #[error("arithmetic overflow while computing {what}")]
    Overflow { what: &'static str },
}

/// Whether a convenience conversion may discard information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fidelity {
    /// Refuse any edit that is not exactly representable (default-safe).
    LosslessOnly,
    /// Allow quantisation / nearest-palette conversion; the result reports
    /// `lossy`.
    AllowLossy,
}

/// Result of one convenience pixel edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelEdit {
    /// True when the requested RGBA8 value could not be represented exactly.
    pub lossy: bool,
}

fn check_coords(img: &DecodedBmp, x: u32, y: u32) -> Result<(), PixelError> {
    if x >= img.width || y >= img.height {
        return Err(PixelError::OutOfBounds { x, y, width: img.width, height: img.height });
    }
    Ok(())
}

/// RGBA8 projection of one pixel (top-down coordinates, row 0 = top).
pub fn rgba8(img: &DecodedBmp, x: u32, y: u32) -> Result<[u8; 4], PixelError> {
    check_coords(img, x, y)?;
    let at = (y as usize * img.width as usize + x as usize) * 4;
    let mut px = [0u8; 4];
    px.copy_from_slice(&img.rgba[at..at + 4]);
    Ok(px)
}

/// Palette index of one pixel (1/4/8bpp indexed images only).
pub fn get_index(img: &DecodedBmp, x: u32, y: u32) -> Result<u8, PixelError> {
    check_coords(img, x, y)?;
    let idx = img
        .indices
        .as_ref()
        .ok_or_else(|| PixelError::Unsupported("direct-color image has no palette indices".into()))?;
    Ok(idx[y as usize * img.width as usize + x as usize])
}

/// Set one palette index and refresh its RGBA projection. The index must
/// exist in the palette (out-of-range indices are a controlled inconsistency
/// reachable through raw byte edits, not through this convenience setter).
pub fn set_index(img: &mut DecodedBmp, x: u32, y: u32, index: u8) -> Result<(), PixelError> {
    check_coords(img, x, y)?;
    let entries = img.palette.len();
    if usize::from(index) >= entries {
        return Err(PixelError::PaletteIndexOutOfRange { index: u16::from(index), entries });
    }
    let indices = img
        .indices
        .as_mut()
        .ok_or_else(|| PixelError::Unsupported("direct-color image has no palette indices".into()))?;
    let at = y as usize * img.width as usize + x as usize;
    indices[at] = index;
    img.rgba[at * 4..at * 4 + 4].copy_from_slice(&img.palette[usize::from(index)]);
    Ok(())
}

/// Set one pixel from RGBA8, refusing lossy conversions unless
/// [`Fidelity::AllowLossy`] is passed. Returns whether the edit was lossy.
///
/// Exactness is evaluated per representation: palette entry match for
/// indexed images (nearest entry by squared RGBA distance otherwise, lowest
/// index wins), mask-bit representability for 16/32bpp direct color, and
/// effective alpha for representations without an alpha channel (24bpp, or
/// 32bpp without an alpha mask: alpha must be 255). The stored RGBA always
/// reflects what re-encoding will actually produce.
pub fn set_rgba8(
    img: &mut DecodedBmp,
    x: u32,
    y: u32,
    rgba: [u8; 4],
    fidelity: Fidelity,
) -> Result<PixelEdit, PixelError> {
    check_coords(img, x, y)?;
    let at = y as usize * img.width as usize + x as usize;
    if img.indices.is_some() {
        if img.palette.is_empty() {
            return Err(PixelError::Unsupported("indexed image has no palette entries".into()));
        }
        let exact_idx = img
            .palette
            .iter()
            .position(|e| e[..3] == rgba[..3] && e[3] == rgba[3]);
        let (idx, exact) = match exact_idx {
            Some(i) => (i, true),
            None => {
                let mut best = (u64::MAX, 0usize);
                for (i, e) in img.palette.iter().enumerate() {
                    let d: u64 = (0..4)
                        .map(|k| {
                            let dv = i64::from(e[k]) - i64::from(rgba[k]);
                            (dv * dv) as u64
                        })
                        .sum();
                    if d < best.0 {
                        best = (d, i);
                    }
                }
                (best.1, false)
            }
        };
        if !exact && fidelity == Fidelity::LosslessOnly {
            return Err(PixelError::LossyNotAllowed {
                what: format!("RGBA8 {rgba:?} has no exact palette entry"),
            });
        }
        set_index(img, x, y, idx as u8)?;
        return Ok(PixelEdit { lossy: !exact });
    }
    let mut out = rgba;
    let mut exact = true;
    match img.bitcount {
        24 => {
            // BGR bytes carry no alpha: only opaque RGBA8 is exact.
            exact = rgba[3] == 255;
            out[3] = 255;
        }
        16 | 32 => {
            for (c, slot) in out.iter_mut().enumerate() {
                let mask = if c < 3 { img.masks[c] } else { img.alpha_mask };
                if mask == 0 {
                    let fixed = if c == 3 { 255 } else { 0 };
                    exact &= rgba[c] == fixed;
                    *slot = fixed;
                } else {
                    let (_shift, bits) = decode::mask_info(mask);
                    let max = (1u64 << bits) - 1;
                    let native = ((u64::from(rgba[c]) * max + 127) / 255) as u32;
                    let back = decode::scale(native, bits);
                    exact &= back == rgba[c];
                    *slot = back;
                }
            }
        }
        other => {
            return Err(PixelError::Unsupported(format!("{other}bpp image has no editable pixels")));
        }
    }
    if !exact && fidelity == Fidelity::LosslessOnly {
        return Err(PixelError::LossyNotAllowed {
            what: format!("RGBA8 {rgba:?} on {}bpp (masks {:?}, alpha {:#x})", img.bitcount, img.masks, img.alpha_mask),
        });
    }
    img.rgba[at * 4..at * 4 + 4].copy_from_slice(&out);
    Ok(PixelEdit { lossy: !exact })
}

// ---------------------------------------------------------------------------
// Re-encoding (B17–B22)
// ---------------------------------------------------------------------------

/// Re-encode the uncompressed pixel array: 1/4/8bpp packed index rows or
/// 16/24/32bpp direct color, 4-byte row stride with zero padding, rows in
/// file order (bottom-up unless the image is top-down).
pub fn encode_pixel_array(img: &DecodedBmp) -> Result<Vec<u8>, PixelError> {
    if matches!(img.compression, 1 | 2) {
        return Err(PixelError::Unsupported("RLE image: use encode_rle".into()));
    }
    if matches!(img.compression, 4 | 5) {
        return Err(PixelError::Unsupported("embedded PNG/JPEG payload is opaque".into()));
    }
    let w = img.width as usize;
    let h = img.height as usize;
    let bpp = img.bitcount;
    let stride = usize::try_from(
        fields::row_stride(img.width, bpp).ok_or(PixelError::Overflow { what: "row stride" })?,
    )
    .map_err(|_| PixelError::Overflow { what: "row stride" })?;
    let total = stride.checked_mul(h).ok_or(PixelError::Overflow { what: "pixel array size" })?;
    let mut out = vec![0u8; total];
    for file_row in 0..h {
        let y = if img.top_down { file_row } else { h - 1 - file_row };
        let row = &mut out[file_row * stride..(file_row + 1) * stride];
        for x in 0..w {
            let si = y * w + x;
            match bpp {
                1 | 4 | 8 => {
                    let idx = img
                        .indices
                        .as_ref()
                        .ok_or_else(|| PixelError::Unsupported("indexed image without decoded indices".into()))?[si];
                    match bpp {
                        1 => row[x / 8] |= (idx & 1) << (7 - (x % 8)),
                        4 => row[x / 2] |= (idx & 0x0F) << if x % 2 == 0 { 4 } else { 0 },
                        _ => row[x] = idx,
                    }
                }
                24 => {
                    let p = &img.rgba[si * 4..si * 4 + 4];
                    row[x * 3..x * 3 + 3].copy_from_slice(&[p[2], p[1], p[0]]);
                }
                16 | 32 => {
                    let p = &img.rgba[si * 4..si * 4 + 4];
                    let mut raw = 0u32;
                    for (c, &v) in p.iter().enumerate() {
                        let mask = if c < 3 { img.masks[c] } else { img.alpha_mask };
                        if mask == 0 {
                            continue;
                        }
                        let (shift, bits) = decode::mask_info(mask);
                        let max = (1u64 << bits) - 1;
                        let native = ((u64::from(v) * max + 127) / 255) as u32;
                        raw |= (native << shift) & mask;
                    }
                    if bpp == 16 {
                        row[x * 2..x * 2 + 2].copy_from_slice(&(raw as u16).to_le_bytes());
                    } else {
                        row[x * 4..x * 4 + 4].copy_from_slice(&raw.to_le_bytes());
                    }
                }
                other => return Err(PixelError::Unsupported(format!("{other}bpp pixel array"))),
            }
        }
    }
    Ok(out)
}

/// Length of the equal-index run starting at `x`.
fn run_len(row: &[u8], x: usize) -> usize {
    let v = row[x];
    let mut n = 1;
    while x + n < row.len() && row[x + n] == v {
        n += 1;
    }
    n
}

/// Value byte of an encoded run of `n` equal indices starting at `x`.
/// RLE4 alternates the two nibbles, so a run of equal indices pairs the
/// index with itself (low nibble 0 for a single-pixel run).
fn run_value(row: &[u8], x: usize, n: usize, bpp: u16) -> u8 {
    let v = row[x];
    if bpp == 8 {
        v
    } else {
        let nib = v & 0x0F;
        if n >= 2 {
            (nib << 4) | nib
        } else {
            nib << 4
        }
    }
}

/// Re-encode an RLE8/RLE4 stream from the palette indices: encoded runs for
/// runs of ≥2, absolute mode otherwise, `00 00` end-of-line per row and
/// `00 01` end-of-file. RLE is always bottom-up. Absolute chunks shorter
/// than 3 pixels are emitted as single-pixel encoded runs (the absolute
/// mode requires ≥3 pixels). Delta escapes are never needed: every pixel
/// is written.
pub fn encode_rle(img: &DecodedBmp) -> Result<Vec<u8>, PixelError> {
    let bpp = img.bitcount;
    if !matches!(img.compression, 1 | 2) {
        return Err(PixelError::Unsupported("not an RLE image (use encode_pixel_array)".into()));
    }
    if !matches!(bpp, 4 | 8) {
        return Err(PixelError::Unsupported(format!("RLE at {bpp}bpp")));
    }
    let indices = img
        .indices
        .as_ref()
        .ok_or_else(|| PixelError::Unsupported("RLE image without decoded indices".into()))?;
    let w = img.width as usize;
    let h = img.height as usize;
    let mut out = Vec::new();
    for file_row in 0..h {
        let y = h - 1 - file_row; // RLE rows are stored bottom-up
        let row = &indices[y * w..(y + 1) * w];
        let mut x = 0usize;
        while x < w {
            let run = run_len(row, x);
            if run >= 2 {
                let n = run.min(255);
                out.push(n as u8);
                out.push(run_value(row, x, n, bpp));
                x += n;
            } else {
                // Accumulate an absolute chunk until a run of ≥2 starts,
                // 255 pixels are collected, or the row ends.
                let start = x;
                while x < w && x - start < 255 && run_len(row, x) < 2 {
                    x += 1;
                }
                let n = x - start;
                if n >= 3 {
                    out.push(0);
                    out.push(n as u8);
                    let bc = if bpp == 8 { n } else { (n + 1) / 2 };
                    let mut data = vec![0u8; bc];
                    for k in 0..n {
                        let idx = row[start + k];
                        if bpp == 8 {
                            data[k] = idx;
                        } else if k % 2 == 0 {
                            data[k / 2] |= (idx & 0x0F) << 4;
                        } else {
                            data[k / 2] |= idx & 0x0F;
                        }
                    }
                    out.extend_from_slice(&data);
                    if bc % 2 == 1 {
                        out.push(0); // word alignment
                    }
                } else {
                    for k in start..x {
                        out.push(1);
                        out.push(run_value(row, k, 1, bpp));
                    }
                }
            }
        }
        out.extend_from_slice(&[0x00, 0x00]); // end of line
    }
    out.extend_from_slice(&[0x00, 0x01]); // end of file
    Ok(out)
}

// ---------------------------------------------------------------------------
// Editor integration (B17–B22; D021/D024)
// ---------------------------------------------------------------------------

/// Re-parse the document after a byte-level edit and install fresh spans
/// (D015). Shared by pixel and palette editing.
pub(crate) fn resync_tree(editor: &mut Editor, limits: &Limits) -> Result<(), PixelError> {
    let fresh = editor.materialize()?;
    let parsed = parse_bmp(&fresh, limits);
    editor.set_tree(parsed.tree);
    Ok(())
}

/// Result of a high-level pixel edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixelEditOutcome {
    /// The payload-replacement op (last op of the transaction).
    pub outcome: OpOutcome,
    /// True when the edit used an explicitly permitted lossy conversion.
    pub lossy: bool,
}

fn stored_u32(bytes: &[u8], span: Span) -> Option<u32> {
    let s = usize::try_from(span.start).ok()?;
    let b = bytes.get(s..s + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn stored_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let b = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Decode the current document, let `edit` mutate the samples/indices,
/// re-encode the pixel array (packed or RLE), and replace it in one undoable
/// transaction. `bfSize` and `biSizeImage` are updated explicitly in the same
/// transaction when present and changed, so the document stays decodable for
/// chained edits (D024); `bfOffBits` is unchanged because the payload start
/// does not move. The structure tree is re-parsed afterwards (D015).
///
/// Refuses images whose decode reports Error-severity issues (partial
/// results are never re-encode sources) and embedded PNG/JPEG payloads.
pub fn edit_pixels<F>(editor: &mut Editor, limits: &Limits, edit: F) -> Result<PixelEditOutcome, PixelError>
where
    F: FnOnce(&mut DecodedBmp) -> Result<bool, PixelError>,
{
    let bytes = editor.materialize()?;
    let mut img = decode::decode_bmp(&bytes, limits)?;
    if let Some(e) = img.issues.iter().find(|i| i.severity == Severity::Error) {
        return Err(PixelError::NotDecodable(e.message.clone()));
    }
    let lossy = edit(&mut img)?;
    let payload = if matches!(img.compression, 1 | 2) {
        encode_rle(&img)?
    } else {
        encode_pixel_array(&img)?
    };

    let (payload_span, bf_size_span, sizeimage_span) = {
        let tree = editor.tree().ok_or(PixelError::NoPayload)?;
        let root = tree.node(tree.root()).ok_or(PixelError::NoPayload)?;
        let payload_node = root
            .children
            .iter()
            .filter_map(|&c| tree.node(c))
            .find(|n| n.kind == NodeKind::Payload)
            .ok_or(PixelError::NoPayload)?;
        if payload_node.label == "embedded" {
            return Err(PixelError::Unsupported("embedded PNG/JPEG payload is opaque".into()));
        }
        (
            payload_node.span,
            policy::field_span(tree, "bmp/file_header/bfSize"),
            policy::field_span_by_name(tree, "sizeimage"),
        )
    };

    let new_total = (bytes.len() as u64)
        .checked_sub(payload_span.len)
        .and_then(|v| v.checked_add(payload.len() as u64))
        .ok_or(PixelError::Overflow { what: "exported file size" })?;
    let mut ops = Vec::new();
    // Header fields precede the payload, so their spans stay valid for the
    // whole batch (SetField-style writes are length-preserving).
    if let Some(span) = bf_size_span {
        let v = u32::try_from(new_total)
            .map_err(|_| PixelError::Unsupported("bfSize cannot represent files of 4 GiB or more".into()))?;
        if stored_u32(&bytes, span) != Some(v) {
            ops.push(MutationOp::RawReplace { range: span, bytes: v.to_le_bytes().to_vec() });
        }
    }
    if let Some(span) = sizeimage_span {
        let v = u32::try_from(payload.len())
            .map_err(|_| PixelError::Unsupported("biSizeImage cannot represent payloads of 4 GiB or more".into()))?;
        if stored_u32(&bytes, span) != Some(v) {
            ops.push(MutationOp::RawReplace { range: span, bytes: v.to_le_bytes().to_vec() });
        }
    }
    ops.push(MutationOp::RawReplace { range: payload_span, bytes: payload });
    let mut outcomes = editor.apply_many(&ops)?;
    let outcome = outcomes.pop().ok_or(PixelError::NoPayload)?;
    resync_tree(editor, limits)?;
    Ok(PixelEditOutcome { outcome, lossy })
}

/// Re-encode the existing pixels without changing any sample (normalises
/// padding / RLE packing). Still one undoable transaction.
pub fn reencode(editor: &mut Editor, limits: &Limits) -> Result<PixelEditOutcome, PixelError> {
    edit_pixels(editor, limits, |_| Ok(false))
}

/// Insert a palette entry (file-order bytes: B, G, R, reserved) at `index`
/// (`index == entries` appends). Updates `biClrUsed`, `bfOffBits` and
/// `bfSize` in the same transaction. INFO and later variants only.
pub fn insert_palette_entry(editor: &mut Editor, index: usize, entry: [u8; 4]) -> Result<OpOutcome, PixelError> {
    palette_resize(editor, index, Some(entry))
}

/// Delete palette entry `index`. Pixel indices are not remapped: entries
/// after the deleted one shift down, so existing indices referencing them
/// change meaning (a controlled, documented consequence). Updates
/// `biClrUsed`, `bfOffBits` and `bfSize` in the same transaction.
pub fn delete_palette_entry(editor: &mut Editor, index: usize) -> Result<OpOutcome, PixelError> {
    palette_resize(editor, index, None)
}

fn palette_resize(editor: &mut Editor, index: usize, insert: Option<[u8; 4]>) -> Result<OpOutcome, PixelError> {
    let bytes = editor.materialize()?;
    let (pal_span, entry_size, bitcount, clrused_span, off_span, bf_span) = {
        let tree = editor.tree().ok_or(PixelError::NoPayload)?;
        let Some(PathTarget::Node(nid)) = tree.resolve_path("bmp/palette") else {
            return Err(PixelError::Unsupported("no palette node (direct-color or malformed image)".into()));
        };
        let node = tree.node(nid).ok_or(PixelError::NoPayload)?;
        if node.kind != NodeKind::Container {
            return Err(PixelError::Unsupported("palette node is malformed; raw editing only".into()));
        }
        let dib_at = if bytes.starts_with(b"BM") || bytes.starts_with(b"BA") { 14usize } else { 0 };
        let size = stored_u32(&bytes, Span::new(dib_at as u64, 4))
            .ok_or_else(|| PixelError::Unsupported("missing DIB header size dword".into()))?;
        let variant = fields::dib_variant(size)
            .ok_or_else(|| PixelError::Unsupported(format!("unknown DIB header size {size}")))?;
        if !variant.has_info_fields() {
            return Err(PixelError::Unsupported(
                "CORE/OS22X-short palettes have an implicit 2^bitcount entry count; resizing needs biClrUsed".into(),
            ));
        }
        let bitcount = stored_u16(&bytes, dib_at + 14)
            .ok_or_else(|| PixelError::Unsupported("missing bitcount field".into()))?;
        if !matches!(bitcount, 1 | 4 | 8) {
            return Err(PixelError::Unsupported(format!("palette at {bitcount}bpp")));
        }
        (
            node.span,
            variant.entry_size(),
            bitcount,
            policy::field_span_by_name(tree, "clrused"),
            policy::field_span(tree, "bmp/file_header/bfOffBits"),
            policy::field_span(tree, "bmp/file_header/bfSize"),
        )
    };
    if pal_span.len % entry_size != 0 {
        return Err(PixelError::Unsupported("palette span is not a whole number of entries".into()));
    }
    let entries = pal_span.len / entry_size;
    let clr_span = clrused_span
        .ok_or_else(|| PixelError::Unsupported("header has no biClrUsed field".into()))?;
    let stored_clr = stored_u32(&bytes, clr_span)
        .ok_or_else(|| PixelError::Unsupported("biClrUsed field unreadable".into()))?;
    let effective = if stored_clr > 0 { u64::from(stored_clr) } else { 1u64 << bitcount };
    let new_count = match insert {
        Some(_) => effective.checked_add(1),
        None => effective.checked_sub(1),
    }
    .ok_or(PixelError::Overflow { what: "palette entry count" })?;
    let max_entries = 1u64 << bitcount;
    if new_count > max_entries {
        return Err(PixelError::Unsupported(format!(
            "palette cannot exceed {max_entries} entries at {bitcount}bpp"
        )));
    }
    let idx = index as u64;
    let out_of_range = match insert {
        Some(_) => idx > entries,
        None => idx >= entries,
    };
    if out_of_range {
        return Err(PixelError::PaletteIndexOutOfRange {
            index: index.min(u16::MAX as usize) as u16,
            entries: entries as usize,
        });
    }
    let at = pal_span.start + idx * entry_size;
    let mut ops = Vec::new();
    match insert {
        Some(entry) => ops.push(MutationOp::RawInsert { at, bytes: entry.to_vec() }),
        None => ops.push(MutationOp::RawDelete { range: Span::new(at, entry_size) }),
    }
    // Header fields precede the palette, so their spans survive the
    // insert/delete unchanged.
    let count32 = u32::try_from(new_count).map_err(|_| PixelError::Overflow { what: "palette entry count" })?;
    ops.push(MutationOp::RawReplace { range: clr_span, bytes: count32.to_le_bytes().to_vec() });
    let es32 = u32::try_from(entry_size).map_err(|_| PixelError::Overflow { what: "palette entry size" })?;
    if let Some(off) = off_span {
        if let Some(v) = stored_u32(&bytes, off) {
            let nv = match insert {
                Some(_) => v.checked_add(es32),
                None => v.checked_sub(es32),
            }
            .ok_or_else(|| PixelError::Unsupported("bfOffBits cannot shrink by a palette entry".into()))?;
            ops.push(MutationOp::RawReplace { range: off, bytes: nv.to_le_bytes().to_vec() });
        }
    }
    if let Some(bf) = bf_span {
        let new_total = match insert {
            Some(_) => (bytes.len() as u64).checked_add(entry_size),
            None => (bytes.len() as u64).checked_sub(entry_size),
        }
        .ok_or(PixelError::Overflow { what: "exported file size" })?;
        let v = u32::try_from(new_total)
            .map_err(|_| PixelError::Unsupported("bfSize cannot represent files of 4 GiB or more".into()))?;
        ops.push(MutationOp::RawReplace { range: bf, bytes: v.to_le_bytes().to_vec() });
    }
    let outcomes = editor.apply_many(&ops)?;
    let first = outcomes.first().cloned().ok_or(PixelError::NoPayload)?;
    resync_tree(editor, &Limits::default())?;
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bmp::fixture::*;
    use crate::bmp::parse::BmpAdapter;
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::ops::Editor;
    use rasterweave_core::validation::RecalcPolicy;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_bmp(bytes, &Limits::default());
        Editor::new(Arc::from(bytes)).with_tree(parsed.tree)
    }

    fn decoded(bytes: &[u8]) -> DecodedBmp {
        decode::decode_bmp(bytes, &Limits::default()).unwrap()
    }

    fn edit_one(editor: &mut Editor, x: u32, y: u32, rgba: [u8; 4], fidelity: Fidelity) -> PixelEditOutcome {
        edit_pixels(editor, &Limits::default(), move |img| {
            Ok(set_rgba8(img, x, y, rgba, fidelity)?.lossy)
        })
        .unwrap()
    }

    #[test]
    fn rgba8_and_index_access_8bpp() {
        let img = decoded(&bmp_8bpp());
        // Top-down: y0 = file row 1 = indices [2, 3]; y1 = [0, 1].
        assert_eq!(get_index(&img, 0, 0).unwrap(), 2);
        assert_eq!(get_index(&img, 1, 1).unwrap(), 1);
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [90, 80, 70, 255]);
        assert!(rgba8(&img, 2, 0).is_err());
        assert!(get_index(&img, 0, 9).is_err());
    }

    #[test]
    fn set_index_updates_rgba_and_packing() {
        let mut img = decoded(&bmp_8bpp());
        set_index(&mut img, 0, 0, 1).unwrap();
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [60, 50, 40, 255]);
        assert!(set_index(&mut img, 0, 0, 4).is_err()); // 4 entries
        let enc = encode_pixel_array(&img).unwrap();
        // file row0 = y1 = [0,1], row1 = y0 = [1,3]; stride 4, zero pad.
        assert_eq!(enc, vec![0, 1, 0, 0, 1, 3, 0, 0]);
    }

    #[test]
    fn edit_pixels_24bpp_end_to_end_and_undo() {
        let original = bmp_24bpp();
        let mut ed = editor_for(&original);
        let out = edit_one(&mut ed, 0, 0, [200, 100, 50, 255], Fidelity::LosslessOnly);
        assert!(!out.lossy);
        let modified = ed.materialize().unwrap();
        assert_eq!(modified.len(), 70);
        // Top-left pixel lives in file row 1 (bottom-up): offset 54 + 8.
        assert_eq!(&modified[62..65], &[50, 100, 200]);
        // Dependent values stay consistent (same length here).
        assert_eq!(&modified[2..6], &70u32.to_le_bytes());
        assert_eq!(&modified[34..38], &16u32.to_le_bytes());
        let img = decoded(&modified);
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [200, 100, 50, 255]);
        // One transaction -> one undo restores the pristine bytes.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), original);
    }

    #[test]
    fn edit_pixels_8bpp_index_path() {
        let mut ed = editor_for(&bmp_8bpp());
        let out = edit_pixels(&mut ed, &Limits::default(), |img| {
            set_index(img, 1, 0, 0)?;
            Ok(false)
        })
        .unwrap();
        assert!(!out.lossy);
        let modified = ed.materialize().unwrap();
        assert_eq!(modified.len(), 78);
        assert_eq!(&modified[10..14], &70u32.to_le_bytes()); // bfOffBits unchanged
        let img = decoded(&modified);
        assert_eq!(get_index(&img, 1, 0).unwrap(), 0);
        assert_eq!(get_index(&img, 0, 0).unwrap(), 2); // untouched
    }

    #[test]
    fn edit_pixels_1bpp_packing() {
        let mut ed = editor_for(&bmp_1bpp());
        edit_pixels(&mut ed, &Limits::default(), |img| {
            set_index(img, 0, 0, 1)?;
            Ok(false)
        })
        .unwrap();
        let modified = ed.materialize().unwrap();
        // y0 = file row 1 was 0b0101_0000; setting (0,0) -> 0b1101_0000.
        assert_eq!(modified[66], 0b1101_0000);
        assert_eq!(modified[62], 0b1010_0000); // bottom row untouched
    }

    #[test]
    fn topdown_row_order_preserved() {
        let mut ed = editor_for(&bmp_topdown());
        edit_one(&mut ed, 0, 0, [200, 100, 50, 255], Fidelity::LosslessOnly);
        let modified = ed.materialize().unwrap();
        // Top-down: (0,0) is file row 0, offset 54.
        assert_eq!(&modified[54..57], &[50, 100, 200]);
        assert_eq!(&modified[62..65], &[7, 8, 9]); // row 1 untouched
        assert!(decoded(&modified).top_down);
    }

    #[test]
    fn bitfields16_exact_and_lossy_paths() {
        let mut img = decoded(&bmp_bitfields16());
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [255, 0, 0, 255]);
        // 255 is exactly representable in 5 bits (31 -> 255).
        let e = set_rgba8(&mut img, 0, 0, [255, 0, 0, 255], Fidelity::LosslessOnly).unwrap();
        assert!(!e.lossy);
        // 1 quantises to 0 in 5 bits: refused without AllowLossy.
        assert!(set_rgba8(&mut img, 0, 0, [1, 0, 0, 255], Fidelity::LosslessOnly).is_err());
        let e = set_rgba8(&mut img, 0, 0, [1, 0, 0, 255], Fidelity::AllowLossy).unwrap();
        assert!(e.lossy);
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [0, 0, 0, 255]);
        let enc = encode_pixel_array(&img).unwrap();
        assert_eq!(&enc[4..6], &[0, 0]); // top row first pixel now 0x0000
    }

    #[test]
    fn v5_alpha_mask_edit() {
        let mut ed = editor_for(&bmp_v5());
        let out = edit_one(&mut ed, 0, 0, [1, 2, 3, 128], Fidelity::LosslessOnly);
        assert!(!out.lossy); // 8-bit masks: exact
        let modified = ed.materialize().unwrap();
        assert_eq!(&modified[146..150], &[3, 2, 1, 128]); // BGRA, file row 1 (stride 8)
        assert_eq!(rgba8(&decoded(&modified), 0, 0).unwrap(), [1, 2, 3, 128]);
    }

    #[test]
    fn rle8_edit_roundtrip_and_dependent_updates() {
        let original = bmp_rle8();
        let mut ed = editor_for(&original);
        edit_pixels(&mut ed, &Limits::default(), |img| {
            set_index(img, 0, 0, 3)?;
            Ok(false)
        })
        .unwrap();
        let modified = ed.materialize().unwrap();
        // New stream: run(2,1) EOL, run(1,3) run(1,2) EOL, EOF = 12 bytes.
        let stream = &modified[70..];
        assert_eq!(stream, &[2, 1, 0, 0, 1, 3, 1, 2, 0, 0, 0, 1]);
        assert_eq!(&modified[2..6], &82u32.to_le_bytes()); // bfSize 78 -> 82
        assert_eq!(&modified[34..38], &12u32.to_le_bytes()); // sizeimage 8 -> 12
        let img = decoded(&modified);
        assert_eq!(get_index(&img, 0, 0).unwrap(), 3);
        assert_eq!(get_index(&img, 1, 0).unwrap(), 2);
        assert_eq!(get_index(&img, 0, 1).unwrap(), 1);
        // Length-changing edit is still one undoable transaction.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), original);
    }

    fn bmp_rle4_fixture() -> Vec<u8> {
        let mut out = file_header(84, 70);
        out.extend_from_slice(&info_header(4, 2, 4, 2, 14, 4));
        out.extend_from_slice(&palette_rgbquad(&[[10, 20, 30, 0], [40, 50, 60, 0], [70, 80, 90, 0], [100, 110, 120, 0]]));
        // bottom row: run(4, 0x11); top row: absolute(3) [2,3,0] + run(1, 3).
        out.extend_from_slice(&[0x04, 0x11, 0x00, 0x00, 0x00, 0x03, 0x23, 0x00, 0x01, 0x30, 0x00, 0x00, 0x00, 0x01]);
        out
    }

    #[test]
    fn rle4_decode_edit_reencode() {
        let fixture = bmp_rle4_fixture();
        let img = decoded(&fixture);
        assert_eq!(img.indices.as_ref().unwrap(), &[2, 3, 0, 3, 1, 1, 1, 1]);
        let mut ed = editor_for(&fixture);
        edit_pixels(&mut ed, &Limits::default(), |img| {
            set_index(img, 3, 0, 1)?;
            Ok(false)
        })
        .unwrap();
        let modified = ed.materialize().unwrap();
        let img2 = decoded(&modified);
        assert_eq!(img2.indices.as_ref().unwrap(), &[2, 3, 0, 1, 1, 1, 1, 1]);
        // Re-encoding the edited image again is stable (idempotent pixels).
        let stream = encode_rle(&img2).unwrap();
        let mut ed2 = editor_for(&modified);
        reencode(&mut ed2, &Limits::default()).unwrap();
        let again = ed2.materialize().unwrap();
        assert_eq!(&again[70..70 + stream.len()], &stream[..]);
    }

    #[test]
    fn rle8_high_indices_are_full_bytes() {
        // Regression: RLE8 indices must not be masked to the low nibble.
        let palette: Vec<[u8; 4]> = (0..=255u32).map(|i| [i as u8, 0, 0, 0]).collect();
        let mut out = file_header(1086, 1078);
        out.extend_from_slice(&info_header(2, 2, 8, 1, 8, 256));
        out.extend_from_slice(&palette_rgbquad(&palette));
        out.extend_from_slice(&[0x02, 0xAB, 0x00, 0x00, 0x02, 0xCD, 0x00, 0x01]);
        let img = decoded(&out);
        assert_eq!(get_index(&img, 0, 0).unwrap(), 0xCD);
        assert_eq!(get_index(&img, 0, 1).unwrap(), 0xAB);
        assert_eq!(rgba8(&img, 0, 0).unwrap(), [0, 0, 0xCD, 255]);
    }

    #[test]
    fn rle8_delta_escape_decode() {
        let mut out = file_header(95, 86);
        out.extend_from_slice(&info_header(4, 2, 8, 1, 9, 8));
        out.extend_from_slice(&palette_rgbquad(&[[0, 0, 0, 0]; 8]));
        // run(1,5) at bottom (0,0); delta (+1,+1) -> top (2,0); run(1,7); EOF.
        out.extend_from_slice(&[0x01, 0x05, 0x00, 0x02, 0x01, 0x01, 0x01, 0x07, 0x00, 0x01]);
        let img = decoded(&out);
        assert_eq!(img.indices.as_ref().unwrap(), &[0, 0, 7, 0, 5, 0, 0, 0]);
    }

    #[test]
    fn embedded_payload_refused() {
        let mut ed = editor_for(&bmp_embedded_png());
        let err = edit_pixels(&mut ed, &Limits::default(), |_| Ok(false)).unwrap_err();
        assert!(matches!(err, PixelError::Decode(DecodeError::Unsupported(_))), "{err:?}");
        // Nothing changed.
        assert_eq!(ed.materialize().unwrap(), bmp_embedded_png());
    }

    #[test]
    fn headerless_and_core_edits() {
        let mut ed = editor_for(&bmp_headerless());
        edit_one(&mut ed, 0, 0, [200, 100, 50, 255], Fidelity::LosslessOnly);
        let modified = ed.materialize().unwrap();
        assert_eq!(modified.len(), 56); // no file header to update
        assert_eq!(&modified[48..51], &[50, 100, 200]);

        let mut ed = editor_for(&bmp_core());
        edit_pixels(&mut ed, &Limits::default(), |img| {
            set_index(img, 0, 0, 1)?;
            Ok(false)
        })
        .unwrap();
        let modified = ed.materialize().unwrap();
        assert_eq!(modified.len(), 40);
        assert_eq!(modified[36], 0b1100_0000); // CORE 1bpp, file row 1
        assert_eq!(&modified[2..6], &40u32.to_le_bytes());
    }

    #[test]
    fn palette_insert_delete_keeps_dependent_values() {
        let mut ed = editor_for(&bmp_8bpp());
        insert_palette_entry(&mut ed, 4, [1, 2, 3, 0]).unwrap();
        let modified = ed.materialize().unwrap();
        assert_eq!(modified.len(), 82);
        assert_eq!(&modified[2..6], &82u32.to_le_bytes()); // bfSize
        assert_eq!(&modified[10..14], &74u32.to_le_bytes()); // bfOffBits
        assert_eq!(&modified[46..50], &5u32.to_le_bytes()); // clrused
        let img = decoded(&modified);
        assert_eq!(img.palette.len(), 5);
        assert_eq!(img.palette[4], [3, 2, 1, 255]);
        assert_eq!(get_index(&img, 0, 0).unwrap(), 2); // indices untouched

        delete_palette_entry(&mut ed, 0).unwrap();
        let modified = ed.materialize().unwrap();
        assert_eq!(modified.len(), 78);
        assert_eq!(&modified[10..14], &70u32.to_le_bytes());
        assert_eq!(&modified[46..50], &4u32.to_le_bytes());
        let img = decoded(&modified);
        assert_eq!(img.palette.len(), 4);
        assert_eq!(img.palette[0], [60, 50, 40, 255]); // old entry 1 shifted down
        ed.undo().unwrap(); // delete is one transaction
        assert_eq!(ed.materialize().unwrap().len(), 82);
    }

    #[test]
    fn palette_resize_refusals() {
        let mut ed = editor_for(&bmp_core());
        assert!(insert_palette_entry(&mut ed, 0, [0, 0, 0, 0]).is_err()); // implicit count
        let mut ed = editor_for(&bmp_8bpp());
        assert!(insert_palette_entry(&mut ed, 5, [0, 0, 0, 0]).is_err()); // index > entries
        assert!(delete_palette_entry(&mut ed, 4).is_err()); // index == entries
        // 8bpp palette is capped at 256 entries.
        let palette: Vec<[u8; 4]> = (0..256).map(|_| [0, 0, 0, 0]).collect();
        let mut full = file_header(54 + 1024 + 8, 54 + 1024);
        full.extend_from_slice(&info_header(2, 2, 8, 0, 8, 256));
        full.extend_from_slice(&palette_rgbquad(&palette));
        full.extend_from_slice(&[0, 1, 0, 0, 2, 3, 0, 0]);
        let mut ed = editor_for(&full);
        assert!(insert_palette_entry(&mut ed, 256, [0, 0, 0, 0]).is_err());
    }

    #[test]
    fn reencode_preserves_pixels() {
        let original = bmp_24bpp();
        let before = decoded(&original);
        let mut ed = editor_for(&original);
        let out = reencode(&mut ed, &Limits::default()).unwrap();
        assert!(!out.lossy);
        let after = decoded(&ed.materialize().unwrap());
        assert_eq!(before.rgba, after.rgba);
    }

    #[test]
    fn export_policy_still_overrides_after_pixel_edit() {
        let mut ed = editor_for(&bmp_24bpp());
        edit_one(&mut ed, 0, 0, [200, 100, 50, 255], Fidelity::LosslessOnly);
        // The document keeps the consistent value; export policies (F025)
        // can still write a controlled inconsistency (D021).
        ed.policies_mut().set("bmp.bf_size", RecalcPolicy::Explicit(999));
        let exported = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(&exported[2..6], &999u32.to_le_bytes());
        assert_eq!(&ed.materialize().unwrap()[2..6], &70u32.to_le_bytes());
    }

    #[test]
    fn lossy_flag_propagates_through_edit_pixels() {
        let mut ed = editor_for(&bmp_8bpp());
        let out = edit_one(&mut ed, 0, 0, [1, 2, 3, 255], Fidelity::AllowLossy);
        assert!(out.lossy); // nearest palette entry, not exact
        let out = edit_one(&mut ed, 0, 0, [90, 80, 70, 255], Fidelity::LosslessOnly);
        assert!(!out.lossy); // exact entry 2
    }

    #[test]
    fn truncated_image_refused_without_changes() {
        let original = bmp_24bpp();
        let mut truncated = original.clone();
        truncated.truncate(60); // pixel array incomplete
        let mut ed = editor_for(&truncated);
        assert!(edit_pixels(&mut ed, &Limits::default(), |_| Ok(false)).is_err());
        assert_eq!(ed.materialize().unwrap(), truncated);
    }
}
