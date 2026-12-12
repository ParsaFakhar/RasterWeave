//! PNG chunk operations (F015; inventory P02/P03/P18/P49; TASK 3.4/3.5).
//!
//! Insert/delete/duplicate/reorder at the chunk level, lowered to the
//! generic [`MutationOp`] engine so history/replay stay authoritative.
//! In `Preserve` mode the *resulting* chunk-type sequence is validated
//! against PNG ordering rules before anything is mutated; violations are
//! rejected atomically. `Structural`/`Raw`/`Combined` modes allow controlled
//! inconsistencies (issues surface on re-parse instead).
//!
//! New chunks are built with correct length + CRC32 (generation, not
//! repair). Payload-edit fixup policies (recalc/preserve/explicit) are F016.
//! After structural ops the tree is stale by design; re-parse to refresh
//! fields and issues.

use rasterweave_core::checksum::Crc32;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{PathTarget, StructureTree};
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

/// Build one well-formed chunk: length BE + type + data + CRC32(type+data).
pub fn build_chunk(ty: &[u8; 4], data: &[u8]) -> Result<Vec<u8>, MutationError> {
    if !ty.iter().all(u8::is_ascii_alphabetic) {
        return Err(MutationError::UnsupportedValue {
            target: "chunk type".into(),
            what: "chunk type must be four ASCII letters",
        });
    }
    let len = u32::try_from(data.len()).map_err(|_| MutationError::InvalidLength {
        what: "chunk data",
        requested: data.len() as u64,
        available: u64::from(u32::MAX),
    })?;
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let mut crc = Crc32::new();
    crc.update(ty);
    crc.update(data);
    out.extend_from_slice(&crc.finish().to_be_bytes());
    Ok(out)
}

/// True for labels that look like chunk types (four ASCII letters).
pub(crate) fn is_chunk_type(label: &str) -> bool {
    label.len() == 4 && label.bytes().all(|c| c.is_ascii_alphabetic())
}

/// Type-level ordering rules for a chunk sequence (W3C PNG §5.3). Content
/// rules (PLTE required for color type 3, tRNS form/length…) are checked at
/// parse time by [`crate::png::fields`]. All violations are `Error` issues.
pub fn check_order(types: &[String]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut e = |code: &str, msg: String| issues.push(Issue::new(Severity::Error, code, msg));
    let count = |t: &str| types.iter().filter(|x| x.as_str() == t).count();
    let first_pos = |t: &str| types.iter().position(|x| x == t);

    if types.is_empty() {
        e("png.order", "no chunks (IHDR…IDAT…IEND required)".into());
        return issues;
    }
    if types[0] != "IHDR" {
        e("png.order", format!("first chunk is {}, expected IHDR", types[0]));
    }
    if count("IHDR") > 1 {
        e("png.order", "exactly one IHDR required".into());
    }
    match count("IEND") {
        0 => e("png.order", "missing IEND".into()),
        1 => {
            if types.last().map(String::as_str) != Some("IEND") {
                e("png.order", "IEND must be the last chunk".into());
            }
        }
        _ => e("png.order", "duplicate IEND".into()),
    }
    let idat_positions: Vec<usize> = types.iter().enumerate().filter(|(_, t)| t.as_str() == "IDAT").map(|(i, _)| i).collect();
    if idat_positions.is_empty() {
        e("png.missing_idat", "at least one IDAT required".into());
    } else if idat_positions.windows(2).any(|w| w[1] != w[0] + 1) {
        e("png.idat_noncontiguous", "IDAT chunks must be contiguous".into());
    }
    let first_idat = first_pos("IDAT");
    if count("PLTE") > 1 {
        e("png.order", "duplicate PLTE".into());
    }
    if let (Some(p), Some(i)) = (first_pos("PLTE"), first_idat) {
        if p > i {
            e("png.order", "PLTE must precede IDAT".into());
        }
    }
    if count("tRNS") > 1 {
        e("png.order", "duplicate tRNS".into());
    }
    if let (Some(t), Some(i)) = (first_pos("tRNS"), first_idat) {
        if t > i {
            e("png.order", "tRNS must precede IDAT".into());
        }
    }
    issues
}

/// Root-child labels in tree order (signature/chunks/trailing all included).
fn root_labels(tree: &StructureTree) -> Vec<String> {
    let root = tree.root();
    tree.node(root)
        .map(|r| r.children.iter().filter_map(|&c| tree.node(c).map(|n| n.label.clone())).collect())
        .unwrap_or_default()
}

