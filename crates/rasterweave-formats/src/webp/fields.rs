//! WebP container field editing (F043; inventory W02–W07, W20–W23, W27).
//!
//! Typed `SetField` on every container field works through the generic
//! engine: the integer encoder honors the field's actual span width, so
//! the 3-byte uint24 minus-one fields (VP8X canvas, ANMF geometry/duration)
//! and the 1-byte bit fields (VP8X flags, ALPH header, ANMF blend/dispose)
//! need no adapter lowering. This module adds:
//!
//! - `validate_op`: Preserve-mode ordering gates for chunk insert/delete/
//!   duplicate/reorder (shared `order_issues` rules; Errors refuse, warnings
//!   never gate). The RIFF header must stay first; trailing data must stay
//!   last. Root-child indices count the `riff_header` node as child 0.
//! - `insert_chunk`/`delete_chunk`/`duplicate_chunk`/`reorder_chunk`:
//!   convenience wrappers; insert builds FourCC + u32 LE size + payload +
//!   odd-size pad byte.
//! - Payload-resize lowering: `SetField` with a `Bytes` value on a chunk's
//!   `data` payload node. In Preserve mode one transaction replaces the
//!   payload, rebuilds `chunk_size`, and inserts/removes the pad byte when
//!   parity changes; typed-header chunks (VP8X ≥ 10, ANIM ≥ 6) refuse to
//!   shrink below their header. Structural/Raw replace only the payload —
//!   stale sizes/pads are controlled inconsistencies, never silent repair.
//!
//! F044 adds the VP8L bitstream editing surface: `SetField` on the 14-bit
//! `width_minus_one`/`height_minus_one` runs is lowered to a read-modify-
//! write of just the touched header bytes (the generic Bits encoder is
//! single-byte only); `alpha_is_used`/`version` use the generic encoder.
//! Preserve mode refuses every other VP8L bitstream field edit (signature
//! must stay 0x2F, version 0; transform/Huffman/cache rewriting is not
//! structurally safe). `lz77` tail resizes reuse the payload lowering; when
//! the tail's first byte is shared with the prologue (start_bit % 8 != 0),
//! Preserve merges it with a masked Bits op instead of clobbering it.
//!
//! Dependent RIFF/chunk sizes are export-time policies (`policy.rs`, D021).

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, Node, NodeId, NodeKind, PathTarget, Span, StructureTree};
use rasterweave_core::validation::{Severity, ValidityMode};

use super::parse::{order_issues, parse_webp};

/// Labels of root children that are container chrome, not chunks.
const NON_CHUNK: &[&str] = &["riff_header", "trailing", "truncated"];

fn is_fourcc(label: &str) -> bool {
    label.len() == 4 && label.bytes().all(|c| (0x20..=0x7e).contains(&c))
}

fn root_labels(tree: &StructureTree) -> Vec<String> {
    tree.node(tree.root())
        .map(|r| r.children.iter().filter_map(|&c| tree.node(c).map(|n| n.label.clone())).collect())
        .unwrap_or_default()
}

/// Index of `target` among root children, if it resolves to a direct child.
fn root_child_index(tree: &StructureTree, target: &str) -> Option<usize> {
    let PathTarget::Node(nid) = tree.resolve_path(target)? else { return None };
    let node = tree.node(nid)?;
    if node.parent != Some(tree.root()) {
        return None;
    }
    tree.node(tree.root())?.children.iter().position(|&c| c == nid)
}

/// Validate a structural op against WebP ordering rules in `Preserve` mode.
/// `Ok(())` means allowed (the generic engine still checks its own
/// invariants). Non-structural ops and nested targets pass through.
pub fn validate_op(editor: &Editor, op: &MutationOp) -> Result<(), MutationError> {
    if editor.policies().mode != ValidityMode::Preserve {
        return Ok(());
    }
    let Some(tree) = editor.tree() else { return Ok(()) };
    let root_label = tree.node(tree.root()).map(|n| n.label.clone()).unwrap_or_default();
    let mut labels = root_labels(tree);
    let target_desc: String = match op {
        MutationOp::InsertNode { parent, index, label, .. } if *parent == root_label => {
            if *index > labels.len() || !is_fourcc(label) {
                return Ok(()); // generic engine reports index/shape errors
            }
            labels.insert(*index, label.clone());
            format!("{parent}/{label}")
        }
        MutationOp::DeleteNode { target } => {
            let Some(i) = root_child_index(tree, target) else { return Ok(()) };
            match labels[i].as_str() {
                "riff_header" => {
                    return Err(MutationError::OrderingViolation {
                        target: target.clone(),
                        rule: "the RIFF/WEBP header cannot be deleted in Preserve mode".into(),
                    })
                }
                l if NON_CHUNK.contains(&l) => return Ok(()), // trailing may go
                _ => {}
            }
            labels.remove(i);
            target.clone()
        }
        MutationOp::DuplicateNode { target } => {
            let Some(i) = root_child_index(tree, target) else { return Ok(()) };
            if labels[i] == "riff_header" {
                return Err(MutationError::OrderingViolation {
                    target: target.clone(),
                    rule: "the RIFF/WEBP header cannot be duplicated".into(),
                });
            }
            if NON_CHUNK.contains(&labels[i].as_str()) {
                return Ok(());
            }
            let dup = labels[i].clone();
            labels.insert(i + 1, dup);
            target.clone()
        }
        MutationOp::ReorderNode { target, to } => {
            let Some(i) = root_child_index(tree, target) else { return Ok(()) };
            if NON_CHUNK.contains(&labels[i].as_str()) {
                return Err(MutationError::OrderingViolation {
                    target: target.clone(),
                    rule: "the RIFF header must stay first and trailing data must stay last".into(),
                });
            }
            if *to >= labels.len() {
                return Ok(()); // generic engine reports the index error
            }
            let moved = labels.remove(i);
            labels.insert(*to, moved);
            target.clone()
        }
        MutationOp::SetField { target, value } => {
            vp8l_field_gate(tree, target, value)?;
            return vp8_field_gate(tree, target, value);
        }
        _ => return Ok(()),
    };
    let types: Vec<String> = labels.into_iter().filter(|l| is_fourcc(l)).collect();
    if let Some(violation) = order_issues(&types).into_iter().find(|i| i.severity == Severity::Error) {
        return Err(MutationError::OrderingViolation { target: target_desc, rule: violation.message });
    }
    Ok(())
}

/// Insert a well-formed chunk at root-child `index` (child 0 is the
/// `riff_header` node; chunk *k* sits at child *k+1* in an intact file).
/// Builds FourCC + u32 LE size + payload + zero pad when the payload is odd;
/// in Preserve mode the declared RIFF size is rebuilt in the same
/// transaction, elsewhere it stays an export-time policy (`webp.riff_size`).
pub fn insert_chunk(editor: &mut Editor, index: usize, fourcc: &[u8; 4], payload: &[u8]) -> Result<OpOutcome, MutationError> {
    let size = u32::try_from(payload.len()).map_err(|_| MutationError::ValueOutOfRange {
        target: "webp/insert_chunk".into(),
        value: payload.len() as u64,
        max: u64::from(u32::MAX),
    })?;
    let mut bytes = fourcc.to_vec();
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        bytes.push(0);
    }
    let label = String::from_utf8_lossy(fourcc).into_owned();
    let parent = editor.tree().and_then(|t| t.node(t.root()).map(|n| n.label.clone())).unwrap_or_else(|| "webp".into());
    let op = MutationOp::InsertNode { parent, index, label, bytes };
    validate_op(editor, &op)?;
    apply_structural(editor, &op)
}

