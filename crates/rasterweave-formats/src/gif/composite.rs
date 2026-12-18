//! GIF frame compositing (F030; inventory G26/G27; GIF89a spec S10 §23).
//!
//! [`composite_gif`] renders a decoded document to one RGBA8 canvas by
//! drawing every frame in order with disposal/blending semantics:
//!
//! - **Blending**: a frame pixel equal to the GCE transparent index (or
//!   outside the effective palette) leaves the underlying canvas pixel
//!   untouched; every other decoded pixel overwrites its canvas position
//!   opaquely. Undecoded positions of partial frames also leave the canvas
//!   untouched (partial-render contract; the preview is flagged partial).
//! - **Disposal 0/1** (unspecified / do-not-dispose): leave the canvas in
//!   place for the next frame.
//! - **Disposal 2** (restore-to-background): the frame's clipped rectangle
//!   is restored to the canvas background. RasterWeave treats the background
//!   as *transparent*, matching browsers and the `image` crate's documented
//!   web-compatibility choice, not the LSD `background_color_index` (D028).
//! - **Disposal 3** (restore-to-previous): the rectangle is restored to the
//!   canvas state from before this frame was drawn.
//! - **Disposal 4–7** (undefined): treated as leave-in-place with a warning.
//!
//! The returned canvas is the last frame *as displayed* — its own disposal
//! is not applied (there is no next frame to prepare for). This matches the
//! per-frame buffers of the `image` crate's `GifDecoder` iterator, which is
//! the differential oracle (feature `oracle-gif-composite`, D003).
//!
//! Compositing never gates editing; it is a pure function of a
//! [`DecodedGif`]. Allocations are capped by `Limits`; per-pixel work is
//! deliberately simple (no SIMD/parallelism until measurement justifies it).

use rasterweave_core::limits::Limits;
use rasterweave_core::validation::{Issue, Severity};

use crate::gif::decode::DecodedGif;

fn err(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Error, code, msg)
}
fn warn(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Warning, code, msg)
}

/// Result of compositing every frame of a decoded GIF. On a fatal problem
/// (no frames, zero canvas, allocation cap) `rgba` is empty and `issues`
/// carries an `Error`; otherwise `rgba` holds `width * height * 4` bytes.
#[derive(Debug, Clone)]
pub struct CompositeOutcome {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Frames drawn onto the canvas (all of them on success).
    pub frames_rendered: usize,
    /// Compositing-level issues only; merge with the decode issues.
    pub issues: Vec<Issue>,
}

impl CompositeOutcome {
    /// True when a canvas was produced.
    pub fn succeeded(&self) -> bool {
        !self.rgba.is_empty()
    }

    fn failed(width: u32, height: u32, issues: Vec<Issue>) -> Self {
        Self { width, height, rgba: Vec::new(), frames_rendered: 0, issues }
    }
}