/// Position of a top-level chunk node among root children, if it is one.
fn chunk_child_index(tree: &StructureTree, target: &str) -> Option<usize> {
    let PathTarget::Node(id) = tree.resolve_path(target)? else { return None };
    let node = tree.node(id)?;
    if node.parent != Some(tree.root()) || !is_chunk_type(&node.label) {
        return None;
    }
    tree.node(tree.root())?.children.iter().position(|&c| c == id)
}

/// Validate a structural op against PNG ordering rules in `Preserve` mode.
/// `Ok(())` means "allowed" (the generic engine still checks its own
/// invariants). Non-structural ops and non-chunk targets pass through.
pub fn validate_op(editor: &Editor, op: &MutationOp) -> Result<(), MutationError> {
    if editor.policies().mode != ValidityMode::Preserve {
        return Ok(());
    }
    let Some(tree) = editor.tree() else { return Ok(()) };
    let root_label = tree.node(tree.root()).map(|n| n.label.clone()).unwrap_or_default();
    let mut labels = root_labels(tree);
    let target_desc: String = match op {
        MutationOp::InsertNode { parent, index, label, .. } if *parent == root_label => {
            if *index > labels.len() || !is_chunk_type(label) {
                return Ok(()); // let the generic engine report index errors
            }
            labels.insert(*index, label.clone());
            format!("{parent}/{label}")
        }
        MutationOp::DeleteNode { target } => {
            let Some(i) = chunk_child_index(tree, target) else { return Ok(()) };
            labels.remove(i);
            target.clone()
        }
        MutationOp::DuplicateNode { target } => {
            let Some(i) = chunk_child_index(tree, target) else { return Ok(()) };
            let dup = labels[i].clone();
            labels.insert(i + 1, dup);
            target.clone()
        }
        MutationOp::ReorderNode { target, to } => {
            let Some(i) = chunk_child_index(tree, target) else { return Ok(()) };
            if *to >= labels.len() {
                return Ok(()); // generic engine reports the index error
            }
            let moved = labels.remove(i);
            labels.insert(*to, moved);
            target.clone()
        }
        _ => return Ok(()),
    };
    let types: Vec<String> = labels.into_iter().filter(|l| is_chunk_type(l)).collect();
    if let Some(violation) = check_order(&types).into_iter().find(|i| i.severity == Severity::Error) {
        return Err(MutationError::OrderingViolation { target: target_desc, rule: violation.message });
    }
    Ok(())
}

/// Insert a new well-formed chunk at root-child `index` (0 = before the
/// signature node; chunk *k* sits at child index *k+1* in an intact file).
pub fn insert_chunk(editor: &mut Editor, index: usize, ty: &[u8; 4], data: &[u8]) -> Result<OpOutcome, MutationError> {
    let bytes = build_chunk(ty, data)?;
    let label = String::from_utf8_lossy(ty).into_owned();
    let parent = editor.tree().and_then(|t| t.node(t.root()).map(|n| n.label.clone())).unwrap_or_else(|| "png".into());
    let op = MutationOp::InsertNode { parent, index, label, bytes };
    validate_op(editor, &op)?;
    editor.apply(&op)
}

/// Delete a chunk's bytes (node collapses; re-parse to refresh).
pub fn delete_chunk(editor: &mut Editor, target: &str) -> Result<OpOutcome, MutationError> {
    let op = MutationOp::DeleteNode { target: target.into() };
    validate_op(editor, &op)?;
    editor.apply(&op)
}

/// Duplicate a chunk immediately after itself.
pub fn duplicate_chunk(editor: &mut Editor, target: &str) -> Result<OpOutcome, MutationError> {
    let op = MutationOp::DuplicateNode { target: target.into() };
    validate_op(editor, &op)?;
    editor.apply(&op)
}