/// Delete a chunk's bytes (node collapses; re-parse to refresh).
pub fn delete_chunk(editor: &mut Editor, target: &str) -> Result<OpOutcome, MutationError> {
    let op = MutationOp::DeleteNode { target: target.into() };
    validate_op(editor, &op)?;
    apply_structural(editor, &op)
}

/// Duplicate a chunk immediately after itself.
pub fn duplicate_chunk(editor: &mut Editor, target: &str) -> Result<OpOutcome, MutationError> {
    let op = MutationOp::DuplicateNode { target: target.into() };
    validate_op(editor, &op)?;
    apply_structural(editor, &op)
}

/// Move a chunk to root-child index `to`.
pub fn reorder_chunk(editor: &mut Editor, target: &str, to: usize) -> Result<OpOutcome, MutationError> {
    let op = MutationOp::ReorderNode { target: target.into(), to };
    validate_op(editor, &op)?;
    apply_structural(editor, &op)
}

/// Re-parse after byte-level edits and install fresh spans (D015).
fn resync(editor: &mut Editor) -> Result<(), MutationError> {
    let fresh = editor.materialize()?;
    let parsed = parse_webp(&fresh, &Limits::default());
    editor.set_tree(parsed.tree);
    Ok(())
}

/// End of the RIFF body implied by the tree (last non-trailing root child).
fn body_end(tree: &StructureTree) -> u64 {
    let mut end = 12u64;
    if let Some(root) = tree.node(tree.root()) {
        for &cid in &root.children {
            let Some(n) = tree.node(cid) else { continue };
            if n.flags.trailing || n.label == "trailing" {
                continue;
            }
            if let Some(e) = n.span.checked_end() {
                end = end.max(e);
            }
        }
    }
    end
}

/// Span of the declared RIFF body size (header bytes 4..8).
fn riff_size_field(tree: &StructureTree) -> Option<Span> {
    let root = tree.node(tree.root())?;
    for &cid in &root.children {
        let Some(n) = tree.node(cid) else { continue };
        if let Some(f) = n.fields.iter().find(|f| f.name == "riff_size" && f.span.len == 4) {
            return Some(f.span);
        }
    }
    None
}

/// `RawReplace` that keeps the declared RIFF size in step with a byte edit of
/// `delta` bytes at `pos`. Edits inside trailing data change no body size.
fn riff_fixup(tree: &StructureTree, pos: u64, delta: i64) -> Option<MutationOp> {
    if delta == 0 {
        return None;
    }
    let field = riff_size_field(tree)?;
    let end = body_end(tree);
    if pos > end {
        return None;
    }
    let base = i64::try_from(end).ok()?;
    let new_end = u64::try_from(base.checked_add(delta)?).ok()?;
    if new_end < 12 || new_end > 8 + u64::from(u32::MAX) {
        return None;
    }
    Some(MutationOp::RawReplace {
        range: field,
        bytes: u32::try_from(new_end - 8).ok()?.to_le_bytes().to_vec(),
    })
}

/// Where a structural op edits and how many bytes it adds (negative =
/// removes); mirrors the generic engine's own position rules.
fn edit_point(tree: &StructureTree, op: &MutationOp) -> Option<(NodeId, u64, i64)> {
    match op {
        MutationOp::InsertNode { parent, index, bytes, .. } => {
            let PathTarget::Node(pid) = tree.resolve_path(parent)? else { return None };
            let p = tree.node(pid)?;
            let pos = match p.children.get(*index).and_then(|&c| tree.node(c)) {
                Some(child) => child.span.start,
                None => p
                    .children
                    .last()
                    .and_then(|&c| tree.node(c))
                    .map(|n| n.span.checked_end().unwrap_or(n.span.start))
                    .unwrap_or(p.span.start),
            };
            Some((pid, pos, i64::try_from(bytes.len()).ok()?))
        }
        MutationOp::DeleteNode { target } => {
            let PathTarget::Node(nid) = tree.resolve_path(target)? else { return None };
            let n = tree.node(nid)?;
            Some((n.parent?, n.span.start, -i64::try_from(n.span.len).ok()?))
        }
        MutationOp::DuplicateNode { target } => {
            let PathTarget::Node(nid) = tree.resolve_path(target)? else { return None };
            let n = tree.node(nid)?;
            Some((n.parent?, n.span.checked_end()?, i64::try_from(n.span.len).ok()?))
        }
        _ => None,
    }
}

/// Size rebuilds that keep a structural edit parseable: every enclosing
/// chunk's `chunk_size` plus the RIFF body size, computed from the PRE-edit
/// spans. Required in-transaction because the declared RIFF size bounds the
/// next parse: a stale (too small) size would truncate the inserted bytes
/// and hide them from the export-time policies.
fn size_fixups(tree: &StructureTree, op: &MutationOp) -> Vec<MutationOp> {
    let Some((anchor, pos, delta)) = edit_point(tree, op) else { return Vec::new() };
    let mut ops = Vec::new();
    let mut cur = Some(anchor);
    while let Some(nid) = cur {
        let Some(n) = tree.node(nid) else { break };
        cur = n.parent;
        if n.kind != NodeKind::Structure {
            continue;
        }
        let Some(f) = n.fields.iter().find(|f| f.name == "chunk_size" && f.span.len == 4) else {
            continue;
        };
        let pad = u64::from(n.fields.iter().any(|f| f.name == "pad"));
        let Ok(base) = i64::try_from(n.span.len) else { continue };
        let Some(grown) = base.checked_add(delta) else { continue };
        let Ok(new_len) = u64::try_from(grown) else { continue };
        let Some(payload) = new_len.checked_sub(8 + pad) else { continue };
        let Ok(value) = u32::try_from(payload) else { continue };
        ops.push(MutationOp::RawReplace { range: f.span, bytes: value.to_le_bytes().to_vec() });
    }
    if let Some(op) = riff_fixup(tree, pos, delta) {
        ops.push(op);
    }
    ops
}

/// Apply a structural op plus its size fixups as ONE transaction (Preserve
/// maintains the declared sizes; Structural/Raw leave them stale on purpose).
fn apply_structural(editor: &mut Editor, op: &MutationOp) -> Result<OpOutcome, MutationError> {
    let fixups = if editor.policies().mode == ValidityMode::Preserve {
        editor.tree().map(|t| size_fixups(t, op)).unwrap_or_default()
    } else {
        Vec::new()
    };
    if fixups.is_empty() {
        // Structural/Raw (or length-neutral edits): the generic engine only;
        // the tree keeps the pre-edit spans so export-time policies still see
        // the inserted bytes (D021).
        return editor.apply(op);
    }
    let mut ops = Vec::with_capacity(fixups.len() + 1);
    ops.push(op.clone());
    ops.extend(fixups);
    let out = editor.apply_many(&ops)?.remove(0);
    resync(editor)?;
    Ok(out)
}

