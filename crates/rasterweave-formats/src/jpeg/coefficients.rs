//! JPEG DCT coefficient inspection and editing (F037, inventory J32).
//!
//! Coefficient access rides on the F036 tolerant decoder: a capturing decode
//! yields every block's RAW (pre-dequantization) coefficients in natural
//! order, addressed by scan ordinal + component id + block grid position.
//! Editing rewrites one coefficient (or one whole block) and re-entropy-codes
//! the ENTIRE affected scan with the document's own DHT tables, geometry and
//! restart interval — DC prediction makes a single-block byte patch
//! impossible. The new physical scan replaces the old one through
//! `scans::replace_scan_raw` (Preserve validates stuffing; one undoable op;
//! tree resync, D015).
//!
//! Honesty rules (D021/D034): a scan that did not decode completely is never
//! re-encoded (that would fabricate the undecoded tail); a coefficient whose
//! category symbol is missing from the table is refused, never silently
//! remapped; untouched scans and segments stay byte-identical.

use std::collections::HashMap;

use rasterweave_core::ops::{Editor, MutationError, OpOutcome};
use rasterweave_core::validation::Issue;

use crate::jpeg::decode::{
    self, CoefBlock, Comp, Frame, Huff, ScanContext, ZIGZAG, div_ceil, sampling_max,
};
use crate::jpeg::scans::{self, ScanError};

#[derive(Debug, thiserror::Error)]
pub enum CoefError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error("scan index {index} out of range ({scans} decodable scan(s))")]
    IndexOutOfRange { index: usize, scans: usize },
    #[error(
        "the structural scan map ({scans} scans) does not align with the decodable scans \
         ({contexts}); coefficient editing needs a well-formed baseline file"
    )]
    ScanMapMismatch { scans: usize, contexts: usize },
    #[error(
        "scan {index} did not decode completely ({got}/{expected} blocks); re-encoding it \
         would fabricate data"
    )]
    ScanIncomplete { index: usize, got: usize, expected: usize },
    #[error("component id {id} is not part of scan {scan}")]
    NoComponent { id: u8, scan: usize },
    #[error("block ({bx},{by}) is outside the {max_x}×{max_y} block grid of component {id}")]
    BlockOutOfRange { id: u8, bx: usize, by: usize, max_x: usize, max_y: usize },
    #[error("block ({bx},{by}) of component {id} was not decoded")]
    BlockMissing { id: u8, bx: usize, by: usize },
    #[error("coefficient index {k} is out of range (0..64)")]
    CoefOutOfRange { k: usize },
    #[error("coefficient value {value} is outside the representable {kind} range")]
    ValueOutOfRange { value: i32, kind: &'static str },
    #[error(
        "the {kind} Huffman table has no symbol {symbol:#04x} needed by value {value}; \
         editing would change the table"
    )]
    SymbolMissing { kind: &'static str, symbol: u8, value: i32 },
}

// ---------------------------------------------------------------------------
// Inspection
// ---------------------------------------------------------------------------

/// Component geometry inside one decodable scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompInfo {
    pub id: u8,
    pub h: u8,
    pub v: u8,
    pub tq: u8,
    pub td: u8,
    pub ta: u8,
    pub blocks_x: usize,
    pub blocks_y: usize,
}

/// All captured coefficients of one scan, in decode (MCU) order.
#[derive(Debug, Clone)]
pub struct ScanCoefs {
    pub index: usize,
    pub width: u32,
    pub height: u32,
    pub interleaved: bool,
    pub restart_interval: u16,
    pub comps: Vec<CompInfo>,
    pub blocks: Vec<CoefBlock>,
}

/// Whole-file coefficient view: every decodable scan plus the decoder's
/// issues (a damaged file still reports what could be decoded).
#[derive(Debug, Clone)]
pub struct CoefView {
    pub scans: Vec<ScanCoefs>,
    pub issues: Vec<Issue>,
    pub partial: bool,
}

