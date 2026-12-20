# INVENTORY — JPEG XL

Planned code: `crates/rasterweave-formats/src/jxl/{parse,fields}.rs` (F067–F069).
Spec: ISO/IEC 18181 (paywalled; overview S19), jxl-oxide decoder (S19/S32).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| X01 | A | Container signature box | 0x0000000C JXL signature | I R S | UNIMPLEMENTED |
| X02 | A | ftyp jxl | brand | I R S | UNIMPLEMENTED |
| X03 | B/I | jxlc codestream box | full codestream | I R S T | UNIMPLEMENTED |
| X04 | B/I | jxlp partial codestreams | index + last flag; concatenation | I R S N D O | UNIMPLEMENTED |
| X05 | B | jxli box list | | I R S | UNIMPLEMENTED |
| X06 | N | Exif/xml boxes | via F052/F054 | I R S N D | UNIMPLEMENTED |
| X07 | B | brob compressed boxes | brotli-wrapped; opaque until decoded | I R S | UNIMPLEMENTED |
| X08 | A | Codestream signature 0x0AFF | bare codestream detection | I R S | UNIMPLEMENTED |
| X09 | F | SizeHeader | dims or aspect ratios, small/large encodings | I R S V | UNIMPLEMENTED |
| X10 | F/P | ImageMetadata bit depth | float/int, exponent bits | I R S | UNIMPLEMENTED |
| X11 | E | Extra channels | count, types (alpha/depth/spot…), names | I R S N D | UNIMPLEMENTED |
| X12 | F | Orientation | 1–8 | I R S | UNIMPLEMENTED |
| X13 | K | ColorEncoding | ICC/sRGB/xyB, primaries/transfer/rendering | I R S | UNIMPLEMENTED |
| X14 | M | AnimationHeader | tps num/den, loops, timecodes | I R S N D | UNIMPLEMENTED |
| X15 | O | PreviewHeader | preview image params | I R S | UNIMPLEMENTED |
| X16 | C/E | TOC | group sizes, permutation flag | I R S L | UNIMPLEMENTED |
| X17 | I | Group sections | LF/HF/pass data spans | I R S T | UNIMPLEMENTED |
| X18 | I/H | Entropy-coded payloads | opaque raw ops; bit edits | I R S B T | UNIMPLEMENTED |
| X19 | O | jbrd reconstruction data | lossless JPEG transcode metadata preserved | I R S | UNIMPLEMENTED |
| X20 | B | Patches/blending/splines | discover + structural access | I R | UNIMPLEMENTED |
| X21 | S | TOC/group size recalc | policy after payload edits | S | UNIMPLEMENTED |
| X22 | J | Pixel editing strategy | no pure-Rust encoder known; document (F069) | I | UNIMPLEMENTED |
| X23 | V | Preview via jxl-oxide | valid files; mutated behavior measured | I | UNIMPLEMENTED |
| X24 | U | Malformed variants | bad TOC/sizes/truncation | I V | UNIMPLEMENTED |
| X25 | B | Round-trip fixture | container + bare codestream | X | UNIMPLEMENTED |
