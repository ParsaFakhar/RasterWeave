//! Raw filtered-scanline access and editing (F021; inventory P22/P23; TASK
//! category L; W3C PNG §13 filtering / §8 interlace).
//!
//! This layer works on the *inflated but still filtered* byte stream: it
//! never unfilters, reconstructs, or scatters pixels. That makes it the
//! tool for editing filter selectors and residual bytes directly, and for
//! seeing the reconstruction parameters (bpp, row bytes, pass layout)
//! without a full decode.
//!
//! - [`FilteredLayout`]: exact position of every row's selector byte and
//!   residual range in the inflated stream, from IHDR alone.
//! - [`read_filtered`]: IDAT concat + tolerant inflate (complete streams
//!   only; bytes after the scanline layout are preserved as a tail).
//! - [`edit_filtered`]: mutate selectors/residuals, re-deflate at the chosen
//!   zlib level, replace the IDAT run (one `RawReplace`), re-parse the tree.
//! - [`set_filter_selector`], [`overwrite_residual`]: convenience wrappers.
//!
//! Editing a selector deliberately changes reconstruction (that is its
//! purpose); overwriting residual bytes with the same filter leaves the
//! rest of the image untouched. Decoding is never required for access.

use std::ops::Range;

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, OpOutcome};

use crate::png::decode::{self, ImageHeader, Pass};
use crate::png::idat;
use crate::png::pixels::{self, EncodeOptions, PixelError};

/// One encoded scanline within the filtered stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredRow {
    /// Adam7 pass index (0 for non-interlaced images).
    pub pass: usize,
    /// Row index inside that pass.
    pub pass_row: u32,
    /// Image row this pass row scatters to.
    pub image_y: u32,
    /// Offset of the filter selector byte in the inflated stream.
    pub filter_at: usize,
    /// Residual (filtered) bytes, excluding the selector.
    pub residual: Range<usize>,
    /// Pass width in pixels (row width of the residual).
    pub pass_width: u32,
}

/// Reconstruction parameters and per-row offsets for a PNG, derived from
/// IHDR without inflating or unfiltering anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredLayout {
    pub width: u32,
    pub height: u32,
    pub depth: u8,
    pub color_type: u8,
    pub channels: u8,
    pub interlace: bool,
    /// Filter unit: bytes per complete pixel, at least 1 (PNG §13.2).
    pub bpp: usize,
    pub rows: Vec<FilteredRow>,
    /// Exact filtered-stream length for these rows.
    pub total_len: usize,
}

impl FilteredLayout {
    /// Build the layout from an IHDR description.
    pub fn new(hdr: ImageHeader) -> Result<Self, PixelError> {
        if hdr.width == 0 || hdr.height == 0 || hdr.channels == 0 {
            return Err(PixelError::Unsupported("zero-sized or channel-less image header".into()));
        }
        let passes: Vec<Pass> = if hdr.interlace {
            decode::adam7_passes(hdr.width, hdr.height)
        } else {
            vec![Pass { xstart: 0, ystart: 0, xstep: 1, ystep: 1, width: hdr.width, height: hdr.height }]
        };
        let bpp = ((hdr.channels as usize * hdr.depth as usize).div_ceil(8)).max(1);
        let mut rows = Vec::new();
        let mut offset = 0usize;
        for (pi, p) in passes.iter().enumerate() {
            let Some(prb) = decode::row_bytes(p.width, hdr.channels, hdr.depth) else {
                return Err(PixelError::Unsupported("pass row size overflow".into()));
            };
            let prb = usize::try_from(prb)
                .map_err(|_| PixelError::Unsupported("pass row size does not fit usize".into()))?;
            for r in 0..p.height {
                let filter_at = offset;
                let end = filter_at + 1 + prb;
                rows.push(FilteredRow {
                    pass: pi,
                    pass_row: r,
                    image_y: p.ystart + r * p.ystep,
                    filter_at,
                    residual: filter_at + 1..end,
                    pass_width: p.width,
                });
                offset = end;
            }
        }
        Ok(Self {
            width: hdr.width,
            height: hdr.height,
            depth: hdr.depth,
            color_type: hdr.color_type,
            channels: hdr.channels,
            interlace: hdr.interlace,
            bpp,
            rows,
            total_len: offset,
        })
    }

