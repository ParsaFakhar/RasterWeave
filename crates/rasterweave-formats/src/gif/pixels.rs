//! GIF pixel-index editing and LZW re-encoding (F030; inventory G24;
//! GIF89a spec S10, Appendix F).
//!
//! Mirrors `bmp::pixels` / `png::pixels`: decoding stays separate from
//! editing, and re-encoding replaces one image's LZW code stream in a single
//! undoable transaction. GIF has no per-image byte-count header, so the only
//! dependent field is the LZW minimum code size — it is raised in the same
//! transaction when an edited index needs more literal bits (D024 analog).
//! The structure tree is re-parsed afterwards (D015).
//!
//! [`encode_lzw`] is RasterWeave's own GIF LZW compressor (variable-width
//! codes, clear-before-overflow, LSB-first packing). It is the inverse of
//! [`crate::gif::decode::decode_lzw`]; the `oracle-gif` feature checks it
//! against weezl in both directions. Index editing never depends on a
//! library decoder (TASK 3.12).

use std::collections::HashMap;

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationOp, OpOutcome};
use rasterweave_core::tree::FieldValue;
use rasterweave_core::validation::Severity;

use crate::gif::decode::{chunk_sub_blocks, lzw_data_span, decode_gif, GifFrame};
use crate::gif::edit::{resync_tree, EditError};

/// Errors from GIF pixel-index editing. All are values; a failed edit
/// changes nothing (transactions roll back).
#[derive(Debug, thiserror::Error)]
pub enum PixelError {
    #[error(transparent)]
    Mutation(#[from] rasterweave_core::ops::MutationError),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error("image is not decodable: {0}")]
    NotDecodable(String),
    #[error("frame {index} does not exist ({count} frames decoded)")]
    NoFrame { index: usize, count: usize },
    #[error("pixel ({x},{y}) is outside {width}x{height}")]
    OutOfBounds { x: u32, y: u32, width: u32, height: u32 },
    #[error("palette index {index} out of range ({entries} entries)")]
    PaletteIndexOutOfRange { index: u8, entries: usize },
    #[error("LZW minimum code size {0} outside the GIF range 2..=8")]
    BadCodeSize(u8),
    #[error("pixel index {index} needs more than {bits} literal bits")]
    IndexTooLarge { index: u8, bits: u8 },
    #[error("unsupported for this image: {0}")]
    Unsupported(String),
    #[error("arithmetic overflow while computing {what}")]
    Overflow { what: &'static str },
}

/// Result of one pixel-edit transaction.
#[derive(Debug, Clone)]
pub struct PixelEditOutcome {
    /// The stream-replacement op (last op of the transaction).
    pub outcome: OpOutcome,
    /// True when the edit used an explicitly permitted lossy conversion.
    pub lossy: bool,
    /// The LZW minimum code size actually used (may have been raised).
    pub min_code_size: u8,
}

// ---------------------------------------------------------------------------
// Convenience accessors on a decoded frame
// ---------------------------------------------------------------------------

fn check_coords(f: &GifFrame, x: u32, y: u32) -> Result<(), PixelError> {
    if x >= f.width || y >= f.height {
        return Err(PixelError::OutOfBounds { x, y, width: f.width, height: f.height });
    }
    Ok(())
}

/// Row-major pixel index at (`x`,`y`) of a decoded frame.
pub fn get_index(f: &GifFrame, x: u32, y: u32) -> Result<u8, PixelError> {
    check_coords(f, x, y)?;
    let at = (y as usize)
        .checked_mul(f.width as usize)
        .and_then(|v| v.checked_add(x as usize))
        .ok_or(PixelError::Overflow { what: "pixel offset" })?;
    f.indices.get(at).copied().ok_or(PixelError::Unsupported(
        "frame has fewer decoded pixels than its geometry (partial decode)".into(),
    ))
}

/// Set the row-major pixel index at (`x`,`y`). The index is a raw `u8`; it is
/// not checked against the palette here (GIF permits out-of-palette indices,
/// rendered transparent), but re-encoding raises the minimum code size to
/// fit it.
pub fn set_index(f: &mut GifFrame, x: u32, y: u32, index: u8) -> Result<(), PixelError> {
    check_coords(f, x, y)?;
    let at = (y as usize)
        .checked_mul(f.width as usize)
        .and_then(|v| v.checked_add(x as usize))
        .ok_or(PixelError::Overflow { what: "pixel offset" })?;
    let slot = f.indices.get_mut(at).ok_or(PixelError::Unsupported(
        "frame has fewer decoded pixels than its geometry (partial decode)".into(),
    ))?;
    *slot = index;
    Ok(())
}

/// RGBA8 color of a frame pixel: palette color, alpha 0 for the GCE
/// transparent index or an out-of-palette index.
pub fn rgba8(f: &GifFrame, x: u32, y: u32) -> Result<[u8; 4], PixelError> {
    let idx = get_index(f, x, y)?;
    if f.transparent == Some(idx) {
        return Ok([0, 0, 0, 0]);
    }
    match f.palette.get(usize::from(idx)) {
        Some(c) => Ok([c[0], c[1], c[2], 255]),
        None => Ok([0, 0, 0, 0]),
    }
}

// ---------------------------------------------------------------------------
// Interlace (forward) + LZW encoder
// ---------------------------------------------------------------------------

/// Gather row-major indices into GIF interlaced pass order (the inverse of
/// [`crate::gif::decode::deinterlace`]): passes start 0/step 8, 4/8, 2/4, 1/2.
pub fn interlace(src: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut out = Vec::new();
    if out.try_reserve(w.saturating_mul(h)).is_err() {
        return out;
    }
    for (start, step) in [(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
        let mut y = start;
        while y < h {
            if let Some(row) = src.get(y * w..(y + 1) * w) {
                out.extend_from_slice(row);
            }
            y += step;
        }
    }
    out
}

/// Smallest GIF minimum code size (2..=8) whose literal range covers
/// `max_index`.
fn mcs_for(max_index: u8) -> u8 {
    let mut m = 2u8;
    while m < 8 && (1u16 << m) <= u16::from(max_index) {
        m += 1;
    }
    m
}

/// LSB-first variable-width code writer.
struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    bits: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self { out: Vec::new(), acc: 0, bits: 0 }
    }
    fn write(&mut self, code: u16, width: u8) {
        self.acc |= u32::from(code) << self.bits;
        self.bits += u32::from(width);
        while self.bits >= 8 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.acc & 0xFF) as u8);
        }
        self.out
    }
}

