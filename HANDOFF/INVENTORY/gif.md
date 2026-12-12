# INVENTORY — GIF (87a/89a, animation)

Code: `crates/rasterweave-formats/src/gif/{parse,fixture}.rs` (F027 done;
F028 editing, F029 LZW decode,︆ F030 frame ops pending).︊
Spec: GIF89a (S10); NETSCAPE2.‬0 looping is a de-facto application extension.︃︃︃︃︃︃︃
Ops legend: see core.‬md.︄︄ Status at Run 9 (2026-12-12): F027 landed — total parse of header/LSD (packed bit fields)/GCT/LCT,
image descriptors, GCE/plain-text/comment/application extensions (NETSCAPE2.‍0 loop count
exposed), unknown extensions verbatim,⁮ sub-block chains, trailer + trailing, truncated
regions as malformed nodes;︂ `serialize(parse(b)) == b` over 10 generated fixtures + every
truncation + LCG garbage (16 tests). LZW payload opaque until F029.⁡

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| G01 | A | Header/version | GIF87a / GIF89a magic | I R S | IMPLEMENTED (F027) |
| G02 | F | LSD width/height | canvas u16 | I R S V | IMPLEMENTED (F027) |
| G03 | P | LSD packed field | GCT flag, color resolution, sort flag, GCT size | I R S B | IMPLEMENTED (F027) |
| G04 | K | LSD background color index | | I R S | IMPLEMENTED (F027) |
| G05 | F | Pixel aspect ratio | | I R S | IMPLEMENTED (F027) |
| G06 | K | Global color table | entries, count from size bits | I R S N D U O L | IMPLEMENTED (F027) |
| G07 | B | Image descriptor | separator 0x2C, left/top/w/h | I R S N D U O | IMPLEMENTED (F027) |
| G08 | P | Descriptor packed | LCT flag, interlace, sort, LCT size | I R S B | IMPLEMENTED (F027) |
| G09 | K | Local color table | per-frame palette | I R S N D U O L | IMPLEMENTED (F027) |
| G10 | G | Interlace passes | interlace flag parsed as bit field; 4-pass decode order F029 | I R S | PARTIAL (F027 flag; F029 passes) |
| G11 | M | Graphic control extension | disposal, user-input, transparency flag | I R S N D U O | IMPLEMENTED (F027) |
| G12 | M | GCE delay time | u16 hundredths | I R S V | IMPLEMENTED (F027) |
| G13 | K/J | GCE transparent index | per-pixel transparency via index | I R S | IMPLEMENTED (F027) |
| G14 | Q | Plain text extension | grid geometry, text bytes | I R S N D | IMPLEMENTED (F027) |
| G15 | Q | Comment extension | text sub-blocks | I R S N D U | IMPLEMENTED (F027) |
| G16 | B | Application extension | app id/auth code + data | I R S N D U O | IMPLEMENTED (F027) |
| G17 | M | NETSCAPE2.0 loop count | sub-block 3, u16 loops | I R S N D | IMPLEMENTED (F027) |
| G18 | N | XMP application extension | via F054 | I R S N D | UNIMPLEMENTED |
| G19 | B | Sub-block chains | length-prefixed; terminator 0 | I R S L T | IMPLEMENTED (F027) |
| G20 | B | Trailer 0x3B + trailing data | verbatim trailing | I R S T | IMPLEMENTED (F027) |
| G21 | G | LZW minimum code size | | I R S V | IMPLEMENTED (F027) |
| G22 | H | LZW code stream | payload node preserved opaque; variable-width decode F029 | I R S B T | PARTIAL (F027 preserve; F029 decode) |
| G23 | I | LZW raw payload replace | lzw_data payload node raw-replaceable; sub-block-aware re-encode F029 | I R S T | PARTIAL (F027 raw; F029 sub-block aware) |
| G24 | J | Pixel indexes | tolerant decode -> edit -> re-encode | I R S | UNIMPLEMENTED |
| G25 | M | Frame ops | add/remove/reorder/dup with GCE+palette deps | N D U O | UNIMPLEMENTED |
| G26 | M | Frame disposal/blending | compositing preview semantics | I S | UNIMPLEMENTED |
| G27 | S | Frame dependencies | disposal -> next frame background | I | UNIMPLEMENTED |
| G28 | U | Malformed variants | bad code sizes, truncated chains, count mismatch | I V | IMPLEMENTED (F027) |
| G29 | B | Round-trip fixture | static + animated fixtures | X | IMPLEMENTED (F027) |
| G30 | K | ICC profile chunk | no registered GIF mechanism; use XMP/app ext | — | NOT APPLICABLE |