    /// Bytes needed for the residual of row `i`.
    pub fn residual_len(&self, row: usize) -> Option<usize> {
        self.rows.get(row).map(|r| r.residual.len())
    }
}

/// Inflated filtered stream plus its row layout. `data` may contain a tail
/// after `layout.total_len`; that tail is preserved verbatim on write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredScanlines {
    pub layout: FilteredLayout,
    data: Vec<u8>,
    tail_len: usize,
}

impl FilteredScanlines {
    fn check_row(&self, row: usize) -> Result<&FilteredRow, PixelError> {
        self.layout.rows.get(row).ok_or(PixelError::RowOutOfRange { row, rows: self.layout.rows.len() })
    }

    /// Full inflated stream (scanlines + preserved tail).
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Bytes after the scanline layout (0 for well-formed files).
    pub fn tail_len(&self) -> usize {
        self.tail_len
    }

    /// Number of encoded rows (sum over Adam7 passes).
    pub fn row_count(&self) -> usize {
        self.layout.rows.len()
    }

    /// Filter selector for one row.
    pub fn filter(&self, row: usize) -> Result<u8, PixelError> {
        let r = self.check_row(row)?;
        Ok(self.data.get(r.filter_at).copied().unwrap_or(0))
    }

    /// Residual bytes for one row (filtered values, no selector).
    pub fn residual(&self, row: usize) -> Result<&[u8], PixelError> {
        let r = self.check_row(row)?;
        self.data.get(r.residual.clone()).ok_or(PixelError::ShortFilteredStream {
            got: self.data.len(),
            expected: self.layout.total_len,
        })
    }

    /// Set one row's filter selector (0–4). Reconstruction of that row
    /// changes by design; pixels of other rows are unaffected.
    pub fn set_filter(&mut self, row: usize, filter: u8) -> Result<(), PixelError> {
        let (at, total) = {
            let r = self.check_row(row)?;
            (r.filter_at, self.layout.total_len)
        };
        if filter > 4 {
            return Err(PixelError::InvalidFilter(filter));
        }
        if let Some(b) = self.data.get_mut(at) {
            *b = filter;
            Ok(())
        } else {
            Err(PixelError::ShortFilteredStream { got: self.data.len(), expected: total })
        }
    }

    /// Overwrite residual bytes starting at `offset` within one row; the
    /// length of the stream never changes. Selector is left untouched.
    pub fn overwrite_residual(&mut self, row: usize, offset: usize, bytes: &[u8]) -> Result<(), PixelError> {
        let r = self.check_row(row)?;
        let available = r.residual.len();
        let Some(end) = offset.checked_add(bytes.len()) else {
            return Err(PixelError::ResidualOutOfRange { offset, requested: bytes.len(), available });
        };
        if end > available {
            return Err(PixelError::ResidualOutOfRange { offset, requested: bytes.len(), available });
        }
        let start = r.residual.start + offset;
        let Some(dst) = self.data.get_mut(start..start + bytes.len()) else {
            return Err(PixelError::ShortFilteredStream { got: self.data.len(), expected: self.layout.total_len });
        };
        dst.copy_from_slice(bytes);
        Ok(())
    }
}

/// Inflate the current IDAT stream and describe every encoded row. Fails
/// when the stream is incomplete or shorter than the layout; a longer
/// stream keeps its extra bytes as a preserved tail.
pub fn read_filtered(editor: &Editor, limits: &Limits) -> Result<FilteredScanlines, PixelError> {
    let bytes = editor.materialize()?;
    let hdr = decode::image_header(&bytes)
        .ok_or_else(|| PixelError::NotDecodable("no usable IHDR (signature/dimensions/color type)".into()))?;
    let layout = FilteredLayout::new(hdr)?;
    let (stream, _) = idat::collect_stream(editor)?;
    let inf = decode::tolerant_inflate(&stream, limits);
    if !inf.complete {
        return Err(PixelError::NotDecodable(format!(
            "IDAT stream did not inflate completely: {}",
            inf.issues.first().map(|i| i.message.as_str()).unwrap_or("unknown deflate failure")
        )));
    }
    if inf.data.len() < layout.total_len {
        return Err(PixelError::ShortFilteredStream { got: inf.data.len(), expected: layout.total_len });
    }
    let tail_len = inf.data.len() - layout.total_len;
    Ok(FilteredScanlines { layout, data: inf.data, tail_len })
}

