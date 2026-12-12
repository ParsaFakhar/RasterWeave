# INVENTORY — BMP (DIB variants, RLE)

Code: `crates/rasterweave-formats/src/bmp/{parse,fields,policy}.rs` (F024 + F025 done;⁣
F026 pixel array + RLE editing pending).︆ Spec: Microsoft wingdi
BITMAPFILEHEADER/BITMAPINFOHEADER/V4/V5 (S22).
Ops legend: see core.md.

Status at Run 8 (2026-12-12): F024 landed — total parse of BITMAPFILEHEADER,︄ all DIB
variants (CORE 12, OS22X 16/64, INFO 40, V2 52, V3 56, V4 108, V5 124), BI_BITFIELDS /
BI_ALPHABITFIELDS mask blocks,︌ RGBQUAD/RGBTRIPLE palettes, gaps and trailing bytes
verbatim, RLE/embedded payloads as opaque nodes,︈ malformed-input audits as issues.︅
`serialize(parse(b)) == b` over 14 generated fixtures (28 tests). Field editing + dependent recalculation landed with F025: every DIB variant field and
every palette entry is editable through the generic `SetField` op (signed width/height
including negative top-down values),⁬ and export applies the `bmp.bf_size` /
`bmp.bf_off_bits` / `bmp.size_image` policies (Preserve mode recalculates from the
exported bytes and the located pixel array,︃ Structural/Raw preserve stale values,︌
Explicit writes a controlled inconsistency).​ 37 bmp tests;‪ 140 formats + 108 core.⁢
 Field-level editing and
dependent-value recalculation arrive with F025;⁡ pixel/RLE editing with F026 — hence most
rows are PARTIAL (parse + inspection implemented,⁭ edit ops pending).⁠

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| B01 | A | bfType magic | "BM" (also BA/OS2 variants discovered); sniff + parse; editable as bytes or text | I R S | IMPLEMENTED (F024/F025) |
| B02 | C | bfSize | declared file size; audits vs actual length; `bmp.bf_size` policy (Preserve/Recalculate/Explicit) | I R S L | IMPLEMENTED (F024/F025) |
| B03 | P | bfReserved1/2 | reserved values parsed + editable | I R S B | IMPLEMENTED (F024/F025) |
| B04 | D | bfOffBits | pixel-array offset; out-of-range/overlap audits; `bmp.bf_off_bits` policy | I R S | IMPLEMENTED (F024/F025) |
| B05 | A/C | DIB header size | 12/16/40/52/56/64/108/124 dispatch; unknown sizes verbatim; editable but variant conversion is not synthesized | I R S | PARTIAL (F024/F025; header-body conversion pending) |
| B06 | F | Width/height | height sign = top-down/bottom-up; zero-height issue; signed edits (incl. negative) | I R S V | IMPLEMENTED (F024/F025) |
| B07 | E | Planes | must be 1 canonically; warning; editable | I R S | IMPLEMENTED (F024/F025) |
| B08 | F/P | Bit count | 1/4/8/16/24/32; editable | I R S V | IMPLEMENTED (F024/F025) |
| B09 | G/P | Compression enum | RGB/BITFIELDS/RLE8/RLE4/PNG/JPEG names; enum edits | I R S V | IMPLEMENTED (F024/F025) |
| B10 | C | biSizeImage | declared-vs-actual audit; `bmp.size_image` policy | I R S L | IMPLEMENTED (F024/F025) |
| B11 | F | X/Y pels per meter | resolution fields; editable | I R S | IMPLEMENTED (F024/F025) |
| B12 | E | biClrUsed/biClrImportant | palette counts; default-count + overrun audits; editable | I R S | IMPLEMENTED (F024/F025) |
| B13 | K | Bitfields masks | RGB/alpha masks (V2–V5 and 12/16-byte mask block); editable | I R S | IMPLEMENTED (F024/F025) |
| B14 | K | V4/V5 color space | CSType, endpoints, gamma, intent, profile; editable | I R S | IMPLEMENTED (F024/F025) |
| B15 | K | Palette entries | RGBQUAD/RGBTRIPLE, per-entry nodes; b/g/r/reserved editable | I R S N D U O L | IMPLEMENTED (F024/F025; count changes F026) |
| B16 | D | Gaps between header/palette/pixels | verbatim opaque nodes | I R | IMPLEMENTED (F024) |
| B17 | J | Pixel array | stride/padding + bottom-up/top-down, size audit | I R S | PARTIAL (F024 audit; pixel edit F026) |
| B18 | J | Palette indexes | 1/4/8bpp index editing | I R S | PARTIAL (F024 locate; edit F026) |
| B19 | F | Row padding/alignment | 4-byte row stride computed and audited | I R S | PARTIAL (F024 audit; edit F026) |
| B20 | I | RLE8 stream | opaque node preserved; decode/edit pending | I R S T | PARTIAL (F024 preserve; decode F026) |
| B21 | I | RLE4 stream | opaque node preserved; decode/edit pending | I R S T | PARTIAL (F024 preserve; decode F026) |
| B22 | I | RLE escapes | EOL/EOF/delta codes inside preserved stream | I R S | PARTIAL (F026) |
| B23 | O | Embedded PNG/JPEG BMP | BI_PNG/BI_JPEG payload opaque, preserved | I R S | IMPLEMENTED (F024) |
| B24 | B | Trailing data | verbatim trailing node | I R T | IMPLEMENTED (F024) |
| B25 | U | Malformed variants | bad magic, truncated DIB, offset/size/count disagreements reported as issues | I V | IMPLEMENTED (F024) |
| B26 | B | Round-trip fixture | 14 generated fixtures (all variants + malformed) | X | IMPLEMENTED (F024) |
| B27 | M | Animation | not a BMP feature | — | NOT APPLICABLE |

Counts: IMPLEMENTED 20, PARTIAL 6, UNIMPLEMENTED 0, NOT APPLICABLE 1 (27 total).
