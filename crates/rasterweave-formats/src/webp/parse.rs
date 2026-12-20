//! WebP RIFF container total parser + adapter (F042; inventory W01–W07,
//! W20–W23, W27, W30–W31; TASK 3.12 lossless preservation).
//!
//! Every byte of the input ends up in exactly one verbatim span: the
//! 12-byte RIFF/WEBP header, well-formed chunks (FourCC + u32 LE size +
//! payload + odd-size pad byte), unknown chunks, truncated chunks
//! (malformed nodes), and post-declared-body trailing data. Problems are
//! issues, never panics, never dropped bytes. VP8L payloads get structural
//! bitstream access (F044, `vp8l.rs`; F045, `vp8.rs`); ICCP/EXIF/XMP stay span-only until
//! F045; ANMF frame data is walked as nested padded chunks (one level —
//! frames never contain frames).

use rasterweave_core::adapter::{AdapterId, Confidence, FormatAdapter, ParseOutcome, SerializeError, Sniff};
use rasterweave_core::limits::{to_usize, LimitError, Limits};
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity};

/// Chunk FourCCs recognized by this adapter version (WebP container spec).
/// Anything else is preserved verbatim with `unknown` flagged. Note the
/// trailing spaces in "VP8 " and "XMP " are part of the FourCC.
const KNOWN_TYPES: &[&str] = &["VP8 ", "VP8L", "VP8X", "ANIM", "ANMF", "ALPH", "ICCP", "EXIF", "XMP "];

pub struct WebpAdapter;

impl FormatAdapter for WebpAdapter {
    fn id(&self) -> AdapterId {
        "webp@1".into()
    }

    fn extensions(&self) -> &[&'static str] {
        &["webp"]
    }

    fn sniff(&self, head: &[u8]) -> Sniff {
        // RIFF alone is ambiguous (WAV/AVI…); only the WEBP form identifies
        // WebP, so anything less is explicitly no-match.
        if head.len() >= 12 && head.get(..4) == Some(b"RIFF".as_slice()) && head.get(8..12) == Some(b"WEBP".as_slice()) {
            return Sniff::new(Confidence::Certain, "RIFF header + WEBP form");
        }
        Sniff::none()
    }

    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome {
        parse_webp(bytes, limits)
    }

    /// F043: Preserve-mode ordering gates + payload-resize lowering; every
    /// other op (incl. typed SetField on all container fields — the generic
    /// integer encoder honors the 3-byte uint24 spans) goes to the engine.
    fn apply(&self, editor: &mut Editor, op: &MutationOp) -> Result<Option<OpOutcome>, MutationError> {
        super::fields::apply_hook(editor, op)
    }

    /// Export with requested `webp.riff_size` / `webp.chunk_size` fixups
    /// (F043). Fixups touch only the materialized copy (D021).
    /// Best-effort tolerant preview (F046): own VP8L decoder; lossy VP8
    /// via the oracle-webp bridge; animation named-unavailable (F047).
    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
        match doc.materialize() {
            Ok(bytes) => crate::webp::decode::preview_webp(&bytes, lim),
            Err(e) => PreviewOutcome::failed(vec![Issue::new(Severity::Error, "webp.preview", e.to_string())]),
        }
    }

    fn serialize(&self, editor: &Editor) -> Result<Vec<u8>, SerializeError> {
        let mut bytes = editor.materialize()?;
        let Some(tree) = editor.tree() else { return Ok(bytes) };
        super::policy::apply_policies(&mut bytes, tree, editor.policies())?;
        Ok(bytes)
    }

    // preview: default named unavailable until the tolerant decoder (F046).
}

fn u32_le(bytes: &[u8], at: u64) -> Option<u32> {
    let i = to_usize(at).ok()?;
    Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?))
}

fn u24_le(bytes: &[u8], at: u64) -> Option<u32> {
    let i = to_usize(at).ok()?;
    let b = bytes.get(i..i + 3)?;
    Some(u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16))
}

fn malformed_flags() -> NodeFlags {
    NodeFlags { malformed: true, ..NodeFlags::default() }
}