/// Compress pixel indices into a GIF LZW code stream (no sub-block framing;
/// [`crate::gif::decode::replace_lzw_stream`] / [`chunk_sub_blocks`] add it).
///
/// Emits an initial clear, variable-width codes that grow one code later than
/// the decoder's dictionary (the encoder is one entry ahead), a clear whenever
/// the 12-bit table fills, and a final end-of-information code. Every index
/// must fit the literal range `0..2^min_code_size`.
pub fn encode_lzw(min_code_size: u8, indices: &[u8], limits: &Limits) -> Result<Vec<u8>, PixelError> {
    if !(2..=8).contains(&min_code_size) {
        return Err(PixelError::BadCodeSize(min_code_size));
    }
    let cc = 1u16 << min_code_size;
    let eoi = cc + 1;
    // Bound the output: worst case ~12 bits per input byte plus framing.
    let bound = (indices.len() as u64)
        .checked_mul(2)
        .and_then(|v| v.checked_add(64))
        .ok_or(PixelError::Overflow { what: "LZW output bound" })?;
    limits.check_alloc(bound).map_err(|e| PixelError::Unsupported(e.to_string()))?;

    let mut bw = BitWriter::new();
    let mut dict: HashMap<(u16, u8), u16> = HashMap::new();
    let mut width = min_code_size + 1;
    let mut next = cc + 2;

    bw.write(cc, width); // initial clear
    let Some((&first, rest)) = indices.split_first() else {
        bw.write(eoi, width); // empty image: clear + EOI
        return Ok(bw.finish());
    };
    if u16::from(first) >= cc {
        return Err(PixelError::IndexTooLarge { index: first, bits: min_code_size });
    }
    let mut prefix = u16::from(first);
    for &k in rest {
        if u16::from(k) >= cc {
            return Err(PixelError::IndexTooLarge { index: k, bits: min_code_size });
        }
        if let Some(&code) = dict.get(&(prefix, k)) {
            prefix = code;
            continue;
        }
        bw.write(prefix, width);
        if next == 4096 {
            // Table full: clear and reset; the (prefix,k) pair is dropped.
            bw.write(cc, width);
            dict.clear();
            next = cc + 2;
            width = min_code_size + 1;
        } else {
            dict.insert((prefix, k), next);
            next += 1;
            // The encoder is one dictionary entry ahead of the decoder, so
            // it grows the width one code later: next == 2^width + 1.
            if next == (1u16 << width) + 1 && width < 12 {
                width += 1;
            }
        }
        prefix = u16::from(k);
    }
    bw.write(prefix, width);
    bw.write(eoi, width);
    Ok(bw.finish())
}