pub(crate) fn comp_grid(frame: &Frame, c: &Comp) -> (usize, usize) {
    let (hmax, vmax) = sampling_max(frame);
    let cw = div_ceil(frame.width.saturating_mul(u32::from(c.h)), u32::from(hmax)).max(1);
    let ch = div_ceil(frame.height.saturating_mul(u32::from(c.v)), u32::from(vmax)).max(1);
    (div_ceil(cw, 8) as usize, div_ceil(ch, 8) as usize)
}

fn scan_coefs(ctx: &ScanContext, blocks: &[CoefBlock]) -> ScanCoefs {
    let comps = ctx
        .slots
        .iter()
        .map(|(idx, td, ta, _, _, _)| {
            let c = &ctx.frame.comps[*idx];
            let (blocks_x, blocks_y) = comp_grid(&ctx.frame, c);
            CompInfo { id: c.id, h: c.h, v: c.v, tq: c.tq, td: *td, ta: *ta, blocks_x, blocks_y }
        })
        .collect();
    ScanCoefs {
        index: ctx.ordinal,
        width: ctx.frame.width,
        height: ctx.frame.height,
        interleaved: ctx.slots.len() > 1,
        restart_interval: ctx.restart_interval,
        comps,
        blocks: blocks.iter().filter(|b| b.scan == ctx.ordinal).cloned().collect(),
    }
}

/// Inspect every decodable scan's raw DCT coefficients.
pub fn coefficients(editor: &Editor) -> Result<CoefView, CoefError> {
    let bytes = editor.materialize()?;
    let out = decode::decode_coefficients(&bytes);
    let scans = out.contexts.iter().map(|ctx| scan_coefs(ctx, &out.blocks)).collect();
    Ok(CoefView { scans, issues: out.issues, partial: out.partial })
}

/// Inspect one scan by its `scans::scan_refs` index.
pub fn scan_coefficients(editor: &Editor, index: usize) -> Result<ScanCoefs, CoefError> {
    let view = coefficients(editor)?;
    let n = view.scans.len();
    view.scans.into_iter().nth(index).ok_or(CoefError::IndexOutOfRange { index, scans: n })
}

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

/// Set one raw DCT coefficient (natural-order index `k`, 0 = DC) of one block
/// and re-entropy-code the whole owning scan. One undoable operation.
pub fn set_coefficient(
    editor: &mut Editor,
    scan: usize,
    comp_id: u8,
    bx: usize,
    by: usize,
    k: usize,
    value: i32,
) -> Result<OpOutcome, CoefError> {
    if k >= 64 {
        return Err(CoefError::CoefOutOfRange { k });
    }
    rewrite_scan(editor, scan, move |view| {
        let comp = locate(view, scan, comp_id, bx, by)?;
        let (max_x, max_y) = (comp.blocks_x, comp.blocks_y);
        let b = view
            .blocks
            .iter_mut()
            .find(|b| b.comp_id == comp_id && b.bx == bx && b.by == by)
            .ok_or(CoefError::BlockMissing { id: comp_id, bx, by })?;
        let _ = (max_x, max_y);
        b.coef[k] = value;
        Ok(())
    })
}

/// Replace all 64 raw coefficients of one block (natural order) and
/// re-entropy-code the whole owning scan. One undoable operation.
pub fn set_block_coefficients(
    editor: &mut Editor,
    scan: usize,
    comp_id: u8,
    bx: usize,
    by: usize,
    coef: &[i32; 64],
) -> Result<OpOutcome, CoefError> {
    rewrite_scan(editor, scan, move |view| {
        locate(view, scan, comp_id, bx, by)?;
        let b = view
            .blocks
            .iter_mut()
            .find(|b| b.comp_id == comp_id && b.bx == bx && b.by == by)
            .ok_or(CoefError::BlockMissing { id: comp_id, bx, by })?;
        b.coef = *coef;
        Ok(())
    })
}

fn locate(view: &ScanCoefs, scan: usize, comp_id: u8, bx: usize, by: usize) -> Result<CompInfo, CoefError> {
    let comp = view
        .comps
        .iter()
        .find(|c| c.id == comp_id)
        .copied()
        .ok_or(CoefError::NoComponent { id: comp_id, scan })?;
    if bx >= comp.blocks_x || by >= comp.blocks_y {
        return Err(CoefError::BlockOutOfRange {
            id: comp_id,
            bx,
            by,
            max_x: comp.blocks_x,
            max_y: comp.blocks_y,
        });
    }
    Ok(comp)
}

