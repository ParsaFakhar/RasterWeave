//! JPEG structural field + coding-table editing (F032; inventory J05/J06/
//! J13–J19/J23–J25 + segment ops; ITU-T T.81 S08, JFIF 1.02 S09).
//!
//! Layers, all on top of the generic [`Editor`] engine (mirrors `gif::edit`):
//!
//! 1. **Typed field edits** — every F031 schema field (SOFn precision/
//!    geometry/component descriptors, DQT 8/16-bit values + ids, DHT
//!    class/counts/symbols, DAC conditioning, DRI, DNL, EXP, SOS selectors
//!    and Ss/Se/Ah/Al, JFIF density/version, Adobe transform, COM data) is
//!    reachable through the generic `SetField` op; all fields carry
//!    big-endian/bit-offset metadata (D026). The tests prove edit + re-parse
//!    for each family.
//! 2. **Size-changing payload edits** — in `Preserve` mode, replacing a
//!    `data` Bytes field (COM/APPn payloads, Exif/XMP/ICC/Photoshop/FPXR
//!    bodies, thumbnails, DHT symbols) rebuilds the owning segment's length
//!    field *inside the same transaction* (D024/D026 analog), then re-parses
//!    (D015). DHT symbol bytes must match the sum of the 16 length counts;
//!    JFIF thumbnail bytes must match 3×x_thumbnail×y_thumbnail (edit the
//!    dimension/count fields first). Other modes keep the generic write:
//!    a stale length is a controlled inconsistency (D021), fixable at export
//!    via the `jpeg.segment_length` policy (see `jpeg::policy`).
//! 3. **Segment ordering** — [`check_order`]/[`validate_op`] enforce T.81
//!    ordering on adapter-dispatched structural ops in `Preserve` mode:
//!    SOI first, last EOI ends the file (trailing may follow), every SOS
//!    immediately followed by its entropy-coded scan, a frame header before
//!    the first SOS, coding tables before the first SOS or after a scan
//!    (between-scan redefinition; trailing tables tolerated), DNL right
//!    after its scan, EXP right after DHP.
//! 4. **SOS unit ops** — a SOS and its entropy-coded scan move together:
//!    `DeleteNode`/`DuplicateNode`/`ReorderNode` on a SOS in `Preserve` mode
//!    lower to one undoable byte-range transaction over the whole unit
//!    (mirrors `gif::frames`). `Structural`/`Raw` modes apply the generic
//!    single-node op (the scan stays behind — controlled inconsistency).

use rasterweave_core::limits::Limits;
use rasterweave_core::log::OpKind;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, PathTarget, Span, StructureTree};
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

use crate::jpeg::parse::parse_jpeg;

/// Re-parse the document after a byte-level edit and install fresh spans
/// (D015), mirroring `gif::edit::resync_tree`.
pub(crate) fn resync_tree(editor: &mut Editor) -> Result<(), MutationError> {
    let fresh = editor.materialize()?;
    let parsed = parse_jpeg(&fresh, &Limits::default());
    editor.set_tree(parsed.tree);
    Ok(())
}

// ---------------------------------------------------------------------------
// Ordering (Preserve mode)
// ---------------------------------------------------------------------------

/// Root-child labels recognized as length-prefixed marker segments.
const SEGMENT_LABELS: &[&str] = &[
    "sof0", "sof1", "sof2", "sof3", "sof5", "sof6", "sof7",
    "sof9", "sof10", "sof11", "sof13", "sof14", "sof15",
    "dhp", "exp", "dqt", "dht", "dac", "dri", "dnl", "sos", "com",
    "app0", "app1", "app2", "app3", "app4", "app5", "app6", "app7",
    "app8", "app9", "app10", "app11", "app12", "app13", "app14", "app15",
    "unknown_marker",
];

pub(crate) fn is_segment_label(label: &str) -> bool {
    SEGMENT_LABELS.contains(&label)
}

/// Labels the ordering rules recognize (segments + standalone markers +
/// scan containers + trailing). Anything else passes through to the engine.
fn is_orderable_label(label: &str) -> bool {
    is_segment_label(label)
        || matches!(label, "soi" | "eoi" | "trailing" | "entropy_coded_data" | "tem" | "restart_marker")
}

fn is_sof_label(label: &str) -> bool {
    label.starts_with("sof") || label == "dhp"
}

/// Type-level ordering rules for a root-child label sequence (T.81 Annex B:
/// SOI…EOI envelope, frame header before scans, tables before use, SOS
/// immediately followed by its entropy-coded data, DNL after its scan, EXP
/// after DHP). All violations are `Error` issues. Earlier EOIs are tolerated
/// (concatenated multi-image files are preserved, warned at parse).
pub fn check_order(labels: &[String]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut e = |code: &str, msg: String| issues.push(Issue::new(Severity::Error, code, msg));
    let count = |t: &str| labels.iter().filter(|x| x.as_str() == t).count();
    let first_pos = |t: &str| labels.iter().position(|x| x == t);

    if labels.is_empty() {
        e("jpeg.order", "no segments (SOI…EOI required)".into());
        return issues;
    }
    if labels[0] != "soi" {
        e("jpeg.order", format!("first segment is {}, expected SOI", labels[0]));
    }
    if count("trailing") > 1 {
        e("jpeg.order", "at most one trailing region".into());
    }
    if let Some(p) = first_pos("trailing") {
        if p != labels.len() - 1 {
            e("jpeg.order", "trailing data must be last".into());
        }
    }
    match count("eoi") {
        0 => e("jpeg.order", "missing EOI marker".into()),
        _ => {
            let last = labels.iter().rposition(|x| x == "eoi").unwrap_or(0);
            let n = labels.len();
            let ok = last == n - 1 || (last == n - 2 && labels[n - 1] == "trailing");
            if !ok {
                e("jpeg.order", "the last EOI must end the file (trailing data may follow)".into());
            }
        }
    }
    for (i, l) in labels.iter().enumerate() {
        if l == "sos" && labels.get(i + 1).map(String::as_str) != Some("entropy_coded_data") {
            e("jpeg.order", "every SOS must be immediately followed by its entropy-coded scan".into());
        }
        if l == "entropy_coded_data" && (i == 0 || labels[i - 1] != "sos") {
            e("jpeg.order", "entropy-coded scan data must immediately follow its SOS".into());
        }
    }
    let first_sos = first_pos("sos");
    if let Some(s) = first_sos {
        if !labels[..s].iter().any(|l| is_sof_label(l)) {
            e("jpeg.order", "a frame header (SOFn/DHP) must precede the first SOS".into());
        }
    }
    for (i, l) in labels.iter().enumerate() {
        if matches!(l.as_str(), "dqt" | "dht" | "dac" | "dri") {
            let before_first_sos = first_sos.map(|s| i < s).unwrap_or(true);
            // Tables after a scan are legal: between-scan redefinition
            // (progressive) or trailing after the last scan (T.81 does not
            // forbid them; decoders ignore them — deleting the last scan
            // must not orphan its tables into a rejection).
            let after_scan = labels[..i].iter().any(|l| l == "entropy_coded_data");
            if !before_first_sos && !after_scan {
                e("jpeg.order", "coding tables (DQT/DHT/DAC/DRI) must precede the first SOS or follow a scan".into());
            }
        }
        if l == "dnl" && !(i > 0 && labels[i - 1] == "entropy_coded_data") {
            e("jpeg.order", "DNL must immediately follow the entropy-coded scan it describes".into());
        }
        if l == "exp" && !(i > 0 && labels[i - 1] == "dhp") {
            e("jpeg.order", "EXP must immediately follow DHP".into());
        }
    }
    issues
}

