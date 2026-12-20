# STATE — RasterWeave

- **Run:** 26 (complete). **Next run:** 27, start at F046.︎︎
- **Phase:** IMPLEMENTATION (Run 1 closed;︃︃ F001 DONE).
- **Current feature:** F046 — webp lenient decode + pixel editing.‍‍
- **Completed:** F001–F045 (45 of 89 features).︋︋
  - Run 26 finished F045 (VP8 lossy bitstream structural access;⁭⁭ code written
    Run 25). Applied LAST_RUN §3 BoolWriter fix blind → 17/18; the remaining
    failure exposed a REAL partition-layout bug: run 25 put the n−1 uint24
    size table at the END of partition 0 and double-counted the last
    partition (avail − sum of ALL stored sizes → 0 bytes). RFC 6386 §3/§9.5 +
    libwebp `ParsePartitions` (S34) prove the table sits right AFTER partition
    0 and n = 1<<log2 counts COEFFICIENT partitions (last = remainder).
    Corrected parser + fixture + multipart test (D050); partition[0] = header
    partition, partition[1..=n] = coefficient partitions; n=1 now exposes
    partition[1] (remainder). Then applied LAST_RUN §4 fields.rs surface:
    ALL-mode bool-field refusal (J31 precedent), Preserve vp8_field_gate
    (frame_type/start_code locked, version ≤ 3, dims ≥ 1), dims +
    first_partition_size RMW lowering (scale &0xC000 / tag &0x1F kept),
    payload_edit ancestor walk to nearest chunk_size(len 4),
    preserve_min_payload(&Node) ("VP8 " keyframe 10 / inter 3). Targeted webp
    **60/60**; gate **108 core + 428 formats + 54 cli = 590**, zero warnings.
    CLI smoke CONFIRMED: `tree` shows the full VP8 structure (frame tag,
    start code, dims/scales, partition[0]/header bool fields, partition[1],
    whole-payload data); `set 'webp/VP8 [0]/width' 3 --mode preserve` changed
    exactly 1 byte (offset 26, inside the 2-byte RMW span), Valid.
  - Session start: TASK.︂md drift RECURRED (16th watermark, b6c23181… vs
    recorded 74e88aee…; HEAD aa0bbfb "run 25" carried the drifted copy) —
    restored verbatim from dc25416 (run 22), hash verified (D049). Upload was
    GitHub UI boilerplate — ignored, no amendments. `init ok` (toolchain
    1.100.1).
- **Inventory:** webp shard now 26 implemented / 3 partial / 2 unimplemented
  / 0 N/A (31 rows; W08–W12 implemented this run — W11 bool fields read-only
  interpretations, typed sets refused in ALL modes;‭‭ W12 opaque partition
  spans; decode W28 → F046,⁡⁡ frame ops W29 → F047).︄︄ JPEG 28/9/1/1 (39), GIF
  28/0/1/1 (30), PNG 55/2/1/0 (58), BMP 26/0/0/1 (27) unchanged. Workspace
  totals 169/21/244/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP — expansion factors not compared with
  frame geometry; J22 DAC — whole-table insert/delete pending; J31 arithmetic
  decode — named Unsupported (F036); J08/J09/J12 metadata bodies opaque by
  design (F052/F054). WebP partials: W24/W25/W26 (ICCP/EXIF/XMP bodies → F047).‌‌
