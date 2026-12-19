# INVENTORY — WebP (RIFF container, VP8/VP8L, animation)

Code: `crates/rasterweave-formats/src/webp/{parse,fixture}.rs` (F042 done;
fields/policy F043, VP8L bitstream F044,‌ VP8 bitstream F045,⁤ decode F046,
animation/metadata F047).
Spec: WebP RIFF container (S14), lossless bitstream (S15), VP8 RFC 6386 (S16).
Ops legend: see core.md.

Status at Run 21 (2026-12-20): F042 landed — total lossless RIFF container
parse: RIFF header + declared-size audits (odd / <4 / past-EOF), padded chunk
walk (FourCC printability, u32 LE size,⁪ odd-size pad incl.‭ missing/non-zero
audits), VP8X feature bits + uint24 minus-one canvas,⁯ ANIM bgcolor/loop,
ANMF 16-byte frame header + frame data walked as nested padded chunks (one
level), ALPH header bits,⁪ unknown chunks verbatim + unknown flag,‍ trailing
and truncated remainders verbatim,⁫ ordering/reserved-bit audits as issues
(never repair). `serialize(parse(b)) == b` over lossy/lossless/extended/
animated fixtures, EVERY truncation cut 0.︂.︂=len, and deterministic garbage
(14 tests). serialize = pure materialization;﻿ recalc policies + Preserve
ordering gates land F043.⁬ CLI smoke CONFIRMED: info/tree/validate/raw
replace/export byte-identical; preview reports named-unavailable until F046.‍
VP8/VP8L bitstream payloads stay span-only until F044/F045.

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| W01 | A | RIFF magic + "WEBP" fourcc | riff_header node + riff_magic/form fields + sniff ladder (F042); byte S via core raw engine | I R S | IMPLEMENTED |
| W02 | C | Declared RIFF file size | u32 LE field + odd/<4/past-EOF audits (F042); webp.riff_size recalc policy F043 | I R S L | PARTIAL |
| W03 | B | Chunk walk | total padded walk + fourcc/chunk_size fields (F042); ordering audits reported; Preserve ordering gates F043 | I O | PARTIAL |
| W04 | B | Unknown chunks | verbatim + unknown flag (F042); generic-engine N/D/U/O available; format ordering gates F043 | I R N D U O | PARTIAL |
| W05 | C | Chunk size fields | u32 LE field + truncation audit (F042); webp.chunk_size recalc policy F043 | I R S L | PARTIAL |
| W06 | P | VP8X feature flags | ICC/alpha/EXIF/XMP/animation bit fields + reserved audit (F042); typed bit sets F043 | I R S B V | PARTIAL |
| W07 | F | VP8X canvas width/height | uint24 minus-one fields + 2^32 canvas audit (F042); editing F043 | I R S V | PARTIAL |
| W08 | A/P | VP8 frame tag | keyframe/version/show_frame; payload span-only (F042); F045 | I R S B | UNIMPLEMENTED |
| W09 | F | VP8 keyframe dims/scale | 14-bit + scale fields; F045 | I R S | UNIMPLEMENTED |
| W10 | I | VP8 partition sizes | bool-coded partitions; F045 | I R S | UNIMPLEMENTED |
| W11 | G | VP8 quant/filter/segment fields | header params; F045 | I R S | UNIMPLEMENTED |
| W12 | I | VP8 coefficient payload | opaque raw ops; F045 | I R S T | UNIMPLEMENTED |
| W13 | A | VP8L signature 0x2F | payload span-only (F042); F044 | I R S | UNIMPLEMENTED |
| W14 | F | VP8L 14-bit width/height | minus-one encoding; F044 | I R S V | UNIMPLEMENTED |
| W15 | P | VP8L alpha_is_used bit | F044 | I R S B | UNIMPLEMENTED |
| W16 | G | VP8L transform list | predictor/cross-color/subtract-green/color-indexing; F044 | I R S N D O | UNIMPLEMENTED |
| W17 | H | VP8L Huffman meta/prefix codes | code-length tables, meta-code selection; F044 | I R S | UNIMPLEMENTED |
| W18 | H | VP8L color cache params | cache bits; F044 | I R S | UNIMPLEMENTED |
| W19 | I | VP8L LZ77 stream | length/distance prefix-coded spans; F044 | I R S T | UNIMPLEMENTED |
| W20 | J | ALPH chunk | preprocessing/filtering/compression bit fields + reserved audit + opaque data child (F042); edits F043; alpha payload decode F046 | I R S | PARTIAL |
| W21 | M | ANIM chunk | background_color/loop_count fields (F042); edits + N/D F043 | I R S N D | PARTIAL |
| W22 | M | ANMF frame fields | full 16-byte header: x/y (2-px units), minus-one dims, duration, blending/disposal bits + reserved audit (F042); edits F043; frame-sequence ops F047 | I R S N D U O | PARTIAL |
| W23 | M/I | ANMF per-frame payload | frame data walked as nested padded chunks, one level (F042); raw T via core; bitstream access F044/F045 | I R S T | PARTIAL |
| W24 | N/K | ICCP chunk | chunk identified + payload span verbatim (F042); typed body via F053 (F047) | I R S N D | PARTIAL |
| W25 | N | EXIF chunk | chunk identified + payload span verbatim (F042); typed body via F052 (F047) | I R S N D | PARTIAL |
| W26 | N | XMP chunk | chunk identified + payload span verbatim (F042); typed body via F054 (F047) | I R S N D | PARTIAL |
| W27 | B | Pad byte | pad field + missing/non-zero audits, verbatim (F042); byte S via raw engine; pad insert/remove on resize F043 | I R S | IMPLEMENTED |
| W28 | J | Pixel samples | tolerant VP8L decode; VP8 oracle initially (F046) | I R S | UNIMPLEMENTED |
| W29 | M | Frame ops + compositing | add/remove/reorder; preview (F047) | N D U O | UNIMPLEMENTED |
| W30 | U | Malformed variants | every truncation cut, garbage, wrong magic/form, non-printable FourCC, oversize declarations, reserved bits → issues + verbatim (F042) | I V | IMPLEMENTED |
| W31 | B | Round-trip fixtures | lossy/lossless/extended/animated; byte-identical incl. every truncation cut (F042) | X | IMPLEMENTED |