/// Root-child labels in tree order.
pub(crate) fn root_labels(tree: &StructureTree) -> Vec<String> {
    let root = tree.root();
    tree.node(root)
        .map(|r| r.children.iter().filter_map(|&c| tree.node(c).map(|n| n.label.clone())).collect())
        .unwrap_or_default()
}

/// Position of an orderable root child, if the target names one.
fn orderable_child_index(tree: &StructureTree, target: &str) -> Option<usize> {
    let PathTarget::Node(id) = tree.resolve_path(target)? else { return None };
    let node = tree.node(id)?;
    if node.parent != Some(tree.root()) || !is_orderable_label(&node.label) {
        return None;
    }
    tree.node(tree.root())?.children.iter().position(|&c| c == id)
}

/// A SOS plus its immediately following entropy-coded scan form one unit.
fn unit_len_at(labels: &[String], i: usize) -> usize {
    if labels[i] == "sos" && labels.get(i + 1).map(String::as_str) == Some("entropy_coded_data") {
        2
    } else {
        1
    }
}

/// Inserted SOS bytes must be a complete SOS segment plus at least one
/// entropy-coded scan byte (the parse will split them into the unit).
fn sos_insert_has_scan(bytes: &[u8]) -> bool {
    if bytes.get(0..2) != Some(&[0xFF, 0xDA][..]) {
        return false;
    }
    let Some(len) = bytes.get(2..4).map(|b| u16::from_be_bytes([b[0], b[1]])) else { return false };
    len >= 2 && (bytes.len() as u64) > 2 + u64::from(len)
}

