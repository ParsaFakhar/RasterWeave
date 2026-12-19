//! JPEG metadata segment access (F034; inventory J06–J14; JFIF 1.02 S09,
//! Exif 3.0 S13, ICC S24, XMP S25).
//!
//! Builds on F031's identification (identifier fields per APPn family) and
//! F032's length handling:
//!
//! * [`metadata_segments`] lists every APPn/COM segment with its stable path,
//!   family ([`MetaKind`]), whole-payload span and family-specific body span
//!   (identifier and, for ICC, the chunk numbering excluded).
//! * [`read_meta_payload`]/[`read_meta_body`] expose bytes,
//!   [`replace_meta_body`] rewrites a family body keeping the identifier and
//!   rebuilding the segment length **in the same transaction** in `Preserve`
//!   mode (D024/D030 analog); `Structural`/`Raw` keep the generic stale-length
//!   behavior (D021).
//! * [`insert_meta_segment`]/[`delete_meta_segment`] add/remove APPn/COM
//!   segments at the metadata block right after SOI (T.81 has no ordering
//!   constraint on them, so the adapter's ordering guard only runs in
//!   Preserve mode like every other structural op).
//! * [`read_icc_profile`]/[`write_icc_profile`] reassemble the multi-segment
//!   `ICC_PROFILE` chain (chunk number/count validation, document-order
//!   independence) and write it back as ≤65519-byte chunks. Write-back
//!   replaces the contiguous ICC range as one transaction, so chunk counts
//!   may grow or shrink; non-contiguous ICC chains are refused rather than
//!   silently reordered.
//! * [`read_jfif_thumbnail`]/[`replace_jfif_thumbnail`] and
//!   [`read_com_text`]/[`set_com_text`] cover the two common inline-metadata
//!   cases (RGB thumbnail, COM text).
//!
//! Structured Exif/XMP/IPTC editing stays with F052/F054: this module treats
//! their bodies as opaque bytes on purpose.

use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, PathTarget, Span, StructureTree};
use rasterweave_core::validation::ValidityMode;

use crate::jpeg::edit::{resync_tree, validate_op};

/// Largest APPn/COM payload: the u16 length field counts itself.
pub const MAX_PAYLOAD: u64 = 65533;

/// Errors from metadata access. All are values; a failed op changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetaError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error("no structure tree is loaded; metadata access needs a parse")]
    NoTree,
    #[error("target {0:?} is not a metadata segment (APPn/COM with a length field)")]
    NotMetadata(String),
    #[error("unsupported metadata edit: {0}")]
    Unsupported(String),
    #[error("malformed {kind} segment: {what}")]
    Malformed { kind: &'static str, what: String },
    #[error("{kind} payload of {len} bytes exceeds the 65533-byte segment limit")]
    PayloadTooLarge { kind: &'static str, len: u64 },
}

/// Recognized metadata families. `Other` covers APPn segments with no known
/// identifier (their bodies are still exposed raw).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaKind {
    Jfif,
    Jfxx,
    Exif,
    Xmp,
    ExtendedXmp,
    Icc,
    Fpxr,
    Photoshop,
    Adobe,
    Com,
    Other,
}

impl MetaKind {
    pub fn label(self) -> &'static str {
        match self {
            MetaKind::Jfif | MetaKind::Jfxx => "APP0",
            MetaKind::Exif | MetaKind::Xmp | MetaKind::ExtendedXmp => "APP1",
            MetaKind::Icc | MetaKind::Fpxr => "APP2",
            MetaKind::Photoshop => "APP13",
            MetaKind::Adobe => "APP14",
            MetaKind::Com => "COM",
            MetaKind::Other => "APPn",
        }
    }
}

/// One metadata segment located in the current document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaRef {
    /// Stable node path, e.g. `jpeg/app1[1]`.
    pub path: String,
    pub kind: MetaKind,
    /// Whole segment span (fill bytes included).
    pub span: Span,
    /// Payload span: after the 2-byte length field.
    pub payload: Span,
    /// Family body: after the identifier (and, for ICC, the chunk numbering).
    pub body: Span,
    /// ICC chunk number/count (always `None` for other families).
    pub chunk_number: Option<u8>,
    pub chunk_count: Option<u8>,
}

fn is_metadata_label(label: &str) -> bool {
    if label == "com" {
        return true;
    }
    match label.strip_prefix("app") {
        Some(n) => n.parse::<u8>().map(|v| v < 16).unwrap_or(false),
        None => false,
    }
}

fn is_metadata_marker(marker: u8) -> bool {
    (0xE0..=0xEF).contains(&marker) || marker == 0xFE
}