/// Minimum payload size a chunk must keep in Preserve mode so its typed
/// header fields stay inside the payload. ALPH's `data` node excludes the
/// 1-byte header; ANMF frame data excludes the 16-byte frame header.
/// VP8 keyframes keep the 10-byte uncompressed header; interframes only
/// the 3-byte frame tag (F045).
fn preserve_min_payload(chunk: &Node) -> u64 {
    match chunk.label.as_str() {
        "VP8X" => 10,
        "ANIM" => 6,
        "VP8 " => {
            let keyframe = chunk.fields.iter().find(|f| f.name == "frame_type")
                .and_then(|f| f.value.as_u64()) == Some(0);
            if keyframe { 10 } else { 3 }
        }
        _ => 0,
    }
}

/// Lower `SetField{Bytes}` on a chunk `data` payload node. `Ok(None)` =
/// not a payload edit; the caller continues with normal dispatch.
fn payload_edit(editor: &mut Editor, target: &str, data: &[u8]) -> Result<Option<OpOutcome>, MutationError> {
    let Some(tree) = editor.tree() else { return Ok(None) };
    let Some(PathTarget::Node(nid)) = tree.resolve_path(target) else { return Ok(None) };
    let Some(node) = tree.node(nid) else { return Ok(None) };
    if node.kind != NodeKind::Payload || !matches!(node.label.as_str(), "data" | "lz77") {
        return Ok(None);
    }
    // Walk UP through Structure ancestors to the nearest enclosing chunk
    // (a node carrying a 4-byte `chunk_size` field). VP8 partition data is
    // nested under partition[i], not directly under the VP8 chunk (F045).
    let mut cur = node.parent;
    let mut enclosing = None;
    while let Some(id) = cur {
        let Some(n) = tree.node(id) else { break };
        if n.kind != NodeKind::Structure || n.flags.malformed {
            break;
        }
        if let Some(ci) = n.fields.iter().position(|f| f.name == "chunk_size" && f.span.len == 4) {
            enclosing = Some((id, ci));
            break;
        }
        cur = n.parent;
    }
    let Some((pid, ci)) = enclosing else { return Ok(None) };
    let Some(chunk) = tree.node(pid) else { return Ok(None) };
    let Some(size_path) = tree.field_path(pid, ci) else { return Ok(None) };
    let payload = node.span;
    let pad_present = chunk.fields.iter().any(|f| f.name == "pad");
    let new_len = data.len() as u64;
    // The payload node may exclude a typed prefix (ALPH: 1 byte; VP8L
    // `lz77`: the whole header/transform/Huffman prologue).
    // chunk_size covers the WHOLE chunk payload, prefix included.
    let chunk_payload_len = chunk.span.len.checked_sub(8 + u64::from(pad_present))
        .ok_or(MutationError::Overflow { what: "webp chunk payload length" })?;
    let prefix = chunk_payload_len.checked_sub(payload.len)
        .ok_or(MutationError::Overflow { what: "webp payload prefix" })?;
    let new_total = new_len.checked_add(prefix).ok_or(MutationError::Overflow { what: "webp new payload length" })?;

    if editor.policies().mode != ValidityMode::Preserve {
        // Structural/Raw: replace only the payload bytes; stale chunk_size
        // and pad are controlled inconsistencies, reported by validation.
        let out = editor.apply(&MutationOp::RawReplace { range: payload, bytes: data.to_vec() })?;
        resync(editor)?;
        return Ok(Some(out));
    }

    if new_total < preserve_min_payload(chunk) {
        return Err(MutationError::UnsupportedValue {
            target: target.into(),
            what: "payload would shrink below the chunk's typed header in Preserve mode",
        });
    }
    let size32 = u32::try_from(new_total).map_err(|_| MutationError::ValueOutOfRange {
        target: target.into(),
        value: new_total,
        max: u64::from(u32::MAX),
    })?;
    // One transaction: payload replace, chunk_size rebuild, parity pad.
    // The pad position is computed in POST-replace coordinates; chunk_size
    // lies before the payload so its span is unaffected by the shift.
    let pad_at = payload.start.checked_add(new_len).ok_or(MutationError::Overflow { what: "webp pad position" })?;
    // F044 (D047): the byte-rounded `lz77` span can SHARE its first byte
    // with the transform/Huffman prologue (start_bit % 8 != 0). Preserve
    // keeps the prologue's low bits: a masked Bits op writes the first
    // byte, and only the remaining bytes are replaced wholesale.
    let shared_bits = if node.label == "lz77" {
        let start_bit = node.fields.iter().find(|f| f.name == "start_bit")
            .and_then(|f| match &f.value { FieldValue::U64(v) => Some(*v), _ => None })
            .unwrap_or(0);
        (start_bit % 8) as u32
    } else {
        0
    };
    let mut ops = Vec::new();
    if shared_bits != 0 {
        if data.is_empty() {
            return Err(MutationError::UnsupportedValue {
                target: target.into(),
                what: "lz77 tail shares its first byte with the bitstream prologue; it cannot be removed entirely in Preserve mode",
            });
        }
        let rest_start = payload.start.checked_add(1).ok_or(MutationError::Overflow { what: "webp lz77 tail start" })?;
        let rest_len = payload.len.checked_sub(1).ok_or(MutationError::Overflow { what: "webp lz77 tail length" })?;
        ops.push(MutationOp::Bits { at: payload.start, mask: !((1u8 << shared_bits) - 1), value: data[0] });
        if rest_len > 0 || data.len() > 1 {
            ops.push(MutationOp::RawReplace { range: Span::new(rest_start, rest_len), bytes: data[1..].to_vec() });
        }
    } else {
        ops.push(MutationOp::RawReplace { range: payload, bytes: data.to_vec() });
    }
    ops.push(MutationOp::SetField { target: size_path, value: FieldValue::U32(size32) });
    let want_pad = new_total % 2 == 1;
    if want_pad && !pad_present {
        ops.push(MutationOp::RawInsert { at: pad_at, bytes: vec![0] });
    } else if !want_pad && pad_present {
        ops.push(MutationOp::RawDelete { range: Span::new(pad_at, 1) });
    }
    // The chunk's total length change also moves the RIFF body end; a stale
    // declared size would truncate the re-parse (see `size_fixups`).
    let new_total_chunk = new_total + u64::from(want_pad);
    let old_total_chunk = chunk_payload_len + u64::from(pad_present);
    if let (Ok(a), Ok(b)) = (i64::try_from(new_total_chunk), i64::try_from(old_total_chunk)) {
        if let Some(op) = riff_fixup(tree, payload.start, a - b) {
            ops.push(op);
        }
    }
    let mut outcomes = editor.apply_many(&ops)?;
    let out = outcomes.pop().ok_or(MutationError::UnsupportedValue { target: "webp".into(), what: "no payload ops applied" })?;
    resync(editor)?;
    Ok(Some(out))
}