/// Total WebP container parse. See module docs for the preservation contract.
pub fn parse_webp(bytes: &[u8], limits: &Limits) -> ParseOutcome {
    let file_len = bytes.len() as u64;
    let mut issues: Vec<Issue> = Vec::new();

    if let Err(e) = limits.check_file(file_len) {
        issues.push(e.into());
        return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", malformed_flags()), issues);
    }

    let mut b = match TreeBuilder::new("webp", Span::new(0, file_len)) {
        Ok(b) => b,
        Err(e) => {
            issues.push(Issue::new(Severity::Error, "webp.tree", e.to_string()));
            return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", malformed_flags()), issues);
        }
    };
    let root = b.root_id();
    let mut node_count: u64 = 1;

    // --- RIFF/WEBP header (W01/W02) ---
    if file_len < 12 {
        let _ = b.add_node(root, NodeKind::Malformed, "riff_header", Span::new(0, file_len), malformed_flags());
        issues.push(Issue::new(Severity::Error, "webp.header", "file shorter than the 12-byte RIFF/WEBP header").at_span(Span::new(0, file_len)));
        return finish(b, issues);
    }
    let riff_ok = bytes.get(..4) == Some(b"RIFF".as_slice());
    let form_ok = bytes.get(8..12) == Some(b"WEBP".as_slice());
    let hdr_ok = riff_ok && form_ok;
    let hdr_kind = if hdr_ok { NodeKind::Structure } else { NodeKind::Malformed };
    let hdr_flags = NodeFlags { malformed: !hdr_ok, ..NodeFlags::default() };
    let declared = u64::from(u32_le(bytes, 4).unwrap_or(0));
    if let Ok(h) = b.add_node(root, hdr_kind, "riff_header", Span::new(0, 12), hdr_flags) {
        node_count += 1;
        let _ = b.add_field(h, Field::new("riff_magic", Span::new(0, 4), FieldValue::Bytes(bytes[..4].to_vec())));
        let _ = b.add_field(h, Field::new("riff_size", Span::new(4, 4), FieldValue::U32(declared as u32)).with_endian(Endian::Little));
        let form = String::from_utf8_lossy(bytes.get(8..12).unwrap_or(&[])).into_owned();
        let _ = b.add_field(h, Field::new("form", Span::new(8, 4), FieldValue::Text(form)));
    }
    if !riff_ok {
        issues.push(Issue::new(Severity::Error, "webp.riff", "RIFF magic mismatch; chunk walk attempted best-effort").at_span(Span::new(0, 4)));
    }
    if !form_ok {
        issues.push(Issue::new(Severity::Error, "webp.form", "WEBP form mismatch; chunk walk attempted best-effort").at_span(Span::new(8, 4)));
    }
    if declared < 4 {
        issues.push(Issue::new(Severity::Error, "webp.riff_size", "declared RIFF size < 4 (must cover the WEBP form)").at_span(Span::new(4, 4)));
    } else if declared % 2 == 1 {
        issues.push(Issue::new(Severity::Warning, "webp.riff_size", "declared RIFF size is odd; chunk padding makes it even").at_span(Span::new(4, 4)));
    }
    // The declared body starts at offset 8 (WEBP form + chunks). Bytes beyond
    // it are trailing; a body declared past EOF is a truncation audit.
    let declared_end = 8 + declared; // u64: no overflow for u32 values
    let walk_end = declared_end.min(file_len).max(12);
    if declared_end > file_len {
        issues.push(Issue::new(Severity::Error, "webp.riff_size", format!("declared body ends at {declared_end} beyond file length {file_len}")).at_span(Span::new(4, 4)));
    }

    // --- Chunk walk (W03–W05, W27) ---
    let order = walk_chunks(&mut b, root, bytes, 12, walk_end, limits, &mut issues, &mut node_count, false);
    issues.extend(order_issues(&order));

    // --- Trailing data after the declared body (verbatim) ---
    if walk_end < file_len {
        let flags = NodeFlags { trailing: true, ..NodeFlags::default() };
        let _ = b.add_node(root, NodeKind::Trailing, "trailing", Span::new(walk_end, file_len - walk_end), flags);
        issues.push(Issue::new(Severity::Warning, "webp.trailing", format!("{} byte(s) after the declared RIFF body preserved verbatim", file_len - walk_end)).at_span(Span::new(walk_end, file_len - walk_end)));
    }
    finish(b, issues)
}

