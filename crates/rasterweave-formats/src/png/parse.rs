//! PNG total chunk parser + adapter (F014; inventory P01–P05, P49 basics,
//! P51; TASK 3.12 lossless preservation).
//!
//! Every byte of the input ends up in exactly one verbatim span: signature,
//! well-formed chunks (length/type/data/CRC), unknown/private chunks,
//! truncated chunks (malformed nodes), and post-IEND trailing data. Problems
//! are issues, never panics, never dropped bytes. Field interpretation of
//! chunk *contents* (IHDR dimensions etc.) arrives with F015.

use std::collections::BTreeMap;

use rasterweave_core::adapter::{AdapterId, Confidence, FormatAdapter, ParseOutcome, SerializeError, Sniff};
use rasterweave_core::document::Document;
use rasterweave_core::preview::{PreviewLimits, PreviewOutcome};
use rasterweave_core::checksum::{adler32, crc32, Crc32};
use rasterweave_core::limits::{to_usize, LimitError, Limits};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, PathTarget, Span, TreeBuilder};
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::validation::{Issue, RecalcPolicy, Severity};

use crate::png::fields::{self, ChunkContext};

/// The 8-byte PNG signature (W3C PNG §5.2).
pub const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

/// Chunk types recognized by this adapter version (PNG Third Edition incl.
/// APNG + HDR). Anything else is preserved verbatim with `unknown` flagged.
const KNOWN_TYPES: &[&str] = &[
    "IHDR", "PLTE", "IDAT", "IEND", "tRNS", "gAMA", "cHRM", "sRGB", "iCCP", "sBIT", "pHYs",
    "tIME", "tEXt", "zTXt", "iTXt", "bKGD", "hIST", "sPLT", "eXIf", "cICP", "mDCV", "cLLI",
    "acTL", "fcTL", "fdAT", "sTER", "oFFs", "sCAL", "pCAL", "dSIG", "fRAc",
];

/// The PNG format adapter (`png@1`).
pub struct PngAdapter;

impl FormatAdapter for PngAdapter {
    fn id(&self) -> AdapterId {
        "png@1".into()
    }

    fn extensions(&self) -> &[&'static str] {
        &["png", "apng"]
    }

    fn sniff(&self, head: &[u8]) -> Sniff {
        if !head.starts_with(&PNG_SIGNATURE) {
            return Sniff::none();
        }
        // Structural plausibility: first chunk should be IHDR of length 13.
        if let (Some(len), Some(ty)) = (read_u32_be(head, 8), head.get(12..16)) {
            if len == 13 && ty == b"IHDR" {
                return Sniff::new(Confidence::Certain, "PNG signature + IHDR first chunk");
            }
        }
        Sniff::new(Confidence::Probable, "PNG signature present")
    }

    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome {
        parse_png(bytes, limits)
    }

    fn apply(
        &self,
        editor: &mut Editor,
        op: &MutationOp,
    ) -> Result<Option<OpOutcome>, MutationError> {
        // Latin-1 text fields (F017): encode chars ≤ U+00FF as single bytes;
        // the generic Text write-back would emit UTF-8 instead.
        if let MutationOp::SetField { target, value: FieldValue::Text(s) } = op {
            let latin1_span = editor.tree().and_then(|tree| {
                let PathTarget::Field(nid, fi) = tree.resolve_path(target)? else { return None };
                let node = tree.node(nid)?;
                let field = node.fields.get(fi)?;
                let is_latin1 = matches!(
                    (node.label.as_str(), field.name.as_str()),
                    ("tEXt", "keyword" | "text")
                        | ("zTXt", "keyword")
                        | ("iTXt", "keyword" | "language_tag")
                        | ("iCCP", "profile_name")
                        | ("sPLT", "palette_name")
                        | ("pCAL", "calibration_name" | "unit_name")
                        | ("sCAL", "pixel_width" | "pixel_height")
                );
                is_latin1.then(|| field.span)
            });
            if let Some(span) = latin1_span {
                let mut bytes = Vec::with_capacity(s.len());
                for c in s.chars() {
                    let cp = u32::from(c);
                    if cp > 0xFF {
                        return Err(MutationError::UnsupportedValue {
                            target: target.clone(),
                            what: "Latin-1 field cannot hold characters above U+00FF",
                        });
                    }
                    bytes.push(cp as u8);
                }
                return Ok(Some(editor.apply(&MutationOp::RawReplace { range: span, bytes })?));
            }
        }
        // Enforce PNG ordering rules on adapter-dispatched structural ops in
        // Preserve mode (F015); the generic engine performs the mutation.
        crate::png::chunks::validate_op(editor, op)?;
        Ok(None)
    }

