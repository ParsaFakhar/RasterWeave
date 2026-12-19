//! JPEG pixel-sample editing and explicit re-encoding (F037, inventory
//! J33/J34).
//!
//! Two honest tiers, both built on the F036 tolerant decoder and the F037
//! coefficient re-encoder (`coefficients.rs`):
//!
//! - `set_pixels` writes RGBA samples into a region **with the document's
//!   own tables, geometry and restart interval**. Only blocks whose samples
//!   intersect the region are re-transformed (float FDCT, the exact inverse
//!   of the decoder's IDCT, then quantization with the document's DQT);
//!   every other block keeps its captured RAW coefficients bit-for-bit, so
//!   untouched regions never suffer a generation loss. Only scans that
//!   actually changed are replaced (`scans::replace_scan_raw`, Preserve
//!   validates stuffing, D031); the whole edit is ONE undoable transaction.
//! - `reencode` is the EXPLICIT full re-encode: the caller controls quality,
//!   quantization tables, chroma sampling and restart interval
//!   (`ReencodeParams`, J34). It regenerates the coding segments
//!   (DQT/DHT/SOF0/DRI/SOS + scan) with the T.81 Annex K Huffman tables and
//!   replaces the coding region in one op. Non-coding segments (APPn/COM/
//!   unknown) inside the region are re-emitted byte-identical ahead of the
//!   new coding block; everything outside the region — leading metadata,
//!   EOI, trailing data — stays byte-preserved.
//!
//! Honesty rules (D021/D034): a partially decoded image is never re-encoded
//! (that would fabricate the undecoded tail); `set_pixels` refuses scans
//! that did not decode completely; colour modes the pixel path cannot
//! invert (4-component YCCK/CMYK) are refused by name, while inspection
//! (`pixels`) still renders them. Re-encoding is never implicit: byte,
//! field, metadata and coefficient edits do not touch pixel data.

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::preview::PreviewLimits;
use rasterweave_core::tree::Span;
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

use crate::jpeg::coefficients::{self, CoefError};
use crate::jpeg::decode::{
    self, CoefBlock, Comp, Frame, Huff, Quant, ScanContext, Transform, ZIGZAG, color_transform,
    div_ceil, idct_basis, sampling_max,
};
use crate::jpeg::edit::{check_order, resync_tree, root_labels};
use crate::jpeg::parse::parse_jpeg;
use crate::jpeg::scans::{self, ScanError};

#[derive(Debug, thiserror::Error)]
pub enum PixelError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Coef(#[from] CoefError),
    #[error("the image could not be decoded: {reason}")]
    NotDecodable { reason: String },
    #[error("the decode is partial ({reason}); re-encoding would fabricate the undecoded region")]
    Partial { reason: String },
    #[error("full-resolution RGBA needs {need} bytes, over the {budget}-byte allocation budget")]
    TooLarge { need: u64, budget: u64 },
    #[error("region ({x},{y}) {w}×{h} is outside the {width}×{height} image")]
    RegionOutOfBounds { x: u32, y: u32, w: u32, h: u32, width: u32, height: u32 },
    #[error("the edit region is empty")]
    EmptyRegion,
    #[error("RGBA buffer is {got} bytes; the {w}×{h} region needs {expected}")]
    BufferSize { expected: u64, got: usize, w: u32, h: u32 },
    #[error("pixel editing does not support {kind}")]
    UnsupportedColor { kind: String },
    #[error("quality {0} is outside 1..=100")]
    QualityOutOfRange(u8),
    #[error("custom quantization value {value} at index {index} is outside 1..=255 (8-bit precision)")]
    QuantValueOutOfRange { index: usize, value: u16 },
    #[error("no decodable baseline scan was found")]
    NoScan,
    #[error("the re-encoded file is not valid in Preserve mode: {0}")]
    InvalidResult(String),
}

fn issue_reason(issues: &[Issue]) -> String {
    issues
        .iter()
        .find(|i| i.severity == Severity::Error)
        .map(|i| format!("{}: {}", i.code, i.message))
        .unwrap_or_else(|| "no decodable baseline scan".into())
}

// ---------------------------------------------------------------------------
// Full-resolution decode (inspection and editing — never downscaled)
// ---------------------------------------------------------------------------

struct Rgba {
    width: u32,
    height: u32,
    data: Vec<u8>,
    partial: bool,
    issues: Vec<Issue>,
}

/// Frame dimensions from the first SOF header (total walk; no decode needed).
fn frame_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    let segs = decode::walk(bytes, &mut Vec::new());
    for s in &segs {
        let m = s.marker;
        if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let p = s.payload(bytes);
            if p.len() >= 5 {
                let h = u16::from_be_bytes([p[1], p[2]]);
                let w = u16::from_be_bytes([p[3], p[4]]);
                if w > 0 && h > 0 {
                    return Some((u32::from(w), u32::from(h)));
                }
            }
        }
    }
    None
}

/// Adobe APP14 colour transform byte, when present (mirrors `read_adobe`).
fn adobe_transform(bytes: &[u8]) -> Option<u8> {
    let segs = decode::walk(bytes, &mut Vec::new());
    segs.iter()
        .find(|s| s.marker == 0xEE && s.payload(bytes).starts_with(b"Adobe"))
        .and_then(|s| s.payload(bytes).get(11).copied())
}

/// Decode at FULL resolution under the core allocation budget. The preview
/// downscale is disabled by generous caps; if the decoder still downscales
/// (budget), that is an explicit error — pixel work never silently resizes.
fn decode_rgba(bytes: &[u8], dims: (u32, u32)) -> Result<Rgba, PixelError> {
    let budget = Limits::default().max_alloc;
    let need = u64::from(dims.0).saturating_mul(u64::from(dims.1)).saturating_mul(4);
    if need > budget {
        return Err(PixelError::TooLarge { need, budget });
    }
    let lim = PreviewLimits { max_side: u32::MAX, max_pixels: u64::MAX, max_output_bytes: budget };
    let out = decode::preview_jpeg(bytes, &lim);
    let Some(img) = out.image else {
        return Err(PixelError::NotDecodable { reason: issue_reason(&out.issues) });
    };
    if (img.width, img.height) != dims {
        return Err(PixelError::TooLarge { need, budget });
    }
    Ok(Rgba { width: img.width, height: img.height, data: img.rgba, partial: out.partial, issues: out.issues })
}