fn marker_label(marker: u8) -> &'static str {
    const APPS: [&str; 16] = [
        "app0", "app1", "app2", "app3", "app4", "app5", "app6", "app7", "app8", "app9", "app10",
        "app11", "app12", "app13", "app14", "app15",
    ];
    if marker == 0xFE {
        "com"
    } else if (0xE0..=0xEF).contains(&marker) {
        APPS[usize::from(marker - 0xE0)]
    } else {
        "unknown"
    }
}

fn ident_of(node: &rasterweave_core::tree::Node) -> Option<String> {
    node.fields.iter().find(|f| f.name == "identifier").and_then(|f| match &f.value {
        FieldValue::Text(t) => Some(t.trim_end_matches('\0').to_string()),
        _ => None,
    })
}

fn classify(label: &str, ident: Option<&str>) -> MetaKind {
    match label {
        "com" => MetaKind::Com,
        "app0" => match ident {
            Some("JFIF") => MetaKind::Jfif,
            Some("JFXX") => MetaKind::Jfxx,
            _ => MetaKind::Other,
        },
        "app1" => match ident {
            Some("Exif") => MetaKind::Exif,
            Some(i) if i.contains("xmp/extension") => MetaKind::ExtendedXmp,
            Some(i) if i.contains("xap/1.0") => MetaKind::Xmp,
            _ => MetaKind::Other,
        },
        "app2" => match ident {
            Some("ICC_PROFILE") => MetaKind::Icc,
            Some("FPXR") => MetaKind::Fpxr,
            _ => MetaKind::Other,
        },
        "app13" => match ident {
            Some("Photoshop 3.0") => MetaKind::Photoshop,
            _ => MetaKind::Other,
        },
        "app14" => match ident {
            Some("Adobe") => MetaKind::Adobe,
            _ => MetaKind::Other,
        },
        _ => MetaKind::Other,
    }
}

fn field_u8(node: &rasterweave_core::tree::Node, name: &str) -> Option<u8> {
    node.fields.iter().find(|f| f.name == name).and_then(|f| f.value.as_u64()).map(|v| v as u8)
}

/// List every APPn/COM segment in document order.
pub fn metadata_segments(editor: &Editor) -> Result<Vec<MetaRef>, MetaError> {
    let tree = editor.tree().ok_or(MetaError::NoTree)?;
    let Some(root) = tree.node(tree.root()) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for &id in &root.children {
        let Some(node) = tree.node(id) else { continue };
        if !is_metadata_label(&node.label) {
            continue;
        }
        // Malformed/truncated segments without a usable length field are not
        // addressable here; they stay byte-preserving nodes.
        let Some(len_field) = node.fields.iter().find(|f| f.name == "length" && f.span.len == 2) else {
            continue;
        };
        let Some(payload_start) = len_field.span.checked_end() else { continue };
        let Some(end) = node.span.checked_end() else { continue };
        if payload_start > end {
            continue;
        }
        let ident = ident_of(node);
        let kind = classify(&node.label, ident.as_deref());
        let mut body_start = node
            .fields
            .iter()
            .find(|f| f.name == "identifier")
            .and_then(|f| f.span.checked_end())
            .unwrap_or(payload_start);
        let (mut chunk_number, mut chunk_count) = (None, None);
        if kind == MetaKind::Icc {
            chunk_number = field_u8(node, "chunk_number");
            chunk_count = field_u8(node, "chunk_count");
            if chunk_number.is_some() {
                body_start = body_start.saturating_add(2).min(end);
            }
        }
        let Some(path) = tree.node_path(id) else { continue };
        out.push(MetaRef {
            path,
            kind,
            span: node.span,
            payload: Span::new(payload_start, end - payload_start),
            body: Span::new(body_start, end - body_start),
            chunk_number,
            chunk_count,
        });
    }
    Ok(out)
}

/// Find one metadata segment by stable path.
pub fn find_meta(editor: &Editor, path: &str) -> Result<MetaRef, MetaError> {
    metadata_segments(editor)?
        .into_iter()
        .find(|m| m.path == path)
        .ok_or_else(|| MetaError::NotMetadata(path.to_string()))
}

fn read_span(editor: &Editor, span: Span) -> Result<Vec<u8>, MetaError> {
    let end = span.checked_end().ok_or(MutationError::Overflow { what: "metadata span end" })?;
    Ok(editor.read_range(span.start, end)?)
}

/// Whole payload bytes of a metadata segment (identifier included).
pub fn read_meta_payload(editor: &Editor, path: &str) -> Result<Vec<u8>, MetaError> {
    let m = find_meta(editor, path)?;
    read_span(editor, m.payload)
}

