//! Concrete adapter registry (F011; ARCHITECTURE §2/§4).
//!
//! The sniffing/detection mechanism lives in `rasterweave-core::adapter`
//! (format-independent); this module instantiates it with the actual format
//! adapters. Adapters are registered here as their features land (PNG first:
//! F014). Registration order is the detection tie-break order.

use rasterweave_core::adapter::AdapterRegistry;

use crate::bmp::BmpAdapter;
use crate::gif::GifAdapter;
use crate::jpeg::JpegAdapter;
use crate::png::PngAdapter;
use crate::webp::WebpAdapter;

/// The default registry with all implemented adapters, in registration
/// (tie-break) order. More adapters register here as their features land.
pub fn default_registry() -> AdapterRegistry {
    let mut registry = AdapterRegistry::new();
    // F014: PNG. Registration is infallible for unique constant ids.
    registry.register(Box::new(PngAdapter)).expect("unique png@1 id");
    // F024: BMP/DIB.
    registry.register(Box::new(BmpAdapter)).expect("unique bmp@1 id");
    // F027: GIF87a/89a.
    registry.register(Box::new(GifAdapter)).expect("unique gif@1 id");
    // F031: JPEG/JFIF.
    registry.register(Box::new(JpegAdapter)).expect("unique jpeg@1 id");
    // F042: WebP RIFF container.
    registry.register(Box::new(WebpAdapter)).expect("unique webp@1 id");
    registry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_registry_detects_png() {
        let r = default_registry();
        assert_eq!(r.ids(), vec!["png@1".to_string(), "bmp@1".to_string(), "gif@1".to_string(), "jpeg@1".to_string(), "webp@1".to_string()]);
        let d = r.detect(b"\x89PNG\r\n\x1a\n");
        assert_eq!(d.chosen.as_deref(), Some("png@1"));
        // Unknown input: no match, raw editing unaffected.
        let d2 = r.detect(b"definitely not png");
        assert!(d2.chosen.is_none());
    }

    #[test]
    fn default_registry_detects_bmp() {
        let r = default_registry();
        // Minimal BM + INFO header head (size 40 at offset 14).
        let mut head = b"BM".to_vec();
        head.extend_from_slice(&[0; 12]);
        head.extend_from_slice(&40u32.to_le_bytes());
        let d = r.detect(&head);
        assert_eq!(d.chosen.as_deref(), Some("bmp@1"));
    }
}
