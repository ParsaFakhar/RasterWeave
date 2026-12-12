//! APNG animation structures (F022; inventory P45–P48; W3C PNG Third
//! Edition, APNG chunks `acTL`/`fcTL`/`fdAT` and frame-based animation).
//!
//! Three layers:
//!
//! 1. **Schemas** ([`decorate_actl`], [`decorate_fctl`], [`decorate_fdat`]):
//!    typed big-endian fields attached during the total chunk walk, with
//!    validity problems reported as issues — never silent repairs.
//! 2. **Model + validation** ([`scan_model`], [`validate_tree`]): frames are
//!    `fcTL` chunks plus the `fdAT` chunks that follow them; when the first
//!    `fcTL` precedes `IDAT`, the default image *is* the first frame and its
//!    data is the IDAT stream. Cross-chunk rules (frame count, sequence
//!    continuity, ordering, missing data) are checked here.
//! 3. **Frame operations** ([`renumber_sequences`], [`delete_frame`],
//!    [`duplicate_frame`], [`move_frame`], [`insert_frame`]): pure
//!    transformations of the document's chunk list, lowered to one atomic
//!    `RawReplace` and followed by a re-parse (D015). Every untouched byte is
//!    copied verbatim; only the intended `acTL`/`fcTL`/`fdAT` chunks are
//!    rebuilt (with fresh CRC32).
//!
//! Decoding never gates editing (TASK 3.12): `insert_frame` validates the
//! caller-supplied zlib stream, but inspection and structural ops work on
//! any parseable file.

use std::collections::BTreeMap;

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::OpKind;
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeId, Span, StructureTree};
use rasterweave_core::validation::{Issue, Severity};

use crate::png::ancillary::Anc;
use crate::png::decode::{self, ImageHeader};
use crate::png::parse::parse_png;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Typed failure of an APNG frame operation.
#[derive(Debug, thiserror::Error)]
pub enum ApngError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error("APNG operation requires an intact PNG structure: {0}")]
    Malformed(&'static str),
    #[error("frame index {index} out of range ({len} frame(s))")]
    FrameOutOfRange { index: usize, len: usize },
    #[error("the default-image frame is protected: its data is the IDAT stream")]
    DefaultFrameProtected,
    #[error("cannot duplicate the default-image frame: its data is the IDAT stream")]
    DefaultFrameNoDuplicate,
    #[error("cannot move the default-image frame")]
    DefaultFrameNoMove,
    #[error("a frame cannot be moved to a position before the IDAT stream")]
    MoveBeforeIdat,
    #[error("frame data did not inflate: {0}")]
    Inflate(String),
    #[error("frame data is {got} byte(s) after inflate, expected {expected}")]
    UnexpectedFrameSize { expected: usize, got: usize },
    #[error("invalid frame specification: {0}")]
    InvalidFrame(String),
}

// ---------------------------------------------------------------------------
// Schema decoration (called from `ancillary::decorate_ancillary`)
// ---------------------------------------------------------------------------

fn apng_issue(code: &str, message: impl Into<String>, path: &str, span: Span) -> Issue {
    Issue::new(Severity::Error, code, message).at_target(path).at_span(span)
}

fn enum_name(value: u8, names: &[&'static str]) -> Option<&'static str> {
    names.get(value as usize).copied()
}

/// `acTL`: `num_frames` (must be > 0), `num_plays` (0 = loop forever).
pub(crate) fn decorate_actl(a: &mut Anc<'_>) {
    let data = a.data;
    let at = a.at;
    let node = a.node;
    let path = a.path;
    if data.len() != 8 {
        a.issues.push(apng_issue(
            "png.apng.actl_length",
            format!("acTL data length {}, expected 8", data.len()),
            path,
            Span::new(at, data.len() as u64),
        ));
    }
    if let Some(b) = data.get(0..4) {
        let v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let _ = a.b.add_field(
            node,
            Field::new("num_frames", Span::new(at, 4), FieldValue::U32(v)).with_endian(Endian::Big),
        );
        if v == 0 {
            a.issues.push(apng_issue(
                "png.apng.num_frames",
                "acTL num_frames must be greater than 0",
                path,
                Span::new(at, 4),
            ));
        }
    }
    if let Some(b) = data.get(4..8) {
        let v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let _ = a.b.add_field(
            node,
            Field::new("num_plays", Span::new(at + 4, 4), FieldValue::U32(v)).with_endian(Endian::Big),
        );
    }
}

/// `fcTL`: sequence, frame rectangle, delay, dispose/blend operators.
/// Frame geometry is validated against IHDR when available.
pub(crate) fn decorate_fctl(a: &mut Anc<'_>) {
    let data = a.data;
    let at = a.at;
    let node = a.node;
    let path = a.path;
    if data.len() != 26 {
        a.issues.push(apng_issue(
            "png.apng.fctl_length",
            format!("fcTL data length {}, expected 26", data.len()),
            path,
            Span::new(at, data.len() as u64),
        ));
    }
    let field32 = |a: &mut Anc<'_>, name: &str, off: usize| {
        if let Some(b) = data.get(off..off + 4) {
            let v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
            let _ = a.b.add_field(
                node,
                Field::new(name, Span::new(at + off as u64, 4), FieldValue::U32(v)).with_endian(Endian::Big),
            );
            Some(v)
        } else {
            None
        }
    };
    let _sequence = field32(a, "sequence_number", 0);
    let width = field32(a, "width", 4);
    let height = field32(a, "height", 8);
    let x_offset = field32(a, "x_offset", 12);
    let y_offset = field32(a, "y_offset", 16);
    for (name, off) in [("delay_num", 20), ("delay_den", 22)] {
        if let Some(b) = data.get(off..off + 2) {
            let v = u16::from_be_bytes([b[0], b[1]]);
            let _ = a.b.add_field(
                node,
                Field::new(name, Span::new(at + off as u64, 2), FieldValue::U16(v)).with_endian(Endian::Big),
            );
        }
    }
    if let Some(&v) = data.get(24) {
        let name = enum_name(v, &["none", "background", "previous"]);
        if v > 2 {
            a.issues.push(apng_issue(
                "png.apng.dispose_op",
                format!("dispose_op value {v} undefined (0=none, 1=background, 2=previous)"),
                path,
                Span::new(at + 24, 1),
            ));
        }
        let _ = a.b.add_field(
            node,
            Field::new("dispose_op", Span::new(at + 24, 1), FieldValue::Enum { raw: u64::from(v), name: name.map(str::to_string) }),
        );
    }
    if let Some(&v) = data.get(25) {
        let name = enum_name(v, &["source", "over"]);
        if v > 1 {
            a.issues.push(apng_issue(
                "png.apng.blend_op",
                format!("blend_op value {v} undefined (0=source, 1=over)"),
                path,
                Span::new(at + 25, 1),
            ));
        }
        let _ = a.b.add_field(
            node,
            Field::new("blend_op", Span::new(at + 25, 1), FieldValue::Enum { raw: u64::from(v), name: name.map(str::to_string) }),
        );
    }
    // Delay denominator 0 is defined as 100 (not an error).
    if data.get(22..24) == Some(&[0, 0]) {
        a.issues.push(Issue::new(Severity::Info, "png.apng.delay_den", "delay_den is 0; interpreted as 100").at_target(path));
    }
    // Frame rectangle must be non-empty and fit the canvas.
    if let (Some(w), Some(h)) = (width, height) {
        if w == 0 || h == 0 {
            a.issues.push(apng_issue(
                "png.apng.frame_rect",
                "frame width and height must be non-zero",
                path,
                Span::new(at + 4, 8),
            ));
        }
        if let Some(ihdr) = a.ctx.ihdr {
            let x = x_offset.unwrap_or(0);
            let y = y_offset.unwrap_or(0);
            if u64::from(x) + u64::from(w) > u64::from(ihdr.width) {
                a.issues.push(apng_issue(
                    "png.apng.frame_rect",
                    format!("x_offset {x} + width {w} exceeds canvas width {}", ihdr.width),
                    path,
                    Span::new(at + 4, 12),
                ));
            }
            if u64::from(y) + u64::from(h) > u64::from(ihdr.height) {
                a.issues.push(apng_issue(
                    "png.apng.frame_rect",
                    format!("y_offset {y} + height {h} exceeds canvas height {}", ihdr.height),
                    path,
                    Span::new(at + 4, 16),
                ));
            }
        }
    }
}

/// `fdAT`: sequence number + opaque frame-data payload child.
pub(crate) fn decorate_fdat(a: &mut Anc<'_>) {
    let data = a.data;
    let at = a.at;
    let path = a.path;
    if data.len() < 4 {
        a.issues.push(apng_issue(
            "png.apng.fdat_length",
            format!("fdAT data length {}, expected at least 4", data.len()),
            path,
            Span::new(at, data.len() as u64),
        ));
        return;
    }
    let seq = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let _ = a.b.add_field(
        a.node,
        Field::new("sequence_number", Span::new(at, 4), FieldValue::U32(seq)).with_endian(Endian::Big),
    );
    if let Some(data_node) = a.data_node {
        let payload_len = data.len() as u64 - 4;
        if payload_len > 0 {
            let _ = a.b.add_node(
                data_node,
                rasterweave_core::tree::NodeKind::Payload,
                "frame_data",
                Span::new(at + 4, payload_len),
                rasterweave_core::tree::NodeFlags::default(),
            );
        } else {
            a.issues.push(Issue::new(Severity::Warning, "png.apng.fdat_empty", "fdAT carries no frame data").at_target(path));
        }
    }
}

// ---------------------------------------------------------------------------
// Frame model + cross-chunk validation
// ---------------------------------------------------------------------------

/// Interpreted `acTL` chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcTlInfo {
    pub path: String,
    pub span: Span,
    pub num_frames: u32,
    pub num_plays: u32,
}

