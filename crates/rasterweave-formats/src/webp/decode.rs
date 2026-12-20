//! Tolerant WebP lossless (VP8L) decoding (F046; inventory W19/W28;
//! TASK 3.6/3.12; WebP lossless bitstream spec S15, libwebp
//! `vp8l_dec.c` S35 for the distance→plane table).
//!
//! Own decoder — `image-webp` is an optional differential oracle only
//! (`oracle-webp`, D003). Layers, all total (issues, never panics):
//! - [`decode_vp8l`]: header + full image stream → RGBA8 with partial
//!   output on malformed/truncated data (missing pixels stay zero =
//!   transparent, per the F013 partial-render contract).
//! - `decode_image_stream`: transforms (predictor / cross-color /
//!   subtract-green / color-indexing), color cache, meta prefix groups,
//!   five prefix codes, LZ77 — shared by the main image and the nested
//!   transform/entropy images (which carry no transforms/meta of their own).
//! - Inverse transforms run in reverse read order (spec §4); predictor
//!   border rules and the rightmost-column TR exception follow §4.1.
//!
//! Decoding never gates inspection/editing/export (TASK 3.12).

use rasterweave_core::limits::{LimitError, Limits};
use rasterweave_core::preview::{PreviewImage, PreviewLimits, PreviewOutcome};
use rasterweave_core::validation::{Issue, Severity};

use crate::webp::vp8l::{bad, bspan, div_round_up, Ctx, HuffCode, LsbReader, Stop, WRes};

// ---------------------------------------------------------------------------
// ARGB helpers (spec §2: alpha 31..24, red 23..16, green 15..8, blue 7..0)
// ---------------------------------------------------------------------------

fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
    (a << 24) | (r << 16) | (g << 8) | b
}
fn cha(p: u32) -> u32 { (p >> 24) & 0xff }
fn chr(p: u32) -> u32 { (p >> 16) & 0xff }
fn chg(p: u32) -> u32 { (p >> 8) & 0xff }
fn chb(p: u32) -> u32 { p & 0xff }

/// A decoded WebP lossless image: RGBA8 row-major, possibly partial.
#[derive(Debug, Clone, Default)]
pub struct DecodedWebp {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// True when the whole pixel stream decoded without fatal errors.
    pub complete: bool,
    pub issues: Vec<Issue>,
}

fn here(ctx: &Ctx<'_>, issues: &mut Vec<Issue>, code: &str, msg: impl Into<String>) {
    let pos = ctx.r.pos.min(ctx.r.total_bits());
    let span = bspan(ctx.base, pos, (pos + 1).min(ctx.r.total_bits()));
    issues.push(Issue::new(Severity::Error, code, msg).at_span(span));
}

// ---------------------------------------------------------------------------
// LZ77 distance mapping (spec §5.2.2; libwebp kCodeToPlane, S35)
// ---------------------------------------------------------------------------

/// Distance codes 1..=120 map to a near-neighborhood (x, y) offset; the
/// table packs `yoffset << 4 | (8 - xoffset)` exactly as libwebp does.
const CODE_TO_PLANE: [u8; 120] = [
    0x18, 0x07, 0x17, 0x19, 0x28, 0x06, 0x27, 0x29, 0x16, 0x1a, 0x26, 0x2a,
    0x38, 0x05, 0x37, 0x39, 0x15, 0x1b, 0x36, 0x3a, 0x25, 0x2b, 0x48, 0x04,
    0x47, 0x49, 0x14, 0x1c, 0x35, 0x3b, 0x46, 0x4a, 0x24, 0x2c, 0x58, 0x45,
    0x4b, 0x34, 0x3c, 0x03, 0x57, 0x59, 0x13, 0x1d, 0x56, 0x5a, 0x23, 0x2d,
    0x44, 0x4c, 0x55, 0x5b, 0x33, 0x3d, 0x68, 0x02, 0x67, 0x69, 0x12, 0x1e,
    0x66, 0x6a, 0x22, 0x2e, 0x54, 0x5c, 0x43, 0x4d, 0x65, 0x6b, 0x32, 0x3e,
    0x78, 0x01, 0x77, 0x79, 0x53, 0x5d, 0x11, 0x1f, 0x64, 0x6c, 0x42, 0x4e,
    0x76, 0x7a, 0x21, 0x2f, 0x75, 0x7b, 0x31, 0x3f, 0x63, 0x6d, 0x52, 0x5e,
    0x00, 0x74, 0x7c, 0x41, 0x4f, 0x10, 0x20, 0x62, 0x6e, 0x30, 0x73, 0x7d,
    0x51, 0x5f, 0x40, 0x72, 0x7e, 0x61, 0x6f, 0x50, 0x71, 0x7f, 0x60, 0x70,
];

fn plane_code_to_distance(xsize: u32, plane: u64) -> u64 {
    if plane > 120 {
        return plane - 120;
    }
    let code = u32::from(CODE_TO_PLANE[(plane - 1) as usize]);
    let yoffset = i64::from(code >> 4);
    let xoffset = 8i64 - i64::from(code & 0xf);
    let dist = yoffset * i64::from(xsize) + xoffset;
    dist.max(1) as u64 // dist < 1 can happen for very small widths (libwebp)
}

/// Spec §5.2.3 multiplicative hash. `wrapping_mul` is the *defined* hash
/// operation, not parsed-value arithmetic (3.12 checked-math rule targets
/// lengths/offsets/counts/dimensions).
fn cache_insert(cache: &mut [u32], bits: u64, color: u32) {
    let h = (0x1e35a7bd_u32.wrapping_mul(color)) >> (32 - bits);
    cache[h as usize] = color;
}

// ---------------------------------------------------------------------------
// Transforms (spec §4)
// ---------------------------------------------------------------------------

enum Transform {
    /// Green channel of each predictor-image pixel = mode for that block.
    Predictor { size_bits: u32, modes: Vec<u32> },
    /// Per-block element: (green_to_red, green_to_blue, red_to_blue),
    /// stored as the BLUE/GREEN/RED channels of the transform image.
    CrossColor { size_bits: u32, elements: Vec<u32> },
    SubtractGreen,
    /// Subtraction-decoded palette; `expanded_width` is the image width
    /// before pixel bundling (spec §4.4).
    ColorIndex { palette: Vec<u32>, expanded_width: u32 },
}

/// Palette colors are subtraction-coded (spec §4.4): cumulative add per
/// channel, mod 256.
fn undelta_palette(raw: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(raw.len());
    let mut acc = 0u32;
    for &p in raw {
        acc = argb(
            (cha(acc) + cha(p)) & 0xff,
            (chr(acc) + chr(p)) & 0xff,
            (chg(acc) + chg(p)) & 0xff,
            (chb(acc) + chb(p)) & 0xff,
        );
        out.push(acc);
    }
    out
}

fn avg2(a: u32, b: u32) -> u32 {
    argb(
        (cha(a) + cha(b)) / 2,
        (chr(a) + chr(b)) / 2,
        (chg(a) + chg(b)) / 2,
        (chb(a) + chb(b)) / 2,
    )
}

fn select_pred(l: u32, t: u32, tl: u32) -> u32 {
    let mut pl = 0i32;
    let mut pt = 0i32;
    for shift in [24, 16, 8, 0] {
        let lc = ((l >> shift) & 0xff) as i32;
        let tc = ((t >> shift) & 0xff) as i32;
        let tlc = ((tl >> shift) & 0xff) as i32;
        let est = lc + tc - tlc;
        pl += (est - lc).abs();
        pt += (est - tc).abs();
    }
    if pl < pt { l } else { t }
}

fn clamp8(v: i32) -> u32 { v.clamp(0, 255) as u32 }