/// Preserve-mode gate for VP8L bitstream fields (F044). Only the dims,
/// `alpha_is_used` and `version` are structurally safe; the signature must
/// stay 0x2F and the version 0; transform/Huffman/cache/entropy-image
/// fields are read-only interpretations until a later feature.
fn vp8l_field_gate(tree: &StructureTree, target: &str, value: &FieldValue) -> Result<(), MutationError> {
    let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(target) else { return Ok(()) };
    let Some(node) = tree.node(nid) else { return Ok(()) };
    let Some(field) = node.fields.get(fi) else { return Ok(()) };
    let mut cur = Some(nid);
    let mut chunk = None;
    while let Some(id) = cur {
        let Some(n) = tree.node(id) else { break };
        if n.label == "VP8L" && n.kind == NodeKind::Structure {
            chunk = Some(id);
            break;
        }
        cur = n.parent;
    }
    let Some(chunk_id) = chunk else { return Ok(()) };
    let refuse = |what: &'static str| MutationError::UnsupportedValue { target: target.into(), what };
    if nid != chunk_id {
        return Err(refuse("VP8L transform/Huffman rewriting is not structurally safe (F044)"));
    }
    match field.name.as_str() {
        "width_minus_one" | "height_minus_one" | "alpha_is_used" => Ok(()),
        "signature" if value.as_u64() == Some(0x2F) => Ok(()),
        "version" if value.as_u64() == Some(0) => Ok(()),
        "signature" => Err(refuse("the VP8L signature must stay 0x2F in Preserve mode")),
        "version" => Err(refuse("the VP8L version_number must stay 0 in Preserve mode")),
        _ => Err(refuse("this VP8L bitstream field is not structurally safe to edit (F044)")),
    }
}

/// Lower `SetField` on a VP8L 14-bit dimension: the LSB-first run crosses
/// bytes, which the generic single-byte Bits encoder cannot write. One
/// `RawReplace` of just the touched header bytes (read-modify-write keeps
/// the neighbouring dimension intact), then resync (D015).
fn vp8l_dims_edit(editor: &mut Editor, target: &str, value: &FieldValue) -> Result<Option<OpOutcome>, MutationError> {
    let (at, bit_lo, bit_hi, expected) = {
        let Some(tree) = editor.tree() else { return Ok(None) };
        let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(target) else { return Ok(None) };
        let Some(node) = tree.node(nid) else { return Ok(None) };
        if node.label != "VP8L" || node.kind != NodeKind::Structure || node.flags.malformed {
            return Ok(None);
        }
        let Some(field) = node.fields.get(fi) else { return Ok(None) };
        let (lo, hi) = match field.name.as_str() {
            "width_minus_one" => (8u32, 22u32),
            "height_minus_one" => (22, 36),
            _ => return Ok(None),
        };
        (node.span.start + 8, lo, hi, field.value.ty())
    };
    let raw = value.as_u64().ok_or(MutationError::ValueTypeMismatch { target: target.into(), expected, got: value.ty() })?;
    if raw > 0x3FFF {
        return Err(MutationError::ValueOutOfRange { target: target.into(), value: raw, max: 0x3FFF });
    }
    let header = editor.read_range(at, at + 5)?;
    let mut v = 0u64;
    for (i, b) in header.iter().enumerate() {
        v |= u64::from(*b) << (8 * i);
    }
    let mask = ((1u64 << (bit_hi - bit_lo)) - 1) << bit_lo;
    v = (v & !mask) | (raw << bit_lo);
    let bytes = v.to_le_bytes();
    let lo = (bit_lo / 8) as usize;
    let hi = bit_hi.div_ceil(8) as usize;
    let out = editor.apply(&MutationOp::RawReplace { range: Span::new(at + lo as u64, (hi - lo) as u64), bytes: bytes[lo..hi].to_vec() })?;
    resync(editor)?;
    Ok(Some(out))
}

/// Preserve-mode gate for VP8 lossy bitstream fields (F045). Raw frame-tag
/// and keyframe-header fields are structurally safe within their value
/// ranges; `frame_type` switches the whole layout and the start code is a
/// format constant. Bool-coded header fields are refused in EVERY mode by
/// `vp8_bool_field_refusal` before this gate runs.
fn vp8_field_gate(tree: &StructureTree, target: &str, value: &FieldValue) -> Result<(), MutationError> {
    let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(target) else { return Ok(()) };
    let Some(node) = tree.node(nid) else { return Ok(()) };
    let Some(field) = node.fields.get(fi) else { return Ok(()) };
    let mut cur = Some(nid);
    let mut chunk = None;
    while let Some(id) = cur {
        let Some(n) = tree.node(id) else { break };
        if n.label == "VP8 " && n.kind == NodeKind::Structure {
            chunk = Some(id);
            break;
        }
        cur = n.parent;
    }
    let Some(chunk_id) = chunk else { return Ok(()) };
    let refuse = |what: &'static str| MutationError::UnsupportedValue { target: target.into(), what };
    if nid != chunk_id {
        return Err(refuse("VP8 partition/header fields are read-only interpretations (F045); edit the partition payload raw"));
    }
    match field.name.as_str() {
        "frame_type" => Err(refuse("changing frame_type switches the whole VP8 layout (keyframe vs interframe)")),
        "start_code" if matches!(value, FieldValue::Bytes(b) if b.as_slice() == [0x9d, 0x01, 0x2a]) => Ok(()),
        "start_code" => Err(refuse("the VP8 keyframe start code must stay 9D 01 2A in Preserve mode")),
        "version" if value.as_u64().is_some_and(|v| v <= 3) => Ok(()),
        "version" => Err(refuse("the VP8 version must stay <= 3 in Preserve mode")),
        "show_frame" | "horizontal_scale" | "vertical_scale" | "first_partition_size" => Ok(()),
        "width" | "height" if value.as_u64().is_some_and(|v| v >= 1) => Ok(()),
        "width" | "height" => Err(refuse("VP8 dimensions must be >= 1 in Preserve mode")),
        n if n.starts_with("partition_size_") => Ok(()),
        _ => Err(refuse("this VP8 bitstream field is not structurally safe to edit (F045)")),
    }
}

/// Bool-coded VP8 header fields (F045) have no byte-addressable bit
/// positions: writing one means re-arithmetically coding the whole first
/// partition. Typed `SetField` on them is refused in EVERY mode (named
/// Unsupported, J31 precedent); raw ops on the partition payload remain
/// available in all modes.
fn vp8_bool_field_refusal(editor: &Editor, op: &MutationOp) -> Result<(), MutationError> {
    let MutationOp::SetField { target, .. } = op else { return Ok(()) };
    let Some(tree) = editor.tree() else { return Ok(()) };
    let Some(PathTarget::Field(nid, _)) = tree.resolve_path(target) else { return Ok(()) };
    let Some(node) = tree.node(nid) else { return Ok(()) };
    if node.label != "header" || node.kind != NodeKind::Structure {
        return Ok(());
    }
    let mut cur = node.parent;
    while let Some(id) = cur {
        let Some(n) = tree.node(id) else { break };
        if n.label == "VP8 " && n.kind == NodeKind::Structure {
            return Err(MutationError::UnsupportedValue {
                target: target.clone(),
                what: "VP8 header fields are bool-coded with no byte-addressable encoding; edit the partition payload raw",
            });
        }
        cur = n.parent;
    }
    Ok(())
}

