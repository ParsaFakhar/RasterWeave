//! PNG export flow (F023; TASK 3.7 steps 10–12, 3.12 lossless model).
//!
//! Export = adapter serialization with the requested CRC/length/Adler
//! policies (F016) + a fresh parse of the result + a reproducible session
//! sidecar (F008/F009). The session records the *logical* document (the
//! materialized op log). When policy fixups change bytes — Preserve mode
//! recalculates chunk CRCs and lengths, Structural/Raw preserve them — the
//! exported bytes are the fixed-up view while the session reproduces the
//! pre-fixup document. [`Exported::bytes_match_session`] reports which case
//! applies instead of hiding it.
//!
//! Reopening never gates export: the returned [`ParseOutcome`] may contain
//! issues, and callers decide what to do with them.

use rasterweave_core::adapter::{FormatAdapter, SerializeError};
use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError};
use rasterweave_core::session::{SessionError, SessionFile};
use rasterweave_core::validation::ValidationReport;

use crate::png::parse::parse_png;
use rasterweave_core::adapter::ParseOutcome;
use crate::png::PngAdapter;

/// Export failure.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error(transparent)]
    Serialize(#[from] SerializeError),
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error(transparent)]
    Session(#[from] SessionError),
}

/// An exported PNG plus its reopened structure and reproducible session.
#[derive(Debug, Clone)]
pub struct Exported {
    /// Serialized bytes with the editor's CRC/length/Adler policies applied.
    pub bytes: Vec<u8>,
    /// Fresh parse of `bytes` (the file the user will reopen).
    pub reopened: ParseOutcome,
    /// Session capturing the op log; replaying it on the original reproduces
    /// the logical document (see module docs for the fixup caveat).
    pub session: SessionFile,
    /// True when `bytes` equals the session's logical document (no policy
    /// fixup changed anything).
    pub bytes_match_session: bool,
}