pub(crate) fn expected_blocks(ctx: &ScanContext) -> usize {
    let (hmax, vmax) = sampling_max(&ctx.frame);
    if ctx.slots.len() > 1 {
        let mx = div_ceil(ctx.frame.width, 8u32.saturating_mul(u32::from(hmax))) as usize;
        let my = div_ceil(ctx.frame.height, 8u32.saturating_mul(u32::from(vmax))) as usize;
        let per_mcu: usize = ctx
            .slots
            .iter()
            .map(|(idx, _, _, _, _, _)| {
                let c = &ctx.frame.comps[*idx];
                usize::from(c.h) * usize::from(c.v)
            })
            .sum();
        mx.saturating_mul(my).saturating_mul(per_mcu)
    } else {
        let (idx, _, _, _, _, _) = &ctx.slots[0];
        let (bx, by) = comp_grid(&ctx.frame, &ctx.frame.comps[*idx]);
        bx.saturating_mul(by)
    }
}

fn rewrite_scan(
    editor: &mut Editor,
    index: usize,
    edit: impl FnOnce(&mut ScanCoefs) -> Result<(), CoefError>,
) -> Result<OpOutcome, CoefError> {
    let bytes = editor.materialize()?;
    let out = decode::decode_coefficients(&bytes);
    let refs = scans::scan_refs(editor)?;
    if refs.len() != out.contexts.len() {
        return Err(CoefError::ScanMapMismatch { scans: refs.len(), contexts: out.contexts.len() });
    }
    let ctx = out
        .contexts
        .get(index)
        .ok_or(CoefError::IndexOutOfRange { index, scans: out.contexts.len() })?;
    let mut view = scan_coefs(ctx, &out.blocks);
    let expected = expected_blocks(ctx);
    if view.blocks.len() != expected {
        return Err(CoefError::ScanIncomplete { index, got: view.blocks.len(), expected });
    }
    edit(&mut view)?;
    let physical = encode_scan(ctx, &view.blocks)?;
    Ok(scans::replace_scan_raw(editor, index, &physical)?)
}

// ---------------------------------------------------------------------------
// Re-encoder (same tables, same geometry, same restart interval)
// ---------------------------------------------------------------------------

fn code_map(t: &Huff) -> HashMap<u8, (u32, u8)> {
    t.codes().into_iter().map(|(sym, code, len)| (sym, (code, len))).collect()
}

/// MSB-first bit writer; whole bytes accumulate in `out` (unstuffed — the
/// caller stuffs each entropy chunk, markers stay raw).
#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    nbits: u8,
}

impl BitWriter {
    fn put(&mut self, value: u32, n: u8) {
        if n == 0 {
            return;
        }
        let mask = (1u32 << n) - 1; // n <= 16 here (code length or amplitude)
        self.acc = (self.acc << n) | (value & mask);
        self.nbits += n;
        while self.nbits >= 8 {
            self.nbits -= 8;
            self.out.push((self.acc >> self.nbits) as u8);
        }
        self.acc &= if self.nbits == 0 { 0 } else { (1u32 << self.nbits) - 1 };
    }

    /// Pad the current byte with 1-bits (T.81 F.1.2.3).
    fn pad(&mut self) {
        if self.nbits > 0 {
            let n = 8 - self.nbits;
            self.put((1u32 << n) - 1, n);
        }
    }
}

/// T.81 amplitude coding: category size + the low `size` bits of v (v-1 for
/// negatives). Total for every i32.
fn amplitude(v: i32) -> (u32, u8) {
    if v == 0 {
        return (0, 0);
    }
    let size = (32 - v.unsigned_abs().leading_zeros()) as u8;
    let mask = ((1u64 << size) - 1) as u32;
    let bits = if v > 0 { v as u32 } else { (v as i64 + (1i64 << size) - 1) as u32 };
    (bits & mask, size)
}