fn clamp_add_sub_full(l: u32, t: u32, tl: u32) -> u32 {
    let mut out = 0u32;
    for shift in [24, 16, 8, 0] {
        let a = ((l >> shift) & 0xff) as i32;
        let b = ((t >> shift) & 0xff) as i32;
        let c = ((tl >> shift) & 0xff) as i32;
        out |= clamp8(a + b - c) << shift;
    }
    out
}

fn clamp_add_sub_half(l: u32, t: u32, tl: u32) -> u32 {
    let a = avg2(l, t);
    let mut out = 0u32;
    for shift in [24, 16, 8, 0] {
        let ac = ((a >> shift) & 0xff) as i32;
        let bc = ((tl >> shift) & 0xff) as i32;
        out |= clamp8(ac + (ac - bc) / 2) << shift;
    }
    out
}

fn predict(mode: u32, l: u32, t: u32, tr: u32, tl: u32) -> u32 {
    match mode {
        0 => 0xff00_0000,
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => avg2(avg2(l, tr), t),
        6 => avg2(l, tl),
        7 => avg2(l, t),
        8 => avg2(tl, t),
        9 => avg2(t, tr),
        10 => avg2(avg2(l, tl), avg2(t, tr)),
        11 => select_pred(l, t, tl),
        12 => clamp_add_sub_full(l, t, tl),
        13 => clamp_add_sub_half(l, t, tl),
        _ => 0xff00_0000, // >13 reported as an issue by the caller
    }
}

fn add_residual(res: u32, pred: u32) -> u32 {
    argb(
        (cha(res) + cha(pred)) & 0xff,
        (chr(res) + chr(pred)) & 0xff,
        (chg(res) + chg(pred)) & 0xff,
        (chb(res) + chb(pred)) & 0xff,
    )
}

/// Signed 3.5-fixed-point delta (spec §4.2): (int8 t * int8 c) >> 5.
fn color_delta(t: u32, c: u32) -> i32 {
    ((t as u8 as i8 as i16) * (c as u8 as i8 as i16)) as i32 >> 5
}

fn inverse_predictor(pixels: &mut [u32], width: u32, height: u32, size_bits: u32, modes: &[u32], issues: &mut Vec<Issue>) {
    let mw = div_round_up(u64::from(width), 1 << size_bits) as usize;
    let mut bad_mode = false;
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) as usize;
            let mi = ((y >> size_bits) as usize) * mw + (x >> size_bits) as usize;
            let mut mode = modes.get(mi).map_or(0, |&m| chg(m));
            if mode > 13 {
                if !bad_mode {
                    issues.push(Issue::new(Severity::Error, "webp.vp8l.predictor_mode", format!("predictor mode {mode} > 13; treated as mode 0")));
                    bad_mode = true;
                }
                mode = 0;
            }
            let pred = if x == 0 && y == 0 {
                0xff00_0000
            } else if y == 0 {
                pixels[i - 1] // top row: L regardless of mode
            } else if x == 0 {
                pixels[i - width as usize] // left column: T regardless of mode
            } else {
                let l = pixels[i - 1];
                let t = pixels[i - width as usize];
                let tl = pixels[i - width as usize - 1];
                // Rightmost column: TR = leftmost pixel of the same row (§4.1).
                let tr = if x + 1 == width { pixels[(y * width) as usize] } else { pixels[i - width as usize + 1] };
                predict(mode, l, t, tr, tl)
            };
            pixels[i] = add_residual(pixels[i], pred);
        }
    }
}

fn inverse_cross_color(pixels: &mut [u32], width: u32, height: u32, size_bits: u32, elements: &[u32]) {
    let mw = div_round_up(u64::from(width), 1 << size_bits) as usize;
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) as usize;
            let mi = ((y >> size_bits) as usize) * mw + (x >> size_bits) as usize;
            let Some(&e) = elements.get(mi) else { continue };
            let g2r = chb(e);
            let g2b = chg(e);
            let r2b = chr(e);
            let p = pixels[i];
            let g = chg(p);
            let new_red = (chr(p) as i32 + color_delta(g2r, g)) & 0xff;
            let new_blue = (chb(p) as i32 + color_delta(g2b, g) + color_delta(r2b, new_red as u32)) & 0xff;
            pixels[i] = argb(cha(p), new_red as u32, g, new_blue as u32);
        }
    }
}

fn inverse_color_index(pixels: &mut Vec<u32>, width: &mut u32, height: u32, palette: &[u32], expanded_width: u32) {
    let n = palette.len();
    let width_bits: u32 = if n <= 2 { 3 } else if n <= 4 { 2 } else if n <= 16 { 1 } else { 0 };
    let old_w = *width as usize;
    let new_w = expanded_width as usize;
    let mut out = vec![0u32; new_w * height as usize];
    let bits_per = 8u32 >> width_bits;
    let mask = (1u32 << bits_per) - 1;
    for y in 0..height as usize {
        for x in 0..new_w {
            let idx = if width_bits == 0 {
                chg(pixels[y * old_w + x])
            } else {
                let packed = chg(pixels[y * old_w + (x >> width_bits)]);
                let shift = ((x as u32 & ((1 << width_bits) - 1)) * bits_per) as u32;
                (packed >> shift) & mask
            };
            out[y * new_w + x] = palette.get(idx as usize).copied().unwrap_or(0);
        }
    }
    *pixels = out;
    *width = expanded_width;
}

// ---------------------------------------------------------------------------
// Image stream (spec §5–§7)
// ---------------------------------------------------------------------------

struct MetaInfo {
    bits: u32,
    width: u32,
    map: Vec<u32>,
}

struct ImageOut {
    pixels: Vec<u32>,
    width: u32,
    complete: bool,
}

fn read_group(ctx: &mut Ctx<'_>, green_alpha: usize) -> WRes<[HuffCode; 5]> {
    let mut codes = Vec::with_capacity(5);
    for i in 0..5 {
        let alphabet = if i == 0 { green_alpha } else if i == 4 { 40 } else { 256 };
        let (c, _info) = ctx.prefix_code(alphabet)?;
        codes.push(c);
    }
    Ok([codes.remove(0), codes.remove(0), codes.remove(0), codes.remove(0), codes.remove(0)])
}

