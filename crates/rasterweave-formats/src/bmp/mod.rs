//! BMP/DIB adapter (F024–F026; Microsoft wingdi BITMAPFILEHEADER /
//! BITMAPCOREHEADER / BITMAPINFOHEADER / V2–V5 / OS22X; inventory
//! `INVENTORY/bmp.md`, spec S22).
//!
//! - `parse` (F024): total lossless walk — file header, DIB variant
//!   dispatch by header size, BI_BITFIELDS masks, palette (RGBQUAD /
//!   RGBTRIPLE), gaps and trailing data verbatim, declared-vs-actual
//!   audits as issues (never silent repair).
//! - `fields` (F024): DIB field schemas for every variant + palette
//!   entries; `row_stride` helper. Field editing uses the generic
//!   `SetField` op against these schemas.
//! - `policy` (F025): dependent-value recalculation classes
//!   `bmp.bf_size` / `bmp.bf_off_bits` / `bmp.size_image`, applied at
//!   export time (Preserve recalculates, Structural/Raw preserve,
//!   Explicit writes a controlled inconsistency).
//! - `decode` (F026): own tolerant decoder (1/4/8-bit palette, 16/24/32-bit
//!   direct color incl. bitfields masks, top-down, row padding, RLE4/RLE8)
//!   producing an RGBA8 view for previews and pixel edits.
//! - `pixels` (F026): index/RGBA sample edits with fidelity control, packed
//!   and RLE4/RLE8 re-encoding, one-transaction payload replacement with
//!   explicit dependent-header updates (D024), palette entry insert/delete.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod decode;
pub mod fields;
pub mod parse;
pub mod pixels;
pub mod policy;

#[cfg(test)]
mod fixture;

pub use parse::BmpAdapter;
