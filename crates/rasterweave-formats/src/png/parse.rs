//! PNG total chunk parser + adapter (F014; inventory P01–P05, P49 basics,
//! P51; TASK 3.12 lossless preservation).
//!
//! Every byte of the input ends up in exactly one verbatim span: signature,
//! well-formed chunks (length/type/data/CRC), unknown/private chunks,
//! truncated chunks (malformed nodes), and post-IEND trailing data. Problems
//! are issues, never panics, never dropped bytes. Field interpretation of
//! chunk *contents* (IHDR dimensions etc.) arrives with F015.

use std::collections::BTreeMap;

use rasterweave_core::adapter::{AdapterId, Confidence, FormatAdapter, ParseOutcome, Sniff};
use rasterweave_core::checksum::Crc32;
use rasterweave_core::limits::{to_usize, LimitError, Limits};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeKind, Span, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity};

/// The 8-byte PNG signature (W3C PNG §5.2).
pub const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

/// Chunk types recognized by this adapter version (PNG Third Edition incl.
/// APNG + HDR). Anything else is preserved verbatim with `unknown` flagged.
const KNOWN_TYPES: &[&str] = &[
    "IHDR", "PLTE", "IDAT", "IEND", "tRNS", "gAMA", "cHRM", "sRGB", "iCCP", "sBIT", "pHYs",
    "tIME", "tEXt", "zTXt", "iTXt", "bKGD", "hIST", "sPLT", "eXIf", "cICP", "mDCV", "cLLI",
    "acTL", "fcTL", "fdAT",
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

    // serialize: default materialization (policy fixups arrive with F016).
    // preview: default unavailable until the tolerant decoder (F019).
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
        if data_len > 0 {
            if let Ok(data_node) = b.add_node(chunk_node, NodeKind::Payload, "data", Span::new(data_start, data_len), NodeFlags::default()) {
                let _ = data_node;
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
            }
            "IDAT" => {
                if seen_idat && !prev_was_idat {
                    issues.push(Issue::new(Severity::Warning, "png.idat_noncontiguous", "IDAT chunks must be contiguous").at_target(path.clone()));
                }
                seen_idat = true;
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
        prev_was_idat = ty == "IDAT";
        offset += chunk_total;
        chunk_index += 1;
    }

    if !saw_iend {
        issues.push(Issue::new(Severity::Warning, "png.missing_iend", "no IEND found (truncated or malformed file)"));
    }
    finish(b, issues)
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