/// Colour modes the pixel path can invert. Inspection renders more (YCCK).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorMode {
    Gray,
    Ycbcr,
    Rgb,
}

fn color_mode(frame: &Frame, transform: Transform) -> Result<ColorMode, PixelError> {
    match (frame.comps.len(), transform) {
        (1, _) => Ok(ColorMode::Gray),
        (3, Transform::YCbCr) => Ok(ColorMode::Ycbcr),
        (3, Transform::Rgb) => Ok(ColorMode::Rgb),
        (n, t) => Err(PixelError::UnsupportedColor {
            kind: format!("{n}-component frame with {t:?} transform (YCCK/CMYK pixel editing is not implemented)"),
        }),
    }
}

// ---------------------------------------------------------------------------
// Forward transform (exact inverse of the decoder's float IDCT)
// ---------------------------------------------------------------------------

/// Separable 8×8 forward DCT on level-shifted samples (`f = level - 128`).
/// Uses the decoder's orthonormal basis, so FDCT(IDCT(c)) == c up to float
/// rounding — the round trip is deterministic and symmetric (D034).
fn fdct_block(f: &[f32; 64]) -> [f32; 64] {
    let m = idct_basis();
    let mut tmp = [0f32; 64];
    for v in 0..8 {
        for x in 0..8 {
            let mut s = 0f32;
            for y in 0..8 {
                s += m[y][v] * f[y * 8 + x];
            }
            tmp[v * 8 + x] = s;
        }
    }
    let mut out = [0f32; 64];
    for v in 0..8 {
        for u in 0..8 {
            let mut s = 0f32;
            for x in 0..8 {
                s += m[x][u] * tmp[v * 8 + x];
            }
            out[v * 8 + u] = s;
        }
    }
    out
}

/// JFIF RGB → YCbCr (the inverse of the decoder's `ycbcr_to_rgb`).
fn rgb_to_ycbcr(r: f32, g: f32, b: f32) -> [f32; 3] {
    [
        0.299 * r + 0.587 * g + 0.114 * b,
        128.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b,
        128.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b,
    ]
}

/// Re-transform one block from RGBA samples: nearest subsampling consistent
/// with the decoder's nearest upsampling (component sample (px,py) takes the
/// full-res pixel (px*hmax/h, py*vmax/v), edge-replicated), FDCT, then
/// quantization with the given table (zigzag order, zero treated as 1).
fn block_from_pixels(
    img: &Rgba,
    frame: &Frame,
    ci: usize,
    bx: usize,
    by: usize,
    q: &Quant,
    mode: ColorMode,
) -> [i32; 64] {
    let c = &frame.comps[ci];
    let (hmax, vmax) = sampling_max(frame);
    let (w, h) = (frame.width as usize, frame.height as usize);
    let mut f = [0f32; 64];
    for sy in 0..8 {
        for sx in 0..8 {
            let px = bx * 8 + sx;
            let py = by * 8 + sy;
            let x = (px * usize::from(hmax) / usize::from(c.h)).min(w - 1);
            let y = (py * usize::from(vmax) / usize::from(c.v)).min(h - 1);
            let at = (y * w + x) * 4;
            let (r, g, b) =
                (f32::from(img.data[at]), f32::from(img.data[at + 1]), f32::from(img.data[at + 2]));
            let v = match mode {
                ColorMode::Gray => r,
                ColorMode::Rgb => [r, g, b][ci],
                ColorMode::Ycbcr => rgb_to_ycbcr(r, g, b)[ci],
            };
            f[sy * 8 + sx] = v.clamp(0.0, 255.0) - 128.0;
        }
    }
    let coef = fdct_block(&f);
    let mut raw = [0i32; 64];
    for zz in 0..64 {
        let k = ZIGZAG[zz];
        let qv = f32::from(q.vals[zz].max(1));
        raw[k] = (coef[k] / qv).round() as i32;
    }
    raw
}

// ---------------------------------------------------------------------------
// Inspection (J33 I)
// ---------------------------------------------------------------------------

/// Full-resolution RGBA8 view of the image. Lenient: a damaged file renders
/// what decoded (mid-gray fill) with `partial` and the decoder's issues.
#[derive(Debug, Clone)]
pub struct PixelView {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub partial: bool,
    pub issues: Vec<Issue>,
}

/// Inspect the decoded pixel samples at full resolution (no preview caps).
pub fn pixels(editor: &Editor) -> Result<PixelView, PixelError> {
    let bytes = editor.materialize()?;
    let dims = frame_dims(&bytes)
        .ok_or_else(|| PixelError::NotDecodable { reason: "no SOF frame header found".into() })?;
    let img = decode_rgba(&bytes, dims)?;
    Ok(PixelView {
        width: img.width,
        height: img.height,
        rgba: img.data,
        partial: img.partial,
        issues: img.issues,
    })
}

// ---------------------------------------------------------------------------
// Pixel editing with the document's own coding parameters (J33 R/S)
// ---------------------------------------------------------------------------