/// Decode one image stream (main ARGB image when `level0`, else a nested
/// transform/entropy image). Structural failures return `Err`; a truncated
/// or invalid *pixel* stream keeps the partial output and records issues.
fn decode_image_stream(ctx: &mut Ctx<'_>, xsize: u32, ysize: u32, level0: bool, issues: &mut Vec<Issue>) -> WRes<ImageOut> {
    let total = u64::from(xsize).checked_mul(u64::from(ysize)).ok_or(Stop::Limit(LimitError::Overflow { what: "vp8l image size" }))?;
    if total > ctx.limits.max_inflate / 4 {
        return Err(Stop::Limit(LimitError::InflateTooLarge { total, max: ctx.limits.max_inflate / 4 }));
    }
    let bytes = total.checked_mul(4).ok_or(Stop::Limit(LimitError::Overflow { what: "vp8l pixel buffer" }))?;
    if bytes > ctx.limits.max_alloc {
        return Err(Stop::Limit(LimitError::AllocationTooLarge { requested: bytes, max: ctx.limits.max_alloc }));
    }
    let mut pixels: Vec<u32> = Vec::new();
    pixels.try_reserve_exact(total as usize).map_err(|_| Stop::Limit(LimitError::AllocationFailed { requested: bytes }))?;
    pixels.resize(total as usize, 0);

    // Transforms (level0 only; spec §4). Each type at most once, max four.
    let mut transforms: Vec<Transform> = Vec::new();
    let mut cur_w = xsize;
    let mut seen = 0u8;
    if level0 {
        while ctx.bits(1)? == 1 {
            if seen.count_ones() >= 4 {
                return Err(bad("transform_count", "more than four transforms"));
            }
            let t = ctx.bits(2)?;
            if seen & (1 << t) != 0 {
                return Err(bad("transform_duplicate", format!("transform type {t} appears twice")));
            }
            seen |= 1 << t;
            match t {
                0 | 1 => {
                    let sb = (ctx.bits(3)? + 2) as u32;
                    let tw = div_round_up(u64::from(cur_w), 1 << sb) as u32;
                    let th = div_round_up(u64::from(ysize), 1 << sb) as u32;
                    let sub = decode_image_stream(ctx, tw, th, false, issues)?;
                    if t == 0 {
                        transforms.push(Transform::Predictor { size_bits: sb, modes: sub.pixels });
                    } else {
                        transforms.push(Transform::CrossColor { size_bits: sb, elements: sub.pixels });
                    }
                }
                2 => transforms.push(Transform::SubtractGreen),
                _ => {
                    let n = (ctx.bits(8)? + 1) as u32;
                    let sub = decode_image_stream(ctx, n, 1, false, issues)?;
                    let palette = undelta_palette(&sub.pixels);
                    let width_bits: u32 = if n <= 2 { 3 } else if n <= 4 { 2 } else if n <= 16 { 1 } else { 0 };
                    let expanded = cur_w;
                    cur_w = div_round_up(u64::from(cur_w), 1 << width_bits) as u32;
                    transforms.push(Transform::ColorIndex { palette, expanded_width: expanded });
                }
            }
        }
    }

    // Color cache (§5.2.3), then meta prefix codes (§6.2.2, level0 only).
    let cache_bits = ctx.color_cache()?;
    let mut cache: Option<Vec<u32>> = match cache_bits {
        Some(b) => {
            let mut c = Vec::new();
            c.try_reserve_exact(1usize << b).map_err(|_| Stop::Limit(LimitError::AllocationFailed { requested: (1u64 << b) * 4 }))?;
            c.resize(1usize << b, 0);
            Some(c)
        }
        None => None,
    };
    let mut meta: Option<MetaInfo> = None;
    let mut num_groups = 1usize;
    if level0 && ctx.bits(1)? == 1 {
        let pb = (ctx.bits(3)? + 2) as u32;
        let ew = div_round_up(u64::from(cur_w), 1 << pb) as u32;
        let eh = div_round_up(u64::from(ysize), 1 << pb) as u32;
        let sub = decode_image_stream(ctx, ew, eh, false, issues)?;
        let map: Vec<u32> = sub.pixels.iter().map(|&p| (chr(p) << 8) | chg(p)).collect();
        num_groups = map.iter().copied().max().unwrap_or(0) as usize + 1;
        meta = Some(MetaInfo { bits: pb, width: ew, map });
    }

    let green_alpha = 256 + 24 + cache_bits.map_or(0, |b| 1usize << b);
    let mut groups = Vec::with_capacity(num_groups);
    for _ in 0..num_groups {
        groups.push(read_group(ctx, green_alpha)?);
    }

    // LZ77 pixel stream (§5.2 / §6.2.3).
    let mut pos = 0usize;
    let mut complete = true;
    let total = total as usize;
    let cur_w_us = cur_w as usize;
    while pos < total {
        if ctx.pixel_budget == 0 {
            here(ctx, issues, "webp.vp8l.decode_budget", "pixel work budget exhausted; remainder left transparent");
            complete = false;
            break;
        }
        let (x, y) = ((pos % cur_w_us) as u32, (pos / cur_w_us) as u32);
        let gi = match &meta {
            Some(m) => m.map[((y >> m.bits) * m.width + (x >> m.bits)) as usize] as usize,
            None => 0,
        };
        let Some(codes) = groups.get(gi) else {
            here(ctx, issues, "webp.vp8l.decode_group", format!("meta group {gi} missing"));
            complete = false;
            break;
        };
        let Some(s) = codes[0].decode(&mut ctx.r) else {
            here(ctx, issues, "webp.vp8l.decode_truncated", "bitstream ended mid-green-symbol; remainder left transparent");
            complete = false;
            break;
        };
        let s = u64::from(s);
        if s < 256 {
            let (Some(r), Some(b), Some(a)) = (
                codes[1].decode(&mut ctx.r),
                codes[2].decode(&mut ctx.r),
                codes[3].decode(&mut ctx.r),
            ) else {
                here(ctx, issues, "webp.vp8l.decode_truncated", "bitstream ended mid-literal; remainder left transparent");
                complete = false;
                break;
            };
            let color = argb(u64::from(a) as u32, u64::from(r) as u32, s as u32, u64::from(b) as u32);
            pixels[pos] = color;
            pos += 1;
            ctx.pixel_budget -= 1;
            if let (Some(c), Some(bits)) = (&mut cache, cache_bits) {
                cache_insert(c, bits, color);
            }
        } else if s < 256 + 24 {
            let Ok(length) = ctx.prefix_value(s - 256) else {
                here(ctx, issues, "webp.vp8l.decode_truncated", "bitstream ended in length extra bits");
                complete = false;
                break;
            };
            let Some(dsym) = codes[4].decode(&mut ctx.r) else {
                here(ctx, issues, "webp.vp8l.decode_truncated", "bitstream ended mid-distance-symbol");
                complete = false;
                break;
            };
            let Ok(plane) = ctx.prefix_value(u64::from(dsym)) else {
                here(ctx, issues, "webp.vp8l.decode_truncated", "bitstream ended in distance extra bits");
                complete = false;
                break;
            };
            let dist = plane_code_to_distance(cur_w, plane);
            if dist > pos as u64 {
                here(ctx, issues, "webp.vp8l.decode_distance", format!("backward reference distance {dist} exceeds {pos} decoded pixel(s)"));
                complete = false;
                break;
            }
            let length = length as usize;
            if pos + length > total {
                here(ctx, issues, "webp.vp8l.decode_overshoot", "backward reference runs past the image's pixel count");
                complete = false;
                break;
            }
            if length as u64 > ctx.pixel_budget {
                here(ctx, issues, "webp.vp8l.decode_budget", "pixel work budget exhausted; remainder left transparent");
                complete = false;
                break;
            }
            let dist = dist as usize;
            for _ in 0..length {
                // Overlapping copy: dist >= 1 and pos grows, so pos - dist
                // always refers to an already-decoded pixel.
                let color = pixels[pos - dist];
                pixels[pos] = color;
                pos += 1;
                if let (Some(c), Some(bits)) = (&mut cache, cache_bits) {
                    cache_insert(c, bits, color);
                }
            }
            ctx.pixel_budget -= length as u64;
        } else {
            let Some(c) = &mut cache else {
                here(ctx, issues, "webp.vp8l.decode_cache", format!("color-cache symbol {s} but no color cache in this stream"));
                complete = false;
                break;
            };
            let idx = (s - 280) as usize;
            let Some(&color) = c.get(idx) else {
                here(ctx, issues, "webp.vp8l.decode_cache", format!("color-cache index {idx} outside cache size {}", c.len()));
                complete = false;
                break;
            };
            pixels[pos] = color;
            pos += 1;
            ctx.pixel_budget -= 1;
            cache_insert(c, cache_bits.unwrap_or(0), color);
        }
    }

    // Inverse transforms in reverse read order (§4).
    let mut width = cur_w;
    for tr in transforms.iter().rev() {
        match tr {
            Transform::Predictor { size_bits, modes } => {
                inverse_predictor(&mut pixels, width, ysize, *size_bits, modes, issues);
            }
            Transform::CrossColor { size_bits, elements } => {
                inverse_cross_color(&mut pixels, width, ysize, *size_bits, elements);
            }
            Transform::SubtractGreen => {
                for p in &mut pixels {
                    let g = chg(*p);
                    *p = argb(cha(*p), (chr(*p) + g) & 0xff, g, (chb(*p) + g) & 0xff);
                }
            }
            Transform::ColorIndex { palette, expanded_width } => {
                inverse_color_index(&mut pixels, &mut width, ysize, palette, *expanded_width);
            }
        }
    }
    Ok(ImageOut { pixels, width, complete })
}

