# INVENTORY — WebP (RIFF container, VP8/VP8L, animation)

Code: `crates/rasterweave-formats/src/webp/{parse,vp8,vp8l,fields,policy,fixture}.rs`
(F042–F045 done; decode F046, animation/metadata F047).
Spec: WebP RIFF container (S14), lossless bitstream (S15), VP8 RFC 6386 (S16).
Ops legend: see core.md.

Status at Run 21 (2026-12-20): F042 landed — total lossless RIFF container
parse: RIFF header + declared-size audits (odd / <4 / past-EOF), padded chunk
walk (FourCC printability, u32 LE size,⁪⁪⁪⁪⁪ odd-size pad incl.‭‭‭‭‭ missing/non-zero
audits), VP8X feature bits + uint24 minus-one canvas,⁯⁯⁯⁯⁯ ANIM bgcolor/loop,
ANMF 16-byte frame header + frame data walked as nested padded chunks (one
level), ALPH header bits,⁪⁪⁪⁪⁪ unknown chunks verbatim + unknown flag,‍‍‍‍‍ trailing
and truncated remainders verbatim,⁫⁫⁫⁫⁫ ordering/reserved-bit audits as issues
(never repair). `serialize(parse(b)) == b` over lossy/lossless/extended/
animated fixtures, EVERY truncation cut 0.︂︂︂︂︂.︂︂︂︂︂=len, and deterministic garbage
(14 tests). serialize = pure materialization;﻿﻿﻿﻿﻿ recalc policies + Preserve
ordering gates land F043.⁬⁬⁬⁬⁬ CLI smoke CONFIRMED: info/tree/validate/raw
replace/export byte-identical; preview reports named-unavailable until F046.‍‍‍‍‍
VP8/VP8L bitstream payloads stay span-only until F044/F045.

Status at Run 22 (2026-12-20, F043): container field editing landed —
`webp/fields.rs` (Preserve ordering gates for chunk insert/delete/dup/reorder,
chunk helpers, payload-resize lowering) and `webp/policy.rs`
(`webp.riff_size` / `webp.chunk_size`,︆︆︆︆ Recalculate/Preserve/Explicit, export
copy only per D021).⁬⁬⁬⁬ Typed `SetField` covers every container field through the
generic engine: the integer encoder honors the span width,︄︄︄︄ so uint24 minus-one
fields and 1-byte bit fields need no adapter lowering.‬‬‬‬ Payload resize on a
chunk `data` node rebuilds `chunk_size` and inserts/removes the parity pad in
ONE transaction; container structural edits additionally rebuild the RIFF body
size (D046: the declared size bounds the next parse,⁮⁮⁮⁮ so a stale smaller value
would truncate the edited bytes).​​​​ 17 fields tests + 14 parse tests = 31 webp;⁫⁫⁫⁫
ANMF frame-data ordering audits reported as issues (never repaired).

Status at Run 24 (2026-12-20, F044): VP8L bitstream structural access landed —
new `webp/vp8l.rs` (own LSB-first reader;︄︄︄︄ core BitReader is MSB-first,‌‌‌‌ D034):
total payload walk (40-bit header, transform list + nested entropy images with
pixel/alloc budgets, color cache, meta-prefix groups, five Huffman prefix codes
per group, opaque lz77 tail span + start_bit), issues never repair.︊︊︊︊ Byte-rounded
spans overlap the whole-payload `data` sibling (legal per check_integrity).
Typed Preserve edits: dims (adapter lowering — the generic Bits encoder is
single-byte only), alpha_is_used, version; signature locked 0x2F / version 0,
transform/Huffman/cache read-only; lz77 tail resize merges the shared first
byte via a masked Bits op and refuses empty-tail removal (D047). 9 vp8l +
5 fields tests = 14 new (45 webp); gate 108 core + 413 formats + 54 cli = 575,⁫⁫⁫⁫
zero warnings. CLI smoke: tree shows the bitstream structure;⁠⁠⁠⁠ set
width_minus_one touches exactly 1 byte,︂︂︂︂ Valid.

