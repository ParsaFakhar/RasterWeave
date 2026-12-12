# INVENTORY — GIF (87a/89a, animation)

Code: `crates/rasterweave-formats/src/gif/{parse,edit,fixture}.rs` (F027 parse,
F028 editing done; F029 LZW decode, F030 frame ops pending).
Spec: GIF89a (S10); NETSCAPE2.0 looping is a de-facto application extension.
Ops legend: see core.md. Status at Run 10 (2026-12-13): F028 landed — typed
SetField edit+re-parse proven for every F027 schema (LSD geometry/packed bits,
descriptor geometry/interlace/LCT bits, GCE disposal/user-input/transparency/
delay/index, NETSCAPE loop_count, entry RGB, sub-block data); quantized
color-table insert/delete/resize (2^(size+1), zero padding, gct_size/lct_size
bits updated in-transaction, D026); Preserve-mode block ordering enforced on
InsertNode/DeleteNode/DuplicateNode/ReorderNode (header/LSD/GCT first, trailer
last, GCE immediately before its image/plain-text; Structural/Raw allow
controlled inconsistencies); sub-block data edits rebuild the length prefix
and split >255 in Preserve (D026). 42 gif tests; LZW payload opaque until F029.
Index-reference consequence (controlled, documented): palette ops never remap
pixel indices, background_color_index, GCE transparent_index or plain-text
fg/bg indices; insert/delete shifts the meaning of later indices.

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| G01 | A | Header/version | GIF87a / GIF89a magic; version Text edit (F028) | I R S | IMPLEMENTED (F027) |
| G02 | F | LSD width/height | canvas u16; edit+re-parse verified (F028) | I R S V | IMPLEMENTED (F027) |
| G03 | P | LSD packed field | GCT flag, color resolution, sort flag, GCT size; bit edits preserve neighbors (F028) | I R S B | IMPLEMENTED (F027+F028) |
| G04 | K | LSD background color index | not remapped by palette ops (D026) | I R S | IMPLEMENTED (F027) |
| G05 | F | Pixel aspect ratio | | I R S | IMPLEMENTED (F027) |
| G06 | K | Global color table | entries, count from size bits; quantized insert/delete/resize with in-transaction gct_size update (F028, D026); 256-entry cap | I R S N D U O L | IMPLEMENTED (F027+F028) |
| G07 | B | Image descriptor | separator 0x2C, left/top/w/h; geometry edits + canvas-overflow warning (F028) | I R S N D U O | IMPLEMENTED (F027) |
| G08 | P | Descriptor packed | LCT flag, interlace, sort, LCT size; bit edits verified (F028) | I R S B | IMPLEMENTED (F027+F028) |
| G09 | K | Local color table | per-frame palette; quantized resize via descriptor/lct_size, LCT flag/interlace preserved (F028) | I R S N D U O L | IMPLEMENTED (F027+F028) |
| G10 | G | Interlace passes | interlace flag parsed + editable (F028); 4-pass decode order F029 | I R S | PARTIAL (F027 flag; F029 passes) |
| G11 | M | Graphic control extension | disposal, user-input, transparency flag; typed edits (F028); Preserve ordering: GCE immediately before image/plain-text (F028) | I R S N D U O | IMPLEMENTED (F027+F028) |
| G12 | M | GCE delay time | u16 hundredths; edit+re-parse verified (F028) | I R S V | IMPLEMENTED (F027+F028) |
| G13 | K/J | GCE transparent index | per-pixel transparency via index; editable (F028); not remapped by palette ops | I R S | IMPLEMENTED (F027+F028) |
| G14 | Q | Plain text extension | grid geometry, text bytes; grid field edits (F028); GCE-before-plain-text ordering legal (F028) | I R S N D | IMPLEMENTED (F027+F028) |
| G15 | Q | Comment extension | text sub-blocks; data edits rebuild length prefix + split >255 in Preserve, stale prefix allowed in Structural/Raw (F028, D026) | I R S N D U | IMPLEMENTED (F027+F028) |
| G16 | B | Application extension | app id/auth code + data; data edits as G15 (F028) | I R S N D U O | IMPLEMENTED (F027+F028) |
| G17 | M | NETSCAPE2.0 loop count | sub-block 3, u16 loops; edit+re-parse verified (F028) | I R S N D | IMPLEMENTED (F027+F028) |
| G18 | N | XMP application extension | via F054 | I R S N D | UNIMPLEMENTED |
| G19 | B | Sub-block chains | length-prefixed; terminator 0; length-consistent data edits, >255 split, sub_block delete keeps chain valid (F028) | I R S L T | IMPLEMENTED (F027+F028) |
| G20 | B | Trailer 0x3B + trailing data | verbatim trailing; Preserve ordering: trailer last, trailing may follow (F028) | I R S T | IMPLEMENTED (F027) |
| G21 | G | LZW minimum code size | editable U8 (F028 endian metadata fix); range warning 2..=8 | I R S V | IMPLEMENTED (F027) |
| G22 | H | LZW code stream | payload node preserved opaque; variable-width decode F029 | I R S B T | PARTIAL (F027 preserve; F029 decode) |
| G23 | I | LZW raw payload replace | lzw_data payload node raw-replaceable; sub-block-aware re-encode F029 | I R S T | PARTIAL (F027 raw; F029 sub-block aware) |
| G24 | J | Pixel indexes | tolerant decode -> edit -> re-encode | I R S | UNIMPLEMENTED |
| G25 | M | Frame ops | add/remove/reorder/dup with GCE+palette deps; F028 ordering hook is the Preserve-mode prerequisite | N D U O | UNIMPLEMENTED |
| G26 | M | Frame disposal/blending | compositing preview semantics | I S | UNIMPLEMENTED |
| G27 | S | Frame dependencies | disposal -> next frame background | I | UNIMPLEMENTED |
| G28 | U | Malformed variants | bad code sizes, truncated chains, count mismatch; malformed tables refuse format-aware resize (F028) | I V | IMPLEMENTED (F027) |
| G29 | B | Round-trip fixture | static + animated fixtures | X | IMPLEMENTED (F027) |
| G30 | K | ICC profile chunk | no registered GIF mechanism; use XMP/app ext | — | NOT APPLICABLE |