/// One animation frame: its `fcTL` chunk and the chunks carrying its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameInfo {
    pub index: usize,
    /// Stable path of the `fcTL` chunk (e.g. `png/fcTL[0]`).
    pub path: String,
    pub span: Span,
    pub sequence: u32,
    pub width: u32,
    pub height: u32,
    pub x_offset: u32,
    pub y_offset: u32,
    pub delay_num: u16,
    pub delay_den: u16,
    pub dispose_op: u8,
    pub blend_op: u8,
    /// True when this frame is the default image (its `fcTL` precedes IDAT);
    /// its data is the IDAT stream rather than `fdAT` chunks.
    pub uses_default_image: bool,
    /// Paths of the data chunks: IDAT for the default-image frame, otherwise
    /// the `fdAT` chunks that follow the `fcTL`.
    pub data_paths: Vec<String>,
}

/// Animation model scanned from a parsed tree.
#[derive(Debug, Clone, Default)]
pub struct ApngModel {
    pub actl: Option<AcTlInfo>,
    pub frames: Vec<FrameInfo>,
    /// True when the default image participates in the animation.
    pub default_image_is_frame: bool,
    /// Cross-chunk validation issues (chunk-content issues live in the parse
    /// report; this list covers ordering, counts and sequence continuity).
    pub issues: Vec<Issue>,
}

fn field_u64(tree: &StructureTree, node: NodeId, name: &str) -> Option<u64> {
    let n = tree.node(node)?;
    let f = n.fields.iter().find(|f| f.name == name)?;
    match &f.value {
        FieldValue::U8(v) => Some(u64::from(*v)),
        FieldValue::U16(v) => Some(u64::from(*v)),
        FieldValue::U32(v) => Some(u64::from(*v)),
        FieldValue::Enum { raw, .. } => Some(*raw),
        _ => None,
    }
}

