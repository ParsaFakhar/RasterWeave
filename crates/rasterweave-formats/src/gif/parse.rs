//! GIF87a/89a total parse (F027; inventory G01–G29; GIF89a spec S10).
//!
//! Lossless structural walk: header, logical screen descriptor (packed
//! flags as bit fields), global/local color tables with per-entry nodes,
//! image descriptors, LZW min-code-size + sub-block chains (payload opaque
//! until F029), graphic-control / plain-text / comment / application
//! extensions (NETSCAPE2.0 loop count exposed), unknown extensions verbatim,
//! trailer and trailing data. Every disagreement is an issue, never a silent
//! repair; truncated regions become malformed nodes that preserve bytes.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! root children cover the whole file; parse is total (never panics).

use rasterweave_core::adapter::{AdapterId, Confidence, FormatAdapter, ParseOutcome, Sniff};
use rasterweave_core::document::Document;
use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::preview::{PreviewLimits, PreviewOutcome};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, PathTarget, Span, StructureTree, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

const GIF87A: &[u8; 6] = b"GIF87a";
const GIF89A: &[u8; 6] = b"GIF89a";

/// The GIF format adapter (`gif@1`).
pub struct GifAdapter;

impl FormatAdapter for GifAdapter {
    fn id(&self) -> AdapterId {
        "gif@1".into()
    }

    fn extensions(&self) -> &[&'static str] {
        &["gif"]
    }

    fn sniff(&self, head: &[u8]) -> Sniff {
        if head.starts_with(GIF87A) || head.starts_with(GIF89A) {
            return Sniff::new(Confidence::Certain, "GIF87a/GIF89a signature");
        }
        if head.starts_with(b"GIF8") {
            return Sniff::new(Confidence::Probable, "GIF8 family signature");
        }
        Sniff::none()
    }

    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome {
        parse_gif(bytes, limits)
    }

    fn apply(&self, editor: &mut Editor, op: &MutationOp) -> Result<Option<OpOutcome>, MutationError> {
        // F028: sub-block `data` edits in Preserve mode keep the chain
        // well-formed — the length prefix is rebuilt and >255-byte data
        // splits into multiple sub-blocks (GIF has no export-time length
        // policy). Other modes leave the prefix untouched (D021).
        if let MutationOp::SetField { target, value: FieldValue::Bytes(data) } = op {
            if editor.policies().mode == ValidityMode::Preserve {
                let span = editor.tree().and_then(|tree| {
                    let PathTarget::Field(nid, fi) = tree.resolve_path(target)? else { return None };
                    let node = tree.node(nid)?;
                    let field = node.fields.get(fi)?;
                    (node.label == "sub_block" && field.name == "data").then_some(node.span)
                });
                if let Some(span) = span {
                    if data.is_empty() {
                        return Err(MutationError::UnsupportedValue {
                            target: target.clone(),
                            what: "sub-block data must be non-empty (a zero-length block is the chain terminator); delete the sub-block instead",
                        });
                    }
                    if span.len == 0 {
                        return Err(MutationError::EmptyTarget { target: target.clone() });
                    }
                    let mut bytes = Vec::with_capacity(data.len() + data.len() / 255 + 1);
                    for chunk in data.chunks(255) {
                        bytes.push(chunk.len() as u8);
                        bytes.extend_from_slice(chunk);
                    }
                    return Ok(Some(editor.apply(&MutationOp::RawReplace { range: span, bytes })?));
                }
            }
        }
        // Enforce GIF block ordering on adapter-dispatched structural ops
        // in Preserve mode (F028); the generic engine performs the mutation.
        crate::gif::edit::validate_op(editor, op)?;
        Ok(None)
    }

    /// Best-effort first-frame preview (F029); full disposal/blending
    /// compositing arrives with F030. Decoding never gates editing.
    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
        match doc.materialize() {
            Ok(bytes) => crate::gif::decode::preview_gif(&bytes, lim),
            Err(e) => PreviewOutcome::failed(vec![Issue::new(Severity::Error, "gif.preview", e.to_string())]),
        }
    }
}