/// Tolerant decode of a complete VP8L chunk payload (signature included).
/// `base` is the payload's file offset, used only to anchor issue spans.
pub fn decode_vp8l(payload: &[u8], base: u64, limits: &Limits) -> DecodedWebp {
    let mut issues: Vec<Issue> = Vec::new();
    let mut ctx = Ctx {
        r: LsbReader::new(payload),
        base,
        limits,
        pixel_budget: limits.max_inflate / 4,
        derived_alloc: 0,
    };
    let mut width = 0u32;
    let mut height = 0u32;
    let mut argb_pixels: Vec<u32> = Vec::new();
    let mut complete = false;
    let result: WRes<()> = (|| {
        let sig = ctx.bits(8)?;
        if sig != 0x2F {
            return Err(bad("signature", format!("VP8L signature {sig:#04x} != 0x2F; cannot decode")));
        }
        width = (ctx.bits(14)? + 1) as u32;
        height = (ctx.bits(14)? + 1) as u32;
        let _alpha_hint = ctx.bits(1)?;
        let version = ctx.bits(3)?;
        if version != 0 {
            issues.push(Issue::new(Severity::Error, "webp.vp8l.version", format!("VP8L version_number {version} != 0; decoding anyway")).at_span(bspan(base, 37, 40)));
        }
        let out = decode_image_stream(&mut ctx, width, height, true, &mut issues)?;
        complete = out.complete;
        if out.width != width || out.pixels.len() != (width as usize) * (height as usize) {
            issues.push(Issue::new(Severity::Error, "webp.vp8l.decode_size", format!("transform chain produced {} pixel(s) at width {}, expected {}x{width}", out.pixels.len(), out.width, height)));
            complete = false;
        }
        argb_pixels = out.pixels;
        Ok(())
    })();
    if let Err(stop) = result {
        let pos = ctx.r.pos.min(ctx.r.total_bits());
        let span = bspan(base, pos, (pos + 1).min(ctx.r.total_bits()));
        match stop {
            Stop::Trunc => issues.push(Issue::new(Severity::Error, "webp.vp8l.decode_truncated", "VP8L bitstream ends mid-structure").at_span(span)),
            Stop::Bad(code, msg) => issues.push(Issue::new(Severity::Error, format!("webp.vp8l.{code}"), msg).at_span(span)),
            Stop::Limit(e) => issues.push(e.into()),
        }
    }
    // RGBA8 output; undecoded pixels stay zero (transparent).
    let count = (width as usize).saturating_mul(height as usize);
    let mut rgba = vec![0u8; count.saturating_mul(4)];
    for (i, &p) in argb_pixels.iter().enumerate().take(count) {
        let o = i * 4;
        rgba[o] = chr(p) as u8;
        rgba[o + 1] = chg(p) as u8;
        rgba[o + 2] = chb(p) as u8;
        rgba[o + 3] = cha(p) as u8;
    }
    DecodedWebp { width, height, rgba, complete, issues }
}

// ---------------------------------------------------------------------------
// ALPH chunk (container spec S14 "Alpha"; libwebp alpha_dec.c S36)
// ---------------------------------------------------------------------------

/// A decoded alpha plane (row-major, one byte per pixel).
#[derive(Debug, Clone, Default)]
pub struct DecodedAlpha {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
    pub complete: bool,
    pub issues: Vec<Issue>,
}

/// Tolerant ALPH decode. `payload` includes the 1-byte ALPH header;
/// dimensions come from the container (VP8X canvas or the VP8 frame).
/// Compression 0 = raw bytes; 1 = a VP8L image stream WITHOUT the 5-byte
/// signature/dims header, alpha taken from the GREEN channel (libwebp
/// `VP8LDecodeAlphaHeader` uses is_level0=1: transforms/meta ARE allowed).
/// Filtering (none/horizontal/vertical/gradient) is undone per S14 with
/// the left-most/top-most border exceptions. Preprocessing bits are
/// informative only (S14) — recorded, never applied.
pub fn decode_alpha(payload: &[u8], width: u32, height: u32, base: u64, limits: &Limits) -> DecodedAlpha {
    let mut issues: Vec<Issue> = Vec::new();
    let count = u64::from(width).saturating_mul(u64::from(height));
    let mut out = DecodedAlpha { width, height, alpha: vec![0u8; count as usize], complete: false, issues: Vec::new() };
    if count > limits.max_inflate / 4 || count.saturating_mul(4) > limits.max_alloc {
        out.issues.push(Issue::new(Severity::Error, "webp.alph.size", format!("alpha plane {width}x{height} exceeds decode limits")));
        return out;
    }
    let Some(&hdr) = payload.first() else {
        out.issues.push(Issue::new(Severity::Error, "webp.alph.truncated", "ALPH chunk empty (no header byte)").at_span(rasterweave_core::tree::Span::new(base, 0)));
        return out;
    };
    let method = hdr & 0x03;
    let filter = (hdr >> 2) & 0x03;
    let preproc = (hdr >> 4) & 0x03;
    let rsrv = hdr >> 6;
    if rsrv != 0 {
        out.issues.push(Issue::new(Severity::Info, "webp.alph.reserved", format!("ALPH reserved bits {rsrv} != 0; ignored")));
    }
    if preproc > 1 {
        out.issues.push(Issue::new(Severity::Info, "webp.alph.preprocessing", format!("ALPH preprocessing {preproc} undefined; informative only")));
    } else if preproc == 1 {
        out.issues.push(Issue::new(Severity::Info, "webp.alph.preprocessing", "ALPH level-reduction preprocessing is informative; values shown as stored"));
    }
    let data = payload.get(1..).unwrap_or(&[]);
    let count = count as usize;
    match method {
        0 => {
            let n = data.len().min(count);
            out.alpha[..n].copy_from_slice(&data[..n]);
            out.complete = data.len() >= count;
            if !out.complete {
                out.issues.push(Issue::new(Severity::Error, "webp.alph.truncated", format!("raw alpha has {} byte(s), expected {count}; missing pixels stay 0", data.len())));
            }
        }
        1 => {
            let mut ctx = Ctx {
                r: LsbReader::new(data),
                base: base + 1,
                limits,
                pixel_budget: limits.max_inflate / 4,
                derived_alloc: 0,
            };
            match decode_image_stream(&mut ctx, width, height, true, &mut issues) {
                Ok(img) => {
                    for (i, &p) in img.pixels.iter().enumerate().take(count) {
                        out.alpha[i] = chg(p) as u8;
                    }
                    out.complete = img.complete && img.width == width && img.pixels.len() == count;
                    if img.width != width || img.pixels.len() != count {
                        issues.push(Issue::new(Severity::Error, "webp.alph.size", "alpha image stream dimensions disagree with the container"));
                    }
                }
                Err(stop) => {
                    let pos = ctx.r.pos.min(ctx.r.total_bits());
                    let span = bspan(ctx.base, pos, (pos + 1).min(ctx.r.total_bits()));
                    match stop {
                        Stop::Trunc => issues.push(Issue::new(Severity::Error, "webp.alph.truncated", "alpha bitstream ends mid-structure").at_span(span)),
                        Stop::Bad(code, msg) => issues.push(Issue::new(Severity::Error, format!("webp.alph.{code}"), msg).at_span(span)),
                        Stop::Limit(e) => issues.push(e.into()),
                    }
                }
            }
        }
        _ => {
            issues.push(Issue::new(Severity::Error, "webp.alph.method", format!("ALPH compression method {method} undefined (0 raw / 1 lossless)")));
        }
    }
    unfilter_alpha(&mut out.alpha, width, height, filter);
    out.issues = issues;
    out
}