/// Does block (bx,by) of component `c` cover any full-resolution pixel of
/// the edit region? Exact for the decoder's nearest mapping: component
/// sample px serves full-res x in [ceil(px*hmax/h), ceil((px+1)*hmax/h)).
fn block_touches(
    frame: &Frame,
    c: &Comp,
    bx: usize,
    by: usize,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> bool {
    let (hmax, vmax) = sampling_max(frame);
    let x0 = (bx as u64 * 8 * u64::from(hmax)).div_ceil(u64::from(c.h));
    let x1 = ((bx as u64 + 1) * 8 * u64::from(hmax)).div_ceil(u64::from(c.h));
    let y0 = (by as u64 * 8 * u64::from(vmax)).div_ceil(u64::from(c.v));
    let y1 = ((by as u64 + 1) * 8 * u64::from(vmax)).div_ceil(u64::from(c.v));
    x0 < u64::from(x) + u64::from(w)
        && x1 > u64::from(x)
        && y0 < u64::from(y) + u64::from(h)
        && y1 > u64::from(y)
}

/// Write `rgba` (RGBA8, `w*h*4` bytes) into the region (x,y,w,h) and
/// re-encode ONLY the affected blocks, with the document's own DQT/DHT
/// tables, sampling and restart interval. Untouched blocks keep their exact
/// RAW coefficients; untouched scans stay byte-identical. One undoable
/// transaction; Preserve validates each resulting scan slice (D031).
///
/// Refuses: partially decoded scans that the region touches, non-baseline
/// files, and colour modes the pixel path cannot invert (YCCK/CMYK).
pub fn set_pixels(
    editor: &mut Editor,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<OpOutcome, PixelError> {
    if w == 0 || h == 0 {
        return Err(PixelError::EmptyRegion);
    }
    let bytes = editor.materialize()?;
    let cout = decode::decode_coefficients(&bytes);
    let refs = scans::scan_refs(editor)?;
    if refs.len() != cout.contexts.len() {
        return Err(CoefError::ScanMapMismatch { scans: refs.len(), contexts: cout.contexts.len() }.into());
    }
    let frame = cout.contexts.first().ok_or(PixelError::NoScan)?.frame.clone();
    let (fw, fh) = (frame.width, frame.height);
    if u64::from(x) + u64::from(w) > u64::from(fw) || u64::from(y) + u64::from(h) > u64::from(fh) {
        return Err(PixelError::RegionOutOfBounds { x, y, w, h, width: fw, height: fh });
    }
    let expected = u64::from(w) * u64::from(h) * 4;
    if rgba.len() as u64 != expected {
        return Err(PixelError::BufferSize { expected, got: rgba.len(), w, h });
    }
    let mode = color_mode(&frame, color_transform(&frame, adobe_transform(&bytes)))?;
    let mut img = decode_rgba(&bytes, (fw, fh))?;
    // Overlay the edit region onto the decoded image.
    let row_bytes = w as usize * 4;
    for row in 0..h as usize {
        let src = &rgba[row * row_bytes..(row + 1) * row_bytes];
        let at = ((y as usize + row) * fw as usize + x as usize) * 4;
        img.data[at..at + row_bytes].copy_from_slice(src);
    }
    // Per scan: find affected blocks, refuse incomplete scans, re-transform.
    let mut writes: Vec<(usize, Vec<u8>)> = Vec::new();
    for ctx in &cout.contexts {
        let mut blocks: Vec<CoefBlock> =
            cout.blocks.iter().filter(|b| b.scan == ctx.ordinal).cloned().collect();
        let mut affected: Vec<(usize, usize, usize, Quant)> = Vec::new();
        for (idx, _, _, _, _, q) in &ctx.slots {
            let c = &frame.comps[*idx];
            let (gx, gy) = coefficients::comp_grid(&frame, c);
            for by in 0..gy {
                for bx in 0..gx {
                    if block_touches(&frame, c, bx, by, x, y, w, h) {
                        affected.push((*idx, bx, by, *q));
                    }
                }
            }
        }
        if affected.is_empty() {
            continue; // this scan stays byte-identical
        }
        let expected_n = coefficients::expected_blocks(ctx);
        if blocks.len() != expected_n {
            return Err(CoefError::ScanIncomplete {
                index: ctx.ordinal,
                got: blocks.len(),
                expected: expected_n,
            }
            .into());
        }
        for (ci, bx, by, q) in affected {
            let coef = block_from_pixels(&img, &frame, ci, bx, by, &q, mode);
            let b = blocks
                .iter_mut()
                .find(|b| b.comp == ci && b.bx == bx && b.by == by)
                .ok_or(CoefError::BlockMissing { id: frame.comps[ci].id, bx, by })?;
            b.coef = coef;
        }
        let physical = coefficients::encode_scan(ctx, &blocks)?;
        writes.push((ctx.ordinal, physical));
    }
    if writes.is_empty() {
        return Err(PixelError::NoScan);
    }
    // One transaction: every affected scan replacement or none.
    editor.begin_tx()?;
    let mut last = None;
    for (index, physical) in &writes {
        match scans::replace_scan_raw(editor, *index, physical) {
            Ok(out) => last = Some(out),
            Err(e) => {
                editor.rollback_tx()?;
                resync_tree(editor)?;
                return Err(e.into());
            }
        }
    }
    if let Err(e) = editor.commit_tx() {
        editor.rollback_tx()?;
        resync_tree(editor)?;
        return Err(e.into());
    }
    Ok(last.expect("writes is non-empty"))
}

// ---------------------------------------------------------------------------
// Explicit re-encode parameters (J34)
// ---------------------------------------------------------------------------

/// Chroma sampling for the re-encoded frame (Y keeps full resolution).
/// Ignored for grayscale sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sampling {
    /// 4:4:4 — no chroma subsampling (h=v=1 for every component).
    S444,
    /// 4:2:2 — horizontal chroma halving (Y h=2, v=1).
    S422,
    /// 4:2:0 — both axes halved (Y h=2, v=2).
    S420,
}

impl Sampling {
    fn hv(self) -> (u8, u8) {
        match self {
            Sampling::S444 => (1, 1),
            Sampling::S422 => (2, 1),
            Sampling::S420 => (2, 2),
        }
    }
}

/// Quantization tables for the re-encode. `Standard` scales the T.81 Annex K
/// tables by `quality` (the libjpeg formula); `Custom` takes explicit 8-bit
/// values (1..=255) in NATURAL row-major order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuantTables {
    Standard,
    Custom { luma: [u16; 64], chroma: [u16; 64] },
}

