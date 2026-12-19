//! JPEG/JFIF adapter (F031–F037; inventory `INVENTORY/jpeg.md`, specs S08/S09).
//!
//! - `parse` (F031): total lossless marker-segment walk — SOI..EOI, APPn
//!   (JFIF/JFXX/Exif/XMP/ICC/FPXR/Photoshop/Adobe identification), COM,
//!   DQT/DHT/DAC/DRI/DNL/SOF0–15/DHP/EXP/SOS, entropy-coded scan spans with
//!   FF00 byte-stuffing awareness and RSTn restart children, standalone
//!   markers, unknown markers verbatim, truncated/malformed segments as
//!   byte-preserving malformed nodes, EOI + trailing data preserved.
//! - `edit` (F032): typed field edits on every schema (big-endian, D026),
//!   length-consistent payload resizes in Preserve mode (D024/D026 analog),
//!   T.81 segment ordering, SOS+scan unit delete/duplicate/reorder.
//! - `policy` (F032): `jpeg.segment_length` export-time recalculation
//!   (Recalculate/Preserve/Explicit; fixups touch only the export copy, D021).
//! - `metadata` (F034): APPn/COM listing + payload/body read-replace,
//!   insert/delete, ICC chain reassembly + write-back, JFIF thumbnail and
//!   COM text helpers.
//! - `scans` (F033): span-only entropy-coded scan access — total
//!   stuffing-aware layout, raw/logical read/replace/truncate/extend, bit
//!   edits with in-transaction stuffing transitions, RSTn insert/delete/
//!   renumber, multi-scan mapping + DRI reporting.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12). `scans` (F033) adds
//! stuffing-aware scan inspection, raw/logical scan access, bit edits and
//! restart-marker manipulation; metadata features F034/F052–F054,
//! progressive structures F035, tolerant baseline decode + preview F036
//! (`decode`), coefficient editing F037 (`coefficients`), pixel-sample
//! editing + explicit re-encode F037 (`pixels`).

pub mod coefficients;
pub mod decode;
pub mod edit;
pub mod metadata;
pub mod parse;
pub mod pixels;
pub mod policy;
pub mod progressive;
pub mod scans;

#[cfg(test)]
mod fixture;

pub use edit::{check_order, validate_op};
pub use parse::{parse_jpeg, JpegAdapter};
pub use policy::{apply_policies, SEGMENT_LENGTH};
