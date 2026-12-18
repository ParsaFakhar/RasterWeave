//! GIF field/palette/animation editing (F028; inventory G03/G06/G08/G09/
//! G11–G17/G19; GIF89a spec S10).
//!
//! Three layers, all on top of the generic [`Editor`] engine:
//!
//! 1. **Typed field edits** — every F027 schema field (LSD geometry/packed
//!    bits, descriptor geometry/interlace/LCT bits, GCE disposal/delay/
//!    transparency, NETSCAPE2.0 loop count, entry RGB, sub-block data) is
//!    reachable through the generic `SetField` op; the tests below prove
//!    edit + re-parse for each family.
//! 2. **Color-table resize ops** — GIF tables always hold `2^(size+1)`
//!    entries (2..=256). [`insert_color_entry`]/[`delete_color_entry`]/
//!    [`resize_color_table`] re-quantize the table to the next power of two
//!    with zero padding and update the LSD `gct_size` / descriptor
//!    `lct_size` bits *inside the same transaction* (D024 analog), then
//!    re-parse (D015). Index-reference consequences are controlled and
//!    documented: pixel indices (F029/F030), `background_color_index`, GCE
//!    `transparent_index` and plain-text fg/bg indices are **not** remapped;
//!    inserting/deleting shifts the meaning of every later index.
//! 3. **Block ordering** — [`check_order`]/[`validate_op`] enforce GIF block
//!    ordering on adapter-dispatched structural ops in `Preserve` mode
//!    (mirrors `png::chunks`): header/LSD/GCT first, trailer last (trailing
//!    data may follow), every GCE immediately before the image or plain-text
//!    extension it controls. `Structural`/`Raw` modes allow controlled
//!    inconsistencies.
//!
//! Sub-block `data` edits in `Preserve` mode rebuild the length prefix (and
//! split >255-byte data into a proper chain) because GIF has no export-time
//! length policy; other modes leave the prefix untouched (D021).

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, NodeKind, PathTarget, Span, StructureTree};
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

use crate::gif::parse::parse_gif;

/// Errors from format-aware GIF editing. All are values; a failed op
/// changes nothing (transactions roll back).
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error("no structure tree is loaded; color-table editing needs a parse")]
    NoTree,
    #[error("unsupported color-table edit: {0}")]
    Unsupported(String),
    #[error("entry index {index} out of range for a table of {entries} entries")]
    IndexOutOfRange { index: usize, entries: u64 },
}

/// Smallest power of two ≥ `count`, clamped to the GIF table range 2..=256.
/// Callers guarantee `1 <= count <= 256`.
fn quantize(count: u64) -> u64 {
    let mut n = 2u64;
    while n < count {
        n <<= 1;
    }
    n
}

/// Located, validated color table plus the packed byte that carries its
/// size bits and the typed path of those bits.
struct TableLoc {
    span: Span,
    size_field: String,
    entries: u64,
    cur_bits: u8,
}

fn locate_table(editor: &Editor, bytes: &[u8], table: &str) -> Result<TableLoc, EditError> {
    let tree = editor.tree().ok_or(EditError::NoTree)?;
    let Some(PathTarget::Node(nid)) = tree.resolve_path(table) else {
        return Err(EditError::Unsupported(format!("{table} did not resolve to a color-table node")));
    };
    let node = tree.node(nid).ok_or(EditError::NoTree)?;
    if !matches!(node.label.as_str(), "global_color_table" | "local_color_table") {
        return Err(EditError::Unsupported(format!("{table} is not a color table")));
    }
    if node.kind != NodeKind::Container || node.flags.malformed {
        return Err(EditError::Unsupported(format!("{table} is malformed; raw editing only")));
    }
    if node.span.len % 3 != 0 {
        return Err(EditError::Unsupported(format!("{table} span is not a whole number of RGB entries")));
    }
    let entries = node.span.len / 3;
    if !(2..=256).contains(&entries) || !entries.is_power_of_two() {
        return Err(EditError::Unsupported(format!(
            "{table} holds {entries} entries; GIF tables are powers of two in 2..=256"
        )));
    }
    // The size bits live in the LSD packed byte (GCT) or the image
    // descriptor packed byte (LCT). Both precede the table, so their spans
    // stay valid across the table replacement in one transaction.
    let (packed_at, size_field) = if node.label == "global_color_table" {
        let root = tree.root();
        let lsd = tree
            .node(root)
            .and_then(|r| r.children.iter().copied().find(|&c| tree.node(c).map(|n| n.label == "logical_screen_descriptor").unwrap_or(false)))
            .ok_or_else(|| EditError::Unsupported("no logical screen descriptor; cannot update gct_size".into()))?;
        let lsd_node = tree.node(lsd).ok_or(EditError::NoTree)?;
        let path = tree.node_path(lsd).ok_or(EditError::NoTree)?;
        (lsd_node.span.start + 4, format!("{path}/gct_size"))
    } else {
        let parent = node
            .parent
            .ok_or_else(|| EditError::Unsupported("local color table has no image parent".into()))?;
        let pnode = tree.node(parent).ok_or(EditError::NoTree)?;
        let desc = pnode
            .children
            .iter()
            .copied()
            .find(|&c| tree.node(c).map(|n| n.label == "descriptor").unwrap_or(false))
            .ok_or_else(|| EditError::Unsupported("image has no descriptor; cannot update lct_size".into()))?;
        let dnode = tree.node(desc).ok_or(EditError::NoTree)?;
        let path = tree.node_path(desc).ok_or(EditError::NoTree)?;
        (dnode.span.start + 9, format!("{path}/lct_size"))
    };
    if !matches!(tree.resolve_path(&size_field), Some(PathTarget::Field(_, _))) {
        return Err(EditError::Unsupported(format!("size field {size_field} missing; raw editing only")));
    }
    // Cross-check the *stored* packed byte (not tree values, which may be
    // stale after raw edits) against the table length.
    let at = usize::try_from(packed_at)
        .map_err(|_| EditError::Unsupported("packed byte offset out of range".into()))?;
    let packed = *bytes
        .get(at)
        .ok_or_else(|| EditError::Unsupported("packed byte missing from the document".into()))?;
    if packed & 0x80 == 0 {
        return Err(EditError::Unsupported("color-table flag is clear; the bytes are not a color table".into()));
    }
    let cur_bits = packed & 7;
    if (2u64 << cur_bits) != entries {
        return Err(EditError::Unsupported(format!(
            "size bits {cur_bits} declare {} entries but the table holds {entries}; raw editing only",
            2u64 << cur_bits
        )));
    }
    Ok(TableLoc { span: node.span, size_field, entries, cur_bits })
}