    /// Export with *requested* CRC/length policy fixups (F016; TASK 3.5).
    ///
    /// Policies: `png.chunk_crc`, `png.chunk_length`, `png.adler32`, each
    /// `Recalculate` / `Preserve` / `Explicit(v)` (mode defaults: Preserve
    /// mode recalculates, Structural/Raw preserve). Fixups are applied to a
    /// materialized *copy* — the document and its history are never touched,
    /// and nothing is repaired silently. Malformed/trailing/collapsed nodes
    /// are skipped verbatim; unknown chunks are covered (they carry CRCs
    /// too). Without a tree there is nothing to locate: pure materialization.
    fn serialize(&self, editor: &Editor) -> Result<Vec<u8>, SerializeError> {
        let mut bytes = editor.materialize()?;
        let Some(tree) = editor.tree() else { return Ok(bytes) };
        let crc_policy = editor.policies().get("png.chunk_crc");
        let len_policy = editor.policies().get("png.chunk_length");
        let adler_policy = editor.policies().get("png.adler32");
        if matches!(crc_policy, RecalcPolicy::Preserve)
            && matches!(len_policy, RecalcPolicy::Preserve)
            && matches!(adler_policy, RecalcPolicy::Preserve)
        {
            return Ok(bytes);
        }
        let write_u32 = |bytes: &mut Vec<u8>, at: usize, v: u64, what: &str| -> Result<(), SerializeError> {
            let v = u32::try_from(v).map_err(|_| SerializeError::Policy {
                message: format!("{what} value {v} does not fit u32"),
            })?;
            bytes[at..at + 4].copy_from_slice(&v.to_be_bytes());
            Ok(())
        };
        let root = tree.root();
        let Some(root_node) = tree.node(root) else { return Ok(bytes) };
        for &cid in &root_node.children {
            let Some(n) = tree.node(cid) else { continue };
            if n.span.len < 12 || n.flags.malformed || n.flags.trailing || !crate::png::chunks::is_chunk_type(&n.label) {
                continue;
            }
            let (Ok(start), Ok(end)) = (to_usize(n.span.start), to_usize(n.span.start + n.span.len)) else { continue };
            if end > bytes.len() || start + 4 > end {
                continue; // spans beyond current bytes: best-effort skip
            }
            match len_policy {
                RecalcPolicy::Recalculate => {
                    write_u32(&mut bytes, start, n.span.len - 12, "chunk length")?;
                }
                RecalcPolicy::Explicit(v) => write_u32(&mut bytes, start, v, "explicit chunk length")?,
                RecalcPolicy::Preserve => {}
            }
            match crc_policy {
                RecalcPolicy::Recalculate => {
                    let crc = crc32(&bytes[start + 4..end - 4]);
                    bytes[end - 4..end].copy_from_slice(&crc.to_be_bytes());
                }
                RecalcPolicy::Explicit(v) => write_u32(&mut bytes, end - 4, v, "explicit chunk CRC")?,
                RecalcPolicy::Preserve => {}
            }
        }
        // Adler-32 policy (F018/F019; P21). The trailer position is known
        // only when the deflate walk reached it (`adler32` field on the
        // last IDAT). Recalculate inflates the IDAT stream and computes
        // the true value; an incomplete decode is a clear policy error,
        // never a silent skip or guess.
        if !matches!(adler_policy, RecalcPolicy::Preserve) {
            let adler_span = root_node.children.iter().rev().find_map(|&cid| {
                let n = tree.node(cid)?;
                if n.label != "IDAT" || n.flags.malformed || n.flags.trailing {
                    return None;
                }
                n.fields.iter().find(|f| f.name == "adler32").map(|f| f.span)
            });
            if let Some(span) = adler_span {
                if let (Ok(at), Ok(end)) = (to_usize(span.start), to_usize(span.start + 4)) {
                    if end <= bytes.len() {
                        match adler_policy {
                            RecalcPolicy::Recalculate => {
                                // F019: compute from the tolerantly inflated
                                // IDAT stream; refuse on incomplete decode.
                                let (stream, _) = crate::png::idat::collect_stream(editor).map_err(|e| SerializeError::Policy {
                                    message: format!("png.adler32 Recalculate: {e}"),
                                })?;
                                let inf = crate::png::decode::tolerant_inflate(&stream, &Limits::default());
                                if !inf.complete {
                                    return Err(SerializeError::Policy {
                                        message: "png.adler32 Recalculate: IDAT stream did not decode completely; cannot compute Adler-32".into(),
                                    });
                                }
                                let v = adler32(&inf.data);
                                bytes[at..at + 4].copy_from_slice(&v.to_be_bytes());
                            }
                            RecalcPolicy::Explicit(v) => write_u32(&mut bytes, at, v, "explicit Adler-32")?,
                            RecalcPolicy::Preserve => {}
                        }
                    }
                }
            }
        }
        Ok(bytes)
    }

    /// Best-effort tolerant preview (F019): own inflate + unfilter +
    /// Adam7 + RGBA8; partial renders and issues per the F013 contract.
    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
        match doc.materialize() {
            Ok(bytes) => crate::png::decode::preview_png(&bytes, lim),
            Err(e) => PreviewOutcome::failed(vec![Issue::new(Severity::Error, "png.preview", e.to_string())]),
        }
    }
}

