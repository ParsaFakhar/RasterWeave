//! IDAT compressed-payload access (F018; inventory P18–P21; TASK categories
//! G/H/I/R; W3C PNG §11.4, RFC 1950/1951).
//!
//! The image data stream is the concatenation of all IDAT data payloads in
//! file order. This module provides:
//! - [`idat_segments`] / [`collect_stream`]: the concat view in *current*
//!   document coordinates (spans stay addressable after raw edits, D015).
//! - [`split_idat`] / [`merge_idats`]: chunk-boundary operations lowered to a
//!   single `RawReplace` each (one undo step; payloads byte-identical, new
//!   chunks built with correct length + CRC — generation, not repair).
//! - `decorate_zlib` (parse-time): zlib header fields on the first IDAT,
//!   Adler-32 field on the IDAT holding the trailer, stream issues attached.
//!
//! Deflate block inspection is [`crate::png::zlib::inspect_deflate`] (API
//! level: blocks are bit-granular and may cross chunk boundaries, so they
//! are not tree nodes; stored-block data spans are in stream coordinates).
//! Editing never requires a decodable stream (TASK 3.12).

use rasterweave_core::limits::{to_usize, Limits};
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{
    Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, PathTarget, Span, StructureTree,
    TreeBuilder,
};
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

use crate::png::chunks::{build_chunk, check_order, is_chunk_type};
use crate::png::zlib;

/// One complete IDAT chunk's data payload, in current document coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdatSegment {
    pub node: NodeId,
    /// Stable tree path of the chunk (`png/IDAT[k]`, k counts all IDATs).
    pub path: String,
    /// Data payload span (excludes the 12-byte chunk frame).
    pub data: Span,
}

/// Ordered complete-IDAT payload segments. Truncated/malformed IDAT nodes
/// are excluded (their bytes stay verbatim); path indices still count them
/// so paths match the parser's `label_counts` numbering.
pub fn idat_segments(tree: &StructureTree) -> Vec<IdatSegment> {
    let root = tree.root();
    let root_label = tree.node(root).map(|n| n.label.clone()).unwrap_or_default();
    let mut out = Vec::new();
    let mut k: u64 = 0;
    let Some(r) = tree.node(root) else { return out };
    for &cid in &r.children {
        let Some(n) = tree.node(cid) else { continue };
        if n.label != "IDAT" {
            continue;
        }
        let path = format!("{root_label}/IDAT[{k}]");
        k += 1;
        if n.flags.malformed || n.flags.trailing || n.span.len < 12 {
            continue;
        }
        out.push(IdatSegment { node: cid, path, data: Span::new(n.span.start + 8, n.span.len - 12) });
    }
    out
}

/// Concatenated IDAT stream bytes + segment map (current coordinates).
pub fn collect_stream(editor: &Editor) -> Result<(Vec<u8>, Vec<IdatSegment>), MutationError> {
    let tree = editor.tree().ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
    let segs = idat_segments(tree);
    let mut stream = Vec::new();
    for s in &segs {
        let end = s.data.checked_end().ok_or(MutationError::Overflow { what: "IDAT span end" })?;
        stream.extend_from_slice(&editor.read_range(s.data.start, end)?);
    }
    Ok((stream, segs))
}