/// Every re-encode parameter is explicit — nothing is inherited implicitly
/// from the source file except the image dimensions, component ids and the
/// colour transform (which the preserved APPn segments still declare).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReencodeParams {
    /// 1..=100; scales the Standard tables (higher = finer).
    pub quality: u8,
    pub sampling: Sampling,
    pub quant: QuantTables,
    /// MCUs between restart markers; 0 = no restarts.
    pub restart_interval: u16,
}

impl Default for ReencodeParams {
    fn default() -> Self {
        Self { quality: 75, sampling: Sampling::S420, quant: QuantTables::Standard, restart_interval: 0 }
    }
}

// T.81 Annex K.1/K.2 example quantization tables (natural order).
const K1_LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69,
    56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81,
    104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const K2_CHROMA: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99,
    99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

// T.81 Annex K.3.3 default Huffman tables (counts per code length 1..=16).
const DC_LUMA_COUNTS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_CHROMA_COUNTS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const AC_LUMA_COUNTS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_CHROMA_COUNTS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const DC_SYMBOLS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUMA_SYMBOLS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
    0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52,
    0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25,
    0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45,
    0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
    0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83,
    0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
    0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
    0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3,
    0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
    0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];
const AC_CHROMA_SYMBOLS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
    0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33,
    0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18,
    0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44,
    0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
    0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97,
    0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
    0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
    0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
    0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

/// libjpeg quality scaling of the Annex K tables (clamped to 1..=255).
fn scaled(base: &[u16; 64], quality: u8) -> [u16; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut out = [0u16; 64];
    for i in 0..64 {
        let v = (u32::from(base[i]) * scale + 50) / 100;
        out[i] = v.clamp(1, 255) as u16;
    }
    out
}

fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    debug_assert!(payload.len() <= 65533);
    let mut out = vec![0xFF, marker];
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn dht_segment(class_id: u8, counts: &[u8; 16], symbols: &[u8]) -> Vec<u8> {
    let mut p = vec![class_id];
    p.extend_from_slice(counts);
    p.extend_from_slice(symbols);
    segment(0xC4, &p)
}

/// Every (component, bx, by) the re-encoder's MCU walk will ask for —
/// including the padding blocks of the last MCU row/column (the decoder
/// skips storing them, but the scan must still carry valid coefficients).
fn block_coords(frame: &Frame) -> Vec<(usize, usize, usize)> {
    let (hmax, vmax) = sampling_max(frame);
    let mut out = Vec::new();
    if frame.comps.len() > 1 {
        let mx = div_ceil(frame.width, 8u32.saturating_mul(u32::from(hmax))) as usize;
        let my = div_ceil(frame.height, 8u32.saturating_mul(u32::from(vmax))) as usize;
        for myi in 0..my {
            for mxi in 0..mx {
                for (ci, c) in frame.comps.iter().enumerate() {
                    for v in 0..usize::from(c.v) {
                        for h in 0..usize::from(c.h) {
                            out.push((ci, mxi * usize::from(c.h) + h, myi * usize::from(c.v) + v));
                        }
                    }
                }
            }
        }
    } else {
        let (gx, gy) = coefficients::comp_grid(frame, &frame.comps[0]);
        for by in 0..gy {
            for bx in 0..gx {
                out.push((0, bx, by));
            }
        }
    }
    out
}

/// Markers whose segments carry the coding state (regenerated by reencode).
fn is_coding_marker(m: u8) -> bool {
    matches!(m, 0xDB | 0xC4 | 0xCC | 0xDD | 0xDC | 0xDA)
        || ((0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC))
}