fn u16_le(bytes: &[u8], at: u64) -> Option<u16> {
    let i = usize::try_from(at).ok()?;
    let b = bytes.get(i..i + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Walk a sub-block chain from `start`; returns the offset just past the
/// 0x00 terminator, or `None` when the chain runs off the file.
fn walk_chain(bytes: &[u8], start: u64, file_len: u64) -> Option<u64> {
    let mut at = start;
    loop {
        let i = usize::try_from(at).ok()?;
        let len = *bytes.get(i)? as u64;
        if len == 0 {
            return Some(at + 1);
        }
        at = at.checked_add(1 + len)?;
        if at > file_len {
            return None;
        }
    }
}

/// Node-budgeted add (same pattern as bmp). `None` means the caller must
/// cover the remaining bytes verbatim and finish.
fn add_node(
    b: &mut TreeBuilder,
    nodes: &mut u64,
    limits: &Limits,
    issues: &mut Vec<Issue>,
    parent: NodeId,
    kind: NodeKind,
    label: &str,
    span: Span,
    flags: NodeFlags,
) -> Option<NodeId> {
    *nodes += 1;
    if let Err(e) = limits.check_nodes(*nodes) {
        issues.push(e.into());
        return None;
    }
    match b.add_node(parent, kind, label, span, flags) {
        Ok(id) => Some(id),
        Err(e) => {
            issues.push(Issue::new(Severity::Error, "gif.tree", e.to_string()));
            None
        }
    }
}

fn finish(b: TreeBuilder, issues: Vec<Issue>) -> ParseOutcome {
    match b.build() {
        Ok(tree) => ParseOutcome::new(tree, issues),
        Err(e) => {
            let mut issues = issues;
            issues.push(Issue::new(Severity::Error, "gif.tree", e.to_string()));
            ParseOutcome::new(verbatim_tree(0, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues)
        }
    }
}

fn bail_verbatim(mut b: TreeBuilder, root: NodeId, from: u64, file_len: u64, issues: Vec<Issue>) -> ParseOutcome {
    if from < file_len {
        let _ = b.add_node(root, NodeKind::Opaque, "unknown", Span::new(from, file_len - from), NodeFlags { unknown: true, ..NodeFlags::default() });
    }
    finish(b, issues)
}

fn verbatim_tree(len: u64, kind: NodeKind, label: &str, flags: NodeFlags) -> StructureTree {
    let mut b = TreeBuilder::new("gif", Span::new(0, len)).expect("constant valid root label");
    let root = b.root_id();
    let _ = b.add_node(root, kind, label, Span::new(0, len), flags);
    b.build().expect("two-node tree integrity")
}

/// Add one interpreted bit-run field of a packed byte.
fn add_bits(b: &mut TreeBuilder, node: NodeId, name: &str, at: u64, packed: u8, shift: u8, width: u8) {
    let mask = (1u16 << width) - 1;
    let raw = u64::from((packed >> shift) & mask as u8);
    let _ = b.add_field(node, Field::new(name, Span::new(at, 1), FieldValue::Bits { raw, width }).with_bit_offset(shift));
}

/// Color-table entries (RGB triples) as child nodes; budget-gated like bmp
/// palettes (the container span already covers every byte).
fn decorate_color_table(
    b: &mut TreeBuilder,
    nodes: &mut u64,
    limits: &Limits,
    issues: &mut Vec<Issue>,
    table: NodeId,
    bytes: &[u8],
    at: u64,
    count: u64,
    path: &str,
) {
    if nodes.saturating_add(count) > limits.max_nodes {
        issues.push(Issue::new(Severity::Warning, "gif.palette_nodes", format!("{count} color entries exceed the node budget; table bytes preserved, entry interpretation skipped")).at_target(path));
        return;
    }
    for i in 0..count {
        let entry_at = at + i * 3;
        let Some(entry) = add_node(b, nodes, limits, issues, table, NodeKind::Structure, "entry", Span::new(entry_at, 3), NodeFlags::default()) else {
            break;
        };
        for (k, name) in ["r", "g", "b"].iter().enumerate() {
            let off = entry_at + k as u64;
            if let Some(&v) = bytes.get(usize::try_from(off).unwrap_or(usize::MAX)) {
                let _ = b.add_field(entry, Field::new(*name, Span::new(off, 1), FieldValue::U8(v)).with_endian(Endian::Little));
            }
        }
    }
}

/// Sub-block children for an extension whose fixed header ends at
/// `chain_start`; the chain terminator becomes a 1-byte child. Returns the
/// block node ids (empty when the budget ran out; the parent covers bytes).
fn add_sub_blocks(
    b: &mut TreeBuilder,
    nodes: &mut u64,
    limits: &Limits,
    issues: &mut Vec<Issue>,
    parent: NodeId,
    bytes: &[u8],
    chain_start: u64,
    chain_end: u64,
) -> Vec<NodeId> {
    let mut ids = Vec::new();
    let mut at = chain_start;
    while at < chain_end {
        let i = usize::try_from(at).unwrap_or(usize::MAX);
        let len = match bytes.get(i) {
            Some(&l) => u64::from(l),
            None => break,
        };
        if len == 0 {
            let _ = add_node(b, nodes, limits, issues, parent, NodeKind::Structure, "terminator", Span::new(at, 1), NodeFlags::default());
            break;
        }
        let Some(sb) = add_node(b, nodes, limits, issues, parent, NodeKind::Structure, "sub_block", Span::new(at, 1 + len), NodeFlags::default()) else {
            break;
        };
        let _ = b.add_field(sb, Field::new("length", Span::new(at, 1), FieldValue::U8(len as u8)).with_endian(Endian::Little));
        let data_start = at + 1;
        let data = bytes.get(i + 1..i + 1 + len as usize).unwrap_or_default().to_vec();
        let _ = b.add_field(sb, Field::new("data", Span::new(data_start, len), FieldValue::Bytes(data)));
        ids.push(sb);
        at += 1 + len;
    }
    ids
}

/// Total GIF parse. See module docs for the preservation contract.
pub fn parse_gif(bytes: &[u8], limits: &Limits) -> ParseOutcome {
    let file_len = bytes.len() as u64;
    let mut issues: Vec<Issue> = Vec::new();

    if let Err(e) = limits.check_file(file_len) {
        issues.push(e.into());
        return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues);
    }
    let mut b = match TreeBuilder::new("gif", Span::new(0, file_len)) {
        Ok(b) => b,
        Err(e) => {
            issues.push(Issue::new(Severity::Error, "gif.tree", e.to_string()));
            return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues);
        }
    };
    let root = b.root_id();
    let mut nodes: u64 = 1;

    // --- Header (G01) ---
    if file_len < 6 {
        if file_len > 0 {
            let _ = b.add_node(root, NodeKind::Malformed, "header", Span::new(0, file_len), NodeFlags { malformed: true, ..NodeFlags::default() });
        }
        issues.push(Issue::new(Severity::Error, "gif.truncated", format!("file shorter than the 6-byte GIF signature ({file_len} bytes)")).at_span(Span::new(0, file_len)));
        return finish(b, issues);
    }
    let sig = &bytes[0..6];
    let known = sig == GIF87A || sig == GIF89A;
    let Some(hdr) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, "header", Span::new(0, 6), NodeFlags { unknown: !known, malformed: !known, ..NodeFlags::default() }) else {
        return bail_verbatim(b, root, 0, file_len, issues);
    };
    let _ = b.add_field(hdr, Field::new("version", Span::new(0, 6), FieldValue::Text(String::from_utf8_lossy(sig).into_owned())));
    if !known {
        issues.push(Issue::new(Severity::Error, "gif.signature", format!("not a GIF87a/GIF89a signature: {:?}", String::from_utf8_lossy(sig))).at_span(Span::new(0, 6)));
    }

    // --- Logical screen descriptor (G02–G05) ---
    if file_len < 13 {
        let _ = b.add_node(root, NodeKind::Malformed, "logical_screen_descriptor", Span::new(6, file_len - 6), NodeFlags { malformed: true, ..NodeFlags::default() });
        issues.push(Issue::new(Severity::Error, "gif.truncated", format!("logical screen descriptor truncated: {} of 7 bytes", file_len - 6)).at_span(Span::new(6, file_len - 6)));
        return finish(b, issues);
    }
    let Some(lsd) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, "logical_screen_descriptor", Span::new(6, 7), NodeFlags::default()) else {
        return bail_verbatim(b, root, 6, file_len, issues);
    };
    let canvas_w = u16_le(bytes, 6).unwrap_or(0);
    let canvas_h = u16_le(bytes, 8).unwrap_or(0);
    let packed = bytes[10];
    let _ = b.add_field(lsd, Field::new("width", Span::new(6, 2), FieldValue::U16(canvas_w)).with_endian(Endian::Little));
    let _ = b.add_field(lsd, Field::new("height", Span::new(8, 2), FieldValue::U16(canvas_h)).with_endian(Endian::Little));
    let _ = b.add_field(lsd, Field::new("packed", Span::new(10, 1), FieldValue::U8(packed)).with_endian(Endian::Little));
    add_bits(&mut b, lsd, "gct_flag", 10, packed, 7, 1);
    add_bits(&mut b, lsd, "color_resolution", 10, packed, 4, 3);
    add_bits(&mut b, lsd, "sort_flag", 10, packed, 3, 1);
    add_bits(&mut b, lsd, "gct_size", 10, packed, 0, 3);
    let _ = b.add_field(lsd, Field::new("background_color_index", Span::new(11, 1), FieldValue::U8(bytes[11])).with_endian(Endian::Little));
    let _ = b.add_field(lsd, Field::new("pixel_aspect_ratio", Span::new(12, 1), FieldValue::U8(bytes[12])).with_endian(Endian::Little));
    let mut cursor = 13u64;

    // --- Global color table (G06) ---
    if packed & 0x80 != 0 {
        let count = 2u64 << (packed & 7); // 2^(size+1)
        let gct_bytes = count * 3;
        if cursor + gct_bytes > file_len {
            let _ = b.add_node(root, NodeKind::Malformed, "global_color_table", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
            issues.push(Issue::new(Severity::Error, "gif.truncated", format!("global color table declares {count} entries ({gct_bytes} bytes) but only {} present", file_len - cursor)).at_span(Span::new(cursor, file_len - cursor)));
            return finish(b, issues);
        }
        let Some(gct) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Container, "global_color_table", Span::new(cursor, gct_bytes), NodeFlags::default()) else {
            return bail_verbatim(b, root, cursor, file_len, issues);
        };
        decorate_color_table(&mut b, &mut nodes, limits, &mut issues, gct, bytes, cursor, count, "gif/global_color_table");
        cursor += gct_bytes;
    }

    // --- Block walk (G07–G22, G28) ---
    loop {
        if cursor >= file_len {
            issues.push(Issue::new(Severity::Warning, "gif.trailer", "file ended without a trailer byte (0x3B)").at_span(Span::new(file_len, 0)));
            break;
        }
        let introducer = bytes[usize::try_from(cursor).unwrap_or(usize::MAX)];
        match introducer {
            0x3B => {
                let Some(_tr) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, "trailer", Span::new(cursor, 1), NodeFlags::default()) else {
                    return bail_verbatim(b, root, cursor, file_len, issues);
                };
                cursor += 1;
                if cursor < file_len {
                    let Some(_tail) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Trailing, "trailing", Span::new(cursor, file_len - cursor), NodeFlags { trailing: true, ..NodeFlags::default() }) else {
                        return bail_verbatim(b, root, cursor, file_len, issues);
                    };
                    issues.push(Issue::new(Severity::Info, "gif.trailing", format!("{} byte(s) after the trailer preserved verbatim", file_len - cursor)).at_span(Span::new(cursor, file_len - cursor)));
                }
                break;
            }
            0x2C => {
                // Image block: descriptor (10) + optional LCT + min code
                // size + sub-block chain. Locate the end before adding.
                if cursor + 10 > file_len {
                    let _ = b.add_node(root, NodeKind::Malformed, "image", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    issues.push(Issue::new(Severity::Error, "gif.truncated", "image descriptor truncated").at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                }
                let dpacked = bytes[usize::try_from(cursor + 9).unwrap_or(usize::MAX)];
                let lct_bytes = if dpacked & 0x80 != 0 { (2u64 << (dpacked & 7)) * 3 } else { 0 };
                let data_at = cursor + 10 + lct_bytes;
                if data_at >= file_len {
                    let _ = b.add_node(root, NodeKind::Malformed, "image", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    issues.push(Issue::new(Severity::Error, "gif.truncated", "image data truncated before the LZW minimum code size").at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                }
                let Some(chain_end) = walk_chain(bytes, data_at + 1, file_len) else {
                    let _ = b.add_node(root, NodeKind::Malformed, "image", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    issues.push(Issue::new(Severity::Error, "gif.truncated", "LZW sub-block chain runs off the file").at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                };
                let min_code_size = bytes[usize::try_from(data_at).unwrap_or(usize::MAX)];
                if !(2..=8).contains(&min_code_size) {
                    issues.push(Issue::new(Severity::Warning, "gif.code_size", format!("LZW minimum code size {min_code_size} outside 2..=8")).at_span(Span::new(data_at, 1)));
                }
                let left = u16_le(bytes, cursor + 1).unwrap_or(0);
                let top = u16_le(bytes, cursor + 3).unwrap_or(0);
                let iw = u16_le(bytes, cursor + 5).unwrap_or(0);
                let ih = u16_le(bytes, cursor + 7).unwrap_or(0);
                if iw == 0 || ih == 0 {
                    issues.push(Issue::new(Severity::Warning, "gif.geometry", format!("image descriptor has zero dimension ({iw}x{ih})")).at_span(Span::new(cursor, 10)));
                } else if u32::from(left) + u32::from(iw) > u32::from(canvas_w) || u32::from(top) + u32::from(ih) > u32::from(canvas_h) {
                    issues.push(Issue::new(Severity::Warning, "gif.geometry", format!("image {iw}x{ih} at ({left},{top}) exceeds the {canvas_w}x{canvas_h} canvas")).at_span(Span::new(cursor, 10)));
                }
                let Some(img) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Container, "image", Span::new(cursor, chain_end - cursor), NodeFlags::default()) else {
                    return bail_verbatim(b, root, cursor, file_len, issues);
                };
                // Children are best-effort under the node budget; the image
                // container span already covers every byte of the block.
                if let Some(desc) = add_node(&mut b, &mut nodes, limits, &mut issues, img, NodeKind::Structure, "descriptor", Span::new(cursor, 10), NodeFlags::default()) {
                    let _ = b.add_field(desc, Field::new("left", Span::new(cursor + 1, 2), FieldValue::U16(left)).with_endian(Endian::Little));
                    let _ = b.add_field(desc, Field::new("top", Span::new(cursor + 3, 2), FieldValue::U16(top)).with_endian(Endian::Little));
                    let _ = b.add_field(desc, Field::new("width", Span::new(cursor + 5, 2), FieldValue::U16(iw)).with_endian(Endian::Little));
                    let _ = b.add_field(desc, Field::new("height", Span::new(cursor + 7, 2), FieldValue::U16(ih)).with_endian(Endian::Little));
                    let _ = b.add_field(desc, Field::new("packed", Span::new(cursor + 9, 1), FieldValue::U8(dpacked)).with_endian(Endian::Little));
                    add_bits(&mut b, desc, "lct_flag", cursor + 9, dpacked, 7, 1);
                    add_bits(&mut b, desc, "interlace", cursor + 9, dpacked, 6, 1);
                    add_bits(&mut b, desc, "sort_flag", cursor + 9, dpacked, 5, 1);
                    add_bits(&mut b, desc, "lct_size", cursor + 9, dpacked, 0, 3);
                }
                if lct_bytes > 0 {
                    if let Some(lct) = add_node(&mut b, &mut nodes, limits, &mut issues, img, NodeKind::Container, "local_color_table", Span::new(cursor + 10, lct_bytes), NodeFlags::default()) {
                        decorate_color_table(&mut b, &mut nodes, limits, &mut issues, lct, bytes, cursor + 10, lct_bytes / 3, "gif/image/local_color_table");
                    }
                }
                if let Some(idata) = add_node(&mut b, &mut nodes, limits, &mut issues, img, NodeKind::Container, "image_data", Span::new(data_at, chain_end - data_at), NodeFlags::default()) {
                    if let Some(lh) = add_node(&mut b, &mut nodes, limits, &mut issues, idata, NodeKind::Structure, "lzw_header", Span::new(data_at, 1), NodeFlags::default()) {
                        let _ = b.add_field(lh, Field::new("min_code_size", Span::new(data_at, 1), FieldValue::U8(min_code_size)).with_endian(Endian::Little));
                    }
                    let _ = add_node(&mut b, &mut nodes, limits, &mut issues, idata, NodeKind::Payload, "lzw_data", Span::new(data_at + 1, chain_end - data_at - 1), NodeFlags::default());
                }
                cursor = chain_end;
            }
            0x21 => {
                // Extension: label decides the shape.
                if cursor + 2 > file_len {
                    let _ = b.add_node(root, NodeKind::Malformed, "extension", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    issues.push(Issue::new(Severity::Error, "gif.truncated", "extension introducer without a label").at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                }
                let label = bytes[usize::try_from(cursor + 1).unwrap_or(usize::MAX)];
                match label {
                    0xF9 => {
                        // Graphic control: 21 F9 04 <packed> <delay u16>
                        // <index> 00. Walk the chain for totality; a
                        // well-formed GCE is exactly 8 bytes.
                        let Some(chain_end) = walk_chain(bytes, cursor + 2, file_len) else {
                            let _ = b.add_node(root, NodeKind::Malformed, "graphic_control_extension", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                            issues.push(Issue::new(Severity::Error, "gif.truncated", "graphic control extension sub-block chain runs off the file").at_span(Span::new(cursor, file_len - cursor)));
                            return finish(b, issues);
                        };
                        let size = bytes[usize::try_from(cursor + 2).unwrap_or(usize::MAX)];
                        let well_formed = size == 4 && chain_end == cursor + 8;
                        if !well_formed {
                            issues.push(Issue::new(Severity::Warning, "gif.gce_size", format!("graphic control block size {size} (expected 4) or chain shape irregular; bytes preserved")).at_span(Span::new(cursor, chain_end - cursor)));
                        }
                        let Some(gce) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, "graphic_control_extension", Span::new(cursor, chain_end - cursor), NodeFlags { malformed: !well_formed, ..NodeFlags::default() }) else {
                            return bail_verbatim(b, root, cursor, file_len, issues);
                        };
                        if size == 4 && chain_end >= cursor + 8 {
                            let gpacked = bytes[usize::try_from(cursor + 3).unwrap_or(usize::MAX)];
                            let _ = b.add_field(gce, Field::new("block_size", Span::new(cursor + 2, 1), FieldValue::U8(size)).with_endian(Endian::Little));
                            let _ = b.add_field(gce, Field::new("packed", Span::new(cursor + 3, 1), FieldValue::U8(gpacked)).with_endian(Endian::Little));
                            add_bits(&mut b, gce, "disposal", cursor + 3, gpacked, 2, 3);
                            add_bits(&mut b, gce, "user_input", cursor + 3, gpacked, 1, 1);
                            add_bits(&mut b, gce, "transparency_flag", cursor + 3, gpacked, 0, 1);
                            let delay = u16_le(bytes, cursor + 4).unwrap_or(0);
                            let _ = b.add_field(gce, Field::new("delay_time", Span::new(cursor + 4, 2), FieldValue::U16(delay)).with_endian(Endian::Little));
                            let _ = b.add_field(gce, Field::new("transparent_index", Span::new(cursor + 6, 1), FieldValue::U8(bytes[usize::try_from(cursor + 6).unwrap_or(usize::MAX)])).with_endian(Endian::Little));
                            if bytes[usize::try_from(cursor + 7).unwrap_or(usize::MAX)] != 0 {
                                issues.push(Issue::new(Severity::Warning, "gif.gce_terminator", "graphic control block not followed by a 0x00 terminator").at_span(Span::new(cursor + 7, 1)));
                            }
                        }
                        cursor = chain_end;
                    }
                    0x01 | 0xFF => {
                        // Plain text (12-byte fixed block) / application
                        // (11-byte fixed block), then sub-block chains.
                        let fixed = if label == 0x01 { 12u64 } else { 11u64 };
                        let name = if label == 0x01 { "plain_text_extension" } else { "application_extension" };
                        if cursor + 3 + fixed > file_len {
                            let _ = b.add_node(root, NodeKind::Malformed, name, Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                            issues.push(Issue::new(Severity::Error, "gif.truncated", format!("{name} fixed header truncated")).at_span(Span::new(cursor, file_len - cursor)));
                            return finish(b, issues);
                        }
                        let size = u64::from(bytes[usize::try_from(cursor + 2).unwrap_or(usize::MAX)]);
                        if size != fixed {
                            issues.push(Issue::new(Severity::Warning, "gif.block_size", format!("{name} block size {size} (expected {fixed}); bytes preserved")).at_span(Span::new(cursor + 2, 1)));
                        }
                        let fixed_end = cursor + 3 + size;
                        if fixed_end > file_len {
                            let _ = b.add_node(root, NodeKind::Malformed, name, Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                            issues.push(Issue::new(Severity::Error, "gif.truncated", format!("{name} declared block size {size} runs off the file")).at_span(Span::new(cursor, file_len - cursor)));
                            return finish(b, issues);
                        }
                        let Some(chain_end) = walk_chain(bytes, fixed_end, file_len) else {
                            let _ = b.add_node(root, NodeKind::Malformed, name, Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                            issues.push(Issue::new(Severity::Error, "gif.truncated", format!("{name} sub-block chain runs off the file")).at_span(Span::new(cursor, file_len - cursor)));
                            return finish(b, issues);
                        };
                        let Some(ext) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Container, name, Span::new(cursor, chain_end - cursor), NodeFlags::default()) else {
                            return bail_verbatim(b, root, cursor, file_len, issues);
                        };
                        let Some(h) = add_node(&mut b, &mut nodes, limits, &mut issues, ext, NodeKind::Structure, "header", Span::new(cursor, fixed_end - cursor), NodeFlags::default()) else {
                            cursor = chain_end;
                            continue;
                        };
                        let _ = b.add_field(h, Field::new("label", Span::new(cursor + 1, 1), FieldValue::U8(label)).with_endian(Endian::Little));
                        let _ = b.add_field(h, Field::new("block_size", Span::new(cursor + 2, 1), FieldValue::U8(size as u8)).with_endian(Endian::Little));
                        let is_netscape = if label == 0x01 {
                            let _ = b.add_field(h, Field::new("grid_left", Span::new(cursor + 3, 2), FieldValue::U16(u16_le(bytes, cursor + 3).unwrap_or(0))).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("grid_top", Span::new(cursor + 5, 2), FieldValue::U16(u16_le(bytes, cursor + 5).unwrap_or(0))).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("grid_width", Span::new(cursor + 7, 2), FieldValue::U16(u16_le(bytes, cursor + 7).unwrap_or(0))).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("grid_height", Span::new(cursor + 9, 2), FieldValue::U16(u16_le(bytes, cursor + 9).unwrap_or(0))).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("cell_width", Span::new(cursor + 11, 1), FieldValue::U8(bytes[usize::try_from(cursor + 11).unwrap_or(usize::MAX)])).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("cell_height", Span::new(cursor + 12, 1), FieldValue::U8(bytes[usize::try_from(cursor + 12).unwrap_or(usize::MAX)])).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("foreground_index", Span::new(cursor + 13, 1), FieldValue::U8(bytes[usize::try_from(cursor + 13).unwrap_or(usize::MAX)])).with_endian(Endian::Little));
                            let _ = b.add_field(h, Field::new("background_index", Span::new(cursor + 14, 1), FieldValue::U8(bytes[usize::try_from(cursor + 14).unwrap_or(usize::MAX)])).with_endian(Endian::Little));
                            false
                        } else {
                            let id = bytes.get(usize::try_from(cursor + 3).unwrap_or(usize::MAX)..usize::try_from(cursor + 11).unwrap_or(usize::MAX)).unwrap_or_default();
                            let auth = bytes.get(usize::try_from(cursor + 11).unwrap_or(usize::MAX)..usize::try_from(cursor + 14).unwrap_or(usize::MAX)).unwrap_or_default();
                            let id_text = if id.is_ascii() { FieldValue::Text(String::from_utf8_lossy(id).into_owned()) } else { FieldValue::Bytes(id.to_vec()) };
                            let _ = b.add_field(h, Field::new("app_id", Span::new(cursor + 3, 8), id_text));
                            let _ = b.add_field(h, Field::new("auth_code", Span::new(cursor + 11, 3), FieldValue::Bytes(auth.to_vec())));
                            id == b"NETSCAPE" && auth == b"2.0"
                        };
                        let blocks = add_sub_blocks(&mut b, &mut nodes, limits, &mut issues, ext, bytes, fixed_end, chain_end);
                        if is_netscape {
                            // First sub-block: 03 01 <loop u16>. Expose the
                            // loop count as a typed field (G17).
                            let p = usize::try_from(fixed_end).unwrap_or(usize::MAX);
                            if bytes.get(p) == Some(&3) && bytes.get(p + 1) == Some(&1) && fixed_end + 4 <= chain_end {
                                if let Some(&first) = blocks.first() {
                                    let _ = b.add_field(first, Field::new("loop_count", Span::new(fixed_end + 2, 2), FieldValue::U16(u16_le(bytes, fixed_end + 2).unwrap_or(0))).with_endian(Endian::Little));
                                }
                            } else {
                                issues.push(Issue::new(Severity::Warning, "gif.netscape_shape", "NETSCAPE2.0 first sub-block is not 03 01 <u16>; data preserved").at_span(Span::new(fixed_end, chain_end - fixed_end)));
                            }
                        }
                        cursor = chain_end;
                    }
                    0xFE => {
                        // Comment: pure sub-block chain.
                        let Some(chain_end) = walk_chain(bytes, cursor + 2, file_len) else {
                            let _ = b.add_node(root, NodeKind::Malformed, "comment_extension", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                            issues.push(Issue::new(Severity::Error, "gif.truncated", "comment extension sub-block chain runs off the file").at_span(Span::new(cursor, file_len - cursor)));
                            return finish(b, issues);
                        };
                        let Some(ext) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Container, "comment_extension", Span::new(cursor, chain_end - cursor), NodeFlags::default()) else {
                            return bail_verbatim(b, root, cursor, file_len, issues);
                        };
                        if let Some(h) = add_node(&mut b, &mut nodes, limits, &mut issues, ext, NodeKind::Structure, "header", Span::new(cursor, 2), NodeFlags::default()) {
                            let _ = b.add_field(h, Field::new("label", Span::new(cursor + 1, 1), FieldValue::U8(label)).with_endian(Endian::Little));
                        }
                        let _ = add_sub_blocks(&mut b, &mut nodes, limits, &mut issues, ext, bytes, cursor + 2, chain_end);
                        cursor = chain_end;
                    }
                    _ => {
                        // Unknown extension label: chain preserved verbatim.
                        let Some(chain_end) = walk_chain(bytes, cursor + 2, file_len) else {
                            let _ = b.add_node(root, NodeKind::Malformed, "extension", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, unknown: true, ..NodeFlags::default() });
                            issues.push(Issue::new(Severity::Error, "gif.truncated", format!("unknown extension 0x{label:02X} sub-block chain runs off the file")).at_span(Span::new(cursor, file_len - cursor)));
                            return finish(b, issues);
                        };
                        let Some(ext) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Container, "extension", Span::new(cursor, chain_end - cursor), NodeFlags { unknown: true, ..NodeFlags::default() }) else {
                            return bail_verbatim(b, root, cursor, file_len, issues);
                        };
                        if let Some(h) = add_node(&mut b, &mut nodes, limits, &mut issues, ext, NodeKind::Structure, "header", Span::new(cursor, 2), NodeFlags::default()) {
                            let _ = b.add_field(h, Field::new("label", Span::new(cursor + 1, 1), FieldValue::U8(label)).with_endian(Endian::Little));
                        }
                        let _ = add_node(&mut b, &mut nodes, limits, &mut issues, ext, NodeKind::Opaque, "data", Span::new(cursor + 2, chain_end - cursor - 2), NodeFlags { unknown: true, ..NodeFlags::default() });
                        issues.push(Issue::new(Severity::Info, "gif.unknown_extension", format!("unknown extension label 0x{label:02X} preserved verbatim")).at_span(Span::new(cursor, chain_end - cursor)));
                        cursor = chain_end;
                    }
                }
            }
            other => {
                issues.push(Issue::new(Severity::Warning, "gif.unknown_block", format!("unrecognized block introducer 0x{other:02X} at {cursor}; remaining bytes preserved verbatim")).at_span(Span::new(cursor, file_len - cursor)));
                return bail_verbatim(b, root, cursor, file_len, issues);
            }
        }
    }
    finish(b, issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::fixture::*;
    use rasterweave_core::adapter::AdapterRegistry;
    use rasterweave_core::ops::Editor;
    use rasterweave_core::tree::PathTarget;
    use std::sync::Arc;

    fn parse(bytes: &[u8]) -> ParseOutcome {
        parse_gif(bytes, &Limits::default())
    }

    fn field<'a>(out: &'a ParseOutcome, path: &str) -> &'a FieldValue {
        let Some(PathTarget::Field(nid, fi)) = out.tree.resolve_path(path) else {
            panic!("path {path} did not resolve to a field");
        };
        &out.tree.node(nid).unwrap().fields[fi].value
    }

    fn codes(out: &ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    fn has_error(out: &ParseOutcome) -> bool {
        out.issues.iter().any(|i| i.severity == Severity::Error)
    }

    /// Lossless round-trip + integrity + full byte coverage by root children.
    fn roundtrip(bytes: &[u8]) -> ParseOutcome {
        let out = parse(bytes);
        out.tree.check_integrity().unwrap();
        let ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree.clone());
        assert_eq!(ed.materialize().unwrap(), bytes, "round-trip changed bytes");
        let tree = ed.tree().unwrap();
        let root = tree.root();
        let mut at = 0u64;
        for &c in &tree.node(root).unwrap().children {
            let n = tree.node(c).unwrap();
            assert_eq!(n.span.start, at, "coverage gap/overlap at {at}");
            at += n.span.len;
        }
        assert_eq!(at, bytes.len() as u64, "root children must cover the file");
        out
    }

    #[test]
    fn roundtrip_all_fixtures() {
        for bytes in [
            gif87a_minimal(), gif89a_animated(), gif_plain_text(), gif_unknown_ext(),
            gif_trailing(), gif_no_trailer(), gif_bad_magic(), gif_bad_gce_size(),
            gif_bad_code_size(), gif_long_comment(),
        ] {
            roundtrip(&bytes);
        }
    }

    #[test]
    fn header_and_lsd_fields() {
        let out = roundtrip(&gif87a_minimal());
        assert!(!has_error(&out));
        assert_eq!(field(&out, "gif/header/version"), &FieldValue::Text("GIF87a".into()));
        assert_eq!(field(&out, "gif/logical_screen_descriptor/width"), &FieldValue::U16(1));
        assert_eq!(field(&out, "gif/logical_screen_descriptor/height"), &FieldValue::U16(1));
        assert_eq!(field(&out, "gif/logical_screen_descriptor/packed"), &FieldValue::U8(0x80));
        assert_eq!(field(&out, "gif/logical_screen_descriptor/gct_flag"), &FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "gif/logical_screen_descriptor/gct_size"), &FieldValue::Bits { raw: 0, width: 3 });
        assert_eq!(field(&out, "gif/logical_screen_descriptor/background_color_index"), &FieldValue::U8(0));
        assert_eq!(field(&out, "gif/logical_screen_descriptor/pixel_aspect_ratio"), &FieldValue::U8(0));
    }

    #[test]
    fn gct_entries_and_image_fields() {
        let out = roundtrip(&gif87a_minimal());
        assert_eq!(field(&out, "gif/global_color_table/entry[1]/r"), &FieldValue::U8(255));
        assert_eq!(field(&out, "gif/global_color_table/entry[1]/g"), &FieldValue::U8(255));
        assert_eq!(field(&out, "gif/global_color_table/entry[1]/b"), &FieldValue::U8(255));
        assert_eq!(field(&out, "gif/image/descriptor/left"), &FieldValue::U16(0));
        assert_eq!(field(&out, "gif/image/descriptor/width"), &FieldValue::U16(1));
        assert_eq!(field(&out, "gif/image/descriptor/height"), &FieldValue::U16(1));
        assert_eq!(field(&out, "gif/image/descriptor/lct_flag"), &FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, "gif/image/image_data/lzw_header/min_code_size"), &FieldValue::U8(2));
        assert!(out.tree.resolve_path("gif/image/image_data/lzw_data").is_some());
        assert!(out.tree.resolve_path("gif/trailer").is_some());
    }

    #[test]
    fn animated_gce_netscape_lct_interlace_comment() {
        let out = roundtrip(&gif89a_animated());
        assert!(!has_error(&out));
        // Two GCEs, two images, one application + one comment extension.
        assert!(out.tree.resolve_path("gif/graphic_control_extension[1]").is_some());
        assert!(out.tree.resolve_path("gif/image[1]").is_some());
        assert_eq!(field(&out, "gif/graphic_control_extension[0]/delay_time"), &FieldValue::U16(10));
        assert_eq!(field(&out, "gif/graphic_control_extension[0]/disposal"), &FieldValue::Bits { raw: 1, width: 3 });
        assert_eq!(field(&out, "gif/graphic_control_extension[1]/delay_time"), &FieldValue::U16(20));
        assert_eq!(field(&out, "gif/graphic_control_extension[1]/transparency_flag"), &FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "gif/graphic_control_extension[1]/transparent_index"), &FieldValue::U8(3));
        assert_eq!(field(&out, "gif/application_extension/header/app_id"), &FieldValue::Text("NETSCAPE".into()));
        assert_eq!(field(&out, "gif/application_extension/sub_block[0]/loop_count"), &FieldValue::U16(0));
        assert_eq!(field(&out, "gif/image[1]/descriptor/interlace"), &FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "gif/image[1]/descriptor/lct_flag"), &FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "gif/image[1]/local_color_table/entry[0]/r"), &FieldValue::U8(10));
        assert_eq!(field(&out, "gif/comment_extension/sub_block[0]/length"), &FieldValue::U8(2));
        assert_eq!(field(&out, "gif/comment_extension/sub_block[0]/data"), &FieldValue::Bytes(b"hi".to_vec()));
    }

    #[test]
    fn plain_text_grid_fields() {
        let out = roundtrip(&gif_plain_text());
        assert_eq!(field(&out, "gif/plain_text_extension/header/grid_width"), &FieldValue::U16(8));
        assert_eq!(field(&out, "gif/plain_text_extension/header/grid_height"), &FieldValue::U16(8));
        assert_eq!(field(&out, "gif/plain_text_extension/header/cell_width"), &FieldValue::U8(1));
        assert_eq!(field(&out, "gif/plain_text_extension/header/foreground_index"), &FieldValue::U8(1));
        assert_eq!(field(&out, "gif/plain_text_extension/sub_block[0]/data"), &FieldValue::Bytes(b"hello".to_vec()));
    }

    #[test]
    fn unknown_extension_verbatim() {
        let out = roundtrip(&gif_unknown_ext());
        assert!(codes(&out).contains(&"gif.unknown_extension".to_string()));
        let Some(PathTarget::Node(nid)) = out.tree.resolve_path("gif/extension") else {
            panic!("unknown extension node missing");
        };
        assert!(out.tree.node(nid).unwrap().flags.unknown);
        assert!(out.tree.resolve_path("gif/extension/data").is_some());
    }

    #[test]
    fn trailing_and_missing_trailer() {
        let out = roundtrip(&gif_trailing());
        assert!(codes(&out).contains(&"gif.trailing".to_string()));
        assert!(out.tree.resolve_path("gif/trailing").is_some());
        let out = roundtrip(&gif_no_trailer());
        assert!(codes(&out).contains(&"gif.trailer".to_string()));
        assert!(!has_error(&out));
    }

    #[test]
    fn bad_magic_still_walks() {
        let out = roundtrip(&gif_bad_magic());
        assert!(codes(&out).contains(&"gif.signature".to_string()));
        assert!(out.tree.resolve_path("gif/image").is_some());
    }

    #[test]
    fn bad_gce_size_and_code_size_flagged() {
        let out = roundtrip(&gif_bad_gce_size());
        assert!(codes(&out).contains(&"gif.gce_size".to_string()));
        assert!(!has_error(&out));
        let out = roundtrip(&gif_bad_code_size());
        assert!(codes(&out).contains(&"gif.code_size".to_string()));
    }

    #[test]
    fn long_comment_sub_blocks() {
        let out = roundtrip(&gif_long_comment());
        assert_eq!(field(&out, "gif/comment_extension/sub_block[0]/length"), &FieldValue::U8(255));
        assert_eq!(field(&out, "gif/comment_extension/sub_block[1]/length"), &FieldValue::U8(255));
        assert_eq!(field(&out, "gif/comment_extension/sub_block[2]/length"), &FieldValue::U8(10));
        assert!(out.tree.resolve_path("gif/comment_extension/terminator").is_some());
    }

    #[test]
    fn every_truncation_is_total() {
        for fixture in [gif87a_minimal(), gif89a_animated(), gif_plain_text()] {
            for n in 0..fixture.len() {
                let out = parse(&fixture[..n]);
                out.tree.check_integrity().unwrap();
                let ed = Editor::new(Arc::from(fixture[..n].to_vec())).with_tree(out.tree.clone());
                assert_eq!(ed.materialize().unwrap(), &fixture[..n], "truncation at {n} changed bytes");
                let tree = ed.tree().unwrap();
                let mut at = 0u64;
                for &c in &tree.node(tree.root()).unwrap().children {
                    let node = tree.node(c).unwrap();
                    assert_eq!(node.span.start, at, "coverage gap at {at} (truncation {n})");
                    at += node.span.len;
                }
                assert_eq!(at, n as u64);
            }
        }
    }

    #[test]
    fn garbage_never_panics() {
        // Deterministic LCG garbage across many lengths.
        let mut seed = 0x1234_5678u64;
        for len in 0..300usize {
            let mut bytes = Vec::with_capacity(len);
            for _ in 0..len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                bytes.push((seed >> 33) as u8);
            }
            let out = parse(&bytes);
            out.tree.check_integrity().unwrap();
        }
        // Garbage with a valid signature prefix exercises the block walk.
        for len in 6..300usize {
            let mut bytes = b"GIF89a".to_vec();
            while bytes.len() < len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                bytes.push((seed >> 33) as u8);
            }
            let out = parse(&bytes);
            out.tree.check_integrity().unwrap();
        }
    }

    #[test]
    fn node_budget_preserves_bytes() {
        let limits = Limits { max_nodes: 8, ..Limits::default() };
        let bytes = gif89a_animated();
        let out = parse_gif(&bytes, &limits);
        out.tree.check_integrity().unwrap();
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree.clone());
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn file_limit_reports_issue() {
        let limits = Limits { max_file: 10, ..Limits::default() };
        let out = parse_gif(&gif87a_minimal(), &limits);
        assert!(has_error(&out));
    }

    #[test]
    fn sniff_ladder_and_registry() {
        let a = GifAdapter;
        assert_eq!(a.sniff(&gif87a_minimal()).confidence, Confidence::Certain);
        assert_eq!(a.sniff(&gif89a_animated()).confidence, Confidence::Certain);
        assert_eq!(a.sniff(b"GIF89b").confidence, Confidence::Probable);
        assert!(!a.sniff(b"BM").matches());
        let mut r = AdapterRegistry::new();
        r.register(Box::new(GifAdapter)).unwrap();
        assert_eq!(r.detect(&gif89a_animated()).chosen.as_deref(), Some("gif@1"));
    }

    #[test]
    fn geometry_audit() {
        // Image larger than the canvas: warning, bytes preserved.
        let mut out = b"GIF87a".to_vec();
        out.extend_from_slice(&lsd(1, 1, 0x80, 0, 0));
        out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
        out.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x00));
        out.extend_from_slice(&image_data(2, &[0x44, 0x01]));
        out.push(0x3B);
        let parsed = roundtrip(&out);
        assert!(codes(&parsed).contains(&"gif.geometry".to_string()));
    }
}