/// Walk padded RIFF chunks in `[start, end)`, attaching nodes + fields to
/// `parent`. Returns the FourCC sequence for ordering audits. `nested`
/// marks ANMF frame data (one level only; frames never contain frames).
fn walk_chunks(
    b: &mut TreeBuilder,
    parent: NodeId,
    bytes: &[u8],
    mut offset: u64,
    end: u64,
    limits: &Limits,
    issues: &mut Vec<Issue>,
    node_count: &mut u64,
    nested: bool,
) -> Vec<String> {
    let mut order = Vec::new();
    while offset < end {
        let remaining = end - offset;
        if remaining < 8 {
            let _ = b.add_node(parent, NodeKind::Malformed, "truncated", Span::new(offset, remaining), malformed_flags());
            issues.push(Issue::new(Severity::Error, "webp.truncated", format!("{remaining} byte(s) at {offset} cannot hold a chunk header")).at_span(Span::new(offset, remaining)));
            break;
        }
        let fourcc_bytes = bytes.get(to_usize(offset).unwrap_or(usize::MAX)..to_usize(offset + 4).unwrap_or(usize::MAX)).unwrap_or(&[]);
        if fourcc_bytes.len() != 4 || !fourcc_bytes.iter().all(|c| (0x20..=0x7e).contains(c)) {
            let _ = b.add_node(parent, NodeKind::Malformed, "chunk", Span::new(offset, remaining), malformed_flags());
            issues.push(Issue::new(Severity::Error, "webp.chunk_fourcc", format!("non-printable chunk FourCC at {offset}; remainder preserved verbatim")).at_span(Span::new(offset, 4)));
            break;
        }
        let fourcc = String::from_utf8_lossy(fourcc_bytes).into_owned();
        let size = u64::from(u32_le(bytes, offset + 4).unwrap_or(0));
        if size > limits.max_alloc {
            let _ = b.add_node(parent, NodeKind::Malformed, &fourcc, Span::new(offset, remaining), malformed_flags());
            issues.push(LimitError::AllocationTooLarge { requested: size, max: limits.max_alloc }.into());
            break;
        }
        let payload_end = offset + 8 + size; // size <= max_alloc: no overflow
        let complete = payload_end <= end;
        let pad_needed = size % 2 == 1;
        let pad_present = complete && pad_needed && payload_end < end;
        let span_len = if complete { 8 + size + u64::from(pad_present) } else { remaining };

        if *node_count + 2 > limits.max_nodes {
            let flags = NodeFlags { trailing: true, ..NodeFlags::default() };
            let _ = b.add_node(parent, NodeKind::Trailing, "trailing", Span::new(offset, remaining), flags);
            issues.push(LimitError::TooManyNodes { count: *node_count, max: limits.max_nodes }.into());
            break;
        }

        let known = KNOWN_TYPES.contains(&fourcc.as_str());
        let flags = NodeFlags { unknown: !known, malformed: !complete, ..NodeFlags::default() };
        let kind = if complete { NodeKind::Structure } else { NodeKind::Malformed };
        let Ok(node) = b.add_node(parent, kind, &fourcc, Span::new(offset, span_len), flags) else { break };
        *node_count += 1;
        order.push(fourcc.clone());

        let _ = b.add_field(node, Field::new("fourcc", Span::new(offset, 4), FieldValue::Text(fourcc.clone())));
        let _ = b.add_field(node, Field::new("chunk_size", Span::new(offset + 4, 4), FieldValue::U32(size as u32)).with_endian(Endian::Little));

        let data_start = offset + 8;
        if !complete {
            issues.push(Issue::new(Severity::Error, "webp.chunk_size", format!("chunk '{fourcc}' declares {size} payload bytes but only {remaining} remain; preserved verbatim")).at_span(Span::new(offset + 4, 4)));
            if remaining > 8 {
                if let Ok(d) = b.add_node(node, NodeKind::Payload, "data", Span::new(data_start, remaining - 8), NodeFlags::default()) {
                    let _ = d;
                    *node_count += 1;
                }
            }
            break; // the malformed node consumed the remainder
        }
        if pad_needed && !pad_present {
            issues.push(Issue::new(Severity::Warning, "webp.pad", format!("odd-size chunk '{fourcc}' at {offset} has no pad byte")).at_span(Span::new(payload_end, 0)));
        }
        if pad_present {
            let pad = bytes[to_usize(payload_end).unwrap_or(usize::MAX)];
            let _ = b.add_field(node, Field::new("pad", Span::new(payload_end, 1), FieldValue::U8(pad)));
            if pad != 0 {
                issues.push(Issue::new(Severity::Warning, "webp.pad", format!("non-zero RIFF pad byte {pad:#04x} at {payload_end} (spec requires 0); preserved")).at_span(Span::new(payload_end, 1)));
            }
        }

        // Type-specific header fields; payloads stay span-only.
        match fourcc.as_str() {
            "VP8X" if size >= 10 => vp8x_fields(b, node, bytes, data_start, issues),
            "VP8X" => issues.push(Issue::new(Severity::Warning, "webp.vp8x", format!("VP8X payload {size} < 10 bytes; kept verbatim")).at_span(Span::new(data_start, size))),
            "ANIM" if size >= 6 => {
                let _ = b.add_field(node, Field::new("background_color", Span::new(data_start, 4), FieldValue::U32(u32_le(bytes, data_start).unwrap_or(0))).with_endian(Endian::Little));
                let _ = b.add_field(node, Field::new("loop_count", Span::new(data_start + 4, 2), FieldValue::U16(u16_le(bytes, data_start + 4))).with_endian(Endian::Little));
            }
            "ANIM" => issues.push(Issue::new(Severity::Warning, "webp.anim", format!("ANIM payload {size} < 6 bytes; kept verbatim")).at_span(Span::new(data_start, size))),
            "ANMF" if size >= 16 => {
                anmf_fields(b, node, bytes, data_start, issues);
                if !nested {
                    let sub = walk_chunks(b, node, bytes, data_start + 16, payload_end, limits, issues, node_count, true);
                    issues.extend(frame_order_issues(&sub));
                } else if let Ok(d) = b.add_node(node, NodeKind::Payload, "data", Span::new(data_start + 16, size - 16), NodeFlags::default()) {
                    let _ = d;
                    *node_count += 1;
                }
                offset = payload_end + u64::from(pad_present);
                continue; // ANMF children already cover the frame data
            }
            "ANMF" => issues.push(Issue::new(Severity::Warning, "webp.anmf", format!("ANMF payload {size} < 16-byte frame header; kept verbatim")).at_span(Span::new(data_start, size))),
            "ALPH" if size >= 1 => {
                let byte = bytes[to_usize(data_start).unwrap_or(usize::MAX)];
                for (name, shift, width) in [("preprocessing", 4u8, 2u8), ("filtering", 2, 2), ("compression", 0, 2)] {
                    let raw = u64::from((byte >> shift) & ((1 << width) - 1));
                    let _ = b.add_field(node, Field::new(name, Span::new(data_start, 1), FieldValue::Bits { raw, width }).with_bit_offset(shift));
                }
                if byte & 0xC0 != 0 {
                    issues.push(Issue::new(Severity::Warning, "webp.alph_reserved", "ALPH reserved bits are non-zero (spec requires 0); preserved").at_span(Span::new(data_start, 1)));
                }
                if size > 1 {
                    if let Ok(d) = b.add_node(node, NodeKind::Payload, "data", Span::new(data_start + 1, size - 1), NodeFlags::default()) {
                        let _ = d;
                        *node_count += 1;
                    }
                }
                offset = payload_end + u64::from(pad_present);
                continue;
            }
            "VP8L" if size >= 5 => super::vp8l::attach_vp8l(b, node, bytes, data_start, size, limits, issues, node_count),
            "VP8L" => issues.push(Issue::new(Severity::Warning, "webp.vp8l", format!("VP8L payload {size} < 5-byte header; kept verbatim")).at_span(Span::new(data_start, size))),
            "VP8 " if size >= 3 => super::vp8::attach_vp8(b, node, bytes, data_start, size, limits, issues, node_count),
            "VP8 " => issues.push(Issue::new(Severity::Warning, "webp.vp8", format!("VP8 payload {size} < 3-byte frame tag; kept verbatim")).at_span(Span::new(data_start, size))),
            _ => {}
        }
        // Opaque payload child (span-referenced, never copied into a field).
        if size > 0 {
            if let Ok(d) = b.add_node(node, NodeKind::Payload, "data", Span::new(data_start, size), NodeFlags::default()) {
                let _ = d;
                *node_count += 1;
            }
        }
        offset = payload_end + u64::from(pad_present);
    }
    order
}

