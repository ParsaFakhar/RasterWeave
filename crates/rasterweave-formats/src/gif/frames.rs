//! GIF frame operations (F030; inventory G25/G27; GIF89a spec S10 §§20–26).
//!
//! A *frame unit* is an image block together with the graphic control
//! extension immediately preceding it (if any): the GCE scopes exactly that
//! image, and the descriptor's local color table + LZW stream live inside the
//! image node, so deleting/copying/moving the unit's byte range keeps every
//! dependency together. Operations are byte-range Raw ops on the generic
//! [`Editor`] — one undoable transaction each, never decode-gated (TASK 3.12)
//! — and the tree is re-parsed afterwards (D015). In `Preserve` mode the
//! resulting root-block order is checked with [`check_order`] *before*
//! anything is applied (the F028 ordering hook only sees structural ops;
//! frame ops lower to Raw, so they enforce the same rule here).
//!
//! Frame indices address `image` root children in document order — the same
//! order [`crate::gif::decode::decode_gif`] produces. Palette index references
//! are never remapped (D026): a moved/duplicated frame keeps referencing the
//! GCT/LCT it was authored with.

use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{Span, StructureTree};
use rasterweave_core::validation::{Severity, ValidityMode};

use crate::gif::edit::{check_order, resync_tree, root_labels, EditError};

/// Errors from GIF frame operations. All are values; a failed op changes
/// nothing (transactions roll back).
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error("no structure tree is loaded; frame operations need a parse")]
    NoTree,
    #[error("frame {index} does not exist ({count} frames)")]
    NoFrame { index: usize, count: usize },
    #[error("frame position {at} out of range ({count} frames)")]
    InvalidPosition { at: usize, count: usize },
    #[error("operation would violate GIF block ordering: {rule}")]
    Ordering { rule: String },
    #[error("frame span {start}+{len} lies outside the document; re-parse before frame ops")]
    StaleSpan { start: u64, len: u64 },
    #[error("arithmetic overflow while computing {what}")]
    Overflow { what: &'static str },
    #[error("unsupported frame operation: {0}")]
    Unsupported(String),
}

/// One frame unit: the image root child plus an immediately preceding GCE.
/// Child indices are positions among root children; `span` is in current
/// document coordinates (D015).
#[derive(Debug, Clone, Copy)]
struct Unit {
    start_child: usize,
    end_child: usize,
    span: Span,
}

/// Enumerate frame units in document order.
fn frame_units(tree: &StructureTree) -> Result<Vec<Unit>, FrameError> {
    let root = tree.root();
    let children = tree.node(root).ok_or(FrameError::NoTree)?.children.clone();
    let mut units = Vec::new();
    for (i, &c) in children.iter().enumerate() {
        let n = tree.node(c).ok_or(FrameError::NoTree)?;
        if n.label != "image" {
            continue;
        }
        let start_child = match i.checked_sub(1).and_then(|p| children.get(p)).and_then(|&p| tree.node(p)) {
            Some(prev) if prev.label == "graphic_control_extension" => i - 1,
            _ => i,
        };
        let start = tree.node(children[start_child]).ok_or(FrameError::NoTree)?.span.start;
        let end = n.span.checked_end().ok_or(FrameError::Overflow { what: "image span end" })?;
        units.push(Unit { start_child, end_child: i, span: Span::new(start, end - start) });
    }
    Ok(units)
}

/// Number of frames (image blocks) in the current tree.
pub fn frame_count(editor: &Editor) -> Result<usize, FrameError> {
    let tree = editor.tree().ok_or(FrameError::NoTree)?;
    Ok(frame_units(tree)?.len())
}