/// Lower `SetField` on a VP8 keyframe dimension: the 14-bit LE run crosses
/// two bytes (scale lives in the top 2 bits), beyond the generic
/// single-byte Bits encoder (D047). Read-modify-write of just the two
/// touched payload bytes keeps the scale intact, then resync (D015).
fn vp8_dims_edit(editor: &mut Editor, target: &str, value: &FieldValue) -> Result<Option<OpOutcome>, MutationError> {
    let (at, expected) = {
        let Some(tree) = editor.tree() else { return Ok(None) };
        let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(target) else { return Ok(None) };
        let Some(node) = tree.node(nid) else { return Ok(None) };
        if node.label != "VP8 " || node.kind != NodeKind::Structure || node.flags.malformed {
            return Ok(None);
        }
        let Some(field) = node.fields.get(fi) else { return Ok(None) };
        let off = match field.name.as_str() {
            "width" => 6u64,
            "height" => 8,
            _ => return Ok(None),
        };
        (node.span.start + 8 + off, field.value.ty())
    };
    let raw = value.as_u64().ok_or(MutationError::ValueTypeMismatch { target: target.into(), expected, got: value.ty() })?;
    if raw > 0x3FFF {
        return Err(MutationError::ValueOutOfRange { target: target.into(), value: raw, max: 0x3FFF });
    }
    let pair = editor.read_range(at, at + 2)?;
    let old = u16::from_le_bytes([pair[0], pair[1]]);
    let v = (old & 0xC000) | raw as u16;
    let out = editor.apply(&MutationOp::RawReplace { range: Span::new(at, 2), bytes: v.to_le_bytes().to_vec() })?;
    resync(editor)?;
    Ok(Some(out))
}

/// Lower `SetField` on `first_partition_size`: the 19-bit run occupies the
/// top bits of the 3-byte frame tag; RMW keeps frame_type/version/
/// show_frame (the low 5 bits) intact. Cross-byte, so adapter lowering.
fn vp8_first_part_size_edit(editor: &mut Editor, target: &str, value: &FieldValue) -> Result<Option<OpOutcome>, MutationError> {
    let (at, expected) = {
        let Some(tree) = editor.tree() else { return Ok(None) };
        let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(target) else { return Ok(None) };
        let Some(node) = tree.node(nid) else { return Ok(None) };
        if node.label != "VP8 " || node.kind != NodeKind::Structure || node.flags.malformed {
            return Ok(None);
        }
        let Some(field) = node.fields.get(fi) else { return Ok(None) };
        if field.name != "first_partition_size" {
            return Ok(None);
        }
        (node.span.start + 8, field.value.ty())
    };
    let raw = value.as_u64().ok_or(MutationError::ValueTypeMismatch { target: target.into(), expected, got: value.ty() })?;
    if raw > 0x7FFFF {
        return Err(MutationError::ValueOutOfRange { target: target.into(), value: raw, max: 0x7FFFF });
    }
    let tag = editor.read_range(at, at + 3)?;
    let old = u32::from(tag[0]) | (u32::from(tag[1]) << 8) | (u32::from(tag[2]) << 16);
    let v = (old & 0x1F) | ((raw as u32) << 5);
    let out = editor.apply(&MutationOp::RawReplace { range: Span::new(at, 3), bytes: v.to_le_bytes()[..3].to_vec() })?;
    resync(editor)?;
    Ok(Some(out))
}