/// Replace the table with `entry_bytes` (flat RGB, `new_count` entries),
/// zero-padded to the quantized size, updating the size bits in the same
/// transaction. Re-parses afterwards so tree spans stay fresh (D015).
fn apply_resize(editor: &mut Editor, loc: &TableLoc, mut entry_bytes: Vec<u8>, new_count: u64) -> Result<OpOutcome, EditError> {
    let stored = quantize(new_count);
    let new_bits = u8::try_from(stored.trailing_zeros() - 1)
        .map_err(|_| EditError::Unsupported("quantized size out of range".into()))?;
    let total = usize::try_from(stored * 3)
        .map_err(|_| EditError::Unsupported("table size out of range".into()))?;
    entry_bytes.resize(total, 0);
    let mut ops = Vec::new();
    if new_bits != loc.cur_bits {
        ops.push(MutationOp::SetField {
            target: loc.size_field.clone(),
            value: FieldValue::Bits { raw: u64::from(new_bits), width: 3 },
        });
    }
    ops.push(MutationOp::RawReplace { range: loc.span, bytes: entry_bytes });
    let outcomes = editor.apply_many(&ops)?;
    let out = outcomes
        .last()
        .cloned()
        .ok_or_else(|| EditError::Unsupported("empty resize transaction".into()))?;
    resync_tree(editor)?;
    Ok(out)
}

fn table_bytes(bytes: &[u8], span: Span) -> Result<Vec<u8>, EditError> {
    let start = usize::try_from(span.start)
        .map_err(|_| EditError::Unsupported("table offset out of range".into()))?;
    let len = usize::try_from(span.len)
        .map_err(|_| EditError::Unsupported("table length out of range".into()))?;
    bytes
        .get(start..start + len)
        .map(<[u8]>::to_vec)
        .ok_or_else(|| EditError::Unsupported("table span missing from the document".into()))
}

/// Insert one RGB entry at `index` (0..=current count; appending allowed).
/// The table grows to the next power of two with zero padding and the
/// `gct_size`/`lct_size` bits are updated in the same transaction.
///
/// Index consequences (controlled, documented): entries at `index` and
/// later shift up by one, so every existing reference to them (pixel
/// indices, background/transparent indices, plain-text fg/bg) changes
/// meaning. Nothing is remapped.
pub fn insert_color_entry(editor: &mut Editor, table: &str, index: usize, rgb: [u8; 3]) -> Result<OpOutcome, EditError> {
    let bytes = editor.materialize()?;
    let loc = locate_table(editor, &bytes, table)?;
    let idx = index as u64;
    if idx > loc.entries {
        return Err(EditError::IndexOutOfRange { index, entries: loc.entries });
    }
    if loc.entries == 256 {
        return Err(EditError::Unsupported("GIF color tables hold at most 256 entries".into()));
    }
    let mut entries = table_bytes(&bytes, loc.span)?;
    let at = usize::try_from(idx * 3)
        .map_err(|_| EditError::Unsupported("entry offset out of range".into()))?;
    entries.splice(at..at, rgb);
    apply_resize(editor, &loc, entries, loc.entries + 1)
}

/// Delete the RGB entry at `index`. Later entries shift down; references
/// are not remapped (same controlled consequence as insert). The stored
/// table shrinks to the next power of two ≥ the new count (minimum 2):
/// deleting one entry from a well-formed power-of-two table zero-pads the
/// tail instead of shrinking; use [`resize_color_table`] to drop whole
/// power-of-two steps.
pub fn delete_color_entry(editor: &mut Editor, table: &str, index: usize) -> Result<OpOutcome, EditError> {
    let bytes = editor.materialize()?;
    let loc = locate_table(editor, &bytes, table)?;
    let idx = index as u64;
    if idx >= loc.entries {
        return Err(EditError::IndexOutOfRange { index, entries: loc.entries });
    }
    let mut entries = table_bytes(&bytes, loc.span)?;
    let at = usize::try_from(idx * 3)
        .map_err(|_| EditError::Unsupported("entry offset out of range".into()))?;
    entries.drain(at..at + 3);
    apply_resize(editor, &loc, entries, loc.entries - 1)
}

