//! Ancillary chunk content fields (F017; inventory P28–P44 + discovered
//! registered chunks P52–P57; W3C PNG Third Edition §11.7–§11.17, PNG
//! Extensions Registry).
//!
//! Same contract as [`crate::png::fields`]: typed big-endian fields for
//! fixed-width values, Text fields for strings (Latin-1 decoded to `char`s
//! ≤ U+00FF; UTF-8 for iTXt text/translated keyword), payload children for
//! compressed/opaque regions, validity problems as issues — never repairs.
//! Variable-length text edits shift bytes; the F016 policy engine fixes
//! length/CRC on export when requested.

use rasterweave_core::limits::{LimitError, Limits};
use rasterweave_core::tree::{
    Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, TreeBuilder,
};
use rasterweave_core::validation::{Issue, Severity};

use crate::png::fields::ChunkContext;

/// Decode Latin-1 bytes to a Rust string (each byte → same code point).
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn err(code: &str, msg: String, path: &str, span: Span) -> Issue {
    Issue::new(Severity::Error, code, msg).at_target(path).at_span(span)
}

/// Shared ancillary decoration arguments (mirrors `fields::decorate`).
pub struct Anc<'a> {
    pub b: &'a mut TreeBuilder,
    pub node: NodeId,
    pub data_node: Option<NodeId>,
    pub data: &'a [u8],
    pub at: u64,
    pub path: &'a str,
    pub ctx: &'a ChunkContext,
    pub limits: &'a Limits,
    pub node_count: &'a mut u64,
    pub issues: &'a mut Vec<Issue>,
}

impl Anc<'_> {
    fn field(&mut self, name: &str, off: u64, len: u64, v: FieldValue) {
        let _ = self.b.add_field(self.node, Field::new(name, Span::new(self.at + off, len), v).with_endian(Endian::Big));
    }
    fn u8f(&mut self, name: &str, off: usize) {
        if let Some(&v) = self.data.get(off) {
            self.field(name, off as u64, 1, FieldValue::U8(v));
        }
    }
    fn u16f(&mut self, name: &str, off: usize) {
        if let Some(b) = self.data.get(off..off + 2) {
            self.field(name, off as u64, 2, FieldValue::U16(u16::from_be_bytes([b[0], b[1]])));
        }
    }
    fn u32f(&mut self, name: &str, off: usize) {
        if let Some(b) = self.data.get(off..off + 4) {
            self.field(name, off as u64, 4, FieldValue::U32(u32::from_be_bytes([b[0], b[1], b[2], b[3]])));
        }
    }
    fn i32f(&mut self, name: &str, off: usize) {
        if let Some(b) = self.data.get(off..off + 4) {
            self.field(name, off as u64, 4, FieldValue::I64(i64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))));
        }
    }
    fn enumf(&mut self, name: &str, off: usize, names: &[&'static str]) {
        if let Some(&v) = self.data.get(off) {
            let name_val = names.get(v as usize).map(|s| s.to_string());
            if v as usize >= names.len() {
                self.issues.push(err("png.enum_value", format!("{name} value {v} undefined"), self.path, Span::new(self.at + off as u64, 1)));
            }
            self.field(name, off as u64, 1, FieldValue::Enum { raw: u64::from(v), name: name_val });
        }
    }
    fn bad_len(&mut self, expected: usize) {
        self.issues.push(err("png.anc_length", format!("{} data length {}, expected {expected}", chunk_label(self.path), self.data.len()), self.path, Span::new(self.at, self.data.len() as u64)));
    }
    /// Payload child under the data node for a sub-region.
    fn payload(&mut self, label: &str, off: u64, len: u64) {
        let Some(parent) = self.data_node else { return };
        if len == 0 || *self.node_count + 1 > self.limits.max_nodes {
            return;
        }
        if self.b.add_node(parent, NodeKind::Payload, label, Span::new(self.at + off, len), NodeFlags::default()).is_ok() {
            *self.node_count += 1;
        }
    }
    /// Keyword + null separator at the start of `data` (tEXt/zTXt/iTXt/
    /// iCCP/sPLT/pCAL/sCAL names). Returns keyword byte length.
    fn keyword(&mut self, field_name: &str) -> Option<usize> {
        let Some(null) = self.data.iter().position(|&b| b == 0) else {
            self.issues.push(err("png.keyword", format!("{}: missing null separator after keyword", chunk_label(self.path)), self.path, Span::new(self.at, self.data.len() as u64)));
            return None;
        };
        let kw = &self.data[..null];
        if kw.is_empty() || kw.len() > 79 {
            self.issues.push(err("png.keyword", format!("keyword length {} (must be 1–79)", kw.len()), self.path, Span::new(self.at, null as u64)));
        }
        if kw.iter().any(|&b| !(32..=126).contains(&b) && !(161..=255).contains(&b)) {
            self.issues.push(err("png.keyword", "keyword contains non-printable Latin-1 characters".into(), self.path, Span::new(self.at, null as u64)));
        }
        self.field(field_name, 0, null as u64, FieldValue::Text(latin1(kw)));
        Some(null)
    }
}