/// Split the IDAT at `target` into two adjacent IDATs at payload byte
/// offset `at` (0 < at < payload length). The concatenated stream is
/// unchanged; both new chunks carry correct length + CRC. One undo step.
/// The tree is stale afterwards by design — re-parse to refresh.
pub fn split_idat(editor: &mut Editor, target: &str, at: u64) -> Result<OpOutcome, MutationError> {
    let (nid, chunk_span, payload_len) = {
        let tree = editor.tree().ok_or_else(|| MutationError::TargetNotFound { target: target.into() })?;
        let Some(PathTarget::Node(nid)) = tree.resolve_path(target) else {
            return Err(MutationError::TargetNotFound { target: target.into() });
        };
        let n = tree.node(nid).ok_or_else(|| MutationError::TargetNotFound { target: target.into() })?;
        if n.label != "IDAT" || n.flags.malformed || n.span.len < 12 {
            return Err(MutationError::UnsupportedValue { target: target.into(), what: "split requires a complete IDAT chunk" });
        }
        (nid, n.span, n.span.len - 12)
    };
    if at == 0 || at >= payload_len {
        return Err(MutationError::InvalidLength { what: "IDAT split offset", requested: at, available: payload_len });
    }
    let at_usize = to_usize(at).map_err(|_| MutationError::Overflow { what: "IDAT split offset" })?;
    let payload = editor.read_range(chunk_span.start + 8, chunk_span.start + 8 + payload_len)?;
    let mut bytes = build_chunk(b"IDAT", &payload[..at_usize])?;
    bytes.extend_from_slice(&build_chunk(b"IDAT", &payload[at_usize..])?);
    // Preserve mode: the resulting type sequence must stay ordered (an
    // extra adjacent IDAT never breaks a valid sequence, but a file that
    // is already mis-ordered must not be silently blessed).
    ensure_result_order(editor, nid, 1, target)?;
    editor.apply(&MutationOp::RawReplace { range: chunk_span, bytes })
}

/// Merge all IDAT chunks into one (payloads concatenated in file order).
/// Requires ≥2 complete IDATs and *contiguous* IDAT chunks — merging across
/// intervening chunks would reorder stream bytes, so it is rejected in
/// every mode. One undo step; re-parse afterwards.
pub fn merge_idats(editor: &mut Editor) -> Result<OpOutcome, MutationError> {
    let (payload, span, nid, merged) = {
        let tree = editor.tree().ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let root = tree.root();
        let r = tree.node(root).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let idx: Vec<usize> = r.children.iter().enumerate()
            .filter(|&(_, &c)| tree.node(c).map(|n| n.label == "IDAT").unwrap_or(false))
            .map(|(i, _)| i)
            .collect();
        let (Some(&fi), Some(&li)) = (idx.first(), idx.last()) else {
            return Err(MutationError::UnsupportedValue { target: "IDAT".into(), what: "no IDAT chunks to merge" });
        };
        if idx.len() < 2 {
            return Err(MutationError::UnsupportedValue { target: "IDAT".into(), what: "merge requires at least two IDAT chunks" });
        }
        // Every root child from first to last must be a complete,
        // byte-contiguous IDAT (no foreign or truncated chunk in between).
        let mut prev_end: Option<u64> = None;
        for &ci in &idx {
            // also verify there are no non-IDAT children inside the range
            let n = tree.node(r.children[ci]).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
            if n.flags.malformed || n.span.len < 12 {
                return Err(MutationError::OrderingViolation { target: "IDAT".into(), rule: "truncated IDAT inside the merge range".into() });
            }
            if let Some(pe) = prev_end {
                if n.span.start != pe {
                    return Err(MutationError::OrderingViolation { target: "IDAT".into(), rule: "IDAT chunks must be contiguous to merge".into() });
                }
            }
            prev_end = Some(n.span.start + n.span.len);
        }
        if li - fi + 1 != idx.len() {
            return Err(MutationError::OrderingViolation { target: "IDAT".into(), rule: "non-IDAT chunk between IDATs; merge would reorder stream bytes".into() });
        }
        let first_node = tree.node(r.children[fi]).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let last_node = tree.node(r.children[li]).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let span = Span::new(first_node.span.start, last_node.span.start + last_node.span.len - first_node.span.start);
        let mut payload = Vec::new();
        for &ci in &idx {
            let n = tree.node(r.children[ci]).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
            payload.extend_from_slice(&editor.read_range(n.span.start + 8, n.span.start + n.span.len - 4)?);
        }
        (payload, span, r.children[fi], idx.len())
    };
    let bytes = build_chunk(b"IDAT", &payload)?;
    ensure_result_order(editor, nid, -((merged - 1) as i64), "IDAT")?;
    editor.apply(&MutationOp::RawReplace { range: span, bytes })
}