/// Serialize the document, reopen it, and capture a reproducible session.
///
/// The session's `modified` hash describes the logical document; the
/// validation summary describes the *exported* bytes (after fixups), which is
/// what a reopening user sees.
pub fn export(editor: &Editor, seed: Option<u64>, limits: &Limits) -> Result<Exported, ExportError> {
    let bytes = PngAdapter.serialize(editor)?;
    let reopened = parse_png(&bytes, limits);
    let mut report = ValidationReport::new();
    for issue in &reopened.issues {
        report.push(issue.clone());
    }
    let session = SessionFile::capture(editor, Some("png@1".into()), seed, &report)?;
    let logical = editor.materialize()?;
    let bytes_match_session = logical == bytes;
    Ok(Exported { bytes, reopened, session, bytes_match_session })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::chunks;
    use crate::png::decode::decode_png;
    use crate::png::fixture::{png_with_text, valid_png, zlib_stream};
    use crate::png::idat;
    use crate::png::pixels::{self, EncodeOptions};
    use rasterweave_core::ops::{Editor, MutationOp};
    use rasterweave_core::session::replay;
    use rasterweave_core::tree::{FieldValue, PathTarget};
    use rasterweave_core::validation::{Severity, ValidityMode};
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    /// Structural ops leave the tree stale by design (D015): re-parse and
    /// attach before any op that reads tree-derived spans.
    fn resync(ed: &mut Editor) {
        let fresh = ed.materialize().unwrap();
        let out = parse_png(&fresh, &Limits::default());
        ed.set_tree(out.tree);
    }

    fn field_text(tree: &rasterweave_core::tree::StructureTree, path: &str) -> Option<String> {
        let PathTarget::Field(nid, fi) = tree.resolve_path(path)? else { return None };
        match &tree.node(nid)?.fields.get(fi)?.value {
            FieldValue::Text(s) => Some(s.clone()),
            _ => None,
        }
    }

    fn field_u32(tree: &rasterweave_core::tree::StructureTree, path: &str) -> Option<u32> {
        let PathTarget::Field(nid, fi) = tree.resolve_path(path)? else { return None };
        match &tree.node(nid)?.fields.get(fi)?.value {
            FieldValue::U32(v) => Some(*v),
            _ => None,
        }
    }

    fn edit_first_pixel(ed: &mut Editor) {
        pixels::edit_pixels(ed, &EncodeOptions::default(), &Limits::default(), |img| {
            pixels::set_sample(img, 0, 0, 0, 200)?;
            Ok(false)
        })
        .unwrap();
    }

    /// The full F023 combined session on a generated fixture:
    /// structural insert/delete/reorder + IHDR/gAMA/tEXt field edits +
    /// IDAT raw payload replace + pixel edit. Pixel editing runs while the
    /// document is still decode-consistent; the length-changing metadata
    /// edit comes last (its stale length/CRC is an export-time fixup).
    fn combined_session() -> (Vec<u8>, Editor) {
        let original = png_with_text(); // sig IHDR tEXt[0] IDAT IEND (2x2 RGB8)
        let mut ed = editor_for(&original);
        ed.set_mode(ValidityMode::Preserve);

        // 1. Structural: insert gAMA after IHDR, a second tEXt before IDAT,
        //    and a private scratch chunk; then delete the scratch chunk and
        //    reorder the second tEXt to after IDAT (still before IEND).
        chunks::insert_chunk(&mut ed, 2, b"gAMA", &[0, 0, 0x6E, 0xA4]).unwrap();
        resync(&mut ed);
        chunks::insert_chunk(&mut ed, 4, b"tEXt", b"Second\0beta").unwrap();
        resync(&mut ed);
        chunks::insert_chunk(&mut ed, 5, b"prVt", b"scratch").unwrap();
        resync(&mut ed);
        chunks::delete_chunk(&mut ed, "png/prVt[0]").unwrap();
        resync(&mut ed);
        chunks::reorder_chunk(&mut ed, "png/tEXt[1]", 5).unwrap();
        resync(&mut ed);
        // Order now: sig IHDR gAMA tEXt[0] IDAT tEXt[1] IEND.
        let labels: Vec<String> = {
            let tree = ed.tree().unwrap();
            let root = tree.root();
            tree.node(root).unwrap().children.iter().map(|&c| tree.node(c).unwrap().label.clone()).collect()
        };
        assert_eq!(labels, ["signature", "IHDR", "gAMA", "tEXt", "IDAT", "tEXt", "IEND"]);

        // 2. IHDR field edit + matching IDAT raw payload replace: widen the
        //    image 2 -> 3 and replace the whole stream with a valid 3x2 one.
        ed.apply(&MutationOp::SetField {
            target: "png/IHDR[0]/width".into(),
            value: FieldValue::U32(3),
        })
        .unwrap();
        let filtered_3x2: Vec<u8> = vec![
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, // row 0, filter 0
            0, 10, 11, 12, 13, 14, 15, 16, 17, 18, // row 1, filter 0
        ];
        idat::replace_stream(&mut ed, &zlib_stream(&filtered_3x2, 6)).unwrap();
        resync(&mut ed);

        // 3. Pixel edit through the native editing path (decode -> edit ->
        //    re-encode -> one RawReplace; resyncs the tree itself).
        edit_first_pixel(&mut ed);

        // 4. Metadata field edits: gAMA (fixed width) and tEXt[0] text
        //    (length-changing; leaves stale length+CRC in the logical doc).
        ed.apply(&MutationOp::SetField {
            target: "png/gAMA[0]/gamma".into(),
            value: FieldValue::U32(45455),
        })
        .unwrap();
        ed.apply(&MutationOp::SetField {
            target: "png/tEXt[0]/text".into(),
            value: FieldValue::Text("edited metadata".into()),
        })
        .unwrap();
        (original, ed)
    }

    #[test]
    fn unmodified_export_is_byte_identical_and_session_matches() {
        let bytes = valid_png();
        let ed = editor_for(&bytes);
        let exported = export(&ed, None, &Limits::default()).unwrap();
        assert_eq!(exported.bytes, bytes);
        assert!(exported.bytes_match_session);
        assert!(exported.reopened.issues.iter().all(|i| i.severity != Severity::Error));
        let out = replay(&exported.session, Arc::from(bytes), false).unwrap();
        assert!(out.hash_match);
    }

    #[test]
    fn combined_mutation_export_reopens_and_session_replays() {
        let (original, ed) = combined_session();
        let exported = export(&ed, Some(42), &Limits::default()).unwrap();
        assert_ne!(exported.bytes, original);
        assert_eq!(exported.session.seed, Some(42));

        // Preserve-mode fixups make every chunk CRC/length consistent.
        let errors: Vec<_> = exported.reopened.issues.iter().filter(|i| i.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "{errors:?}");

        // Structural results survive: gAMA present, scratch chunk gone,
        // second tEXt reordered after IDAT, both metadata edits present.
        let tree = &exported.reopened.tree;
        assert_eq!(field_u32(tree, "png/gAMA[0]/gamma"), Some(45455));
        assert!(tree.resolve_path("png/prVt[0]").is_none());
        assert_eq!(field_u32(tree, "png/IHDR[0]/width"), Some(3));
        assert_eq!(field_text(tree, "png/tEXt[0]/text").as_deref(), Some("edited metadata"));
        assert_eq!(field_text(tree, "png/tEXt[1]/text").as_deref(), Some("beta"));
        let idat_before_text1 = {
            let root = tree.root();
            let kids = &tree.node(root).unwrap().children;
            let pos = |label: &str| kids.iter().position(|&c| tree.node(c).unwrap().label == label).unwrap();
            pos("IDAT") < kids.iter().rposition(|&c| tree.node(c).unwrap().label == "tEXt").unwrap()
        };
        assert!(idat_before_text1);

        // The pixel edit survived export and re-encoding at the new width.
        let img = decode_png(&exported.bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        assert_eq!((img.width, img.height), (3, 2));
        assert_eq!(&img.samples[..3], &[200, 2, 3]);

        // Exported bytes are the fixed-up view; re-exporting them is stable.
        assert!(!exported.bytes_match_session);
        let again = editor_for(&exported.bytes);
        assert_eq!(PngAdapter.serialize(&again).unwrap(), exported.bytes);

        // Session JSON save/load round-trip, then replay on the pristine
        // original with hash verification (F008/F009).
        let json = exported.session.to_json().unwrap();
        let loaded = rasterweave_core::session::SessionFile::from_json(&json).unwrap();
        assert_eq!(loaded, exported.session);
        let out = replay(&loaded, Arc::from(original.clone()), false).unwrap();
        assert!(out.hash_match);
        assert!(!out.forced && out.warnings.is_empty());
        // Replay reproduces the logical document exactly (pre-fixup bytes).
        let logical = ed.materialize().unwrap();
        assert_eq!(out.doc.materialize().unwrap(), logical);
        assert_eq!(out.modified_sha256, rasterweave_core::session::sha256_hex(&logical));
        assert_ne!(logical, exported.bytes); // fixups changed length+CRC bytes

        // Replaying onto a different original is refused without force;
        // forcing proceeds with an explicit warning (same-length tamper so
        // op ranges still fit, but the result hash differs).
        let mut tampered = original.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        let wrong: Arc<[u8]> = Arc::from(tampered);
        assert!(replay(&loaded, wrong.clone(), false).is_err());
        let forced = replay(&loaded, wrong, true).unwrap();
        assert!(forced.forced && !forced.warnings.is_empty());
        // The whole-file ReorderNode op overwrites the tampered byte, so the
        // result still matches; the original-hash warning is the guarantee.
        assert!(forced.hash_match);
    }

    /// Structural mode keeps controlled inconsistencies: no fixups, the
    /// exported bytes equal the logical document, and reopening *reports*
    /// the stale CRC/length instead of silently repairing them.
    #[test]
    fn structural_policy_preserves_and_reports_inconsistencies() {
        let (original, ed) = combined_session();
        let logical = ed.materialize().unwrap();
        let out = replay(
            &rasterweave_core::session::SessionFile::capture(
                &ed,
                Some("png@1".into()),
                None,
                &ValidationReport::new(),
            )
            .unwrap(),
            Arc::from(original),
            false,
        )
        .unwrap();
        let mut ed2 = Editor::from_document(out.doc);
        ed2.set_tree(parse_png(&logical, &Limits::default()).tree);
        ed2.set_mode(ValidityMode::Structural);
        let exported = export(&ed2, None, &Limits::default()).unwrap();
        assert!(exported.bytes_match_session);
        assert_eq!(exported.bytes, logical);
        let codes: Vec<&str> = exported.reopened.issues.iter().map(|i| i.code.as_str()).collect();
        assert!(codes.contains(&"png.crc"), "{codes:?}");
        // The stale tEXt length misaligns the chunk walk; the parser keeps
        // the remainder verbatim and reports it rather than guessing.
        assert!(codes.iter().any(|c| *c == "png.chunk_type" || *c == "png.truncated"), "{codes:?}");
    }

    #[test]
    fn length_changing_edit_is_fixed_up_on_export() {
        let original = png_with_text();
        let mut ed = editor_for(&original);
        ed.set_mode(ValidityMode::Preserve);
        ed.apply(&MutationOp::SetField {
            target: "png/tEXt[0]/text".into(),
            value: FieldValue::Text("a much longer metadata value".into()),
        })
        .unwrap();
        // The raw edit left the chunk length stale; export recalculates it.
        let exported = export(&ed, None, &Limits::default()).unwrap();
        assert!(!exported.bytes_match_session);
        assert!(exported.reopened.issues.iter().all(|i| i.severity != Severity::Error), "{:?}", exported.reopened.issues);
        let data_len = exported.bytes.windows(4).position(|w| w == b"tEXt").map(|at| {
            u32::from_be_bytes([exported.bytes[at - 4], exported.bytes[at - 3], exported.bytes[at - 2], exported.bytes[at - 1]])
        });
        assert_eq!(data_len, Some(4 + 28)); // "Key\0" + 28-byte value
        // The session still replays to the stale-length logical bytes.
        let out = replay(&exported.session, Arc::from(original.clone()), false).unwrap();
        assert!(out.hash_match);
        assert_eq!(out.doc.materialize().unwrap(), ed.materialize().unwrap());
        // Forced replay onto a tampered same-length original: ops here only
        // touch the tEXt text range, so the tamper survives and the result
        // hash differs — reported, never silent.
        let mut tampered = original;
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        let wrong: Arc<[u8]> = Arc::from(tampered);
        assert!(replay(&exported.session, wrong.clone(), false).is_err());
        let forced = replay(&exported.session, wrong, true).unwrap();
        assert!(forced.forced && !forced.warnings.is_empty());
        assert!(!forced.hash_match);
    }

    /// Differential oracle: the `png` crate decodes the combined-session
    /// export and sees the edited geometry and sample (feature
    /// `oracle-png`; D003 — oracle never gates editing).
    #[cfg(feature = "oracle-png")]
    #[test]
    fn oracle_decodes_exported_png() {
        let (_original, ed) = combined_session();
        let exported = export(&ed, None, &Limits::default()).unwrap();
        let decoder = ::png::Decoder::new(std::io::Cursor::new(&exported.bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().expect("output buffer size")];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        assert_eq!((info.width, info.height), (3, 2));
        assert_eq!(info.color_type, ::png::ColorType::Rgb);
        assert_eq!(info.bit_depth, ::png::BitDepth::Eight);
        assert_eq!(&buf[..3], &[200, 2, 3]);
        assert_eq!(buf.len(), 3 * 2 * 3);
    }
}