fn encode_block(
    w: &mut BitWriter,
    dc: &HashMap<u8, (u32, u8)>,
    ac: &HashMap<u8, (u32, u8)>,
    coef: &[i32; 64],
    pred: &mut i32,
) -> Result<(), CoefError> {
    let diff = coef[0].wrapping_sub(*pred);
    *pred = coef[0];
    let (bits, size) = amplitude(diff);
    if size > 11 {
        return Err(CoefError::ValueOutOfRange { value: diff, kind: "DC" });
    }
    let &(code, len) =
        dc.get(&size).ok_or(CoefError::SymbolMissing { kind: "DC", symbol: size, value: diff })?;
    w.put(code, len);
    if size > 0 {
        w.put(bits, size);
    }
    let mut run = 0usize;
    for k in 1..64 {
        let v = coef[ZIGZAG[k]];
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            let &(c, l) =
                ac.get(&0xF0).ok_or(CoefError::SymbolMissing { kind: "AC", symbol: 0xF0, value: v })?;
            w.put(c, l);
            run -= 16;
        }
        let (bits, size) = amplitude(v);
        if size > 10 {
            return Err(CoefError::ValueOutOfRange { value: v, kind: "AC" });
        }
        let sym = ((run as u8) << 4) | size;
        let &(c, l) =
            ac.get(&sym).ok_or(CoefError::SymbolMissing { kind: "AC", symbol: sym, value: v })?;
        w.put(c, l);
        w.put(bits, size);
        run = 0;
    }
    if run > 0 {
        let &(c, l) =
            ac.get(&0x00).ok_or(CoefError::SymbolMissing { kind: "AC", symbol: 0x00, value: 0 })?;
        w.put(c, l);
    }
    Ok(())
}

/// Flush the entropy chunk (stuffed) and start a new one after a raw RSTn.
fn restart(w: &mut BitWriter, chunks: &mut Vec<Vec<u8>>, seen: &mut u8) {
    w.pad();
    let done = std::mem::take(&mut w.out);
    chunks.last_mut().expect("chunk exists").extend(scans::stuff_scan_data(&done));
    chunks.push(vec![0xFF, 0xD0 + (*seen % 8)]);
    chunks.push(Vec::new());
    *seen += 1;
}