/// Composite all frames of `img` onto one transparent RGBA8 canvas.
pub fn composite_gif(img: &DecodedGif, limits: &Limits) -> CompositeOutcome {
    let (cw, ch) = (img.canvas_width, img.canvas_height);
    let mut issues = Vec::new();
    if img.frames.is_empty() {
        issues.push(err("gif.decode", "no decodable image block"));
        return CompositeOutcome::failed(cw, ch, issues);
    }
    if cw == 0 || ch == 0 {
        issues.push(err("gif.geometry", "zero canvas dimensions; nothing to render"));
        return CompositeOutcome::failed(cw, ch, issues);
    }
    let out_bytes = u64::from(cw)
        .checked_mul(u64::from(ch))
        .and_then(|v| v.checked_mul(4))
        .unwrap_or(u64::MAX);
    if let Err(e) = limits.check_alloc(out_bytes) {
        issues.push(e.into());
        return CompositeOutcome::failed(cw, ch, issues);
    }
    let n = usize::try_from(out_bytes).unwrap_or(usize::MAX);
    let mut canvas = Vec::new();
    if canvas.try_reserve_exact(n).is_err() {
        issues.push(err("gif.preview", format!("RGBA8 allocation of {n} bytes failed")));
        return CompositeOutcome::failed(cw, ch, issues);
    }
    canvas.resize(n, 0);

    // Restore-to-previous snapshot (allocated lazily, reused across frames).
    let mut snapshot: Vec<u8> = Vec::new();
    let mut clipped = false;
    let mut oob_palette = 0u64;
    let mut missing = 0u64;
    let mut undefined_disposal = 0u64;
    let mut rendered = 0usize;

    for (i, f) in img.frames.iter().enumerate() {
        let last = i + 1 == img.frames.len();
        // Clipped frame rectangle in canvas coordinates.
        let rx0 = f.left.min(cw);
        let ry0 = f.top.min(ch);
        let rx1 = f.left.saturating_add(f.width).min(cw);
        let ry1 = f.top.saturating_add(f.height).min(ch);

        if f.disposal == 3 && !last {
            if snapshot.is_empty() {
                if snapshot.try_reserve_exact(n).is_err() {
                    issues.push(err("gif.preview", format!("disposal snapshot allocation of {n} bytes failed")));
                    break;
                }
                snapshot.resize(n, 0);
            }
            snapshot.copy_from_slice(&canvas);
        }

        // Draw with transparency blending.
        for y in 0..f.height {
            for x in 0..f.width {
                let (Some(dx), Some(dy)) = (f.left.checked_add(x), f.top.checked_add(y)) else {
                    clipped = true;
                    continue;
                };
                if dx >= cw || dy >= ch {
                    clipped = true;
                    continue;
                }
                let src_at = (y as usize)
                    .checked_mul(f.width as usize)
                    .and_then(|v| v.checked_add(x as usize));
                let Some(idx) = src_at.and_then(|at| f.indices.get(at)).copied() else {
                    missing += 1; // partial decode: leave the underlying pixel
                    continue;
                };
                if f.transparent == Some(idx) {
                    continue;
                }
                let Some(color) = f.palette.get(usize::from(idx)) else {
                    oob_palette += 1;
                    continue;
                };
                let at = (dy as usize * cw as usize + dx as usize) * 4;
                if let Some(d) = canvas.get_mut(at..at + 4) {
                    d.copy_from_slice(&[color[0], color[1], color[2], 255]);
                }
            }
        }
        rendered += 1;

        // Prepare the canvas for the next frame (the last frame is shown
        // as displayed, so its disposal is not applied).
        if !last {
            match f.disposal {
                0 | 1 => {} // leave in place
                2 => {
                    for dy in ry0..ry1 {
                        let row = (dy as usize * cw as usize + rx0 as usize) * 4;
                        let len = (rx1 - rx0) as usize * 4;
                        if let Some(d) = canvas.get_mut(row..row + len) {
                            d.fill(0);
                        }
                    }
                }
                3 => {
                    for dy in ry0..ry1 {
                        let row = (dy as usize * cw as usize + rx0 as usize) * 4;
                        let len = (rx1 - rx0) as usize * 4;
                        if let (Some(d), Some(s)) = (canvas.get_mut(row..row + len), snapshot.get(row..row + len)) {
                            d.copy_from_slice(s);
                        }
                    }
                }
                _ => undefined_disposal += 1, // 4–7 undefined: leave in place
            }
        }
    }

    if clipped {
        issues.push(warn("gif.geometry", "frame extends beyond the canvas; out-of-canvas pixels clipped in preview"));
    }
    if oob_palette > 0 {
        issues.push(warn("gif.palette", format!("{oob_palette} pixel index/indices outside the palette; rendered transparent")));
    }
    if missing > 0 {
        issues.push(warn("gif.preview", format!("{missing} undecoded pixel position(s) left as the underlying canvas (partial decode)")));
    }
    if undefined_disposal > 0 {
        issues.push(warn("gif.gce", format!("{undefined_disposal} frame(s) use undefined disposal values 4–7; treated as leave-in-place")));
    }
    CompositeOutcome { width: cw, height: ch, rgba: canvas, frames_rendered: rendered, issues }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::decode::decode_gif;
    use crate::gif::fixture::*;
    use crate::gif::pixels::encode_lzw;

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0, 0, 0];

    fn rgba(c: [u8; 3]) -> [u8; 4] {
        [c[0], c[1], c[2], 255]
    }
    const CLEAR: [u8; 4] = [0, 0, 0, 0];

    /// One frame: solid or patterned indices, GCT of 4 colors, optional GCE.
    fn frame_bytes(left: u16, top: u16, w: u16, h: u16, indices: &[u8], control: Option<(u8, bool, u8, u16)>) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some((disposal, transparency, tidx, delay)) = control {
            out.extend_from_slice(&gce(disposal, false, transparency, delay, tidx));
        }
        out.extend_from_slice(&image_descriptor(left, top, w, h, 0x00));
        let stream = encode_lzw(2, indices, &Limits::default()).unwrap();
        out.extend_from_slice(&image_data(2, &stream));
        out
    }

    /// Assemble a 2x2 GIF89a with a 4-entry GCT from frame units.
    fn doc(frames: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        out.extend_from_slice(&lsd(2, 2, 0x81, 0, 0));
        out.extend_from_slice(&color_table(&[BLACK, RED, GREEN, BLUE]));
        for f in frames {
            out.extend_from_slice(f);
        }
        out.push(0x3B);
        out
    }

    fn composite(bytes: &[u8]) -> CompositeOutcome {
        let img = decode_gif(bytes, &Limits::default());
        assert!(img.frames.iter().all(|f| f.complete), "fixture frames must decode fully: {:?}", img.issues);
        composite_gif(&img, &Limits::default())
    }

    #[test]
    fn single_opaque_frame_fills_canvas() {
        let out = composite(&doc(&[frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], None)]));
        assert!(out.succeeded());
        assert_eq!(out.frames_rendered, 1);
        assert_eq!(out.rgba, vec![rgba(RED); 4].concat());
        assert!(out.issues.is_empty(), "{:?}", out.issues);
    }

    #[test]
    fn transparent_pixels_blend_over_previous() {
        // Frame 0 solid red (keep); frame 1 checkerboard with index 0 transparent.
        let out = composite(&doc(&[
            frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((1, false, 0, 10))),
            frame_bytes(0, 0, 2, 2, &[0, 2, 0, 2], Some((1, true, 0, 10))),
        ]));
        assert_eq!(out.rgba, [rgba(RED), rgba(GREEN), rgba(RED), rgba(GREEN)].concat());
    }

    #[test]
    fn disposal_keep_and_unspecified_leave_previous() {
        for disposal in [0u8, 1] {
            // Frame 0 red; frame 1 draws only (1,1) green, rest transparent.
            let out = composite(&doc(&[
                frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((disposal, false, 0, 10))),
                frame_bytes(1, 1, 1, 1, &[2], Some((1, true, 0, 10))),
            ]));
            assert_eq!(out.rgba, [rgba(RED), rgba(RED), rgba(RED), rgba(GREEN)].concat(), "disposal {disposal}");
        }
    }

    #[test]
    fn disposal_background_clears_frame_rect() {
        // Frame 0 red full canvas, disposal 2; frame 1 one green pixel at (0,0).
        let out = composite(&doc(&[
            frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((2, false, 0, 10))),
            frame_bytes(0, 0, 1, 1, &[2], Some((1, true, 0, 10))),
        ]));
        assert_eq!(out.rgba, [rgba(GREEN), CLEAR, CLEAR, CLEAR].concat());
    }

    #[test]
    fn disposal_background_clears_only_the_rect() {
        // Frame 0 red full; frame 1 green at (1,1) with disposal 2; frame 2
        // transparent pixel at (0,0) -> only (1,1) was cleared.
        let out = composite(&doc(&[
            frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((1, false, 0, 10))),
            frame_bytes(1, 1, 1, 1, &[2], Some((2, false, 0, 10))),
            frame_bytes(0, 0, 1, 1, &[0], Some((1, true, 0, 10))),
        ]));
        assert_eq!(out.rgba, [rgba(RED), rgba(RED), rgba(RED), CLEAR].concat());
    }

    #[test]
    fn disposal_previous_restores_pre_draw_canvas() {
        // Frame 0 red full (keep); frame 1 green full with disposal 3;
        // frame 2 one blue pixel at (1,0), rest transparent.
        let out = composite(&doc(&[
            frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((1, false, 0, 10))),
            frame_bytes(0, 0, 2, 2, &[2, 2, 2, 2], Some((3, false, 0, 10))),
            frame_bytes(1, 0, 1, 1, &[3], Some((1, true, 0, 10))),
        ]));
        assert_eq!(out.rgba, [rgba(RED), rgba(BLUE), rgba(RED), rgba(RED)].concat());
    }

    #[test]
    fn last_frame_disposal_not_applied() {
        // The final canvas shows the last frame as displayed: a sole frame
        // with disposal 2 still renders its pixels.
        let out = composite(&doc(&[frame_bytes(0, 0, 2, 2, &[3; 4], Some((2, false, 0, 10)))]));
        assert_eq!(out.rgba, vec![rgba(BLUE); 4].concat());
    }

    #[test]
    fn undefined_disposal_warns_and_leaves() {
        let out = composite(&doc(&[
            frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((5, false, 0, 10))),
            frame_bytes(1, 1, 1, 1, &[2], Some((1, true, 0, 10))),
        ]));
        assert_eq!(out.rgba, [rgba(RED), rgba(RED), rgba(RED), rgba(GREEN)].concat());
        assert!(out.issues.iter().any(|i| i.code == "gif.gce" && i.severity == Severity::Warning));
    }

    #[test]
    fn clipping_and_out_of_palette_are_reported() {
        // Frame at (1,1) size 2x2 on a 2x2 canvas: 3 of 4 pixels clipped.
        let out = composite(&doc(&[frame_bytes(1, 1, 2, 2, &[2, 2, 2, 2], None)]));
        assert_eq!(out.rgba, [CLEAR, CLEAR, CLEAR, rgba(GREEN)].concat());
        assert!(out.issues.iter().any(|i| i.code == "gif.geometry"));
    }

    #[test]
    fn out_of_palette_index_renders_transparent() {
        // mcs 8 stream with index 200 against the 4-entry GCT.
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&lsd(1, 1, 0x81, 0, 0));
        bytes.extend_from_slice(&color_table(&[BLACK, RED, GREEN, BLUE]));
        bytes.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
        let stream = encode_lzw(8, &[200], &Limits::default()).unwrap();
        bytes.extend_from_slice(&image_data(8, &stream));
        bytes.push(0x3B);
        let out = composite(&bytes);
        assert_eq!(out.rgba, CLEAR.to_vec());
        assert!(out.issues.iter().any(|i| i.code == "gif.palette"));
    }

    #[test]
    fn partial_frame_leaves_underlying_canvas() {
        // Frame 0 red full; frame 1's stream is cut after two literals.
        let mut bytes = doc(&[frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((1, false, 0, 10)))]);
        bytes.pop(); // trailer
        bytes.extend_from_slice(&gce(1, false, false, 10, 0));
        bytes.extend_from_slice(&image_descriptor(0, 0, 2, 2, 0x00));
        let stream = encode_lzw(2, &[2, 2, 2, 2], &Limits::default()).unwrap();
        let mut data = image_data(2, &stream);
        data.truncate(data.len() - 3); // cut the chain: partial decode
        bytes.extend_from_slice(&data);
        bytes.push(0x3B);
        let img = decode_gif(&bytes, &Limits::default());
        assert_eq!(img.frames.len(), 2);
        assert!(!img.frames[1].complete);
        let out = composite_gif(&img, &Limits::default());
        assert!(out.succeeded());
        assert_eq!(out.frames_rendered, 2);
        // Decoded prefix is green; undecoded positions stay red.
        let decoded = img.frames[1].indices.len();
        for (i, px) in out.rgba.chunks_exact(4).enumerate() {
            let want = if i < decoded { rgba(GREEN) } else { rgba(RED) };
            assert_eq!(px, want, "pixel {i}");
        }
        assert!(out.issues.iter().any(|i| i.code == "gif.preview" && i.message.contains("undecoded")));
    }

    #[test]
    fn no_frames_and_zero_canvas_fail() {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&lsd(2, 2, 0x80, 0, 0));
        bytes.extend_from_slice(&color_table(&[BLACK, RED]));
        bytes.push(0x3B);
        let img = decode_gif(&bytes, &Limits::default());
        let out = composite_gif(&img, &Limits::default());
        assert!(!out.succeeded());
        assert!(out.issues.iter().any(|i| i.severity == Severity::Error));

        let mut zero = b"GIF89a".to_vec();
        zero.extend_from_slice(&lsd(0, 0, 0x80, 0, 0));
        zero.extend_from_slice(&color_table(&[BLACK, RED]));
        zero.extend_from_slice(&frame_bytes(0, 0, 1, 1, &[1], None));
        zero.push(0x3B);
        let img = decode_gif(&zero, &Limits::default());
        let out = composite_gif(&img, &Limits::default());
        assert!(!out.succeeded());
    }

    #[test]
    fn allocation_cap_is_an_error_not_a_panic() {
        let bytes = doc(&[frame_bytes(0, 0, 2, 2, &[1; 4], None)]);
        let img = decode_gif(&bytes, &Limits::default());
        let limits = Limits { max_alloc: 8, ..Limits::default() };
        let out = composite_gif(&img, &limits);
        assert!(!out.succeeded());
        assert!(out.issues.iter().any(|i| i.severity == Severity::Error));
    }

    // --- Differential oracle (feature oracle-gif-composite) -----------------

    #[cfg(feature = "oracle-gif-composite")]
    #[test]
    fn oracle_image_crate_compositing_agreement() {
        use image::AnimationDecoder;
        use std::io::Cursor;

        // Each scenario exercises a different disposal/blending path. For
        // every prefix length k we compare our final canvas against the
        // image crate's k-th frame buffer (per-frame agreement).
        let scenarios: Vec<Vec<Vec<u8>>> = vec![
            // keep + transparent blending, sub-rect frames
            vec![
                frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((1, false, 0, 10))),
                frame_bytes(1, 0, 1, 2, &[0, 2], Some((1, true, 0, 10))),
                frame_bytes(0, 1, 2, 1, &[2, 0], Some((0, true, 0, 10))),
            ],
            // background disposal with a following partial-cover frame
            vec![
                frame_bytes(0, 0, 2, 2, &[3, 3, 3, 3], Some((2, false, 0, 10))),
                frame_bytes(0, 0, 1, 1, &[2], Some((1, true, 0, 10))),
                frame_bytes(1, 1, 1, 1, &[1], Some((2, true, 0, 10))),
            ],
            // previous disposal chains
            vec![
                frame_bytes(0, 0, 2, 2, &[1, 2, 3, 1], Some((1, false, 0, 10))),
                frame_bytes(0, 0, 2, 2, &[2, 2, 2, 2], Some((3, false, 0, 10))),
                frame_bytes(1, 1, 1, 1, &[3], Some((3, true, 0, 10))),
                frame_bytes(0, 0, 1, 1, &[0], Some((1, true, 0, 10))),
            ],
            // interlaced frame over a kept base
            vec![
                frame_bytes(0, 0, 2, 2, &[1, 1, 1, 1], Some((1, false, 0, 10))),
                {
                    let mut f = Vec::new();
                    f.extend_from_slice(&gce(1, false, true, 10, 0));
                    f.extend_from_slice(&image_descriptor(0, 0, 2, 2, 0x40)); // interlace
                    // pass order for 2x2 == rows [0,1]; checkerboard w/ transparent 0
                    let stream = encode_lzw(2, &[0, 2, 3, 0], &Limits::default()).unwrap();
                    f.extend_from_slice(&image_data(2, &stream));
                    f
                },
            ],
        ];
        for (s, frames) in scenarios.iter().enumerate() {
            for k in 1..=frames.len() {
                let bytes = doc(&frames[..k]);
                let ours = composite(&bytes);
                let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes.clone()))
                    .expect("image crate accepts the fixture");
                let theirs: Vec<_> = decoder
                    .into_frames()
                    .collect::<Result<Vec<_>, _>>()
                    .expect("image crate frames");
                assert_eq!(theirs.len(), k, "scenario {s} prefix {k}");
                let last = theirs.last().unwrap();
                assert_eq!(ours.rgba, *last.buffer().as_raw(), "scenario {s} prefix {k}");
            }
        }
    }
}
