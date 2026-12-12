//! Critical-chunk content fields (F015; inventory P08–P18, P49 content rules;
//! W3C PNG Third Edition §11.2 IHDR, §11.3 PLTE, §11.4 IDAT, §11.5 IEND,
//! §11.6 tRNS).
//!
//! [`decorate`] runs during the total chunk walk for *complete* chunks and
//! attaches typed, editable fields (big-endian write-back via the generic
//! `SetField` engine). Validity problems are issues, never repairs: every
//! byte stays editable, including invalid-but-explicit values (TASK 3.5).
//!
//! Tree shape: IHDR/tRNS scalar fields live on the chunk node; repeating
//! structures (PLTE entries, palette tRNS alphas) are child nodes nested
//! under the chunk's `data` payload node, so sibling spans never overlap.
//! PLTE entry *count* is derived (entry node count / data length ÷ 3) — it
//! has no stored bytes, so it is edited by inserting/deleting entries, not
//! by a fake field.

use rasterweave_core::limits::{LimitError, Limits};
use rasterweave_core::tree::{
    Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, TreeBuilder,
};
use rasterweave_core::validation::{Issue, Severity};

/// Interpreted IHDR content (13 bytes). Values are stored verbatim even when
/// invalid; validity is reported separately as issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IhdrInfo {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: u8,
    pub compression: u8,
    pub filter: u8,
    pub interlace: u8,
}

impl IhdrInfo {
    /// Samples per pixel for the color type, or `None` for unknown types.
    pub fn channels(&self) -> Option<u8> {
        match self.color_type {
            0 => Some(1),
            2 => Some(3),
            3 => Some(1),
            4 => Some(2),
            6 => Some(4),
            _ => None,
        }
    }

    /// Bit depths allowed for this color type (PNG Table 11.1).
    pub fn depth_allowed(&self) -> bool {
        match self.color_type {
            0 => matches!(self.bit_depth, 1 | 2 | 4 | 8 | 16),
            2 | 4 | 6 => matches!(self.bit_depth, 8 | 16),
            3 => matches!(self.bit_depth, 1 | 2 | 4 | 8),
            _ => false,
        }
    }

    /// Color-type name for enum display (`None` for undefined values).
    pub fn color_name(color_type: u8) -> Option<&'static str> {
        match color_type {
            0 => Some("grayscale"),
            2 => Some("rgb"),
            3 => Some("palette"),
            4 => Some("grayscale_alpha"),
            6 => Some("rgba"),
            _ => None,
        }
    }
}

/// Cross-chunk context accumulated during the walk (ordering/dependency
/// rules that need more than the chunk type sequence).
#[derive(Debug, Default)]
pub struct ChunkContext {
    pub ihdr: Option<IhdrInfo>,
    pub plte_seen: bool,
    pub plte_count: Option<u64>,
    pub trns_seen: bool,
    pub trns_len: Option<u64>,
}

/// Attach content fields for one complete critical chunk. `data_node` is the
/// chunk's `data` payload child (created by the walk); repeating structures
/// nest under it. `node_count` tracks the walk's node budget.
#[allow(clippy::too_many_arguments)]
pub fn decorate(
    b: &mut TreeBuilder,
    chunk_node: NodeId,
    data_node: Option<NodeId>,
    ty: &str,
    data: &[u8],
    data_start: u64,
    path: &str,
    ctx: &mut ChunkContext,
    limits: &Limits,
    node_count: &mut u64,
    issues: &mut Vec<Issue>,
) {
    match ty {
        "IHDR" => ihdr(b, chunk_node, data, data_start, path, ctx, issues),
        "PLTE" => plte(b, data_node, data, data_start, path, ctx, limits, node_count, issues),
        "tRNS" => trns(b, chunk_node, data_node, data, data_start, path, ctx, limits, node_count, issues),
        _ => {
            let mut a = crate::png::ancillary::Anc {
                b,
                node: chunk_node,
                data_node,
                data,
                at: data_start,
                path,
                ctx,
                limits,
                node_count,
                issues,
            };
            crate::png::ancillary::decorate_ancillary(&mut a);
        }
    }
}

