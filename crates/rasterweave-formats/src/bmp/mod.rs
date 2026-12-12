//! BMP/DIB adapter (F024–F026; Microsoft wingdi BITMAPFILEHEADER /
//! BITMAPCOREHEADER / BITMAPINFOHEADER / V2–V5 / OS22X; inventory
//! `INVENTORY/bmp.md`, spec S22).
//!
//! - `parse` (F024): total lossless walk — file header, DIB variant
//!   dispatch by header size, BI_BITFIELDS masks, palette (RGBQUAD /
//!   RGBTRIPLE), gaps and trailing data verbatim, declared-vs-actual
//!   audits as issues (never silent repair).
//! - `fields` (F024): DIB field schemas for every variant + palette
//!   entries; `row_stride` helper. Field *editing* ops + dependent-value
//!   recalc policies (bfSize/bfOffBits/sizeimage) arrive with F025.
//! - `decode` (F026): own tolerant decoder incl. RLE4/RLE8 + pixel editing.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod fields;
pub mod parse;

#[cfg(test)]
mod fixture;

pub use parse::BmpAdapter;
