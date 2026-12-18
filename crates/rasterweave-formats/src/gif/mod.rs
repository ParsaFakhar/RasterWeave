//! GIF87a/89a adapter (F027–F030; inventory `INVENTORY/gif.md`, spec S10).
//!
//! - `parse` (F027): total lossless walk — header, logical screen descriptor
//!   (packed flags as bit fields), global/local color tables, image
//!   descriptors, LZW min-code-size + sub-block chains (payload opaque until
//!   F029), GCE/plain-text/comment/application extensions (NETSCAPE2.0 loop
//!   count), unknown extensions verbatim, trailer + trailing data, malformed
//!   regions as issues (never silent repair).
//! - `edit` (F028): typed field edits via generic `SetField` (LSD,
//!   descriptor, GCE, NETSCAPE loop count, entry RGB, sub-block data),
//!   quantized color-table insert/delete/resize with in-transaction size-bit
//!   updates, Preserve-mode block ordering (header/LSD/GCT first, trailer
//!   last, GCE immediately before its image/plain-text), and length-
//!   consistent sub-block data edits (split >255).
//! - `decode`/`pixels` (F029/F030): tolerant LZW decode, pixel-index editing
//!   with own LZW re-encode.
//! - `composite` (F030): disposal/blending frame compositing; `preview_gif`
//!   renders the full animation state.
//! - `frames` (F030): delete/insert/duplicate/move frame units (GCE + image
//!   with LCT + stream) as single undoable byte-range transactions.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod composite;
pub mod decode;
pub mod edit;
pub mod frames;
pub mod parse;
pub mod pixels;

#[cfg(test)]
mod fixture;

pub use decode::{
    decode_gif, decode_lzw, deinterlace, preview_gif, read_lzw_stream, replace_lzw_stream,
    DecodedGif, GifFrame, LzwOutcome,
};
pub use composite::{composite_gif, CompositeOutcome};
pub use edit::{check_order, delete_color_entry, insert_color_entry, resize_color_table, EditError};
pub use frames::{delete_frame, duplicate_frame, frame_count, insert_frame, move_frame, FrameError};
pub use pixels::{
    edit_pixels, encode_lzw, get_index, interlace, reencode_frame, rgba8, set_index, PixelEditOutcome,
    PixelError,
};
pub use parse::GifAdapter;