fn u16_le(bytes: &[u8], at: u64) -> u16 {
    let i = to_usize(at).unwrap_or(usize::MAX);
    match bytes.get(i..i + 2) {
        Some(b) => u16::from_le_bytes([b[0], b[1]]),
        None => 0,
    }
}

/// VP8X feature flags + canvas geometry (W06/W07). Flag byte layout
/// (MSB 0): Rsv2 I L E X A R — ICC bit 5, alpha bit 4, EXIF bit 3,
/// XMP bit 2, animation bit 1.
fn vp8x_fields(b: &mut TreeBuilder, node: NodeId, bytes: &[u8], at: u64, issues: &mut Vec<Issue>) {
    let byte = bytes[to_usize(at).unwrap_or(usize::MAX)];
    for (name, shift) in [("icc_profile", 5u8), ("alpha", 4), ("exif", 3), ("xmp", 2), ("animation", 1)] {
        let raw = u64::from((byte >> shift) & 1);
        let _ = b.add_field(node, Field::new(name, Span::new(at, 1), FieldValue::Bits { raw, width: 1 }).with_bit_offset(shift));
    }
    let reserved = bytes.get(to_usize(at + 1).unwrap_or(usize::MAX)..to_usize(at + 4).unwrap_or(usize::MAX)).unwrap_or(&[]);
    let _ = b.add_field(node, Field::new("reserved", Span::new(at + 1, 3), FieldValue::Bytes(reserved.to_vec())));
    if byte & 0xC1 != 0 || reserved.iter().any(|&r| r != 0) {
        issues.push(Issue::new(Severity::Warning, "webp.vp8x_reserved", "VP8X reserved bits/bytes are non-zero (spec requires 0); preserved").at_span(Span::new(at, 4)));
    }
    let w1 = u24_le(bytes, at + 4).unwrap_or(0);
    let h1 = u24_le(bytes, at + 7).unwrap_or(0);
    let _ = b.add_field(node, Field::new("canvas_width_minus_one", Span::new(at + 4, 3), FieldValue::U32(w1)).with_endian(Endian::Little));
    let _ = b.add_field(node, Field::new("canvas_height_minus_one", Span::new(at + 7, 3), FieldValue::U32(h1)).with_endian(Endian::Little));
    if (u64::from(w1) + 1) * (u64::from(h1) + 1) > u64::from(u32::MAX) {
        issues.push(Issue::new(Severity::Error, "webp.vp8x_canvas", "canvas width × height exceeds 2^32 - 1").at_span(Span::new(at + 4, 6)));
    }
}