/// Replace the whole contiguous IDAT run with a single IDAT chunk whose
/// data payload is `payload` (F020/F021 re-encode path). Requires at least
/// one complete IDAT and byte-contiguous IDAT chunks (a foreign chunk in
/// between would reorder stream bytes). The chunk frame (length + CRC) is
/// generated; one `RawReplace` = one undo step. The tree is stale
/// afterwards by design — re-parse to refresh.
pub fn replace_stream(editor: &mut Editor, payload: &[u8]) -> Result<OpOutcome, MutationError> {
    let (span, first_node, count) = {
        let tree = editor.tree().ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let root = tree.root();
        let r = tree.node(root).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let mut first_idx: Option<usize> = None;
        let mut last_idx = 0usize;
        let mut prev_end: Option<u64> = None;
        for (i, &c) in r.children.iter().enumerate() {
            let n = tree.node(c).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
            if n.label != "IDAT" {
                continue;
            }
            if n.flags.malformed || n.span.len < 12 {
                return Err(MutationError::OrderingViolation {
                    target: "IDAT".into(),
                    rule: "truncated/malformed IDAT in the stream".into(),
                });
            }
            if let Some(pe) = prev_end {
                if n.span.start != pe {
                    return Err(MutationError::OrderingViolation {
                        target: "IDAT".into(),
                        rule: "IDAT chunks must be contiguous to replace the stream".into(),
                    });
                }
            }
            if first_idx.is_none() {
                first_idx = Some(i);
            }
            last_idx = i;
            prev_end = Some(n.span.start + n.span.len);
        }
        let Some(fi) = first_idx else {
            return Err(MutationError::UnsupportedValue { target: "IDAT".into(), what: "no IDAT chunks to replace" });
        };
        // Every child between first and last must itself be a complete IDAT.
        for &c in &r.children[fi..=last_idx] {
            let n = tree.node(c).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
            if n.label != "IDAT" {
                return Err(MutationError::OrderingViolation {
                    target: "IDAT".into(),
                    rule: "non-IDAT chunk between IDATs; replacing the stream would reorder bytes".into(),
                });
            }
        }
        let first = tree.node(r.children[fi]).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let last = tree.node(r.children[last_idx]).ok_or(MutationError::TargetNotFound { target: "IDAT".into() })?;
        let end = last.span.checked_end().ok_or(MutationError::Overflow { what: "IDAT span end" })?;
        (Span::new(first.span.start, end - first.span.start), r.children[fi], last_idx - fi + 1)
    };
    let bytes = build_chunk(b"IDAT", payload)?;
    ensure_result_order(editor, first_node, -((count as i64) - 1), "IDAT")?;
    editor.apply(&MutationOp::RawReplace { range: span, bytes })
}

/// Preserve-mode ordering check on the *resulting* chunk-type sequence.
/// `extra_idats` is the signed change in IDAT count at node `nid`'s position
/// (+1 split, -(n-1) merge). Other modes allow controlled inconsistencies.
fn ensure_result_order(editor: &Editor, nid: NodeId, extra_idats: i64, target: &str) -> Result<(), MutationError> {
    if editor.policies().mode != ValidityMode::Preserve {
        return Ok(());
    }
    let Some(tree) = editor.tree() else { return Ok(()) };
    let root = tree.root();
    let Some(r) = tree.node(root) else { return Ok(()) };
    let Some(pos) = r.children.iter().position(|&c| c == nid) else { return Ok(()) };
    let mut types: Vec<String> = r.children.iter()
        .filter_map(|&c| tree.node(c))
        .filter(|n| is_chunk_type(&n.label))
        .map(|n| n.label.clone())
        .collect();
    // Position of nid among chunk-typed children.
    let chunk_pos = r.children[..pos].iter()
        .filter_map(|&c| tree.node(c))
        .filter(|n| is_chunk_type(&n.label))
        .count();
    if extra_idats > 0 {
        for _ in 0..extra_idats {
            types.insert(chunk_pos + 1, "IDAT".into());
        }
    } else if extra_idats < 0 {
        let remove = (-extra_idats) as usize;
        let end = (chunk_pos + 1 + remove).min(types.len());
        types.drain(chunk_pos + 1..end);
    }
    if let Some(v) = check_order(&types).into_iter().find(|i| i.severity == Severity::Error) {
        return Err(MutationError::OrderingViolation { target: target.into(), rule: v.message });
    }
    Ok(())
}