/// Family body bytes (identifier and ICC numbering excluded).
pub fn read_meta_body(editor: &Editor, path: &str) -> Result<Vec<u8>, MetaError> {
    let m = find_meta(editor, path)?;
    read_span(editor, m.body)
}

fn is_preserve(editor: &Editor) -> bool {
    editor.policies().mode == ValidityMode::Preserve
}

/// Replace a family body, keeping the identifier (and ICC numbering) intact.
/// In `Preserve` mode the segment length is rebuilt in the same transaction;
/// `Structural`/`Raw` keep a stale length (controlled inconsistency, D021).
pub fn replace_meta_body(
    editor: &mut Editor,
    path: &str,
    body: &[u8],
) -> Result<OpOutcome, MetaError> {
    let m = find_meta(editor, path)?;
    let kind_label = m.kind.label();
    let body_len = body.len() as u64;
    if is_preserve(editor) {
        let new_payload_len = (m.payload.len - m.body.len).checked_add(body_len).ok_or(
            MutationError::Overflow { what: "metadata payload length" },
        )?;
        if new_payload_len > MAX_PAYLOAD {
            return Err(MetaError::PayloadTooLarge { kind: kind_label, len: new_payload_len });
        }
        let new_len = (new_payload_len + 2) as u16;
        let mut ops = Vec::new();
        if new_payload_len != m.payload.len {
            // The length field is the 2 bytes directly before the payload
            // (the segment span may start earlier on fill bytes).
            let Some(len_start) = m.payload.start.checked_sub(2) else {
                return Err(MutationError::Overflow { what: "metadata length span" }.into());
            };
            let len_span = Span::new(len_start, 2);
            ops.push(MutationOp::RawReplace { range: len_span, bytes: new_len.to_be_bytes().to_vec() });
        }
        ops.push(MutationOp::RawReplace { range: m.body, bytes: body.to_vec() });
        let mut outcomes = editor.apply_many(&ops)?;
        let out = outcomes.pop().ok_or(MutationError::UnsupportedValue {
            target: path.to_string(),
            what: "no metadata edit applied",
        })?;
        resync_tree(editor)?;
        return Ok(out);
    }
    let out = editor.apply(&MutationOp::RawReplace { range: m.body, bytes: body.to_vec() })?;
    resync_tree(editor)?;
    Ok(out)
}

