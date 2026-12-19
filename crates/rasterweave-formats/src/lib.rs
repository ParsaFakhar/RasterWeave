//! RasterWeave format adapters: lossless structural parsers, field schemas,
//! tolerant decoders (HANDOFF/ARCHITECTURE.md §2, §4, §7).
//!
//! One module per format, each with parse/fields/decode:
//! Tier 1: `png` (F014–F023 done), `bmp` (F024–F026), `gif` (F027–F030),
//!         `jpeg` (F031–F037).
//! Tier 2: `webp` (F042–F047), `tiff` (F048–F051), `exif` (F052), `icc` (F053),
//!         `xmp`/`iptc` (F054), `ico` (F055–F056).
//! Tier 3: `isobmff` heif/avif (F063–F066), `jxl` (F067–F069), `jp2` (F070–F072),
//!         `jbig2` (F073–F074), `tga` (F075), `pnm` (F076), `qoi` (F077), `hdr` (F078),
//!         `psd` (F079), `dds` (F081), optional `exr` (F080).
//! Plus `registry`: sniffing + adapter dispatch (F011).
//!
//! Contract: parse is total (malformed regions become opaque nodes + issues);
//! `serialize(parse(bytes)) == bytes` for unmodified input; decoding never gates editing.

#![forbid(unsafe_code)]

pub mod bmp;
pub mod gif;
pub mod jpeg;
pub mod png;
pub mod registry;
pub mod webp;

pub use bmp::BmpAdapter;
pub use gif::GifAdapter;
pub use jpeg::JpegAdapter;
pub use png::PngAdapter;
pub use registry::default_registry;
pub use webp::WebpAdapter;