/// Explicit full re-encode (J33/J34): decode → RGBA → forward DCT with the
/// requested tables/sampling → Annex K Huffman coding → replace the coding
/// region. Non-coding segments inside the region are re-emitted byte-identical
/// ahead of the new coding block; leading metadata, EOI and trailing data are
/// untouched. One undoable op; Preserve re-parses and validates the result
/// (ordering + scan well-formedness) and rolls back on any error.
pub fn reencode(editor: &mut Editor, params: &ReencodeParams) -> Result<OpOutcome, PixelError> {
    if !(1..=100).contains(&params.quality) {
        return Err(PixelError::QualityOutOfRange(params.quality));
    }
    if let QuantTables::Custom { luma, chroma } = &params.quant {
        for (i, &v) in luma.iter().chain(chroma.iter()).enumerate() {
            if !(1..=255).contains(&v) {
                return Err(PixelError::QuantValueOutOfRange { index: i, value: v });
            }
        }
    }
    let bytes = editor.materialize()?;
    let cout = decode::decode_coefficients(&bytes);
    let ctx0 = cout
        .contexts
        .first()
        .ok_or_else(|| PixelError::NotDecodable { reason: issue_reason(&cout.issues) })?;
    if cout.partial {
        return Err(PixelError::Partial { reason: issue_reason(&cout.issues) });
    }
    for ctx in &cout.contexts {
        let got = cout.blocks.iter().filter(|b| b.scan == ctx.ordinal).count();
        let expected = coefficients::expected_blocks(ctx);
        if got != expected {
            return Err(CoefError::ScanIncomplete { index: ctx.ordinal, got, expected }.into());
        }
    }
    let src = ctx0.frame.clone();
    let mode = color_mode(&src, color_transform(&src, adobe_transform(&bytes)))?;
    let img = decode_rgba(&bytes, (src.width, src.height))?;

    // New frame: same dimensions and component ids; requested sampling.
    let gray = src.comps.len() == 1;
    let (yh, yv) = if gray { (1, 1) } else { params.sampling.hv() };
    let comps: Vec<Comp> = src
        .comps
        .iter()
        .enumerate()
        .map(|(i, c)| Comp {
            id: c.id,
            h: if i == 0 { yh } else { 1 },
            v: if i == 0 { yv } else { 1 },
            tq: if i == 0 { 0 } else { 1 },
        })
        .collect();
    let frame = Frame { width: src.width, height: src.height, comps };

    // Quantization tables (natural order) → zigzag for DQT and the encoder.
    let (luma, chroma) = match &params.quant {
        QuantTables::Standard => (scaled(&K1_LUMA, params.quality), scaled(&K2_CHROMA, params.quality)),
        QuantTables::Custom { luma, chroma } => (*luma, *chroma),
    };
    let zig = |t: &[u16; 64]| -> [u16; 64] {
        let mut z = [0u16; 64];
        for zz in 0..64 {
            z[zz] = t[ZIGZAG[zz]];
        }
        z
    };
    let (lq, cq) = (Quant { vals: zig(&luma) }, Quant { vals: zig(&chroma) });

    // Annex K Huffman tables; luma class 0, chroma class 1.
    let dc0 = Huff::build(&DC_LUMA_COUNTS, &DC_SYMBOLS);
    let ac0 = Huff::build(&AC_LUMA_COUNTS, &AC_LUMA_SYMBOLS);
    let dc1 = Huff::build(&DC_CHROMA_COUNTS, &DC_SYMBOLS);
    let ac1 = Huff::build(&AC_CHROMA_COUNTS, &AC_CHROMA_SYMBOLS);
    let slots = frame
        .comps
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let t = if i == 0 { 0u8 } else { 1u8 };
            (
                i,
                t,
                t,
                if i == 0 { dc0.clone() } else { dc1.clone() },
                if i == 0 { ac0.clone() } else { ac1.clone() },
                if i == 0 { lq } else { cq },
            )
        })
        .collect();
    let ctx = ScanContext { ordinal: 0, frame: frame.clone(), slots, restart_interval: params.restart_interval };

    let mut blocks = Vec::new();
    for (ci, bx, by) in block_coords(&frame) {
        let q = if ci == 0 { &lq } else { &cq };
        blocks.push(CoefBlock {
            scan: 0,
            comp: ci,
            comp_id: frame.comps[ci].id,
            bx,
            by,
            coef: block_from_pixels(&img, &frame, ci, bx, by, q, mode),
        });
    }
    let physical = coefficients::encode_scan(&ctx, &blocks)?;

    // New coding segments: DQT, DHT, SOF0, optional DRI, SOS + scan.
    let mut coding = Vec::new();
    let mut dqt = vec![0x00u8];
    dqt.extend(lq.vals.iter().map(|&v| v as u8));
    if !gray {
        dqt.push(0x01);
        dqt.extend(cq.vals.iter().map(|&v| v as u8));
    }
    coding.extend(segment(0xDB, &dqt));
    coding.extend(dht_segment(0x00, &DC_LUMA_COUNTS, &DC_SYMBOLS));
    coding.extend(dht_segment(0x10, &AC_LUMA_COUNTS, &AC_LUMA_SYMBOLS));
    if !gray {
        coding.extend(dht_segment(0x01, &DC_CHROMA_COUNTS, &DC_SYMBOLS));
        coding.extend(dht_segment(0x11, &AC_CHROMA_COUNTS, &AC_CHROMA_SYMBOLS));
    }
    // Dimensions come from u16 SOF fields, so the narrowing casts are lossless.
    let mut sof = vec![8u8];
    sof.extend_from_slice(&(frame.height as u16).to_be_bytes());
    sof.extend_from_slice(&(frame.width as u16).to_be_bytes());
    sof.push(frame.comps.len() as u8);
    for c in &frame.comps {
        sof.extend([c.id, (c.h << 4) | c.v, c.tq]);
    }
    coding.extend(segment(0xC0, &sof));
    if params.restart_interval > 0 {
        coding.extend(segment(0xDD, &params.restart_interval.to_be_bytes()));
    }
    let mut sos = vec![frame.comps.len() as u8];
    for (i, c) in frame.comps.iter().enumerate() {
        sos.extend([c.id, if i == 0 { 0x00 } else { 0x11 }]);
    }
    sos.extend([0, 63, 0]);
    coding.extend(segment(0xDA, &sos));
    coding.extend_from_slice(&physical);

    // Splice: replace [first coding segment .. last coding/entropy end].
    let segs = decode::walk(&bytes, &mut Vec::new());
    let start = segs.iter().find(|s| is_coding_marker(s.marker)).ok_or(PixelError::NoScan)?.start;
    let end = segs
        .iter()
        .filter(|s| is_coding_marker(s.marker))
        .map(|s| s.end.max(s.entropy.map(|e| e.1).unwrap_or(0)))
        .max()
        .unwrap_or(start);
    let mut region = Vec::new();
    for s in &segs {
        if s.start >= start && s.end <= end && !is_coding_marker(s.marker) && s.marker != 0xD9 {
            region.extend_from_slice(&bytes[s.start..s.end]);
        }
    }
    region.extend_from_slice(&coding);
    let op = MutationOp::RawReplace {
        range: Span::new(start as u64, (end - start) as u64),
        bytes: region,
    };
    editor.begin_tx()?;
    let out = match editor.apply(&op) {
        Ok(out) => out,
        Err(e) => {
            editor.rollback_tx()?;
            resync_tree(editor)?;
            return Err(e.into());
        }
    };
    resync_tree(editor)?;
    if editor.policies().mode == ValidityMode::Preserve {
        if let Err(e) = validate_reencoded(editor) {
            editor.rollback_tx()?;
            resync_tree(editor)?;
            return Err(e);
        }
    }
    if let Err(e) = editor.commit_tx() {
        editor.rollback_tx()?;
        resync_tree(editor)?;
        return Err(e.into());
    }
    Ok(out)
}