fn read_u32_be(bytes: &[u8], at: u64) -> Option<u32> {
    let i = to_usize(at).ok()?;
    let b = bytes.get(i..i.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Total PNG parse. See module docs for the preservation contract.
pub fn parse_png(bytes: &[u8], limits: &Limits) -> ParseOutcome {
    let file_len = bytes.len() as u64;
    let mut issues: Vec<Issue> = Vec::new();

    // File cap: keep everything as one verbatim malformed node.
    if let Err(e) = limits.check_file(file_len) {
        let tree = verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() });
        issues.push(e.into());
        return ParseOutcome::new(tree, issues);
    }

    let mut b = match TreeBuilder::new("png", Span::new(0, file_len)) {
        Ok(b) => b,
        Err(e) => {
            // Cannot happen for constant labels; stay total regardless.
            issues.push(Issue::new(Severity::Error, "png.tree", e.to_string()));
            let tree = verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() });
            return ParseOutcome::new(tree, issues);
        }
    };
    let root = b.root_id();
    let mut node_count: u64 = 1;

    // --- Signature (P01) ---
    if file_len < 8 {
        let flags = NodeFlags { malformed: true, ..NodeFlags::default() };
        let _ = b.add_node(root, NodeKind::Malformed, "signature", Span::new(0, file_len), flags);
        issues.push(Issue::new(Severity::Error, "png.signature", "file shorter than the 8-byte PNG signature").at_span(Span::new(0, file_len)));
        return finish(b, issues);
    }
    let sig = bytes.get(..8).unwrap_or(&[]);
    let sig_ok = sig == PNG_SIGNATURE;
    let sig_flags = NodeFlags { malformed: !sig_ok, ..NodeFlags::default() };
    let sig_kind = if sig_ok { NodeKind::Structure } else { NodeKind::Malformed };
    if let Ok(sig_node) = b.add_node(root, sig_kind, "signature", Span::new(0, 8), sig_flags) {
        let _ = b.add_field(sig_node, Field::new("magic", Span::new(0, 8), FieldValue::Bytes(sig.to_vec())));
        node_count += 1;
    }
    if !sig_ok {
        issues.push(Issue::new(Severity::Error, "png.signature", "PNG signature mismatch; chunk walk attempted best-effort").at_span(Span::new(0, 8)));
    }

    // --- Chunk walk (P02–P05) ---
    let mut offset: u64 = 8;
    let mut chunk_index: u64 = 0;
    let mut label_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut seen_ihdr = false;
    let mut seen_idat = false;
    let mut prev_was_idat = false;
    let mut saw_iend = false;
    let mut ctx = ChunkContext::default();
    let mut seen_bkgd_hist = false;
    let mut idats: Vec<(NodeId, String, Span)> = Vec::new();

    while offset < file_len {
        let remaining = file_len - offset;
        if remaining < 8 {
            // Not even a chunk header: verbatim malformed tail (P05).
            let flags = NodeFlags { malformed: true, ..NodeFlags::default() };
            let _ = b.add_node(root, NodeKind::Malformed, "truncated", Span::new(offset, remaining), flags);
            issues.push(Issue::new(Severity::Error, "png.truncated", format!("{remaining} byte(s) at {offset} cannot hold a chunk header")).at_span(Span::new(offset, remaining)));
            break;
        }
        let Some(length) = read_u32_be(bytes, offset) else { break };
        let Some(ty_bytes) = bytes.get(to_usize(offset + 4).unwrap_or(usize::MAX)..to_usize(offset + 8).unwrap_or(usize::MAX)) else { break };
        let ty_ok = ty_bytes.iter().all(|c| c.is_ascii_alphabetic());
        if !ty_ok {
            // Untrustworthy header: keep the whole remainder verbatim.
            let flags = NodeFlags { malformed: true, ..NodeFlags::default() };
            let _ = b.add_node(root, NodeKind::Malformed, "chunk", Span::new(offset, remaining), flags);
            issues.push(Issue::new(Severity::Error, "png.chunk_type", format!("non-alphabetic chunk type at {offset}; remainder preserved verbatim")).at_span(Span::new(offset + 4, 4)));
            break;
        }
        let ty: String = ty_bytes.iter().map(|&c| char::from(c).to_string()).collect();
        if u64::from(length) > limits.max_alloc {
            let flags = NodeFlags { malformed: true, ..NodeFlags::default() };
            let _ = b.add_node(root, NodeKind::Malformed, &ty, Span::new(offset, remaining), flags);
            issues.push(LimitError::AllocationTooLarge { requested: u64::from(length), max: limits.max_alloc }.into());
            break;
        }
        let chunk_total = 12 + u64::from(length); // length <= max_alloc: no overflow
        let complete = offset + chunk_total <= file_len;
        let span = if complete { Span::new(offset, chunk_total) } else { Span::new(offset, remaining) };

        // Node cap: preserve the remainder as trailing instead of exploding.
        if node_count + 2 > limits.max_nodes {
            let flags = NodeFlags { trailing: true, ..NodeFlags::default() };
            let _ = b.add_node(root, NodeKind::Trailing, "trailing", Span::new(offset, remaining), flags);
            issues.push(LimitError::TooManyNodes { count: node_count, max: limits.max_nodes }.into());
            break;
        }

        let known = KNOWN_TYPES.contains(&ty.as_str());
        let flags = NodeFlags { unknown: !known, malformed: !complete, ..NodeFlags::default() };
        let kind = if complete { NodeKind::Structure } else { NodeKind::Malformed };
        let Ok(chunk_node) = b.add_node(root, kind, &ty, span, flags) else { break };
        node_count += 1;
        let seen = label_counts.entry(ty.clone()).or_insert(0);
        let path = format!("png/{ty}[{seen}]");
        *seen += 1;

        // Header fields: length, type, and the four type-byte flag bits.
        let _ = b.add_field(chunk_node, Field::new("length", Span::new(offset, 4), FieldValue::U32(length)).with_endian(Endian::Big));
        let _ = b.add_field(chunk_node, Field::new("type", Span::new(offset + 4, 4), FieldValue::Text(ty.clone())));
        for (i, name) in ["ancillary", "private", "reserved", "safe_to_copy"].iter().enumerate() {
            let byte = ty_bytes.get(i).copied().unwrap_or(0);
            let raw = u64::from((byte >> 5) & 1);
            let _ = b.add_field(chunk_node, Field::new(*name, Span::new(offset + 4 + i as u64, 1), FieldValue::Bits { raw, width: 1 }).with_bit_offset(5));
        }

        // Data payload child (span-referenced, never copied into a field).
        let data_start = offset + 8;
        let data_len = if complete { u64::from(length) } else { remaining - 8 };
        let mut data_node_id = None;
        if data_len > 0 {
            if let Ok(data_node) = b.add_node(chunk_node, NodeKind::Payload, "data", Span::new(data_start, data_len), NodeFlags::default()) {
                data_node_id = Some(data_node);
                node_count += 1;
            }
        }

        if complete {
            // CRC field + verification (P07 inspect; recalc policies: F016).
            let crc_at = data_start + u64::from(length);
            if let Some(stored) = read_u32_be(bytes, crc_at) {
                let _ = b.add_field(chunk_node, Field::new("crc", Span::new(crc_at, 4), FieldValue::U32(stored)).with_endian(Endian::Big));
                let mut crc = Crc32::new();
                crc.update(ty_bytes);
                if let Ok(i) = to_usize(data_start) {
                    if let Some(data) = bytes.get(i..i + length as usize) {
                        crc.update(data);
                    }
                }
                if crc.finish() != stored {
                    issues.push(Issue::new(Severity::Error, "png.crc", format!("{ty} CRC mismatch: stored {stored:#010x}, computed {:#010x}", crc.finish())).at_target(path.clone()).at_span(Span::new(crc_at, 4)));
                }
            }
            // Critical-chunk content fields + validity (F015).
            if let Ok(i) = to_usize(data_start) {
                if let Some(data) = i.checked_add(length as usize).and_then(|end| bytes.get(i..end)) {
                    fields::decorate(&mut b, chunk_node, data_node_id, &ty, data, data_start, &path, &mut ctx, limits, &mut node_count, &mut issues);
                }
            }
            if ty == "IDAT" {
                idats.push((chunk_node, path.clone(), span));
            }
        } else {
            issues.push(Issue::new(Severity::Error, "png.truncated", format!("{ty} at {offset} declares {length} data byte(s) but only {data_len} present; kept verbatim")).at_target(path.clone()).at_span(span));
        }

        // Reserved bit must be 0 (uppercase third letter) per spec.
        if ty_bytes.get(2).is_some_and(|c| c.is_ascii_lowercase()) {
            issues.push(Issue::new(Severity::Warning, "png.reserved_bit", format!("{ty} has the reserved type bit set")).at_target(path.clone()));
        }

        // --- Ordering / dependency basics (P49; full rules F015/F016) ---
        if chunk_index == 0 && ty != "IHDR" {
            issues.push(Issue::new(Severity::Error, "png.order", format!("first chunk is {ty}, expected IHDR")).at_target(path.clone()));
        }
        match ty.as_str() {
            "IHDR" => {
                if length != 13 {
                    issues.push(Issue::new(Severity::Error, "png.ihdr_length", format!("IHDR length {length}, expected 13")).at_target(path.clone()));
                }
                if seen_ihdr {
                    issues.push(Issue::new(Severity::Error, "png.order", "duplicate IHDR").at_target(path.clone()));
                }
                seen_ihdr = true;
            }
            "PLTE" => {
                if seen_idat {
                    issues.push(Issue::new(Severity::Error, "png.order", "PLTE after IDAT").at_target(path.clone()));
                }
                if seen_bkgd_hist {
                    issues.push(Issue::new(Severity::Error, "png.order", "bKGD/hIST must follow PLTE").at_target(path.clone()));
                }
            }
            "IDAT" => {
                if seen_idat && !prev_was_idat {
                    issues.push(Issue::new(Severity::Warning, "png.idat_noncontiguous", "IDAT chunks must be contiguous").at_target(path.clone()));
                }
                seen_idat = true;
            }
            "tRNS" => {
                if seen_idat {
                    issues.push(Issue::new(Severity::Error, "png.order", "tRNS after IDAT").at_target(path.clone()));
                }
            }
            "IEND" => {
                if length != 0 {
                    issues.push(Issue::new(Severity::Warning, "png.iend_length", format!("IEND length {length}, expected 0")).at_target(path.clone()));
                }
                saw_iend = true;
                let end = offset + chunk_total;
                if end < file_len {
                    let tail = file_len - end;
                    let flags = NodeFlags { trailing: true, ..NodeFlags::default() };
                    let _ = b.add_node(root, NodeKind::Trailing, "trailing", Span::new(end, tail), flags);
                    issues.push(Issue::new(Severity::Info, "png.trailing", format!("{tail} byte(s) after IEND preserved verbatim")).at_span(Span::new(end, tail)));
                }
                break;
            }
            _ => {}
        }
        // --- Ancillary ordering / instance rules (F016; W3C PNG Table 5.3) ---
        const SINGLE_INSTANCE: &[&str] = &[
            "gAMA", "cHRM", "sRGB", "iCCP", "sBIT", "pHYs", "bKGD", "hIST", "tIME",
            "acTL", "eXIf", "cICP", "mDCV", "cLLI",
        ];
        if SINGLE_INSTANCE.contains(&ty.as_str()) && label_counts.get(&ty).copied().unwrap_or(0) > 1 {
            issues.push(Issue::new(Severity::Error, "png.duplicate", format!("{ty} may appear only once")).at_target(path.clone()));
        }
        match ty.as_str() {
            "gAMA" | "cHRM" | "sRGB" | "iCCP" | "sBIT" | "cICP" | "mDCV" | "cLLI" => {
                if ctx.plte_seen || seen_idat {
                    issues.push(Issue::new(Severity::Error, "png.order", format!("{ty} must precede PLTE and IDAT")).at_target(path.clone()));
                }
            }
            "bKGD" | "hIST" => {
                if seen_idat {
                    issues.push(Issue::new(Severity::Error, "png.order", format!("{ty} must precede IDAT")).at_target(path.clone()));
                }
                seen_bkgd_hist = true; // after-PLTE checked when PLTE arrives
            }
            "pHYs" | "sPLT" | "acTL" => {
                if seen_idat {
                    issues.push(Issue::new(Severity::Error, "png.order", format!("{ty} must precede IDAT")).at_target(path.clone()));
                }
            }
            _ => {}
        }
        prev_was_idat = ty == "IDAT";
        offset += chunk_total;
        chunk_index += 1;
    }

    // zlib/deflate interpretation across the concatenated IDAT stream (F018).
    crate::png::idat::decorate_zlib(&mut b, bytes, &idats, limits, &mut node_count, &mut issues);

    if !saw_iend {
        issues.push(Issue::new(Severity::Warning, "png.missing_iend", "no IEND found (truncated or malformed file)"));
    }
    if !seen_idat {
        issues.push(Issue::new(Severity::Warning, "png.missing_idat", "no IDAT found"));
    }
    if let Some(ihdr) = ctx.ihdr {
        if ihdr.color_type == 3 && !ctx.plte_seen {
            issues.push(Issue::new(Severity::Error, "png.plte_missing", "color type 3 (palette) requires a PLTE chunk"));
        }
    }
    if label_counts.contains_key("iCCP") && label_counts.contains_key("sRGB") {
        issues.push(Issue::new(Severity::Error, "png.color_conflict", "iCCP and sRGB shall not both appear"));
    }
    let mut out = finish(b, issues);
    // APNG cross-chunk rules (F022): frame count, sequence continuity,
    // ordering and per-frame data. Chunk-content issues were added during
    // decoration; these need the completed tree.
    crate::png::apng::validate_tree(&out.tree, &mut out.issues);
    out
}