/// Move a chunk to root-child index `to`.
pub fn reorder_chunk(editor: &mut Editor, target: &str, to: usize) -> Result<OpOutcome, MutationError> {
    let op = MutationOp::ReorderNode { target: target.into(), to };
    validate_op(editor, &op)?;
    editor.apply(&op)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::fixture::{chunk, ihdr_data, minimal_png, png_with_text, SIGNATURE};
    use crate::png::parse::{parse_png, PngAdapter};
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::limits::Limits;
    use rasterweave_core::tree::Span;
    use std::sync::Arc;

    fn editor(bytes: &[u8], mode: ValidityMode) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        let mut ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree);
        ed.set_mode(mode);
        ed
    }

    fn reparse(ed: &Editor) -> rasterweave_core::adapter::ParseOutcome {
        parse_png(&ed.materialize().unwrap(), &Limits::default())
    }

    #[test]
    fn build_chunk_is_well_formed() {
        let c = build_chunk(b"tEXt", b"K\0V").unwrap();
        let mut bytes = minimal_png();
        let at = bytes.len() - 12; // before IEND
        bytes.splice(at..at, c);
        let out = parse_png(&bytes, &Limits::default());
        assert!(!out.issues.iter().any(|i| i.code == "png.crc"));
        assert!(out.tree.resolve_path("png/tEXt[0]").is_some());
        assert!(build_chunk(b"t1Xt", b"").is_err(), "non-alphabetic type rejected");
    }

    #[test]
    fn insert_chunk_preserve_validates_order() {
        let bytes = minimal_png();
        // Valid: tEXt before IEND (child index 3).
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        insert_chunk(&mut ed, 3, b"tEXt", b"K\0V").unwrap();
        let out = reparse(&ed);
        assert!(out.tree.resolve_path("png/tEXt[0]").is_some());
        assert!(!out.issues.iter().any(|i| i.severity == Severity::Error), "{:?}", out.issues);
        // Invalid: second IHDR.
        let mut ed2 = editor(&bytes, ValidityMode::Preserve);
        let err = insert_chunk(&mut ed2, 1, b"IHDR", &ihdr_data(1, 1, 8, 2, 0, 0, 0)).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
        assert_eq!(ed2.materialize().unwrap(), bytes, "rejected op changes nothing");
        // Invalid: PLTE after IDAT.
        let mut ed3 = editor(&bytes, ValidityMode::Preserve);
        assert!(matches!(insert_chunk(&mut ed3, 3, b"PLTE", &[1, 2, 3]), Err(MutationError::OrderingViolation { .. })));
        // Raw mode allows the controlled inconsistency.
        let mut ed4 = editor(&bytes, ValidityMode::Raw);
        insert_chunk(&mut ed4, 3, b"PLTE", &[1, 2, 3]).unwrap();
        let out4 = reparse(&ed4);
        assert!(out4.issues.iter().any(|i| i.code == "png.order" && i.message.contains("PLTE")));
    }

    #[test]
    fn delete_chunk_rules() {
        let bytes = png_with_text();
        // Preserve: deleting IHDR breaks the format.
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        assert!(matches!(delete_chunk(&mut ed, "png/IHDR[0]"), Err(MutationError::OrderingViolation { .. })));
        // Deleting an ancillary chunk is fine.
        delete_chunk(&mut ed, "png/tEXt[0]").unwrap();
        let out = reparse(&ed);
        assert!(out.tree.resolve_path("png/tEXt[0]").is_none());
        assert!(!out.issues.iter().any(|i| i.severity == Severity::Error));
        // Raw: deleting IHDR allowed, surfaces as parse issues.
        let mut ed2 = editor(&bytes, ValidityMode::Raw);
        delete_chunk(&mut ed2, "png/IHDR[0]").unwrap();
        let out2 = reparse(&ed2);
        assert!(out2.issues.iter().any(|i| i.code == "png.order"));
        // Deleting the only IDAT rejected in Preserve.
        let mut ed3 = editor(&bytes, ValidityMode::Preserve);
        assert!(matches!(delete_chunk(&mut ed3, "png/IDAT[0]"), Err(MutationError::OrderingViolation { .. })));
    }

    #[test]
    fn duplicate_chunk_rules() {
        let bytes = minimal_png();
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        duplicate_chunk(&mut ed, "png/IDAT[0]").unwrap();
        let out = reparse(&ed);
        assert_eq!(crate::png::fields::idat_nodes(&out.tree).len(), 2);
        assert!(!out.issues.iter().any(|i| i.severity == Severity::Error));
        // Duplicating IHDR/IEND rejected in Preserve.
        let mut ed2 = editor(&bytes, ValidityMode::Preserve);
        assert!(matches!(duplicate_chunk(&mut ed2, "png/IHDR[0]"), Err(MutationError::OrderingViolation { .. })));
        let mut ed3 = editor(&bytes, ValidityMode::Preserve);
        assert!(matches!(duplicate_chunk(&mut ed3, "png/IEND[0]"), Err(MutationError::OrderingViolation { .. })));
        // Raw allows duplicate IHDR (controlled inconsistency).
        let mut ed4 = editor(&bytes, ValidityMode::Raw);
        duplicate_chunk(&mut ed4, "png/IHDR[0]").unwrap();
        assert!(reparse(&ed4).issues.iter().any(|i| i.message.contains("duplicate IHDR")));
    }

    #[test]
    fn reorder_chunk_rules() {
        let bytes = png_with_text(); // [sig, IHDR, tEXt, IDAT, IEND]
        // Preserve: move tEXt after IDAT — still valid.
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        reorder_chunk(&mut ed, "png/tEXt[0]", 3).unwrap();
        let out = reparse(&ed);
        assert!(!out.issues.iter().any(|i| i.severity == Severity::Error), "{:?}", out.issues);
        let edited = ed.materialize().unwrap();
        // Round-trip of the reordered file.
        let ed2 = editor(&edited, ValidityMode::Raw);
        assert_eq!(PngAdapter.serialize(&ed2).unwrap(), edited);
        // Preserve: moving IEND away from the end rejected.
        let mut ed3 = editor(&bytes, ValidityMode::Preserve);
        assert!(matches!(reorder_chunk(&mut ed3, "png/IEND[0]", 1), Err(MutationError::OrderingViolation { .. })));
        // Preserve: splitting IDATs with tEXt rejected.
        let mut two = SIGNATURE.to_vec();
        two.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        two.extend_from_slice(&chunk(b"IDAT", &[1]));
        two.extend_from_slice(&chunk(b"IDAT", &[2]));
        two.extend_from_slice(&chunk(b"tEXt", b"k\0v"));
        two.extend_from_slice(&chunk(b"IEND", &[]));
        let mut ed4 = editor(&two, ValidityMode::Preserve);
        assert!(matches!(reorder_chunk(&mut ed4, "png/tEXt[0]", 3), Err(MutationError::OrderingViolation { .. })));
        // Raw allows it; re-parse flags non-contiguity.
        let mut ed5 = editor(&two, ValidityMode::Raw);
        reorder_chunk(&mut ed5, "png/tEXt[0]", 3).unwrap();
        assert!(reparse(&ed5).issues.iter().any(|i| i.code == "png.idat_noncontiguous"));
    }

    #[test]
    fn adapter_apply_hook_enforces_order() {
        let bytes = minimal_png();
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        let op = MutationOp::DeleteNode { target: "png/IHDR[0]".into() };
        assert!(matches!(PngAdapter.apply(&mut ed, &op), Err(MutationError::OrderingViolation { .. })));
        // Non-structural ops pass through untouched.
        let raw = MutationOp::RawReplace { range: Span::new(0, 1), bytes: vec![0x89] };
        assert!(matches!(PngAdapter.apply(&mut ed, &raw), Ok(None)));
        // Raw mode: structural op passes through to the generic engine.
        let mut ed2 = editor(&bytes, ValidityMode::Raw);
        assert!(matches!(PngAdapter.apply(&mut ed2, &op), Ok(None)));
    }

    #[test]
    fn check_order_direct() {
        let seq = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(check_order(&seq(&["IHDR", "IDAT", "IEND"])).is_empty());
        assert!(check_order(&seq(&["IHDR", "PLTE", "tRNS", "IDAT", "IDAT", "IEND"])).is_empty());
        assert!(!check_order(&seq(&[])).is_empty());
        assert!(check_order(&seq(&["IDAT", "IHDR", "IEND"])).iter().any(|i| i.message.contains("first chunk")));
        assert!(check_order(&seq(&["IHDR", "IDAT"])).iter().any(|i| i.message.contains("missing IEND")));
        assert!(check_order(&seq(&["IHDR", "IEND", "IDAT"])).iter().any(|i| i.message.contains("last chunk")));
        assert!(check_order(&seq(&["IHDR", "IEND"])).iter().any(|i| i.code == "png.missing_idat"));
        assert!(check_order(&seq(&["IHDR", "IDAT", "tEXt", "IDAT", "IEND"])).iter().any(|i| i.code == "png.idat_noncontiguous"));
        assert!(check_order(&seq(&["IHDR", "IDAT", "PLTE", "IEND"])).iter().any(|i| i.message.contains("PLTE must precede")));
        assert!(check_order(&seq(&["IHDR", "IDAT", "tRNS", "IEND"])).iter().any(|i| i.message.contains("tRNS must precede")));
        assert!(check_order(&seq(&["IHDR", "PLTE", "PLTE", "IDAT", "IEND"])).iter().any(|i| i.message.contains("duplicate PLTE")));
        assert!(check_order(&seq(&["IHDR", "IHDR", "IDAT", "IEND"])).iter().any(|i| i.message.contains("one IHDR")));
        assert!(check_order(&seq(&["IHDR", "IDAT", "IEND", "IEND"])).iter().any(|i| i.message.contains("duplicate IEND")));
    }
}