/// Undo ALPH spatial filtering (S14): predictor from left (A), above (B),
/// top-left (C); left-most pixels use above for horizontal/gradient,
/// top-most pixels use left for vertical/gradient, (0,0) uses 0.
fn unfilter_alpha(alpha: &mut [u8], width: u32, height: u32, filter: u32) {
    if filter == 0 {
        return;
    }
    let w = width as usize;
    for y in 0..height as usize {
        for x in 0..w {
            let i = y * w + x;
            let a = if x > 0 { i32::from(alpha[i - 1]) } else { 0 };
            let b = if y > 0 { i32::from(alpha[i - w]) } else { 0 };
            let c = if x > 0 && y > 0 { i32::from(alpha[i - w - 1]) } else { 0 };
            let pred = match filter {
                1 => if x == 0 { b } else { a },
                2 => if y == 0 { a } else { b },
                3 => {
                    if x == 0 {
                        b
                    } else if y == 0 {
                        a
                    } else {
                        (a + b - c).clamp(0, 255)
                    }
                }
                _ => 0,
            };
            alpha[i] = ((pred + i32::from(alpha[i])) & 0xff) as u8;
        }
    }
}

// ---------------------------------------------------------------------------
// Container-level still-image decode + preview
// ---------------------------------------------------------------------------

struct ChunkLoc {
    fourcc: [u8; 4],
    /// Payload start (file offset) and clipped length.
    start: u64,
    len: u64,
}

/// Minimal total RIFF chunk walk for decoding (independent of the tree).
/// The declared RIFF size bounds the walk (D046); truncation is an issue.
fn walk_chunks(bytes: &[u8], issues: &mut Vec<Issue>) -> Option<Vec<ChunkLoc>> {
    if bytes.len() < 12 || bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        issues.push(Issue::new(Severity::Error, "webp.decode.container", "not a RIFF/WEBP file"));
        return None;
    }
    let declared = u64::from(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]));
    if declared < 4 {
        issues.push(Issue::new(Severity::Error, "webp.decode.riff_size", format!("declared RIFF size {declared} < 4")));
    }
    let body_end = (8 + declared).min(bytes.len() as u64);
    if 8 + declared > bytes.len() as u64 {
        issues.push(Issue::new(Severity::Error, "webp.decode.truncated", "file shorter than the declared RIFF size"));
    }
    let mut out = Vec::new();
    let mut at = 12u64;
    while at + 8 <= body_end {
        let i = at as usize;
        let fourcc = [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]];
        let size = u64::from(u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]));
        let pstart = at + 8;
        let Some(pend) = pstart.checked_add(size) else { break };
        let clipped = pend.min(body_end);
        if pend > body_end {
            issues.push(Issue::new(Severity::Error, "webp.decode.chunk_truncated", format!("chunk {:?} payload runs past the declared body", String::from_utf8_lossy(&fourcc))));
        }
        out.push(ChunkLoc { fourcc, start: pstart, len: clipped - pstart });
        if pend > body_end {
            break;
        }
        at = pend + (size & 1); // parity pad
    }
    Some(out)
}

fn empty_decoded(issues: Vec<Issue>) -> DecodedWebp {
    DecodedWebp { width: 0, height: 0, rgba: Vec::new(), complete: false, issues }
}

/// Tolerant still-image WebP decode (F046). Lossless VP8L uses our own
/// decoder; lossy VP8 uses the `oracle-webp` bridge (image-webp) when the
/// feature is enabled, otherwise a named-unavailable issue. Animation is
/// named-unavailable until F047. ALPH alongside VP8L (spec: SHOULD NOT)
/// is combined leniently when the VP8L alpha is fully opaque.
pub fn decode_webp(bytes: &[u8], limits: &Limits) -> DecodedWebp {
    let mut issues: Vec<Issue> = Vec::new();
    let Some(chunks) = walk_chunks(bytes, &mut issues) else {
        return empty_decoded(issues);
    };
    let find = |cc: &[u8; 4]| chunks.iter().find(|c| &c.fourcc == cc);
    let vp8x_anim = find(b"VP8X").is_some_and(|c| {
        let i = c.start as usize;
        c.len >= 1 && bytes.get(i).is_some_and(|f| f & 0x02 != 0)
    });
    if vp8x_anim || find(b"ANMF").is_some() || find(b"ANIM").is_some() {
        issues.push(Issue::new(Severity::Info, "webp.decode.animation", "animated WebP preview lands with F047 (frame compositing); structural editing unaffected"));
        return empty_decoded(issues);
    }
    if let Some(l) = find(b"VP8L") {
        let i = l.start as usize;
        let payload = bytes.get(i..i + l.len as usize).unwrap_or(&[]);
        let mut img = decode_vp8l(payload, l.start, limits);
        if let Some(a) = find(b"ALPH") {
            let ai = a.start as usize;
            let apayload = bytes.get(ai..ai + a.len as usize).unwrap_or(&[]);
            if img.width > 0 && img.height > 0 {
                let alpha = decode_alpha(apayload, img.width, img.height, a.start, limits);
                let opaque = img.rgba.chunks_exact(4).all(|p| p[3] == 255);
                if alpha.complete && opaque {
                    for (p, &a) in img.rgba.chunks_exact_mut(4).zip(&alpha.alpha) {
                        p[3] = a;
                    }
                    issues.push(Issue::new(Severity::Info, "webp.decode.alph_vp8l", "ALPH chunk alongside VP8L (spec: SHOULD NOT); VP8L alpha opaque, so alpha taken from ALPH"));
                } else {
                    issues.push(Issue::new(Severity::Info, "webp.decode.alph_vp8l", "ALPH chunk alongside VP8L ignored; VP8L carries its own alpha"));
                    issues.extend(alpha.issues);
                }
            }
        }
        issues.extend(img.issues);
        img.issues = issues;
        return img;
    }
    if find(b"VP8 ").is_some() {
        #[cfg(feature = "oracle-webp")]
        return decode_lossy_oracle(bytes, limits, issues);
        #[cfg(not(feature = "oracle-webp"))]
        {
            issues.push(Issue::new(Severity::Info, "webp.decode.vp8_unavailable", "lossy VP8 decode requires the non-default oracle-webp feature (image-webp 0.2.5); an own tolerant VP8 decoder is future work — inspection/structural/raw editing unaffected"));
            return empty_decoded(issues);
        }
    }
    issues.push(Issue::new(Severity::Error, "webp.decode.no_image", "no VP8/VP8L image chunk found"));
    empty_decoded(issues)
}

