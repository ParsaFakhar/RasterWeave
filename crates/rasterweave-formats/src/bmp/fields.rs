//! BMP DIB field schemas (F024 inspection; editing ops + recalc policies
//! F025). All multi-byte BMP fields are little-endian (wingdi, S22).
//!
//! Variants are dispatched by the DIB header size dword:
//! 12 CORE, 16 OS22X-short, 40 INFO, 52 V2, 56 V3, 64 OS22X-full,
//! 108 V4, 124 V5. Signed width/height use `I64` values over 4-byte spans
//! (the core engine range-checks against the span width); negative height
//! means a top-down pixel array.

use rasterweave_core::tree::{Endian, Field, FieldValue, NodeId, Span, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity};

/// Recognized DIB header variants (by declared header size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DibVariant {
    /// BITMAPCOREHEADER (OS/2 1.x), 12 bytes; u16 dims, RGBTRIPLE palette.
    Core,
    /// OS22XBITMAPHEADER short form, 16 bytes.
    Os22xShort,
    /// BITMAPINFOHEADER, 40 bytes.
    Info,
    /// BITMAPV2INFOHEADER, 52 bytes (INFO + RGB masks).
    V2,
    /// BITMAPV3INFOHEADER, 56 bytes (INFO + RGBA masks).
    V3,
    /// OS22XBITMAPHEADER full form, 64 bytes.
    Os22xFull,
    /// BITMAPV4HEADER, 108 bytes.
    V4,
    /// BITMAPV5HEADER, 124 bytes.
    V5,
}

/// Map a declared DIB header size to a variant.
pub fn dib_variant(size: u32) -> Option<DibVariant> {
    match size {
        12 => Some(DibVariant::Core),
        16 => Some(DibVariant::Os22xShort),
        40 => Some(DibVariant::Info),
        52 => Some(DibVariant::V2),
        56 => Some(DibVariant::V3),
        64 => Some(DibVariant::Os22xFull),
        108 => Some(DibVariant::V4),
        124 => Some(DibVariant::V5),
        _ => None,
    }
}

impl DibVariant {
    /// Tree node label for this variant.
    pub fn label(self) -> &'static str {
        match self {
            Self::Core => "core_header",
            Self::Os22xShort => "os22x_header",
            Self::Info => "info_header",
            Self::V2 => "v2_header",
            Self::V3 => "v3_header",
            Self::Os22xFull => "os22x_full_header",
            Self::V4 => "v4_header",
            Self::V5 => "v5_header",
        }
    }

    /// Palette entry size: RGBTRIPLE (3) for CORE, RGBQUAD (4) otherwise.
    pub fn entry_size(self) -> u64 {
        match self {
            Self::Core => 3,
            _ => 4,
        }
    }

    /// Whether the variant carries the full INFO field set at offset 4..40.
    pub fn has_info_fields(self) -> bool {
        !matches!(self, Self::Core | Self::Os22xShort)
    }
}

/// BI_COMPRESSION names (wingdi). 6 = BI_ALPHABITFIELDS (rare, CE).
pub fn compression_name(raw: u32) -> Option<&'static str> {
    match raw {
        0 => Some("rgb"),
        1 => Some("rle8"),
        2 => Some("rle4"),
        3 => Some("bitfields"),
        4 => Some("jpeg"),
        5 => Some("png"),
        6 => Some("alpha_bitfields"),
        _ => None,
    }
}

/// LCS_CS_TYPE names (V4/V5 `cstypes`).
pub fn cstype_name(raw: u32) -> Option<&'static str> {
    match raw {
        0 => Some("calibrated_rgb"),
        0x7352_4742 => Some("srgb"),
        0x5769_6E20 => Some("windows"),
        _ => None,
    }
}

/// LCS_GM_* intent names (V5 `intent`).
pub fn intent_name(raw: u32) -> Option<&'static str> {
    match raw {
        1 => Some("business"),
        2 => Some("graphics"),
        3 => Some("images"),
        4 => Some("absolute_colorimetric"),
        _ => None,
    }
}

/// BMP row stride in bytes: rows are padded to 4-byte boundaries.
/// `((width * bitcount + 31) / 32) * 4`, checked.
pub fn row_stride(width: u32, bitcount: u16) -> Option<u64> {
    let bits = u64::from(width).checked_mul(u64::from(bitcount))?;
    let words = bits.checked_add(31)? / 32;
    words.checked_mul(4)
}