// ---------------------------------------------------------------------------
// Transactional pixel editing
// ---------------------------------------------------------------------------

/// Decode the current document, let `edit` mutate frame `frame_index`'s
/// indices, re-encode its LZW stream, and replace it in one undoable
/// transaction. The minimum code size is raised in the same transaction when
/// an edited index needs more literal bits (D024). The tree is re-parsed
/// afterwards (D015).
///
/// Refuses documents/frames whose decode reports Error-severity issues or
/// that decoded only partially (a partial index buffer is never a re-encode
/// source). Interlaced frames are re-interlaced before compression.
pub fn edit_pixels<F>(
    editor: &mut Editor,
    limits: &Limits,
    frame_index: usize,
    edit: F,
) -> Result<PixelEditOutcome, PixelError>
where
    F: FnOnce(&mut GifFrame) -> Result<bool, PixelError>,
{
    let bytes = editor.materialize()?;
    let img = decode_gif(&bytes, limits);
    if let Some(e) = img.issues.iter().find(|i| i.severity == Severity::Error) {
        return Err(PixelError::NotDecodable(e.message.clone()));
    }
    let frame = img.frames.get(frame_index).ok_or(PixelError::NoFrame {
        index: frame_index,
        count: img.frames.len(),
    })?;
    if let Some(e) = frame.issues.iter().find(|i| i.severity == Severity::Error) {
        return Err(PixelError::NotDecodable(e.message.clone()));
    }
    if !frame.complete {
        return Err(PixelError::NotDecodable(format!(
            "frame {frame_index} decoded only {}/{} pixels",
            frame.indices.len(),
            (frame.width as u64) * (frame.height as u64)
        )));
    }
    let mut f = frame.clone();
    let lossy = edit(&mut f)?;

    let expected = (f.width as u64)
        .checked_mul(f.height as u64)
        .ok_or(PixelError::Overflow { what: "frame pixel count" })?;
    if f.indices.len() as u64 != expected {
        return Err(PixelError::Unsupported(
            "edit changed the pixel count; geometry edits go through SetField".into(),
        ));
    }
    let max_idx = f.indices.iter().copied().max().unwrap_or(0);
    let mcs = mcs_for(max_idx).max(f.min_code_size.min(8)).max(2);
    if !(2..=8).contains(&mcs) {
        return Err(PixelError::BadCodeSize(mcs));
    }

    let source = if f.interlace {
        interlace(&f.indices, f.width, f.height)
    } else {
        f.indices.clone()
    };
    let stream = encode_lzw(mcs, &source, limits)?;
    let chain = chunk_sub_blocks(&stream);

    let image = format!("gif/image[{frame_index}]");
    let payload_span = lzw_data_span(editor, &image)?;
    let mut ops = Vec::new();
    if mcs != f.min_code_size {
        // The min-code-size byte precedes the payload and the write is
        // length-preserving, so the payload span stays valid for the batch.
        ops.push(MutationOp::SetField {
            target: format!("{image}/image_data/lzw_header/min_code_size"),
            value: FieldValue::U8(mcs),
        });
    }
    ops.push(MutationOp::RawReplace { range: payload_span, bytes: chain });
    let mut outcomes = editor.apply_many(&ops)?;
    let outcome = outcomes.pop().ok_or(PixelError::Unsupported("no ops applied".into()))?;
    resync_tree(editor)?;
    Ok(PixelEditOutcome { outcome, lossy, min_code_size: mcs })
}