/// Preserve-mode gate for the re-encoded document: parse errors, T.81
/// ordering and scan well-formedness must all be clean (D031 analog).
fn validate_reencoded(editor: &Editor) -> Result<(), PixelError> {
    let bytes = editor.materialize()?;
    let parsed = parse_jpeg(&bytes, &Limits::default());
    let mut errors: Vec<String> = parsed
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .map(|i| format!("{}: {}", i.code, i.message))
        .collect();
    if let Some(tree) = editor.tree() {
        errors.extend(
            check_order(&root_labels(tree))
                .into_iter()
                .filter(|i| i.severity == Severity::Error)
                .map(|i| i.message),
        );
    }
    for r in scans::scan_refs(editor)? {
        let data = scans::read_scan_raw(editor, r.index)?;
        if let Err(e) = scans::validate_scan_bytes(&data) {
            errors.push(e.to_string());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(PixelError::InvalidResult(errors.join("; ")))
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::decode::tests::{Fixture, Opts};
    use crate::jpeg::fixture::segment;
    use rasterweave_core::preview::PreviewLimits;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_jpeg(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    fn preserve(bytes: &[u8]) -> Editor {
        let mut ed = editor_for(bytes);
        ed.set_mode(ValidityMode::Preserve);
        ed
    }

    fn flat(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            out.extend([rgb[0], rgb[1], rgb[2], 255]);
        }
        out
    }

    fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * w + x) * 4) as usize;
        [img[at], img[at + 1], img[at + 2], img[at + 3]]
    }

    fn preview(bytes: &[u8]) -> rasterweave_core::preview::PreviewImage {
        let out = decode::preview_jpeg(bytes, &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial, "issues: {:?}", out.issues);
        out.image.unwrap()
    }

    #[test]
    fn pixels_view_matches_full_resolution_preview() {
        let mut fx = Fixture::rgb(32, 24);
        fx.set_dc(0, 300);
        fx.coeffs[0][2][3] = 40;
        let bytes = fx.build(&Opts::default());
        let ed = editor_for(&bytes);
        let view = pixels(&ed).unwrap();
        assert!(!view.partial, "issues: {:?}", view.issues);
        assert_eq!((view.width, view.height), (32, 24));
        let img = preview(&bytes);
        assert_eq!((img.width, img.height), (32, 24));
        assert_eq!(view.rgba, img.rgba);
    }

    #[test]
    fn pixels_inspection_is_lenient_on_damaged_files() {
        let mut fx = Fixture::rgb(32, 32);
        fx.set_dc(0, 400);
        let full = fx.build(&Opts::default());
        let cut = &full[..full.len() - 22];
        let ed = editor_for(cut);
        let view = pixels(&ed).unwrap();
        assert!(view.partial);
        assert!(!view.issues.is_empty());
        assert_eq!((view.width, view.height), (32, 32));
        assert_eq!(view.rgba.len(), 32 * 32 * 4);
    }

    #[test]
    fn set_pixels_flat_region_keeps_untouched_blocks_exact() {
        let mut fx = Fixture::rgb(32, 32);
        for (i, b) in fx.coeffs[0].iter_mut().enumerate() {
            b[0] = i as i32 * 24;
            b[1] = (i as i32 % 5) * 8;
        }
        fx.set_dc(1, 60);
        fx.set_dc(2, -40);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        let before = coefficients::coefficients(&ed).unwrap();
        let before_img = pixels(&ed).unwrap();
        let target = [200u8, 100, 50];
        set_pixels(&mut ed, 16, 16, 16, 16, &flat(16, 16, target)).unwrap();
        let after = coefficients::coefficients(&ed).unwrap();
        assert!(!after.partial, "issues: {:?}", after.issues);
        // Blocks outside the region keep their exact RAW coefficients.
        let touched = |b: &CoefBlock| {
            (b.comp_id == 1 && b.bx >= 2 && b.by >= 2) || (b.comp_id != 1 && b.bx >= 1 && b.by >= 1)
        };
        for b0 in &before.scans[0].blocks {
            let b1 = after.scans[0]
                .blocks
                .iter()
                .find(|b| b.comp == b0.comp && b.bx == b0.bx && b.by == b0.by)
                .unwrap();
            if !touched(b0) {
                assert_eq!(b0.coef, b1.coef, "untouched block {:?} changed", (b0.comp_id, b0.bx, b0.by));
            }
        }
        // Untouched pixels are bit-identical; the edited region ≈ target.
        let after_img = pixels(&ed).unwrap();
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(px(&before_img.rgba, 32, x, y), px(&after_img.rgba, 32, x, y));
            }
        }
        for y in 16..32 {
            for x in 16..32 {
                let p = px(&after_img.rgba, 32, x, y);
                for c in 0..3 {
                    assert!((i32::from(p[c]) - i32::from(target[c])).abs() <= 3, "({x},{y}) {p:?}");
                }
            }
        }
    }

    #[test]
    fn set_pixels_undo_restores_bytes() {
        let mut fx = Fixture::rgb(8, 8);
        fx.set_dc(0, 400);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        set_pixels(&mut ed, 0, 0, 8, 8, &flat(8, 8, [10, 240, 90])).unwrap();
        assert_ne!(ed.materialize().unwrap(), bytes);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn set_pixels_multi_scan_is_one_transaction() {
        let fx = Fixture::rgb(16, 8);
        let bytes = fx.build(&Opts { separate_scans: true, ..Opts::default() });
        let mut ed = preserve(&bytes);
        set_pixels(&mut ed, 0, 0, 16, 8, &flat(16, 8, [90, 120, 150])).unwrap();
        assert_eq!(scans::scan_refs(&ed).unwrap().len(), 3);
        let undone = ed.undo().unwrap();
        assert_eq!(undone, 3, "one transaction groups the three scan replacements");
        assert_eq!(ed.materialize().unwrap(), bytes);
        ed.redo().unwrap();
        assert_ne!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn set_pixels_refuses_incomplete_scan() {
        let mut fx = Fixture::rgb(32, 32);
        fx.set_dc(0, 400);
        let full = fx.build(&Opts::default());
        let cut = &full[..full.len() - 22];
        let mut ed = preserve(cut);
        let before = ed.materialize().unwrap();
        let err = set_pixels(&mut ed, 0, 0, 8, 8, &flat(8, 8, [1, 2, 3])).unwrap_err();
        assert!(matches!(err, PixelError::Coef(CoefError::ScanIncomplete { .. })), "{err}");
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn set_pixels_region_and_buffer_errors_are_explicit() {
        let fx = Fixture::rgb(8, 8);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        let before = ed.materialize().unwrap();
        assert!(matches!(
            set_pixels(&mut ed, 4, 4, 8, 8, &flat(8, 8, [0, 0, 0])).unwrap_err(),
            PixelError::RegionOutOfBounds { .. }
        ));
        assert!(matches!(
            set_pixels(&mut ed, 0, 0, 8, 8, &[0u8; 100]).unwrap_err(),
            PixelError::BufferSize { .. }
        ));
        assert!(matches!(set_pixels(&mut ed, 0, 0, 0, 8, &[]).unwrap_err(), PixelError::EmptyRegion));
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn set_pixels_grayscale_round_trips() {
        let mut fx = Fixture::new(8, 8, &[(1, 1, 1)]);
        fx.set_dc(0, 400);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        set_pixels(&mut ed, 0, 0, 8, 8, &flat(8, 8, [200, 200, 200])).unwrap();
        let img = preview(&ed.materialize().unwrap());
        for p in img.rgba.chunks(4) {
            assert!((i32::from(p[0]) - 200).abs() <= 1, "{p:?}");
        }
    }

    #[test]
    fn ycck_pixel_editing_is_refused_by_name() {
        let fx = Fixture::new(8, 8, &[(1, 1, 1), (2, 1, 1), (3, 1, 1), (4, 1, 1)]);
        let bytes = fx.build(&Opts { adobe: Some(2), ..Opts::default() });
        let mut ed = preserve(&bytes);
        // Inspection still renders YCCK.
        assert!(pixels(&ed).is_ok());
        assert!(matches!(
            set_pixels(&mut ed, 0, 0, 8, 8, &flat(8, 8, [9, 9, 9])).unwrap_err(),
            PixelError::UnsupportedColor { .. }
        ));
        assert!(matches!(
            reencode(&mut ed, &ReencodeParams::default()).unwrap_err(),
            PixelError::UnsupportedColor { .. }
        ));
    }

    #[test]
    fn reencode_standard_tables_and_metadata_preserved() {
        let mut fx = Fixture::rgb(16, 16);
        fx.set_dc(0, 300);
        fx.coeffs[0][1][1] = 30;
        let mut bytes = fx.build(&Opts::default());
        let app0 = segment(0xE0, b"JFIF\0\x01\x02\0\0\x01\0\x01\0\0");
        let com = segment(0xFE, b"rasterweave-com");
        bytes.splice(2..2, com.clone());
        bytes.splice(2..2, app0.clone());
        bytes.extend_from_slice(b"TRAIL");
        let mut ed = preserve(&bytes);
        let params = ReencodeParams {
            quality: 75,
            sampling: Sampling::S444,
            quant: QuantTables::Standard,
            restart_interval: 0,
        };
        reencode(&mut ed, &params).unwrap();
        let after = ed.materialize().unwrap();
        // Leading metadata, COM and trailing data byte-preserved.
        assert!(after.starts_with(&[0xFF, 0xD8]));
        assert!(after.windows(app0.len()).any(|w| w == app0), "APP0 preserved");
        assert!(after.windows(com.len()).any(|w| w == com), "COM preserved verbatim");
        assert!(after.ends_with(b"TRAIL"), "trailing data preserved");
        assert_eq!(&after[after.len() - 7..after.len() - 5], &[0xFF, 0xD9]);
        // DQT payload == quality-scaled Annex K tables (zigzag order).
        let luma = scaled(&K1_LUMA, 75);
        let chroma = scaled(&K2_CHROMA, 75);
        let mut want = vec![0x00u8];
        want.extend(ZIGZAG.iter().map(|&k| luma[k] as u8));
        want.push(0x01);
        want.extend(ZIGZAG.iter().map(|&k| chroma[k] as u8));
        let at = after.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
        let len = usize::from(u16::from_be_bytes([after[at + 2], after[at + 3]]));
        assert_eq!(&after[at + 4..at + 2 + len], &want[..]);
        // SOF0: 4:4:4 sampling for all three components.
        let sof = after.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        assert_eq!(after[sof + 9], 3);
        assert_eq!([after[sof + 11], after[sof + 14], after[sof + 17]], [0x11, 0x11, 0x11]);
        // Decodes cleanly and stays close to the original pixels.
        let orig = preview(&bytes);
        let new = preview(&after);
        assert_eq!((new.width, new.height), (16, 16));
        for (a, b) in orig.rgba.chunks(4).zip(new.rgba.chunks(4)) {
            for c in 0..3 {
                assert!((i32::from(a[c]) - i32::from(b[c])).abs() <= 8);
            }
        }
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn reencode_sampling_420_and_422() {
        for (s, hv) in [(Sampling::S420, 0x22u8), (Sampling::S422, 0x21u8)] {
            let fx = Fixture::rgb(32, 24);
            let bytes = fx.build(&Opts::default());
            let mut ed = preserve(&bytes);
            reencode(&mut ed, &ReencodeParams { sampling: s, ..Default::default() }).unwrap();
            let after = ed.materialize().unwrap();
            let sof = after.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
            assert_eq!(after[sof + 11], hv, "Y sampling {s:?}");
            assert_eq!([after[sof + 14], after[sof + 17]], [0x11, 0x11]);
            let img = preview(&after);
            assert_eq!((img.width, img.height), (32, 24));
        }
    }

    #[test]
    fn reencode_custom_tables_restart_and_grayscale() {
        let mut fx = Fixture::rgb(16, 16);
        fx.set_dc(0, 200);
        fx.coeffs[0][0][1] = 20;
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        let ones = [1u16; 64];
        reencode(
            &mut ed,
            &ReencodeParams {
                quality: 100,
                sampling: Sampling::S444,
                quant: QuantTables::Custom { luma: ones, chroma: ones },
                restart_interval: 1,
            },
        )
        .unwrap();
        let after = ed.materialize().unwrap();
        // DRI = 1 and restart markers inside the scan.
        assert!(after.windows(6).any(|w| w == [0xFF, 0xDD, 0x00, 0x04, 0x00, 0x01]));
        let scan = scans::read_scan_raw(&ed, 0).unwrap();
        assert!(scan.windows(2).any(|w| w[0] == 0xFF && (0xD0..=0xD7).contains(&w[1])));
        // All-1 tables → near-lossless round trip.
        let orig = preview(&bytes);
        let new = preview(&after);
        for (a, b) in orig.rgba.chunks(4).zip(new.rgba.chunks(4)) {
            for c in 0..3 {
                assert!((i32::from(a[c]) - i32::from(b[c])).abs() <= 2);
            }
        }
        // Grayscale: one component, one DQT table, two DHT segments.
        let gfx = Fixture::new(8, 8, &[(1, 1, 1)]);
        let gbytes = gfx.build(&Opts::default());
        let mut ged = preserve(&gbytes);
        reencode(&mut ged, &ReencodeParams::default()).unwrap();
        let ga = ged.materialize().unwrap();
        let sof = ga.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        assert_eq!(ga[sof + 9], 1);
        let dqt = ga.windows(2).position(|w| w == [0xFF, 0xDB]).unwrap();
        assert_eq!(u16::from_be_bytes([ga[dqt + 2], ga[dqt + 3]]), 67);
        assert_eq!(ga.windows(2).filter(|w| *w == [0xFF, 0xC4]).count(), 2);
        let gimg = preview(&ga);
        assert_eq!((gimg.width, gimg.height), (8, 8));
    }

    #[test]
    fn reencode_refuses_partial_and_unsupported() {
        let mut fx = Fixture::rgb(32, 32);
        fx.set_dc(0, 400);
        let full = fx.build(&Opts::default());
        let cut = &full[..full.len() - 22];
        let mut ed = preserve(cut);
        let before = ed.materialize().unwrap();
        assert!(matches!(
            reencode(&mut ed, &ReencodeParams::default()).unwrap_err(),
            PixelError::Partial { .. }
        ));
        assert_eq!(ed.materialize().unwrap(), before);
        let prog = fx.build(&Opts { sof: 0xC2, ..Opts::default() });
        let mut ped = editor_for(&prog);
        assert!(matches!(
            reencode(&mut ped, &ReencodeParams::default()).unwrap_err(),
            PixelError::NotDecodable { .. }
        ));
    }

    #[test]
    fn reencode_parameter_validation() {
        let fx = Fixture::rgb(8, 8);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        let before = ed.materialize().unwrap();
        assert!(matches!(
            reencode(&mut ed, &ReencodeParams { quality: 0, ..Default::default() }).unwrap_err(),
            PixelError::QualityOutOfRange(0)
        ));
        assert!(matches!(
            reencode(&mut ed, &ReencodeParams { quality: 101, ..Default::default() }).unwrap_err(),
            PixelError::QualityOutOfRange(101)
        ));
        let mut bad = [1u16; 64];
        bad[10] = 0;
        assert!(matches!(
            reencode(&mut ed, &ReencodeParams {
                quant: QuantTables::Custom { luma: bad, chroma: [1; 64] },
                ..Default::default()
            })
            .unwrap_err(),
            PixelError::QuantValueOutOfRange { index: 10, value: 0 }
        ));
        bad[10] = 256;
        assert!(matches!(
            reencode(&mut ed, &ReencodeParams {
                quant: QuantTables::Custom { luma: bad, chroma: [1; 64] },
                ..Default::default()
            })
            .unwrap_err(),
            PixelError::QuantValueOutOfRange { index: 10, value: 256 }
        ));
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn standard_huffman_tables_are_well_formed() {
        let cases: [(&[u8; 16], &[u8]); 4] = [
            (&DC_LUMA_COUNTS, &DC_SYMBOLS),
            (&DC_CHROMA_COUNTS, &DC_SYMBOLS),
            (&AC_LUMA_COUNTS, &AC_LUMA_SYMBOLS),
            (&AC_CHROMA_COUNTS, &AC_CHROMA_SYMBOLS),
        ];
        for (counts, symbols) in cases {
            let sum: usize = counts.iter().map(|&c| usize::from(c)).sum();
            assert_eq!(sum, symbols.len(), "counts must match the symbol list");
            let h = Huff::build(counts, symbols);
            let codes = h.codes();
            assert_eq!(codes.len(), sum);
            let mut seen = std::collections::HashSet::new();
            for (sym, _, _) in codes {
                assert!(seen.insert(sym), "duplicate symbol {sym:#04x}");
            }
        }
    }

    #[test]
    fn fdct_is_the_inverse_of_the_decoder_idct() {
        // A known coefficient set: FDCT(IDCT(c)) == c up to float rounding.
        let mut coef = [0f32; 64];
        coef[0] = 400.0;
        coef[1] = 60.0;
        coef[8] = -45.0;
        coef[63] = 12.5;
        let basis = idct_basis();
        // Inline IDCT (same math as decode::idct_block without the shortcut).
        let mut tmp = [0f32; 64];
        for v in 0..8 {
            for x in 0..8 {
                let mut s = 0f32;
                for u in 0..8 {
                    s += basis[x][u] * coef[v * 8 + u];
                }
                tmp[v * 8 + x] = s;
            }
        }
        let mut samples = [0f32; 64];
        for y in 0..8 {
            for x in 0..8 {
                let mut s = 0f32;
                for v in 0..8 {
                    s += basis[y][v] * tmp[v * 8 + x];
                }
                samples[y * 8 + x] = s;
            }
        }
        let back = fdct_block(&samples);
        for k in 0..64 {
            assert!((back[k] - coef[k]).abs() < 0.01, "k={k}: {} vs {}", back[k], coef[k]);
        }
    }
}
