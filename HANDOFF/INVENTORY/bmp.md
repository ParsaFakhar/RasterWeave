# INVENTORY — BMP (DIB variants, RLE)

Planned code: `crates/rasterweave-formats/src/bmp/{parse,fields,decode}.rs` (F024–F026).
Spec: Microsoft wingdi BITMAPFILEHEADER/BITMAPINFOHEADER/V4/V5 (S22).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| B01 | A | bfType magic | "BM" (also BA/OS2 variants discovered) | I R S | UNIMPLEMENTED |
| B02 | C | bfSize | declared file size; recalc policy | I R S L | UNIMPLEMENTED |
| B03 | P | bfReserved1/2 | reserved values editable | I R S B | UNIMPLEMENTED |
| B04 | D | bfOffBits | pixel-array offset; recalc policy | I R S | UNIMPLEMENTED |
| B05 | A/C | DIB header size | 12/40/52/56/64/108/124 selects variant | I R S | UNIMPLEMENTED |
| B06 | F | Width/height | height sign = top-down/bottom-up | I R S V | UNIMPLEMENTED |
| B07 | E | Planes | must be 1 canonically; editable | I R S | UNIMPLEMENTED |
| B08 | F/P | Bit count | 1/4/8/16/24/32 | I R S V | UNIMPLEMENTED |
| B09 | G/P | Compression enum | RGB/BITFIELDS/RLE8/RLE4/PNG/JPEG | I R S V | UNIMPLEMENTED |
| B10 | C | biSizeImage | recalc policy | I R S L | UNIMPLEMENTED |
| B11 | F | X/Y pels per meter | resolution | I R S | UNIMPLEMENTED |
| B12 | E | biClrUsed/biClrImportant | palette counts; recalc policy | I R S | UNIMPLEMENTED |
| B13 | K | Bitfields masks | RGB/alpha masks (V4/V5) | I R S | UNIMPLEMENTED |
| B14 | K | V4/V5 color space | CSType, endpoints, gamma, intent, profile | I R S | UNIMPLEMENTED |
| B15 | K | Palette entries | RGBQUAD/RGBTRIPLE | I R S N D U O L | UNIMPLEMENTED |
| B16 | D | Gaps between header/palette/pixels | verbatim preservation | I R | UNIMPLEMENTED |
| B17 | J | Pixel array | row stride/padding, bottom-up order | I R S | UNIMPLEMENTED |
| B18 | J | Palette indexes | 1/4/8bpp index editing | I R S | UNIMPLEMENTED |
| B19 | F | Row padding/alignment | 4-byte rows | I R S | UNIMPLEMENTED |
| B20 | I | RLE8 stream | literal/run pairs, escapes | I R S T | UNIMPLEMENTED |
| B21 | I | RLE4 stream | nibble runs | I R S T | UNIMPLEMENTED |
| B22 | I | RLE escapes | EOL/EOF/delta codes | I R S | UNIMPLEMENTED |
| B23 | O | Embedded PNG/JPEG BMP | payload opaque, preserved | I R S | UNIMPLEMENTED |
| B24 | B | Trailing data | verbatim | I R T | UNIMPLEMENTED |
| B25 | U | Malformed variants | offset/size/count disagreements | I V | UNIMPLEMENTED |
| B26 | B | Round-trip fixture | 8bpp palette + 24bpp + RLE fixtures | X | UNIMPLEMENTED |
| B27 | M | Animation | not a BMP feature | — | NOT APPLICABLE |