fn build_segment(marker: u8, payload: &[u8]) -> Result<Vec<u8>, MetaError> {
    if !is_metadata_marker(marker) {
        return Err(MetaError::Unsupported(format!(
            "marker FF{marker:02X} is not APPn/COM"
        )));
    }
    let payload_len = payload.len() as u64;
    if payload_len > MAX_PAYLOAD {
        return Err(MetaError::PayloadTooLarge {
            kind: if marker == 0xFE { "COM" } else { "APPn" },
            len: payload_len,
        });
    }
    let len = (payload_len + 2) as u16;
    let mut out = Vec::with_capacity(payload.len() + 4);
    out.push(0xFF);
    out.push(marker);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Insertion index for a new APPn/COM segment: directly after SOI's leading
/// metadata block (SOI first, metadata grouped, then the rest).
fn metadata_insert_index(tree: &StructureTree) -> usize {
    let Some(root) = tree.node(tree.root()) else { return 0 };
    let mut index = 0usize;
    if root.children.first().and_then(|&c| tree.node(c)).map(|n| n.label.as_str()) == Some("soi") {
        index = 1;
    }
    while let Some(&c) = root.children.get(index) {
        match tree.node(c) {
            Some(n) if is_metadata_label(&n.label) => index += 1,
            _ => break,
        }
    }
    index
}

/// Insert a complete APPn/COM segment carrying `payload` at the metadata block
/// after SOI. One undoable transaction; the tree is re-parsed (D015).
pub fn insert_meta_segment(
    editor: &mut Editor,
    marker: u8,
    payload: &[u8],
) -> Result<OpOutcome, MetaError> {
    let bytes = build_segment(marker, payload)?;
    let tree = editor.tree().ok_or(MetaError::NoTree)?;
    let index = metadata_insert_index(tree);
    let op = MutationOp::InsertNode {
        parent: "jpeg".into(),
        index,
        label: marker_label(marker).into(),
        bytes,
    };
    if is_preserve(editor) {
        validate_op(editor, &op)?;
    }
    let out = editor.apply(&op)?;
    resync_tree(editor)?;
    Ok(out)
}

/// Delete one metadata segment (the ordering guard runs in `Preserve` mode).
pub fn delete_meta_segment(editor: &mut Editor, path: &str) -> Result<OpOutcome, MetaError> {
    let m = find_meta(editor, path)?;
    let op = MutationOp::DeleteNode { target: m.path.clone() };
    if is_preserve(editor) {
        validate_op(editor, &op)?;
    }
    let out = editor.apply(&op)?;
    resync_tree(editor)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// ICC profile chain (APP2, J10)
// ---------------------------------------------------------------------------

/// Max profile bytes per APP2 chunk: 65533 - 12 ("ICC_PROFILE\0") - 2 (numbering).
pub const ICC_CHUNK_DATA: usize = (MAX_PAYLOAD as usize) - 14;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IccProfile {
    pub data: Vec<u8>,
    pub chunks: usize,
}

/// Reassemble the `ICC_PROFILE` chain by chunk number (document order of the
/// segments never matters). Mismatched counts, duplicates, gaps, or a
/// non-contiguous/absent chain are explicit errors, never silent guesses.
pub fn read_icc_profile(editor: &Editor) -> Result<IccProfile, MetaError> {
    let mut segs: Vec<MetaRef> = metadata_segments(editor)?
        .into_iter()
        .filter(|m| m.kind == MetaKind::Icc)
        .collect();
    if segs.is_empty() {
        return Err(MetaError::Unsupported("no ICC_PROFILE APP2 segments".into()));
    }
    let count = segs[0]
        .chunk_count
        .ok_or_else(|| MetaError::Malformed { kind: "ICC", what: "missing chunk count".into() })?;
    if count == 0 {
        return Err(MetaError::Malformed { kind: "ICC", what: "chunk count is zero".into() });
    }
    if segs.len() != usize::from(count) {
        return Err(MetaError::Malformed {
            kind: "ICC",
            what: format!("declares {count} chunk(s), found {}", segs.len()),
        });
    }
    if segs.iter().any(|m| m.chunk_count != Some(count)) {
        return Err(MetaError::Malformed {
            kind: "ICC",
            what: "chunks disagree about the total count".into(),
        });
    }
    segs.sort_by_key(|m| m.chunk_number);
    for (i, seg) in segs.iter().enumerate() {
        let want = (i + 1) as u8;
        if seg.chunk_number != Some(want) {
            return Err(MetaError::Malformed {
                kind: "ICC",
                what: format!("chunk numbering has a gap or duplicate at {want}"),
            });
        }
    }
    let mut data = Vec::new();
    for seg in &segs {
        data.extend_from_slice(&read_span(editor, seg.body)?);
    }
    Ok(IccProfile { data, chunks: segs.len() })
}

/// Write a profile back as an `ICC_PROFILE` chain. When APP2 ICC segments
/// already exist they must be contiguous; the whole chain is replaced in one
/// transaction (so the chunk count may grow or shrink). With none present the
/// chain is inserted at the metadata block after SOI.
pub fn write_icc_profile(editor: &mut Editor, profile: &[u8]) -> Result<OpOutcome, MetaError> {
    if profile.is_empty() {
        return Err(MetaError::Unsupported("ICC profile is empty".into()));
    }
    let chunks: Vec<&[u8]> = profile.chunks(ICC_CHUNK_DATA).collect();
    if chunks.len() > 255 {
        return Err(MetaError::Unsupported(format!(
            "ICC profile needs {} chunks (maximum 255)",
            chunks.len()
        )));
    }
    let total = chunks.len() as u8;
    let mut bytes = Vec::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let mut payload = Vec::with_capacity(12 + 2 + chunk.len());
        payload.extend_from_slice(b"ICC_PROFILE\0");
        payload.push((i + 1) as u8);
        payload.push(total);
        payload.extend_from_slice(chunk);
        bytes.extend_from_slice(&build_segment(0xE2, &payload)?);
    }
    let existing: Vec<MetaRef> = metadata_segments(editor)?
        .into_iter()
        .filter(|m| m.kind == MetaKind::Icc)
        .collect();
    if existing.is_empty() {
        let tree = editor.tree().ok_or(MetaError::NoTree)?;
        let index = metadata_insert_index(tree);
        let op = MutationOp::InsertNode {
            parent: "jpeg".into(),
            index,
            label: "app2".into(),
            bytes,
        };
        if is_preserve(editor) {
            validate_op(editor, &op)?;
        }
        let out = editor.apply(&op)?;
        resync_tree(editor)?;
        return Ok(out);
    }
    let first = existing[0].span;
    let last = existing[existing.len() - 1].span;
    for pair in existing.windows(2) {
        let Some(end) = pair[0].span.checked_end() else {
            return Err(MutationError::Overflow { what: "ICC span end" }.into());
        };
        if end != pair[1].span.start {
            return Err(MetaError::Unsupported(
                "ICC_PROFILE APP2 segments are not contiguous; edit them individually".into(),
            ));
        }
    }
    let Some(last_end) = last.checked_end() else {
        return Err(MutationError::Overflow { what: "ICC chain end" }.into());
    };
    let range = Span::new(first.start, last_end - first.start);
    let out = editor.apply(&MutationOp::RawReplace { range, bytes })?;
    resync_tree(editor)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// JFIF thumbnail + COM text
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JfifThumbnail {
    pub x: u8,
    pub y: u8,
    /// Raw RGB, exactly `3 * x * y` bytes.
    pub rgb: Vec<u8>,
}

fn node_field_u8(tree: &StructureTree, path: &str) -> Option<u8> {
    let PathTarget::Field(nid, fi) = tree.resolve_path(path)? else { return None };
    tree.node(nid)?.fields.get(fi)?.value.as_u64().map(|v| v as u8)
}

/// The JFIF thumbnail of the first APP0 JFIF segment (`None` when 0×0).
pub fn read_jfif_thumbnail(editor: &Editor) -> Result<Option<JfifThumbnail>, MetaError> {
    let Some(seg) = metadata_segments(editor)?.into_iter().find(|m| m.kind == MetaKind::Jfif) else {
        return Err(MetaError::Unsupported("no JFIF APP0 segment".into()));
    };
    let tree = editor.tree().ok_or(MetaError::NoTree)?;
    let x = node_field_u8(tree, &format!("{}/x_thumbnail", seg.path)).unwrap_or(0);
    let y = node_field_u8(tree, &format!("{}/y_thumbnail", seg.path)).unwrap_or(0);
    if x == 0 || y == 0 {
        return Ok(None);
    }
    let Some(PathTarget::Field(nid, fi)) = tree.resolve_path(&format!("{}/thumbnail/data", seg.path))
    else {
        return Err(MetaError::Malformed {
            kind: "JFIF",
            what: "thumbnail dimensions are non-zero but no thumbnail payload node exists".into(),
        });
    };
    let span = tree
        .node(nid)
        .and_then(|n| n.fields.get(fi))
        .map(|f| f.span)
        .ok_or_else(|| MetaError::Malformed { kind: "JFIF", what: "thumbnail field vanished".into() })?;
    Ok(Some(JfifThumbnail { x, y, rgb: read_span(editor, span)? }))
}

/// Replace the JFIF thumbnail with `3 × x × y` raw RGB bytes. `Preserve`
/// mode refuses a size that disagrees with the dimensions; every mode
/// rebuilds the segment length, because this helper synthesizes the whole
/// payload rather than patching user bytes.
pub fn replace_jfif_thumbnail(
    editor: &mut Editor,
    x: u8,
    y: u8,
    rgb: &[u8],
) -> Result<OpOutcome, MetaError> {
    if is_preserve(editor) {
        let want = u64::from(x) * u64::from(y) * 3;
        if rgb.len() as u64 != want {
            return Err(MetaError::Unsupported(format!(
                "JFIF thumbnail must be 3×{x}×{y} = {want} bytes, got {}",
                rgb.len()
            )));
        }
    }
    let seg = metadata_segments(editor)?.into_iter().find(|m| m.kind == MetaKind::Jfif).ok_or_else(
        || MetaError::Unsupported("no JFIF APP0 segment".into()),
    )?;
    let payload = read_span(editor, seg.payload)?;
    if payload.len() < 14 {
        return Err(MetaError::Malformed {
            kind: "JFIF",
            what: format!("payload is {} bytes, the header needs 14", payload.len()),
        });
    }
    let new_payload_len = 14u64
        .checked_add(rgb.len() as u64)
        .ok_or(MutationError::Overflow { what: "JFIF thumbnail size" })?;
    if new_payload_len > MAX_PAYLOAD {
        return Err(MetaError::PayloadTooLarge { kind: "JFIF", len: new_payload_len });
    }
    let mut new_payload = payload[..12].to_vec();
    new_payload.push(x);
    new_payload.push(y);
    new_payload.extend_from_slice(rgb);
    let new_len = (new_payload_len + 2) as u16;
    let Some(len_start) = seg.payload.start.checked_sub(2) else {
        return Err(MutationError::Overflow { what: "JFIF length span" }.into());
    };
    let len_span = Span::new(len_start, 2);
    let mut outcomes = editor.apply_many(&[
        MutationOp::RawReplace { range: len_span, bytes: new_len.to_be_bytes().to_vec() },
        MutationOp::RawReplace { range: seg.payload, bytes: new_payload },
    ])?;
    let out = outcomes.pop().ok_or(MutationError::UnsupportedValue {
        target: seg.path,
        what: "no JFIF thumbnail edit applied",
    })?;
    resync_tree(editor)?;
    Ok(out)
}

/// COM text as UTF-8 (lossy: COM is conventionally Latin-1/ASCII bytes).
pub fn read_com_text(editor: &Editor, path: &str) -> Result<String, MetaError> {
    let m = find_meta(editor, path)?;
    if m.kind != MetaKind::Com {
        return Err(MetaError::Unsupported(format!("{} is not a COM segment", m.path)));
    }
    Ok(String::from_utf8_lossy(&read_span(editor, m.body)?).into_owned())
}

/// Replace COM text (UTF-8 bytes), rebuilding the segment length in Preserve.
pub fn set_com_text(editor: &mut Editor, path: &str, text: &str) -> Result<OpOutcome, MetaError> {
    let m = find_meta(editor, path)?;
    if m.kind != MetaKind::Com {
        return Err(MetaError::Unsupported(format!("{} is not a COM segment", m.path)));
    }
    replace_meta_body(editor, &m.path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::fixture::*;
    use crate::jpeg::parse::parse_jpeg;
    use rasterweave_core::adapter::ParseOutcome;
    use rasterweave_core::limits::Limits;
    use rasterweave_core::validation::Severity;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_jpeg(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    fn editor_for_preserve(bytes: &[u8]) -> Editor {
        let mut ed = editor_for(bytes);
        ed.set_mode(ValidityMode::Preserve);
        ed
    }

    fn reparse(ed: &mut Editor) -> ParseOutcome {
        let bytes = ed.materialize().unwrap();
        let out = parse_jpeg(&bytes, &Limits::default());
        ed.set_tree(out.tree.clone());
        out
    }

    fn no_errors(out: &ParseOutcome) {
        assert!(
            !out.issues.iter().any(|i| i.severity == Severity::Error),
            "unexpected errors: {:?}",
            out.issues.iter().filter(|i| i.severity == Severity::Error).collect::<Vec<_>>()
        );
    }

    /// SOI + `segments` + a minimal baseline frame/scan (so parses stay clean).
    fn doc_with(segments: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        for s in segments {
            out.extend_from_slice(s);
        }
        out.extend_from_slice(&dqt(0, &[16; 64]));
        out.extend_from_slice(&sof0(8, 8));
        out.extend_from_slice(&dht_dc());
        out.extend_from_slice(&sos3(0, 63, 0, 0));
        out.extend_from_slice(&scan_bytes());
        out.push(0xFF);
        out.push(0xD9);
        out
    }

    #[test]
    fn lists_metadata_segments_in_document_order() {
        let ed = editor_for(&jpeg_metadata());
        let segs = metadata_segments(&ed).unwrap();
        assert_eq!(segs.len(), 7, "{segs:?}");
        assert_eq!(
            segs.iter().map(|m| m.kind).collect::<Vec<_>>(),
            vec![
                MetaKind::Jfif,
                MetaKind::Exif,
                MetaKind::Icc,
                MetaKind::Icc,
                MetaKind::Adobe,
                MetaKind::Photoshop,
                MetaKind::Com
            ]
        );
        let paths: Vec<&str> = segs.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "jpeg/app0[0]",
                "jpeg/app1[0]",
                "jpeg/app2[0]",
                "jpeg/app2[1]",
                "jpeg/app14[0]",
                "jpeg/app13[0]",
                "jpeg/com[0]"
            ]
        );
        assert_eq!(segs[2].chunk_number, Some(1));
        assert_eq!(segs[2].chunk_count, Some(2));
        assert_eq!(segs[3].chunk_number, Some(2));
        // Payload spans exclude the marker+length; bodies exclude the identifier.
        assert_eq!(segs[2].payload.len, 22);
        assert_eq!(segs[2].body.len, 8);
        assert_eq!(segs[2].span.len, 26);
        assert_eq!(read_meta_body(&ed, "jpeg/app2[0]").unwrap(), vec![0xAA; 8]);
        assert_eq!(read_meta_body(&ed, "jpeg/app2[1]").unwrap(), vec![0xBB; 8]);
        assert_eq!(read_meta_body(&ed, "jpeg/com[0]").unwrap(), b"hello");
        assert_eq!(read_meta_body(&ed, "jpeg/app0[0]").unwrap().len(), 9);
        assert_eq!(read_meta_body(&ed, "jpeg/app1[0]").unwrap(), b"II\x2A\0\x08\0\0\0");
        assert_eq!(read_meta_payload(&ed, "jpeg/app1[0]").unwrap().len(), 14);
    }

    #[test]
    fn com_body_replace_in_preserve_rebuilds_length_then_undoes() {
        let original = jpeg_metadata();
        let mut ed = editor_for_preserve(&original);
        let text = "metadata text 16";
        assert_eq!(text.len(), 16);
        set_com_text(&mut ed, "jpeg/com[0]", text).unwrap();

        let bytes = ed.materialize().unwrap();
        // FF FE, length 18 (16 payload + 2), text.
        let mut want = vec![0xFF, 0xFE, 0x00, 0x12];
        want.extend_from_slice(text.as_bytes());
        assert!(bytes.windows(want.len()).any(|w| w == want), "length field not rebuilt");

        no_errors(&reparse(&mut ed));
        assert_eq!(read_com_text(&ed, "jpeg/com[0]").unwrap(), text);
        let seg = find_meta(&ed, "jpeg/com[0]").unwrap();
        assert_eq!(seg.payload.len, 16);
        assert_eq!(seg.span.len, 20);

        assert!(ed.undo().unwrap() >= 1);
        assert_eq!(ed.materialize().unwrap(), original);
        no_errors(&reparse(&mut ed));
        assert_eq!(read_com_text(&ed, "jpeg/com[0]").unwrap(), "hello");
    }

    #[test]
    fn raw_mode_keeps_stale_length() {
        let mut ed = editor_for(&jpeg_metadata());
        let seg = find_meta(&ed, "jpeg/com[0]").unwrap();
        let len_off = seg.span.start + 2;
        assert_eq!(ed.read_range(len_off, len_off + 2).unwrap(), vec![0x00, 0x07]);
        let before_len = ed.materialize().unwrap().len();
        replace_meta_body(&mut ed, "jpeg/com[0]", &[b'x'; 40]).unwrap();
        let bytes = ed.materialize().unwrap();
        assert_eq!(bytes.len(), before_len + 35);
        assert_eq!(&bytes[len_off as usize..len_off as usize + 2], &[0x00, 0x07]);
    }

    #[test]
    fn insert_and_delete_metadata_segment() {
        let mut ed = editor_for_preserve(&jpeg_metadata());
        let payload = b"http://ns.adobe.com/xap/1.0/\0<x/>".to_vec();
        let out = insert_meta_segment(&mut ed, 0xE1, &payload).unwrap();
        assert!(out.seq > 0);

        let segs = metadata_segments(&ed).unwrap();
        assert_eq!(segs.len(), 8);
        let new = segs.last().unwrap();
        assert_eq!(new.kind, MetaKind::Xmp);
        assert_eq!(new.path, "jpeg/app1[1]");
        assert_eq!(read_meta_payload(&ed, "jpeg/app1[1]").unwrap(), payload);
        assert_eq!(read_meta_body(&ed, "jpeg/app1[1]").unwrap(), b"<x/>");
        no_errors(&reparse(&mut ed));

        delete_meta_segment(&mut ed, "jpeg/app1[1]").unwrap();
        assert_eq!(metadata_segments(&ed).unwrap().len(), 7);
        no_errors(&reparse(&mut ed));
        assert!(metadata_segments(&ed).unwrap().iter().all(|m| m.kind != MetaKind::Xmp));
    }

    #[test]
    fn insert_refuses_bad_marker_and_oversize_payload() {
        let mut ed = editor_for_preserve(&jpeg_metadata());
        let before = ed.materialize().unwrap();
        assert!(matches!(
            insert_meta_segment(&mut ed, 0xDB, b"not-app"),
            Err(MetaError::Unsupported(_))
        ));
        assert!(matches!(
            insert_meta_segment(&mut ed, 0xFE, &vec![b'x'; 65_534]),
            Err(MetaError::PayloadTooLarge { .. })
        ));
        assert_eq!(ed.materialize().unwrap(), before);
        assert_eq!(metadata_segments(&ed).unwrap().len(), 7);
    }

    #[test]
    fn icc_profile_reassembles_independent_of_document_order() {
        let ed = editor_for(&jpeg_metadata());
        let p = read_icc_profile(&ed).unwrap();
        assert_eq!(p.chunks, 2);
        let mut want = vec![0xAA; 8];
        want.extend_from_slice(&[0xBB; 8]);
        assert_eq!(p.data, want);

        // Chunk 2 stored before chunk 1: numbering, not order, decides.
        let rev = doc_with(&[icc_app2(2, 2, &[0xBB; 8]), icc_app2(1, 2, &[0xAA; 8])]);
        let ed = editor_for(&rev);
        assert_eq!(read_icc_profile(&ed).unwrap().data, want);
    }

    #[test]
    fn icc_mismatch_is_malformed() {
        let one = doc_with(&[icc_app2(1, 2, &[0xAA; 8])]);
        let ed = editor_for(&one);
        assert!(matches!(read_icc_profile(&ed), Err(MetaError::Malformed { kind: "ICC", .. })));

        let dis = doc_with(&[icc_app2(1, 2, &[0xAA; 8]), icc_app2(2, 3, &[0xBB; 8])]);
        let ed = editor_for(&dis);
        assert!(matches!(read_icc_profile(&ed), Err(MetaError::Malformed { kind: "ICC", .. })));

        let none = editor_for(&jpeg_baseline());
        assert!(matches!(read_icc_profile(&none), Err(MetaError::Unsupported(_))));
    }

    #[test]
    fn write_icc_profile_splits_then_merges_contiguously() {
        let mut ed = editor_for_preserve(&jpeg_metadata());
        let big = vec![0x5A; 70_000];
        write_icc_profile(&mut ed, &big).unwrap();
        let p = read_icc_profile(&ed).unwrap();
        assert_eq!((p.chunks, p.data.len()), (2, 70_000));
        assert_eq!(p.data, big);

        let segs: Vec<MetaRef> = metadata_segments(&ed)
            .unwrap()
            .into_iter()
            .filter(|m| m.kind == MetaKind::Icc)
            .collect();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].chunk_number, Some(1));
        assert_eq!(segs[1].chunk_number, Some(2));
        assert_eq!(read_meta_body(&ed, &segs[0].path).unwrap().len(), 65_519);
        assert_eq!(read_meta_body(&ed, &segs[1].path).unwrap().len(), 4_481);
        no_errors(&reparse(&mut ed));

        write_icc_profile(&mut ed, &[0x11; 16]).unwrap();
        let p = read_icc_profile(&ed).unwrap();
        assert_eq!((p.chunks, p.data.as_slice()), (1, &[0x11u8; 16][..]));
        no_errors(&reparse(&mut ed));

        assert!(matches!(
            write_icc_profile(&mut ed, &[]),
            Err(MetaError::Unsupported(_))
        ));
    }

    #[test]
    fn write_icc_profile_refuses_non_contiguous_chain() {
        let bytes = doc_with(&[icc_app2(1, 2, &[0xAA; 8]), com(b"gap"), icc_app2(2, 2, &[0xBB; 8])]);
        let mut ed = editor_for_preserve(&bytes);
        assert!(matches!(
            write_icc_profile(&mut ed, &[0u8; 16]),
            Err(MetaError::Unsupported(_))
        ));
    }

    #[test]
    fn jfif_thumbnail_roundtrip_and_size_guard() {
        let mut ed = editor_for_preserve(&jpeg_metadata());
        assert_eq!(read_jfif_thumbnail(&ed).unwrap(), None);

        let rgb: Vec<u8> = (0..12u8).collect();
        replace_jfif_thumbnail(&mut ed, 2, 2, &rgb).unwrap();
        no_errors(&reparse(&mut ed));
        assert_eq!(
            read_jfif_thumbnail(&ed).unwrap(),
            Some(JfifThumbnail { x: 2, y: 2, rgb: rgb.clone() })
        );
        let seg = find_meta(&ed, "jpeg/app0[0]").unwrap();
        assert_eq!(seg.payload.len, 26);
        assert_eq!(seg.span.len, 30);

        assert!(matches!(
            replace_jfif_thumbnail(&mut ed, 2, 2, &rgb[..11]),
            Err(MetaError::Unsupported(_))
        ));
    }

    #[test]
    fn com_text_is_lossy_utf8_and_guards_kind() {
        let ed = editor_for(&jpeg_metadata());
        assert_eq!(read_com_text(&ed, "jpeg/com[0]").unwrap(), "hello");
        assert!(matches!(read_com_text(&ed, "jpeg/app0[0]"), Err(MetaError::Unsupported(_))));

        let lossy = doc_with(&[com(&[0x41, 0xFF, 0x42])]);
        let ed = editor_for(&lossy);
        assert_eq!(read_com_text(&ed, "jpeg/com[0]").unwrap(), "A\u{FFFD}B");
        assert!(matches!(
            set_com_text(&mut editor_for(&lossy), "jpeg/app1[0]", "x"),
            Err(MetaError::NotMetadata(_))
        ));
    }

    #[test]
    fn non_metadata_targets_and_missing_tree() {
        let ed = editor_for(&jpeg_metadata());
        assert!(matches!(find_meta(&ed, "jpeg/dqt[0]"), Err(MetaError::NotMetadata(_))));
        assert!(matches!(find_meta(&ed, "jpeg/nope"), Err(MetaError::NotMetadata(_))));
        assert!(matches!(
            find_meta(&ed, "jpeg/app2[0]/identifier"),
            Err(MetaError::NotMetadata(_))
        ));

        let bare = Editor::new(Arc::from(jpeg_metadata()));
        assert!(matches!(metadata_segments(&bare), Err(MetaError::NoTree)));
    }
}