Status at Run 26 (2026-12-20, F045): VP8 lossy bitstream structural access
landed — new `webp/vp8.rs` (RFC 6386 §20.‍2 reference bool decoder): raw frame
tag, keyframe start code + 14-bit dims/scale, bool-coded header interpreted up
to refresh_entropy_probs / inter reference flags (STOPS before token_prob_update
→ F046), partition-size table + partition[0..n] spans with opaque data children;⁪⁪
issues webp.vp8.* never repair. LAYOUT CORRECTION (D050): the n−1 uint24 LE size
table sits right AFTER partition 0 (RFC 6386 §3/§9.⁡5 + libwebp ParsePartitions,‪‪
S34), not at its end as run 25 designed;‍‍ n = 1<<log2 coefficient partitions
partition[1..=n], last = remainder. Fixture BoolWriter fixed (LEFT-aligned
fraction + shl1 renorm). Typed Preserve edits: dims + first_partition_size via
adapter-lowered RMW (scale &0xC000 / tag &0x1F kept), version/show/scales/
partition sizes generic; frame_type + start code locked; bool-coded header
fields refused in ALL modes (J31 precedent); partition payload resize rebuilds
chunk_size + RIFF (ancestor-walking payload_edit). 9 vp8 + 6 fields tests = 15
new (60 webp); gate 108 core + 428 formats + 54 cli = 590, zero warnings. CLI
smoke: tree shows the full VP8 structure; set width 3 touches exactly 1 byte,
Valid.

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| W01 | A | RIFF magic + "WEBP" fourcc | riff_header node + riff_magic/form fields + sniff ladder (F042); byte S via core raw engine | I R S | IMPLEMENTED |
| W02 | C | Declared RIFF file size | u32 LE field + odd/<4/past-EOF audits (F042); `webp.riff_size` policy (Recalculate/Preserve/Explicit) + in-transaction body-size rebuild on structural and payload edits (F043) | I R S L | IMPLEMENTED |
| W03 | B | Chunk walk | total padded walk + fourcc/chunk_size fields (F042); ordering audits reported + Preserve ordering gates on insert/delete/dup/reorder (F043) | I O | IMPLEMENTED |
| W04 | B | Unknown chunks | verbatim + unknown flag (F042); N/D/U/O through the adapter transaction (sizes rebuilt) with the same ordering gates (F043) | I R N D U O | IMPLEMENTED |
| W05 | C | Chunk size fields | u32 LE field + truncation audit (F042); `webp.chunk_size` policy + in-transaction rebuild for every enclosing chunk on structural edits and payload resizes, parity pad included (F043) | I R S L | IMPLEMENTED |
| W06 | P | VP8X feature flags | ICC/alpha/EXIF/XMP/animation bit fields + reserved audit (F042); typed bit sets through the generic encoder, width-honoring bit fields (F043) | I R S B V | IMPLEMENTED |
| W07 | F | VP8X canvas width/height | uint24 minus-one fields + 2^32 canvas audit (F042); typed uint24 edits (span-width encoder, out-of-range = explicit error) (F043) | I R S V | IMPLEMENTED |
| W08 | A/P | VP8 frame tag | frame_type/version/show_frame Bits fields + first_partition_size (19-bit, adapter-lowered RMW keeps the low 5 tag bits); Preserve refuses frame_type (layout switch), version ≤ 3 (F045) | I R S B | IMPLEMENTED |
| W09 | F | VP8 keyframe dims/scale | width/height 14-bit LE + horizontal/vertical_scale; dims adapter-lowered 2-byte RMW keeps scale (&0xC000), ≥1 in Preserve; start code locked 9D 01 2A; scales/show_frame generic Bits (F045) | I R S V | IMPLEMENTED |
| W10 | I | VP8 partition sizes | n−1 raw uint24 LE fields right AFTER partition 0 (RFC 6386 §3/§9.5 + libwebp ParsePartitions; D050 layout correction); partition[1..=n] coefficient nodes, last = remainder; typed uint24 sets via the generic encoder (F045) | I R S | IMPLEMENTED |
| W11 | G | VP8 quant/filter/segment fields | bool-coded frame header interpreted up to refresh_entropy_probs / inter reference flags (stops before token_prob_update → F046); byte-rounded approximate spans; read-only interpretations — typed SetField refused in ALL modes (no byte-addressable encoding, J31 precedent) (F045) | I R | IMPLEMENTED |
| W12 | I | VP8 coefficient payload | opaque partition[i]/data spans; raw ops in all modes; Preserve payload resize rebuilds chunk_size + RIFF via the ancestor-walking payload_edit (F045); decode F046 | I R S T | IMPLEMENTED |
| W13 | A | VP8L signature 0x2F | typed U8 field + signature audit (≠0x2F stops the walk, payload stays opaque); Preserve locks 0x2F (F044) | I R S | IMPLEMENTED |
| W14 | F | VP8L 14-bit width/height | minus-one fields; typed sets adapter-lowered to read-modify-write of the touched header bytes (generic Bits encoder is single-byte only) (F044) | I R S V | IMPLEMENTED |
| W15 | P | VP8L alpha_is_used bit | typed bit set via the generic single-byte encoder (F044) | I R S B | IMPLEMENTED |
| W16 | G | VP8L transform list | full walk: predictor/cross-color (size_bits + nested entropy image), subtract-green, color-indexing (palette + width packing for later transforms); once-per-type/max-4 audits; read-only interpretation in Preserve — rewriting not structurally safe yet (F044); raw bytes via core | I R | IMPLEMENTED |
| W17 | H | VP8L Huffman meta/prefix codes | simple + normal code-length trees per group (five codes), code-length tables as Bytes fields, meta-prefix num_groups = max(red<<8|green)+1, Kraft/duplicate-symbol audits; read-only in Preserve (F044) | I R | IMPLEMENTED |
| W18 | H | VP8L color cache params | cache flag + bits fields, valid 1..=11 audit; read-only in Preserve (F044) | I R | IMPLEMENTED |
| W19 | I | VP8L LZ77 stream | opaque byte-rounded span + start_bit field; tail resize via payload lowering with shared-first-byte Bits merge in Preserve (empty-tail removal refused); decoding F046 (F044) | I R S T | IMPLEMENTED |
| W20 | J | ALPH chunk | preprocessing/filtering/compression bit fields + reserved audit + opaque data child (F042); typed bit edits + payload replace keeping the 1-byte header (F043); alpha payload decode F046 | I R S | IMPLEMENTED |
| W21 | M | ANIM chunk | background_color/loop_count fields (F042); typed edits + N/D with ordering gates and size maintenance (F043) | I R S N D | IMPLEMENTED |
| W22 | M | ANMF frame fields | full 16-byte header: x/y (2-px units), minus-one dims, duration, blending/disposal bits + reserved audit (F042); typed edits + U/O/D with enclosing-size rebuild (F043); frame-sequence ops F047 | I R S N D U O | IMPLEMENTED |
| W23 | M/I | ANMF per-frame payload | frame data walked as nested padded chunks, one level (F042); nested chunk insert/delete/dup/reorder and payload resizes propagate to the enclosing ANMF `chunk_size` + RIFF size in one transaction (F043); VP8L bitstream structure F044; VP8 F045 | I R S T | IMPLEMENTED |
| W24 | N/K | ICCP chunk | chunk identified + payload span verbatim (F042); typed body via F053 (F047) | I R S N D | PARTIAL |
| W25 | N | EXIF chunk | chunk identified + payload span verbatim (F042); typed body via F052 (F047) | I R S N D | PARTIAL |
| W26 | N | XMP chunk | chunk identified + payload span verbatim (F042); typed body via F054 (F047) | I R S N D | PARTIAL |
| W27 | B | Pad byte | pad field + missing/non-zero audits, verbatim (F042); byte S via raw engine; pad insert/remove on resize F043 | I R S | IMPLEMENTED |
| W28 | J | Pixel samples | tolerant VP8L decode; VP8 oracle initially (F046) | I R S | UNIMPLEMENTED |
| W29 | M | Frame ops + compositing | add/remove/reorder; preview (F047) | N D U O | UNIMPLEMENTED |
| W30 | U | Malformed variants | every truncation cut, garbage, wrong magic/form, non-printable FourCC, oversize declarations, reserved bits → issues + verbatim (F042) | I V | IMPLEMENTED |
| W31 | B | Round-trip fixtures | lossy/lossless/extended/animated; byte-identical incl. every truncation cut (F042) | X | IMPLEMENTED |