fn finish(b: TreeBuilder, issues: Vec<Issue>) -> ParseOutcome {
    match b.build() {
        Ok(tree) => ParseOutcome::new(tree, issues),
        Err(e) => {
            // Integrity failure cannot happen for well-formed construction;
            // stay total: report and fall back to a verbatim tree.
            let mut issues = issues;
            issues.push(Issue::new(Severity::Error, "png.tree", e.to_string()));
            ParseOutcome::new(verbatim_tree(0, NodeKind::Malformed, "raw", NodeFlags::default()), issues)
        }
    }
}

/// Root + one verbatim node (fallback that never drops bytes).
fn verbatim_tree(len: u64, kind: NodeKind, label: &str, flags: NodeFlags) -> rasterweave_core::tree::StructureTree {
    let mut b = TreeBuilder::new("png", Span::new(0, len)).expect("constant valid root label");
    let root = b.root_id();
    let _ = b.add_node(root, kind, label, Span::new(0, len), flags);
    b.build().expect("two-node tree integrity")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::fixture::{chunk, ihdr_data, minimal_png, png_with_unknown_and_trailing, SIGNATURE};
    use rasterweave_core::adapter::AdapterRegistry;
    use rasterweave_core::ops::Editor;
    use rasterweave_core::tree::{NodeKind, PathTarget};
    use rasterweave_core::validation::ValidationStatus;
    use std::sync::Arc;

    fn parse(bytes: &[u8]) -> ParseOutcome {
        parse_png(bytes, &Limits::default())
    }

    fn roundtrip(bytes: &[u8]) -> ParseOutcome {
        let out = parse(bytes);
        let ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree.clone());
        let adapter = PngAdapter;
        assert_eq!(adapter.serialize(&ed).unwrap(), bytes, "serialize(parse(b)) == b");
        out
    }

    #[test]
    fn minimal_roundtrip_and_structure() {
        let bytes = minimal_png();
        let out = roundtrip(&bytes);
        assert_eq!(out.status(), ValidationStatus::Valid, "{:?}", out.issues);
        let t = &out.tree;
        let root = t.root();
        let labels: Vec<&str> = t.node(root).unwrap().children.iter().map(|&c| t.node(c).unwrap().label.as_str()).collect();
        assert_eq!(labels, vec!["signature", "IHDR", "IDAT", "IEND"]);
        // IHDR fields and data child.
        let ihdr = t.resolve_path("png/IHDR[0]").unwrap();
        let PathTarget::Node(ihdr) = ihdr else { panic!("node") };
        let n = t.node(ihdr).unwrap();
        assert_eq!(n.span.len, 12 + 13);
        assert!(n.fields.iter().any(|f| f.name == "length" && f.value == FieldValue::U32(13)));
        assert!(n.fields.iter().any(|f| f.name == "crc"));
        assert_eq!(n.children.len(), 1);
        let data = t.node(n.children[0]).unwrap();
        assert_eq!(data.kind, NodeKind::Payload);
        assert_eq!(data.span.len, 13);
        // IEND has no data child.
        let PathTarget::Node(iend) = t.resolve_path("png/IEND[0]").unwrap() else { panic!("node") };
        assert!(t.node(iend).unwrap().children.is_empty());
    }

    #[test]
    fn unknown_private_chunk_verbatim_with_flag_bits() {
        let bytes = png_with_unknown_and_trailing();
        let out = roundtrip(&bytes);
        let t = &out.tree;
        let PathTarget::Node(prvt) = t.resolve_path("png/prVt[0]").unwrap() else { panic!("node") };
        let n = t.node(prvt).unwrap();
        assert!(n.flags.unknown);
        assert_eq!(n.kind, NodeKind::Structure);
        let bit = |name: &str| n.fields.iter().find(|f| f.name == name).map(|f| f.value.as_u64().unwrap()).unwrap();
        assert_eq!(bit("ancillary"), 1); // 'p' lowercase
        assert_eq!(bit("private"), 1); // 'r' lowercase
        assert_eq!(bit("reserved"), 0); // 'V' uppercase
        assert_eq!(bit("safe_to_copy"), 1); // 't' lowercase
        // Trailing node after IEND.
        let PathTarget::Node(tr) = t.resolve_path("png/trailing[0]").unwrap() else { panic!("node") };
        let tn = t.node(tr).unwrap();
        assert_eq!(tn.kind, NodeKind::Trailing);
        assert!(tn.flags.trailing);
        assert_eq!(tn.span.len, 13);
        assert!(out.issues.iter().any(|i| i.code == "png.trailing" && i.severity == Severity::Info));
    }

    #[test]
    fn truncated_chunk_is_malformed_and_verbatim() {
        let full = minimal_png();
        // Cut inside IHDR data.
        let cut = &full[..8 + 8 + 5];
        let out = roundtrip(cut);
        assert!(out.issues.iter().any(|i| i.code == "png.truncated" && i.severity == Severity::Error));
        assert!(out.issues.iter().any(|i| i.code == "png.missing_iend"));
        let t = &out.tree;
        let PathTarget::Node(ihdr) = t.resolve_path("png/IHDR[0]").unwrap() else { panic!("node") };
        let n = t.node(ihdr).unwrap();
        assert_eq!(n.kind, NodeKind::Malformed);
        assert!(n.flags.malformed);
        assert_eq!(n.span.len, cut.len() as u64 - 8); // verbatim remainder
        // Sub-8-byte tail.
        let out2 = roundtrip(&full[..full.len() - 3]);
        assert!(out2.issues.iter().any(|i| i.code == "png.truncated"));
    }

    #[test]
    fn every_truncation_of_fixture_is_total() {
        let full = minimal_png();
        for n in 0..=full.len() {
            let out = parse(&full[..n]);
            assert!(out.tree.node_count() >= 1);
            // Span coverage: top-level spans tile the input exactly
            // (payload children are nested inside chunk spans).
            let t = &out.tree;
            let root = t.root();
            let covered: u64 = t.walk().filter_map(|id| t.node(id)).filter(|n| n.parent == Some(root)).map(|n| n.span.len).sum();
            assert_eq!(covered, n as u64, "byte coverage at truncation {n}");
        }
    }

    #[test]
    fn bad_crc_reported_not_repaired() {
        let mut bytes = minimal_png();
        // IDAT is the chunk before IEND (12 bytes); its CRC is at len-12-4.
        let crc_at = bytes.len() - 12 - 4;
        bytes[crc_at] ^= 0xFF;
        let out = roundtrip(&bytes);
        assert!(out.issues.iter().any(|i| i.code == "png.crc" && i.severity == Severity::Error));
        // The bad CRC byte is preserved, not fixed.
        assert_eq!(bytes[crc_at], minimal_png()[crc_at] ^ 0xFF);
    }

    #[test]
    fn wrong_signature_still_walks() {
        let mut bytes = minimal_png();
        bytes[0] = 0x00;
        let out = roundtrip(&bytes);
        assert!(out.issues.iter().any(|i| i.code == "png.signature"));
        let t = &out.tree;
        assert!(t.resolve_path("png/IHDR[0]").is_some());
        let PathTarget::Node(sig) = t.resolve_path("png/signature[0]").unwrap() else { panic!("node") };
        assert!(t.node(sig).unwrap().flags.malformed);
    }

    #[test]
    fn ordering_issues() {
        // IDAT before IHDR.
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = roundtrip(&bytes);
        assert!(out.issues.iter().any(|i| i.code == "png.order"));
        // PLTE after IDAT.
        let mut bytes2 = SIGNATURE.to_vec();
        bytes2.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 3, 0, 0, 0)));
        bytes2.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes2.extend_from_slice(&chunk(b"PLTE", &[0, 0, 0]));
        bytes2.extend_from_slice(&chunk(b"IEND", &[]));
        let out2 = roundtrip(&bytes2);
        assert!(out2.issues.iter().any(|i| i.code == "png.order" && i.message.contains("PLTE")));
        // Non-contiguous IDAT.
        let mut bytes3 = SIGNATURE.to_vec();
        bytes3.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        bytes3.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes3.extend_from_slice(&chunk(b"tEXt", b"k\0v"));
        bytes3.extend_from_slice(&chunk(b"IDAT", &[2]));
        bytes3.extend_from_slice(&chunk(b"IEND", &[]));
        let out3 = roundtrip(&bytes3);
        assert!(out3.issues.iter().any(|i| i.code == "png.idat_noncontiguous"));
        // Duplicate IHDR + bad IHDR length.
        let mut bytes4 = SIGNATURE.to_vec();
        bytes4.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        bytes4.extend_from_slice(&chunk(b"IHDR", &[0u8; 5]));
        bytes4.extend_from_slice(&chunk(b"IEND", &[]));
        let out4 = roundtrip(&bytes4);
        assert!(out4.issues.iter().any(|i| i.message.contains("duplicate IHDR")));
        assert!(out4.issues.iter().any(|i| i.code == "png.ihdr_length"));
    }

    #[test]
    fn garbage_type_keeps_remainder_verbatim() {
        let mut bytes = minimal_png();
        bytes[8 + 4] = 0x01; // IHDR type byte -> non-alphabetic
        let out = roundtrip(&bytes);
        assert!(out.issues.iter().any(|i| i.code == "png.chunk_type"));
        let t = &out.tree;
        let PathTarget::Node(n) = t.resolve_path("png/chunk[0]").unwrap() else { panic!("node") };
        assert_eq!(t.node(n).unwrap().span.len, bytes.len() as u64 - 8);
    }

    #[test]
    fn tiny_and_empty_inputs_total() {
        for input in [&b""[..], b"\x89", b"\x89PNG\r\n", &[0u8; 7], &[0u8; 8], &[0u8; 20]] {
            let out = parse(input);
            assert!(out.tree.node_count() >= 1);
        }
    }

    #[test]
    fn limits_enforced() {
        let bytes = minimal_png();
        let small_file = Limits { max_file: 4, ..Limits::default() };
        let out = parse_png(&bytes, &small_file);
        assert!(out.issues.iter().any(|i| i.code == "limit.exceeded"));
        let few_nodes = Limits { max_nodes: 4, ..Limits::default() };
        let out2 = parse_png(&bytes, &few_nodes);
        assert!(out2.issues.iter().any(|i| i.code == "limit.exceeded"));
        // Remainder preserved as trailing under the node cap.
        assert!(out2.tree.walk().filter_map(|id| out2.tree.node(id)).any(|n| n.kind == NodeKind::Trailing));
        let tiny_alloc = Limits { max_alloc: 4, ..Limits::default() };
        let out3 = parse_png(&bytes, &tiny_alloc);
        assert!(out3.issues.iter().any(|i| i.code == "limit.exceeded"));
    }

    #[test]
    fn sniff_confidence_ladder() {
        let a = PngAdapter;
        assert_eq!(a.sniff(&minimal_png()).confidence, Confidence::Certain);
        let mut sig_only = SIGNATURE.to_vec();
        sig_only.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(a.sniff(&sig_only).confidence, Confidence::Probable);
        assert_eq!(a.sniff(b"not a png").confidence, Confidence::None);
        assert_eq!(a.sniff(b"").confidence, Confidence::None);
    }

    #[test]
    fn registry_detects_png() {
        let mut r = AdapterRegistry::new();
        r.register(Box::new(PngAdapter)).unwrap();
        let d = r.detect(&minimal_png());
        assert_eq!(d.chosen.as_deref(), Some("png@1"));
        assert!(d.conflicts.is_empty());
        assert_eq!(r.extension_hint("png"), vec!["png@1".to_string()]);
    }

    #[test]
    fn pseudo_random_garbage_never_panics() {
        // Deterministic LCG garbage (no external RNG needed).
        let mut state = 0x1234_5678_9ABC_DEF0u64;
        for len in [1usize, 2, 7, 8, 9, 16, 33, 64, 129, 512] {
            let mut bytes = Vec::with_capacity(len);
            for _ in 0..len {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                bytes.push((state >> 33) as u8);
            }
            let out = parse(&bytes);
            assert!(out.tree.node_count() >= 1);
        }
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    use crate::png::fixture::{chunk, ihdr_data, minimal_png, png_with_unknown_and_trailing, SIGNATURE};
    use rasterweave_core::ops::{Editor, MutationOp};
    use rasterweave_core::validation::ValidityMode;
    use std::sync::Arc;

    fn editor(bytes: &[u8], mode: ValidityMode) -> Editor {
        let out = parse_png(bytes, &Limits::default());
        let mut ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree);
        ed.set_mode(mode);
        ed
    }

    #[test]
    fn preserve_export_fixes_length_and_crc_after_payload_edit() {
        let bytes = minimal_png();
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        // Adler-32 recalc needs decoded image data (F019); keep it Preserve.
        ed.policies_mut().set("png.adler32", RecalcPolicy::Preserve);
        // Insert 3 bytes strictly inside IDAT data (offsets from the tree).
        let out0 = parse_png(&bytes, &Limits::default());
        let PathTarget::Node(idat) = out0.tree.resolve_path("png/IDAT[0]").unwrap() else { panic!("IDAT") };
        let span = out0.tree.node(idat).unwrap().span;
        let data_len = span.len - 12;
        ed.apply(&MutationOp::RawInsert { at: span.start + 10, bytes: vec![9, 9, 9] }).unwrap();
        let stale = ed.materialize().unwrap();
        assert_ne!(stale, bytes);
        // Export applies requested fixups to a copy; document untouched.
        let exported = PngAdapter.serialize(&ed).unwrap();
        assert_ne!(exported, stale);
        assert_eq!(ed.materialize().unwrap(), stale, "serialize must not mutate the document");
        let out = parse_png(&exported, &Limits::default());
        // The insertion corrupts the deflate stream on purpose; the fixup
        // contract here is chunk frames (length + CRC), not decode validity.
        assert!(!out.issues.iter().any(|i| i.code == "png.crc" || i.code == "png.truncated"), "{:?}", out.issues);
        // IDAT length field now declares data_len + 3 bytes.
        let idat_start = span.start as usize;
        assert_eq!(u32::from_be_bytes(exported[idat_start..idat_start + 4].try_into().unwrap()), (data_len + 3) as u32);
    }

    #[test]
    fn raw_and_structural_keep_bad_crc_deliberately() {
        let mut bytes = minimal_png();
        let crc_at = bytes.len() - 12 - 4;
        bytes[crc_at] ^= 0xFF;
        for mode in [ValidityMode::Raw, ValidityMode::Structural] {
            let ed = editor(&bytes, mode);
            assert_eq!(PngAdapter.serialize(&ed).unwrap(), bytes, "{mode:?} must preserve the bad CRC");
        }
        // Default editor (Raw) round-trip unaffected.
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(parse_png(&bytes, &Limits::default()).tree);
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), bytes);
    }

    #[test]
    fn explicit_crc_and_length_written() {
        let bytes = minimal_png();
        let out0 = parse_png(&bytes, &Limits::default());
        let PathTarget::Node(idat) = out0.tree.resolve_path("png/IDAT[0]").unwrap() else { panic!("IDAT") };
        let span = out0.tree.node(idat).unwrap().span;
        let start = span.start as usize;
        let end = (span.start + span.len) as usize;
        let data_len = (span.len - 12) as u32;
        let mut ed = editor(&bytes, ValidityMode::Raw);
        ed.policies_mut().set("png.chunk_crc", RecalcPolicy::Explicit(0xDEAD_BEEF));
        let exported = PngAdapter.serialize(&ed).unwrap();
        assert_eq!(&exported[end - 4..end], &[0xDE, 0xAD, 0xBE, 0xEF]);
        // Length untouched (Preserve default in Raw mode).
        assert_eq!(u32::from_be_bytes(exported[start..start + 4].try_into().unwrap()), data_len);
        // Explicit length.
        let mut ed2 = editor(&bytes, ValidityMode::Raw);
        ed2.policies_mut().set("png.chunk_length", RecalcPolicy::Explicit(999));
        let ex2 = PngAdapter.serialize(&ed2).unwrap();
        assert_eq!(u32::from_be_bytes(ex2[start..start + 4].try_into().unwrap()), 999);
        // Out-of-range explicit values are policy errors, never truncation.
        let mut ed3 = editor(&bytes, ValidityMode::Raw);
        ed3.policies_mut().set("png.chunk_crc", RecalcPolicy::Explicit(u64::MAX));
        assert!(matches!(PngAdapter.serialize(&ed3), Err(SerializeError::Policy { .. })));
    }

    #[test]
    fn preserve_noop_on_clean_file_and_truncated_skipped() {
        let bytes = minimal_png();
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Preserve); // recalc needs F019
        assert_eq!(PngAdapter.serialize(&ed).unwrap(), bytes);
        // Truncated chunk: malformed node skipped verbatim even in Preserve.
        let cut = &bytes[..8 + 8 + 5];
        let ed2 = editor(cut, ValidityMode::Preserve);
        assert_eq!(PngAdapter.serialize(&ed2).unwrap(), cut);
    }

    #[test]
    fn unknown_chunk_crc_recalculated_in_preserve() {
        let mut bytes = png_with_unknown_and_trailing();
        // Corrupt prVt CRC: prVt starts at 8+25, data len 15 → crc at 8+25+8+15.
        let crc_at = 8 + 25 + 8 + 15;
        bytes[crc_at] ^= 0xFF;
        let mut ed = editor(&bytes, ValidityMode::Preserve);
        ed.policies_mut().set("png.adler32", RecalcPolicy::Preserve); // recalc needs F019
        let exported = PngAdapter.serialize(&ed).unwrap();
        let out = parse_png(&exported, &Limits::default());
        assert!(!out.issues.iter().any(|i| i.code == "png.crc"), "{:?}", out.issues);
        // Trailing bytes untouched.
        assert_eq!(&exported[exported.len() - 13..], b"TRAILING-JUNK");
    }

    #[test]
    fn ancillary_ordering_and_instance_rules() {
        let build = |chunks: Vec<(&[u8; 4], Vec<u8>)>| {
            let mut b = SIGNATURE.to_vec();
            b.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 2, 0, 0, 0)));
            for (ty, data) in chunks {
                b.extend_from_slice(&chunk(ty, &data));
            }
            b.extend_from_slice(&chunk(b"IDAT", &[1]));
            b.extend_from_slice(&chunk(b"IEND", &[]));
            b
        };
        let codes = |b: &[u8]| -> Vec<String> {
            parse_png(b, &Limits::default()).issues.iter().map(|i| i.code.clone()).collect()
        };
        // gAMA after IDAT is impossible in this builder (IDAT last); put gAMA
        // after a first IDAT by appending manually.
        let mut late = build(vec![(b"gAMA", vec![0, 0, 0, 1])]);
        // valid: gAMA before IDAT → no order issue
        assert!(!codes(&late).contains(&"png.order".to_string()));
        // gAMA after IDAT: rebuild with IDAT before gAMA.
        let mut b = SIGNATURE.to_vec();
        b.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 2, 0, 0, 0)));
        b.extend_from_slice(&chunk(b"IDAT", &[1]));
        b.extend_from_slice(&chunk(b"gAMA", &[0, 0, 0, 1]));
        b.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(codes(&b).contains(&"png.order".to_string()));
        // Duplicate gAMA.
        let dup = build(vec![(b"gAMA", vec![0, 0, 0, 1]), (b"gAMA", vec![0, 0, 0, 2])]);
        assert!(codes(&dup).contains(&"png.duplicate".to_string()));
        // bKGD before PLTE (palette image).
        let mut b2 = SIGNATURE.to_vec();
        b2.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 4, 3, 0, 0, 0)));
        b2.extend_from_slice(&chunk(b"bKGD", &[0]));
        b2.extend_from_slice(&chunk(b"PLTE", &[1, 2, 3]));
        b2.extend_from_slice(&chunk(b"IDAT", &[1]));
        b2.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(parse_png(&b2, &Limits::default()).issues.iter().any(|i| i.code == "png.order" && i.message.contains("bKGD")));
        // pHYs after IDAT.
        let mut b3 = SIGNATURE.to_vec();
        b3.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 2, 0, 0, 0)));
        b3.extend_from_slice(&chunk(b"IDAT", &[1]));
        b3.extend_from_slice(&chunk(b"pHYs", &[0, 0, 0, 1, 0, 0, 0, 1, 1]));
        b3.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(codes(&b3).contains(&"png.order".to_string()));
        // iCCP + sRGB conflict.
        let mut iccp = vec![b'p', 0];
        iccp.extend_from_slice(&[0x78, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
        let conflict = build(vec![(b"iCCP", iccp), (b"sRGB", vec![0])]);
        assert!(codes(&conflict).contains(&"png.color_conflict".to_string()));
        // Valid ancillary order: gAMA/cHRM/sRGB/sBIT/pHYs before IDAT, tIME anywhere.
        let ok = build(vec![
            (b"gAMA", vec![0, 0, 0, 1]),
            (b"sRGB", vec![0]),
            (b"pHYs", vec![0, 0, 0, 1, 0, 0, 0, 1, 1]),
            (b"tIME", vec![7, 1, 1, 0, 0, 0]),
        ]);
        let c = codes(&ok);
        assert!(!c.contains(&"png.order".to_string()) && !c.contains(&"png.duplicate".to_string()), "{c:?}");
        let _ = &mut late;
    }
}