/// Re-encode a frame's existing pixels without changing any index
/// (normalises the LZW packing). Still one undoable transaction.
pub fn reencode_frame(
    editor: &mut Editor,
    limits: &Limits,
    frame_index: usize,
) -> Result<PixelEditOutcome, PixelError> {
    edit_pixels(editor, limits, frame_index, |_| Ok(false))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::decode::{self, decode_lzw, read_lzw_stream};
    use crate::gif::fixture::*;
    use crate::gif::parse::parse_gif;
    use rasterweave_core::ops::Editor;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_gif(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    fn lcg(seed: &mut u64) -> u8 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as u8
    }

    #[test]
    fn encode_decode_roundtrip_all_sizes() {
        for mcs in 2u8..=8 {
            let mask = ((1u32 << mcs) - 1) as u8;
            for len in [0usize, 1, 2, 100, 1000, 5000, 20000] {
                let mut seed = 0xBEEFu64 ^ u64::from(mcs) ^ len as u64;
                let indices: Vec<u8> = (0..len).map(|_| lcg(&mut seed) & mask).collect();
                let enc = encode_lzw(mcs, &indices, &Limits::default()).unwrap();
                let out = decode_lzw(mcs, &enc, len as u64, &Limits::default());
                assert_eq!(out.indices, indices, "mcs {mcs} len {len}");
                assert!(out.complete, "mcs {mcs} len {len}: {:?}", out.issues);
            }
        }
    }

    #[test]
    fn encode_repetitive_and_clear_overflow() {
        // Long run forces dictionary growth past 4096 -> clear codes.
        let indices: Vec<u8> = (0..30000u32).map(|i| (i % 4) as u8).collect();
        let enc = encode_lzw(2, &indices, &Limits::default()).unwrap();
        let out = decode_lzw(2, &enc, indices.len() as u64, &Limits::default());
        assert_eq!(out.indices, indices);
        assert!(out.complete, "{:?}", out.issues);
        // All-same index (maximal compression).
        let same = vec![3u8; 10000];
        let enc = encode_lzw(2, &same, &Limits::default()).unwrap();
        assert!(enc.len() < same.len() / 4);
        let out = decode_lzw(2, &enc, same.len() as u64, &Limits::default());
        assert_eq!(out.indices, same);
    }

    #[test]
    fn encode_rejects_bad_size_and_large_index() {
        assert!(matches!(encode_lzw(1, &[0], &Limits::default()), Err(PixelError::BadCodeSize(1))));
        assert!(matches!(encode_lzw(9, &[0], &Limits::default()), Err(PixelError::BadCodeSize(9))));
        // mcs=2 literals are 0..3; index 4 must be refused.
        assert!(matches!(
            encode_lzw(2, &[0, 4], &Limits::default()),
            Err(PixelError::IndexTooLarge { index: 4, .. })
        ));
    }

    #[test]
    fn interlace_inverse_of_deinterlace() {
        for (w, h) in [(1u32, 1u32), (4, 4), (5, 7), (2, 3), (8, 9)] {
            let row_major: Vec<u8> = (0..(w * h)).map(|i| (i % 251) as u8).collect();
            let pass = interlace(&row_major, w, h);
            let back = decode::deinterlace(&pass, w, h);
            assert_eq!(back, row_major, "{w}x{h}");
        }
    }

    #[test]
    fn accessors_and_bounds() {
        let img = decode_gif(&gif87a_minimal(), &Limits::default());
        let f = &img.frames[0];
        assert_eq!(get_index(f, 0, 0).unwrap(), 0);
        assert_eq!(rgba8(f, 0, 0).unwrap(), [0, 0, 0, 255]);
        assert!(get_index(f, 1, 0).is_err());
        let mut g = f.clone();
        set_index(&mut g, 0, 0, 1).unwrap();
        assert_eq!(get_index(&g, 0, 0).unwrap(), 1);
        assert!(set_index(&mut g, 0, 5, 0).is_err());
    }

    #[test]
    fn edit_pixels_minimal_roundtrip_and_undo() {
        let bytes = gif87a_minimal();
        let mut ed = editor_for(&bytes);
        let out = edit_pixels(&mut ed, &Limits::default(), 0, |f| {
            set_index(f, 0, 0, 1)?;
            Ok(false)
        })
        .unwrap();
        assert!(!out.lossy);
        let fresh = ed.materialize().unwrap();
        let img = decode_gif(&fresh, &Limits::default());
        assert_eq!(img.frames[0].indices, vec![1]);
        assert!(img.frames[0].complete);
        // Tree resynced: stream still readable.
        assert!(!read_lzw_stream(&ed, "gif/image[0]").unwrap().is_empty());
        // One undo restores the pristine file.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn edit_pixels_raises_min_code_size() {
        // Minimal fixture is mcs=2 (literals 0..3); setting index 200 forces
        // mcs=8 and updates the header in the same transaction.
        let mut ed = editor_for(&gif87a_minimal());
        let out = edit_pixels(&mut ed, &Limits::default(), 0, |f| {
            set_index(f, 0, 0, 200)?;
            Ok(false)
        })
        .unwrap();
        assert_eq!(out.min_code_size, 8);
        let fresh = ed.materialize().unwrap();
        let parsed = parse_gif(&fresh, &Limits::default());
        let v = parsed
            .tree
            .resolve_path("gif/image[0]/image_data/lzw_header/min_code_size")
            .and_then(|t| match t {
                rasterweave_core::tree::PathTarget::Field(n, i) => {
                    parsed.tree.node(n)?.fields.get(i).map(|f| f.value.clone())
                }
                _ => None,
            });
        assert_eq!(v, Some(FieldValue::U8(8)));
        let img = decode_gif(&fresh, &Limits::default());
        assert_eq!(img.frames[0].indices, vec![200]);
        // Single undo restores both the stream and the header byte.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), gif87a_minimal());
    }

    #[test]
    fn edit_pixels_interlaced_frame() {
        // 4x4 interlaced image whose row-major indices are 0..15: the
        // stream must hold pass-order rows [row0, row2, row1, row3].
        let mut codes = vec![256u16];
        for row in [0u16, 2, 1, 3] {
            for x in 0..4u16 {
                codes.push(row * 4 + x);
            }
        }
        codes.push(257);
        // pack at width 9 (mcs=8, no dictionary growth for 16 literals)
        let mut stream = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0u32;
        for c in &codes {
            acc |= u32::from(*c) << bits;
            bits += 9;
            while bits >= 8 {
                stream.push((acc & 0xFF) as u8);
                acc >>= 8;
                bits -= 8;
            }
        }
        if bits > 0 {
            stream.push((acc & 0xFF) as u8);
        }
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&lsd(4, 4, 0x83, 0, 0));
        let entries: Vec<[u8; 3]> = (0..16).map(|i| [i as u8, 0, 0]).collect();
        gif.extend_from_slice(&color_table(&entries));
        gif.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x40));
        gif.extend_from_slice(&image_data(8, &stream));
        gif.push(0x3B);

        let mut ed = editor_for(&gif);
        // Edit row-major (3,1) = index 7 -> 2; re-interlace must place it right.
        edit_pixels(&mut ed, &Limits::default(), 0, |f| {
            assert!(f.interlace);
            set_index(f, 3, 1, 2)?;
            Ok(false)
        })
        .unwrap();
        let fresh = ed.materialize().unwrap();
        let img = decode_gif(&fresh, &Limits::default());
        let f = &img.frames[0];
        assert!(f.complete, "{:?}", f.issues);
        assert_eq!(get_index(f, 3, 1).unwrap(), 2);
        assert_eq!(get_index(f, 0, 0).unwrap(), 0);
        assert_eq!(get_index(f, 2, 1).unwrap(), 6); // unchanged neighbour
    }

    #[test]
    fn edit_pixels_refusals() {
        let mut ed = editor_for(&gif87a_minimal());
        // Nonexistent frame.
        assert!(matches!(
            edit_pixels(&mut ed, &Limits::default(), 5, |_| Ok(false)),
            Err(PixelError::NoFrame { .. })
        ));
        // Partial frame (animated fixture frame 0 is intentionally partial).
        let mut ed2 = editor_for(&gif89a_animated());
        assert!(matches!(
            edit_pixels(&mut ed2, &Limits::default(), 0, |_| Ok(false)),
            Err(PixelError::NotDecodable(_))
        ));
        // Pixel-count change refused.
        let mut ed3 = editor_for(&gif87a_minimal());
        assert!(matches!(
            edit_pixels(&mut ed3, &Limits::default(), 0, |f| {
                f.indices.push(0);
                Ok(false)
            }),
            Err(PixelError::Unsupported(_))
        ));
    }

    #[test]
    fn reencode_frame_is_lossless() {
        let mut ed = editor_for(&gif87a_minimal());
        reencode_frame(&mut ed, &Limits::default(), 0).unwrap();
        let fresh = ed.materialize().unwrap();
        let img = decode_gif(&fresh, &Limits::default());
        assert_eq!(img.frames[0].indices, vec![0]);
        assert!(img.frames[0].complete);
    }

    // --- Differential oracle (feature oracle-gif) --------------------------

    #[cfg(feature = "oracle-gif")]
    #[test]
    fn oracle_weezl_decodes_our_encoding() {
        for mcs in 2u8..=8 {
            let mask = ((1u32 << mcs) - 1) as u8;
            for len in [1usize, 2, 100, 1000, 5000, 20000] {
                let mut seed = 0xD00Du64 ^ u64::from(mcs) ^ len as u64;
                let indices: Vec<u8> = (0..len).map(|_| lcg(&mut seed) & mask).collect();
                let enc = encode_lzw(mcs, &indices, &Limits::default()).unwrap();
                let back = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, mcs)
                    .decode(&enc)
                    .expect("weezl decodes our stream");
                assert_eq!(back, indices, "mcs {mcs} len {len}");
            }
        }
    }

    #[cfg(feature = "oracle-gif")]
    #[test]
    fn oracle_gif_crate_accepts_edited_file() {
        // Edit a weezl-encoded valid frame, then let the gif crate decode it.
        let mut seed = 7u64;
        let f0: Vec<u8> = (0..16).map(|_| lcg(&mut seed) % 4).collect();
        let s0 = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 2).encode(&f0).unwrap();
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&lsd(4, 4, 0x81, 0, 0));
        gif.extend_from_slice(&color_table(&[[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]]));
        gif.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x00));
        gif.extend_from_slice(&image_data(2, &s0));
        gif.push(0x3B);

        let mut ed = editor_for(&gif);
        edit_pixels(&mut ed, &Limits::default(), 0, |f| {
            set_index(f, 1, 1, 3)?;
            Ok(false)
        })
        .unwrap();
        let fresh = ed.materialize().unwrap();
        let mut decoder = gif::DecodeOptions::new()
            .read_info(&fresh[..])
            .expect("gif crate accepts the edited file");
        let frame = decoder.read_next_frame().expect("frame").expect("one frame");
        let mut want = f0.clone();
        want[1 * 4 + 1] = 3;
        assert_eq!(frame.buffer.to_vec(), want);
    }
}