fn u16_le(bytes: &[u8], at: u64) -> Option<u16> {
    let i = usize::try_from(at).ok()?;
    let b = bytes.get(i..i + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_le(bytes: &[u8], at: u64) -> Option<u32> {
    let i = usize::try_from(at).ok()?;
    let b = bytes.get(i..i + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn i32_le(bytes: &[u8], at: u64) -> Option<i32> {
    u32_le(bytes, at).map(|v| v as i32)
}

/// Attach the field schema for one DIB header node and report invalid
/// values as issues (flagged-but-editable; never repaired).
pub fn decorate_dib(
    b: &mut TreeBuilder,
    node: NodeId,
    variant: DibVariant,
    bytes: &[u8],
    at: u64,
    path: &str,
    issues: &mut Vec<Issue>,
) {
    let mut f = |name: &str, off: u64, len: u64, v: FieldValue| {
        let _ = b.add_field(node, Field::new(name, Span::new(at + off, len), v).with_endian(Endian::Little));
    };
    let warn = |issues: &mut Vec<Issue>, code: &str, msg: String, off: u64, len: u64| {
        issues.push(Issue::new(Severity::Warning, code, msg).at_target(path).at_span(Span::new(at + off, len)));
    };
    let err = |issues: &mut Vec<Issue>, code: &str, msg: String, off: u64, len: u64| {
        issues.push(Issue::new(Severity::Error, code, msg).at_target(path).at_span(Span::new(at + off, len)));
    };

    if let Some(v) = u32_le(bytes, at) {
        f("size", 0, 4, FieldValue::U32(v));
    }
    // Dimensions: CORE uses u16, everything else signed i32.
    let (width, height): (i64, i64) = match variant {
        DibVariant::Core => {
            let w = u16_le(bytes, at + 4).unwrap_or(0);
            let h = u16_le(bytes, at + 6).unwrap_or(0);
            f("width", 4, 2, FieldValue::U16(w));
            f("height", 6, 2, FieldValue::U16(h));
            (i64::from(w), i64::from(h))
        }
        _ => {
            let w = i32_le(bytes, at + 4).unwrap_or(0);
            let h = i32_le(bytes, at + 8).unwrap_or(0);
            f("width", 4, 4, FieldValue::I64(i64::from(w)));
            f("height", 8, 4, FieldValue::I64(i64::from(h)));
            (i64::from(w), i64::from(h))
        }
    };
    if width <= 0 {
        err(issues, "bmp.width", format!("width {width} is not positive"), 4, if variant == DibVariant::Core { 2 } else { 4 });
    }
    if height == 0 {
        err(issues, "bmp.height", "height 0 is invalid".into(), 8, if variant == DibVariant::Core { 2 } else { 4 });
    }
    let (planes_off, bitcount_off) = match variant {
        DibVariant::Core => (8u64, 10u64),
        _ => (12, 14),
    };
    let planes = u16_le(bytes, at + planes_off).unwrap_or(0);
    let bitcount = u16_le(bytes, at + bitcount_off).unwrap_or(0);
    f("planes", planes_off, 2, FieldValue::U16(planes));
    f("bitcount", bitcount_off, 2, FieldValue::U16(bitcount));
    if planes != 1 {
        warn(issues, "bmp.planes", format!("planes {planes}, canonically 1"), planes_off, 2);
    }

    let mut compression = 0u32;
    let mut sizeimage = 0u32;
    let mut clrused = 0u32;
    if variant.has_info_fields() {
        compression = u32_le(bytes, at + 16).unwrap_or(0);
        sizeimage = u32_le(bytes, at + 20).unwrap_or(0);
        let xpels = i32_le(bytes, at + 24).unwrap_or(0);
        let ypels = i32_le(bytes, at + 28).unwrap_or(0);
        clrused = u32_le(bytes, at + 32).unwrap_or(0);
        let clrimportant = u32_le(bytes, at + 36).unwrap_or(0);
        f("compression", 16, 4, FieldValue::Enum { raw: u64::from(compression), name: compression_name(compression).map(str::to_string) });
        f("sizeimage", 20, 4, FieldValue::U32(sizeimage));
        f("xpels_per_meter", 24, 4, FieldValue::I64(i64::from(xpels)));
        f("ypels_per_meter", 28, 4, FieldValue::I64(i64::from(ypels)));
        f("clrused", 32, 4, FieldValue::U32(clrused));
        f("clrimportant", 36, 4, FieldValue::U32(clrimportant));
        if compression_name(compression).is_none() {
            warn(issues, "bmp.compression", format!("unknown compression {compression}"), 16, 4);
        }
        if clrimportant > clrused && clrused > 0 {
            warn(issues, "bmp.clrimportant", format!("clrimportant {clrimportant} exceeds clrused {clrused}"), 36, 4);
        }
    }
    // Compression/bitcount consistency (flagged, editable).
    match compression {
        1 if bitcount != 8 => warn(issues, "bmp.rle_bitcount", format!("RLE8 requires 8bpp, found {bitcount}"), bitcount_off, 2),
        2 if bitcount != 4 => warn(issues, "bmp.rle_bitcount", format!("RLE4 requires 4bpp, found {bitcount}"), bitcount_off, 2),
        3 | 6 if !matches!(bitcount, 16 | 32) => {
            warn(issues, "bmp.bitfields_bpp", format!("BI_BITFIELDS requires 16/32bpp, found {bitcount}"), bitcount_off, 2)
        }
        4 | 5 if bitcount != 0 => warn(issues, "bmp.embedded_bpp", format!("embedded JPEG/PNG expects bitcount 0, found {bitcount}"), bitcount_off, 2),
        _ => {}
    }
    if !matches!(bitcount, 0 | 1 | 4 | 8 | 16 | 24 | 32) {
        warn(issues, "bmp.bitcount", format!("unusual bit count {bitcount}"), bitcount_off, 2);
    }
    let _ = sizeimage; // audits against actual pixel bytes happen in parse

    // Masks inside the header: V2 (RGB), V3/V4/V5 (RGBA).
    let masks_inside = match variant {
        DibVariant::V2 => Some(3u64),
        DibVariant::V3 | DibVariant::V4 | DibVariant::V5 => Some(4),
        _ => None,
    };
    if let Some(count) = masks_inside {
        let names = ["red_mask", "green_mask", "blue_mask", "alpha_mask"];
        for k in 0..count {
            if let Some(v) = u32_le(bytes, at + 40 + k * 4) {
                f(names[k as usize], 40 + k * 4, 4, FieldValue::U32(v));
            }
        }
    }
    match variant {
        DibVariant::Os22xFull => {
            for (name, off) in [("units", 40u64), ("reserved", 42), ("recording", 44), ("rendering", 46)] {
                if let Some(v) = u16_le(bytes, at + off) {
                    f(name, off, 2, FieldValue::U16(v));
                }
            }
            for (name, off) in [("size1", 48u64), ("size2", 52), ("color_encoding", 56), ("identifier", 60)] {
                if let Some(v) = u32_le(bytes, at + off) {
                    f(name, off, 4, FieldValue::U32(v));
                }
            }
        }
        DibVariant::V4 | DibVariant::V5 => {
            if let Some(v) = u32_le(bytes, at + 56) {
                f("cstypes", 56, 4, FieldValue::Enum { raw: u64::from(v), name: cstype_name(v).map(str::to_string) });
            }
            let endpoints = [
                "red_x", "red_y", "red_z", "green_x", "green_y", "green_z", "blue_x", "blue_y", "blue_z",
            ];
            for (k, name) in endpoints.iter().enumerate() {
                let off = 60 + k as u64 * 4;
                if let Some(v) = u32_le(bytes, at + off) {
                    f(name, off, 4, FieldValue::U32(v));
                }
            }
            for (name, off) in [("gamma_red", 96u64), ("gamma_green", 100), ("gamma_blue", 104)] {
                if let Some(v) = u32_le(bytes, at + off) {
                    f(name, off, 4, FieldValue::U32(v));
                }
            }
            if variant == DibVariant::V5 {
                if let Some(v) = u32_le(bytes, at + 108) {
                    f("intent", 108, 4, FieldValue::Enum { raw: u64::from(v), name: intent_name(v).map(str::to_string) });
                }
                for (name, off) in [("profile_data", 112u64), ("profile_size", 116), ("reserved_v5", 120)] {
                    if let Some(v) = u32_le(bytes, at + off) {
                        f(name, off, 4, FieldValue::U32(v));
                    }
                }
            }
        }
        _ => {}
    }
}

/// Attach RGBQUAD/RGBTRIPLE fields to one palette entry node.
pub fn decorate_palette_entry(b: &mut TreeBuilder, entry: NodeId, bytes: &[u8], at: u64, entry_size: u64) {
    let names = ["b", "g", "r"];
    for (k, name) in names.iter().enumerate() {
        let off = at + k as u64;
        if let Ok(i) = usize::try_from(off) {
            if let Some(&v) = bytes.get(i) {
                let _ = b.add_field(entry, Field::new(*name, Span::new(off, 1), FieldValue::U8(v)).with_endian(Endian::Little));
            }
        }
    }
    if entry_size == 4 {
        if let Ok(i) = usize::try_from(at + 3) {
            if let Some(&v) = bytes.get(i) {
                let _ = b.add_field(entry, Field::new("reserved", Span::new(at + 3, 1), FieldValue::U8(v)).with_endian(Endian::Little));
            }
        }
    }
}
