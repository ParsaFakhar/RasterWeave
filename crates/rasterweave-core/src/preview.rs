//! Best-effort preview pipeline contract (F013; TASK 3.12; ARCHITECTURE §7;
//! inventory C24/C33/C49).
//!
//! # Dispatch contract (C24)
//! - `FormatAdapter::preview` is the single entry point. The engine wraps it
//!   in [`guarded_preview`] so an escaped decoder panic becomes a failed
//!   preview with issues, never a crash.
//! - Decoder selection per adapter (D003/D010): own tolerant decoders handle
//!   mutated/malformed files; strict oracle crates (`png`, `zune-jpeg`,
//!   `gif`, `tiff`, `image-webp`, `jxl-oxide`) are comparison/valid-file
//!   paths only and are optional cargo features. Oracle strictness never
//!   gates inspection, editing or export.
//! - Where no viable tolerant decoder exists yet, the adapter returns
//!   `PreviewOutcome::failed` with an explicit limitation issue; the
//!   limitation is recorded in FORMAT_MATRIX.md (D010).
//!
//! # Partial-render semantics
//! `partial == true` means the image is incomplete: rows beyond the decoded
//! point are zero-filled (transparent black), and issues anchor where
//! decoding stopped. A partial preview is still a successful *inspection*
//! aid; it never implies the file is valid, and editing/export are
//! unaffected either way.
//!
//! # Clamping (allowed ONLY here)
//! Preview output may be downscaled to fit [`PreviewLimits`] — never the
//! inspected bytes, fields, or exported file. [`clamp_dimensions`] and
//! [`PreviewImage::downscaled`] are deterministic integer/nearest-neighbor
//! operations (no platform-dependent floats).
//!
//! # SIMD / hardware acceleration notes (C33, category V)
//! Oracle crates may use SIMD internally (e.g. zune-jpeg/png feature flags);
//! that is their business and stays behind optional features. RasterWeave's
//! own decode paths are scalar-first for portability (native + WASM) and
//! determinism; no GPU/hardware decode is used. WASM previews run the same
//! scalar code; threads/SIMD intrinsics are not required by the contract.

use serde::{Deserialize, Serialize};

use crate::adapter::FormatAdapter;
use crate::document::Document;
use crate::limits::catch_engine_panic;
use crate::validation::Issue;

/// Preview-specific caps. Clamping/downscaling to fit these is permitted
/// *only* for previews — never for inspection, editing or export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewLimits {
    /// Maximum side length in pixels (default 8192).
    pub max_side: u32,
    /// Maximum total pixels (default 16_777_216 = 4096×4096).
    pub max_pixels: u64,
    /// Maximum RGBA8 output allocation (default 64 MiB).
    pub max_output_bytes: u64,
}

impl Default for PreviewLimits {
    fn default() -> Self {
        Self { max_side: 8192, max_pixels: 16_777_216, max_output_bytes: 64 << 20 }
    }
}

/// Preview contract violations (explicit, never silent).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PreviewError {
    #[error("side {side} exceeds preview cap {max}")]
    SideTooLarge { side: u32, max: u32 },
    #[error("pixel count {pixels} exceeds preview cap {max}")]
    TooManyPixels { pixels: u64, max: u64 },
    #[error("RGBA8 output {bytes} bytes exceeds preview cap {max}")]
    OutputTooLarge { bytes: u64, max: u64 },
    #[error("RGBA8 buffer size {got} does not match {expected} for the dimensions")]
    BufferSize { expected: u64, got: u64 },
    #[error("preview allocation of {requested} bytes failed")]
    AllocationFailed { requested: u64 },
}

impl PreviewLimits {
    /// Validate a prospective RGBA8 output against all three caps.
    pub fn check_output(&self, width: u32, height: u32) -> Result<(), PreviewError> {
        let side = width.max(height);
        if side > self.max_side {
            return Err(PreviewError::SideTooLarge { side, max: self.max_side });
        }
        let pixels = u64::from(width) * u64::from(height);
        if pixels > self.max_pixels {
            return Err(PreviewError::TooManyPixels { pixels, max: self.max_pixels });
        }
        let bytes = pixels.saturating_mul(4);
        if bytes > self.max_output_bytes {
            return Err(PreviewError::OutputTooLarge { bytes, max: self.max_output_bytes });
        }
        Ok(())
    }
}