- **Gotchas:** BitReader's window is RIGHT-aligned — fill appends
  (`acc=(acc<<8)|b`), align drops the TOP `nbits%8` bits (D034); it is
  MSB-first, so VP8L (LSB-first) needs its own reader.⁬⁬ zune-jpeg
  (oracle-jpeg) needs `std::io::Cursor`;︋︋ lock = 0.5.17; default output RGB.⁫⁫
  Editor::new defaults to Raw — Preserve guards only after
  `set_mode(Preserve)` (which RESETS the PolicySet — apply --recalc overrides
  AFTER it); the tree is stale after byte edits → `resync_tree` (D015) or
  re-parse (CLI pipeline, D039). Segment length field is always
  `payload.start - 2`.‌‌ DQT `quant_table` children carry `precision`,‭‭ not
  `table_class` → use `quant_table_ids()`.⁡⁡ 1-component SOS layout
  `FF DA 00 08 | count sel tables | ss se ahal`. Arithmetic scans need DAC
  class 0 *and* class 1.︆︆ First pass Al=0 can't be refined.⁡⁡
  `validate_scan_script` gates edits, not `parse_jpeg`.︍︍ MCU geometry:
  4:2:0 MCU covers 16×16 px.︎︎ D036: `ValidityMode` import path is
  `rasterweave_core::validation`;‍‍ pixels FDCT shares `decode::idct_basis`;︃︃
  reencode must generate MCU PADDING blocks;‬‬ full-res decode = generous
  PreviewLimits + dimension check (never silently downscaled);︍︍
  `Huff::build`,︍︍ `color_transform`,︍︍ `Transform`,︍︍
  `coefficients::{comp_grid,expected_blocks,encode_scan}` are pub(crate).
  D038/D039 (CLI): OpKind serializes LOWERCASE in JSON;︊︊ formats fixture
  modules are test-private → CLI tests generate their own fixtures from core
  crc32/adler32; structural ops need the INITIAL tree attached (raw ops do
  not); input-overwrite guard = path equality + canonicalize + unix dev/ino;
  hex/get raw display caps are explicit (64 text / 4096 JSON / 32 diff),
  never silent; CLI exit codes 0 ok / 1 runtime / 2 usage. D041 (F040):
  adapter-lowered sets (PNG Latin-1, BMP bfType text) report kind "replace";
  byte-field values that are all-hex read as hex ("BA" = 0xBA — text: forces
  text); Set.︆value allows hyphen values;‪‪ PNG struct insert --index counts
  root children (child 0 = signature,︋︋ chunk k at k+1);︉︉ `struct insert` writes
  raw node bytes VERBATIM (PNG precedent — supply FourCC+size+payload+pad
  yourself); validate exits 0 even when Errors are found (reporting =
  success). D042 (F041): sessions record the EDIT-LOG state — export fixups
  are not log ops,⁭⁭ so session.⁢modified is the pre-fixup materialization;‌‌
  replay/export read bytes WITHOUT detection (read_limited); compare byte
  diff needs originals;⁣⁣ preview PNG = cli-local png_out.rs stored-zlib
  encoder. D044 (F042 webp): sniff needs RIFF + WEBP form (12 bytes);
  "VP8 " / "XMP " FourCCs INCLUDE trailing spaces;︊︊ ANMF frame data is walked
  as nested padded chunks ONE level (paths like webp/ANMF[0]/VP8L[0]); VP8X/
  ANMF dims are uint24 MINUS-ONE;‍‍ serialize = pure materialization;﻿﻿ preview
  named-unavailable until F046;‍‍ CLI raw replace takes FLAGS.⁡⁡ D046 (F043
  webp): the declared RIFF size BOUNDS the parse,‌‌ so dependent sizes must be
  rebuilt IN-TRANSACTION on structural edits and payload resizes
  (`fields::size_fixups` + `apply_structural`) — an export-time-only fixup is
  too late and truncates the edit;︈︈ Preserve keeps sizes consistent,⁭⁭
  Structural/Raw keep them stale and keep the pre-edit tree;⁢⁢ typed uint24
  and 1-byte bit fields need NO adapter lowering (the generic encoder honors
  the span width);︄︄ payload-Bytes lowering takes a NODE target
  (`webp/VP8L[0]/data`),‌‌ the CLI `set` still needs a FIELD path.⁮⁮
  F044/D047 (webp VP8L): the generic Bits encoder is SINGLE-BYTE only
  (`encode_field_value` requires span.⁪len==1,︅ shift+width<=8) — cross-byte
  fields need adapter lowering (`vp8l_dims_edit`);⁯⁯ `TreeBuilder` has NO
  `node_mut` and its `tree` field is PRIVATE — add nodes AFTER walking their
  contents; vp8l.︆︆rs owns an LSB-first `LsbReader` (core BitReader is MSB-first
  D034); the lz77 span is byte-rounded and SHARES its first byte with the
  prologue when start_bit%8 != 0 — Preserve payload_edit merges it with a
  masked `Bits` op and refuses empty-tail removal;⁤⁤ the `edit_file` TOOL is
  UNRELIABLE in this sandbox (silent no-ops; once duplicated mod.​​rs's tail) —
  use python edits with `assert s.count(old)==1` + atomic rename and verify
  with grep; `cd project` PERSISTS within one bash call — always use
  `(cd project && …)` subshells, never pass cwd.⁯⁯
  F045/D050 (webp VP8): the partition-size table (n−1 × uint24 LE,︊︊
  n = 1<<log2 COEFFICIENT partitions) sits right AFTER partition 0, NOT at
  its end (RFC 6386 §3/§9.5 + libwebp ParsePartitions, S34); partition[0] =
  header partition, partition[1..=n] = coefficient partitions, last =
  remainder; n=1 exposes partition[1] covering the remainder. The fixture
  BoolWriter must LEFT-align low/2^(8+shifts) at finish and shift BOTH low
  and range on renorm (shl1, u16 math); BoolReader value is u32 and CAN
  exceed 2^16 — correct, do not "fix". Bool-coded header fields: typed
  SetField refused in ALL modes (no byte-addressable encoding); spans are
  byte-rounded approximations; the walk STOPS before token_prob_update
  (1056-entry coeff prob table → F046). vp8_dims_edit /
  vp8_first_part_size_edit are RMW lowerings (keep &0xC000 scale / &0x1F tag
  bits); payload_edit walks UP Structure ancestors to the nearest
  chunk_size(len 4) node; preserve_min_payload takes &Node ("VP8 " keyframe
  10 / inter 3 via frame_type raw==0). The simple lossy fixture is now 9
  nodes (was 4).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F046 — webp lenient decode + pixel editing: own tolerant
  VP8L decoder first (inverse transforms + prefix codes; vp8l.rs already
  parses the structure — new webp/decode.rs; LZ77 distance validity, color
  cache, meta groups are decode concerns); VP8 lossy via image-webp 0.2.5
  oracle initially (non-default feature, oracle-jpeg precedent) with the
  limitation recorded; ALPH alpha combine; pixel edits + explicit re-encode
  path. Read TASK.md decode/preview sections + ARCHITECTURE.md decoder
  strategy + png/jpeg decode.rs precedent + FORMAT_MATRIX decode cells first;
  set IN_PROGRESS + checkpoint commit, then implement. Full text in
  STATE.json `next_action`.
