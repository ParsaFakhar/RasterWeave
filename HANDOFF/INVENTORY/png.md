# INVENTORY — PNG (incl. APNG, PNG Third Edition)

Planned code: `crates/rasterweave-formats/src/png/{parse,fields,decode}.rs` (F014–F023).
Spec: W3C PNG Third Edition (S06/S07) — includes APNG + HDR chunks;︉ zlib RFC 1950,⁡ deflate RFC 1951.︎
Ops legend: I R S N D U O L B T V X (see core.md). Status at Run 1: UNIMPLEMENTED unless noted.‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| P01 | A | Signature (8 bytes) | magic; editable raw | I R S B | UNIMPLEMENTED |
| P02 | B | Chunk walk/ordering | length/type/data/CRC spans; ordering rules validated | I O | UNIMPLEMENTED |
| P03 | B | Unknown/private chunks | verbatim, safe-to-copy bit visible | I R N D U O | UNIMPLEMENTED |
| P04 | B | IEND + trailing data | end marker; trailing verbatim | I R S T | UNIMPLEMENTED |
| P05 | B | Truncated/incomplete chunks | malformed nodes + issues | I | UNIMPLEMENTED |
| P06 | C | Chunk length field | recalc policy on payload edits | I R S L | UNIMPLEMENTED |
| P07 | R | Chunk CRC32 | recalc/preserve/explicit | I R S | UNIMPLEMENTED |
| P08 | F | IHDR.width | u32; checked dims | I R S V | UNIMPLEMENTED |
| P09 | F | IHDR.height | u32 | I R S V | UNIMPLEMENTED |
| P10 | F/P | IHDR.bitdepth | 1/2/4/8/16; validity vs colortype | I R S V | UNIMPLEMENTED |
| P11 | P | IHDR.colortype | gray/rgb/palette/alpha combos | I R S V | UNIMPLEMENTED |
| P12 | G | IHDR.compression method | 0=deflate; others invalid-but-editable | I R S | UNIMPLEMENTED |
| P13 | G | IHDR.filter method | 0; adaptive filtering per row | I R S | UNIMPLEMENTED |
| P14 | G | IHDR.interlace | 0/1 Adam7 | I R S | UNIMPLEMENTED |
| P15 | K | PLTE entries + count | palette RGB triples | I R S N D U O L | UNIMPLEMENTED |
| P16 | K | tRNS (palette form) | per-index alpha | I R S N D L | UNIMPLEMENTED |
| P17 | K | tRNS (gray/RGB form) | color-key transparency | I R S | UNIMPLEMENTED |
| P18 | I | IDAT chunks (multi) | concat/split, raw replace | I R S N D U O T | UNIMPLEMENTED |
| P19 | G | zlib header CMF/FLG | compression info/window, check bits, dict flag | I R S B | UNIMPLEMENTED |
| P20 | H | Deflate block structure | stored/fixed/dynamic; huffman trees inspect | I R S | UNIMPLEMENTED |
| P21 | R | Adler-32 | recalc/preserve policy | I R S | UNIMPLEMENTED |
| P22 | L | Per-row filter bytes | selectors 0–4 editable | I R S V | UNIMPLEMENTED |
| P23 | L | Filtered residuals | raw pre-reconstruction bytes | I R S | UNIMPLEMENTED |
| P24 | L | Adam7 pass layout | 7 passes, subimage dims | I | UNIMPLEMENTED |
| P25 | J | Pixel samples 8/16-bit | via tolerant decode; independent of structure | I R S | UNIMPLEMENTED |
| P26 | J | Palette indexes | index-plane editing | I R S | UNIMPLEMENTED |
| P27 | J | Re-encode IDAT | chosen filters + zlib params, explicit | S | UNIMPLEMENTED |
| P28 | Q | tEXt | keyword + Latin-1 text | I R S N D U | UNIMPLEMENTED |
| P29 | Q/I | zTXt | compressed text | I R S N D U | UNIMPLEMENTED |
| P30 | Q | iTXt | UTF-8, lang/translated keyword | I R S N D U | UNIMPLEMENTED |
| P31 | N | eXIf | EXIF via shared engine (F052) | I R S N D | UNIMPLEMENTED |
| P32 | K | gAMA | gamma u32 | I R S N D | UNIMPLEMENTED |
| P33 | K | cHRM | white point + primaries | I R S N D | UNIMPLEMENTED |
| P34 | K | sRGB | rendering intent enum | I R S N D | UNIMPLEMENTED |
| P35 | K/N | iCCP | profile name + zlib ICC (F053) | I R S N D | UNIMPLEMENTED |
| P36 | K | sBIT | significant bits per channel | I R S N D | UNIMPLEMENTED |
| P37 | F | pHYs | pixels/unit + unit specifier | I R S N D | UNIMPLEMENTED |
| P38 | N | tIME | modification timestamp | I R S N D | UNIMPLEMENTED |
| P39 | K | bKGD | background color/index | I R S N D | UNIMPLEMENTED |
| P40 | K | hIST | palette histogram | I R S N D | UNIMPLEMENTED |
| P41 | K | sPLT | suggested palette | I R S N D | UNIMPLEMENTED |
| P42 | K | cICP (PNG3 HDR) | coding-independent code points | I R S N D | UNIMPLEMENTED |
| P43 | K | mDCV (PNG3 HDR) | mastering display color volume | I R S N D | UNIMPLEMENTED |
| P44 | K | cLLI (PNG3 HDR) | content light level info | I R S N D | UNIMPLEMENTED |
| P45 | M | acTL | num_frames, num_plays | I R S N D | UNIMPLEMENTED |
| P46 | M | fcTL | seq, dims, offsets, delay num/den, dispose/blend | I R S N D U O | UNIMPLEMENTED |
| P47 | M/I | fdAT | seq number + frame data | I R S N D U O T | UNIMPLEMENTED |
| P48 | M | Frame ops | add/remove/reorder frames; default-image relation | N D U O | UNIMPLEMENTED |
| P49 | S | Chunk dependency rules | PLTE-before-IDAT, ordering issues | I | UNIMPLEMENTED |
| P50 | U | Malformed variants | bad CRC/length/order/dims vs data | I V | UNIMPLEMENTED |
| P51 | B | Round-trip fixture | serialize(parse(b))==b smoke | X | UNIMPLEMENTED |