/// Labels of one unit's root children, in order.
fn unit_labels(tree: &StructureTree, u: &Unit) -> Result<Vec<String>, FrameError> {
    let root = tree.root();
    let children = &tree.node(root).ok_or(FrameError::NoTree)?.children;
    children
        .get(u.start_child..=u.end_child)
        .ok_or(FrameError::StaleSpan { start: u.span.start, len: u.span.len })?
        .iter()
        .map(|&c| tree.node(c).map(|n| n.label.clone()).ok_or(FrameError::NoTree))
        .collect()
}

/// Current bytes of a span (value error when the tree is stale).
fn span_bytes(bytes: &[u8], span: Span) -> Result<Vec<u8>, FrameError> {
    let stale = || FrameError::StaleSpan { start: span.start, len: span.len };
    let start = usize::try_from(span.start).map_err(|_| stale())?;
    let end = span.checked_end().ok_or(FrameError::Overflow { what: "frame span end" })?;
    let end = usize::try_from(end).map_err(|_| stale())?;
    bytes.get(start..end).map(<[u8]>::to_vec).ok_or_else(stale)
}

/// Check Preserve-mode ordering on the simulated post-op label sequence,
/// then apply the byte ops as one transaction and re-parse (D015).
fn apply_frame_ops(editor: &mut Editor, ops: &[MutationOp], labels_after: &[String]) -> Result<OpOutcome, FrameError> {
    if editor.policies().mode == ValidityMode::Preserve {
        if let Some(v) = check_order(labels_after).into_iter().find(|i| i.severity == Severity::Error) {
            return Err(FrameError::Ordering { rule: v.message });
        }
    }
    let mut outcomes = editor.apply_many(ops)?;
    let out = outcomes.pop().ok_or(FrameError::Unsupported("no frame ops applied".into()))?;
    resync_tree(editor)?;
    Ok(out)
}

/// Delete frame `index` together with its preceding GCE (if any). The LCT
/// and LZW stream live inside the image block and go with it. Deleting the
/// last frame leaves a valid static skeleton (header/LSD/GCT/trailer).
pub fn delete_frame(editor: &mut Editor, index: usize) -> Result<OpOutcome, FrameError> {
    let tree = editor.tree().ok_or(FrameError::NoTree)?;
    let units = frame_units(tree)?;
    let u = *units.get(index).ok_or(FrameError::NoFrame { index, count: units.len() })?;
    let mut labels = root_labels(tree);
    labels.drain(u.start_child..=u.end_child);
    let ops = [MutationOp::RawDelete { range: u.span }];
    apply_frame_ops(editor, &ops, &labels)
}

/// Insert a copy of frame `source` at frame position `at` (`0..=frame_count`;
/// `at == count` appends after the last frame). The copy carries its GCE,
/// descriptor, LCT and LZW stream verbatim. This is the "add frame" operation:
/// new content is authored by editing the copy's pixels/palette afterwards.
pub fn insert_frame(editor: &mut Editor, source: usize, at: usize) -> Result<OpOutcome, FrameError> {
    let bytes = editor.materialize()?;
    let tree = editor.tree().ok_or(FrameError::NoTree)?;
    let units = frame_units(tree)?;
    let count = units.len();
    let src = units.get(source).ok_or(FrameError::NoFrame { index: source, count })?;
    if at > count {
        return Err(FrameError::InvalidPosition { at, count });
    }
    let unit_bytes = span_bytes(&bytes, src.span)?;
    let (dest_child, dest_offset) = if at < count {
        (units[at].start_child, units[at].span.start)
    } else {
        let last = units[count - 1];
        let end = last.span.checked_end().ok_or(FrameError::Overflow { what: "frame span end" })?;
        (last.end_child + 1, end)
    };
    let mut labels = root_labels(tree);
    let ul = unit_labels(tree, src)?;
    labels.splice(dest_child..dest_child, ul);
    let ops = [MutationOp::RawInsert { at: dest_offset, bytes: unit_bytes }];
    apply_frame_ops(editor, &ops, &labels)
}

