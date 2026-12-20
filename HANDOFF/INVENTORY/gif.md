# INVENTORY — GIF (87a/89a, animation)

Code: `crates/rasterweave-formats/src/gif/{parse,edit,decode,pixels,frames,composite,fixture}.rs`
(F027 parse, F028 editing, F029 tolerant LZW decode + stream access,︊︊︊︊︊︊︊︊︊︊
F030 pixel-index editing + frame ops + compositing preview done).︉︉︉︉︉︉︉︉︉︉
Spec: GIF89a (S10); NETSCAPE2.‬0 looping is a de-facto application extension.︃︃︃︃︃︃︃︃︃︃︃
Ops legend: see core.‬md.︄ Status at Run 10 (2026-12-13): F028 landed — typed
SetField edit+re-parse proven for every F027 schema (LSD geometry/packed bits,
descriptor geometry/interlace/LCT bits, GCE disposal/user-input/transparency/
delay/index, NETSCAPE loop_count, entry RGB, sub-block data); quantized
color-table insert/delete/resize (2^(size+1), zero padding, gct_size/lct_size
bits updated in-transaction,⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ D026); Preserve-mode block ordering enforced on
InsertNode/DeleteNode/DuplicateNode/ReorderNode (header/LSD/GCT first, trailer
last, GCE immediately before its image/plain-text; Structural/Raw allow
controlled inconsistencies); sub-block data edits rebuild the length prefix
and split >255 in Preserve (D026). Update (2026-12-18, run 11): F029 landed —
own tolerant LZW decoder (variable-width codes, clear/EOI, deferred clear at
the 12-bit cap,︋︋︋︋︋︋︋︋︋︋︋ KwKwK, partial index output + issues,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ never panics), total
frame walk (GCE state, LCT/GCT palettes, interlace 4-pass deinterlace,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿
truncation tolerance), first-frame RGBA8 preview via FormatAdapter::preview
(disposal/blending compositing is F030),︊︊︊︊︊︊︊︊︊︊︊ sub-block-aware read_lzw_stream /
replace_lzw_stream (concat; re-chunk <=255 + terminator + tree resync).︎︎︎︎︎︎︎︎︎︎︎
Differential oracles under oracle-gif: weezl 0.︎2.︎1 LZW (mcs 2..=8 x len up to
5000) and gif 0.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬14.⁬2 full-frame agreement.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ 59 gif tests (61 with oracle-gif);︇︇︇︇︇︇︇︇︇︇︇
workspace 108 core + 219 formats,⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ zero warnings.
Update (2026-12-18, run 12): F030 landed — pixel-index editing (edit_pixels:
decode -> edit -> own encode_lzw -> chunked replace; min_code_size raised in
the same transaction (D024); interlace re-interlaced; partial/Error frames and
pixel-count changes refused),⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ frame unit ops (frames.rs delete_frame /
insert_frame / duplicate_frame / move_frame: optional preceding GCE + image
with LCT + stream as one byte-range unit,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ single undoable Raw transaction +
tree resync, Preserve ordering simulated via check_order, identity moves
logged, malformed GCE travels verbatim),⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ and disposal/blending compositing
(composite.rs composite_gif; preview_gif renders the full animation state;​​​​​​​​​​
D028: disposal 2 restores to the transparent canvas background,︃︃︃︃︃︃︃︃︃︃ web compat).
Oracles: gif-crate frame order after move/duplicate (oracle-gif); image
0.‪25.‪10 per-frame compositing agreement across keep/background/previous/
interlace scenarios (oracle-gif-composite). 95 gif tests (100 oracle-gif, 101
both); workspace 108 core + 255 formats plain / 261 with both oracles,︈︈︈︈︈︈︈︈︈︈ zero
warnings. Counts: 28 implemented / 0 partial / 1 unimplemented (G18 XMP,
F054) / 1 N/A.
Index-reference consequence (controlled, documented): palette ops never remap
pixel indices, background_color_index, GCE transparent_index or plain-text
fg/bg indices; insert/delete shifts the meaning of later indices.︂︂︂︂︂︂︂︂︂︂︂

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
| G10 | G | Interlace passes | interlace flag parsed + editable (F028); 4-pass decode order (0/8, 4/8, 2/4, 1/2) verified incl. short-source zero fill (F029 deinterlace) | I R S | IMPLEMENTED (F027+F028+F029) |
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
| G22 | H | LZW code stream | payload preserved verbatim; tolerant variable-width decode (clear/EOI, deferred clear, 12-bit cap, partial output + issues); read_lzw_stream concatenates sub-block payloads, refuses truncated chains (F029) | I R S B T | IMPLEMENTED (F027+F029) |
| G23 | I | LZW raw payload replace | replace_lzw_stream re-chunks into <=255-byte sub-blocks + 0x00 terminator, one logged op + tree resync; min_code_size edited separately via SetField (F029) | I R S T | IMPLEMENTED (F027+F029) |
| G24 | J | Pixel indexes | tolerant decode to row-major indices (F029); edit_pixels + own encode_lzw re-encode (clear before 4096 overflow, mcs raised in-transaction D024, sub-block chunking, interlace re-interlaced); partial/error frames and pixel-count changes refused (F030) | I R S | IMPLEMENTED (F029+F030) |
| G25 | M | Frame ops | delete/insert(add)/duplicate/move frame units = optional preceding GCE + image (LCT+stream inside); one undoable byte-range Raw transaction each + tree resync; Preserve ordering simulated via check_order; malformed GCE travels verbatim; indices never remapped (D026) | N D U O | IMPLEMENTED (F030) |
| G26 | M | Frame disposal/blending | composite_gif: disposal 0/1 leave, 2 transparent background (D028), 3 previous (pre-draw snapshot), 4-7 warn+leave; transparent-index + out-of-palette blending; partial frames skip undecoded pixels; preview_gif renders all frames; image 0.25.10 per-frame oracle (oracle-gif-composite) | I S | IMPLEMENTED (F030) |
| G27 | S | Frame dependencies | disposal -> next frame background verified (rect-limited clear/restore; last frame shown as displayed); GCE scopes exactly its image through frame ops | I | IMPLEMENTED (F030) |
| G28 | U | Malformed variants | bad code sizes, truncated chains, count mismatch; malformed tables refuse format-aware resize (F028) | I V | IMPLEMENTED (F027) |
| G29 | B | Round-trip fixture | static + animated fixtures | X | IMPLEMENTED (F027) |
| G30 | K | ICC profile chunk | no registered GIF mechanism; use XMP/app ext | — | NOT APPLICABLE |