/// Lossy bridge (F046 limitation, recorded in FORMAT_MATRIX): image-webp
/// is a strict oracle — valid files decode, malformed files fail with an
/// issue. It also handles ALPH+VP8 combining and extended stills.
#[cfg(feature = "oracle-webp")]
fn decode_lossy_oracle(bytes: &[u8], limits: &Limits, mut issues: Vec<Issue>) -> DecodedWebp {
    let mut dec = match image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)) {
        Ok(d) => d,
        Err(e) => {
            issues.push(Issue::new(Severity::Error, "webp.decode.vp8", format!("image-webp oracle rejected the file: {e}")));
            return empty_decoded(issues);
        }
    };
    dec.set_memory_limit(limits.max_alloc as usize);
    let (w, h) = dec.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    if pixels > limits.max_inflate / 4 || pixels.saturating_mul(4) > limits.max_alloc {
        issues.push(Issue::new(Severity::Error, "webp.decode.vp8", format!("lossy image {w}x{h} exceeds decode limits")));
        return empty_decoded(issues);
    }
    let bpp = if dec.has_alpha() { 4 } else { 3 };
    let mut buf = vec![0u8; (pixels as usize) * bpp];
    if let Err(e) = dec.read_image(&mut buf) {
        issues.push(Issue::new(Severity::Error, "webp.decode.vp8", format!("image-webp oracle decode failed: {e}")));
        return DecodedWebp { width: w, height: h, rgba: Vec::new(), complete: false, issues };
    }
    let rgba = if bpp == 4 {
        buf
    } else {
        let mut out = Vec::with_capacity((pixels as usize) * 4);
        for p in buf.chunks_exact(3) {
            out.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        out
    };
    DecodedWebp { width: w, height: h, rgba, complete: true, issues }
}

/// Best-effort preview (F013 contract): full-resolution tolerant decode,
/// then deterministic preview-only downscale to `lim`.
pub fn preview_webp(bytes: &[u8], lim: &PreviewLimits) -> PreviewOutcome {
    let img = decode_webp(bytes, &Limits::default());
    let mut issues = img.issues;
    if img.width == 0 || img.height == 0 || img.rgba.len() != (img.width as usize) * (img.height as usize) * 4 {
        return PreviewOutcome::failed(issues);
    }
    let full = PreviewImage { width: img.width, height: img.height, rgba: img.rgba };
    match full.downscaled(lim) {
        Ok(image) => {
            if img.complete {
                PreviewOutcome { image: Some(image), partial: false, issues }
            } else {
                PreviewOutcome::partial(image, issues)
            }
        }
        Err(e) => {
            issues.push(Issue::new(Severity::Error, "webp.preview", e.to_string()));
            PreviewOutcome::failed(issues)
        }
    }
}