/// Scan the chunk tree into frames and compute cross-chunk validation issues.
///
/// Frame grouping follows the APNG data model: every `fcTL` starts a frame;
/// `fdAT` chunks after it belong to it; when the first `fcTL` appears before
/// the first `IDAT`, the default image is that frame and its data is IDAT.
pub fn scan_model(tree: &StructureTree) -> ApngModel {
    let mut model = ApngModel::default();
    let root = tree.root();
    let Some(root_node) = tree.node(root) else { return model };

    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut seen_idat = false;
    let mut default_taken = false;
    let mut current: Option<usize> = None;
    let mut sequence_pos: u32 = 0;
    let mut first_anim_order: Option<usize> = None;
    let mut order = 0usize;

    for &cid in &root_node.children {
        let Some(n) = tree.node(cid) else { continue };
        let label = n.label.clone();
        if label == "signature" || !crate::png::chunks::is_chunk_type(&label) {
            continue; // trailing / malformed nodes are not APNG structures
        }
        let seen = counts.entry(label.clone()).or_insert(0);
        let path = format!("png/{label}[{seen}]");
        *seen += 1;
        let this_order = order;
        order += 1;

        match label.as_str() {
            "acTL" => {
                if first_anim_order.is_some() {
                    model.issues.push(apng_issue(
                        "png.apng.actl_order",
                        "acTL must precede all fcTL/fdAT chunks",
                        &path,
                        n.span,
                    ));
                }
                model.actl = Some(AcTlInfo {
                    path: path.clone(),
                    span: n.span,
                    num_frames: field_u64(tree, cid, "num_frames").unwrap_or(0) as u32,
                    num_plays: field_u64(tree, cid, "num_plays").unwrap_or(0) as u32,
                });
            }
            "IDAT" => {
                seen_idat = true;
                if let Some(fi) = current {
                    if model.frames[fi].uses_default_image {
                        model.frames[fi].data_paths.push(path);
                    }
                }
            }
            "fcTL" => {
                if first_anim_order.is_none() {
                    first_anim_order = Some(this_order);
                }
                if !seen_idat && default_taken {
                    model.issues.push(apng_issue(
                        "png.apng.default_multiple",
                        "only one fcTL may precede IDAT (the default-image frame)",
                        &path,
                        n.span,
                    ));
                }
                let uses_default_image = !seen_idat && !default_taken;
                if !seen_idat {
                    default_taken = true;
                }
                let sequence = field_u64(tree, cid, "sequence_number").unwrap_or(0) as u32;
                if sequence != sequence_pos {
                    model.issues.push(apng_issue(
                        "png.apng.sequence",
                        format!("expected sequence number {sequence_pos}, found {sequence}"),
                        &path,
                        n.span,
                    ));
                }
                sequence_pos = sequence_pos.wrapping_add(1);
                let index = model.frames.len();
                model.frames.push(FrameInfo {
                    index,
                    path: path.clone(),
                    span: n.span,
                    sequence,
                    width: field_u64(tree, cid, "width").unwrap_or(0) as u32,
                    height: field_u64(tree, cid, "height").unwrap_or(0) as u32,
                    x_offset: field_u64(tree, cid, "x_offset").unwrap_or(0) as u32,
                    y_offset: field_u64(tree, cid, "y_offset").unwrap_or(0) as u32,
                    delay_num: field_u64(tree, cid, "delay_num").unwrap_or(0) as u16,
                    delay_den: field_u64(tree, cid, "delay_den").unwrap_or(0) as u16,
                    dispose_op: field_u64(tree, cid, "dispose_op").unwrap_or(0) as u8,
                    blend_op: field_u64(tree, cid, "blend_op").unwrap_or(0) as u8,
                    uses_default_image,
                    data_paths: Vec::new(),
                });
                current = Some(index);
            }
            "fdAT" => {
                if first_anim_order.is_none() {
                    first_anim_order = Some(this_order);
                }
                let sequence = field_u64(tree, cid, "sequence_number").unwrap_or(0) as u32;
                if sequence != sequence_pos {
                    model.issues.push(apng_issue(
                        "png.apng.sequence",
                        format!("expected sequence number {sequence_pos}, found {sequence}"),
                        &path,
                        n.span,
                    ));
                }
                sequence_pos = sequence_pos.wrapping_add(1);
                match current {
                    None => model.issues.push(apng_issue(
                        "png.apng.fdat_orphan",
                        "fdAT appears before any fcTL chunk",
                        &path,
                        n.span,
                    )),
                    Some(fi) => {
                        if model.frames[fi].uses_default_image {
                            model.issues.push(apng_issue(
                                "png.apng.fdat_default",
                                "fdAT cannot carry data for the default-image frame",
                                &path,
                                n.span,
                            ));
                        } else {
                            model.frames[fi].data_paths.push(path);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    model.default_image_is_frame = model.frames.iter().any(|f| f.uses_default_image);

    if first_anim_order.is_some() && model.actl.is_none() {
        model.issues.push(Issue::new(
            Severity::Error,
            "png.apng.missing_actl",
            "fcTL/fdAT chunks present but the acTL chunk is missing",
        ));
    }
    if let Some(actl) = &model.actl {
        if actl.num_frames as usize != model.frames.len() {
            model.issues.push(
                Issue::new(
                    Severity::Error,
                    "png.apng.frame_count",
                    format!(
                        "acTL num_frames is {} but {} fcTL chunk(s) are present",
                        actl.num_frames,
                        model.frames.len()
                    ),
                )
                .at_target(actl.path.clone()),
            );
        }
        if model.frames.is_empty() {
            model.issues.push(
                Issue::new(
                    Severity::Error,
                    "png.apng.no_frames",
                    "acTL declares an animation but no fcTL chunk is present",
                )
                .at_target(actl.path.clone()),
            );
        }
    }
    for f in &model.frames {
        if !f.uses_default_image && f.data_paths.is_empty() {
            model.issues.push(apng_issue(
                "png.apng.frame_data",
                "frame has no fdAT data chunks",
                &f.path,
                f.span,
            ));
        }
    }
    model
}

/// Append APNG cross-chunk validation issues to `issues` (parse hook).
pub fn validate_tree(tree: &StructureTree, issues: &mut Vec<Issue>) {
    issues.extend(scan_model(tree).issues);
}

// ---------------------------------------------------------------------------
// Raw chunk list (operation substrate)
// ---------------------------------------------------------------------------

/// One verbatim top-level entry: the signature, a complete chunk (header +
/// data + CRC), or post-IEND trailing bytes.
#[derive(Debug, Clone)]
struct RawEntry {
    label: String,
    bytes: Vec<u8>,
}

fn slice(bytes: &[u8], span: Span) -> Option<&[u8]> {
    let start = usize::try_from(span.start).ok()?;
    let end = usize::try_from(span.checked_end()?).ok()?;
    bytes.get(start..end)
}

/// Rebuild the tree from the current document if it is stale/absent.
fn ensure_tree(editor: &mut Editor, limits: &Limits) -> Result<(), ApngError> {
    if editor.tree_stale() || editor.tree().is_none() {
        let fresh = editor.materialize()?;
        let parsed = parse_png(&fresh, limits);
        editor.set_tree(parsed.tree);
    }
    Ok(())
}

/// Snapshot the document as an ordered list of verbatim entries. Fails on
/// malformed/truncated structure: frame ops require an intact chunk walk.
fn raw_entries(editor: &Editor) -> Result<Vec<RawEntry>, ApngError> {
    let bytes = editor.materialize()?;
    let Some(tree) = editor.tree() else { return Err(MutationError::NoTree.into()) };
    let root = tree.root();
    let Some(root_node) = tree.node(root) else { return Err(MutationError::NoTree.into()) };
    let mut entries = Vec::with_capacity(root_node.children.len());
    for &cid in &root_node.children {
        let Some(n) = tree.node(cid) else { continue };
        if n.flags.malformed {
            return Err(ApngError::Malformed("document contains malformed or truncated chunks"));
        }
        let label = n.label.clone();
        let Some(b) = slice(&bytes, n.span) else {
            return Err(ApngError::Malformed("structure span lies outside the document"));
        };
        if label == "signature" || label == "trailing" {
            entries.push(RawEntry { label, bytes: b.to_vec() });
            continue;
        }
        if !crate::png::chunks::is_chunk_type(&label) {
            return Err(ApngError::Malformed("unexpected non-chunk structure in the document"));
        }
        if b.len() < 12 {
            return Err(ApngError::Malformed("chunk is shorter than its header and CRC"));
        }
        let declared = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
        if b.len() != 12 + declared {
            return Err(ApngError::Malformed("chunk span does not match its declared length"));
        }
        entries.push(RawEntry { label, bytes: b.to_vec() });
    }
    Ok(entries)
}

fn rebuild(entries: &[RawEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    for e in entries {
        out.extend_from_slice(&e.bytes);
    }
    out
}

fn chunk_data(entry: &RawEntry) -> Option<&[u8]> {
    let b = &entry.bytes;
    if b.len() < 12 {
        return None;
    }
    let len = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    b.get(8..8 + len)
}

fn build_chunk_bytes(label: &str, data: &[u8]) -> Result<Vec<u8>, ApngError> {
    let ty: [u8; 4] = label.as_bytes().try_into().map_err(|_| ApngError::Malformed("invalid chunk label"))?;
    Ok(crate::png::chunks::build_chunk(&ty, data)?)
}

fn noop_outcome() -> OpOutcome {
    OpOutcome { seq: 0, kind: OpKind::Replace, range: Span::new(0, 0), extracted: None }
}

/// Apply a rebuilt chunk list as one atomic whole-file `RawReplace` and
/// re-parse (D015). Untouched chunks are byte-identical copies.
fn apply_rebuild(editor: &mut Editor, entries: &[RawEntry], limits: &Limits) -> Result<OpOutcome, ApngError> {
    let old = editor.materialize()?;
    let new = rebuild(entries);
    if new == old {
        return Ok(noop_outcome());
    }
    let out = editor.apply(&MutationOp::RawReplace { range: Span::new(0, old.len() as u64), bytes: new })?;
    let fresh = editor.materialize()?;
    let parsed = parse_png(&fresh, limits);
    editor.set_tree(parsed.tree);
    Ok(out)
}

fn require_png_skeleton(entries: &[RawEntry]) -> Result<(), ApngError> {
    let has = |l: &str| entries.iter().any(|e| e.label == l);
    if !has("IHDR") || !has("IDAT") || !has("IEND") {
        return Err(ApngError::Malformed("IHDR, IDAT and IEND are required"));
    }
    Ok(())
}

/// One frame in the raw entry list: `fcTL` index plus its data indices.
#[derive(Debug, Clone)]
struct RawFrame {
    fctl: usize,
    data: Vec<usize>,
    is_default: bool,
}

fn group_frames(entries: &[RawEntry]) -> Vec<RawFrame> {
    let mut frames: Vec<RawFrame> = Vec::new();
    let mut seen_idat = false;
    let mut default_taken = false;
    let mut current: Option<usize> = None;
    for (i, e) in entries.iter().enumerate() {
        match e.label.as_str() {
            "IDAT" => {
                seen_idat = true;
                if let Some(f) = current {
                    if frames[f].is_default {
                        frames[f].data.push(i);
                    }
                }
            }
            "fcTL" => {
                let is_default = !seen_idat && !default_taken;
                if !seen_idat {
                    default_taken = true;
                }
                frames.push(RawFrame { fctl: i, data: Vec::new(), is_default });
                current = Some(frames.len() - 1);
            }
            "fdAT" => {
                if let Some(f) = current {
                    frames[f].data.push(i);
                }
            }
            _ => {}
        }
    }
    frames
}

/// Patch the sequence number of one `fcTL`/`fdAT` entry and rebuild its CRC.
fn with_sequence(entry: &RawEntry, seq: u32) -> Result<RawEntry, ApngError> {
    let data = chunk_data(entry).ok_or(ApngError::Malformed("fcTL/fdAT chunk has no data"))?;
    if data.len() < 4 {
        return Err(ApngError::Malformed("fcTL/fdAT chunk is shorter than 4 bytes"));
    }
    let mut d = data.to_vec();
    d[0..4].copy_from_slice(&seq.to_be_bytes());
    Ok(RawEntry { label: entry.label.clone(), bytes: build_chunk_bytes(&entry.label, &d)? })
}

/// Renumber every `fcTL`/`fdAT` sequence number to its document position
/// (0, 1, 2, … in order).
fn renumber_entries(entries: &mut [RawEntry]) -> Result<(), ApngError> {
    let mut expected = 0u32;
    for e in entries.iter_mut() {
        if e.label == "fcTL" || e.label == "fdAT" {
            let current = chunk_data(e).and_then(|d| d.get(0..4)).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            if current != Some(expected) {
                *e = with_sequence(e, expected)?;
            }
            expected = expected.wrapping_add(1);
        }
    }
    Ok(())
}

/// Set `actl.num_frames`; create the chunk before IDAT when missing.
fn ensure_actl(entries: &mut Vec<RawEntry>, num_frames: u32) -> Result<(), ApngError> {
    if let Some(i) = entries.iter().position(|e| e.label == "acTL") {
        let data = chunk_data(&entries[i]).ok_or(ApngError::Malformed("acTL has no data"))?;
        if data.len() < 4 {
            return Err(ApngError::Malformed("acTL is shorter than 4 bytes"));
        }
        let mut d = data.to_vec();
        d[0..4].copy_from_slice(&num_frames.to_be_bytes());
        entries[i].bytes = build_chunk_bytes("acTL", &d)?;
        return Ok(());
    }
    let mut d = Vec::with_capacity(8);
    d.extend_from_slice(&num_frames.to_be_bytes());
    d.extend_from_slice(&0u32.to_be_bytes()); // num_plays: loop forever
    let entry = RawEntry { label: "acTL".into(), bytes: build_chunk_bytes("acTL", &d)? };
    let at = entries.iter().position(|e| e.label == "IDAT").unwrap_or(entries.len());
    entries.insert(at, entry);
    Ok(())
}

// ---------------------------------------------------------------------------
// Frame operations
// ---------------------------------------------------------------------------

/// Renumber all `fcTL`/`fdAT` sequence numbers to 0, 1, 2, … in document
/// order. One atomic undo step; a no-op when numbering is already correct.
pub fn renumber_sequences(editor: &mut Editor, limits: &Limits) -> Result<OpOutcome, ApngError> {
    ensure_tree(editor, limits)?;
    let mut entries = raw_entries(editor)?;
    require_png_skeleton(&entries)?;
    renumber_entries(&mut entries)?;
    apply_rebuild(editor, &entries, limits)
}

/// Delete frame `frame` (its `fcTL` and all of its `fdAT` chunks), then fix
/// `actl.num_frames` and renumber. The default-image frame is protected: its
/// data is the IDAT stream, which is the image itself. If this was the last
/// frame, the now-meaningless `acTL` is removed as well.
pub fn delete_frame(editor: &mut Editor, frame: usize, limits: &Limits) -> Result<OpOutcome, ApngError> {
    ensure_tree(editor, limits)?;
    let mut entries = raw_entries(editor)?;
    require_png_skeleton(&entries)?;
    let frames = group_frames(&entries);
    let f = frames.get(frame).ok_or(ApngError::FrameOutOfRange { index: frame, len: frames.len() })?;
    if f.is_default {
        return Err(ApngError::DefaultFrameProtected);
    }
    let mut remove = Vec::with_capacity(1 + f.data.len());
    remove.push(f.fctl);
    remove.extend_from_slice(&f.data);
    remove.sort_unstable();
    for i in remove.into_iter().rev() {
        entries.remove(i);
    }
    let remaining = frames.len() - 1;
    if remaining == 0 {
        if let Some(i) = entries.iter().position(|e| e.label == "acTL") {
            entries.remove(i);
        }
    } else {
        ensure_actl(&mut entries, remaining as u32)?;
    }
    renumber_entries(&mut entries)?;
    apply_rebuild(editor, &entries, limits)
}

/// Duplicate frame `frame` immediately after itself (its `fcTL` and all
/// `fdAT` data), then fix `actl.num_frames` and renumber. The default-image
/// frame cannot be duplicated: its data is the shared IDAT stream.
pub fn duplicate_frame(editor: &mut Editor, frame: usize, limits: &Limits) -> Result<OpOutcome, ApngError> {
    ensure_tree(editor, limits)?;
    let mut entries = raw_entries(editor)?;
    require_png_skeleton(&entries)?;
    let frames = group_frames(&entries);
    let f = frames.get(frame).ok_or(ApngError::FrameOutOfRange { index: frame, len: frames.len() })?;
    if f.is_default {
        return Err(ApngError::DefaultFrameNoDuplicate);
    }
    let mut indices = Vec::with_capacity(1 + f.data.len());
    indices.push(f.fctl);
    indices.extend_from_slice(&f.data);
    indices.sort_unstable();
    let insert_at = *indices.last().expect("non-empty") + 1;
    let copies: Vec<RawEntry> = indices.iter().map(|&i| entries[i].clone()).collect();
    for (k, c) in copies.into_iter().enumerate() {
        entries.insert(insert_at + k, c);
    }
    ensure_actl(&mut entries, (frames.len() + 1) as u32)?;
    renumber_entries(&mut entries)?;
    apply_rebuild(editor, &entries, limits)
}

/// Move frame `from` so that it becomes frame `to` (0-based, clamped to the
/// end). The default-image frame cannot be moved, and no frame may be moved
/// to a position before the IDAT stream (that would change which frame is the
/// default image).
pub fn move_frame(editor: &mut Editor, from: usize, to: usize, limits: &Limits) -> Result<OpOutcome, ApngError> {
    ensure_tree(editor, limits)?;
    let mut entries = raw_entries(editor)?;
    require_png_skeleton(&entries)?;
    let frames = group_frames(&entries);
    let f = frames.get(from).ok_or(ApngError::FrameOutOfRange { index: from, len: frames.len() })?;
    if f.is_default {
        return Err(ApngError::DefaultFrameNoMove);
    }
    let mut indices = Vec::with_capacity(1 + f.data.len());
    indices.push(f.fctl);
    indices.extend_from_slice(&f.data);
    indices.sort_unstable();
    let block: Vec<RawEntry> = indices.iter().map(|&i| entries[i].clone()).collect();
    for &i in indices.iter().rev() {
        entries.remove(i);
    }
    let remaining = group_frames(&entries);
    let to = to.min(remaining.len());
    let insert_at = if to == remaining.len() {
        entries.iter().rposition(|e| e.label == "IEND").ok_or(ApngError::Malformed("no IEND chunk"))?
    } else {
        remaining[to].fctl
    };
    let last_idat = entries.iter().rposition(|e| e.label == "IDAT").ok_or(ApngError::Malformed("no IDAT chunk"))?;
    if insert_at <= last_idat {
        return Err(ApngError::MoveBeforeIdat);
    }
    for (k, e) in block.into_iter().enumerate() {
        entries.insert(insert_at + k, e);
    }
    renumber_entries(&mut entries)?;
    apply_rebuild(editor, &entries, limits)
}

/// Caller-supplied frame specification for [`insert_frame`].
#[derive(Debug, Clone)]
pub struct FrameSpec<'a> {
    pub width: u32,
    pub height: u32,
    pub x_offset: u32,
    pub y_offset: u32,
    pub delay_num: u16,
    pub delay_den: u16,
    pub dispose_op: u8,
    pub blend_op: u8,
    /// Complete zlib stream of the frame's filtered scanlines.
    pub zlib_data: &'a [u8],
}

fn fctl_data(seq: u32, spec: &FrameSpec<'_>) -> [u8; 26] {
    let mut d = [0u8; 26];
    d[0..4].copy_from_slice(&seq.to_be_bytes());
    d[4..8].copy_from_slice(&spec.width.to_be_bytes());
    d[8..12].copy_from_slice(&spec.height.to_be_bytes());
    d[12..16].copy_from_slice(&spec.x_offset.to_be_bytes());
    d[16..20].copy_from_slice(&spec.y_offset.to_be_bytes());
    d[20..22].copy_from_slice(&spec.delay_num.to_be_bytes());
    d[22..24].copy_from_slice(&spec.delay_den.to_be_bytes());
    d[24] = spec.dispose_op;
    d[25] = spec.blend_op;
    d
}

/// Filtered-stream length for a frame of `w`×`h` pixels under `hdr`
/// (bit depth, color type and interlace method are inherited from IHDR).
fn expected_frame_len(hdr: &ImageHeader, w: u32, h: u32) -> Option<u64> {
    let mut total = 0u64;
    if hdr.interlace {
        for p in decode::adam7_passes(w, h) {
            let rb = decode::row_bytes(p.width, hdr.channels, hdr.depth)?;
            total = total.checked_add((p.height as u64).checked_mul(1 + rb)?)?;
        }
    } else {
        let rb = decode::row_bytes(w, hdr.channels, hdr.depth)?;
        total = (h as u64).checked_mul(1 + rb)?;
    }
    Some(total)
}

fn validate_frame_spec(hdr: &ImageHeader, spec: &FrameSpec<'_>) -> Result<(), ApngError> {
    if spec.width == 0 || spec.height == 0 {
        return Err(ApngError::InvalidFrame("width and height must be non-zero".into()));
    }
    if spec.dispose_op > 2 {
        return Err(ApngError::InvalidFrame(format!("dispose_op {} undefined (0..=2)", spec.dispose_op)));
    }
    if spec.blend_op > 1 {
        return Err(ApngError::InvalidFrame(format!("blend_op {} undefined (0..=1)", spec.blend_op)));
    }
    if u64::from(spec.x_offset) + u64::from(spec.width) > u64::from(hdr.width) {
        return Err(ApngError::InvalidFrame(format!(
            "x_offset {} + width {} exceeds canvas width {}",
            spec.x_offset, spec.width, hdr.width
        )));
    }
    if u64::from(spec.y_offset) + u64::from(spec.height) > u64::from(hdr.height) {
        return Err(ApngError::InvalidFrame(format!(
            "y_offset {} + height {} exceeds canvas height {}",
            spec.y_offset, spec.height, hdr.height
        )));
    }
    Ok(())
}

/// Append a frame at the end of the animation (before IEND). The zlib stream
/// is validated: it must inflate completely and to exactly the filtered
/// scanline length implied by IHDR and the frame rectangle. A missing `acTL`
/// is created before IDAT (`num_plays` = 0, loop forever); otherwise
/// `num_frames` is incremented. Sequence numbers are normalised afterwards.
pub fn insert_frame(editor: &mut Editor, spec: &FrameSpec<'_>, limits: &Limits) -> Result<OpOutcome, ApngError> {
    ensure_tree(editor, limits)?;
    let mut entries = raw_entries(editor)?;
    require_png_skeleton(&entries)?;
    let bytes = rebuild(&entries);
    let hdr = decode::image_header(&bytes).ok_or(ApngError::Malformed("missing or invalid IHDR"))?;
    validate_frame_spec(&hdr, spec)?;
    let expected = expected_frame_len(&hdr, spec.width, spec.height)
        .ok_or(ApngError::Malformed("frame size does not fit the address space"))?;
    let inflated = decode::tolerant_inflate(spec.zlib_data, limits);
    if !inflated.complete {
        let msg = inflated.issues.first().map(|i| i.message.clone()).unwrap_or_else(|| "incomplete zlib stream".into());
        return Err(ApngError::Inflate(msg));
    }
    if inflated.data.len() as u64 != expected {
        return Err(ApngError::UnexpectedFrameSize { expected: expected as usize, got: inflated.data.len() });
    }
    let frames_before = group_frames(&entries).len();
    let iend = entries.iter().rposition(|e| e.label == "IEND").ok_or(ApngError::Malformed("no IEND chunk"))?;
    let fctl = RawEntry { label: "fcTL".into(), bytes: build_chunk_bytes("fcTL", &fctl_data(0, spec))? };
    let mut fdat = Vec::with_capacity(4 + spec.zlib_data.len());
    fdat.extend_from_slice(&0u32.to_be_bytes());
    fdat.extend_from_slice(spec.zlib_data);
    let fdat = RawEntry { label: "fdAT".into(), bytes: build_chunk_bytes("fdAT", &fdat)? };
    entries.insert(iend, fctl);
    entries.insert(iend + 1, fdat);
    ensure_actl(&mut entries, (frames_before + 1) as u32)?;
    renumber_entries(&mut entries)?;
    apply_rebuild(editor, &entries, limits)
}

// ---------------------------------------------------------------------------
// Tests (generated fixtures only; TASK 3.10)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::fixture::{
        actl_data, apng_png, chunk, fctl_data, fdat_data, ihdr_data, minimal_png, scanlines_2x2_rgb, zlib_stream,
        SIGNATURE,
    };
    use crate::png::parse::parse_png;
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::tree::{NodeKind, PathTarget};
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    fn issue_codes(bytes: &[u8]) -> Vec<String> {
        parse_png(bytes, &Limits::default()).issues.into_iter().map(|i| i.code).collect()
    }

    fn has_code(codes: &[String], code: &str) -> bool {
        codes.iter().any(|c| c == code)
    }

    fn field_u32(tree: &StructureTree, path: &str) -> Option<u32> {
        let PathTarget::Field(nid, fi) = tree.resolve_path(path)? else { return None };
        let node = tree.node(nid)?;
        match &node.fields.get(fi)?.value {
            FieldValue::U8(v) => Some(u32::from(*v)),
            FieldValue::U16(v) => Some(u32::from(*v)),
            FieldValue::U32(v) => Some(*v),
            _ => None,
        }
    }

    /// APNG where every frame has a distinct `delay_num` (1, 2, 3, …) so
    /// reorderings are observable.
    fn numbered_apng(default_is_frame: bool, frames: usize) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        out.extend_from_slice(&chunk(b"acTL", &actl_data(frames as u32, 0)));
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let mut seq = 0u32;
        let mut delay = 1u16;
        if default_is_frame {
            out.extend_from_slice(&chunk(b"fcTL", &fctl_data(seq, 2, 2, 0, 0, delay, 10, 0, 0)));
            seq += 1;
            delay += 1;
            out.extend_from_slice(&chunk(b"IDAT", &stream));
        } else {
            out.extend_from_slice(&chunk(b"IDAT", &stream));
        }
        for _ in 0..frames - usize::from(default_is_frame) {
            out.extend_from_slice(&chunk(b"fcTL", &fctl_data(seq, 2, 2, 0, 0, delay, 10, 0, 0)));
            seq += 1;
            delay += 1;
            out.extend_from_slice(&chunk(b"fdAT", &fdat_data(seq, &stream)));
            seq += 1;
        }
        out.extend_from_slice(&chunk(b"IEND", &[]));
        out
    }

    fn delays(model: &ApngModel) -> Vec<u16> {
        model.frames.iter().map(|f| f.delay_num).collect()
    }

    #[test]
    fn apng_fields_and_model_default_is_frame() {
        let bytes = apng_png(true, 2, true);
        let out = parse_png(&bytes, &Limits::default());
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_frames"), Some(2));
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_plays"), Some(3));
        assert_eq!(field_u32(&out.tree, "png/fcTL[0]/sequence_number"), Some(0));
        assert_eq!(field_u32(&out.tree, "png/fcTL[0]/width"), Some(2));
        assert_eq!(field_u32(&out.tree, "png/fcTL[0]/delay_num"), Some(1));
        // dispose_op / blend_op are enums with names.
        let PathTarget::Field(nid, fi) = out.tree.resolve_path("png/fcTL[0]/dispose_op").unwrap() else { panic!() };
        match &out.tree.node(nid).unwrap().fields[fi].value {
            FieldValue::Enum { raw, name } => {
                assert_eq!(*raw, 0);
                assert_eq!(name.as_deref(), Some("none"));
            }
            v => panic!("unexpected {v:?}"),
        }
        // fdAT sequence + opaque frame_data child under its data payload.
        assert_eq!(field_u32(&out.tree, "png/fdAT[0]/sequence_number"), Some(2));
        let PathTarget::Node(dn) = out.tree.resolve_path("png/fdAT[0]/data").unwrap() else { panic!() };
        let data_node = out.tree.node(dn).unwrap();
        assert_eq!(data_node.children.len(), 1);
        let child = out.tree.node(data_node.children[0]).unwrap();
        assert_eq!(child.label, "frame_data");
        assert_eq!(child.kind, NodeKind::Payload);

        let model = scan_model(&out.tree);
        assert_eq!(model.frames.len(), 2);
        assert!(model.default_image_is_frame);
        assert!(model.frames[0].uses_default_image);
        assert_eq!(model.frames[0].data_paths, vec!["png/IDAT[0]".to_string()]);
        assert!(!model.frames[1].uses_default_image);
        assert_eq!(model.frames[1].data_paths.len(), 2); // multi-fdAT split
        assert_eq!(model.actl.as_ref().unwrap().num_plays, 3);
        assert!(model.issues.is_empty(), "{:?}", model.issues);
    }

    #[test]
    fn apng_default_image_not_in_animation() {
        let bytes = apng_png(false, 2, false);
        let out = parse_png(&bytes, &Limits::default());
        let model = scan_model(&out.tree);
        assert_eq!(model.frames.len(), 2);
        assert!(!model.default_image_is_frame);
        assert!(model.frames.iter().all(|f| !f.uses_default_image));
        assert_eq!(model.frames[0].data_paths, vec!["png/fdAT[0]".to_string()]);
        assert_eq!(model.frames[1].data_paths, vec!["png/fdAT[1]".to_string()]);
        assert!(model.issues.is_empty(), "{:?}", model.issues);
        assert!(!has_code(&issue_codes(&bytes), "png.apng.missing_actl"));
    }

    #[test]
    fn apng_round_trip_preserves_every_byte() {
        for (default, frames, multi) in [(true, 2, true), (false, 3, false), (true, 1, false)] {
            let bytes = apng_png(default, frames, multi);
            let mut ed = editor_for(&bytes);
            let exported = crate::png::PngAdapter.serialize(&ed).unwrap();
            assert_eq!(exported, bytes, "serialize(parse(b)) == b");
            // Ops leave the untouched file byte-identical when renumbered.
            renumber_sequences(&mut ed, &Limits::default()).unwrap();
            assert_eq!(ed.materialize().unwrap(), bytes);
        }
    }

    #[test]
    fn apng_validation_issues() {
        // Missing acTL.
        let mut no_actl = SIGNATURE.to_vec();
        no_actl.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        no_actl.extend_from_slice(&chunk(b"fcTL", &fctl_data(0, 2, 2, 0, 0, 1, 10, 0, 0)));
        no_actl.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        no_actl.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&no_actl);
        assert!(has_code(&codes, "png.apng.missing_actl"), "{codes:?}");

        // Frame-count mismatch.
        let mut mismatch = apng_png(true, 2, false);
        mismatch.clear();
        mismatch.extend_from_slice(&SIGNATURE);
        mismatch.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        mismatch.extend_from_slice(&chunk(b"acTL", &actl_data(5, 0)));
        mismatch.extend_from_slice(&chunk(b"fcTL", &fctl_data(0, 2, 2, 0, 0, 1, 10, 0, 0)));
        mismatch.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        mismatch.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&mismatch);
        assert!(has_code(&codes, "png.apng.frame_count"), "{codes:?}");

        // Sequence gap (second fcTL claims 7).
        let mut gap = apng_png(false, 2, false);
        gap.clear();
        gap.extend_from_slice(&SIGNATURE);
        gap.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        gap.extend_from_slice(&chunk(b"acTL", &actl_data(2, 0)));
        gap.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        gap.extend_from_slice(&chunk(b"fcTL", &fctl_data(0, 2, 2, 0, 0, 1, 10, 0, 0)));
        gap.extend_from_slice(&chunk(b"fdAT", &fdat_data(1, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        gap.extend_from_slice(&chunk(b"fcTL", &fctl_data(7, 2, 2, 0, 0, 1, 10, 0, 0)));
        gap.extend_from_slice(&chunk(b"fdAT", &fdat_data(8, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        gap.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&gap);
        assert!(has_code(&codes, "png.apng.sequence"), "{codes:?}");

        // fdAT before any fcTL.
        let mut orphan = SIGNATURE.to_vec();
        orphan.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        orphan.extend_from_slice(&chunk(b"acTL", &actl_data(1, 0)));
        orphan.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        orphan.extend_from_slice(&chunk(b"fdAT", &fdat_data(0, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        orphan.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&orphan);
        assert!(has_code(&codes, "png.apng.fdat_orphan"), "{codes:?}");

        // Multiple fcTL before IDAT.
        let mut multi = SIGNATURE.to_vec();
        multi.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        multi.extend_from_slice(&chunk(b"acTL", &actl_data(2, 0)));
        multi.extend_from_slice(&chunk(b"fcTL", &fctl_data(0, 2, 2, 0, 0, 1, 10, 0, 0)));
        multi.extend_from_slice(&chunk(b"fcTL", &fctl_data(1, 2, 2, 0, 0, 1, 10, 0, 0)));
        multi.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        multi.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&multi);
        assert!(has_code(&codes, "png.apng.default_multiple"), "{codes:?}");
    }

    #[test]
    fn apng_content_issues() {
        // Bad dispose_op.
        let mut bad = apng_png(false, 1, false);
        bad.clear();
        bad.extend_from_slice(&SIGNATURE);
        bad.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        bad.extend_from_slice(&chunk(b"acTL", &actl_data(1, 0)));
        bad.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        bad.extend_from_slice(&chunk(b"fcTL", &fctl_data(0, 2, 2, 0, 0, 1, 10, 9, 0)));
        bad.extend_from_slice(&chunk(b"fdAT", &fdat_data(1, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        bad.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&bad);
        assert!(has_code(&codes, "png.apng.dispose_op"), "{codes:?}");

        // Wrong fcTL length.
        let mut short = SIGNATURE.to_vec();
        short.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        short.extend_from_slice(&chunk(b"acTL", &actl_data(1, 0)));
        short.extend_from_slice(&chunk(b"fcTL", &[0u8; 10]));
        short.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        short.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&short);
        assert!(has_code(&codes, "png.apng.fctl_length"), "{codes:?}");

        // Frame rectangle outside the 2x2 canvas.
        let mut oob = apng_png(false, 1, false);
        oob.clear();
        oob.extend_from_slice(&SIGNATURE);
        oob.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        oob.extend_from_slice(&chunk(b"acTL", &actl_data(1, 0)));
        oob.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        oob.extend_from_slice(&chunk(b"fcTL", &fctl_data(0, 5, 5, 0, 0, 1, 10, 0, 0)));
        oob.extend_from_slice(&chunk(b"IEND", &[]));
        let codes = issue_codes(&oob);
        assert!(has_code(&codes, "png.apng.frame_rect"), "{codes:?}");
    }

    #[test]
    fn renumber_fixes_scrambled_sequences_and_undo_restores() {
        // Scramble: rebuild the two fcTL chunks with bogus sequence numbers.
        let mut scrambled = SIGNATURE.to_vec();
        scrambled.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
        scrambled.extend_from_slice(&chunk(b"acTL", &actl_data(2, 3)));
        scrambled.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
        scrambled.extend_from_slice(&chunk(b"fcTL", &fctl_data(40, 2, 2, 0, 0, 1, 10, 0, 0)));
        scrambled.extend_from_slice(&chunk(b"fdAT", &fdat_data(41, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        scrambled.extend_from_slice(&chunk(b"fdAT", &fdat_data(99, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        scrambled.extend_from_slice(&chunk(b"fcTL", &fctl_data(7, 2, 2, 0, 0, 1, 10, 0, 0)));
        scrambled.extend_from_slice(&chunk(b"fdAT", &fdat_data(8, &zlib_stream(&scanlines_2x2_rgb(), 6))));
        scrambled.extend_from_slice(&chunk(b"IEND", &[]));
        let bytes = scrambled;
        let mut ed = editor_for(&bytes);
        assert!(has_code(&issue_codes(&bytes), "png.apng.sequence"));
        renumber_sequences(&mut ed, &Limits::default()).unwrap();
        let fixed = ed.materialize().unwrap();
        assert!(!has_code(&issue_codes(&fixed), "png.apng.sequence"));
        let out = parse_png(&fixed, &Limits::default());
        let model = scan_model(&out.tree);
        let seqs: Vec<u32> = model.frames.iter().map(|f| f.sequence).collect();
        // Sequence numbers are shared by fcTL and fdAT: frame 1's fcTL is 3.
        assert_eq!(seqs, vec![0, 3]);
        assert_eq!(field_u32(&out.tree, "png/fdAT[0]/sequence_number"), Some(1));
        assert_eq!(field_u32(&out.tree, "png/fdAT[1]/sequence_number"), Some(2));
        assert_eq!(field_u32(&out.tree, "png/fdAT[2]/sequence_number"), Some(4));
        // Undo restores the scrambled bytes exactly.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn delete_frame_removes_data_and_updates_count() {
        let bytes = apng_png(false, 3, false);
        let mut ed = editor_for(&bytes);
        delete_frame(&mut ed, 1, &Limits::default()).unwrap();
        let out = parse_png(&ed.materialize().unwrap(), &Limits::default());
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_frames"), Some(2));
        let model = scan_model(&out.tree);
        assert_eq!(model.frames.len(), 2);
        assert!(model.issues.is_empty(), "{:?}", model.issues);
        assert_eq!(field_u32(&out.tree, "png/fcTL[0]/sequence_number"), Some(0));
        assert_eq!(field_u32(&out.tree, "png/fdAT[0]/sequence_number"), Some(1));
        assert_eq!(field_u32(&out.tree, "png/fcTL[1]/sequence_number"), Some(2));
        assert_eq!(field_u32(&out.tree, "png/fdAT[1]/sequence_number"), Some(3));
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn delete_frame_protects_default_image_and_can_remove_last_frame() {
        // Default-image frame is protected.
        let bytes = apng_png(true, 2, false);
        let mut ed = editor_for(&bytes);
        assert!(matches!(delete_frame(&mut ed, 0, &Limits::default()), Err(ApngError::DefaultFrameProtected)));

        // Deleting the only non-default frame removes the meaningless acTL.
        let bytes = apng_png(false, 1, false);
        let mut ed = editor_for(&bytes);
        delete_frame(&mut ed, 0, &Limits::default()).unwrap();
        let out = parse_png(&ed.materialize().unwrap(), &Limits::default());
        assert!(out.tree.resolve_path("png/acTL[0]").is_none());
        let model = scan_model(&out.tree);
        assert!(model.frames.is_empty());
        assert!(model.issues.is_empty(), "{:?}", model.issues);
    }

    #[test]
    fn duplicate_frame_copies_data_and_renumbers() {
        let bytes = apng_png(false, 2, true);
        let mut ed = editor_for(&bytes);
        duplicate_frame(&mut ed, 1, &Limits::default()).unwrap();
        let out = parse_png(&ed.materialize().unwrap(), &Limits::default());
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_frames"), Some(3));
        let model = scan_model(&out.tree);
        assert_eq!(model.frames.len(), 3);
        assert_eq!(model.frames[1].data_paths.len(), 2);
        assert_eq!(model.frames[2].data_paths.len(), 2);
        assert!(model.issues.is_empty(), "{:?}", model.issues);
        // Default frame cannot be duplicated.
        let bytes = apng_png(true, 2, false);
        let mut ed = editor_for(&bytes);
        assert!(matches!(duplicate_frame(&mut ed, 0, &Limits::default()), Err(ApngError::DefaultFrameNoDuplicate)));
    }

    #[test]
    fn move_frame_reorders_and_rejects_before_idat() {
        let bytes = numbered_apng(false, 3);
        let mut ed = editor_for(&bytes);
        let model = scan_model(&parse_png(&bytes, &Limits::default()).tree);
        assert_eq!(delays(&model), vec![1, 2, 3]);
        move_frame(&mut ed, 2, 0, &Limits::default()).unwrap();
        let out = parse_png(&ed.materialize().unwrap(), &Limits::default());
        let model = scan_model(&out.tree);
        assert_eq!(delays(&model), vec![3, 1, 2]);
        assert!(model.issues.is_empty(), "{:?}", model.issues);

        // Default-image frame cannot be moved.
        let bytes = numbered_apng(true, 2);
        let mut ed = editor_for(&bytes);
        assert!(matches!(move_frame(&mut ed, 0, 1, &Limits::default()), Err(ApngError::DefaultFrameNoMove)));

        // Moving a frame to the position before IDAT would displace the
        // default image: refused.
        let mut ed = editor_for(&bytes);
        assert!(matches!(move_frame(&mut ed, 1, 0, &Limits::default()), Err(ApngError::MoveBeforeIdat)));
    }

    #[test]
    fn insert_frame_appends_valid_frame_and_creates_actl() {
        let bytes = apng_png(false, 1, false);
        let mut ed = editor_for(&bytes);
        let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
        let spec = FrameSpec {
            width: 2,
            height: 2,
            x_offset: 0,
            y_offset: 0,
            delay_num: 7,
            delay_den: 10,
            dispose_op: 1,
            blend_op: 1,
            zlib_data: &stream,
        };
        insert_frame(&mut ed, &spec, &Limits::default()).unwrap();
        let out = parse_png(&ed.materialize().unwrap(), &Limits::default());
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_frames"), Some(2));
        let model = scan_model(&out.tree);
        assert_eq!(model.frames.len(), 2);
        assert_eq!(model.frames[1].delay_num, 7);
        assert_eq!(model.frames[1].dispose_op, 1);
        assert!(model.issues.is_empty(), "{:?}", model.issues);

        // No acTL yet (plain PNG): insertion creates one before IDAT.
        let mut ed = editor_for(&minimal_png());
        insert_frame(&mut ed, &spec, &Limits::default()).unwrap();
        let out = parse_png(&ed.materialize().unwrap(), &Limits::default());
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_frames"), Some(1));
        assert_eq!(field_u32(&out.tree, "png/acTL[0]/num_plays"), Some(0));
        let model = scan_model(&out.tree);
        assert_eq!(model.frames.len(), 1);
        assert!(!model.default_image_is_frame);
        assert!(model.issues.is_empty(), "{:?}", model.issues);
    }

    #[test]
    fn insert_frame_rejects_bad_data_and_geometry() {
        let bytes = apng_png(false, 1, false);
        let mut ed = editor_for(&bytes);
        let good = zlib_stream(&scanlines_2x2_rgb(), 6);
        // Wrong decoded size (a 1x1 stream is too short for a 2x2 frame).
        let short = zlib_stream(&[0, 1, 2, 3], 6);
        let spec = FrameSpec {
            width: 2,
            height: 2,
            x_offset: 0,
            y_offset: 0,
            delay_num: 1,
            delay_den: 10,
            dispose_op: 0,
            blend_op: 0,
            zlib_data: &short,
        };
        assert!(matches!(
            insert_frame(&mut ed, &spec, &Limits::default()),
            Err(ApngError::UnexpectedFrameSize { .. })
        ));
        // Not a zlib stream at all.
        let junk = b"not zlib";
        let spec = FrameSpec { zlib_data: junk, ..spec };
        let _ = &good;
        assert!(matches!(insert_frame(&mut ed, &spec, &Limits::default()), Err(ApngError::Inflate(_))));
        // Geometry outside the canvas.
        let spec = FrameSpec { width: 3, height: 2, zlib_data: &good, ..spec };
        assert!(matches!(insert_frame(&mut ed, &spec, &Limits::default()), Err(ApngError::InvalidFrame(_))));
        // Undefined dispose operator.
        let spec = FrameSpec { width: 2, height: 2, dispose_op: 9, zlib_data: &good, ..spec };
        assert!(matches!(insert_frame(&mut ed, &spec, &Limits::default()), Err(ApngError::InvalidFrame(_))));
    }

    #[test]
    fn frame_ops_reject_malformed_documents() {
        // Truncated chunk -> malformed node -> ops refuse.
        let mut bytes = apng_png(false, 2, false);
        bytes.truncate(bytes.len() - 20);
        let mut ed = editor_for(&bytes);
        assert!(matches!(renumber_sequences(&mut ed, &Limits::default()), Err(ApngError::Malformed(_))));
    }
}