/// Validate a structural op against JPEG ordering rules in `Preserve` mode
/// (mirrors `png::chunks::validate_op` / `gif::edit::validate_op`). SOS
/// targets simulate the whole SOS+scan unit, matching the hook's behavior.
/// `Ok(())` means "allowed"; the generic engine still checks its invariants.
pub fn validate_op(editor: &Editor, op: &MutationOp) -> Result<(), MutationError> {
    if editor.policies().mode != ValidityMode::Preserve {
        return Ok(());
    }
    let Some(tree) = editor.tree() else { return Ok(()) };
    let root_label = tree.node(tree.root()).map(|n| n.label.clone()).unwrap_or_default();
    let mut labels = root_labels(tree);
    let target_desc: String = match op {
        MutationOp::InsertNode { parent, index, label, bytes } if *parent == root_label => {
            if *index > labels.len() || !is_orderable_label(label) {
                return Ok(()); // let the generic engine report index errors
            }
            if label == "sos" {
                if !sos_insert_has_scan(bytes) {
                    return Err(MutationError::OrderingViolation {
                        target: format!("{parent}/{label}"),
                        rule: "a SOS insertion must carry a complete SOS segment (FFDA + length) followed by at least one entropy-coded scan byte".into(),
                    });
                }
                labels.insert(*index, "sos".into());
                labels.insert(*index + 1, "entropy_coded_data".into());
            } else {
                labels.insert(*index, label.clone());
            }
            format!("{parent}/{label}")
        }
        MutationOp::DeleteNode { target } => {
            let Some(i) = orderable_child_index(tree, target) else { return Ok(()) };
            let n = unit_len_at(&labels, i);
            labels.drain(i..i + n);
            target.clone()
        }
        MutationOp::DuplicateNode { target } => {
            let Some(i) = orderable_child_index(tree, target) else { return Ok(()) };
            let n = unit_len_at(&labels, i);
            let copy: Vec<String> = labels[i..i + n].to_vec();
            for (k, l) in copy.into_iter().enumerate() {
                labels.insert(i + n + k, l);
            }
            target.clone()
        }
        MutationOp::ReorderNode { target, to } => {
            let Some(i) = orderable_child_index(tree, target) else { return Ok(()) };
            if *to >= labels.len() {
                return Ok(()); // generic engine reports the index error
            }
            let n = unit_len_at(&labels, i);
            let moved: Vec<String> = labels.drain(i..i + n).collect();
            let ins = (*to).min(labels.len());
            for (k, l) in moved.into_iter().enumerate() {
                labels.insert(ins + k, l);
            }
            target.clone()
        }
        _ => return Ok(()),
    };
    if let Some(violation) = check_order(&labels).into_iter().find(|i| i.severity == Severity::Error) {
        return Err(MutationError::OrderingViolation { target: target_desc, rule: violation.message });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Size-changing payload edits (Preserve mode, D024/D026 analog)
// ---------------------------------------------------------------------------

/// Owned plan for a length-consistent data replacement.
struct DataEditPlan {
    len_span: Span,
    data_span: Span,
    new_len: u16,
}

/// Locate a `data` Bytes field under a length-prefixed segment and compute
/// the rebuilt segment length. `Ok(None)` = not a size-changing segment
/// payload edit; the generic engine handles it.
fn data_edit_plan(editor: &Editor, target: &str, data: &[u8]) -> Result<Option<DataEditPlan>, MutationError> {
    let Some(tree) = editor.tree() else { return Ok(None) };
    let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(target) else { return Ok(None) };
    let node = tree.node(nid).ok_or(MutationError::NoTree)?;
    let Some(field) = node.fields.get(fi) else { return Ok(None) };
    if field.name != "data" || !matches!(field.value, FieldValue::Bytes(_)) {
        return Ok(None);
    }
    if data.len() as u64 == field.span.len {
        return Ok(None); // same size: plain SetField, no length change
    }
    // Owning segment: nearest ancestor (or self) that is a root child.
    let root = tree.root();
    let mut seg_id = nid;
    loop {
        let n = tree.node(seg_id).ok_or(MutationError::NoTree)?;
        if n.parent == Some(root) {
            break;
        }
        seg_id = n.parent.ok_or_else(|| MutationError::TargetNotFound { target: target.into() })?;
    }
    let seg = tree.node(seg_id).ok_or(MutationError::NoTree)?;
    let Some(len_field) = seg.fields.iter().find(|f| f.name == "length") else { return Ok(None) };
    if len_field.span.len != 2 {
        return Ok(None);
    }
    let FieldValue::U16(old_len) = len_field.value else { return Ok(None) };

    // DHT symbols: the byte count must equal the sum of the length counts.
    if node.label == "symbols" {
        let table = node.parent.and_then(|p| tree.node(p))
            .ok_or_else(|| MutationError::TargetNotFound { target: target.into() })?;
        let lengths = table.children.iter().filter_map(|&c| tree.node(c)).find(|n| n.label == "lengths")
            .ok_or(MutationError::UnsupportedValue { target: target.into(), what: "DHT table has no lengths node" })?;
        let sum: u64 = lengths.fields.iter().filter_map(|f| f.value.as_u64()).sum();
        if data.len() as u64 != sum {
            return Err(MutationError::UnsupportedValue {
                target: target.into(),
                what: "DHT symbol byte count must equal the sum of the 16 length counts; edit l0..l15 first",
            });
        }
    }
    // JFIF thumbnails are raw RGB: 3 × x_thumbnail × y_thumbnail bytes.
    if node.label == "thumbnail" && seg.label == "app0" {
        let ident = seg.fields.iter().find(|f| f.name == "identifier").map(|f| &f.value);
        if ident == Some(&FieldValue::Text("JFIF".into())) {
            let x = seg.fields.iter().find(|f| f.name == "x_thumbnail").and_then(|f| f.value.as_u64()).unwrap_or(0);
            let y = seg.fields.iter().find(|f| f.name == "y_thumbnail").and_then(|f| f.value.as_u64()).unwrap_or(0);
            if data.len() as u64 != x.saturating_mul(y).saturating_mul(3) {
                return Err(MutationError::UnsupportedValue {
                    target: target.into(),
                    what: "JFIF thumbnail data must be 3 x x_thumbnail x y_thumbnail bytes; edit the thumbnail dimensions first",
                });
            }
        }
    }

    let new_len = u64::from(old_len)
        .checked_add(data.len() as u64)
        .and_then(|v| v.checked_sub(field.span.len))
        .ok_or(MutationError::Overflow { what: "segment length rebuild" })?;
    if !(2..=65535).contains(&new_len) {
        return Err(MutationError::ValueOutOfRange { target: target.into(), value: new_len, max: 65535 });
    }
    Ok(Some(DataEditPlan { len_span: len_field.span, data_span: field.span, new_len: new_len as u16 }))
}

/// Apply a length-consistent data replacement as one transaction (length
/// field first — it precedes the payload, so both spans stay valid, D024),
/// then re-parse (D015).
fn rebuild_data_edit(editor: &mut Editor, target: &str, data: &[u8]) -> Result<Option<OpOutcome>, MutationError> {
    let Some(plan) = data_edit_plan(editor, target, data)? else { return Ok(None) };
    let ops = [
        MutationOp::RawReplace { range: plan.len_span, bytes: plan.new_len.to_be_bytes().to_vec() },
        MutationOp::RawReplace { range: plan.data_span, bytes: data.to_vec() },
    ];
    let mut outcomes = editor.apply_many(&ops)?;
    let out = outcomes.pop().ok_or(MutationError::UnsupportedValue { target: target.into(), what: "no edit ops applied" })?;
    resync_tree(editor)?;
    Ok(Some(out))
}

// ---------------------------------------------------------------------------
// SOS unit ops (Preserve mode; mirrors gif::frames)
// ---------------------------------------------------------------------------

/// A located SOS+scan unit among root children.
struct Unit {
    index: usize,
    span: Span,
    children: usize,
}

/// `Ok(None)` = target is not a root-child SOS. A SOS without a contiguous
/// scan cannot move as a unit (truncated file): explicit value error.
fn sos_unit(editor: &Editor, target: &str) -> Result<Option<Unit>, MutationError> {
    let Some(tree) = editor.tree() else { return Ok(None) };
    let Some(PathTarget::Node(id)) = tree.resolve_path(target) else { return Ok(None) };
    let node = tree.node(id).ok_or(MutationError::NoTree)?;
    if node.parent != Some(tree.root()) || node.label != "sos" {
        return Ok(None);
    }
    let root = tree.node(tree.root()).ok_or(MutationError::NoTree)?;
    let index = root.children.iter().position(|&c| c == id)
        .ok_or_else(|| MutationError::TargetNotFound { target: target.into() })?;
    let end = node.span.checked_end().ok_or(MutationError::Overflow { what: "SOS span end" })?;
    let scan = root.children.get(index + 1).and_then(|&c| tree.node(c));
    match scan {
        Some(s) if s.label == "entropy_coded_data" && s.span.start == end => {
            let send = s.span.checked_end().ok_or(MutationError::Overflow { what: "scan span end" })?;
            Ok(Some(Unit { index, span: Span::new(node.span.start, send - node.span.start), children: 2 }))
        }
        _ => Err(MutationError::UnsupportedValue {
            target: target.into(),
            what: "this SOS has no contiguous entropy-coded scan; edit it in Structural/Raw mode",
        }),
    }
}

fn check_labels(labels: &[String], target: &str) -> Result<(), MutationError> {
    if let Some(v) = check_order(labels).into_iter().find(|i| i.severity == Severity::Error) {
        return Err(MutationError::OrderingViolation { target: target.into(), rule: v.message });
    }
    Ok(())
}

/// One undoable transaction + tree resync (D015); returns the last outcome.
fn finish_unit(editor: &mut Editor, ops: &[MutationOp]) -> Result<OpOutcome, MutationError> {
    let mut outcomes = editor.apply_many(ops)?;
    let out = outcomes.pop().ok_or(MutationError::UnsupportedValue { target: "jpeg".into(), what: "no unit ops applied" })?;
    resync_tree(editor)?;
    Ok(out)
}

fn unit_delete(editor: &mut Editor, u: Unit) -> Result<OpOutcome, MutationError> {
    let mut labels = root_labels(editor.tree().ok_or(MutationError::NoTree)?);
    labels.drain(u.index..u.index + u.children);
    check_labels(&labels, "sos unit delete")?;
    finish_unit(editor, &[MutationOp::RawDelete { range: u.span }])
}

fn unit_duplicate(editor: &mut Editor, u: Unit) -> Result<OpOutcome, MutationError> {
    let end = u.span.checked_end().ok_or(MutationError::Overflow { what: "unit end" })?;
    let bytes = editor.read_range(u.span.start, end)?;
    let mut labels = root_labels(editor.tree().ok_or(MutationError::NoTree)?);
    let copy: Vec<String> = labels[u.index..u.index + u.children].to_vec();
    for (k, l) in copy.into_iter().enumerate() {
        labels.insert(u.index + u.children + k, l);
    }
    check_labels(&labels, "sos unit duplicate")?;
    finish_unit(editor, &[MutationOp::RawInsert { at: end, bytes }])
}

/// Move the unit to sibling index `to` (insertion index in the post-removal
/// child list, the generic `ReorderNode` convention). `to == index` is a
/// logged no-op, matching the generic engine.
fn unit_reorder(editor: &mut Editor, u: Unit, to: usize) -> Result<OpOutcome, MutationError> {
    let tree = editor.tree().ok_or(MutationError::NoTree)?;
    let root = tree.node(tree.root()).ok_or(MutationError::NoTree)?;
    let n = root.children.len();
    if to >= n {
        return Err(MutationError::InvalidIndex { index: to, len: n });
    }
    if to == u.index {
        return Ok(OpOutcome { seq: 0, kind: OpKind::ReorderNode, range: u.span, extracted: None });
    }
    let spans: Vec<Span> = root.children.iter().filter_map(|&c| tree.node(c).map(|x| x.span)).collect();
    let post_len = n - u.children;
    let ins = to.min(post_len);
    let dest_post = if ins == post_len {
        editor.document().len().checked_sub(u.span.len).ok_or(MutationError::Overflow { what: "reorder destination" })?
    } else {
        let pre_idx = if ins < u.index { ins } else { ins + u.children };
        let dest_pre = spans.get(pre_idx).ok_or(MutationError::InvalidIndex { index: pre_idx, len: n })?.start;
        if ins < u.index {
            dest_pre
        } else {
            dest_pre.checked_sub(u.span.len).ok_or(MutationError::Overflow { what: "reorder destination" })?
        }
    };
    let mut labels = root_labels(tree);
    let moved: Vec<String> = labels.drain(u.index..u.index + u.children).collect();
    for (k, l) in moved.into_iter().enumerate() {
        labels.insert(ins + k, l);
    }
    check_labels(&labels, "sos unit reorder")?;
    let end = u.span.checked_end().ok_or(MutationError::Overflow { what: "unit end" })?;
    let bytes = editor.read_range(u.span.start, end)?;
    finish_unit(editor, &[
        MutationOp::RawDelete { range: u.span },
        MutationOp::RawInsert { at: dest_post, bytes },
    ])
}

/// The adapter hook (F032): Preserve-mode size-changing data edits and SOS
/// unit ops are handled here; everything else is ordering-validated and
/// left to the generic engine (`Ok(None)`).
pub(crate) fn apply_hook(editor: &mut Editor, op: &MutationOp) -> Result<Option<OpOutcome>, MutationError> {
    if editor.policies().mode == ValidityMode::Preserve {
        if let MutationOp::SetField { target, value: FieldValue::Bytes(data) } = op {
            if let Some(out) = rebuild_data_edit(editor, target, data)? {
                return Ok(Some(out));
            }
        }
        match op {
            MutationOp::DeleteNode { target } => {
                if let Some(u) = sos_unit(editor, target)? {
                    return Ok(Some(unit_delete(editor, u)?));
                }
            }
            MutationOp::DuplicateNode { target } => {
                if let Some(u) = sos_unit(editor, target)? {
                    return Ok(Some(unit_duplicate(editor, u)?));
                }
            }
            MutationOp::ReorderNode { target, to } => {
                if let Some(u) = sos_unit(editor, target)? {
                    return Ok(Some(unit_reorder(editor, u, *to)?));
                }
            }
            _ => {}
        }
    }
    validate_op(editor, op)?;
    Ok(None)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::fixture::*;
    use crate::jpeg::parse::JpegAdapter;
    use rasterweave_core::adapter::{FormatAdapter, ParseOutcome};
    use rasterweave_core::validation::RecalcPolicy;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_jpeg(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    /// Dispatch through the adapter hook exactly like the CLI does.
    fn apply(ed: &mut Editor, op: &MutationOp) -> Result<OpOutcome, MutationError> {
        match JpegAdapter.apply(ed, op)? {
            Some(o) => Ok(o),
            None => ed.apply(op),
        }
    }

    fn reparse(ed: &mut Editor) -> ParseOutcome {
        let bytes = ed.materialize().unwrap();
        let out = parse_jpeg(&bytes, &Limits::default());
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

    fn codes(out: &ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    fn no_errors(out: &ParseOutcome) {
        assert!(
            !out.issues.iter().any(|i| i.severity == Severity::Error),
            "unexpected errors: {:?}",
            out.issues.iter().filter(|i| i.severity == Severity::Error).collect::<Vec<_>>()
        );
    }

    fn seq(ls: &[&str]) -> Vec<String> {
        ls.iter().map(|s| s.to_string()).collect()
    }

    fn labels(ed: &Editor) -> Vec<String> {
        root_labels(ed.tree().unwrap())
    }

    #[test]
    fn sof_geometry_and_component_edits() {
        let mut ed = editor_for(&jpeg_baseline());
        set(&mut ed, "jpeg/sof0/height", FieldValue::U16(16));
        set(&mut ed, "jpeg/sof0/width", FieldValue::U16(32));
        set(&mut ed, "jpeg/sof0/precision", FieldValue::U8(12));
        set(&mut ed, "jpeg/sof0/component[0]/component_id", FieldValue::U8(7));
        set(&mut ed, "jpeg/sof0/component[0]/h_sampling", FieldValue::Bits { raw: 4, width: 4 });
        set(&mut ed, "jpeg/sof0/component[1]/quant_table", FieldValue::U8(0));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/sof0/height"), FieldValue::U16(16));
        assert_eq!(fieldval(&out, "jpeg/sof0/width"), FieldValue::U16(32));
        assert_eq!(fieldval(&out, "jpeg/sof0/precision"), FieldValue::U8(12));
        assert_eq!(fieldval(&out, "jpeg/sof0/component[0]/component_id"), FieldValue::U8(7));
        assert_eq!(fieldval(&out, "jpeg/sof0/component[0]/h_sampling"), FieldValue::Bits { raw: 4, width: 4 });
        // Neighbor nibble untouched.
        assert_eq!(fieldval(&out, "jpeg/sof0/component[0]/v_sampling"), FieldValue::Bits { raw: 2, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/sof0/component[1]/quant_table"), FieldValue::U8(0));
        // Count disagreement is reported, never silently repaired.
        set(&mut ed, "jpeg/sof0/component_count", FieldValue::U8(4));
        let out = reparse(&mut ed);
        assert!(codes(&out).contains(&"jpeg.sof".to_string()));
    }

    #[test]
    fn dqt_value_and_id_edits() {
        let mut ed = editor_for(&jpeg_baseline());
        set(&mut ed, "jpeg/dqt/quant_table/value[5]/v", FieldValue::U8(99));
        set(&mut ed, "jpeg/dqt/quant_table/table_id", FieldValue::Bits { raw: 2, width: 4 });
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/dqt/quant_table/value[5]/v"), FieldValue::U8(99));
        assert_eq!(fieldval(&out, "jpeg/dqt/quant_table/table_id"), FieldValue::Bits { raw: 2, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/dqt/quant_table/precision"), FieldValue::Bits { raw: 0, width: 4 });
    }

    #[test]
    fn dqt_16bit_values_and_precision_flip() {
        let mut p = vec![0x11u8]; // precision 1 (16-bit), id 1
        for v in [1000u16; 64] {
            p.extend_from_slice(&v.to_be_bytes());
        }
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&segment(0xDB, &p));
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let mut ed = editor_for(&bytes);
        set(&mut ed, "jpeg/dqt/quant_table/value[3]/v", FieldValue::U16(4096));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/dqt/quant_table/value[3]/v"), FieldValue::U16(4096));
        assert_eq!(fieldval(&out, "jpeg/dqt/quant_table/precision"), FieldValue::Bits { raw: 1, width: 4 });
        // Flipping precision to 8-bit reinterprets the table: the disagree-
        // ment is reported (truncated second table), bytes stay intact.
        let before = ed.materialize().unwrap();
        set(&mut ed, "jpeg/dqt/quant_table/precision", FieldValue::Bits { raw: 0, width: 4 });
        let out = reparse(&mut ed);
        assert!(out.issues.iter().any(|i| i.severity == Severity::Error));
        let mut expected = before.clone();
        expected[6] = 0x01; // only the precision nibble changed (0x11 -> 0x01)
        assert_eq!(ed.materialize().unwrap(), expected);
    }

    #[test]
    fn dht_counts_and_symbols_preserve_rebuild() {
        let mut ed = editor_for(&jpeg_baseline());
        ed.set_mode(ValidityMode::Preserve);
        // Grow the DC table: one more code of length 2, then matching symbols.
        set(&mut ed, "jpeg/dht[0]/huff_table/lengths/l1", FieldValue::U8(2));
        set(&mut ed, "jpeg/dht[0]/huff_table/symbols/data", FieldValue::Bytes(vec![0, 1]));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/dht[0]/length"), FieldValue::U16(21));
        assert_eq!(fieldval(&out, "jpeg/dht[0]/huff_table/symbols/data"), FieldValue::Bytes(vec![0, 1]));
        // Class nibble edit keeps the id nibble.
        set(&mut ed, "jpeg/dht[1]/huff_table/table_class", FieldValue::Bits { raw: 0, width: 4 });
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/dht[1]/huff_table/table_class"), FieldValue::Bits { raw: 0, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/dht[1]/huff_table/table_id"), FieldValue::Bits { raw: 0, width: 4 });
    }

    #[test]
    fn dht_symbol_count_mismatch_refused() {
        let mut ed = editor_for(&jpeg_baseline());
        ed.set_mode(ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let err = apply(&mut ed, &MutationOp::SetField {
            target: "jpeg/dht[1]/huff_table/symbols/data".into(),
            value: FieldValue::Bytes(vec![0, 1, 2]),
        }).unwrap_err();
        assert!(matches!(err, MutationError::UnsupportedValue { .. }), "{err:?}");
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn dri_dnl_dac_exp_dhp_edits() {
        let mut ed = editor_for(&jpeg_restart_dnl());
        set(&mut ed, "jpeg/dri/restart_interval", FieldValue::U16(8));
        set(&mut ed, "jpeg/dnl/number_of_lines", FieldValue::U16(128));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/dri/restart_interval"), FieldValue::U16(8));
        assert_eq!(fieldval(&out, "jpeg/dnl/number_of_lines"), FieldValue::U16(128));
        let mut ed = editor_for(&jpeg_hierarchical());
        set(&mut ed, "jpeg/dac/arith_table/conditioning", FieldValue::U8(5));
        set(&mut ed, "jpeg/exp/horizontal_expand", FieldValue::Bits { raw: 2, width: 4 });
        set(&mut ed, "jpeg/dhp/height", FieldValue::U16(64));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/dac/arith_table/conditioning"), FieldValue::U8(5));
        assert_eq!(fieldval(&out, "jpeg/exp/horizontal_expand"), FieldValue::Bits { raw: 2, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/exp/vertical_expand"), FieldValue::Bits { raw: 1, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/dhp/height"), FieldValue::U16(64));
    }

    #[test]
    fn sos_selector_and_param_edits() {
        let mut ed = editor_for(&jpeg_baseline());
        set(&mut ed, "jpeg/sos/ss", FieldValue::U8(1));
        set(&mut ed, "jpeg/sos/se", FieldValue::U8(32));
        set(&mut ed, "jpeg/sos/ah", FieldValue::Bits { raw: 1, width: 4 });
        set(&mut ed, "jpeg/sos/al", FieldValue::Bits { raw: 2, width: 4 });
        set(&mut ed, "jpeg/sos/component[2]/component_selector", FieldValue::U8(9));
        set(&mut ed, "jpeg/sos/component[0]/dc_table", FieldValue::Bits { raw: 1, width: 4 });
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/sos/ss"), FieldValue::U8(1));
        assert_eq!(fieldval(&out, "jpeg/sos/se"), FieldValue::U8(32));
        assert_eq!(fieldval(&out, "jpeg/sos/ah"), FieldValue::Bits { raw: 1, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/sos/al"), FieldValue::Bits { raw: 2, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/sos/component[2]/component_selector"), FieldValue::U8(9));
        assert_eq!(fieldval(&out, "jpeg/sos/component[0]/dc_table"), FieldValue::Bits { raw: 1, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/sos/component[0]/ac_table"), FieldValue::Bits { raw: 0, width: 4 });
        assert_eq!(fieldval(&out, "jpeg/sos/component_count"), FieldValue::U8(3));
    }

    #[test]
    fn jfif_field_and_thumbnail_edits() {
        let mut ed = editor_for(&jpeg_baseline());
        set(&mut ed, "jpeg/app0/version_minor", FieldValue::U8(1));
        set(&mut ed, "jpeg/app0/units", FieldValue::U8(2));
        set(&mut ed, "jpeg/app0/x_density", FieldValue::U16(300));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/app0/version_minor"), FieldValue::U8(1));
        assert_eq!(fieldval(&out, "jpeg/app0/units"), FieldValue::U8(2));
        assert_eq!(fieldval(&out, "jpeg/app0/x_density"), FieldValue::U16(300));
        assert_eq!(fieldval(&out, "jpeg/app0/y_density"), FieldValue::U16(96));
        // 1x1 raw-RGB thumbnail; grow to 2x1 with matching data.
        let mut p = b"JFIF\0".to_vec();
        p.extend_from_slice(&[1, 2, 1]);
        p.extend_from_slice(&96u16.to_be_bytes());
        p.extend_from_slice(&96u16.to_be_bytes());
        p.extend_from_slice(&[1, 1, 10, 20, 30]);
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&segment(0xE0, &p));
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let mut ed = editor_for(&bytes);
        ed.set_mode(ValidityMode::Preserve);
        set(&mut ed, "jpeg/app0/x_thumbnail", FieldValue::U8(2));
        set(&mut ed, "jpeg/app0/thumbnail/data", FieldValue::Bytes(vec![1, 2, 3, 4, 5, 6]));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/app0/length"), FieldValue::U16(22));
        let before = ed.materialize().unwrap();
        let err = apply(&mut ed, &MutationOp::SetField {
            target: "jpeg/app0/thumbnail/data".into(),
            value: FieldValue::Bytes(vec![0; 5]),
        }).unwrap_err();
        assert!(matches!(err, MutationError::UnsupportedValue { .. }), "{err:?}");
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn adobe_and_com_edits() {
        let mut ed = editor_for(&jpeg_metadata());
        set(&mut ed, "jpeg/app14/color_transform", FieldValue::U8(2));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/app14/color_transform"), FieldValue::U8(2));
        assert_eq!(fieldval(&out, "jpeg/app14/version"), FieldValue::U16(101));
    }

    #[test]
    fn com_data_resize_preserve_single_undo() {
        let mut ed = editor_for(&jpeg_metadata());
        ed.set_mode(ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        set(&mut ed, "jpeg/com/data", FieldValue::Bytes(b"hi there world".to_vec()));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/com/data"), FieldValue::Bytes(b"hi there world".to_vec()));
        assert_eq!(fieldval(&out, "jpeg/com/length"), FieldValue::U16(16));
        // The whole length-consistent replacement is one undoable step.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), before);
        ed.redo().unwrap();
        let out = reparse(&mut ed);
        assert_eq!(fieldval(&out, "jpeg/com/length"), FieldValue::U16(16));
    }

    #[test]
    fn com_data_resize_structural_keeps_stale_length() {
        let mut ed = editor_for(&jpeg_metadata()); // Raw default
        set(&mut ed, "jpeg/com/data", FieldValue::Bytes(b"hi there world".to_vec()));
        let out = reparse(&mut ed);
        assert_eq!(fieldval(&out, "jpeg/com/length"), FieldValue::U16(7)); // stale
        assert!(codes(&out).contains(&"jpeg.desync".to_string()));
    }

    #[test]
    fn metadata_payload_resizes_rebuild_length() {
        let mut ed = editor_for(&jpeg_metadata());
        ed.set_mode(ValidityMode::Preserve);
        set(&mut ed, "jpeg/app1/exif/data", FieldValue::Bytes(vec![0xAA; 20]));
        set(&mut ed, "jpeg/app2[0]/icc_profile/data", FieldValue::Bytes(vec![0xBB; 3]));
        set(&mut ed, "jpeg/app13/photoshop/data", FieldValue::Bytes(vec![1, 2, 3]));
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/app1/length"), FieldValue::U16(28));
        assert_eq!(fieldval(&out, "jpeg/app2[0]/length"), FieldValue::U16(19));
        assert_eq!(fieldval(&out, "jpeg/app2[0]/chunk_number"), FieldValue::U8(1));
        assert_eq!(fieldval(&out, "jpeg/app13/length"), FieldValue::U16(19));
        assert_eq!(fieldval(&out, "jpeg/app2[1]/length"), FieldValue::U16(24)); // untouched
    }

    #[test]
    fn segment_insert_delete_duplicate() {
        let mut ed = editor_for(&jpeg_baseline());
        ed.set_mode(ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::InsertNode { parent: "jpeg".into(), index: 1, label: "com".into(), bytes: com(b"note") }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed)[1], "com");
        assert_eq!(fieldval(&out, "jpeg/com/data"), FieldValue::Bytes(b"note".to_vec()));
        apply(&mut ed, &MutationOp::DeleteNode { target: "jpeg/dht[1]".into() }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "dht").count(), 1);
        apply(&mut ed, &MutationOp::DuplicateNode { target: "jpeg/com".into() }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "com").count(), 2);
        // Inserting a table between SOS and its scan breaks adjacency.
        let before = ed.materialize().unwrap();
        let err = apply(&mut ed, &MutationOp::InsertNode { parent: "jpeg".into(), index: 8, label: "dqt".into(), bytes: dqt(1, &[8; 64]) }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
        assert_eq!(ed.materialize().unwrap(), before);
        // Structural mode allows the controlled disorder.
        ed.set_mode(ValidityMode::Structural);
        apply(&mut ed, &MutationOp::InsertNode { parent: "jpeg".into(), index: 8, label: "dqt".into(), bytes: dqt(1, &[8; 64]) }).unwrap();
        let out = reparse(&mut ed);
        assert!(out.issues.iter().any(|i| i.severity >= Severity::Warning));
    }

    #[test]
    fn sos_unit_delete_and_duplicate() {
        let mut ed = editor_for(&jpeg_progressive());
        ed.set_mode(ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let tree = ed.tree().unwrap();
        let Some(PathTarget::Node(sos)) = tree.resolve_path("jpeg/sos[1]") else { panic!("sos[1]") };
        let start = tree.node(sos).unwrap().span.start;
        let scan = tree.node(tree.root()).unwrap().children[9];
        let end = tree.node(scan).unwrap().span.checked_end().unwrap();
        apply(&mut ed, &MutationOp::DeleteNode { target: "jpeg/sos[1]".into() }).unwrap();
        let mut expected = before[..start as usize].to_vec();
        expected.extend_from_slice(&before[end as usize..]);
        assert_eq!(ed.materialize().unwrap(), expected);
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "sos").count(), 1);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), before);
        ed.redo().unwrap();
        assert_eq!(ed.materialize().unwrap(), expected);
        // Duplicate copies SOS + scan together.
        let mut ed = editor_for(&jpeg_progressive());
        ed.set_mode(ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::DuplicateNode { target: "jpeg/sos[0]".into() }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "sos").count(), 3);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "entropy_coded_data").count(), 3);
        // Bare scan deletion is refused in Preserve mode.
        let mut ed = editor_for(&jpeg_progressive());
        ed.set_mode(ValidityMode::Preserve);
        let err = apply(&mut ed, &MutationOp::DeleteNode { target: "jpeg/entropy_coded_data[0]".into() }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
    }

    #[test]
    fn sos_unit_reorder_byte_exact() {
        let mut ed = editor_for(&jpeg_progressive());
        ed.set_mode(ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let tree = ed.tree().unwrap();
        let root = tree.node(tree.root()).unwrap();
        let Some(PathTarget::Node(sos)) = tree.resolve_path("jpeg/sos[0]") else { panic!("sos[0]") };
        let u_start = tree.node(sos).unwrap().span.start;
        let u_end = tree.node(root.children[6]).unwrap().span.checked_end().unwrap();
        let eoi_start = tree.node(root.children[10]).unwrap().span.start;
        // Move unit 0 between scan 1 and EOI (post-removal index 8).
        let out = apply(&mut ed, &MutationOp::ReorderNode { target: "jpeg/sos[0]".into(), to: 8 }).unwrap();
        assert!(out.seq > 0);
        let mut expected = before[..u_start as usize].to_vec();
        expected.extend_from_slice(&before[u_end as usize..eoi_start as usize]);
        expected.extend_from_slice(&before[u_start as usize..u_end as usize]);
        expected.extend_from_slice(&before[eoi_start as usize..]);
        assert_eq!(ed.materialize().unwrap(), expected);
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed), seq(&["soi", "app0", "dqt", "sof2", "dht", "dht", "sos", "entropy_coded_data", "sos", "entropy_coded_data", "eoi"]));
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), before);
        // Identity move is a logged no-op.
        let mut ed = editor_for(&jpeg_progressive());
        ed.set_mode(ValidityMode::Preserve);
        let log_len = ed.log().len();
        let out = apply(&mut ed, &MutationOp::ReorderNode { target: "jpeg/sos[0]".into(), to: 5 }).unwrap();
        assert_eq!(out.seq, 0);
        assert_eq!(ed.log().len(), log_len);
        assert_eq!(ed.materialize().unwrap(), before);
        // Structural mode moves the SOS alone (scan orphaned -> desync).
        let mut ed = editor_for(&jpeg_progressive());
        ed.set_mode(ValidityMode::Structural);
        apply(&mut ed, &MutationOp::DeleteNode { target: "jpeg/sos[0]".into() }).unwrap();
        let out = reparse(&mut ed);
        assert!(codes(&out).contains(&"jpeg.desync".to_string()));
    }

    #[test]
    fn insert_sos_requires_scan() {
        let mut ed = editor_for(&jpeg_baseline());
        ed.set_mode(ValidityMode::Preserve);
        let mut unit = sos3(0, 63, 0, 0);
        unit.extend_from_slice(&scan_bytes());
        apply(&mut ed, &MutationOp::InsertNode { parent: "jpeg".into(), index: 8, label: "sos".into(), bytes: unit }).unwrap();
        let out = reparse(&mut ed);
        no_errors(&out);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "sos").count(), 2);
        assert_eq!(labels(&mut ed).iter().filter(|l| *l == "entropy_coded_data").count(), 2);
        let before = ed.materialize().unwrap();
        let err = apply(&mut ed, &MutationOp::InsertNode { parent: "jpeg".into(), index: 8, label: "sos".into(), bytes: sos3(0, 63, 0, 0) }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
        assert_eq!(ed.materialize().unwrap(), before);
    }

    #[test]
    fn check_order_direct() {
        let base = ["soi", "app0", "dqt", "sof0", "dht", "dht", "sos", "entropy_coded_data", "eoi"];
        assert!(check_order(&seq(&base)).is_empty());
        assert!(check_order(&seq(&["soi", "app0", "dqt", "sof2", "dht", "sos", "entropy_coded_data", "dht", "sos", "entropy_coded_data", "eoi"])).is_empty());
        assert!(check_order(&seq(&["soi", "app0", "dqt", "sof0", "dri", "dht", "sos", "entropy_coded_data", "dnl", "eoi"])).is_empty());
        assert!(check_order(&seq(&["soi", "dhp", "exp", "dac", "eoi"])).is_empty());
        assert!(check_order(&seq(&["soi", "sof0", "sos", "entropy_coded_data", "eoi", "trailing"])).is_empty());
        assert!(!check_order(&seq(&[])).is_empty());
        assert!(!check_order(&seq(&["app0", "soi", "sof0", "sos", "entropy_coded_data", "eoi"])).is_empty());
        assert!(!check_order(&seq(&["soi", "sof0", "sos", "entropy_coded_data"])).is_empty()); // no EOI
        assert!(!check_order(&seq(&["soi", "sof0", "sos", "entropy_coded_data", "eoi", "com"])).is_empty());
        assert!(!check_order(&seq(&["soi", "sof0", "sos", "entropy_coded_data", "eoi", "trailing", "trailing"])).is_empty());
        assert!(!check_order(&seq(&["soi", "sof0", "sos", "eoi"])).is_empty()); // sos without scan
        assert!(!check_order(&seq(&["soi", "sof0", "entropy_coded_data", "eoi"])).is_empty()); // scan without sos
        assert!(!check_order(&seq(&["soi", "dqt", "sos", "entropy_coded_data", "eoi"])).is_empty()); // no frame header
        // Tables after the last scan are tolerated (trailing redefinitions).
        assert!(check_order(&seq(&["soi", "sof0", "sos", "entropy_coded_data", "dqt", "eoi"])).is_empty());
        assert!(!check_order(&seq(&["soi", "sof0", "dnl", "sos", "entropy_coded_data", "eoi"])).is_empty()); // dnl before scan
        assert!(!check_order(&seq(&["soi", "exp", "dhp", "eoi"])).is_empty()); // exp not after dhp
    }

    #[test]
    fn segment_length_export_policy() {
        let mut ed = editor_for(&jpeg_metadata()); // Raw default: stale length after resize
        set(&mut ed, "jpeg/com/data", FieldValue::Bytes(b"hi there world".to_vec()));
        let stale = ed.materialize().unwrap();
        // Raw default preserves the stored (stale) value.
        assert_eq!(JpegAdapter.serialize(&ed).unwrap(), stale);
        // Requested recalculation fixes the export copy only.
        ed.policies_mut().set("jpeg.segment_length", RecalcPolicy::Recalculate);
        let exported = JpegAdapter.serialize(&ed).unwrap();
        assert_ne!(exported, stale);
        assert_eq!(ed.materialize().unwrap(), stale); // document untouched
        let out = parse_jpeg(&exported, &Limits::default());
        no_errors(&out);
        assert_eq!(fieldval(&out, "jpeg/com/length"), FieldValue::U16(16));
        // Explicit writes the controlled value into every segment length.
        ed.policies_mut().set("jpeg.segment_length", RecalcPolicy::Explicit(999));
        let exported = JpegAdapter.serialize(&ed).unwrap();
        // app0 length at 4..6; com length right after its FF FE marker (tree span).
        let com_start = {
            let t = ed.tree().unwrap();
            let Some(PathTarget::Node(n)) = t.resolve_path("jpeg/com") else { panic!("com node") };
            t.node(n).unwrap().span.start as usize
        };
        assert_eq!(&exported[4..6], &999u16.to_be_bytes());
        assert_eq!(&exported[com_start + 2..com_start + 4], &999u16.to_be_bytes());
        // Out-of-range explicit values are a policy error, never a wrap.
        ed.policies_mut().set("jpeg.segment_length", RecalcPolicy::Explicit(70000));
        assert!(JpegAdapter.serialize(&ed).is_err());
        // Preserve mode recalculates by default; consistent doc exports equal.
        let mut ed = editor_for(&jpeg_metadata());
        ed.set_mode(ValidityMode::Preserve);
        set(&mut ed, "jpeg/com/data", FieldValue::Bytes(b"hi there world".to_vec()));
        assert_eq!(JpegAdapter.serialize(&ed).unwrap(), ed.materialize().unwrap());
        // No tree: pure materialization.
        let ed = Editor::new(Arc::from(jpeg_baseline()));
        assert_eq!(JpegAdapter.serialize(&ed).unwrap(), jpeg_baseline());
        // Malformed/truncated segments are skipped verbatim.
        let bytes = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00, 0x01, 0x02];
        let mut ed = editor_for(&bytes);
        ed.set_mode(ValidityMode::Preserve);
        assert_eq!(JpegAdapter.serialize(&ed).unwrap(), bytes);
    }

    #[test]
    fn no_tree_and_failed_ops_change_nothing() {
        let mut ed = Editor::new(Arc::from(jpeg_baseline()));
        let err = apply(&mut ed, &MutationOp::DeleteNode { target: "jpeg/dqt".into() }).unwrap_err();
        assert!(matches!(err, MutationError::NoTree), "{err:?}");
        let mut ed = editor_for(&jpeg_baseline());
        ed.set_mode(ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let log_len = ed.log().len();
        let err = apply(&mut ed, &MutationOp::ReorderNode { target: "jpeg/dqt".into(), to: 6 }).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
        assert_eq!(ed.materialize().unwrap(), before);
        assert_eq!(ed.log().len(), log_len);
    }
}