/// ANMF frame header (W22): x/y in 2-pixel units, minus-one dims, duration
/// in ms, flags byte = Reserved6 B D (blending bit 1, disposal bit 0).
fn anmf_fields(b: &mut TreeBuilder, node: NodeId, bytes: &[u8], at: u64, issues: &mut Vec<Issue>) {
    for (name, off) in [("frame_x", 0u64), ("frame_y", 3), ("width_minus_one", 6), ("height_minus_one", 9), ("duration", 12)] {
        let v = u24_le(bytes, at + off).unwrap_or(0);
        let _ = b.add_field(node, Field::new(name, Span::new(at + off, 3), FieldValue::U32(v)).with_endian(Endian::Little));
    }
    let byte = bytes[to_usize(at + 15).unwrap_or(usize::MAX)];
    for (name, shift) in [("blending", 1u8), ("disposal", 0)] {
        let raw = u64::from((byte >> shift) & 1);
        let _ = b.add_field(node, Field::new(name, Span::new(at + 15, 1), FieldValue::Bits { raw, width: 1 }).with_bit_offset(shift));
    }
    if byte & 0xFC != 0 {
        issues.push(Issue::new(Severity::Warning, "webp.anmf_reserved", "ANMF reserved flag bits are non-zero (spec requires 0); preserved").at_span(Span::new(at + 15, 1)));
    }
}

/// Top-level ordering audits (spec: reconstruction chunks MUST appear in
/// VP8X, ICCP, ANIM, image-data order; metadata/unknown MAY be anywhere).
/// Shared by the parse (reports) and the F043 Preserve-mode edit gate
/// (Errors refuse the op; warnings never gate).
pub(crate) fn order_issues(order: &[String]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let has = |t: &str| order.iter().any(|o| o == t);
    let count = |t: &str| order.iter().filter(|o| *o == t).count();
    if has("VP8X") {
        if order.first().map(String::as_str) != Some("VP8X") {
            issues.push(Issue::new(Severity::Error, "webp.order", "VP8X must be the first chunk of an extended file"));
        }
        if count("VP8X") > 1 {
            issues.push(Issue::new(Severity::Error, "webp.order", "duplicate VP8X chunk"));
        }
    }
    if has("VP8 ") && has("VP8L") {
        issues.push(Issue::new(Severity::Error, "webp.order", "both VP8 and VP8L bitstreams at top level"));
    }
    if has("ANMF") {
        if has("VP8 ") || has("VP8L") {
            issues.push(Issue::new(Severity::Error, "webp.order", "top-level bitstream chunk alongside ANMF frames"));
        }
        if !has("ANIM") {
            issues.push(Issue::new(Severity::Warning, "webp.order", "ANMF frames without an ANIM chunk"));
        }
        if !has("VP8X") {
            issues.push(Issue::new(Severity::Warning, "webp.order", "ANMF frames without a VP8X chunk"));
        }
    }
    if count("ANIM") > 1 {
        issues.push(Issue::new(Severity::Error, "webp.order", "duplicate ANIM chunk"));
    }
    if has("ANIM") && !has("VP8X") {
        issues.push(Issue::new(Severity::Warning, "webp.order", "ANIM without VP8X (extended format)"));
    }
    if has("ALPH") && !has("VP8X") && !has("ANMF") {
        issues.push(Issue::new(Severity::Warning, "webp.order", "top-level ALPH without VP8X"));
    }
    if !has("VP8 ") && !has("VP8L") && !has("ANMF") {
        issues.push(Issue::new(Severity::Warning, "webp.order", "no image data (VP8/VP8L/ANMF) found"));
    }
    issues
}