pub(crate) fn encode_scan(ctx: &ScanContext, blocks: &[CoefBlock]) -> Result<Vec<u8>, CoefError> {
    let mut map: HashMap<(usize, usize, usize), [i32; 64]> = HashMap::with_capacity(blocks.len());
    for b in blocks {
        map.insert((b.comp, b.bx, b.by), b.coef);
    }
    let encs: Vec<(HashMap<u8, (u32, u8)>, HashMap<u8, (u32, u8)>)> =
        ctx.slots.iter().map(|(_, _, _, dc, ac, _)| (code_map(dc), code_map(ac))).collect();
    let frame = &ctx.frame;
    let (hmax, vmax) = sampling_max(frame);
    let interval = usize::from(ctx.restart_interval);
    let mut preds = vec![0i32; frame.comps.len()];
    let mut w = BitWriter::default();
    let mut chunks: Vec<Vec<u8>> = vec![Vec::new()];
    let mut mcus = 0usize;
    let mut seen = 0u8;

    if ctx.slots.len() > 1 {
        let mcus_x = div_ceil(frame.width, 8u32.saturating_mul(u32::from(hmax))) as usize;
        let mcus_y = div_ceil(frame.height, 8u32.saturating_mul(u32::from(vmax))) as usize;
        for my in 0..mcus_y {
            for mx in 0..mcus_x {
                if interval != 0 && mcus > 0 && mcus % interval == 0 {
                    restart(&mut w, &mut chunks, &mut seen);
                    preds.iter_mut().for_each(|p| *p = 0);
                }
                for (slot, (idx, _, _, _, _, _)) in ctx.slots.iter().enumerate() {
                    let c = &frame.comps[*idx];
                    for v in 0..usize::from(c.v) {
                        for h in 0..usize::from(c.h) {
                            let bx = mx * usize::from(c.h) + h;
                            let by = my * usize::from(c.v) + v;
                            let coef = map
                                .get(&(*idx, bx, by))
                                .copied()
                                .ok_or(CoefError::BlockMissing { id: c.id, bx, by })?;
                            encode_block(&mut w, &encs[slot].0, &encs[slot].1, &coef, &mut preds[*idx])?;
                        }
                    }
                }
                mcus += 1;
            }
        }
    } else {
        let (idx, _, _, _, _, _) = &ctx.slots[0];
        let idx = *idx;
        let c = &frame.comps[idx];
        let (bxs, bys) = comp_grid(frame, c);
        for by in 0..bys {
            for bx in 0..bxs {
                if interval != 0 && mcus > 0 && mcus % interval == 0 {
                    restart(&mut w, &mut chunks, &mut seen);
                    preds[idx] = 0;
                }
                let coef = map
                    .get(&(idx, bx, by))
                    .copied()
                    .ok_or(CoefError::BlockMissing { id: c.id, bx, by })?;
                encode_block(&mut w, &encs[0].0, &encs[0].1, &coef, &mut preds[idx])?;
                mcus += 1;
            }
        }
    }
    w.pad();
    let done = std::mem::take(&mut w.out);
    chunks.last_mut().expect("chunk exists").extend(scans::stuff_scan_data(&done));
    Ok(chunks.concat())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::decode::tests::{Fixture, Opts};
    use crate::jpeg::parse::parse_jpeg;
    use rasterweave_core::limits::Limits;
    use rasterweave_core::validation::ValidityMode;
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

    fn block<'a>(view: &'a ScanCoefs, id: u8, bx: usize, by: usize) -> &'a CoefBlock {
        view.blocks.iter().find(|b| b.comp_id == id && b.bx == bx && b.by == by).expect("block")
    }

    #[test]
    fn inspection_reports_raw_coefficients_and_geometry() {
        let mut fx = Fixture::rgb(32, 32);
        fx.set_dc(0, 400);
        fx.coeffs[0][5][1] = 60;
        let ed = editor_for(&fx.build(&Opts::default()));
        let view = coefficients(&ed).unwrap();
        assert!(!view.partial, "issues: {:?}", view.issues);
        assert_eq!(view.scans.len(), 1);
        let s = &view.scans[0];
        assert!(s.interleaved && s.width == 32 && s.height == 32);
        // 4:2:0: Y grid 4×4 blocks, chroma 2×2 each.
        assert_eq!((s.comps[0].blocks_x, s.comps[0].blocks_y), (4, 4));
        assert_eq!((s.comps[1].blocks_x, s.comps[1].blocks_y), (2, 2));
        assert_eq!(s.blocks.len(), 16 + 4 + 4);
        assert_eq!(block(s, 1, 1, 1).coef[0], 400);
        assert_eq!(block(s, 1, 1, 1).coef[1], 60);
        assert_eq!(block(s, 2, 0, 0).coef[0], 0);
    }

    #[test]
    fn unedited_reencode_is_byte_identical() {
        // The fixture encoder and the production re-encoder must agree:
        // same canonical codes, padding, stuffing and restart placement.
        for opts in [
            Opts::default(),
            Opts { dri: Some(1), ..Opts::default() },
            Opts { separate_scans: true, ..Opts::default() },
        ] {
            let mut fx = Fixture::rgb(32, 32);
            fx.set_dc(0, 300);
            fx.coeffs[0][3][2] = -45;
            let bytes = fx.build(&opts);
            let mut ed = preserve(&bytes);
            let before = ed.materialize().unwrap();
            // Touch one coefficient with its own current value: a no-op edit
            // still re-encodes the scan, so bytes must come back identical.
            set_coefficient(&mut ed, 0, 1, 0, 0, 0, 300).unwrap();
            assert_eq!(ed.materialize().unwrap(), before, "opts: {opts:?}");
        }
    }

    #[test]
    fn dc_edit_changes_pixels_and_undo_restores_bytes() {
        let mut fx = Fixture::rgb(8, 8);
        fx.set_dc(0, 400);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        let scan_start = scans::scan_ref(&ed, 0).unwrap().span.start as usize;
        set_coefficient(&mut ed, 0, 1, 0, 0, 0, 800).unwrap();
        let after = ed.materialize().unwrap();
        assert_ne!(after, bytes);
        // DC-only level: 128 + 800/8 = 228.
        let out = decode::preview_jpeg(&after, &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial, "issues: {:?}", out.issues);
        assert_eq!(&out.image.unwrap().rgba[..4], &[228, 228, 228, 255]);
        // Coefficient view agrees; metadata/other segments untouched.
        let view = coefficients(&ed).unwrap();
        assert_eq!(block(&view.scans[0], 1, 0, 0).coef[0], 800);
        // Everything before the scan (headers/tables) and the EOI stay identical.
        assert_eq!(&after[..scan_start], &bytes[..scan_start]);
        assert_eq!(&after[after.len() - 2..], &[0xFF, 0xD9]);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn ac_edit_round_trips_through_the_decoder() {
        let fx = Fixture::rgb(8, 8);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        set_coefficient(&mut ed, 0, 1, 0, 0, 1, 60).unwrap();
        let view = coefficients(&ed).unwrap();
        assert_eq!(block(&view.scans[0], 1, 0, 0).coef[1], 60);
        let out = decode::preview_jpeg(&ed.materialize().unwrap(), &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial);
        let img = out.image.unwrap();
        assert_ne!(img.rgba[..4], img.rgba[28..32], "AC must modulate the block");
    }

    #[test]
    fn restart_markers_survive_reencoding() {
        let mut fx = Fixture::rgb(32, 32);
        for (i, b) in fx.coeffs[0].iter_mut().enumerate() {
            b[0] = i as i32 * 24;
        }
        let bytes = fx.build(&Opts { dri: Some(1), ..Opts::default() });
        let mut ed = preserve(&bytes);
        // Edit the LAST MCU's Y DC: prediction across restarts must hold.
        set_coefficient(&mut ed, 0, 1, 3, 3, 0, 15 * 24 + 100).unwrap();
        let after = ed.materialize().unwrap();
        assert_ne!(after, bytes, "the DC edit must change the scan");
        let scan = scans::read_scan_raw(&ed, 0).unwrap();
        let markers: Vec<u8> = scan
            .windows(2)
            .filter(|w| w[0] == 0xFF && (0xD0..=0xD7).contains(&w[1]))
            .map(|w| w[1])
            .collect();
        assert_eq!(markers, vec![0xD0, 0xD1, 0xD2], "one marker per MCU boundary");
        let view = coefficients(&ed).unwrap();
        assert!(!view.partial);
        assert_eq!(block(&view.scans[0], 1, 3, 3).coef[0], 15 * 24 + 100);
        assert_eq!(block(&view.scans[0], 1, 0, 0).coef[0], 0);
    }

    #[test]
    fn non_interleaved_scan_edit_leaves_other_scans_untouched() {
        let mut fx = Fixture::rgb(16, 8);
        fx.set_dc(0, 160);
        fx.set_dc(1, -80);
        let bytes = fx.build(&Opts { separate_scans: true, ..Opts::default() });
        let mut ed = preserve(&bytes);
        let refs = scans::scan_refs(&ed).unwrap();
        assert_eq!(refs.len(), 3);
        set_coefficient(&mut ed, 1, 2, 0, 0, 0, 40).unwrap();
        let view = coefficients(&ed).unwrap();
        assert_eq!(view.scans.len(), 3);
        assert_eq!(block(&view.scans[1], 2, 0, 0).coef[0], 40);
        assert_eq!(block(&view.scans[0], 1, 0, 0).coef[0], 160);
        assert_eq!(block(&view.scans[2], 3, 0, 0).coef[0], 0);
        // Scans 0 and 2 byte-identical.
        let after = ed.materialize().unwrap();
        let r0 = scans::scan_ref(&editor_for(&bytes), 0).unwrap();
        let n0 = scans::scan_ref(&ed, 0).unwrap();
        assert_eq!(
            &bytes[r0.span.start as usize..r0.span.checked_end().unwrap() as usize],
            &after[n0.span.start as usize..n0.span.checked_end().unwrap() as usize]
        );
    }

    #[test]
    fn missing_table_symbol_is_refused_without_changes() {
        // Restrict the DC table to categories 0..=4, then ask for a DC that
        // needs category 9 (value 400): refused, document unchanged.
        let mut fx = Fixture::rgb(8, 8);
        let mut bytes = fx.build(&Opts::default());
        // Rebuild the DC DHT with only five symbols: locate FF C4 00 ...
        let at = bytes.windows(2).position(|w| w == [0xFF, 0xC4]).unwrap();
        let len = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        let mut payload = vec![0x00u8];
        let mut counts = [0u8; 16];
        counts[3] = 5; // five 4-bit codes
        payload.extend_from_slice(&counts);
        payload.extend(0..=4u8);
        let mut seg = vec![0xFF, 0xC4];
        seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        seg.extend_from_slice(&payload);
        bytes.splice(at..at + 2 + len, seg);
        fx.set_dc(0, 0);
        let mut ed = preserve(&bytes);
        let before = ed.materialize().unwrap();
        let err = set_coefficient(&mut ed, 0, 1, 0, 0, 0, 400).unwrap_err();
        assert!(matches!(err, CoefError::SymbolMissing { kind: "DC", symbol: 9, .. }), "{err}");
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn truncated_scan_refuses_reencoding() {
        let mut fx = Fixture::rgb(32, 32);
        fx.set_dc(0, 400);
        let full = fx.build(&Opts::default());
        let cut = &full[..full.len() - 22];
        let mut ed = preserve(cut);
        let before = ed.materialize().unwrap();
        let err = set_coefficient(&mut ed, 0, 1, 0, 0, 0, 100).unwrap_err();
        assert!(matches!(err, CoefError::ScanIncomplete { .. }), "{err}");
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn addressing_and_range_errors_are_explicit() {
        let fx = Fixture::rgb(8, 8);
        let bytes = fx.build(&Opts::default());
        let mut ed = preserve(&bytes);
        let before = ed.materialize().unwrap();
        assert!(matches!(
            set_coefficient(&mut ed, 0, 1, 0, 0, 64, 1).unwrap_err(),
            CoefError::CoefOutOfRange { k: 64 }
        ));
        assert!(matches!(
            set_coefficient(&mut ed, 0, 9, 0, 0, 0, 1).unwrap_err(),
            CoefError::NoComponent { id: 9, .. }
        ));
        assert!(matches!(
            set_coefficient(&mut ed, 0, 1, 4, 0, 0, 1).unwrap_err(),
            CoefError::BlockOutOfRange { .. }
        ));
        assert!(matches!(
            set_coefficient(&mut ed, 5, 1, 0, 0, 0, 1).unwrap_err(),
            CoefError::IndexOutOfRange { .. }
        ));
        // AC category 11 does not exist (max 10).
        assert!(matches!(
            set_coefficient(&mut ed, 0, 1, 0, 0, 1, 2000).unwrap_err(),
            CoefError::ValueOutOfRange { kind: "AC", .. }
        ));
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn block_replace_and_quant_interaction() {
        let fx = Fixture::rgb(8, 8);
        let bytes = fx.build(&Opts { quant: 2, ..Opts::default() });
        let mut ed = preserve(&bytes);
        let mut coef = [0i32; 64];
        coef[0] = 100; // raw; dequantized 200 → level 128 + 200/8 = 153
        set_block_coefficients(&mut ed, 0, 1, 0, 0, &coef).unwrap();
        let out = decode::preview_jpeg(&ed.materialize().unwrap(), &PreviewLimits::default());
        assert!(out.succeeded());
        assert_eq!(&out.image.unwrap().rgba[..4], &[153, 153, 153, 255]);
        let view = coefficients(&ed).unwrap();
        assert_eq!(block(&view.scans[0], 1, 0, 0).coef, coef);
    }
}
