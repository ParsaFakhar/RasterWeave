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
    use crate::png::fixture::{png_with_text, valid_png};
    use crate::png::pixels::{self, EncodeOptions};
    use crate::png::parse::parse_png;
    use rasterweave_core::ops::{Editor, MutationOp};
    use rasterweave_core::session::replay;
    use rasterweave_core::tree::{FieldValue, PathTarget};
    use rasterweave_core::validation::Severity;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    fn field_text(tree: &rasterweave_core::tree::StructureTree, path: &str) -> Option<String> {
        let PathTarget::Field(nid, fi) = tree.resolve_path(path)? else { return None };
        match &tree.node(nid)?.fields.get(fi)?.value {
            FieldValue::Text(s) => Some(s.clone()),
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
        let original = png_with_text();
        let mut ed = editor_for(&original);
        // 1. Structural: insert a well-formed tEXt chunk before IDAT.
        chunks::insert_chunk(&mut ed, 3, b"tEXt", b"Exported\0hello").unwrap();
        // 2. Metadata: edit the original tEXt text (changes its length).
        ed.apply(&MutationOp::SetField {
            target: "png/tEXt[0]/text".into(),
            value: FieldValue::Text("edited metadata".into()),
        })
        .unwrap();
        // 3. Payload/pixels: re-encode IDAT with one changed sample.
        edit_first_pixel(&mut ed);

        let exported = export(&ed, Some(42), &Limits::default()).unwrap();
        assert_ne!(exported.bytes, original);
        // Policy fixups make every chunk CRC/length consistent.
        let errors: Vec<_> = exported.reopened.issues.iter().filter(|i| i.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "{errors:?}");
        // Both the inserted and the edited metadata are present after reopen.
        assert_eq!(field_text(&exported.reopened.tree, "png/tEXt[1]/text").as_deref(), Some("hello"));
        assert_eq!(field_text(&exported.reopened.tree, "png/tEXt[0]/text").as_deref(), Some("edited metadata"));
        // The pixel edit survived export and re-encoding.
        let img = decode_png(&exported.bytes, &Limits::default());
        assert!(img.ok && !img.partial, "{:?}", img.issues);
        assert_eq!(&img.samples[..3], &[200, 2, 3]);
        // Exported bytes are the fixed-up view; re-exporting them is stable.
        assert!(!exported.bytes_match_session);
        let again = editor_for(&exported.bytes);
        assert_eq!(PngAdapter.serialize(&again).unwrap(), exported.bytes);
        // The session reproduces the logical document exactly.
        let out = replay(&exported.session, Arc::from(original), false).unwrap();
        assert!(out.hash_match);
        assert_eq!(out.doc.materialize().unwrap(), ed.materialize().unwrap());
    }

    #[test]
    fn length_changing_edit_is_fixed_up_on_export() {
        let original = png_with_text();
        let mut ed = editor_for(&original);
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
        let out = replay(&exported.session, Arc::from(original), false).unwrap();
        assert!(out.hash_match);
        assert_eq!(out.doc.materialize().unwrap(), ed.materialize().unwrap());
    }

    /// Differential oracle: the `png` crate decodes the exported file and
    /// sees the edited sample (feature `oracle-png`; D003 — oracle never
    /// gates editing).
    #[cfg(feature = "oracle-png")]
    #[test]
    fn oracle_decodes_exported_png() {
        let original = valid_png();
        let mut ed = editor_for(&original);
        edit_first_pixel(&mut ed);
        let exported = export(&ed, None, &Limits::default()).unwrap();
        let decoder = ::png::Decoder::new(std::io::Cursor::new(&exported.bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().expect("output buffer size")];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        assert_eq!(&buf[..3], &[200, 2, 3]);
    }
}