/// ANMF frame-data ordering (F043): optional ALPH first, then exactly one
/// VP8/VP8L bitstream. Unknown chunks may appear anywhere.
fn frame_order_issues(order: &[String]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let count = |t: &str| order.iter().filter(|o| *o == t).count();
    let streams = count("VP8 ") + count("VP8L");
    if streams > 1 {
        issues.push(Issue::new(Severity::Error, "webp.order", "more than one bitstream chunk in ANMF frame data"));
    }
    if streams == 0 {
        issues.push(Issue::new(Severity::Warning, "webp.order", "ANMF frame has no VP8/VP8L bitstream"));
    }
    if let (Some(alph), Some(first_stream)) = (
        order.iter().position(|o| o == "ALPH"),
        order.iter().position(|o| o == "VP8 " || o == "VP8L"),
    ) {
        if alph > first_stream {
            issues.push(Issue::new(Severity::Error, "webp.order", "ALPH must precede the bitstream in ANMF frame data"));
        }
    }
    issues
}

fn finish(b: TreeBuilder, issues: Vec<Issue>) -> ParseOutcome {
    match b.build() {
        Ok(tree) => ParseOutcome::new(tree, issues),
        Err(e) => {
            let mut issues = issues;
            issues.push(Issue::new(Severity::Error, "webp.tree", e.to_string()));
            ParseOutcome::new(verbatim_tree(0, NodeKind::Malformed, "raw", NodeFlags::default()), issues)
        }
    }
}