fn chunk_label(path: &str) -> &str {
    path.rsplit('/').next().and_then(|s| s.split('[').next()).unwrap_or("chunk")
}

/// Attach content fields for one complete ancillary chunk. Returns `true`
/// when the type was handled here.
pub fn decorate_ancillary(a: &mut Anc) -> bool {
    let ty = chunk_label(a.path);
    match ty {
        "tEXt" => text(a),
        "zTXt" => ztxt(a),
        "iTXt" => itxt(a),
        "gAMA" => gama(a),
        "cHRM" => chrm(a),
        "sRGB" => srgb(a),
        "iCCP" => iccp(a),
        "sBIT" => sbit(a),
        "pHYs" => phys(a),
        "tIME" => time(a),
        "bKGD" => bkgd(a),
        "hIST" => hist(a),
        "sPLT" => splt(a),
        "cICP" => cicp(a),
        "mDCV" => mdcv(a),
        "cLLI" => clli(a),
        "sTER" => ster(a),
        "oFFs" => offs(a),
        "sCAL" => scal(a),
        "pCAL" => pcal(a),
        // APNG animation chunks (F022): typed fields + validity issues.
        "acTL" => crate::png::apng::decorate_actl(a),
        "fcTL" => crate::png::apng::decorate_fctl(a),
        "fdAT" => crate::png::apng::decorate_fdat(a),
        // Opaque payloads: eXIf (shared EXIF engine F052), dSIG, fRAc.
        "eXIf" | "dSIG" | "fRAc" => {}
        _ => return false,
    }
    true
}

// --- Text chunks (P28–P30) ---

fn text(a: &mut Anc) {
    let Some(k) = a.keyword("keyword") else { return };
    let start = k + 1;
    let txt = a.data.get(start..).unwrap_or(&[]);
    a.field("text", start as u64, txt.len() as u64, FieldValue::Text(latin1(txt)));
}