/// Set the logical entry count explicitly (1..=256): truncates or
/// zero-extends (black) entries, then quantizes the stored table to the
/// next power of two (minimum 2) and updates the size bits in the same
/// transaction. Truncated entries leave dangling references — controlled
/// and documented, nothing is remapped.
pub fn resize_color_table(editor: &mut Editor, table: &str, new_count: u64) -> Result<OpOutcome, EditError> {
    if new_count == 0 || new_count > 256 {
        return Err(EditError::Unsupported(format!("entry count {new_count} outside 1..=256")));
    }
    let bytes = editor.materialize()?;
    let loc = locate_table(editor, &bytes, table)?;
    let mut entries = table_bytes(&bytes, loc.span)?;
    let keep = usize::try_from(new_count * 3)
        .map_err(|_| EditError::Unsupported("entry count out of range".into()))?;
    entries.resize(keep, 0);
    apply_resize(editor, &loc, entries, new_count)
}

/// Re-parse the document after a byte-level edit and install fresh spans
/// (D015), mirroring `bmp::pixels::resync_tree`. Shared with the F029
/// stream-replacement helper.
pub(crate) fn resync_tree(editor: &mut Editor) -> Result<(), EditError> {
    let fresh = editor.materialize()?;
    let parsed = parse_gif(&fresh, &Limits::default());
    editor.set_tree(parsed.tree);
    Ok(())
}

// ---------------------------------------------------------------------------
// Block ordering (Preserve mode)
// ---------------------------------------------------------------------------

/// Root-child labels this module recognizes as GIF blocks. `trailing` is
/// deliberately excluded: it is verbatim post-trailer data, not a block.
const BLOCK_LABELS: &[&str] = &[
    "header",
    "logical_screen_descriptor",
    "global_color_table",
    "image",
    "graphic_control_extension",
    "plain_text_extension",
    "application_extension",
    "comment_extension",
    "extension",
    "trailer",
];

/// True for labels that name a recognized GIF block.
pub(crate) fn is_block_label(label: &str) -> bool {
    BLOCK_LABELS.contains(&label)
}

/// Type-level ordering rules for a root-child label sequence (GIF89a
/// §§20–26: header, LSD, optional GCT, blocks, trailer; a GCE scopes the
/// *next* graphic-rendering block). All violations are `Error` issues.
pub fn check_order(labels: &[String]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut e = |code: &str, msg: String| issues.push(Issue::new(Severity::Error, code, msg));
    let count = |t: &str| labels.iter().filter(|x| x.as_str() == t).count();
    let first_pos = |t: &str| labels.iter().position(|x| x == t);

    if labels.is_empty() {
        e("gif.order", "no blocks (header…trailer required)".into());
        return issues;
    }
    if labels[0] != "header" {
        e("gif.order", format!("first block is {}, expected header", labels[0]));
    }
    if count("header") > 1 {
        e("gif.order", "exactly one header required".into());
    }
    if labels.get(1).map(String::as_str) != Some("logical_screen_descriptor") {
        e("gif.order", "logical screen descriptor must immediately follow the header".into());
    }
    if count("logical_screen_descriptor") > 1 {
        e("gif.order", "exactly one logical screen descriptor required".into());
    }
    if count("global_color_table") > 1 {
        e("gif.order", "at most one global color table".into());
    }
    if let Some(p) = first_pos("global_color_table") {
        if p != 2 {
            e("gif.order", "global color table must immediately follow the logical screen descriptor".into());
        }
    }
    match count("trailer") {
        0 => e("gif.order", "missing trailer (0x3B)".into()),
        1 => {
            let n = labels.len();
            let ok = labels.last().map(String::as_str) == Some("trailer")
                || (n >= 2 && labels[n - 2] == "trailer" && labels[n - 1] == "trailing");
            if !ok {
                e("gif.order", "trailer must be the last block (trailing data may follow)".into());
            }
        }
        _ => e("gif.order", "duplicate trailer".into()),
    }
    for (i, l) in labels.iter().enumerate() {
        if l == "graphic_control_extension"
            && !matches!(labels.get(i + 1).map(String::as_str), Some("image") | Some("plain_text_extension"))
        {
            e("gif.order", "graphic control extension must immediately precede an image or plain text extension".into());
        }
    }
    issues
}

/// Root-child labels in tree order (header/blocks/trailing all included).
pub(crate) fn root_labels(tree: &StructureTree) -> Vec<String> {
    let root = tree.root();
    tree.node(root)
        .map(|r| r.children.iter().filter_map(|&c| tree.node(c).map(|n| n.label.clone())).collect())
        .unwrap_or_default()
}