/// Duplicate frame `index` immediately after itself (GCE + image as one unit).
pub fn duplicate_frame(editor: &mut Editor, index: usize) -> Result<OpOutcome, FrameError> {
    let at = index.checked_add(1).ok_or(FrameError::Overflow { what: "duplicate position" })?;
    insert_frame(editor, index, at)
}

/// Move frame `from` to final frame position `to` (`0..frame_count`), keeping
/// its GCE attached. One transaction: delete the unit's bytes, re-insert them
/// at the destination boundary (offsets adjusted for the removal). `from ==
/// to` is an identity move (bytes unchanged, still logged and undoable).
pub fn move_frame(editor: &mut Editor, from: usize, to: usize) -> Result<OpOutcome, FrameError> {
    let bytes = editor.materialize()?;
    let tree = editor.tree().ok_or(FrameError::NoTree)?;
    let units = frame_units(tree)?;
    let count = units.len();
    let u = *units.get(from).ok_or(FrameError::NoFrame { index: from, count })?;
    if to >= count {
        return Err(FrameError::InvalidPosition { at: to, count });
    }
    let unit_bytes = span_bytes(&bytes, u.span)?;
    let width = u.end_child - u.start_child + 1;
    let u_end = u.span.checked_end().ok_or(FrameError::Overflow { what: "frame span end" })?;
    // Remaining units with post-removal child indices; spans stay in pre-edit
    // coordinates (the insert offset is adjusted below).
    let remaining: Vec<Unit> = units
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != from)
        .map(|(_, r)| {
            if r.start_child > u.end_child {
                Unit { start_child: r.start_child - width, end_child: r.end_child - width, span: r.span }
            } else {
                *r
            }
        })
        .collect();
    let (dest_child, dest_orig) = if to < remaining.len() {
        (remaining[to].start_child, remaining[to].span.start)
    } else if let Some(last) = remaining.last() {
        let end = last.span.checked_end().ok_or(FrameError::Overflow { what: "frame span end" })?;
        (last.end_child + 1, end)
    } else {
        (u.start_child, u.span.start) // single frame: identity move
    };
    let insert_at = if dest_orig >= u_end { dest_orig - u.span.len } else { dest_orig };
    let mut labels = root_labels(tree);
    let ul: Vec<String> = labels.drain(u.start_child..=u.end_child).collect();
    labels.splice(dest_child..dest_child, ul);
    let ops = [
        MutationOp::RawDelete { range: u.span },
        MutationOp::RawInsert { at: insert_at, bytes: unit_bytes },
    ];
    apply_frame_ops(editor, &ops, &labels)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::decode::decode_gif;
    use crate::gif::fixture::*;
    use crate::gif::parse::parse_gif;
    use crate::gif::pixels::{edit_pixels, encode_lzw, set_index};
    use rasterweave_core::limits::Limits;
    use rasterweave_core::tree::{FieldValue, PathTarget};
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_gif(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    fn field(ed: &Editor, path: &str) -> FieldValue {
        let tree = ed.tree().unwrap();
        let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(path) else {
            panic!("path {path} did not resolve to a field");
        };
        tree.node(nid).unwrap().fields[fi].value.clone()
    }

    fn delays(ed: &Editor) -> Vec<u16> {
        let n = frame_count(ed).unwrap();
        (0..n)
            .map(|i| match field(ed, &format!("gif/graphic_control_extension[{i}]/delay_time")) {
                FieldValue::U16(d) => d,
                other => panic!("delay[{i}] = {other:?}"),
            })
            .collect()
    }

    /// Three fully decodable 2x2 frames (delays 10/20/30, solid indices 1/2/3).
    fn three_frames() -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        out.extend_from_slice(&lsd(2, 2, 0x81, 0, 0));
        out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]]));
        for (d, idx) in [(10u16, 1u8), (20, 2), (30, 3)] {
            out.extend_from_slice(&gce(1, false, false, d, 0));
            out.extend_from_slice(&image_descriptor(0, 0, 2, 2, 0x00));
            let stream = encode_lzw(2, &[idx; 4], &Limits::default()).unwrap();
            out.extend_from_slice(&image_data(2, &stream));
        }
        out.push(0x3B);
        out
    }

    #[test]
    fn delete_frame_with_gce_keeps_dependencies() {
        let orig = gif89a_animated();
        let mut ed = editor_for(&orig);
        assert_eq!(frame_count(&ed).unwrap(), 2);
        delete_frame(&mut ed, 0).unwrap();
        // Frame 1 (GCE delay 20 + transparent 3 + LCT + interlace) is now frame 0.
        assert_eq!(frame_count(&ed).unwrap(), 1);
        assert_eq!(delays(&ed), vec![20]);
        assert_eq!(field(&ed, "gif/graphic_control_extension[0]/transparent_index"), FieldValue::U8(3));
        assert_eq!(field(&ed, "gif/image[0]/descriptor/lct_flag"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&ed, "gif/image[0]/descriptor/interlace"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&ed, "gif/image[0]/local_color_table/entry[0]/r"), FieldValue::U8(10));
        let bytes = ed.materialize().unwrap();
        let img = decode_gif(&bytes, &Limits::default());
        assert_eq!(img.frames.len(), 1);
        assert_eq!(img.frames[0].delay_cs, 20);
        // One undo restores the exact original; redo re-applies.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
        ed.redo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn delete_only_frame_leaves_valid_static_skeleton() {
        let mut ed = editor_for(&gif87a_minimal());
        delete_frame(&mut ed, 0).unwrap();
        let bytes = ed.materialize().unwrap();
        let out = parse_gif(&bytes, &Limits::default());
        assert!(out.tree.resolve_path("gif/image").is_none());
        assert!(out.tree.resolve_path("gif/trailer").is_some());
        let labels = root_labels(&out.tree);
        assert!(check_order(&labels).iter().all(|i| i.severity != Severity::Error), "{labels:?}");
        assert_eq!(decode_gif(&bytes, &Limits::default()).frames.len(), 0);
    }

    #[test]
    fn delete_out_of_range_is_value_error() {
        let orig = gif89a_animated();
        let mut ed = editor_for(&orig);
        let e = delete_frame(&mut ed, 2).unwrap_err();
        assert!(matches!(e, FrameError::NoFrame { index: 2, count: 2 }), "{e:?}");
        assert_eq!(ed.materialize().unwrap(), orig);
    }

    #[test]
    fn duplicate_frame_copies_gce_lct_stream() {
        let orig = gif89a_animated();
        let mut ed = editor_for(&orig);
        duplicate_frame(&mut ed, 1).unwrap();
        assert_eq!(frame_count(&ed).unwrap(), 3);
        assert_eq!(delays(&ed), vec![10, 20, 20]);
        assert_eq!(field(&ed, "gif/image[2]/descriptor/interlace"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&ed, "gif/image[2]/local_color_table/entry[1]/b"), FieldValue::U8(60));
        let bytes = ed.materialize().unwrap();
        let img = decode_gif(&bytes, &Limits::default());
        assert_eq!(img.frames.len(), 3);
        assert_eq!(img.frames[2].indices, img.frames[1].indices);
        assert_eq!(img.frames[2].palette, img.frames[1].palette);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
    }

    #[test]
    fn move_frame_swaps_units() {
        let orig = gif89a_animated();
        let mut ed = editor_for(&orig);
        move_frame(&mut ed, 0, 1).unwrap();
        assert_eq!(delays(&ed), vec![20, 10]);
        assert_eq!(field(&ed, "gif/image[0]/descriptor/lct_flag"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&ed, "gif/image[1]/descriptor/lct_flag"), FieldValue::Bits { raw: 0, width: 1 });
        let bytes = ed.materialize().unwrap();
        let img = decode_gif(&bytes, &Limits::default());
        assert_eq!(img.frames[0].delay_cs, 20);
        assert_eq!(img.frames[0].transparent, Some(3));
        assert_eq!(img.frames[1].delay_cs, 10);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
    }

    #[test]
    fn insert_frame_positions_and_duplicate_equivalence() {
        let mut ed = editor_for(&three_frames());
        insert_frame(&mut ed, 2, 0).unwrap();
        assert_eq!(delays(&ed), vec![30, 10, 20, 30]);
        insert_frame(&mut ed, 0, 4).unwrap(); // append
        assert_eq!(delays(&ed), vec![30, 10, 20, 30, 30]);
        let e = insert_frame(&mut ed, 0, 6).unwrap_err();
        assert!(matches!(e, FrameError::InvalidPosition { at: 6, count: 5 }), "{e:?}");
        // duplicate_frame(i) == insert_frame(i, i+1)
        let mut a = editor_for(&three_frames());
        let mut b = editor_for(&three_frames());
        duplicate_frame(&mut a, 0).unwrap();
        insert_frame(&mut b, 0, 1).unwrap();
        assert_eq!(a.materialize().unwrap(), b.materialize().unwrap());
    }

    #[test]
    fn move_frame_roundtrip_restores_bytes() {
        let orig = three_frames();
        let mut ed = editor_for(&orig);
        move_frame(&mut ed, 0, 2).unwrap();
        assert_eq!(delays(&ed), vec![20, 30, 10]);
        move_frame(&mut ed, 2, 0).unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
    }

    #[test]
    fn identity_move_changes_nothing() {
        let orig = three_frames();
        let mut ed = editor_for(&orig);
        move_frame(&mut ed, 1, 1).unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
        assert_eq!(delays(&ed), vec![10, 20, 30]);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
    }

    #[test]
    fn preserve_mode_refuses_order_broken_document() {
        let orig = gif_no_trailer();
        let mut ed = editor_for(&orig);
        ed.policies_mut().mode = ValidityMode::Preserve;
        let e = delete_frame(&mut ed, 0).unwrap_err();
        assert!(matches!(e, FrameError::Ordering { .. }), "{e:?}");
        assert_eq!(ed.materialize().unwrap(), orig);
        // Structural mode allows the controlled inconsistency (D021).
        ed.policies_mut().mode = ValidityMode::Structural;
        delete_frame(&mut ed, 0).unwrap();
        assert_eq!(frame_count(&ed).unwrap(), 0);
    }

    #[test]
    fn gce_scoping_plain_text_untouched() {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&lsd(8, 8, 0x80, 0, 0));
        bytes.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
        bytes.extend_from_slice(&gce(1, false, false, 10, 0)); // scopes the plain text
        bytes.extend_from_slice(&plain_text((0, 0, 8, 8), (1, 1), 1, 0, b"hello"));
        bytes.extend_from_slice(&gce(1, false, false, 20, 0)); // scopes the image
        bytes.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
        bytes.extend_from_slice(&image_data(2, &[0x44, 0x01]));
        bytes.push(0x3B);
        let mut ed = editor_for(&bytes);
        delete_frame(&mut ed, 0).unwrap();
        assert_eq!(frame_count(&ed).unwrap(), 0);
        assert!(ed.tree().unwrap().resolve_path("gif/plain_text_extension").is_some());
        assert_eq!(field(&ed, "gif/graphic_control_extension[0]/delay_time"), FieldValue::U16(10));
        let labels = root_labels(ed.tree().unwrap());
        assert!(check_order(&labels).iter().all(|i| i.severity != Severity::Error), "{labels:?}");
    }

    #[test]
    fn pixel_edits_and_frame_moves_compose() {
        let mut ed = editor_for(&three_frames());
        // Pixel edit first, then move the edited frame to the front.
        edit_pixels(&mut ed, &Limits::default(), 2, |f| {
            set_index(f, 0, 0, 1)?;
            Ok(false)
        })
        .unwrap();
        move_frame(&mut ed, 2, 0).unwrap();
        let bytes = ed.materialize().unwrap();
        let img = decode_gif(&bytes, &Limits::default());
        assert_eq!(img.frames[0].delay_cs, 30);
        assert_eq!(img.frames[0].indices[0], 1);
        // Move first, then pixel-edit the moved frame through its new index.
        let mut ed2 = editor_for(&three_frames());
        move_frame(&mut ed2, 2, 0).unwrap();
        edit_pixels(&mut ed2, &Limits::default(), 0, |f| {
            set_index(f, 1, 1, 0)?;
            Ok(false)
        })
        .unwrap();
        let img2 = decode_gif(&ed2.materialize().unwrap(), &Limits::default());
        assert_eq!(img2.frames[0].indices, vec![3, 3, 3, 0]);
        assert_eq!(img2.frames[1].indices, vec![1; 4]);
    }

    #[test]
    fn malformed_gce_travels_with_image() {
        let orig = gif_bad_gce_size();
        let mut ed = editor_for(&orig);
        assert_eq!(frame_count(&ed).unwrap(), 1);
        // Unit = malformed GCE node + image node, verbatim.
        let tree = ed.tree().unwrap();
        let PathTarget::Node(g) = tree.resolve_path("gif/graphic_control_extension").unwrap() else { panic!() };
        let PathTarget::Node(im) = tree.resolve_path("gif/image").unwrap() else { panic!() };
        let gspan = tree.node(g).unwrap().span;
        let ispan = tree.node(im).unwrap().span;
        let unit_len = ispan.checked_end().unwrap() - gspan.start;
        duplicate_frame(&mut ed, 0).unwrap();
        let bytes = ed.materialize().unwrap();
        assert_eq!(bytes.len() as u64, orig.len() as u64 + unit_len);
        assert_eq!(frame_count(&ed).unwrap(), 2);
        // The duplicated irregular GCE is preserved verbatim, not repaired.
        let at = usize::try_from(ispan.checked_end().unwrap()).unwrap();
        let ul = usize::try_from(unit_len).unwrap();
        assert_eq!(&bytes[at..at + ul], &orig[usize::try_from(gspan.start).unwrap()..at]);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), orig);
    }

    #[test]
    fn no_tree_is_value_error() {
        let mut ed = Editor::new(Arc::from(gif87a_minimal()));
        assert!(matches!(delete_frame(&mut ed, 0), Err(FrameError::NoTree)));
        assert!(matches!(frame_count(&ed), Err(FrameError::NoTree)));
    }

    // --- Differential oracle (feature oracle-gif) ---------------------------

    #[cfg(feature = "oracle-gif")]
    #[test]
    fn oracle_gif_crate_frame_order_after_ops() {
        let mut ed = editor_for(&three_frames());
        move_frame(&mut ed, 2, 0).unwrap(); // [30, 10, 20]
        duplicate_frame(&mut ed, 1).unwrap(); // [30, 10, 10, 20]
        let bytes = ed.materialize().unwrap();
        let ours = decode_gif(&bytes, &Limits::default());
        assert_eq!(ours.frames.len(), 4);
        let mut decoder = gif::DecodeOptions::new().read_info(&bytes[..]).expect("gif crate accepts the reordered file");
        let mut theirs = Vec::new();
        while let Some(frame) = decoder.read_next_frame().expect("gif crate frame") {
            theirs.push((frame.delay, frame.buffer.to_vec()));
        }
        assert_eq!(theirs.len(), 4);
        for (i, (delay, buf)) in theirs.iter().enumerate() {
            assert_eq!(*delay, ours.frames[i].delay_cs, "frame {i} delay");
            assert_eq!(buf, &ours.frames[i].indices, "frame {i} indices");
        }
        assert_eq!(theirs.iter().map(|(d, _)| *d).collect::<Vec<_>>(), vec![30, 10, 10, 20]);
    }
}