/// Parse-time zlib decoration over the concatenated IDAT stream (original
/// coordinates == current coordinates at parse time). `idats` lists every
/// complete IDAT as (chunk node, path, whole-chunk span) in file order.
pub(crate) fn decorate_zlib(
    b: &mut TreeBuilder,
    bytes: &[u8],
    idats: &[(NodeId, String, Span)],
    limits: &Limits,
    node_count: &mut u64,
    issues: &mut Vec<Issue>,
) {
    let Some((first_node, first_path, _)) = idats.first() else { return };
    let (_, last_path, _) = idats.last().expect("non-empty checked above");
    let segs: Vec<Span> = idats.iter().map(|(_, _, c)| Span::new(c.start + 8, c.len - 12)).collect();
    let Some(total) = segs.iter().try_fold(0u64, |acc, s| acc.checked_add(s.len)) else { return };
    if limits.check_alloc(total).is_err() {
        issues.push(Issue::new(Severity::Warning, "png.idat_cap", "IDAT stream too large to inspect; payloads preserved verbatim").at_target(first_path.clone()));
        return;
    }
    let mut stream = Vec::with_capacity(total as usize); // total <= max_alloc
    for s in &segs {
        let (Ok(a), Ok(z)) = (to_usize(s.start), to_usize(s.start + s.len)) else { return };
        stream.extend_from_slice(bytes.get(a..z).unwrap_or(&[]));
    }
    let insp = zlib::inspect_deflate(&stream, limits.max_nodes);

    // zlib header node + bit fields on the first IDAT (P19).
    let data0 = segs[0];
    if data0.len >= 2 && *node_count + 1 <= limits.max_nodes {
        if let Ok(hn) = b.add_node(*first_node, NodeKind::Structure, "zlib_header", Span::new(data0.start, 2), NodeFlags::default()) {
            *node_count += 1;
            let (cmf, flg) = (stream[0], stream[1]);
            let cmf_span = Span::new(data0.start, 1);
            let flg_span = Span::new(data0.start + 1, 1);
            let _ = b.add_field(hn, Field::new("cmf", cmf_span, FieldValue::U8(cmf)));
            let _ = b.add_field(hn, Field::new("flg", flg_span, FieldValue::U8(flg)));
            let _ = b.add_field(hn, Field::new("cm", cmf_span, FieldValue::Bits { raw: u64::from(cmf & 0x0F), width: 4 }).with_bit_offset(0));
            let _ = b.add_field(hn, Field::new("cinfo", cmf_span, FieldValue::Bits { raw: u64::from(cmf >> 4), width: 4 }).with_bit_offset(4));
            let _ = b.add_field(hn, Field::new("fcheck", flg_span, FieldValue::Bits { raw: u64::from(flg & 0x1F), width: 5 }).with_bit_offset(0));
            let _ = b.add_field(hn, Field::new("fdict", flg_span, FieldValue::Bits { raw: u64::from((flg >> 5) & 1), width: 1 }).with_bit_offset(5));
            let _ = b.add_field(hn, Field::new("flevel", flg_span, FieldValue::Bits { raw: u64::from(flg >> 6), width: 2 }).with_bit_offset(6));
        }
    }

    // Stream issues: header/deflate problems target the first IDAT,
    // trailer problems the last (P19/P20/P21).
    for iss in insp.issues {
        let path = if iss.code.starts_with("png.adler") { last_path } else { first_path };
        issues.push(iss.at_target(path.clone()));
    }

    // Adler-32 field (P21) on the IDAT that holds all four trailer bytes.
    // A trailer split across two IDATs is legal but has no single-span
    // representation; it stays accessible via the concat view + raw ops.
    if let Some((at, value)) = insp.adler {
        let mut base = 0u64;
        for (i, s) in segs.iter().enumerate() {
            let within = at.checked_sub(base).map(|rel| {
                rel.checked_add(4).map(|e| e <= s.len).unwrap_or(false)
            }).unwrap_or(false);
            if within {
                let file_at = s.start + (at - base);
                let _ = b.add_field(idats[i].0, Field::new("adler32", Span::new(file_at, 4), FieldValue::U32(value)).with_endian(Endian::Big));
                break;
            }
            base = base.saturating_add(s.len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::fixture::{
        chunk, ihdr_data, png_with_stream, scanlines_2x2_rgb, valid_png, zlib_stream, SIGNATURE,
    };
    use crate::png::parse::{parse_png, PngAdapter};
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::checksum::adler32;
    use rasterweave_core::validation::RecalcPolicy;
    use std::sync::Arc;

    fn editor(bytes: &[u8]) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    fn reparse(ed: &Editor) -> rasterweave_core::adapter::ParseOutcome {
        parse_png(&ed.materialize().unwrap(), &Limits::default())
    }

    #[test]
    fn concat_view_matches_stream() {
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let bytes = png_with_stream(&stream, &[5, stream.len() - 3]);
        let ed = editor(&bytes);
        let (got, segs) = collect_stream(&ed).unwrap();
        assert_eq!(got, stream);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].path, "png/IDAT[0]");
        assert_eq!(segs[2].path, "png/IDAT[2]");
        // Segments are byte-contiguous modulo the 12-byte chunk frames.
        for w in segs.windows(2) {
            assert_eq!(w[1].data.start, w[0].data.start + w[0].data.len + 12);
        }
    }

    #[test]
    fn split_and_merge_roundtrip() {
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let bytes = png_with_stream(&stream, &[7]);
        let mut ed = editor(&bytes);
        // Split the first IDAT at payload byte 3.
        split_idat(&mut ed, "png/IDAT[0]", 3).unwrap();
        let out = reparse(&ed);
        assert_eq!(crate::png::fields::idat_nodes(&out.tree).len(), 3);
        ed.set_tree(out.tree); // structural ops leave the tree stale by design
        let (got, _) = collect_stream(&ed).unwrap();
        assert_eq!(got, stream, "split must not change the stream");
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), ed.materialize().unwrap());
        // One undo step restores the original file exactly.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
        ed.redo().unwrap();
        let out = reparse(&ed);
        ed.set_tree(out.tree);
        // Merge back to a single IDAT: byte-identical to a fresh single-IDAT file.
        merge_idats(&mut ed).unwrap();
        let single = png_with_stream(&stream, &[]);
        assert_eq!(ed.materialize().unwrap(), single);
        let out = reparse(&ed);
        assert_eq!(crate::png::fields::idat_nodes(&out.tree).len(), 1);
        ed.set_tree(out.tree);
        // Merging a single IDAT is rejected.
        assert!(merge_idats(&mut ed).is_err());
        // Degenerate split offsets are rejected.
        assert!(split_idat(&mut ed, "png/IDAT[0]", 0).is_err());
        assert!(split_idat(&mut ed, "png/IDAT[0]", stream.len() as u64).is_err());
        // Non-IDAT target is rejected.
        assert!(split_idat(&mut ed, "png/IHDR[0]", 1).is_err());
    }

    #[test]
    fn merge_noncontiguous_rejected() {
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IDAT", &stream[..4]));
        bytes.extend_from_slice(&chunk(b"tEXt", b"Key\0Value"));
        bytes.extend_from_slice(&chunk(b"IDAT", &stream[4..]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let mut ed = editor(&bytes);
        let err = merge_idats(&mut ed).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
        // Nothing was mutated.
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn header_fields_present_and_editable() {
        let bytes = valid_png();
        let out = parse_png(&bytes, &Limits::default());
        let t = &out.tree;
        let PathTarget::Field(_, fi) = t.resolve_path("png/IDAT[0]/zlib_header/cmf").unwrap() else { panic!("cmf field") };
        let nid = match t.resolve_path("png/IDAT[0]/zlib_header").unwrap() { PathTarget::Node(n) => n, _ => panic!() };
        assert_eq!(t.node(nid).unwrap().fields[fi].value, FieldValue::U8(0x78));
        // Edit FDICT via its bit field; re-parse surfaces dict + check issues.
        let mut ed = editor(&bytes);
        ed.apply(&MutationOp::SetField {
            target: "png/IDAT[0]/zlib_header/fdict".into(),
            value: FieldValue::Bits { raw: 1, width: 1 },
        }).unwrap();
        let out = reparse(&ed);
        assert!(out.issues.iter().any(|i| i.code == "png.zlib_dict"), "{:?}", out.issues);
        assert!(out.issues.iter().any(|i| i.code == "png.zlib_check"));
        // CM edit to a non-deflate method is reported too.
        let mut ed = editor(&bytes);
        ed.apply(&MutationOp::SetField {
            target: "png/IDAT[0]/zlib_header/cm".into(),
            value: FieldValue::Bits { raw: 7, width: 4 },
        }).unwrap();
        let out = reparse(&ed);
        assert!(out.issues.iter().any(|i| i.code == "png.zlib_method"));
    }

    #[test]
    fn adler_field_and_policies() {
        let bytes = valid_png();
        let out = parse_png(&bytes, &Limits::default());
        let t = &out.tree;
        let PathTarget::Field(nid, fi) = t.resolve_path("png/IDAT[0]/adler32").unwrap() else { panic!("adler32 field") };
        let f = &t.node(nid).unwrap().fields[fi];
        assert_eq!(f.value, FieldValue::U32(adler32(&scanlines_2x2_rgb())));
        let at = f.span.start as usize;

        // Raw mode (default Preserve policy): export leaves the trailer alone.
        let ed = editor(&bytes);
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), bytes);

        // Explicit writes the chosen value into the export only.
        let mut ed = editor(&bytes);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Explicit(0x1122_3344));
        let exported = PngAdapter.serialize(&ed).unwrap();
        assert_eq!(&exported[at..at + 4], &0x1122_3344u32.to_be_bytes());
        assert_eq!(ed.materialize().unwrap(), bytes, "document untouched by export fixup");

        // Recalculate (F019): computes the true Adler-32 from the inflated
        // stream; on an intact file the export equals the original bytes.
        let mut ed = editor(&bytes);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Recalculate);
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), bytes);

        // Out-of-range explicit value: policy error, never truncation.
        let mut ed = editor(&bytes);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Explicit(u64::MAX));
        assert!(matches!(PngAdapter.serialize(&ed), Err(rasterweave_core::adapter::SerializeError::Policy { .. })));
    }

    #[test]
    fn adler_split_across_idats_has_no_field() {
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        // Split inside the 4-byte trailer: legal stream, no single-span field.
        let bytes = png_with_stream(&stream, &[stream.len() - 2]);
        let out = parse_png(&bytes, &Limits::default());
        let t = &out.tree;
        assert!(t.resolve_path("png/IDAT[0]/adler32").is_none());
        assert!(t.resolve_path("png/IDAT[1]/adler32").is_none());
        let ed = editor(&bytes);
        let (got, _) = collect_stream(&ed).unwrap();
        assert_eq!(got, stream);
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), bytes);
    }

    #[test]
    fn payload_raw_ops_and_crc_policies() {
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let bytes = png_with_stream(&stream, &[6]);
        // Raw replace inside the second IDAT's payload.
        let mut ed = editor(&bytes);
        let (_, segs) = collect_stream(&ed).unwrap();
        let target = Span::new(segs[1].data.start + 1, 1);
        ed.apply(&MutationOp::RawReplace { range: target, bytes: vec![0xFF] }).unwrap();
        let dirty = ed.materialize().unwrap();
        assert_ne!(dirty, bytes);
        // Raw mode: bad CRC stays bad on export.
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), dirty);
        // Structural + explicit recalc classes: export fixes length + CRC.
        ed.set_mode(ValidityMode::Structural);
        ed.policies_mut().set("png.chunk_crc", RecalcPolicy::Recalculate);
        ed.policies_mut().set("png.chunk_length", RecalcPolicy::Recalculate);
        let fixed = PngAdapter.serialize(&ed).unwrap();
        let out = parse_png(&fixed, &Limits::default());
        assert!(!out.issues.iter().any(|i| i.code == "png.crc"), "{:?}", out.issues);
        // Truncate + extend the payload span; recalc export repairs frames.
        let mut ed = editor(&bytes);
        let (_, segs) = collect_stream(&ed).unwrap();
        ed.apply(&MutationOp::Truncate { range: segs[0].data, new_len: segs[0].data.len - 2 }).unwrap();
        ed.apply(&MutationOp::Extend { range: Span::new(segs[0].data.start, segs[0].data.len - 2), new_len: segs[0].data.len - 2 + 3, pattern: vec![0xAA] }).unwrap();
        ed.set_mode(ValidityMode::Structural);
        ed.policies_mut().set("png.chunk_crc", RecalcPolicy::Recalculate);
        ed.policies_mut().set("png.chunk_length", RecalcPolicy::Recalculate);
        let fixed = PngAdapter.serialize(&ed).unwrap();
        let out = parse_png(&fixed, &Limits::default());
        assert!(!out.issues.iter().any(|i| i.code == "png.crc" || i.code == "png.truncated"), "{:?}", out.issues);
        // The stream changed exactly as requested: -2 bytes then +3 of 0xAA.
        let ed2 = editor(&fixed);
        let (got, _) = collect_stream(&ed2).unwrap();
        let mut want = stream.clone();
        want.drain(4..6); // first IDAT payload is stream[..6]; drop its last 2
        want.splice(4..4, [0xAA, 0xAA, 0xAA]);
        assert_eq!(got, want);
    }

    #[test]
    fn preserve_mode_split_order_and_adler_recalc() {
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let bytes = png_with_stream(&stream, &[7]);
        let mut ed = editor(&bytes);
        ed.set_mode(ValidityMode::Preserve);
        // Split is order-safe in Preserve mode.
        split_idat(&mut ed, "png/IDAT[0]", 2).unwrap();
        let out = reparse(&ed);
        ed.set_tree(out.tree);
        // Preserve mode recalculates CRC/length/adler on export; the split
        // built correct frames and the stream is intact → export == bytes.
        let exported = PngAdapter.serialize(&ed).unwrap();
        assert_eq!(exported, ed.materialize().unwrap());
        let out = parse_png(&exported, &Limits::default());
        assert!(!out.issues.iter().any(|i| i.code == "png.crc"));
        // Corrupt one payload byte: the deflate stream no longer decodes,
        // so adler Recalculate must refuse with a clear policy error...
        let (_, segs) = collect_stream(&ed).unwrap();
        ed.apply(&MutationOp::RawReplace { range: Span::new(segs[0].data.start, 1), bytes: vec![0xFF] }).unwrap();
        assert!(matches!(PngAdapter.serialize(&ed), Err(rasterweave_core::adapter::SerializeError::Policy { .. })));
        // ...while CRC/length recalc with an adler override still repairs
        // the chunk frames (the stream corruption stays — decode is separate).
        ed.policies_mut().set("png.adler32", RecalcPolicy::Preserve);
        let exported = PngAdapter.serialize(&ed).unwrap();
        let out = parse_png(&exported, &Limits::default());
        assert!(!out.issues.iter().any(|i| i.code == "png.crc"));
    }
}