/// Position of a top-level block node among root children, if it is one.
fn block_child_index(tree: &StructureTree, target: &str) -> Option<usize> {
    let PathTarget::Node(id) = tree.resolve_path(target)? else { return None };
    let node = tree.node(id)?;
    if node.parent != Some(tree.root()) || !is_block_label(&node.label) {
        return None;
    }
    tree.node(tree.root())?.children.iter().position(|&c| c == id)
}

/// Validate a structural op against GIF ordering rules in `Preserve` mode
/// (mirrors `png::chunks::validate_op`). `Ok(())` means "allowed"; the
/// generic engine still checks its own invariants. Non-structural ops and
/// non-block targets pass through.
pub fn validate_op(editor: &Editor, op: &MutationOp) -> Result<(), MutationError> {
    if editor.policies().mode != ValidityMode::Preserve {
        return Ok(());
    }
    let Some(tree) = editor.tree() else { return Ok(()) };
    let root_label = tree.node(tree.root()).map(|n| n.label.clone()).unwrap_or_default();
    let mut labels = root_labels(tree);
    let target_desc: String = match op {
        MutationOp::InsertNode { parent, index, label, .. } if *parent == root_label => {
            if *index > labels.len() || !is_block_label(label) {
                return Ok(()); // let the generic engine report index errors
            }
            labels.insert(*index, label.clone());
            format!("{parent}/{label}")
        }
        MutationOp::DeleteNode { target } => {
            let Some(i) = block_child_index(tree, target) else { return Ok(()) };
            labels.remove(i);
            target.clone()
        }
        MutationOp::DuplicateNode { target } => {
            let Some(i) = block_child_index(tree, target) else { return Ok(()) };
            let dup = labels[i].clone();
            labels.insert(i + 1, dup);
            target.clone()
        }
        MutationOp::ReorderNode { target, to } => {
            let Some(i) = block_child_index(tree, target) else { return Ok(()) };
            if *to >= labels.len() {
                return Ok(()); // generic engine reports the index error
            }
            let moved = labels.remove(i);
            labels.insert(*to, moved);
            target.clone()
        }
        _ => return Ok(()),
    };
    if let Some(violation) = check_order(&labels).into_iter().find(|i| i.severity == Severity::Error) {
        return Err(MutationError::OrderingViolation { target: target_desc, rule: violation.message });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::fixture::*;
    use crate::gif::parse::GifAdapter;
    use rasterweave_core::adapter::{FormatAdapter, ParseOutcome};
    use rasterweave_core::limits::Limits;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_gif(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    /// Dispatch through the adapter hook exactly like the CLI does.
    fn apply(ed: &mut Editor, op: &MutationOp) -> Result<OpOutcome, MutationError> {
        match GifAdapter.apply(ed, op)? {
            Some(o) => Ok(o),
            None => ed.apply(op),
        }
    }

    fn reparse(ed: &mut Editor) -> ParseOutcome {
        let bytes = ed.materialize().unwrap();
        let out = parse_gif(&bytes, &Limits::default());
        ed.set_tree(out.tree.clone());
        out
    }

    fn fieldval(out: &ParseOutcome, path: &str) -> FieldValue {
        let Some(PathTarget::Field(nid, fi)) = out.tree.resolve_path(path) else {
            panic!("path {path} did not resolve to a field");
        };
        out.tree.node(nid).unwrap().fields[fi].value.clone()
    }

    fn set(ed: &mut Editor, target: &str, value: FieldValue) {
        apply(ed, &MutationOp::SetField { target: target.into(), value }).unwrap();
    }

    fn no_errors(out: &ParseOutcome) {
        assert!(
            !out.issues.iter().any(|i| i.severity == Severity::Error),
            "unexpected errors: {:?}",
            out.issues.iter().filter(|i| i.severity == Severity::Error).collect::<Vec<_>>()
        );
    }

    fn entry_count(out: &ParseOutcome, table: &str) -> u64 {
        let Some(PathTarget::Node(nid)) = out.tree.resolve_path(table) else {
            panic!("table {table} missing");
        };
        out.tree.node(nid).unwrap().span.len / 3
    }

    fn root_labels_of(ed: &Editor) -> Vec<String> {
        root_labels(ed.tree().unwrap())
    }

    // --- Typed field edits: edit + re-parse -------------------------------

    #[test]
    fn lsd_canvas_and_version_edits() {
        let bytes = gif87a_minimal();
        let mut ed = editor_for(&bytes);
        set(&mut ed, "gif/logical_screen_descriptor/width", FieldValue::U16(300));
        set(&mut ed, "gif/logical_screen_descriptor/height", FieldValue::U16(200));
        set(&mut ed, "gif/header/version", FieldValue::Text("GIF89a".into()));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/width"), FieldValue::U16(300));
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/height"), FieldValue::U16(200));
        assert_eq!(fieldval(&out, "gif/header/version"), FieldValue::Text("GIF89a".into()));
        let b = ed.materialize().unwrap();
        assert_eq!(&b[0..6], b"GIF89a");
        assert_eq!(&b[6..8], &300u16.to_le_bytes());
        assert_eq!(&b[8..10], &200u16.to_le_bytes());
    }

    #[test]
    fn lsd_packed_bit_edits_preserve_neighbors() {
        let mut ed = editor_for(&gif89a_animated());
        // packed starts 0x81 (gct_flag=1, size=1). Set resolution=5, sort=1.
        set(&mut ed, "gif/logical_screen_descriptor/color_resolution", FieldValue::Bits { raw: 5, width: 3 });
        set(&mut ed, "gif/logical_screen_descriptor/sort_flag", FieldValue::Bits { raw: 1, width: 1 });
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/packed"), FieldValue::U8(0xD9));
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/gct_flag"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/gct_size"), FieldValue::Bits { raw: 1, width: 3 });
        // Out-of-range bit values are rejected by the generic engine.
        let err = apply(&mut ed, &MutationOp::SetField {
            target: "gif/logical_screen_descriptor/gct_size".into(),
            value: FieldValue::Bits { raw: 8, width: 3 },
        });
        assert!(matches!(err, Err(MutationError::ValueOutOfRange { .. })));
    }

    #[test]
    fn descriptor_geometry_and_interlace_edits() {
        let mut ed = editor_for(&gif89a_animated());
        set(&mut ed, "gif/image[0]/descriptor/left", FieldValue::U16(1));
        set(&mut ed, "gif/image[0]/descriptor/top", FieldValue::U16(1));
        set(&mut ed, "gif/image[0]/descriptor/width", FieldValue::U16(1));
        set(&mut ed, "gif/image[0]/descriptor/height", FieldValue::U16(1));
        set(&mut ed, "gif/image[0]/descriptor/interlace", FieldValue::Bits { raw: 1, width: 1 });
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/image[0]/descriptor/left"), FieldValue::U16(1));
        assert_eq!(fieldval(&out, "gif/image[0]/descriptor/height"), FieldValue::U16(1));
        assert_eq!(fieldval(&out, "gif/image[0]/descriptor/interlace"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(fieldval(&out, "gif/image[0]/descriptor/packed"), FieldValue::U8(0x40));
        // Geometry beyond the canvas is a warning, never a silent repair.
        set(&mut ed, "gif/image[0]/descriptor/left", FieldValue::U16(5));
        let out = reparse(&mut ed);
        assert!(out.issues.iter().any(|i| i.code == "gif.geometry"));
    }

    #[test]
    fn gce_field_edits() {
        let mut ed = editor_for(&gif89a_animated());
        let g = "gif/graphic_control_extension[0]";
        set(&mut ed, &format!("{g}/disposal"), FieldValue::Bits { raw: 3, width: 3 });
        set(&mut ed, &format!("{g}/user_input"), FieldValue::Bits { raw: 1, width: 1 });
        set(&mut ed, &format!("{g}/transparency_flag"), FieldValue::Bits { raw: 1, width: 1 });
        set(&mut ed, &format!("{g}/delay_time"), FieldValue::U16(500));
        set(&mut ed, &format!("{g}/transparent_index"), FieldValue::U8(2));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, &format!("{g}/packed")), FieldValue::U8(0x0F));
        assert_eq!(fieldval(&out, &format!("{g}/disposal")), FieldValue::Bits { raw: 3, width: 3 });
        assert_eq!(fieldval(&out, &format!("{g}/delay_time")), FieldValue::U16(500));
        assert_eq!(fieldval(&out, &format!("{g}/transparent_index")), FieldValue::U8(2));
        // The second GCE is untouched.
        assert_eq!(fieldval(&out, "gif/graphic_control_extension[1]/delay_time"), FieldValue::U16(20));
    }

    #[test]
    fn netscape_loop_count_edit() {
        let mut ed = editor_for(&gif89a_animated());
        set(&mut ed, "gif/application_extension/sub_block/loop_count", FieldValue::U16(5));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/application_extension/sub_block/loop_count"), FieldValue::U16(5));
        let b = ed.materialize().unwrap();
        let at = b.windows(11).position(|w| w == b"NETSCAPE2.0").unwrap();
        assert_eq!(&b[at + 13..at + 15], &5u16.to_le_bytes());
    }

    #[test]
    fn color_entry_rgb_edit() {
        let mut ed = editor_for(&gif89a_animated());
        set(&mut ed, "gif/global_color_table/entry[2]/r", FieldValue::U8(128));
        set(&mut ed, "gif/global_color_table/entry[2]/g", FieldValue::U8(64));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[2]/r"), FieldValue::U8(128));
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[2]/g"), FieldValue::U8(64));
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[2]/b"), FieldValue::U8(0));
    }

    // --- Sub-block data edits (G15/G16/G19) -------------------------------

    #[test]
    fn comment_data_edit_preserve_rebuilds_length() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Preserve;
        set(&mut ed, "gif/comment_extension/sub_block/data", FieldValue::Bytes(b"hello!".to_vec()));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block/length"), FieldValue::U8(6));
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block/data"), FieldValue::Bytes(b"hello!".to_vec()));
        let b = ed.materialize().unwrap();
        let at = b.windows(2).position(|w| w == [0x21, 0xFE]).unwrap();
        assert_eq!(b[at + 2], 6);
        assert_eq!(&b[at + 3..at + 9], b"hello!");
        assert_eq!(b[at + 9], 0); // terminator intact
    }

    #[test]
    fn comment_data_edit_splits_over_255() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Preserve;
        set(&mut ed, "gif/comment_extension/sub_block/data", FieldValue::Bytes(vec![b'x'; 300]));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block[0]/length"), FieldValue::U8(255));
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block[1]/length"), FieldValue::U8(45));
        let Some(PathTarget::Node(nid)) = out.tree.resolve_path("gif/comment_extension") else { panic!() };
        let kids = &out.tree.node(nid).unwrap().children;
        let labels: Vec<&str> = kids.iter().map(|&c| out.tree.node(c).unwrap().label.as_str()).collect();
        assert_eq!(labels, vec!["header", "sub_block", "sub_block", "terminator"]);
    }

    #[test]
    fn comment_data_edit_structural_leaves_length_stale() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Structural;
        set(&mut ed, "gif/comment_extension/sub_block/data", FieldValue::Bytes(b"hello!".to_vec()));
        let b = ed.materialize().unwrap();
        let at = b.windows(2).position(|w| w == [0x21, 0xFE]).unwrap();
        assert_eq!(b[at + 2], 2); // controlled inconsistency: prefix untouched
        assert_eq!(&b[at + 3..at + 9], b"hello!");
    }

    #[test]
    fn comment_data_empty_rejected_in_preserve() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Preserve;
        let err = apply(&mut ed, &MutationOp::SetField {
            target: "gif/comment_extension/sub_block/data".into(),
            value: FieldValue::Bytes(vec![]),
        });
        assert!(matches!(err, Err(MutationError::UnsupportedValue { .. })));
        assert_eq!(ed.materialize().unwrap(), gif89a_animated());
    }

    #[test]
    fn sub_block_delete_keeps_chain_valid() {
        let mut ed = editor_for(&gif_long_comment());
        ed.policies_mut().mode = ValidityMode::Preserve;
        // 520-byte comment = sub_block[0..2]; delete the middle one.
        apply(&mut ed, &MutationOp::DeleteNode { target: "gif/comment_extension/sub_block[1]".into() }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block[0]/length"), FieldValue::U8(255));
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block[1]/length"), FieldValue::U8(10));
    }

    // --- Color-table resize ops (G06/G09) ----------------------------------

    #[test]
    fn gct_insert_grows_to_next_power_of_two() {
        let bytes = gif87a_minimal();
        let mut ed = editor_for(&bytes);
        insert_color_entry(&mut ed, "gif/global_color_table", 1, [9, 8, 7]).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(entry_count(&out, "gif/global_color_table"), 4);
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/gct_size"), FieldValue::Bits { raw: 1, width: 3 });
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[0]/r"), FieldValue::U8(0));
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[1]/r"), FieldValue::U8(9));
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[2]/r"), FieldValue::U8(255));
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[3]/r"), FieldValue::U8(0)); // zero pad
        // Blocks after the table still parse; one undo restores the file.
        assert_eq!(fieldval(&out, "gif/image/image_data/lzw_header/min_code_size"), FieldValue::U8(2));
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn gct_insert_at_zero_shifts_entries() {
        let mut ed = editor_for(&gif87a_minimal());
        insert_color_entry(&mut ed, "gif/global_color_table", 0, [1, 2, 3]).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[0]/r"), FieldValue::U8(1));
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[1]/r"), FieldValue::U8(0)); // old entry 0
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[2]/r"), FieldValue::U8(255)); // old entry 1
    }

    fn gif_gct256() -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        out.extend_from_slice(&lsd(1, 1, 0x87, 0, 0));
        let entries: Vec<[u8; 3]> = (0..256).map(|i| [i as u8, 0, 0]).collect();
        out.extend_from_slice(&color_table(&entries));
        out.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
        out.extend_from_slice(&image_data(2, &[0x44, 0x01]));
        out.push(0x3B);
        out
    }

    #[test]
    fn gct_insert_at_256_rejected() {
        let mut ed = editor_for(&gif_gct256());
        let err = insert_color_entry(&mut ed, "gif/global_color_table", 256, [1, 1, 1]).unwrap_err();
        assert!(matches!(err, EditError::Unsupported(_)));
        assert!(matches!(
            resize_color_table(&mut ed, "gif/global_color_table", 257).unwrap_err(),
            EditError::Unsupported(_)
        ));
        assert!(matches!(
            insert_color_entry(&mut ed, "gif/global_color_table", 257, [1, 1, 1]).unwrap_err(),
            EditError::IndexOutOfRange { .. }
        ));
    }

    #[test]
    fn gct_delete_pads_tail_without_shrinking() {
        let mut ed = editor_for(&gif89a_animated());
        delete_color_entry(&mut ed, "gif/global_color_table", 1).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        // 4 -> 3 logical entries still quantizes to 4 stored.
        assert_eq!(entry_count(&out, "gif/global_color_table"), 4);
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/gct_size"), FieldValue::Bits { raw: 1, width: 3 });
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[1]/g"), FieldValue::U8(255)); // old entry 2
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[3]/r"), FieldValue::U8(0)); // pad
        assert!(matches!(
            delete_color_entry(&mut ed, "gif/global_color_table", 4).unwrap_err(),
            EditError::IndexOutOfRange { .. }
        ));
    }

    #[test]
    fn gct_resize_shrinks_and_updates_bits() {
        let mut ed = editor_for(&gif89a_animated());
        resize_color_table(&mut ed, "gif/global_color_table", 2).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(entry_count(&out, "gif/global_color_table"), 2);
        assert_eq!(fieldval(&out, "gif/logical_screen_descriptor/gct_size"), FieldValue::Bits { raw: 0, width: 3 });
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[1]/r"), FieldValue::U8(255));
        // Frames, LCT and trailer survive the shrink.
        assert_eq!(entry_count(&out, "gif/image[1]/local_color_table"), 2);
        assert_eq!(root_labels_of(&ed).last().unwrap(), "trailer");
        // Growing back zero-extends with black entries.
        resize_color_table(&mut ed, "gif/global_color_table", 3).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(entry_count(&out, "gif/global_color_table"), 4);
        assert_eq!(fieldval(&out, "gif/global_color_table/entry[3]/r"), FieldValue::U8(0));
    }

    #[test]
    fn lct_insert_updates_descriptor_bits_only() {
        let mut ed = editor_for(&gif89a_animated());
        insert_color_entry(&mut ed, "gif/image[1]/local_color_table", 2, [7, 7, 7]).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(entry_count(&out, "gif/image[1]/local_color_table"), 4);
        // packed was 0xC0 (LCT + interlace, size 0) -> 0xC1.
        assert_eq!(fieldval(&out, "gif/image[1]/descriptor/packed"), FieldValue::U8(0xC1));
        assert_eq!(fieldval(&out, "gif/image[1]/descriptor/interlace"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(fieldval(&out, "gif/image[1]/local_color_table/entry[2]/r"), FieldValue::U8(7));
        // GCT and the other frame are untouched.
        assert_eq!(entry_count(&out, "gif/global_color_table"), 4);
        assert_eq!(fieldval(&out, "gif/image[0]/descriptor/packed"), FieldValue::U8(0x00));
    }

    #[test]
    fn lct_resize_minimum_is_two_entries() {
        let mut ed = editor_for(&gif89a_animated());
        resize_color_table(&mut ed, "gif/image[1]/local_color_table", 1).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(entry_count(&out, "gif/image[1]/local_color_table"), 2);
        assert_eq!(fieldval(&out, "gif/image[1]/local_color_table/entry[0]/r"), FieldValue::U8(10));
        assert_eq!(fieldval(&out, "gif/image[1]/local_color_table/entry[1]/r"), FieldValue::U8(0));
        assert!(matches!(
            resize_color_table(&mut ed, "gif/image[1]/local_color_table", 0).unwrap_err(),
            EditError::Unsupported(_)
        ));
    }

    #[test]
    fn malformed_or_missing_table_rejected() {
        // Truncated GCT -> malformed node.
        let short = &gif89a_animated()[..16];
        let mut ed = editor_for(short);
        assert!(matches!(
            insert_color_entry(&mut ed, "gif/global_color_table", 0, [1, 1, 1]).unwrap_err(),
            EditError::Unsupported(_)
        ));
        // No table at all.
        let mut ed = editor_for(&gif87a_minimal());
        assert!(matches!(
            insert_color_entry(&mut ed, "gif/image/local_color_table", 0, [1, 1, 1]).unwrap_err(),
            EditError::Unsupported(_)
        ));
        // Clearing the GCT flag makes the bytes "not a table" after re-parse.
        set(&mut ed, "gif/logical_screen_descriptor/gct_flag", FieldValue::Bits { raw: 0, width: 1 });
        reparse(&mut ed);
        assert!(matches!(
            insert_color_entry(&mut ed, "gif/global_color_table", 0, [1, 1, 1]).unwrap_err(),
            EditError::Unsupported(_)
        ));
    }

    // --- Block ordering (Preserve mode) ------------------------------------

    fn seq(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn check_order_direct() {
        let base = ["header", "logical_screen_descriptor", "global_color_table", "image", "trailer"];
        assert!(check_order(&seq(&base)).is_empty());
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "image", "trailer", "trailing"])).is_empty());
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "graphic_control_extension", "image", "trailer"])).is_empty());
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "graphic_control_extension", "plain_text_extension", "trailer"])).is_empty());
        assert!(!check_order(&seq(&[])).is_empty());
        assert!(check_order(&seq(&["image", "header", "logical_screen_descriptor", "trailer"]))
            .iter().any(|i| i.message.contains("first block")));
        assert!(check_order(&seq(&["header", "image", "logical_screen_descriptor", "trailer"]))
            .iter().any(|i| i.message.contains("logical screen descriptor")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "image"]))
            .iter().any(|i| i.message.contains("missing trailer")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "trailer", "image"]))
            .iter().any(|i| i.message.contains("last block")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "image", "trailer", "trailer"]))
            .iter().any(|i| i.message.contains("duplicate trailer")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "image", "global_color_table", "trailer"]))
            .iter().any(|i| i.message.contains("global color table")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "graphic_control_extension", "comment_extension", "trailer"]))
            .iter().any(|i| i.message.contains("immediately precede")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "graphic_control_extension", "graphic_control_extension", "image", "trailer"]))
            .iter().any(|i| i.message.contains("immediately precede")));
        assert!(check_order(&seq(&["header", "logical_screen_descriptor", "image", "graphic_control_extension", "trailer"]))
            .iter().any(|i| i.message.contains("immediately precede")));
    }

    #[test]
    fn preserve_rejects_trailer_reorder_and_lsd_delete() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Preserve;
        let before = ed.materialize().unwrap();
        let err = apply(&mut ed, &MutationOp::ReorderNode { target: "gif/trailer".into(), to: 0 }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }));
        let err = apply(&mut ed, &MutationOp::DeleteNode { target: "gif/logical_screen_descriptor".into() }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }));
        let err = apply(&mut ed, &MutationOp::DeleteNode { target: "gif/trailer".into() }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }));
        assert_eq!(ed.materialize().unwrap(), before, "rejected ops must change nothing");
    }

    #[test]
    fn preserve_gce_adjacency_enforced() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Preserve;
        // Duplicating a GCE yields GCE,GCE,image -> rejected.
        let err = apply(&mut ed, &MutationOp::DuplicateNode { target: "gif/graphic_control_extension[0]".into() }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }));
        // Inserting a GCE before the comment -> rejected.
        let op = MutationOp::InsertNode {
            parent: "gif".into(),
            index: 8,
            label: "graphic_control_extension".into(),
            bytes: gce(0, false, false, 0, 0),
        };
        assert!(matches!(apply(&mut ed, &op), Err(MutationError::OrderingViolation { .. })));
        // Moving an image away from its GCE -> rejected.
        let err = apply(&mut ed, &MutationOp::ReorderNode { target: "gif/image[0]".into(), to: 8 }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }));
        // A GCE immediately before a GCE-less image is fine (87a fixture).
        let mut ed = editor_for(&gif87a_minimal());
        ed.policies_mut().mode = ValidityMode::Preserve;
        let op = MutationOp::InsertNode {
            parent: "gif".into(),
            index: 3,
            label: "graphic_control_extension".into(),
            bytes: gce(0, false, false, 0, 0),
        };
        apply(&mut ed, &op).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(
            root_labels_of(&ed),
            seq(&["header", "logical_screen_descriptor", "global_color_table", "graphic_control_extension", "image", "trailer"])
        );
        // GCE before a plain-text extension is also legal.
        let mut ed = editor_for(&gif_plain_text());
        ed.policies_mut().mode = ValidityMode::Preserve;
        let op = MutationOp::InsertNode {
            parent: "gif".into(),
            index: 3,
            label: "graphic_control_extension".into(),
            bytes: gce(0, false, false, 0, 0),
        };
        apply(&mut ed, &op).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
    }

    #[test]
    fn preserve_allows_valid_comment_insert_and_delete() {
        let mut ed = editor_for(&gif87a_minimal());
        ed.policies_mut().mode = ValidityMode::Preserve;
        let op = MutationOp::InsertNode {
            parent: "gif".into(),
            index: 4,
            label: "comment_extension".into(),
            bytes: comment(b"note"),
        };
        apply(&mut ed, &op).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "gif/comment_extension/sub_block/data"), FieldValue::Bytes(b"note".to_vec()));
        apply(&mut ed, &MutationOp::DeleteNode { target: "gif/comment_extension".into() }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(ed.materialize().unwrap(), gif87a_minimal());
    }

    #[test]
    fn preserve_rejects_gct_displacement() {
        let mut ed = editor_for(&gif87a_minimal());
        ed.policies_mut().mode = ValidityMode::Preserve;
        let err = apply(&mut ed, &MutationOp::ReorderNode { target: "gif/global_color_table".into(), to: 4 }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }));
        let op = MutationOp::InsertNode {
            parent: "gif".into(),
            index: 4,
            label: "global_color_table".into(),
            bytes: color_table(&[[1, 2, 3], [4, 5, 6]]),
        };
        assert!(matches!(apply(&mut ed, &op), Err(MutationError::OrderingViolation { .. })));
    }

    #[test]
    fn structural_and_raw_modes_allow_controlled_inconsistency() {
        for mode in [ValidityMode::Structural, ValidityMode::Raw] {
            let mut ed = editor_for(&gif89a_animated());
            ed.policies_mut().mode = mode;
            apply(&mut ed, &MutationOp::ReorderNode { target: "gif/trailer".into(), to: 0 }).unwrap();
            assert_eq!(root_labels_of(&ed)[0], "trailer");
            // The bytes really moved; re-parse reports the disorder.
            let out = reparse(&mut ed);
            assert!(out.issues.iter().any(|i| i.severity == Severity::Error || i.code == "gif.unknown_block"));
        }
        // Default mode is Raw: no ordering gate.
        let mut ed = editor_for(&gif87a_minimal());
        apply(&mut ed, &MutationOp::DeleteNode { target: "gif/trailer".into() }).unwrap();
    }

    #[test]
    fn duplicate_image_with_gce_pair_stays_legal() {
        let mut ed = editor_for(&gif89a_animated());
        ed.policies_mut().mode = ValidityMode::Preserve;
        // Duplicating an image leaves its GCE immediately before the first
        // copy; the second copy is GCE-less, which is legal.
        apply(&mut ed, &MutationOp::DuplicateNode { target: "gif/image[0]".into() }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        let labels = root_labels_of(&ed);
        assert_eq!(labels.iter().filter(|l| l.as_str() == "image").count(), 3);
    }
}
