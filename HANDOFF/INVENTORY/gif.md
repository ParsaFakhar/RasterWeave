# INVENTORY — GIF (87a/89a, animation)

Planned code: `crates/rasterweave-formats/src/gif/{parse,fields,decode}.rs` (F027–F030).
Spec: GIF89a (S10); NETSCAPE2.‬0 looping is a de-facto application extension.︃︃︃︃︃︃
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| G01 | A | Header/version | GIF87a / GIF89a magic | I R S | UNIMPLEMENTED |
| G02 | F | LSD width/height | canvas u16 | I R S V | UNIMPLEMENTED |
| G03 | P | LSD packed field | GCT flag, color resolution, sort flag, GCT size | I R S B | UNIMPLEMENTED |
| G04 | K | LSD background color index | | I R S | UNIMPLEMENTED |
| G05 | F | Pixel aspect ratio | | I R S | UNIMPLEMENTED |
| G06 | K | Global color table | entries, count from size bits | I R S N D U O L | UNIMPLEMENTED |
| G07 | B | Image descriptor | separator 0x2C, left/top/w/h | I R S N D U O | UNIMPLEMENTED |
| G08 | P | Descriptor packed | LCT flag, interlace, sort, LCT size | I R S B | UNIMPLEMENTED |
| G09 | K | Local color table | per-frame palette | I R S N D U O L | UNIMPLEMENTED |
| G10 | G | Interlace passes | 4-pass order | I R S | UNIMPLEMENTED |
| G11 | M | Graphic control extension | disposal, user-input, transparency flag | I R S N D U O | UNIMPLEMENTED |
| G12 | M | GCE delay time | u16 hundredths | I R S V | UNIMPLEMENTED |
| G13 | K/J | GCE transparent index | per-pixel transparency via index | I R S | UNIMPLEMENTED |
| G14 | Q | Plain text extension | grid geometry, text bytes | I R S N D | UNIMPLEMENTED |
| G15 | Q | Comment extension | text sub-blocks | I R S N D U | UNIMPLEMENTED |
| G16 | B | Application extension | app id/auth code + data | I R S N D U O | UNIMPLEMENTED |
| G17 | M | NETSCAPE2.0 loop count | sub-block 3, u16 loops | I R S N D | UNIMPLEMENTED |
| G18 | N | XMP application extension | via F054 | I R S N D | UNIMPLEMENTED |
| G19 | B | Sub-block chains | length-prefixed; terminator 0 | I R S L T | UNIMPLEMENTED |
| G20 | B | Trailer 0x3B + trailing data | verbatim trailing | I R S T | UNIMPLEMENTED |
| G21 | G | LZW minimum code size | | I R S V | UNIMPLEMENTED |
| G22 | H | LZW code stream | variable-width codes, clear/EOI | I R S B T | UNIMPLEMENTED |
| G23 | I | LZW raw payload replace | sub-block aware | I R S T | UNIMPLEMENTED |
| G24 | J | Pixel indexes | tolerant decode -> edit -> re-encode | I R S | UNIMPLEMENTED |
| G25 | M | Frame ops | add/remove/reorder/dup with GCE+palette deps | N D U O | UNIMPLEMENTED |
| G26 | M | Frame disposal/blending | compositing preview semantics | I S | UNIMPLEMENTED |
| G27 | S | Frame dependencies | disposal -> next frame background | I | UNIMPLEMENTED |
| G28 | U | Malformed variants | bad code sizes, truncated chains, count mismatch | I V | UNIMPLEMENTED |
| G29 | B | Round-trip fixture | static + animated fixtures | X | UNIMPLEMENTED |
| G30 | K | ICC profile chunk | no registered GIF mechanism; use XMP/app ext | — | NOT APPLICABLE |