/// Root + one verbatim node (fallback that never drops bytes).
fn verbatim_tree(len: u64, kind: NodeKind, label: &str, flags: NodeFlags) -> rasterweave_core::tree::StructureTree {
    let mut b = TreeBuilder::new("webp", Span::new(0, len)).expect("constant valid root label");
    let root = b.root_id();
    let _ = b.add_node(root, kind, label, Span::new(0, len), flags);
    b.build().expect("two-node tree integrity")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webp::fixture::{
        anmf, chunk, extended_still, riff, simple_lossless, simple_lossy, vp8_data, vp8l_data,
        vp8x, with_unknown_and_trailing, animated,
    };
    use rasterweave_core::ops::Editor;
    use rasterweave_core::tree::PathTarget;
    use rasterweave_core::validation::ValidationStatus;
    use std::sync::Arc;

    /// Parse + serialize must reproduce the input byte-for-byte.
    fn roundtrip(bytes: &[u8]) -> ParseOutcome {
        let out = parse_webp(bytes, &Limits::default());
        let ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree.clone());
        assert_eq!(WebpAdapter.serialize(&ed).unwrap(), bytes, "round trip lost bytes");
        out
    }

    fn codes(out: &ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    #[test]
    fn sniff_ladder_and_registry() {
        let a = WebpAdapter;
        assert_eq!(a.sniff(&simple_lossy()).confidence, Confidence::Certain);
        assert_eq!(a.sniff(b"RIFF\x00\x00\x00\x00WAVE").confidence, Confidence::None);
        assert_eq!(a.sniff(b"RIFF").confidence, Confidence::None);
        assert_eq!(a.sniff(&[]).confidence, Confidence::None);
        let r = crate::default_registry();
        assert_eq!(r.detect(&simple_lossless()).chosen.as_deref(), Some("webp@1"));
        assert_eq!(r.detect(&animated()).chosen.as_deref(), Some("webp@1"));
    }

    #[test]
    fn roundtrip_simple_formats_valid() {
        let out = roundtrip(&simple_lossy());
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        // F045: the VP8 payload gains partition[0] + header + its data node
        // and the single coefficient partition[1] + data (log2 = 0).
        assert_eq!(out.tree.node_count(), 9); // root + header + chunk + data + 5 vp8 nodes
        let out = roundtrip(&simple_lossless());
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        // F044: the VP8L payload gains huffman[0] + lz77 beside the opaque data node.
        assert_eq!(out.tree.node_count(), 6); // root + header + VP8L + huffman + lz77 + data
    }

    #[test]
    fn roundtrip_extended_and_animated_valid() {
        for bytes in [extended_still(), animated()] {
            let out = roundtrip(&bytes);
            assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        }
        // ANMF frame data is walked as nested chunks (one level).
        let out = parse_webp(&animated(), &Limits::default());
        let p = out.tree.resolve_path("webp/ANMF[0]/VP8L[0]").expect("nested VP8L");
        assert!(matches!(p, PathTarget::Node(_)));
        assert!(out.tree.resolve_path("webp/ANMF[0]/ALPH[0]").is_some());
        assert!(out.tree.resolve_path("webp/ANMF[1]/VP8 [0]").is_some());
    }

    #[test]
    fn riff_size_audits_and_trailing() {
        let base = simple_lossy();
        // Declared body past EOF: error, walk to EOF, bytes preserved.
        let mut big = base.clone();
        let n = u32::from_le_bytes(big[4..8].try_into().unwrap()) + 100;
        big[4..8].copy_from_slice(&n.to_le_bytes());
        let out = roundtrip(&big);
        assert!(codes(&out).contains(&"webp.riff_size".to_string()));
        // Declared body short of EOF: trailing node + warning, bytes preserved.
        let mut small = base.clone();
        let n = u32::from_le_bytes(small[4..8].try_into().unwrap()) - 2;
        small[4..8].copy_from_slice(&n.to_le_bytes());
        let out = roundtrip(&small);
        assert!(codes(&out).contains(&"webp.trailing".to_string()));
        let root = out.tree.node(out.tree.root()).unwrap();
        assert!(root.children.iter().any(|&c| out.tree.node(c).unwrap().label == "trailing"));
        // Odd declared size: warning (chunk padding makes it even).
        let mut odd = base.clone();
        let n = u32::from_le_bytes(odd[4..8].try_into().unwrap()) + 1;
        odd[4..8].copy_from_slice(&n.to_le_bytes());
        let out = roundtrip(&odd);
        assert!(codes(&out).contains(&"webp.riff_size".to_string()));
    }

    #[test]
    fn unknown_chunks_and_trailing_verbatim() {
        let bytes = with_unknown_and_trailing();
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"webp.trailing".to_string()));
        let PathTarget::Node(junk) = out.tree.resolve_path("webp/JUNK[0]").unwrap() else { panic!("JUNK node") };
        assert!(out.tree.node(junk).unwrap().flags.unknown);
        assert_eq!(out.status(), ValidationStatus::Warnings);
    }

    #[test]
    fn pad_byte_variants() {
        // Non-zero pad: warning, byte preserved.
        let mut body = chunk(b"JUNK", &[1, 2, 3]);
        let last = body.len() - 1;
        body[last] = 0xFF;
        let bytes = riff(&body);
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"webp.pad".to_string()));
        // Missing pad at EOF: warning, bytes preserved.
        let mut no_pad = b"RIFF".to_vec();
        no_pad.extend_from_slice(&15u32.to_le_bytes()); // 4 + 8 + 3
        no_pad.extend_from_slice(b"WEBP");
        no_pad.extend_from_slice(b"JUNK");
        no_pad.extend_from_slice(&3u32.to_le_bytes());
        no_pad.extend_from_slice(&[1, 2, 3]);
        let out = roundtrip(&no_pad);
        assert!(codes(&out).contains(&"webp.pad".to_string()));
        // Zero pad: no pad issue.
        let ok = riff(&chunk(b"JUNK", &[1, 2, 3]));
        let out = roundtrip(&ok);
        assert!(!codes(&out).contains(&"webp.pad".to_string()));
    }

    #[test]
    fn every_truncation_is_total_and_byte_preserving() {
        let bytes = animated();
        for cut in 0..=bytes.len() {
            let part = &bytes[..cut];
            let out = parse_webp(part, &Limits::default());
            let ed = Editor::new(Arc::from(part.to_vec())).with_tree(out.tree.clone());
            assert_eq!(WebpAdapter.serialize(&ed).unwrap(), part, "cut {cut}");
        }
    }

    #[test]
    fn garbage_is_total() {
        // Deterministic pseudo-random bodies behind a valid RIFF/WEBP head.
        let mut state = 0x1234_5678u64;
        for len in [0usize, 1, 7, 12, 13, 40, 200] {
            let mut bytes = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
            for _ in 0..len {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                bytes.push((state >> 33) as u8);
            }
            let n = (bytes.len() - 8) as u32;
            bytes[4..8].copy_from_slice(&n.to_le_bytes());
            let out = parse_webp(&bytes, &Limits::default());
            let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree.clone());
            assert_eq!(WebpAdapter.serialize(&ed).unwrap(), bytes);
        }
        // Pure garbage without the header: still total + preserved.
        let junk = b"not a riff file at all".to_vec();
        let out = parse_webp(&junk, &Limits::default());
        assert_eq!(out.status(), ValidationStatus::Errors);
        let ed = Editor::new(Arc::from(junk.clone())).with_tree(out.tree.clone());
        assert_eq!(WebpAdapter.serialize(&ed).unwrap(), junk);
    }

    #[test]
    fn vp8x_fields_and_reserved_audit() {
        let out = parse_webp(&extended_still(), &Limits::default());
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/VP8X[0]/canvas_width_minus_one") else { panic!("field") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::U32(1));
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/VP8X[0]/alpha") else { panic!("alpha bit") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::Bits { raw: 1, width: 1 });
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/VP8X[0]/animation") else { panic!("anim bit") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::Bits { raw: 0, width: 1 });
        // Non-zero reserved bits → warning, bytes preserved.
        let bytes = riff(&chunk(b"VP8X", &vp8x(0b1000_0001, 2, 2)));
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"webp.vp8x_reserved".to_string()));
    }

    #[test]
    fn anim_and_anmf_fields() {
        let out = parse_webp(&animated(), &Limits::default());
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANIM[0]/background_color") else { panic!("bgcolor") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::U32(0xFF00_0000));
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANIM[0]/loop_count") else { panic!("loop") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::U16(0));
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANMF[1]/duration") else { panic!("duration") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::U32(80));
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANMF[1]/frame_x") else { panic!("frame_x") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::U32(1));
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANMF[0]/disposal") else { panic!("disposal") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::Bits { raw: 1, width: 1 });
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANMF[1]/blending") else { panic!("blending") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::Bits { raw: 1, width: 1 });
        // ALPH header bits exposed; payload opaque.
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path("webp/ANMF[0]/ALPH[0]/preprocessing") else { panic!("alph prep") };
        assert_eq!(out.tree.node(n).unwrap().fields[fi].value, FieldValue::Bits { raw: 0, width: 2 });
    }

    #[test]
    fn ordering_audits() {
        // VP8X not first.
        let mut body = chunk(b"VP8L", &vp8l_data());
        body.extend(chunk(b"VP8X", &vp8x(0, 2, 2)));
        let out = roundtrip(&riff(&body));
        assert!(out.issues.iter().any(|i| i.code == "webp.order" && i.severity == Severity::Error));
        // Both bitstreams at top level.
        let mut body = chunk(b"VP8 ", &vp8_data());
        body.extend(chunk(b"VP8L", &vp8l_data()));
        let out = roundtrip(&riff(&body));
        assert!(out.issues.iter().any(|i| i.code == "webp.order" && i.message.contains("both")));
        // ANMF without ANIM/VP8X: warnings.
        let frame = chunk(b"VP8L", &vp8l_data());
        let out = roundtrip(&riff(&chunk(b"ANMF", &anmf(0, 0, 2, 2, 40, 0, &frame))));
        assert!(out.issues.iter().any(|i| i.code == "webp.order" && i.message.contains("ANIM")));
        // Duplicate VP8X.
        let mut body = chunk(b"VP8X", &vp8x(0, 2, 2));
        body.extend(chunk(b"VP8X", &vp8x(0, 2, 2)));
        body.extend(chunk(b"VP8L", &vp8l_data()));
        let out = roundtrip(&riff(&body));
        assert!(out.issues.iter().any(|i| i.message.contains("duplicate VP8X")));
    }

    #[test]
    fn limits_are_explicit_and_preserving() {
        let bytes = animated();
        let lim = Limits { max_nodes: 4, ..Limits::default() };
        let out = parse_webp(&bytes, &lim);
        assert!(!out.issues.is_empty());
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree.clone());
        assert_eq!(WebpAdapter.serialize(&ed).unwrap(), bytes);
        let lim = Limits { max_alloc: 4, ..Limits::default() };
        let out = parse_webp(&simple_lossy(), &lim);
        assert!(!out.issues.is_empty());
        let lim = Limits { max_file: 4, ..Limits::default() };
        let out = parse_webp(&bytes, &lim);
        assert_eq!(out.status(), ValidationStatus::Errors);
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree.clone());
        assert_eq!(WebpAdapter.serialize(&ed).unwrap(), bytes);
    }

    #[test]
    fn short_and_empty_inputs() {
        for bytes in [b"".as_slice(), b"RIFF", b"RIFF\x00\x00\x00\x00WEB"] {
            let out = roundtrip(bytes);
            assert!(codes(&out).contains(&"webp.header".to_string()));
        }
        // Wrong magic / form: best-effort walk, explicit errors, preserved.
        let mut bad = simple_lossy();
        bad[0] = b'X';
        let out = roundtrip(&bad);
        assert!(codes(&out).contains(&"webp.riff".to_string()));
        let mut bad = simple_lossy();
        bad[8] = b'X';
        let out = roundtrip(&bad);
        assert!(codes(&out).contains(&"webp.form".to_string()));
    }

    #[test]
    fn truncated_payload_keeps_remainder_verbatim() {
        let bytes = simple_lossy();
        // Declare a payload larger than what remains.
        let mut big = bytes.clone();
        big[16..20].copy_from_slice(&999u32.to_le_bytes());
        let out = roundtrip(&big);
        assert!(codes(&out).contains(&"webp.chunk_size".to_string()));
        let root = out.tree.node(out.tree.root()).unwrap();
        let last = out.tree.node(*root.children.last().unwrap()).unwrap();
        assert_eq!(last.kind, NodeKind::Malformed);
        // Non-printable FourCC: remainder verbatim.
        let mut junk = riff(&[]);
        junk.extend_from_slice(&[0x00, 0x01, 0x02, 0x03, 0, 0, 0, 0]);
        let n = (junk.len() - 8) as u32;
        junk[4..8].copy_from_slice(&n.to_le_bytes());
        let out = roundtrip(&junk);
        assert!(codes(&out).contains(&"webp.chunk_fourcc".to_string()));
    }
}