// ---------------------------------------------------------------------------
// Tests — hand-built streams with known pixel content (fixture BitWriter)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webp::fixture::{chunk, riff, vp8l_cache, vp8l_data, vp8l_transforms, write_header, BitWriter};

    /// Simple code, one symbol, 8-bit form (zero bits per decoded symbol).
    fn single8(bw: &mut BitWriter, sym: u64) {
        bw.push(1, 1);
        bw.push(0, 1);
        bw.push(1, 1);
        bw.push(sym, 8);
    }

    const CL_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

    /// Normal code-length tree with a FIXED code-length code: CL symbols
    /// 0..12 get 4-bit codes, 13..18 get 5-bit codes (13/16 + 6/32 = 1).
    /// Lengths are emitted literally (no repeat codes) — test-only.
    fn normal_code(bw: &mut BitWriter, lengths: &[u8]) {
        bw.push(0, 1); // normal
        bw.push(15, 4); // num_code_lengths = 19
        for &slot in &CL_ORDER {
            bw.push(if slot <= 12 { 4 } else { 5 }, 3);
        }
        bw.push(0, 1); // max_symbol = alphabet
        for &l in lengths {
            let (len, code) = if l <= 12 { (4u32, u32::from(l)) } else { (5u32, 26 + u32::from(l) - 13) };
            push_code(bw, len, code);
        }
    }

    /// Canonical (len, code) per symbol from code lengths (spec §6.2.1).
    fn canonical(lengths: &[u8]) -> Vec<(u32, u32)> {
        let mut counts = [0u32; 16];
        for &l in lengths {
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for l in 1..=15 {
            next[l] = code;
            code = (code + counts[l]) << 1;
        }
        lengths
            .iter()
            .map(|&l| {
                if l == 0 {
                    (0, 0)
                } else {
                    let c = next[l as usize];
                    next[l as usize] += 1;
                    (u32::from(l), c)
                }
            })
            .collect()
    }

    /// Canonical codes go on the wire MSB-first (the LSB-first reader
    /// accumulates the first bit read as the code's high bit).
    fn push_code(bw: &mut BitWriter, len: u32, code: u32) {
        for i in (0..len).rev() {
            bw.push(u64::from((code >> i) & 1), 1);
        }
    }

    fn rgba(img: &DecodedWebp, x: u32, y: u32) -> [u8; 4] {
        let o = ((y * img.width + x) * 4) as usize;
        [img.rgba[o], img.rgba[o + 1], img.rgba[o + 2], img.rgba[o + 3]]
    }

    fn decode(payload: &[u8]) -> DecodedWebp {
        decode_vp8l(payload, 0, &Limits::default())
    }

    #[test]
    fn literals_two_pixels() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 1, 0, 0, 0);
        bw.push(0, 1); // no transforms
        bw.push(0, 1); // no cache
        bw.push(0, 1); // no meta
        let mut gl = vec![0u8; 280];
        gl[0] = 1;
        gl[1] = 1;
        normal_code(&mut bw, &gl);
        single8(&mut bw, 10); // red
        single8(&mut bw, 20); // blue
        single8(&mut bw, 255); // alpha
        single8(&mut bw, 0); // distance (unused)
        bw.push(0, 1); // green 0
        bw.push(1, 1); // green 1
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert!(img.issues.is_empty(), "{:?}", img.issues);
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(rgba(&img, 0, 0), [10, 0, 20, 255]);
        assert_eq!(rgba(&img, 1, 0), [10, 1, 20, 255]);
    }

    #[test]
    fn lz77_copy_same_row() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 3, 0, 0, 0); // 4x1
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(0, 1);
        let mut gl = vec![0u8; 280];
        gl[7] = 1; // literal green 7
        gl[258] = 1; // length prefix 2 -> value 3
        normal_code(&mut bw, &gl);
        single8(&mut bw, 1);
        single8(&mut bw, 2);
        single8(&mut bw, 255);
        single8(&mut bw, 1); // distance prefix 1 -> plane 2 -> dist 1 (left)
        let codes = canonical(&gl);
        push_code(&mut bw, codes[7].0, codes[7].1); // literal
        push_code(&mut bw, codes[258].0, codes[258].1); // copy 3 @ dist 1
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        for x in 0..4 {
            assert_eq!(rgba(&img, x, 0), [1, 7, 2, 255]);
        }
    }

    #[test]
    fn lz77_copy_row_above() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 1, 1, 0, 0); // 2x2
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(0, 1);
        let mut gl = vec![0u8; 280];
        gl[5] = 1;
        gl[257] = 1; // length prefix 1 -> value 2
        normal_code(&mut bw, &gl);
        single8(&mut bw, 9);
        single8(&mut bw, 8);
        single8(&mut bw, 255);
        single8(&mut bw, 0); // plane 1 -> dist = width = 2
        let codes = canonical(&gl);
        push_code(&mut bw, codes[5].0, codes[5].1);
        push_code(&mut bw, codes[5].0, codes[5].1);
        push_code(&mut bw, codes[257].0, codes[257].1);
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!((img.width, img.height), (2, 2));
        for y in 0..2 {
            for x in 0..2 {
                assert_eq!(rgba(&img, x, y), [9, 5, 8, 255]);
            }
        }
    }

    #[test]
    fn color_cache_hit() {
        let p0 = argb(255, 3, 9, 4);
        let idx = ((0x1e35a7bd_u32.wrapping_mul(p0)) >> 31) as usize;
        let mut bw = BitWriter::new();
        write_header(&mut bw, 1, 0, 0, 0); // 2x1
        bw.push(0, 1);
        bw.push(1, 1);
        bw.push(1, 4); // cache bits 1 -> size 2
        bw.push(0, 1);
        let mut gl = vec![0u8; 282];
        gl[9] = 1;
        gl[280 + idx] = 1;
        normal_code(&mut bw, &gl);
        single8(&mut bw, 3);
        single8(&mut bw, 4);
        single8(&mut bw, 255);
        single8(&mut bw, 0);
        let codes = canonical(&gl);
        push_code(&mut bw, codes[9].0, codes[9].1); // literal P0
        push_code(&mut bw, codes[280 + idx].0, codes[280 + idx].1); // cache hit
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!(rgba(&img, 0, 0), [3, 9, 4, 255]);
        assert_eq!(rgba(&img, 1, 0), [3, 9, 4, 255]);
    }

    #[test]
    fn cache_updated_by_backward_reference() {
        // literal P0, literal P1, copy 1 @ dist 2 (re-emits P0), cache hit P0.
        let p0 = argb(255, 1, 3, 5);
        let p1 = argb(255, 200, 100, 2); // hashes to the OTHER 2-entry cache slot
        let h0 = ((0x1e35a7bd_u32.wrapping_mul(p0)) >> 31) as usize;
        let h1 = ((0x1e35a7bd_u32.wrapping_mul(p1)) >> 31) as usize;
        assert_ne!(h0, h1, "test colors must not collide in a 2-entry cache");
        let mut bw = BitWriter::new();
        write_header(&mut bw, 3, 0, 0, 0); // 4x1
        bw.push(0, 1);
        bw.push(1, 1);
        bw.push(1, 4); // cache bits 1
        bw.push(0, 1);
        let mut gl = vec![0u8; 282];
        gl[3] = 2;
        gl[100] = 2;
        gl[256] = 2; // length prefix 0 -> 1
        gl[280 + h0] = 2;
        normal_code(&mut bw, &gl);
        // red: {1, 200}, blue: {5, 50}, alpha: 255
        let mut rl = vec![0u8; 256];
        rl[1] = 1;
        rl[200] = 1;
        normal_code(&mut bw, &rl);
        let mut bl = vec![0u8; 256];
        bl[2] = 1;
        bl[5] = 1;
        normal_code(&mut bw, &bl);
        single8(&mut bw, 255);
        single8(&mut bw, 4); // distance prefix 4 + extra 1 -> plane 6 -> dist 2
        let gc = canonical(&gl);
        let rc = canonical(&rl);
        let bc = canonical(&bl);
        push_code(&mut bw, gc[3].0, gc[3].1);
        push_code(&mut bw, rc[1].0, rc[1].1);
        push_code(&mut bw, bc[5].0, bc[5].1);
        push_code(&mut bw, gc[100].0, gc[100].1);
        push_code(&mut bw, rc[200].0, rc[200].1);
        push_code(&mut bw, bc[2].0, bc[2].1);
        push_code(&mut bw, gc[256].0, gc[256].1); // copy 1 @ dist 2 -> P0
        bw.push(1, 1); // distance extra bit
        push_code(&mut bw, gc[280 + h0].0, gc[280 + h0].1); // cache hit P0
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!(rgba(&img, 0, 0), [1, 3, 5, 255]);
        assert_eq!(rgba(&img, 1, 0), [200, 100, 2, 255]);
        assert_eq!(rgba(&img, 2, 0), [1, 3, 5, 255]);
        assert_eq!(rgba(&img, 3, 0), [1, 3, 5, 255]);
    }

    #[test]
    fn meta_prefix_selects_group() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 1, 0, 0, 0); // 2x1
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(1, 1); // meta present
        bw.push(0, 3); // prefix bits 2
        // entropy image 1x1: green = 1 -> meta value 1 -> two groups
        bw.push(0, 1); // no cache
        bw.push(1, 1); // simple two symbols
        bw.push(1, 1);
        bw.push(1, 1);
        bw.push(0, 8);
        bw.push(1, 8);
        single8(&mut bw, 0);
        single8(&mut bw, 0);
        single8(&mut bw, 0);
        single8(&mut bw, 0);
        bw.push(1, 1); // the entropy pixel: green 1
        // group 0 (unused): green 11
        single8(&mut bw, 11);
        for _ in 0..4 {
            single8(&mut bw, 0);
        }
        // group 1: green 22, alpha 255
        single8(&mut bw, 22);
        single8(&mut bw, 0);
        single8(&mut bw, 0);
        single8(&mut bw, 255);
        single8(&mut bw, 0);
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!(rgba(&img, 0, 0), [0, 22, 0, 255]);
        assert_eq!(rgba(&img, 1, 0), [0, 22, 0, 255]);
    }

    #[test]
    fn predictor_mode1_residuals() {
        // 2x2, predictor size_bits 2 (one block), mode 1 = L.
        let targets = [
            argb(255, 10, 20, 30),
            argb(255, 40, 50, 60),
            argb(255, 70, 80, 90),
            argb(255, 100, 110, 120),
        ];
        // residuals: (0,0) vs 0xff000000; top row vs L; left col vs T; (1,1) vs L
        let residuals = [
            argb(0, 10, 20, 30),
            argb(0, 30, 30, 30),
            argb(0, 60, 60, 60),
            argb(0, 30, 30, 30),
        ];
        let mut bw = BitWriter::new();
        write_header(&mut bw, 1, 1, 0, 0);
        bw.push(1, 1);
        bw.push(0, 2); // predictor
        bw.push(0, 3); // size_bits 2
        bw.push(0, 1); // predictor image: no cache
        single8(&mut bw, 1); // green = mode 1
        for _ in 0..4 {
            single8(&mut bw, 0);
        }
        bw.push(0, 1); // end transforms
        bw.push(0, 1); // no cache
        bw.push(0, 1); // no meta
        let mut gl = vec![0u8; 280];
        gl[20] = 1;
        gl[30] = 2;
        gl[60] = 2;
        normal_code(&mut bw, &gl);
        let mut rl = vec![0u8; 256];
        for (i, &v) in [10u8, 30, 60, 100].iter().enumerate() {
            rl[v as usize] = 2;
            let _ = i;
        }
        normal_code(&mut bw, &rl);
        normal_code(&mut bw, &rl); // blue residuals equal red here
        single8(&mut bw, 0); // alpha residual 0
        single8(&mut bw, 0); // distance unused
        let gc = canonical(&gl);
        let rc = canonical(&rl);
        for p in residuals {
            push_code(&mut bw, gc[chg(p) as usize].0, gc[chg(p) as usize].1);
            push_code(&mut bw, rc[chr(p) as usize].0, rc[chr(p) as usize].1);
            push_code(&mut bw, rc[chb(p) as usize].0, rc[chb(p) as usize].1);
        }
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert!(img.issues.is_empty(), "{:?}", img.issues);
        for (i, t) in targets.iter().enumerate() {
            let (x, y) = ((i % 2) as u32, (i / 2) as u32);
            assert_eq!(rgba(&img, x, y), [chr(*t) as u8, chg(*t) as u8, chb(*t) as u8, cha(*t) as u8], "pixel {i}");
        }
    }

    #[test]
    fn subtract_green_inverse() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 0, 0, 0, 0); // 1x1
        bw.push(1, 1);
        bw.push(2, 2); // subtract-green
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(0, 1);
        single8(&mut bw, 20); // green
        single8(&mut bw, 10); // red residual
        single8(&mut bw, 30); // blue residual
        single8(&mut bw, 255);
        single8(&mut bw, 0);
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!(rgba(&img, 0, 0), [30, 20, 50, 255]);
    }

    #[test]
    fn cross_color_inverse() {
        // element: g2r = 32 (blue channel), g2b = -16 (green), r2b = 8 (red)
        let mut bw = BitWriter::new();
        write_header(&mut bw, 0, 0, 0, 0); // 1x1
        bw.push(1, 1);
        bw.push(1, 2); // cross-color
        bw.push(0, 3); // size_bits 2
        bw.push(0, 1); // element image: no cache
        single8(&mut bw, 240); // green = g2b = -16
        single8(&mut bw, 8); // red = r2b
        single8(&mut bw, 32); // blue = g2r
        single8(&mut bw, 255); // alpha
        single8(&mut bw, 0);
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(0, 1);
        single8(&mut bw, 20); // green
        single8(&mut bw, 5); // red residual
        single8(&mut bw, 7); // blue residual
        single8(&mut bw, 255);
        single8(&mut bw, 0);
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        // new_red = 5 + (32*20>>5) = 25; new_blue = 7 + (-16*20>>5) + (8*25>>5) = 3
        assert_eq!(rgba(&img, 0, 0), [25, 20, 3, 255]);
    }

    #[test]
    fn color_indexing_bundled_palette() {
        // 4x1 image, 4-color palette -> width_bits 2, bundled width 1.
        let palette = [
            argb(255, 1, 2, 3),
            argb(255, 4, 5, 6),
            argb(255, 7, 8, 9),
            argb(255, 10, 11, 12),
        ];
        let mut bw = BitWriter::new();
        write_header(&mut bw, 3, 0, 0, 0);
        bw.push(1, 1);
        bw.push(3, 2); // color indexing
        bw.push(3, 8); // table size 4
        bw.push(0, 1); // palette image: no cache
        // subtraction-coded palette: P0 = C0, P1..3 = (0,3,3,3)
        let mut gl = vec![0u8; 280];
        gl[2] = 1;
        gl[3] = 1;
        normal_code(&mut bw, &gl);
        let mut rl = vec![0u8; 256];
        rl[1] = 1; // red deltas: 1, 3, 3, 3
        rl[3] = 1;
        normal_code(&mut bw, &rl);
        single8(&mut bw, 3); // blue deltas all 3
        // alpha deltas: 255, 0, 0, 0 -> simple two-symbol code {0, 255}
        bw.push(1, 1); bw.push(1, 1); bw.push(1, 1);
        bw.push(0, 8); bw.push(255, 8);
        single8(&mut bw, 0);
        let gc = canonical(&gl);
        let rc = canonical(&rl);
        let raw = [palette[0], argb(0, 3, 3, 3), argb(0, 3, 3, 3), argb(0, 3, 3, 3)];
        for (i, p) in raw.iter().enumerate() {
            push_code(&mut bw, gc[chg(*p) as usize].0, gc[chg(*p) as usize].1);
            push_code(&mut bw, rc[chr(*p) as usize].0, rc[chr(*p) as usize].1);
            bw.push(u64::from(i == 0), 1); // alpha: 255 first, then 0
        }
        bw.push(0, 1); // end transforms
        bw.push(0, 1); // no cache
        bw.push(0, 1); // no meta
        // bundled pixel: indices [0,1,2,3] packed into green = 0xE4
        single8(&mut bw, 0xE4);
        single8(&mut bw, 0);
        single8(&mut bw, 0);
        single8(&mut bw, 255);
        single8(&mut bw, 0);
        let img = decode(&bw.finish());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!((img.width, img.height), (4, 1));
        for (x, c) in palette.iter().enumerate() {
            assert_eq!(rgba(&img, x as u32, 0), [chr(*c) as u8, chg(*c) as u8, chb(*c) as u8, cha(*c) as u8]);
        }
    }

    #[test]
    fn invalid_distance_is_partial_with_issue() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 1, 0, 0, 0); // 2x1
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(0, 1);
        let mut gl = vec![0u8; 280];
        gl[5] = 1;
        gl[257] = 1; // length 2
        normal_code(&mut bw, &gl);
        single8(&mut bw, 9);
        single8(&mut bw, 8);
        single8(&mut bw, 255);
        // distance prefix 12 + extra 57 -> plane 122 -> dist 2 > pos 1
        single8(&mut bw, 12);
        let codes = canonical(&gl);
        push_code(&mut bw, codes[5].0, codes[5].1);
        push_code(&mut bw, codes[257].0, codes[257].1);
        bw.push(57, 5);
        let img = decode(&bw.finish());
        assert!(!img.complete);
        assert!(img.issues.iter().any(|i| i.code == "webp.vp8l.decode_distance"));
        assert_eq!(rgba(&img, 0, 0), [9, 5, 8, 255]);
        assert_eq!(rgba(&img, 1, 0), [0, 0, 0, 0]); // undecoded stays transparent
    }

    #[test]
    fn truncation_is_partial_never_panics() {
        let mut bw = BitWriter::new();
        write_header(&mut bw, 3, 0, 0, 0);
        bw.push(0, 1);
        bw.push(0, 1);
        bw.push(0, 1);
        let mut gl = vec![0u8; 280];
        gl[7] = 1;
        gl[258] = 1;
        normal_code(&mut bw, &gl);
        single8(&mut bw, 1);
        single8(&mut bw, 2);
        single8(&mut bw, 255);
        single8(&mut bw, 1); // plane 2 -> dist 1
        let codes = canonical(&gl);
        push_code(&mut bw, codes[7].0, codes[7].1);
        push_code(&mut bw, codes[258].0, codes[258].1);
        let full = bw.finish();
        // every cut: total, no panic; complete only for the full stream
        for cut in 0..full.len() {
            let img = decode(&full[..cut]);
            assert!(!img.complete, "cut {cut}");
        }
        let img = decode(&full);
        assert!(img.complete);
        // cutting the last byte loses the copy: first pixel survives
        let img = decode(&full[..full.len() - 1]);
        assert!(!img.complete);
        assert!(img.issues.iter().any(|i| i.code.starts_with("webp.vp8l.decode_")));
    }

    #[test]
    fn bad_signature_fails_with_issue() {
        let mut p = vp8l_data();
        p[0] = 0x2E;
        let img = decode(&p);
        assert!(!img.complete);
        assert!(img.issues.iter().any(|i| i.code == "webp.vp8l.signature"));
        assert!(img.rgba.iter().all(|&b| b == 0));
    }

    #[test]
    fn structural_fixtures_decode() {
        // 2x1 all-zero pixels (single-symbol codes).
        let img = decode(&vp8l_data());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!((img.width, img.height), (2, 1));
        assert!(img.rgba.iter().all(|&b| b == 0));
        let img = decode(&vp8l_cache());
        assert!(img.complete, "{:?}", img.issues);
        // transforms fixture: 4x4, palette[0] = 0 -> all transparent black
        let img = decode(&vp8l_transforms());
        assert!(img.complete, "{:?}", img.issues);
        assert_eq!((img.width, img.height), (4, 4));
        assert!(img.rgba.iter().all(|&b| b == 0));
    }

    #[test]
    fn container_payload_round_trip_via_parse() {
        // decode the payload the structural parser exposes (file-offset base)
        let bytes = riff(&chunk(b"VP8L", &vp8l_data()));
        let out = crate::webp::parse::parse_webp(&bytes, &Limits::default());
        let Some(rasterweave_core::tree::PathTarget::Node(n)) = out.tree.resolve_path("webp/VP8L[0]/data") else {
            panic!("data node");
        };
        let span = out.tree.node(n).unwrap().span;
        let payload = &bytes[span.start as usize..(span.start + span.len) as usize];
        let img = decode_vp8l(payload, span.start, &Limits::default());
        assert!(img.complete);
        assert_eq!((img.width, img.height), (2, 1));
    }
}