/// The adapter hook (F043/F045): all-mode bool-field refusal, then
/// payload-resize lowering, then ordering validation and cross-byte field
/// lowering; Preserve-mode container structural edits are applied with
/// their size fixups here, everything else is left to the generic engine
/// (`Ok(None)`).
pub(crate) fn apply_hook(editor: &mut Editor, op: &MutationOp) -> Result<Option<OpOutcome>, MutationError> {
    vp8_bool_field_refusal(editor, op)?;
    if let MutationOp::SetField { target, value: FieldValue::Bytes(data) } = op {
        if let Some(out) = payload_edit(editor, target, data)? {
            return Ok(Some(out));
        }
    }
    validate_op(editor, op)?;
    if let MutationOp::SetField { target, value } = op {
        if let Some(out) = vp8l_dims_edit(editor, target, value)? {
            return Ok(Some(out));
        }
        if let Some(out) = vp8_dims_edit(editor, target, value)? {
            return Ok(Some(out));
        }
        if let Some(out) = vp8_first_part_size_edit(editor, target, value)? {
            return Ok(Some(out));
        }
    }
    if editor.policies().mode == ValidityMode::Preserve
        && matches!(
            op,
            MutationOp::InsertNode { .. }
                | MutationOp::DeleteNode { .. }
                | MutationOp::DuplicateNode { .. }
                | MutationOp::ReorderNode { .. }
        )
    {
        return Ok(Some(apply_structural(editor, op)?));
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webp::fixture::{animated, chunk, extended_still, riff, simple_lossless, simple_lossy, vp8_data, vp8_data_multipart, vp8l_data, vp8l_transforms, with_unknown_and_trailing};
    use crate::webp::parse::WebpAdapter;
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::validation::{RecalcPolicy, ValidationStatus};
    use std::sync::Arc;

    fn editor_for(bytes: &[u8], mode: ValidityMode) -> Editor {
        let parsed = parse_webp(bytes, &Limits::default());
        let mut ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree);
        ed.set_mode(mode);
        ed
    }

    /// Dispatch through the adapter exactly like the CLI does.
    fn apply(ed: &mut Editor, op: &MutationOp) -> Result<OpOutcome, MutationError> {
        match WebpAdapter.apply(ed, op)? {
            Some(o) => Ok(o),
            None => ed.apply(op),
        }
    }

    fn reparse(ed: &mut Editor) -> rasterweave_core::adapter::ParseOutcome {
        let bytes = ed.materialize().unwrap();
        let out = parse_webp(&bytes, &Limits::default());
        ed.set_tree(out.tree.clone());
        out
    }

    fn field_u64(ed: &Editor, path: &str) -> u64 {
        let tree = ed.tree().unwrap();
        let PathTarget::Field(n, fi) = tree.resolve_path(path).unwrap() else { panic!("field {path}") };
        tree.node(n).unwrap().fields[fi].value.as_u64().unwrap()
    }

    #[test]
    fn typed_set_uint24_canvas() {
        let mut ed = editor_for(&extended_still(), ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8X[0]/canvas_width_minus_one".into(), value: FieldValue::U32(300) }).unwrap();
        let bytes = ed.materialize().unwrap();
        assert_eq!(&bytes[24..27], &300u32.to_le_bytes()[..3]);
        let out = reparse(&mut ed);
        assert_eq!(field_u64(&ed, "webp/VP8X[0]/canvas_width_minus_one"), 300);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn typed_set_bits_u16_and_anmf_uint24() {
        let mut ed = editor_for(&animated(), ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/ANIM[0]/loop_count".into(), value: FieldValue::U16(5) }).unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/ANMF[1]/duration".into(), value: FieldValue::U32(250) }).unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8X[0]/alpha".into(), value: FieldValue::Bits { raw: 1, width: 1 } }).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(field_u64(&ed, "webp/ANIM[0]/loop_count"), 5);
        assert_eq!(field_u64(&ed, "webp/ANMF[1]/duration"), 250);
        assert_eq!(field_u64(&ed, "webp/VP8X[0]/alpha"), 1);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn uint24_out_of_range_is_explicit() {
        let mut ed = editor_for(&extended_still(), ValidityMode::Preserve);
        let err = apply(&mut ed, &MutationOp::SetField { target: "webp/VP8X[0]/canvas_width_minus_one".into(), value: FieldValue::U32(1 << 24) }).unwrap_err();
        assert!(matches!(err, MutationError::ValueOutOfRange { .. }), "{err:?}");
    }

    #[test]
    fn insert_chunk_builds_size_and_pad() {
        let mut ed = editor_for(&simple_lossless(), ValidityMode::Preserve);
        insert_chunk(&mut ed, 2, b"EXIF", b"II*\0exif").unwrap();
        // Odd payload gets a pad byte; declared RIFF size is export policy.
        insert_chunk(&mut ed, 3, b"JUNK", &[1, 2, 3]).unwrap();
        let bytes = WebpAdapter.serialize(&ed).unwrap();
        let out = parse_webp(&bytes, &Limits::default());
        // Unknown chunks are flagged, not issues (F042): no trailing here.
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        assert!(out.tree.resolve_path("webp/EXIF[0]").is_some());
        let PathTarget::Node(j) = out.tree.resolve_path("webp/JUNK[0]").unwrap() else { panic!("JUNK") };
        assert!(out.tree.node(j).unwrap().flags.unknown);
        assert!(out.tree.node(j).unwrap().fields.iter().any(|f| f.name == "pad"));
        assert_eq!(bytes.len(), simple_lossless().len() + 8 + 8 + 8 + 3 + 1);
    }

    #[test]
    fn preserve_ordering_gates() {
        let mut ed = editor_for(&simple_lossy(), ValidityMode::Preserve);
        // Second bitstream type at top level: refused.
        let err = insert_chunk(&mut ed, 2, b"VP8L", &vp8l_data()).unwrap_err();
        assert!(matches!(err, MutationError::OrderingViolation { .. }), "{err:?}");
        // VP8X before the bitstream is legal.
        insert_chunk(&mut ed, 1, b"VP8X", &[0b0001_0000, 0, 0, 0, 1, 0, 0, 1, 0, 0]).unwrap();
        let mut ed = editor_for(&animated(), ValidityMode::Preserve);
        assert!(matches!(duplicate_chunk(&mut ed, "webp/ANIM[0]").unwrap_err(), MutationError::OrderingViolation { .. }));
        let mut ed = editor_for(&extended_still(), ValidityMode::Preserve);
        assert!(matches!(reorder_chunk(&mut ed, "webp/VP8X[0]", 3).unwrap_err(), MutationError::OrderingViolation { .. }));
        assert!(matches!(delete_chunk(&mut ed, "webp/riff_header[0]").unwrap_err(), MutationError::OrderingViolation { .. }));
        // Deleting metadata is fine.
        delete_chunk(&mut ed, "webp/EXIF[0]").unwrap();
    }

    #[test]
    fn raw_mode_bypasses_gate_but_reports() {
        let mut ed = editor_for(&simple_lossy(), ValidityMode::Raw);
        insert_chunk(&mut ed, 2, b"VP8L", &vp8l_data()).unwrap();
        // With the stale declared size the new chunk lands in trailing;
        // recalc riff_size (per-class override) so the walk sees both.
        ed.policies_mut().set("webp.riff_size", RecalcPolicy::Recalculate);
        let bytes = WebpAdapter.serialize(&ed).unwrap();
        let out = parse_webp(&bytes, &Limits::default());
        assert!(out.issues.iter().any(|i| i.code == "webp.order" && i.severity == Severity::Error));
    }

    #[test]
    fn payload_resize_even_to_odd_adds_pad() {
        let mut ed = editor_for(&simple_lossless(), ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/data".into(), value: FieldValue::Bytes(vec![0x2f, 1, 0, 0, 0, 0x88, 0x88]) }).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/chunk_size"), 7);
        let PathTarget::Node(n) = out.tree.resolve_path("webp/VP8L[0]").unwrap() else { panic!("chunk") };
        assert!(out.tree.node(n).unwrap().fields.iter().any(|f| f.name == "pad"));
        // 8 payload bytes -> 7 + 1 pad: total length and RIFF size unchanged.
        assert_eq!(ed.materialize().unwrap().len(), before.len());
        // F044: the arbitrary 7-byte payload is not a valid VP8L stream (a
        // complete one needs >= 8 bytes); container mechanics are the subject,
        // so only webp.vp8l.* errors are tolerated here (D047).
        assert!(out.issues.iter().all(|i| i.severity != Severity::Error || i.code.starts_with("webp.vp8l.")), "{:?}", out.issues);
    }

    #[test]
    fn payload_resize_odd_to_even_removes_pad_and_recalcs_riff() {
        let mut ed = editor_for(&extended_still(), ValidityMode::Preserve);
        // ALPH payload = 1 header byte + 4 data bytes (odd, pad present).
        apply(&mut ed, &MutationOp::SetField { target: "webp/ALPH[0]/data".into(), value: FieldValue::Bytes(vec![0x11, 0x22, 0x33]) }).unwrap();
        assert_eq!(field_u64(&ed, "webp/ALPH[0]/chunk_size"), 4);
        let out = reparse(&mut ed);
        // The RIFF size moves in-transaction (a stale smaller size would
        // truncate the very next parse — D045).
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        let bytes = WebpAdapter.serialize(&ed).unwrap();
        let out2 = parse_webp(&bytes, &Limits::default());
        assert_eq!(out2.status(), ValidationStatus::Valid, "{:?}", out2.issues);
        let PathTarget::Node(n) = out2.tree.resolve_path("webp/ALPH[0]").unwrap() else { panic!("ALPH") };
        assert!(!out2.tree.node(n).unwrap().fields.iter().any(|f| f.name == "pad"));
    }

    #[test]
    fn payload_resize_structural_keeps_stale_size_and_pad() {
        let mut ed = editor_for(&extended_still(), ValidityMode::Structural);
        let before = ed.materialize().unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/ALPH[0]/data".into(), value: FieldValue::Bytes(vec![0x11, 0x22, 0x33]) }).unwrap();
        let after = ed.materialize().unwrap();
        assert_eq!(after.len(), before.len() - 1); // payload shrinks; pad stays
        // chunk_size field bytes (offset 34..38) untouched: still 5.
        assert_eq!(u32::from_le_bytes(after[34..38].try_into().unwrap()), 5);
        // Export in Structural mode applies no fixups.
        assert_eq!(WebpAdapter.serialize(&ed).unwrap(), after);
    }

    #[test]
    fn vp8x_payload_cannot_shrink_below_header_in_preserve() {
        let mut ed = editor_for(&extended_still(), ValidityMode::Preserve);
        let err = apply(&mut ed, &MutationOp::SetField { target: "webp/VP8X[0]/data".into(), value: FieldValue::Bytes(vec![0; 5]) }).unwrap_err();
        assert!(matches!(err, MutationError::UnsupportedValue { .. }), "{err:?}");
        // Structural allows the controlled inconsistency.
        let mut ed = editor_for(&extended_still(), ValidityMode::Structural);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8X[0]/data".into(), value: FieldValue::Bytes(vec![0; 5]) }).unwrap();
    }

    #[test]
    fn export_policies_recalc_explicit_and_trailing() {
        // Preserve recalc keeps trailing bytes OUTSIDE the declared body.
        let bytes = with_unknown_and_trailing();
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        let out = WebpAdapter.serialize(&ed).unwrap();
        assert_eq!(out, bytes); // already consistent: recalc writes same values
        // Explicit riff_size writes exactly the requested value.
        ed.policies_mut().set("webp.riff_size", RecalcPolicy::Explicit(999));
        let out = WebpAdapter.serialize(&ed).unwrap();
        assert_eq!(u32::from_le_bytes(out[4..8].try_into().unwrap()), 999);
        // Raw default: nothing is recalculated even when stale.
        let mut ed = editor_for(&bytes, ValidityMode::Raw);
        apply(&mut ed, &MutationOp::RawInsert { at: 12, bytes: vec![0; 4] }).unwrap();
        let raw_out = WebpAdapter.serialize(&ed).unwrap();
        assert_eq!(&raw_out[4..8], &bytes[4..8]);
    }

    #[test]
    fn structural_insert_updates_riff_size() {
        let mut ed = editor_for(&animated(), ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        // 6-byte EXIF payload (even): 14 bytes inserted between VP8X and ANIM.
        insert_chunk(&mut ed, 2, b"EXIF", b"II*\0xy").unwrap();
        let out = reparse(&mut ed);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        assert_eq!(field_u64(&ed, "webp/riff_header[0]/riff_size"), before.len() as u64 + 14 - 8);
        assert!(out.tree.resolve_path("webp/EXIF[0]").is_some());
    }

    #[test]
    fn structural_delete_updates_ancestors() {
        let mut ed = editor_for(&animated(), ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let PathTarget::Node(frame) = ed.tree().unwrap().resolve_path("webp/ANMF[0]/VP8L[0]").unwrap() else { panic!("frame chunk") };
        let frame_len = ed.tree().unwrap().node(frame).unwrap().span.len;
        delete_chunk(&mut ed, "webp/ANMF[0]/VP8L[0]").unwrap();
        let out = reparse(&mut ed);
        // The frame is left without a bitstream: a warning, never an error.
        assert!(!out.issues.iter().any(|i| i.severity == Severity::Error), "{:?}", out.issues);
        // The enclosing ANMF shrinks with its frame data; the RIFF body too.
        assert_eq!(field_u64(&ed, "webp/ANMF[0]/chunk_size"), 44 - frame_len);
        assert_eq!(field_u64(&ed, "webp/riff_header[0]/riff_size"), before.len() as u64 - frame_len - 8);
    }

    #[test]
    fn payload_growth_updates_riff_size() {
        let mut ed = editor_for(&simple_lossless(), ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let PathTarget::Node(p) = ed.tree().unwrap().resolve_path("webp/VP8L[0]/data").unwrap() else { panic!("data") };
        let old = ed.tree().unwrap().node(p).unwrap().span.len;
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/data".into(), value: FieldValue::Bytes(vec![0x2f; old as usize + 2]) }).unwrap();
        let out = reparse(&mut ed);
        // F044: vec![0x2f; n] is not a valid bitstream; the RIFF-size update
        // is this test's subject, so only webp.vp8l.* errors are tolerated (D047).
        assert!(out.issues.iter().all(|i| i.severity != Severity::Error || i.code.starts_with("webp.vp8l.")), "{:?}", out.issues);
        assert_eq!(field_u64(&ed, "webp/riff_header[0]/riff_size"), before.len() as u64 + 2 - 8);
    }

    #[test]
    fn structural_duplicate_and_reorder_stay_valid() {
        let mut ed = editor_for(&extended_still(), ValidityMode::Preserve);
        duplicate_chunk(&mut ed, "webp/EXIF[0]").unwrap();
        let out = reparse(&mut ed);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        assert!(out.tree.resolve_path("webp/EXIF[1]").is_some());
        reorder_chunk(&mut ed, "webp/EXIF[1]", 3).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn unmodified_preserve_roundtrip_is_byte_identical() {
        for bytes in [simple_lossy(), simple_lossless(), extended_still(), animated(), with_unknown_and_trailing()] {
            let ed = editor_for(&bytes, ValidityMode::Preserve);
            assert_eq!(WebpAdapter.serialize(&ed).unwrap(), bytes);
        }
    }

    #[test]
    fn anmf_frame_data_order_audits() {
        // ALPH after the bitstream inside a frame: error, bytes preserved.
        let mut fd = chunk(b"VP8L", &vp8l_data());
        fd.extend(chunk(b"ALPH", &[0, 1, 2]));
        let frame = super::super::fixture::anmf(0, 0, 2, 2, 40, 0, &fd);
        let bytes = riff(&chunk(b"ANMF", &frame));
        let out = parse_webp(&bytes, &Limits::default());
        assert!(out.issues.iter().any(|i| i.code == "webp.order" && i.message.contains("ALPH must precede")));
        // Two bitstreams in one frame: error.
        let mut fd = chunk(b"VP8L", &vp8l_data());
        fd.extend(chunk(b"VP8 ", &crate::webp::fixture::vp8_data()));
        let frame = super::super::fixture::anmf(0, 0, 2, 2, 40, 0, &fd);
        let out = parse_webp(&riff(&chunk(b"ANMF", &frame)), &Limits::default());
        assert!(out.issues.iter().any(|i| i.message.contains("more than one bitstream")));
    }

    #[test]
    fn vp8l_dims_set_changes_only_touched_bytes() {
        let bytes = simple_lossless();
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/width_minus_one".into(), value: FieldValue::U64(100) }).unwrap();
        let after = ed.materialize().unwrap();
        assert_eq!(after.len(), bytes.len());
        let diff: Vec<usize> = (0..bytes.len()).filter(|&i| bytes[i] != after[i]).collect();
        // width run = payload bytes 1..3 -> file offsets 21..23
        assert!(!diff.is_empty() && diff.iter().all(|&i| (21..23).contains(&i)), "{diff:?}");
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/width_minus_one"), 100);
        // height edit shares byte 22 but must keep the width intact
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/height_minus_one".into(), value: FieldValue::U64(0x3FFF) }).unwrap();
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/width_minus_one"), 100);
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/height_minus_one"), 0x3FFF);
        let out = reparse(&mut ed);
        assert!(out.issues.iter().all(|i| i.severity != Severity::Error), "{:?}", out.issues);
    }

    #[test]
    fn vp8l_alpha_and_version_use_generic_bits() {
        let bytes = simple_lossless();
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/alpha_is_used".into(), value: FieldValue::Bits { raw: 1, width: 1 } }).unwrap();
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/alpha_is_used"), 1);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/version".into(), value: FieldValue::Bits { raw: 0, width: 3 } }).unwrap();
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/width_minus_one"), 1);
    }

    #[test]
    fn vp8l_unsafe_fields_gated_in_preserve() {
        let bytes = simple_lossless();
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        assert!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/signature".into(), value: FieldValue::U8(0x2E) }).is_err());
        assert!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/version".into(), value: FieldValue::Bits { raw: 1, width: 3 } }).is_err());
        assert!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/color_cache_used".into(), value: FieldValue::Bits { raw: 1, width: 1 } }).is_err());
        assert!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/huffman[0]/green_num_symbols".into(), value: FieldValue::U64(2) }).is_err());
        assert!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/width_minus_one".into(), value: FieldValue::U64(0x4000) }).is_err());
        assert!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/width_minus_one".into(), value: FieldValue::Text("x".into()) }).is_err());
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn vp8l_structural_mode_allows_controlled_version() {
        let bytes = simple_lossless();
        let mut ed = editor_for(&bytes, ValidityMode::Structural);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/version".into(), value: FieldValue::Bits { raw: 1, width: 3 } }).unwrap();
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/version"), 1);
        let out = reparse(&mut ed);
        assert!(out.issues.iter().any(|i| i.code == "webp.vp8l.version"));
    }

    #[test]
    fn vp8l_lz77_resize_keeps_sizes_consistent() {
        let bytes = riff(&chunk(b"VP8L", &vp8l_transforms()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        let old = {
            let PathTarget::Node(n) = ed.tree().unwrap().resolve_path("webp/VP8L[0]/lz77").unwrap() else { panic!("lz77") };
            ed.tree().unwrap().node(n).unwrap().span.len
        };
        let tail = vec![0x5A; old as usize + 1];
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8L[0]/lz77".into(), value: FieldValue::Bytes(tail) }).unwrap();
        let payload_len = vp8l_transforms().len() as u64 + 1;
        assert_eq!(field_u64(&ed, "webp/VP8L[0]/chunk_size"), payload_len);
        let out = reparse(&mut ed);
        assert!(out.issues.iter().all(|i| i.severity != Severity::Error), "{:?}", out.issues);
        assert!(out.tree.resolve_path("webp/VP8L[0]/huffman[0]").is_some());
    }

    #[test]
    fn vp8_dims_set_changes_only_touched_bytes() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        // Scale first (generic single-byte Bits), then the cross-byte width:
        // the RMW must keep the scale bits in the shared second byte.
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/horizontal_scale".into(), value: FieldValue::U64(2) }).unwrap();
        let before = ed.materialize().unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/width".into(), value: FieldValue::U64(3) }).unwrap();
        let after = ed.materialize().unwrap();
        assert_eq!(after.len(), bytes.len());
        let diff: Vec<usize> = (0..before.len()).filter(|&i| before[i] != after[i]).collect();
        // width run = payload bytes 6..8 -> file offsets 26..28
        assert!(!diff.is_empty() && diff.iter().all(|&i| (26..28).contains(&i)), "{diff:?}");
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/width"), 3);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/horizontal_scale"), 2);
        let out = reparse(&mut ed);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn vp8_first_partition_size_set_keeps_low_tag_bits() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/first_partition_size".into(), value: FieldValue::U64(12) }).unwrap();
        let after = ed.materialize().unwrap();
        assert_eq!(after.len(), bytes.len());
        let diff: Vec<usize> = (0..bytes.len()).filter(|&i| bytes[i] != after[i]).collect();
        assert!(!diff.is_empty() && diff.iter().all(|&i| (20..23).contains(&i)), "{diff:?}");
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/first_partition_size"), 12);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/frame_type"), 0);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/show_frame"), 1);
        // The 4 bytes freed from partition 0 become coefficient data.
        let out = reparse(&mut ed);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn vp8_generic_tag_fields_and_uint24_partition_size() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/version".into(), value: FieldValue::U64(1) }).unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/show_frame".into(), value: FieldValue::U64(0) }).unwrap();
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/vertical_scale".into(), value: FieldValue::U64(1) }).unwrap();
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/version"), 1);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/show_frame"), 0);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/vertical_scale"), 1);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/frame_type"), 0);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/height"), 2);
        let bytes = riff(&chunk(b"VP8 ", &vp8_data_multipart()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/partition_size_1".into(), value: FieldValue::U64(5) }).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/partition_size_1"), 5);
        let PathTarget::Node(n) = out.tree.resolve_path("webp/VP8 [0]/partition[1]").unwrap() else { panic!("partition[1]") };
        assert_eq!(out.tree.node(n).unwrap().span.len, 5);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn vp8_preserve_refusals() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        assert!(matches!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/frame_type".into(), value: FieldValue::U64(1) }).unwrap_err(), MutationError::UnsupportedValue { .. }));
        assert!(matches!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/start_code".into(), value: FieldValue::Bytes(vec![1, 2, 3]) }).unwrap_err(), MutationError::UnsupportedValue { .. }));
        assert!(matches!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/width".into(), value: FieldValue::U64(0) }).unwrap_err(), MutationError::UnsupportedValue { .. }));
        assert!(matches!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/version".into(), value: FieldValue::U64(5) }).unwrap_err(), MutationError::UnsupportedValue { .. }));
        // Whole-payload shrink below the 10-byte keyframe header: refused.
        assert!(matches!(apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/data".into(), value: FieldValue::Bytes(vec![0; 9]) }).unwrap_err(), MutationError::UnsupportedValue { .. }));
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn vp8_bool_fields_refused_in_every_mode() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data()));
        let h = "webp/VP8 [0]/partition[0]/header/loop_filter_level";
        for mode in [ValidityMode::Preserve, ValidityMode::Structural, ValidityMode::Raw] {
            let mut ed = editor_for(&bytes, mode);
            let err = apply(&mut ed, &MutationOp::SetField { target: h.into(), value: FieldValue::U64(9) }).unwrap_err();
            assert!(matches!(err, MutationError::UnsupportedValue { .. }), "{mode:?}: {err:?}");
            assert_eq!(ed.materialize().unwrap(), bytes);
        }
    }

    #[test]
    fn vp8_partition_payload_resize_rebuilds_chunk_and_riff() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data_multipart()));
        let mut ed = editor_for(&bytes, ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        // partition[1] data: 4 -> 6 bytes; the prefix arithmetic spans the
        // whole VP8 payload (header + p0 + size table + other partitions).
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/partition[1]/data".into(), value: FieldValue::Bytes(vec![9; 6]) }).unwrap();
        let after = ed.materialize().unwrap();
        assert_eq!(after.len(), before.len() + 2);
        assert_eq!(field_u64(&ed, "webp/VP8 [0]/chunk_size"), 59);
        // Keep the declared size consistent with the new layout.
        apply(&mut ed, &MutationOp::SetField { target: "webp/VP8 [0]/partition_size_1".into(), value: FieldValue::U64(6) }).unwrap();
        let out = reparse(&mut ed);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        let PathTarget::Node(n) = out.tree.resolve_path("webp/VP8 [0]/partition[1]").unwrap() else { panic!("partition[1]") };
        assert_eq!(out.tree.node(n).unwrap().span.len, 6);
    }
}
