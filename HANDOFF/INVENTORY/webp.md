# INVENTORY — WebP (RIFF container, VP8/VP8L, animation)

Planned code: `crates/rasterweave-formats/src/webp/{parse,fields,decode}.rs` (F042–F047).
Spec: WebP RIFF container (S14), lossless bitstream (S15), VP8 RFC 6386 (S16).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| W01 | A | RIFF magic + "WEBP" fourcc | container identifiers | I R S | UNIMPLEMENTED |
| W02 | C | Declared RIFF file size | recalc policy | I R S L | UNIMPLEMENTED |
| W03 | B | Chunk walk | FourCC + u32 size + pad byte | I O | UNIMPLEMENTED |
| W04 | B | Unknown chunks | verbatim | I R N D U O | UNIMPLEMENTED |
| W05 | C | Chunk size fields | recalc policy | I R S L | UNIMPLEMENTED |
| W06 | P | VP8X feature flags | ICC/alpha/EXIF/XMP/animation bits | I R S B V | UNIMPLEMENTED |
| W07 | F | VP8X canvas width/height | 24-bit minus-one encoding | I R S V | UNIMPLEMENTED |
| W08 | A/P | VP8 frame tag | keyframe/version/show_frame | I R S B | UNIMPLEMENTED |
| W09 | F | VP8 keyframe dims/scale | 14-bit + scale fields | I R S | UNIMPLEMENTED |
| W10 | I | VP8 partition sizes | bool-coded partitions | I R S | UNIMPLEMENTED |
| W11 | G | VP8 quant/filter/segment fields | header params | I R S | UNIMPLEMENTED |
| W12 | I | VP8 coefficient payload | opaque raw ops | I R S T | UNIMPLEMENTED |
| W13 | A | VP8L signature 0x2F | | I R S | UNIMPLEMENTED |
| W14 | F | VP8L 14-bit width/height | minus-one encoding | I R S V | UNIMPLEMENTED |
| W15 | P | VP8L alpha_is_used bit | | I R S B | UNIMPLEMENTED |
| W16 | G | VP8L transform list | predictor/cross-color/subtract-green/color-indexing | I R S N D O | UNIMPLEMENTED |
| W17 | H | VP8L Huffman meta/prefix codes | code-length tables, meta-code selection | I R S | UNIMPLEMENTED |
| W18 | H | VP8L color cache params | cache bits | I R S | UNIMPLEMENTED |
| W19 | I | VP8L LZ77 stream | length/distance prefix-coded spans | I R S T | UNIMPLEMENTED |
| W20 | J | ALPH chunk | preprocessing/filter/compression fields + data | I R S | UNIMPLEMENTED |
| W21 | M | ANIM chunk | background color, loop count | I R S N D | UNIMPLEMENTED |
| W22 | M | ANMF frame fields | offsets, dims, duration, dispose/blend flags | I R S N D U O | UNIMPLEMENTED |
| W23 | M/I | ANMF per-frame payload | VP8/VP8L + ALPH inside frame | I R S T | UNIMPLEMENTED |
| W24 | N/K | ICCP chunk | via F053 | I R S N D | UNIMPLEMENTED |
| W25 | N | EXIF chunk | via F052 | I R S N D | UNIMPLEMENTED |
| W26 | N | XMP chunk | via F054 | I R S N D | UNIMPLEMENTED |
| W27 | B | Pad byte | odd-size chunk padding | I R S | UNIMPLEMENTED |
| W28 | J | Pixel samples | tolerant VP8L decode; VP8 oracle initially | I R S | UNIMPLEMENTED |
| W29 | M | Frame ops + compositing | add/remove/reorder; preview | N D U O | UNIMPLEMENTED |
| W30 | U | Malformed variants | size/flag/frame inconsistencies | I V | UNIMPLEMENTED |
| W31 | B | Round-trip fixtures | lossy/lossless/animated | X | UNIMPLEMENTED |