/// Result of a filtered-stream edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterEditOutcome {
    pub outcome: OpOutcome,
    pub rows: usize,
    pub tail_len: usize,
}

/// Read, mutate, re-deflate, and replace the IDAT run in one undoable
/// step. `opts.zlib_level` controls compression; `opts.filter` is ignored
/// because this layer works on already-filtered bytes. The tree is
/// re-parsed afterwards.
pub fn edit_filtered<F>(
    editor: &mut Editor,
    opts: &EncodeOptions,
    limits: &Limits,
    edit: F,
) -> Result<FilterEditOutcome, PixelError>
where
    F: FnOnce(&mut FilteredScanlines) -> Result<(), PixelError>,
{
    let mut sc = read_filtered(editor, limits)?;
    edit(&mut sc)?;
    let stream = pixels::zlib_encode(&sc.data, opts.zlib_level)?;
    let outcome = idat::replace_stream(editor, &stream)?;
    pixels::resync_tree(editor, limits)?;
    Ok(FilterEditOutcome { outcome, rows: sc.layout.rows.len(), tail_len: sc.tail_len })
}

/// Set one row's filter selector and re-encode.
pub fn set_filter_selector(
    editor: &mut Editor,
    row: usize,
    filter: u8,
    opts: &EncodeOptions,
    limits: &Limits,
) -> Result<FilterEditOutcome, PixelError> {
    edit_filtered(editor, opts, limits, |sc| sc.set_filter(row, filter))
}