/// Integer square root (Newton's method; deterministic, no floats).
fn isqrt(n: u128) -> u128 {
    if n == 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// Proportionally downscale dimensions to fit the caps. Never upscales;
/// zero dimensions pass through; degenerate caps yield zero. Approximate
/// aspect preservation with integer math only.
pub fn clamp_dimensions(width: u32, height: u32, lim: &PreviewLimits) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (width, height);
    }
    if lim.max_side == 0 || lim.max_pixels == 0 {
        return (0, 0);
    }
    let (mut w, mut h) = (width, height);
    let side = w.max(h);
    if side > lim.max_side {
        let f = u64::from(lim.max_side);
        let s = u64::from(side);
        w = ((u64::from(w) * f) / s).max(1) as u32;
        h = ((u64::from(h) * f) / s).max(1) as u32;
    }
    let pixels = u64::from(w) * u64::from(h);
    if pixels > lim.max_pixels {
        // new_w ≈ sqrt(max_pixels * w / h), then derive h from the aspect.
        let val = (u128::from(lim.max_pixels) * u128::from(w)) / u128::from(h);
        let mut nw = isqrt(val).max(1) as u32;
        let mut nh = ((u128::from(nw) * u128::from(h)) / u128::from(w)).max(1) as u32;
        // Rounding may overshoot the pixel cap; shrink the longer side.
        while u64::from(nw) * u64::from(nh) > lim.max_pixels {
            if nw >= nh && nw > 1 {
                nw -= 1;
            } else if nh > 1 {
                nh -= 1;
            } else {
                break;
            }
        }
        w = nw;
        h = nh;
    }
    (w, h)
}

/// A decoded RGBA8 image (row-major, 4 bytes per pixel).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl PreviewImage {
    /// Construct with contract checks: buffer size must match dimensions and
    /// the output must fit the preview caps.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>, lim: &PreviewLimits) -> Result<Self, PreviewError> {
        lim.check_output(width, height)?;
        let expected = u64::from(width) * u64::from(height) * 4;
        if rgba.len() as u64 != expected {
            return Err(PreviewError::BufferSize { expected, got: rgba.len() as u64 });
        }
        Ok(Self { width, height, rgba })
    }

    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Nearest-neighbor downscale to fit the caps (preview-only clamping).
    /// Returns a clone when already within caps. Deterministic integer math.
    pub fn downscaled(&self, lim: &PreviewLimits) -> Result<Self, PreviewError> {
        let (w, h) = clamp_dimensions(self.width, self.height, lim);
        if w == self.width && h == self.height {
            return Ok(self.clone());
        }
        if w == 0 || h == 0 {
            return Ok(Self { width: 0, height: 0, rgba: Vec::new() });
        }
        let bytes = u64::from(w) * u64::from(h) * 4;
        if bytes > lim.max_output_bytes {
            return Err(PreviewError::OutputTooLarge { bytes, max: lim.max_output_bytes });
        }
        let n = usize::try_from(bytes).map_err(|_| PreviewError::AllocationFailed { requested: bytes })?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(n).map_err(|_| PreviewError::AllocationFailed { requested: bytes })?;
        rgba.resize(n, 0);
        for y in 0..h {
            let sy = (u64::from(y) * u64::from(self.height) / u64::from(h)) as usize;
            for x in 0..w {
                let sx = (u64::from(x) * u64::from(self.width) / u64::from(w)) as usize;
                let src = (sy * self.width as usize + sx) * 4;
                let dst = (y as usize * w as usize + x as usize) * 4;
                if let (Some(s), Some(d)) = (self.rgba.get(src..src + 4), rgba.get_mut(dst..dst + 4)) {
                    d.copy_from_slice(s);
                }
            }
        }
        Ok(Self { width: w, height: h, rgba })
    }
}

/// Total preview result: an image (possibly partial) or failure, always with
/// issues explaining what happened. Decoding success is never required for
/// inspection or editing (TASK 3.12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewOutcome {
    /// `None` = decode failed; issues explain why.
    pub image: Option<PreviewImage>,
    /// True when the image is incomplete (rows beyond the decoded point are
    /// zero-filled; issues anchor where decoding stopped).
    pub partial: bool,
    pub issues: Vec<Issue>,
}