fn ztxt(a: &mut Anc) {
    let Some(k) = a.keyword("keyword") else { return };
    let Some(&method) = a.data.get(k + 1) else {
        a.issues.push(err("png.ztxt_length", "zTXt truncated after keyword (no compression method)".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    a.field("compression_method", (k + 1) as u64, 1, FieldValue::Enum {
        raw: u64::from(method),
        name: (method == 0).then(|| "deflate".to_string()),
    });
    if method != 0 {
        a.issues.push(err("png.ztxt_method", format!("zTXt compression method {method} (only 0 defined)", ), a.path, Span::new(a.at + (k + 1) as u64, 1)));
    }
    let comp_start = (k + 2) as u64;
    a.payload("compressed_text", comp_start, a.data.len() as u64 - comp_start);
}

fn itxt(a: &mut Anc) {
    let Some(k) = a.keyword("keyword") else { return };
    let mut pos = k + 1;
    let Some(&flag) = a.data.get(pos) else {
        a.issues.push(err("png.itxt_length", "iTXt truncated after keyword".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    a.field("compression_flag", pos as u64, 1, FieldValue::U8(flag));
    if flag > 1 {
        a.issues.push(err("png.itxt_flag", format!("compression flag {flag} (0/1 defined)"), a.path, Span::new(a.at + pos as u64, 1)));
    }
    pos += 1;
    a.u8f("compression_method", pos);
    if a.data.get(pos).is_some_and(|&m| m != 0) {
        a.issues.push(err("png.itxt_method", "iTXt compression method must be 0".into(), a.path, Span::new(a.at + pos as u64, 1)));
    }
    pos += 1;
    // Language tag (ASCII, may be empty) + null.
    let Some(lang_end) = a.data.get(pos..).and_then(|d| d.iter().position(|&b| b == 0)) else {
        a.issues.push(err("png.itxt_length", "iTXt missing language-tag separator".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    let lang = &a.data[pos..pos + lang_end];
    if lang.iter().any(|b| !b.is_ascii()) {
        a.issues.push(err("png.itxt_lang", "language tag must be ASCII".into(), a.path, Span::new(a.at + pos as u64, lang_end as u64)));
    }
    a.field("language_tag", pos as u64, lang_end as u64, FieldValue::Text(latin1(lang)));
    pos += lang_end + 1;
    // Translated keyword (UTF-8, may be empty) + null.
    let Some(tr_end) = a.data.get(pos..).and_then(|d| d.iter().position(|&b| b == 0)) else {
        a.issues.push(err("png.itxt_length", "iTXt missing translated-keyword separator".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    let tr = &a.data[pos..pos + tr_end];
    match std::str::from_utf8(tr) {
        Ok(s) => a.field("translated_keyword", pos as u64, tr_end as u64, FieldValue::Text(s.to_string())),
        Err(_) => a.issues.push(err("png.itxt_utf8", "translated keyword is not valid UTF-8".into(), a.path, Span::new(a.at + pos as u64, tr_end as u64))),
    }
    pos += tr_end + 1;
    // Text: UTF-8 when uncompressed, opaque zlib payload when compressed.
    let txt = a.data.get(pos..).unwrap_or(&[]);
    if flag == 1 {
        a.payload("compressed_text", pos as u64, txt.len() as u64);
    } else {
        match std::str::from_utf8(txt) {
            Ok(s) => a.field("text", pos as u64, txt.len() as u64, FieldValue::Text(s.to_string())),
            Err(_) => a.issues.push(err("png.itxt_utf8", "iTXt text is not valid UTF-8".into(), a.path, Span::new(a.at + pos as u64, txt.len() as u64))),
        }
    }
}

// --- Color / display chunks (P32–P36, P42–P44) ---

fn gama(a: &mut Anc) {
    if a.data.len() != 4 {
        a.bad_len(4);
        return;
    }
    a.u32f("gamma", 0);
    if a.data == [0, 0, 0, 0] {
        a.issues.push(err("png.gamma_zero", "gAMA value 0 is invalid".into(), a.path, Span::new(a.at, 4)));
    }
}

fn chrm(a: &mut Anc) {
    if a.data.len() != 32 {
        a.bad_len(32);
        return;
    }
    for (i, name) in [
        "white_point_x", "white_point_y", "red_x", "red_y", "green_x", "green_y", "blue_x", "blue_y",
    ].iter().enumerate() {
        a.u32f(name, i * 4);
    }
}

fn srgb(a: &mut Anc) {
    if a.data.len() != 1 {
        a.bad_len(1);
        return;
    }
    a.enumf("rendering_intent", 0, &["perceptual", "relative_colorimetric", "saturation", "absolute_colorimetric"]);
}

fn iccp(a: &mut Anc) {
    let Some(k) = a.keyword("profile_name") else { return };
    let Some(&method) = a.data.get(k + 1) else {
        a.issues.push(err("png.iccp_length", "iCCP truncated after profile name".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    a.field("compression_method", (k + 1) as u64, 1, FieldValue::Enum {
        raw: u64::from(method),
        name: (method == 0).then(|| "deflate".to_string()),
    });
    if method != 0 {
        a.issues.push(err("png.iccp_method", format!("iCCP compression method {method} (only 0 defined)"), a.path, Span::new(a.at + (k + 1) as u64, 1)));
    }
    let comp_start = (k + 2) as u64;
    a.payload("compressed_profile", comp_start, a.data.len() as u64 - comp_start);
}

fn sbit(a: &mut Anc) {
    let Some(ihdr) = a.ctx.ihdr else {
        // sBIT before IHDR: ordering issue already reported; keep payload.
        return;
    };
    let names: &[&str] = match ihdr.color_type {
        0 => &["gray"],
        2 => &["red", "green", "blue"],
        3 => &["palette"],
        4 => &["gray", "alpha"],
        6 => &["red", "green", "blue", "alpha"],
        _ => return,
    };
    if a.data.len() != names.len() {
        a.bad_len(names.len());
        return;
    }
    let max = if ihdr.color_type == 3 { 8 } else { ihdr.bit_depth };
    for (i, name) in names.iter().enumerate() {
        a.u8f(name, i);
        let v = a.data[i];
        if v == 0 || v > max {
            a.issues.push(err("png.sbit_range", format!("sBIT {name} = {v} (must be 1–{max})"), a.path, Span::new(a.at + i as u64, 1)));
        }
    }
}

fn cicp(a: &mut Anc) {
    if a.data.len() != 4 {
        a.bad_len(4);
        return;
    }
    a.u8f("color_primaries", 0);
    a.u8f("transfer_function", 1);
    a.u8f("matrix_coefficients", 2);
    a.enumf("video_full_range", 3, &["narrow", "full"]);
}

fn mdcv(a: &mut Anc) {
    if a.data.len() != 24 {
        a.bad_len(24);
        return;
    }
    for (i, name) in [
        "red_x", "red_y", "green_x", "green_y", "blue_x", "blue_y",
        "white_point_x", "white_point_y",
    ].iter().enumerate() {
        a.u16f(name, i * 2);
    }
    a.u32f("max_luminance", 16);
    a.u32f("min_luminance", 20);
}

fn clli(a: &mut Anc) {
    if a.data.len() != 8 {
        a.bad_len(8);
        return;
    }
    a.u32f("max_content_light_level", 0);
    a.u32f("max_frame_average_light_level", 4);
}

// --- Physical / time / background (P37–P40) ---

fn phys(a: &mut Anc) {
    if a.data.len() != 9 {
        a.bad_len(9);
        return;
    }
    a.u32f("pixels_per_unit_x", 0);
    a.u32f("pixels_per_unit_y", 4);
    a.enumf("unit", 8, &["unknown", "meter"]);
}

fn time(a: &mut Anc) {
    if a.data.len() != 7 {
        a.bad_len(7);
        return;
    }
    a.u16f("year", 0);
    for (i, name) in ["month", "day", "hour", "minute", "second"].iter().enumerate() {
        a.u8f(name, 2 + i);
    }
    let ranges: [(usize, &str, u8, u8); 5] = [
        (2, "month", 1, 12), (3, "day", 1, 31), (4, "hour", 0, 23),
        (5, "minute", 0, 59), (6, "second", 0, 60), // 60 = leap second
    ];
    for (off, name, lo, hi) in ranges {
        let v = a.data[off];
        if v < lo || v > hi {
            a.issues.push(err("png.time_range", format!("tIME {name} = {v} (valid {lo}–{hi})"), a.path, Span::new(a.at + off as u64, 1)));
        }
    }
}

fn bkgd(a: &mut Anc) {
    let Some(ihdr) = a.ctx.ihdr else { return };
    match ihdr.color_type {
        3 => {
            if a.data.len() != 1 {
                a.bad_len(1);
                return;
            }
            a.u8f("palette_index", 0);
            if let Some(n) = a.ctx.plte_count {
                if u64::from(a.data[0]) >= n {
                    a.issues.push(err("png.bkgd_index", format!("bKGD index {} ≥ {n} palette entries", a.data[0]), a.path, Span::new(a.at, 1)));
                }
            }
        }
        0 | 4 => {
            if a.data.len() != 2 {
                a.bad_len(2);
                return;
            }
            a.u16f("gray", 0);
        }
        2 | 6 => {
            if a.data.len() != 6 {
                a.bad_len(6);
                return;
            }
            a.u16f("red", 0);
            a.u16f("green", 2);
            a.u16f("blue", 4);
        }
        _ => {}
    }
}

fn hist(a: &mut Anc) {
    let Some(n) = a.ctx.plte_count else {
        a.issues.push(err("png.hist_order", "hIST requires a preceding PLTE".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    if a.data.len() as u64 != n * 2 {
        a.issues.push(err("png.hist_length", format!("hIST has {} bytes, expected {} (2 × {n} entries)", a.data.len(), n * 2), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    }
    for i in 0..n as usize {
        a.u16f(&format!("freq{i}"), i * 2);
    }
}

fn splt(a: &mut Anc) {
    let Some(k) = a.keyword("palette_name") else { return };
    let Some(&depth) = a.data.get(k + 1) else {
        a.issues.push(err("png.splt_length", "sPLT truncated after name".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    a.field("sample_depth", (k + 1) as u64, 1, FieldValue::U8(depth));
    let entry_size: usize = match depth {
        8 => 6,
        16 => 10,
        _ => {
            a.issues.push(err("png.splt_depth", format!("sPLT sample depth {depth} (8/16 defined)"), a.path, Span::new(a.at + (k + 1) as u64, 1)));
            return;
        }
    };
    let entries_start = k + 2;
    let entries = a.data.get(entries_start..).unwrap_or(&[]);
    let count = entries.len() / entry_size;
    if entries.len() % entry_size != 0 {
        a.issues.push(err("png.splt_length", format!("sPLT entry region {} bytes is not a multiple of {entry_size}", entries.len()), a.path, Span::new(a.at + entries_start as u64, entries.len() as u64)));
    }
    let Some(parent) = a.data_node else { return };
    let mut made = 0usize;
    for i in 0..count {
        if *a.node_count + 1 > a.limits.max_nodes {
            a.issues.push(LimitError::TooManyNodes { count: *a.node_count, max: a.limits.max_nodes }.into());
            break;
        }
        let off = entries_start + i * entry_size;
        let span = Span::new(a.at + off as u64, entry_size as u64);
        let Ok(entry) = a.b.add_node(parent, NodeKind::Structure, "entry", span, NodeFlags::default()) else { break };
        *a.node_count += 1;
        made += 1;
        let e = &entries[i * entry_size..(i + 1) * entry_size];
        let sample = |a: &mut Anc, name: &str, so: usize, wide: bool| {
            if wide {
                let _ = a.b.add_field(entry, Field::new(name, Span::new(a.at + (off + so) as u64, 2), FieldValue::U16(u16::from_be_bytes([e[so], e[so + 1]]))).with_endian(Endian::Big));
            } else {
                let _ = a.b.add_field(entry, Field::new(name, Span::new(a.at + (off + so) as u64, 1), FieldValue::U8(e[so])).with_endian(Endian::Big));
            }
        };
        let wide = depth == 16;
        let step = if wide { 2 } else { 1 };
        sample(a, "red", 0, wide);
        sample(a, "green", step, wide);
        sample(a, "blue", step * 2, wide);
        sample(a, "alpha", step * 3, wide);
        let freq_off = step * 4;
        let _ = a.b.add_field(entry, Field::new("frequency", Span::new(a.at + (off + freq_off) as u64, 2), FieldValue::U16(u16::from_be_bytes([e[freq_off], e[freq_off + 1]]))).with_endian(Endian::Big));
    }
    let covered = made * entry_size;
    if covered < entries.len() {
        a.payload("remainder", (entries_start + covered) as u64, (entries.len() - covered) as u64);
    }
}

// --- Discovered registered chunks (P52–P57; PNG Extensions Registry) ---

fn ster(a: &mut Anc) {
    if a.data.len() != 1 {
        a.bad_len(1);
        return;
    }
    a.enumf("mode", 0, &["parallel", "cross_eye"]);
}

fn offs(a: &mut Anc) {
    if a.data.len() != 9 {
        a.bad_len(9);
        return;
    }
    a.i32f("x_offset", 0);
    a.i32f("y_offset", 4);
    a.enumf("unit", 8, &["pixels", "micrometers"]);
}

fn scal(a: &mut Anc) {
    if a.data.is_empty() {
        a.issues.push(err("png.scal_length", "sCAL data is empty".into(), a.path, Span::new(a.at, 0)));
        return;
    }
    a.enumf("unit", 0, &["undefined", "meter", "radian"]);
    let rest = a.data.get(1..).unwrap_or(&[]);
    let Some(null) = rest.iter().position(|&b| b == 0) else {
        a.issues.push(err("png.scal_length", "sCAL missing separator between width and height".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    let w = &rest[..null];
    let h = &rest[null + 1..];
    for (name, off, bytes) in [("pixel_width", 1usize, w), ("pixel_height", 1 + null + 1, h)] {
        if bytes.iter().any(|b| !b.is_ascii()) {
            a.issues.push(err("png.scal_ascii", format!("sCAL {name} must be ASCII floating point"), a.path, Span::new(a.at + off as u64, bytes.len() as u64)));
        }
        a.field(name, off as u64, bytes.len() as u64, FieldValue::Text(latin1(bytes)));
    }
}

fn pcal(a: &mut Anc) {
    let Some(k) = a.keyword("calibration_name") else { return };
    let mut pos = k + 1;
    if a.data.len() < pos + 10 {
        a.issues.push(err("png.pcal_length", "pCAL truncated in fixed header".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    }
    a.i32f("original_zero", pos);
    a.i32f("original_max", pos + 4);
    a.u8f("equation_type", pos + 8);
    a.u8f("parameter_count", pos + 9);
    pos += 10;
    let rest = a.data.get(pos..).unwrap_or(&[]);
    let Some(null) = rest.iter().position(|&b| b == 0) else {
        a.issues.push(err("png.pcal_length", "pCAL missing unit-name separator".into(), a.path, Span::new(a.at, a.data.len() as u64)));
        return;
    };
    a.field("unit_name", pos as u64, null as u64, FieldValue::Text(latin1(&rest[..null])));
    let params_off = (pos + null + 1) as u64;
    a.payload("parameters", params_off, a.data.len() as u64 - params_off);
}

#[cfg(test)]
mod tests {
    use crate::png::fixture::{chunk, ihdr_data, minimal_png, SIGNATURE};
    use crate::png::parse::parse_png;
    use rasterweave_core::adapter::{FormatAdapter, ParseOutcome};
    use rasterweave_core::limits::Limits;
    use rasterweave_core::ops::{Editor, MutationOp};
    use rasterweave_core::tree::{FieldValue, PathTarget};
    use std::sync::Arc;

    fn png_with(chunks: Vec<(&[u8; 4], Vec<u8>)>, color: u8) -> Vec<u8> {
        let mut b = SIGNATURE.to_vec();
        b.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, color, 0, 0, 0)));
        if color == 3 {
            b.extend_from_slice(&chunk(b"PLTE", &[1, 2, 3, 4, 5, 6]));
        }
        for (ty, data) in chunks {
            b.extend_from_slice(&chunk(ty, &data));
        }
        b.extend_from_slice(&chunk(b"IDAT", &[1]));
        b.extend_from_slice(&chunk(b"IEND", &[]));
        b
    }

    fn parse(bytes: &[u8]) -> ParseOutcome {
        parse_png(bytes, &Limits::default())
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
    fn text_chunks_fields_and_rules() {
        let bytes = png_with(vec![
            (b"tEXt", b"Title\0RasterWeave".to_vec()),
            (b"zTXt", b"Comment\0\x00\x78\x9C\x03\x00\x00\x00\x00\x01".to_vec()),
            (b"iTXt", "Desc\0\x00\x00en\0Beschreibung\0Héllo".as_bytes().to_vec()),
        ], 2);
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/tEXt[0]/keyword"), &FieldValue::Text("Title".into()));
        assert_eq!(field(&out, "png/tEXt[0]/text"), &FieldValue::Text("RasterWeave".into()));
        assert_eq!(field(&out, "png/zTXt[0]/keyword"), &FieldValue::Text("Comment".into()));
        assert_eq!(field(&out, "png/zTXt[0]/compression_method"), &FieldValue::Enum { raw: 0, name: Some("deflate".into()) });
        assert!(out.tree.resolve_path("png/zTXt[0]/data/compressed_text").is_some());
        assert_eq!(field(&out, "png/iTXt[0]/language_tag"), &FieldValue::Text("en".into()));
        assert_eq!(field(&out, "png/iTXt[0]/translated_keyword"), &FieldValue::Text("Beschreibung".into()));
        assert_eq!(field(&out, "png/iTXt[0]/text"), &FieldValue::Text("Héllo".into()));
        assert!(!codes(&out).iter().any(|c| c.starts_with("png.keyword") || c.starts_with("png.itxt")), "{:?}", out.issues);
        // Round-trip.
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree.clone());
        assert_eq!(crate::png::PngAdapter.serialize(&ed).unwrap(), bytes);
        // Keyword rules: too long, missing separator, non-printable.
        let long = vec![b'k'; 80];
        let mut data = long.clone();
        data.push(0);
        data.extend_from_slice(b"v");
        let bad = png_with(vec![(b"tEXt", data)], 2);
        assert!(codes(&parse(&bad)).contains(&"png.keyword".to_string()));
        let nosep = png_with(vec![(b"tEXt", b"noseparator".to_vec())], 2);
        assert!(codes(&parse(&nosep)).contains(&"png.keyword".to_string()));
        let ctrl = png_with(vec![(b"tEXt", b"bad\x01key\0v".to_vec())], 2);
        assert!(codes(&parse(&ctrl)).contains(&"png.keyword".to_string()));
        // Invalid UTF-8 iTXt text flagged, bytes preserved.
        let badutf = png_with(vec![(b"iTXt", b"K\0\x00\x00\0\0\xFF\xFE".to_vec())], 2);
        assert!(codes(&parse(&badutf)).contains(&"png.itxt_utf8".to_string()));
    }

    #[test]
    fn latin1_text_edit_via_adapter() {
        let bytes = png_with(vec![(b"tEXt", b"Title\0caf\xe9".to_vec())], 2);
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/tEXt[0]/text"), &FieldValue::Text("café".into()));
        let mut ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree);
        // Adapter intercepts: é encodes as single Latin-1 byte 0xE9.
        let outcome = crate::png::PngAdapter.apply(&mut ed, &MutationOp::SetField {
            target: "png/tEXt[0]/text".into(),
            value: FieldValue::Text("thé".into()),
        }).unwrap();
        assert!(outcome.is_some(), "adapter handled the Latin-1 edit");
        let edited = ed.materialize().unwrap();
        assert!(edited.windows(3).any(|w| w == b"th\xe9"), "Latin-1 byte written");
        // Chars beyond U+00FF rejected.
        let out2 = parse(&bytes);
        let mut ed2 = Editor::new(Arc::from(bytes.clone())).with_tree(out2.tree);
        assert!(crate::png::PngAdapter.apply(&mut ed2, &MutationOp::SetField {
            target: "png/tEXt[0]/text".into(),
            value: FieldValue::Text("€".into()),
        }).is_err());
    }

    #[test]
    fn color_and_display_chunks() {
        let mut iccp = b"profile\0\x00".to_vec();
        iccp.extend_from_slice(&[0x78, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
        let bytes = png_with(vec![
            (b"gAMA", vec![0, 0, 0x6E, 0xA4]), // 28324
            (b"cHRM", vec![0u8; 32]),
            (b"sRGB", vec![1]),
            (b"iCCP", iccp),
            (b"sBIT", vec![8, 8, 8]),
            (b"cICP", vec![9, 16, 0, 1]),
            (b"mDCV", vec![0u8; 24]),
            (b"cLLI", vec![0, 0, 0x03, 0xE8, 0, 0, 0x01, 0xF4]),
        ], 2);
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/gAMA[0]/gamma"), &FieldValue::U32(28324));
        assert_eq!(field(&out, "png/cHRM[0]/white_point_x"), &FieldValue::U32(0));
        assert_eq!(field(&out, "png/sRGB[0]/rendering_intent"), &FieldValue::Enum { raw: 1, name: Some("relative_colorimetric".into()) });
        assert_eq!(field(&out, "png/iCCP[0]/profile_name"), &FieldValue::Text("profile".into()));
        assert!(out.tree.resolve_path("png/iCCP[0]/data/compressed_profile").is_some());
        assert_eq!(field(&out, "png/sBIT[0]/red"), &FieldValue::U8(8));
        assert_eq!(field(&out, "png/cICP[0]/color_primaries"), &FieldValue::U8(9));
        assert_eq!(field(&out, "png/cICP[0]/video_full_range"), &FieldValue::Enum { raw: 1, name: Some("full".into()) });
        assert_eq!(field(&out, "png/mDCV[0]/max_luminance"), &FieldValue::U32(0));
        assert_eq!(field(&out, "png/cLLI[0]/max_content_light_level"), &FieldValue::U32(1000));
        // iCCP+sRGB conflict flagged (both present).
        assert!(codes(&out).contains(&"png.color_conflict".to_string()));
        // Invalid values flagged but editable.
        let bad = png_with(vec![(b"gAMA", vec![0, 0, 0, 0]), (b"sRGB", vec![9]), (b"sBIT", vec![0, 8, 8])], 2);
        let c = codes(&parse(&bad));
        assert!(c.contains(&"png.gamma_zero".to_string()));
        assert!(c.contains(&"png.enum_value".to_string()));
        assert!(c.contains(&"png.sbit_range".to_string()));
        // Wrong lengths.
        let short = png_with(vec![(b"gAMA", vec![0, 1]), (b"cHRM", vec![0; 31]), (b"cICP", b"n\0".to_vec())], 2);
        assert!(codes(&parse(&short)).iter().filter(|c| *c == "png.anc_length").count() >= 2);
    }

    #[test]
    fn phys_time_bkgd_hist() {
        let bytes = png_with(vec![
            (b"pHYs", vec![0, 0, 0x0B, 0x13, 0, 0, 0x0B, 0x13, 1]),
            (b"tIME", vec![0x07, 0xE9, 12, 12, 10, 30, 0]),
            (b"bKGD", vec![0, 0, 0, 0xFF, 0, 0]),
        ], 2);
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/pHYs[0]/pixels_per_unit_x"), &FieldValue::U32(2835));
        assert_eq!(field(&out, "png/pHYs[0]/unit"), &FieldValue::Enum { raw: 1, name: Some("meter".into()) });
        assert_eq!(field(&out, "png/tIME[0]/year"), &FieldValue::U16(2025));
        assert_eq!(field(&out, "png/tIME[0]/month"), &FieldValue::U8(12));
        assert_eq!(field(&out, "png/bKGD[0]/red"), &FieldValue::U16(0));
        assert_eq!(field(&out, "png/bKGD[0]/green"), &FieldValue::U16(255));
        // Palette forms: bKGD index + hIST frequencies.
        let pal = png_with(vec![(b"bKGD", vec![1]), (b"hIST", vec![0, 10, 0, 20])], 3);
        let outp = parse(&pal);
        assert_eq!(field(&outp, "png/bKGD[0]/palette_index"), &FieldValue::U8(1));
        assert_eq!(field(&outp, "png/hIST[0]/freq0"), &FieldValue::U16(10));
        assert_eq!(field(&outp, "png/hIST[0]/freq1"), &FieldValue::U16(20));
        // Bad index / wrong hIST length / bad time ranges.
        let badpal = png_with(vec![(b"bKGD", vec![5]), (b"hIST", vec![0, 10])], 3);
        let c = codes(&parse(&badpal));
        assert!(c.contains(&"png.bkgd_index".to_string()));
        assert!(c.contains(&"png.hist_length".to_string()));
        let badtime = png_with(vec![(b"tIME", vec![0x07, 0xE9, 13, 32, 25, 61, 61])], 2);
        assert!(codes(&parse(&badtime)).iter().filter(|c| *c == "png.time_range").count() >= 4);
    }

    #[test]
    fn splt_entries() {
        let mut data = b"pal\0\x08".to_vec();
        data.extend_from_slice(&[10, 20, 30, 255, 0, 1]); // entry 0: freq 1
        data.extend_from_slice(&[40, 50, 60, 128, 0, 2]); // entry 1: freq 2
        let bytes = png_with(vec![(b"sPLT", data)], 2);
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/sPLT[0]/palette_name"), &FieldValue::Text("pal".into()));
        assert_eq!(field(&out, "png/sPLT[0]/sample_depth"), &FieldValue::U8(8));
        assert_eq!(field(&out, "png/sPLT[0]/data/entry[0]/red"), &FieldValue::U8(10));
        assert_eq!(field(&out, "png/sPLT[0]/data/entry[1]/alpha"), &FieldValue::U8(128));
        assert_eq!(field(&out, "png/sPLT[0]/data/entry[1]/frequency"), &FieldValue::U16(2));
        // 16-bit form + bad depth + ragged length.
        let mut d16 = b"p16\0\x10".to_vec();
        d16.extend_from_slice(&[0, 1, 0, 2, 0, 3, 0, 4, 0, 5]);
        let b16 = png_with(vec![(b"sPLT", d16)], 2);
        let o16 = parse(&b16);
        assert_eq!(field(&o16, "png/sPLT[0]/data/entry[0]/green"), &FieldValue::U16(2));
        assert_eq!(field(&o16, "png/sPLT[0]/data/entry[0]/frequency"), &FieldValue::U16(5));
        let bad = png_with(vec![(b"sPLT", b"x\0\x04abc".to_vec())], 2);
        assert!(codes(&parse(&bad)).contains(&"png.splt_depth".to_string()));
        let ragged = png_with(vec![(b"sPLT", b"x\0\x08abcdefg".to_vec())], 2);
        assert!(codes(&parse(&ragged)).contains(&"png.splt_length".to_string()));
    }

    #[test]
    fn discovered_registered_chunks() {
        let bytes = png_with(vec![
            (b"sTER", vec![1]),
            (b"oFFs", vec![0xFF, 0xFF, 0xFF, 0xFE, 0, 0, 0, 5, 0]),
            (b"sCAL", b"\x011.5\02.5".to_vec()),
            (b"pCAL", b"cal\0\0\0\0\0\0\0\0\xFF\x02\x01unit\0p1\0p2".to_vec()),
            (b"dSIG", b"signature".to_vec()),
            (b"fRAc", b"fractal".to_vec()),
        ], 2);
        let out = parse(&bytes);
        assert_eq!(field(&out, "png/sTER[0]/mode"), &FieldValue::Enum { raw: 1, name: Some("cross_eye".into()) });
        assert_eq!(field(&out, "png/oFFs[0]/x_offset"), &FieldValue::I64(-2));
        assert_eq!(field(&out, "png/oFFs[0]/y_offset"), &FieldValue::I64(5));
        assert_eq!(field(&out, "png/sCAL[0]/unit"), &FieldValue::Enum { raw: 1, name: Some("meter".into()) });
        assert_eq!(field(&out, "png/sCAL[0]/pixel_width"), &FieldValue::Text("1.5".into()));
        assert_eq!(field(&out, "png/sCAL[0]/pixel_height"), &FieldValue::Text("2.5".into()));
        assert_eq!(field(&out, "png/pCAL[0]/calibration_name"), &FieldValue::Text("cal".into()));
        assert_eq!(field(&out, "png/pCAL[0]/original_max"), &FieldValue::I64(255));
        assert_eq!(field(&out, "png/pCAL[0]/parameter_count"), &FieldValue::U8(1));
        assert_eq!(field(&out, "png/pCAL[0]/unit_name"), &FieldValue::Text("unit".into()));
        assert!(out.tree.resolve_path("png/pCAL[0]/data/parameters").is_some());
        // dSIG/fRAc/eXIf stay opaque payloads, recognized (not unknown).
        for ty in ["dSIG", "fRAc"] {
            let PathTarget::Node(n) = out.tree.resolve_path(&format!("png/{ty}[0]")).unwrap() else { panic!() };
            assert!(!out.tree.node(n).unwrap().flags.unknown, "{ty} should be known");
        }
        // Round-trip with all discovered chunks.
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree.clone());
        assert_eq!(crate::png::PngAdapter.serialize(&ed).unwrap(), bytes);
        // sCAL missing separator flagged.
        let bad = png_with(vec![(b"sCAL", b"\x011.5".to_vec())], 2);
        assert!(codes(&parse(&bad)).contains(&"png.scal_length".to_string()));
    }

    #[test]
    fn exif_payload_recognized() {
        let bytes = png_with(vec![(b"eXIf", b"II\x2A\x00\x08\x00\x00\x00".to_vec())], 2);
        let out = parse(&bytes);
        let PathTarget::Node(n) = out.tree.resolve_path("png/eXIf[0]").unwrap() else { panic!() };
        assert!(!out.tree.node(n).unwrap().flags.unknown);
        assert!(out.tree.resolve_path("png/eXIf[0]/data").is_some());
        let _ = minimal_png();
    }
}