fn u32_be(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn u16_be(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

fn err(code: &str, msg: String, path: &str, span: Span) -> Issue {
    Issue::new(Severity::Error, code, msg).at_target(path).at_span(span)
}

// --- IHDR (P08–P14) ---

fn ihdr(
    b: &mut TreeBuilder,
    node: NodeId,
    data: &[u8],
    at: u64,
    path: &str,
    ctx: &mut ChunkContext,
    issues: &mut Vec<Issue>,
) {
    // The walk already flags length != 13; nothing to interpret then.
    if data.len() != 13 {
        return;
    }
    let info = IhdrInfo {
        width: u32_be(data, 0),
        height: u32_be(data, 4),
        bit_depth: data[8],
        color_type: data[9],
        compression: data[10],
        filter: data[11],
        interlace: data[12],
    };
    let mut f = |name: &str, off: u64, len: u64, v: FieldValue| {
        let _ = b.add_field(node, Field::new(name, Span::new(at + off, len), v).with_endian(Endian::Big));
    };
    f("width", 0, 4, FieldValue::U32(info.width));
    f("height", 4, 4, FieldValue::U32(info.height));
    f("bit_depth", 8, 1, FieldValue::U8(info.bit_depth));
    f("color_type", 9, 1, FieldValue::Enum {
        raw: u64::from(info.color_type),
        name: IhdrInfo::color_name(info.color_type).map(str::to_string),
    });
    f("compression", 10, 1, FieldValue::Enum {
        raw: u64::from(info.compression),
        name: (info.compression == 0).then(|| "deflate".to_string()),
    });
    f("filter", 11, 1, FieldValue::Enum {
        raw: u64::from(info.filter),
        name: (info.filter == 0).then(|| "adaptive".to_string()),
    });
    f("interlace", 12, 1, FieldValue::Enum {
        raw: u64::from(info.interlace),
        name: match info.interlace {
            0 => Some("none".to_string()),
            1 => Some("adam7".to_string()),
            _ => None,
        },
    });

    if info.width == 0 || info.height == 0 {
        issues.push(err("png.ihdr_dims", format!("zero dimension: {}x{}", info.width, info.height), path, Span::new(at, 8)));
    }
    if IhdrInfo::color_name(info.color_type).is_none() {
        issues.push(err("png.ihdr_color_type", format!("undefined color type {}", info.color_type), path, Span::new(at + 9, 1)));
    } else if !info.depth_allowed() {
        issues.push(err(
            "png.ihdr_bit_depth",
            format!("bit depth {} not allowed for color type {}", info.bit_depth, info.color_type),
            path,
            Span::new(at + 8, 2),
        ));
    }
    if info.compression != 0 {
        issues.push(err("png.ihdr_compression", format!("compression method {} (only 0=deflate defined)", info.compression), path, Span::new(at + 10, 1)));
    }
    if info.filter != 0 {
        issues.push(err("png.ihdr_filter", format!("filter method {} (only 0=adaptive defined)", info.filter), path, Span::new(at + 11, 1)));
    }
    if info.interlace > 1 {
        issues.push(err("png.ihdr_interlace", format!("interlace method {} (only 0/1 defined)", info.interlace), path, Span::new(at + 12, 1)));
    }
    ctx.ihdr = Some(info);
}

// --- PLTE (P15) ---

fn plte(
    b: &mut TreeBuilder,
    data_node: Option<NodeId>,
    data: &[u8],
    at: u64,
    path: &str,
    ctx: &mut ChunkContext,
    limits: &Limits,
    node_count: &mut u64,
    issues: &mut Vec<Issue>,
) {
    if ctx.plte_seen {
        issues.push(err("png.plte_duplicate", "duplicate PLTE chunk".into(), path, Span::new(at, data.len() as u64)));
    }
    ctx.plte_seen = true;
    if let Some(ihdr) = ctx.ihdr {
        if matches!(ihdr.color_type, 0 | 4) {
            issues.push(err("png.plte_forbidden", format!("PLTE not allowed for color type {}", ihdr.color_type), path, Span::new(at, data.len() as u64)));
        }
    }
    let count = data.len() as u64 / 3;
    let rem = data.len() % 3;
    if rem != 0 {
        issues.push(err("png.plte_length", format!("PLTE data length {} is not a multiple of 3; {rem} trailing byte(s) kept verbatim", data.len()), path, Span::new(at + (data.len() as u64 - rem as u64), rem as u64)));
    }
    if count == 0 && rem == 0 {
        issues.push(err("png.plte_empty", "PLTE must contain at least one entry".into(), path, Span::new(at, 0)));
    }
    if count > 256 {
        issues.push(err("png.plte_count", format!("{count} palette entries (max 256)", ), path, Span::new(at, data.len() as u64)));
    }
    if let Some(ihdr) = ctx.ihdr {
        if ihdr.color_type == 3 && count > (1u64 << ihdr.bit_depth.min(8)) {
            issues.push(err("png.plte_count", format!("{count} entries exceed 2^{} for bit depth {}", ihdr.bit_depth, ihdr.bit_depth), path, Span::new(at, data.len() as u64)));
        }
    }
    ctx.plte_count = Some(count);
    // tRNS may have preceded PLTE (ordering issue already reported): its
    // alpha count still must not exceed the palette size.
    if ctx.ihdr.map(|i| i.color_type) == Some(3) {
        if let Some(tlen) = ctx.trns_len {
            if tlen > count {
                issues.push(err("png.trns_length", format!("{tlen} tRNS alpha entries exceed {count} PLTE entries"), path, Span::new(at, data.len() as u64)));
            }
        }
    }

    let Some(parent) = data_node else { return };
    let mut made: u64 = 0;
    for i in 0..count {
        if *node_count + 1 > limits.max_nodes {
            issues.push(LimitError::TooManyNodes { count: *node_count, max: limits.max_nodes }.into());
            break;
        }
        let off = i * 3;
        let span = Span::new(at + off, 3);
        let Ok(entry) = b.add_node(parent, NodeKind::Structure, "entry", span, NodeFlags::default()) else { break };
        *node_count += 1;
        made += 1;
        for (k, name) in ["r", "g", "b"].iter().enumerate() {
            let _ = b.add_field(entry, Field::new(*name, Span::new(at + off + k as u64, 1), FieldValue::U8(data[off as usize + k])).with_endian(Endian::Big));
        }
    }
    // Bytes not covered by entry nodes stay verbatim under the data node.
    let covered = made * 3;
    if covered < data.len() as u64 {
        if *node_count + 1 <= limits.max_nodes {
            if b.add_node(parent, NodeKind::Payload, "remainder", Span::new(at + covered, data.len() as u64 - covered), NodeFlags::default()).is_ok() {
                *node_count += 1;
            }
        }
    }
}

// --- tRNS (P16/P17) ---

fn trns(
    b: &mut TreeBuilder,
    chunk_node: NodeId,
    data_node: Option<NodeId>,
    data: &[u8],
    at: u64,
    path: &str,
    ctx: &mut ChunkContext,
    limits: &Limits,
    node_count: &mut u64,
    issues: &mut Vec<Issue>,
) {
    if ctx.trns_seen {
        issues.push(err("png.trns_duplicate", "duplicate tRNS chunk".into(), path, Span::new(at, data.len() as u64)));
    }
    ctx.trns_seen = true;
    ctx.trns_len = Some(data.len() as u64);
    let Some(ihdr) = ctx.ihdr else {
        // No IHDR seen yet (ordering issue already reported by the walk):
        // form is unknowable; data stays an opaque payload.
        return;
    };
    match ihdr.color_type {
        0 => {
            if data.len() != 2 {
                issues.push(err("png.trns_length", format!("grayscale tRNS needs 2 bytes, has {}", data.len()), path, Span::new(at, data.len() as u64)));
                return;
            }
            let _ = b.add_field(chunk_node, Field::new("gray_sample", Span::new(at, 2), FieldValue::U16(u16_be(data, 0))).with_endian(Endian::Big));
        }
        2 => {
            if data.len() != 6 {
                issues.push(err("png.trns_length", format!("RGB tRNS needs 6 bytes, has {}", data.len()), path, Span::new(at, data.len() as u64)));
                return;
            }
            for (k, name) in ["red_sample", "green_sample", "blue_sample"].iter().enumerate() {
                let off = (k * 2) as u64;
                let _ = b.add_field(chunk_node, Field::new(*name, Span::new(at + off, 2), FieldValue::U16(u16_be(data, k * 2))).with_endian(Endian::Big));
            }
        }
        3 => {
            if !ctx.plte_seen {
                issues.push(err("png.order", "tRNS (palette form) before PLTE".into(), path, Span::new(at, data.len() as u64)));
            }
            if let Some(n) = ctx.plte_count {
                if data.len() as u64 > n {
                    issues.push(err("png.trns_length", format!("{} alpha entries exceed {n} PLTE entries", data.len()), path, Span::new(at, data.len() as u64)));
                }
            }
            let Some(parent) = data_node else { return };
            let mut made: u64 = 0;
            for (i, &alpha) in data.iter().enumerate() {
                if *node_count + 1 > limits.max_nodes {
                    issues.push(LimitError::TooManyNodes { count: *node_count, max: limits.max_nodes }.into());
                    break;
                }
                let span = Span::new(at + i as u64, 1);
                let Ok(a) = b.add_node(parent, NodeKind::Structure, "alpha", span, NodeFlags::default()) else { break };
                *node_count += 1;
                made += 1;
                let _ = b.add_field(a, Field::new("value", span, FieldValue::U8(alpha)).with_endian(Endian::Big));
            }
            if made < data.len() as u64 && *node_count + 1 <= limits.max_nodes {
                if b.add_node(parent, NodeKind::Payload, "remainder", Span::new(at + made, data.len() as u64 - made), NodeFlags::default()).is_ok() {
                    *node_count += 1;
                }
            }
        }
        4 | 6 => {
            issues.push(err("png.trns_forbidden", format!("tRNS not allowed for color type {} (alpha channel present)", ihdr.color_type), path, Span::new(at, data.len() as u64)));
        }
        _ => {}
    }
}

/// Ordered IDAT chunk nodes (the "IDAT list" view; P18). Concatenation and
/// payload access arrive with F018.
pub fn idat_nodes(tree: &rasterweave_core::tree::StructureTree) -> Vec<NodeId> {
    let root = tree.root();
    tree.node(root)
        .map(|r| {
            r.children
                .iter()
                .copied()
                .filter(|&c| tree.node(c).map(|n| n.label == "IDAT").unwrap_or(false))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::fixture::{chunk, ihdr_data, minimal_png, palette_png, SIGNATURE};
    use crate::png::parse::parse_png;
    use rasterweave_core::adapter::{FormatAdapter, ParseOutcome};
    use rasterweave_core::ops::{Editor, MutationOp};
    use rasterweave_core::tree::PathTarget;
    use std::sync::Arc;

    fn parse(bytes: &[u8]) -> ParseOutcome {
        parse_png(bytes, &Limits::default())
    }

    fn editor(bytes: &[u8]) -> Editor {
        let out = parse(bytes);
        Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree)
    }

    fn field<'a>(out: &'a ParseOutcome, path: &str) -> &'a FieldValue {
        let PathTarget::Field(n, f) = out.tree.resolve_path(path).unwrap_or_else(|| panic!("field {path}")) else {
            panic!("not a field: {path}")
        };
        &out.tree.node(n).unwrap().fields[f].value
    }

    fn codes(out: &ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    #[test]
    fn ihdr_typed_fields_and_edit_roundtrip() {
        let bytes = minimal_png();
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/IHDR[0]/width"), &FieldValue::U32(2));
        assert_eq!(field(&out, "png/IHDR[0]/height"), &FieldValue::U32(2));
        assert_eq!(field(&out, "png/IHDR[0]/bit_depth"), &FieldValue::U8(8));
        assert_eq!(
            field(&out, "png/IHDR[0]/color_type"),
            &FieldValue::Enum { raw: 2, name: Some("rgb".into()) }
        );
        assert_eq!(
            field(&out, "png/IHDR[0]/interlace"),
            &FieldValue::Enum { raw: 0, name: Some("none".into()) }
        );
        // Edit width through the generic engine; bytes change, CRC is NOT
        // auto-repaired (policy engine is F016).
        let mut ed = editor(&bytes);
        ed.apply(&MutationOp::SetField { target: "png/IHDR[0]/width".into(), value: FieldValue::U32(7) }).unwrap();
        let edited = ed.materialize().unwrap();
        assert_ne!(edited, bytes);
        let out2 = parse(&edited);
        assert_eq!(field(&out2, "png/IHDR[0]/width"), &FieldValue::U32(7));
        assert!(codes(&out2).contains(&"png.crc".to_string()), "bad CRC surfaces as issue, not silent repair");
        // Edited file still round-trips verbatim.
        let ed2 = editor(&edited);
        assert_eq!(crate::png::PngAdapter.serialize(&ed2).unwrap(), edited);
    }

    #[test]
    fn ihdr_invalid_values_flagged_but_editable() {
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(0, 2, 16, 3, 1, 2, 2)));
        bytes.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = parse(&bytes);
        let c = codes(&out);
        for expected in ["png.ihdr_dims", "png.ihdr_bit_depth", "png.ihdr_compression", "png.ihdr_filter", "png.ihdr_interlace", "png.plte_missing"] {
            assert!(c.contains(&expected.to_string()), "missing {expected} in {c:?}");
        }
        // Invalid values remain exposed and editable.
        assert_eq!(field(&out, "png/IHDR[0]/bit_depth"), &FieldValue::U8(16));
        assert_eq!(field(&out, "png/IHDR[0]/compression"), &FieldValue::Enum { raw: 1, name: None });
        let mut ed = editor(&bytes);
        ed.apply(&MutationOp::SetField { target: "png/IHDR[0]/compression".into(), value: FieldValue::U8(0) }).unwrap();
        let out2 = parse(&ed.materialize().unwrap());
        assert!(!codes(&out2).contains(&"png.ihdr_compression".to_string()));
        // Undefined color type.
        let mut bad = SIGNATURE.to_vec();
        bad.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 5, 0, 0, 0)));
        bad.extend_from_slice(&chunk(b"IDAT", &[1]));
        bad.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(codes(&parse(&bad)).contains(&"png.ihdr_color_type".to_string()));
    }

    #[test]
    fn plte_entries_fields_and_edit() {
        let bytes = palette_png();
        let out = parse(&bytes);
        assert!(!codes(&out).iter().any(|c| c.starts_with("png.plte")), "{:?}", out.issues);
        let PathTarget::Node(plte) = out.tree.resolve_path("png/PLTE[0]").unwrap() else { panic!() };
        let data = out.tree.node(plte).unwrap().children[0];
        let dn = out.tree.node(data).unwrap();
        assert_eq!(dn.children.len(), 3, "one node per entry");
        assert_eq!(field(&out, "png/PLTE[0]/data/entry[0]/r"), &FieldValue::U8(10));
        assert_eq!(field(&out, "png/PLTE[0]/data/entry[1]/g"), &FieldValue::U8(50));
        assert_eq!(field(&out, "png/PLTE[0]/data/entry[2]/b"), &FieldValue::U8(90));
        let mut ed = editor(&bytes);
        ed.apply(&MutationOp::SetField { target: "png/PLTE[0]/data/entry[1]/g".into(), value: FieldValue::U8(51) }).unwrap();
        let edited = ed.materialize().unwrap();
        assert_eq!(field(&parse(&edited), "png/PLTE[0]/data/entry[1]/g"), &FieldValue::U8(51));
    }

    #[test]
    fn plte_length_and_count_rules() {
        // Not a multiple of 3: remainder kept verbatim.
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 4, 3, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"PLTE", &[1, 2, 3, 4]));
        bytes.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = parse(&bytes);
        assert!(codes(&out).contains(&"png.plte_length".to_string()));
        let PathTarget::Node(data) = out.tree.resolve_path("png/PLTE[0]/data").unwrap() else { panic!() };
        let labels: Vec<&str> = out.tree.node(data).unwrap().children.iter().map(|&c| out.tree.node(c).unwrap().label.as_str()).collect();
        assert_eq!(labels, vec!["entry", "remainder"]);
        // 257 entries > 256 and > 2^4.
        let big = vec![7u8; 257 * 3];
        let mut bytes2 = SIGNATURE.to_vec();
        bytes2.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 4, 3, 0, 0, 0)));
        bytes2.extend_from_slice(&chunk(b"PLTE", &big));
        bytes2.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes2.extend_from_slice(&chunk(b"IEND", &[]));
        let out2 = parse(&bytes2);
        assert!(out2.issues.iter().any(|i| i.code == "png.plte_count" && i.message.contains("max 256")));
        assert!(out2.issues.iter().any(|i| i.code == "png.plte_count" && i.message.contains("2^4")));
        // PLTE forbidden for grayscale.
        let mut bytes3 = SIGNATURE.to_vec();
        bytes3.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        bytes3.extend_from_slice(&chunk(b"PLTE", &[1, 2, 3]));
        bytes3.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes3.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(codes(&parse(&bytes3)).contains(&"png.plte_forbidden".to_string()));
    }

    #[test]
    fn trns_three_forms() {
        // Palette form: alpha child nodes.
        let out = parse(&palette_png());
        assert_eq!(field(&out, "png/tRNS[0]/data/alpha[0]/value"), &FieldValue::U8(128));
        assert_eq!(field(&out, "png/tRNS[0]/data/alpha[1]/value"), &FieldValue::U8(255));
        // Grayscale form: one U16 field, editable.
        let mut gray = SIGNATURE.to_vec();
        gray.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        gray.extend_from_slice(&chunk(b"tRNS", &[0x12, 0x34]));
        gray.extend_from_slice(&chunk(b"IDAT", &[1]));
        gray.extend_from_slice(&chunk(b"IEND", &[]));
        let outg = parse(&gray);
        assert_eq!(field(&outg, "png/tRNS[0]/gray_sample"), &FieldValue::U16(0x1234));
        let mut ed = editor(&gray);
        ed.apply(&MutationOp::SetField { target: "png/tRNS[0]/gray_sample".into(), value: FieldValue::U16(0xBEEF) }).unwrap();
        assert_eq!(field(&parse(&ed.materialize().unwrap()), "png/tRNS[0]/gray_sample"), &FieldValue::U16(0xBEEF));
        // RGB form: three U16 fields.
        let mut rgb = SIGNATURE.to_vec();
        rgb.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 2, 0, 0, 0)));
        rgb.extend_from_slice(&chunk(b"tRNS", &[0, 1, 0, 2, 0, 3]));
        rgb.extend_from_slice(&chunk(b"IDAT", &[1]));
        rgb.extend_from_slice(&chunk(b"IEND", &[]));
        let outr = parse(&rgb);
        assert_eq!(field(&outr, "png/tRNS[0]/red_sample"), &FieldValue::U16(1));
        assert_eq!(field(&outr, "png/tRNS[0]/green_sample"), &FieldValue::U16(2));
        assert_eq!(field(&outr, "png/tRNS[0]/blue_sample"), &FieldValue::U16(3));
        // Forbidden for alpha color types; wrong lengths flagged.
        let mut rgba = SIGNATURE.to_vec();
        rgba.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 6, 0, 0, 0)));
        rgba.extend_from_slice(&chunk(b"tRNS", &[0, 1]));
        rgba.extend_from_slice(&chunk(b"IDAT", &[1]));
        rgba.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(codes(&parse(&rgba)).contains(&"png.trns_forbidden".to_string()));
        let mut badlen = SIGNATURE.to_vec();
        badlen.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        badlen.extend_from_slice(&chunk(b"tRNS", &[0, 1, 2]));
        badlen.extend_from_slice(&chunk(b"IDAT", &[1]));
        badlen.extend_from_slice(&chunk(b"IEND", &[]));
        assert!(codes(&parse(&badlen)).contains(&"png.trns_length".to_string()));
    }

    #[test]
    fn trns_palette_rules() {
        // tRNS before PLTE + more alphas than entries.
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 4, 3, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"tRNS", &[1, 2, 3]));
        bytes.extend_from_slice(&chunk(b"PLTE", &[1, 2, 3]));
        bytes.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = parse(&bytes);
        let c = codes(&out);
        assert!(c.contains(&"png.order".to_string()), "tRNS before PLTE: {c:?}");
        assert!(c.contains(&"png.trns_length".to_string()), "3 alphas > 1 entry: {c:?}");
        // Duplicate tRNS.
        let mut dup = palette_png();
        let iend_at = dup.len() - 12;
        dup.splice(iend_at..iend_at, chunk(b"tRNS", &[9]));
        assert!(codes(&parse(&dup)).contains(&"png.trns_duplicate".to_string()));
    }

    #[test]
    fn idat_list_view() {
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
        bytes.extend_from_slice(&chunk(b"IDAT", &[1]));
        bytes.extend_from_slice(&chunk(b"IDAT", &[2]));
        bytes.extend_from_slice(&chunk(b"IEND", &[]));
        let out = parse(&bytes);
        let ids = idat_nodes(&out.tree);
        assert_eq!(ids.len(), 2);
        let spans: Vec<u64> = ids.iter().map(|&id| out.tree.node(id).unwrap().span.start).collect();
        assert!(spans[0] < spans[1]);
    }

    #[test]
    fn entry_nodes_respect_node_cap() {
        let bytes = palette_png();
        let tight = Limits { max_nodes: 12, ..Limits::default() };
        let out = parse_png(&bytes, &tight);
        assert!(out.issues.iter().any(|i| i.code == "limit.exceeded"));
        // Bytes still fully covered at top level.
        let t = &out.tree;
        let root = t.root();
        let covered: u64 = t.walk().filter_map(|id| t.node(id)).filter(|n| n.parent == Some(root)).map(|n| n.span.len).sum();
        assert_eq!(covered, bytes.len() as u64);
    }
}