impl PreviewOutcome {
    pub fn success(image: PreviewImage) -> Self {
        Self { image: Some(image), partial: false, issues: Vec::new() }
    }

    pub fn partial(image: PreviewImage, issues: Vec<Issue>) -> Self {
        Self { image: Some(image), partial: true, issues }
    }

    pub fn failed(issues: Vec<Issue>) -> Self {
        Self { image: None, partial: false, issues }
    }

    pub fn succeeded(&self) -> bool {
        self.image.is_some()
    }
}

/// Engine boundary for previews: wraps `adapter.preview` so a decoder panic
/// becomes a failed outcome with an `engine.panic` issue (secondary backstop;
/// decoders should still be total).
pub fn guarded_preview(adapter: &dyn FormatAdapter, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
    match catch_engine_panic(&format!("adapter {} preview", adapter.id()), || adapter.preview(doc, lim)) {
        Ok(outcome) => outcome,
        Err(issue) => PreviewOutcome::failed(vec![issue]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{AdapterId, Confidence, ParseOutcome, Sniff};
    use crate::validation::Severity;
    use crate::limits::Limits;
    use crate::tree::{Span, TreeBuilder};
    use std::sync::Arc;

    #[test]
    fn defaults_match_spec() {
        let l = PreviewLimits::default();
        assert_eq!(l.max_side, 8192);
        assert_eq!(l.max_pixels, 16_777_216);
        assert_eq!(l.max_output_bytes, 67_108_864);
    }

    #[test]
    fn outcome_constructors() {
        let img = PreviewImage { width: 2, height: 3, rgba: vec![0; 24] };
        assert_eq!(img.pixels(), 6);
        assert!(PreviewOutcome::success(img.clone()).succeeded());
        let p = PreviewOutcome::partial(img, vec![Issue::new(Severity::Warning, "preview.truncated", "short")]);
        assert!(p.succeeded() && p.partial);
        let f = PreviewOutcome::failed(vec![Issue::new(Severity::Error, "preview.decode", "no")]);
        assert!(!f.succeeded() && !f.issues.is_empty());
    }

    #[test]
    fn check_output_caps() {
        let l = PreviewLimits { max_side: 4, max_pixels: 16, max_output_bytes: 64 };
        assert!(l.check_output(4, 4).is_ok());
        assert!(matches!(l.check_output(5, 1), Err(PreviewError::SideTooLarge { .. })));
        assert!(matches!(l.check_output(4, 5), Err(PreviewError::SideTooLarge { .. })));
        let l2 = PreviewLimits { max_side: 100, max_pixels: 16, max_output_bytes: 1000 };
        assert!(matches!(l2.check_output(5, 4), Err(PreviewError::TooManyPixels { .. })));
        let l3 = PreviewLimits { max_side: 100, max_pixels: 100, max_output_bytes: 16 };
        assert!(matches!(l3.check_output(3, 2), Err(PreviewError::OutputTooLarge { .. })));
    }

    #[test]
    fn clamp_never_upscales_and_fits_caps() {
        let l = PreviewLimits::default();
        assert_eq!(clamp_dimensions(100, 50, &l), (100, 50));
        assert_eq!(clamp_dimensions(0, 10, &l), (0, 10));
        // Side cap alone (pixel cap lifted): 16384x8192 -> 8192x4096.
        let side_only = PreviewLimits { max_side: 8192, max_pixels: u64::MAX / 4, max_output_bytes: u64::MAX };
        assert_eq!(clamp_dimensions(16384, 8192, &side_only), (8192, 4096));
        // Both caps together: 8192x4096 would be 33.5M px > 16.7M, so the
        // pixel cap shrinks further (~5792x2896), preserving aspect.
        let (ws, hs) = clamp_dimensions(16384, 8192, &l);
        assert!(u64::from(ws) * u64::from(hs) <= l.max_pixels);
        assert!(ws <= l.max_side && hs <= l.max_side);
        assert!((ws as i64 - 2 * hs as i64).abs() <= 2, "2:1 aspect kept: {ws}x{hs}");
        // Pixel cap with generous side: 20000x20000 (4e8 px) -> ~4096x4096.
        let (w, h) = clamp_dimensions(20000, 20000, &l);
        assert!(u64::from(w) * u64::from(h) <= l.max_pixels);
        assert!(w <= l.max_side && h <= l.max_side);
        assert!((w as i64 - h as i64).abs() <= 1, "square stays square: {w}x{h}");
        // Extreme aspect under pixel cap stays within caps and non-zero.
        let (w2, h2) = clamp_dimensions(1_000_000, 3, &PreviewLimits { max_side: 1000, max_pixels: 1000, max_output_bytes: 4000 });
        assert!(w2 <= 1000 && h2 >= 1);
        assert!(u64::from(w2) * u64::from(h2) <= 1000);
        // Degenerate caps.
        assert_eq!(clamp_dimensions(10, 10, &PreviewLimits { max_side: 0, max_pixels: 10, max_output_bytes: 40 }), (0, 0));
    }

    #[test]
    fn image_new_validates_buffer_and_caps() {
        let l = PreviewLimits::default();
        assert!(PreviewImage::new(2, 2, vec![0; 16], &l).is_ok());
        assert!(matches!(PreviewImage::new(2, 2, vec![0; 15], &l), Err(PreviewError::BufferSize { .. })));
        let small = PreviewLimits { max_side: 1, max_pixels: 1, max_output_bytes: 4 };
        assert!(matches!(PreviewImage::new(2, 2, vec![0; 16], &small), Err(PreviewError::SideTooLarge { .. })));
    }

    #[test]
    fn downscale_nearest_neighbor_correct() {
        // 4x4 with distinct pixel values; downscale to 2x2 picks (0,0),(2,0),(0,2),(2,2).
        let mut rgba = Vec::new();
        for i in 0..16u8 {
            rgba.extend_from_slice(&[i, i, i, 255]);
        }
        let img = PreviewImage { width: 4, height: 4, rgba };
        let l = PreviewLimits { max_side: 2, max_pixels: 4, max_output_bytes: 16 };
        let small = img.downscaled(&l).unwrap();
        assert_eq!((small.width, small.height), (2, 2));
        assert_eq!(small.rgba.len(), 16);
        assert_eq!(&small.rgba[0..4], &[0, 0, 0, 255]); // src (0,0)
        assert_eq!(&small.rgba[4..8], &[2, 2, 2, 255]); // src (2,0)
        assert_eq!(&small.rgba[8..12], &[8, 8, 8, 255]); // src (0,2)
        assert_eq!(&small.rgba[12..16], &[10, 10, 10, 255]); // src (2,2)
        // Within caps: identity clone.
        assert_eq!(img.downscaled(&PreviewLimits::default()).unwrap(), img);
    }

    struct PanicPreview;
    impl FormatAdapter for PanicPreview {
        fn id(&self) -> AdapterId { "panicpv@1".into() }
        fn sniff(&self, _: &[u8]) -> Sniff { Sniff::new(Confidence::Certain, "test") }
        fn parse(&self, bytes: &[u8], _: &Limits) -> ParseOutcome {
            let b = TreeBuilder::new("file", Span::new(0, bytes.len() as u64)).unwrap();
            ParseOutcome::new(b.build().unwrap(), Vec::new())
        }
        fn preview(&self, _: &Document, _: &PreviewLimits) -> PreviewOutcome {
            panic!("decoder panic simulation");
        }
    }

    #[test]
    fn guarded_preview_contains_decoder_panics() {
        let doc = Document::new(Arc::from(b"xyz".to_vec()));
        let out = guarded_preview(&PanicPreview, &doc, &PreviewLimits::default());
        assert!(!out.succeeded());
        assert!(out.issues.iter().any(|i| i.code == "engine.panic" && i.message.contains("decoder panic simulation")));
    }

    #[test]
    fn isqrt_basics() {
        assert_eq!(isqrt(0), 0);
        assert_eq!(isqrt(1), 1);
        assert_eq!(isqrt(15), 3);
        assert_eq!(isqrt(16), 4);
        assert_eq!(isqrt(16_777_216), 4096);
    }
}