/// Overwrite residual bytes of one row and re-encode.
pub fn overwrite_residual(
    editor: &mut Editor,
    row: usize,
    offset: usize,
    bytes: &[u8],
    opts: &EncodeOptions,
    limits: &Limits,
) -> Result<FilterEditOutcome, PixelError> {
    edit_filtered(editor, opts, limits, |sc| sc.overwrite_residual(row, offset, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::decode::decode_png;
    use crate::png::fixture::{
        chunk, ihdr_data, palette_png, scanlines_2x2_rgb, valid_png, zlib_stream, SIGNATURE,
    };
    use crate::png::parse::parse_png;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    fn build_png(ihdr: Vec<u8>, extra: &[(&[u8; 4], Vec<u8>)], filtered: &[u8]) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        out.extend_from_slice(&chunk(b"IHDR", &ihdr));
        for (ty, data) in extra {
            out.extend_from_slice(&chunk(ty, data));
        }
        out.extend_from_slice(&chunk(b"IDAT", &zlib_stream(filtered, 6)));
        out.extend_from_slice(&chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn layout_and_read_basic() {
        let bytes = valid_png();
        let hdr = decode::image_header(&bytes).unwrap();
        assert_eq!(
            hdr,
            ImageHeader { width: 2, height: 2, depth: 8, color_type: 2, channels: 3, interlace: false }
        );
        let ed = editor_for(&bytes);
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert_eq!(sc.layout.rows.len(), 2);
        assert_eq!(sc.layout.total_len, 14);
        assert_eq!(sc.layout.bpp, 3);
        let r0 = &sc.layout.rows[0];
        assert_eq!((r0.pass, r0.pass_row, r0.image_y), (0, 0, 0));
        assert_eq!(r0.filter_at, 0);
        assert_eq!(r0.residual.clone(), 1..7);
        assert_eq!(r0.pass_width, 2);
        assert_eq!(sc.filter(0).unwrap(), 0);
        assert_eq!(sc.residual(0).unwrap(), &[1, 2, 3, 4, 5, 6]);
        assert_eq!(sc.residual(1).unwrap(), &[7, 8, 9, 10, 11, 12]);
        assert_eq!(sc.data(), scanlines_2x2_rgb());
        assert_eq!(sc.tail_len(), 0);
    }

    #[test]
    fn residual_edit_is_raw_and_pixel_visible() {
        let bytes = valid_png();
        let mut ed = editor_for(&bytes);
        overwrite_residual(&mut ed, 0, 0, &[200, 2, 3], &EncodeOptions::default(), &Limits::default())
            .unwrap();
        let edited = ed.materialize().unwrap();
        let img = decode_png(&edited, &Limits::default());
        assert!(img.ok && !img.partial);
        assert_eq!((img.samples[0], img.samples[1], img.samples[2]), (200, 2, 3));
        assert_eq!(&img.samples[6..12], &[7, 8, 9, 10, 11, 12]);
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert_eq!(sc.filter(0).unwrap(), 0);
        assert_eq!(sc.residual(0).unwrap(), &[200, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn selector_edit_changes_reconstruction_and_back() {
        let bytes = valid_png();
        let mut ed = editor_for(&bytes);
        let opts = EncodeOptions::default();
        let limits = Limits::default();
        set_filter_selector(&mut ed, 1, 1, &opts, &limits).unwrap();
        let with_sub = ed.materialize().unwrap();
        let img = decode_png(&with_sub, &Limits::default());
        assert_eq!(img.issues.iter().filter(|i| i.severity == rasterweave_core::validation::Severity::Error).count(), 0);
        // Row 1 raw residual [7,8,9,10,11,12] reinterpreted as Sub:
        // pixel0 = (7,8,9); pixel1 = (10+7, 11+8, 12+9) = (17,19,21).
        assert_eq!(&img.samples[6..12], &[7, 8, 9, 17, 19, 21]);
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert_eq!(sc.filter(1).unwrap(), 1);
        // Switching back restores the original pixels exactly.
        set_filter_selector(&mut ed, 1, 0, &opts, &limits).unwrap();
        let restored = ed.materialize().unwrap();
        assert_eq!(decode_png(&restored, &Limits::default()).samples, decode_png(&bytes, &Limits::default()).samples);
    }

    #[test]
    fn packed_4bit_palette_layout() {
        let bytes = palette_png();
        let ed = editor_for(&bytes);
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert_eq!((sc.layout.depth, sc.layout.color_type, sc.layout.channels), (4, 3, 1));
        assert_eq!(sc.layout.bpp, 1);
        assert_eq!(sc.layout.rows.len(), 2);
        assert_eq!(sc.layout.residual_len(0), Some(1));
        assert_eq!(sc.layout.total_len, 4);
        assert_eq!(sc.data(), &[0, 0x01, 0, 0x20]);
        assert_eq!(sc.residual(0).unwrap(), &[0x01]);
        assert_eq!(sc.residual(1).unwrap(), &[0x20]);
    }

    #[test]
    fn adam7_layout_rows() {
        let (w, h) = (9u32, 7u32);
        let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i * 11 % 256) as u8).collect();
        let stride = (w * 3) as usize;
        let mut filtered = Vec::new();
        for pass in decode::adam7_passes(w, h) {
            let prb = pass.width as usize * 3;
            for py in 0..pass.height {
                let mut row = Vec::with_capacity(prb);
                for px in 0..pass.width {
                    let fx = (pass.xstart + px * pass.xstep) as usize;
                    let fy = (pass.ystart + py * pass.ystep) as usize;
                    row.extend_from_slice(&pixels[fy * stride + fx * 3..fy * stride + fx * 3 + 3]);
                }
                filtered.push(1); // Sub, deliberately non-zero
                for i in 0..row.len() {
                    let a = if i >= 3 { row[i - 3] } else { 0 };
                    filtered.push(row[i].wrapping_sub(a));
                }
            }
        }
        let bytes = build_png(ihdr_data(w, h, 8, 2, 0, 0, 1), &[], &filtered);
        let ed = editor_for(&bytes);
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert!(sc.layout.interlace);
        let expected_rows: usize = decode::adam7_passes(w, h).iter().map(|p| p.height as usize).sum();
        assert_eq!(sc.row_count(), expected_rows);
        assert_eq!(sc.layout.total_len, filtered.len());
        assert_eq!(sc.data(), filtered);
        // Pass-relative dimensions and cumulative offsets.
        let passes = decode::adam7_passes(w, h);
        let mut offset = 0usize;
        let mut ri = 0usize;
        for (pi, p) in passes.iter().enumerate() {
            for r in 0..p.height {
                let row = &sc.layout.rows[ri];
                assert_eq!((row.pass, row.pass_row), (pi, r));
                assert_eq!(row.filter_at, offset);
                assert_eq!(row.residual.len(), p.width as usize * 3);
                offset = row.residual.end;
                ri += 1;
            }
        }
        assert_eq!(offset, filtered.len());
        // Residual bytes are untouched by access.
        assert_eq!(sc.filter(0).unwrap(), 1);
    }

    #[test]
    fn tail_bytes_are_preserved() {
        let mut scan = scanlines_2x2_rgb();
        scan.push(0xAA);
        let bytes = build_png(ihdr_data(2, 2, 8, 2, 0, 0, 0), &[], &scan);
        let mut ed = editor_for(&bytes);
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert_eq!(sc.tail_len(), 1);
        overwrite_residual(&mut ed, 0, 0, &[9], &EncodeOptions::default(), &Limits::default()).unwrap();
        let sc = read_filtered(&ed, &Limits::default()).unwrap();
        assert_eq!(sc.tail_len(), 1);
        assert_eq!(sc.data().last(), Some(&0xAA));
        assert_eq!(sc.residual(0).unwrap()[0], 9);
    }

    #[test]
    fn bounds_errors_are_explicit() {
        let bytes = valid_png();
        let mut ed = editor_for(&bytes);
        let opts = EncodeOptions::default();
        let limits = Limits::default();
        assert!(matches!(
            set_filter_selector(&mut ed, 0, 5, &opts, &limits),
            Err(PixelError::InvalidFilter(5))
        ));
        assert!(matches!(
            set_filter_selector(&mut ed, 99, 0, &opts, &limits),
            Err(PixelError::RowOutOfRange { .. })
        ));
        assert!(matches!(
            overwrite_residual(&mut ed, 0, 6, &[0, 0], &opts, &limits),
            Err(PixelError::ResidualOutOfRange { .. })
        ));
        let mut sc = read_filtered(&ed, &limits).unwrap();
        assert!(matches!(sc.set_filter(0, 9), Err(PixelError::InvalidFilter(9))));
        assert!(matches!(sc.overwrite_residual(0, 7, &[0]), Err(PixelError::ResidualOutOfRange { .. })));
    }

    #[test]
    fn truncated_stream_refused_and_zlib_levels() {
        let full = zlib_stream(&scanlines_2x2_rgb(), 6);
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IDAT", &full[..full.len() / 2]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let ed = editor_for(&bytes);
        assert!(matches!(read_filtered(&ed, &Limits::default()), Err(PixelError::NotDecodable(_))));

        let mut ed = editor_for(&valid_png());
        for level in [0u8, 1, 9] {
            overwrite_residual(
                &mut ed,
                0,
                0,
                &[42],
                &EncodeOptions { filter: Default::default(), zlib_level: level },
                &Limits::default(),
            )
            .unwrap();
            let img = decode_png(&ed.materialize().unwrap(), &Limits::default());
            assert!(img.ok && !img.partial);
            assert_eq!(img.samples[0], 42);
        }
    }

    #[test]
    fn short_layout_layout_is_reported() {
        // The inflate succeeds but the scanline data is one byte short:
        // only row 0 exists (8 bytes).
        let bytes = build_png(ihdr_data(2, 2, 8, 2, 0, 0, 0), &[], &scanlines_2x2_rgb()[..8]);
        let ed = editor_for(&bytes);
        assert!(matches!(
            read_filtered(&ed, &Limits::default()),
            Err(PixelError::ShortFilteredStream { .. })
        ));
    }
}