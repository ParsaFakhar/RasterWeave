# STATE — RasterWeave

- **Run:** 24 (complete). **Next run:** 25, start at F045.︎︎
- **Phase:** IMPLEMENTATION (Run 1 closed;︃︃ F001 DONE).
- **Current feature:** F045 — webp VP8 lossy bitstream header access.⁪⁪
- **Completed:** F001–F044 (44 of 89 features).︋︋
  - Run 24 finished F044 (VP8L bitstream structural access).⁭⁭ The code was
    written in Run 23 (usage-limit cutoff at 38/45 targeted); this run applied
    LAST_RUN §3 fixes 1–6 blind (python count-asserted edits) and fix 7 after
    ONE confirming single-test run: the wholesale lz77 span replacement
    clobbered the prologue's last 5 bits in the shared byte
    (webp.vp8l.symbol_range). Chosen fix (a): Preserve `payload_edit` merges
    the shared first byte via a masked core `Bits` op and refuses empty-tail
    removal; Structural/Raw keep wholesale replacement (D047). Targeted webp
    **45/45**; gate **108 core + 413 formats + 54 cli = 575**, zero warnings.
    CLI smoke CONFIRMED: `tree` shows the full VP8L structure (header +
    huffman[0] five-code group); `set webp/VP8L[0]/width_minus_one 3 --mode
    preserve` changed exactly 1 byte (offset 21), Valid.
  - Session start: clean continuation — HEAD 13766ae "run 23" (user squash)
    carried all F044 code; TASK.md hash CLEAN (74e88aee…, no drift this run);
    upload was GitHub UI boilerplate — ignored, no amendments. `init ok`
    (toolchain 1.100.1).
- **Inventory:** webp shard now 21 implemented / 3 partial / 7 unimplemented
  / 0 N/A (31 rows; W13–W19 implemented this run — W16/W17/W18 read-only
  interpretations in Preserve,‭‭ W19 opaque lz77 span + start_bit with resize
  lowering; decode F046). JPEG 28/9/1/1 (39), GIF 28/0/1/1 (30), PNG
  55/2/1/0 (58), BMP 26/0/0/1 (27) unchanged. Workspace totals
  164/21/249/3 = 437.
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
  ANMF dims are uint24 MINUS-ONE;‍‍ serialize = pure materialization;﻿﻿
  preview named-unavailable until F046;‍‍ CLI raw replace takes FLAGS.⁡⁡
  D046 (F043 webp): the declared RIFF size BOUNDS the parse,‌‌ so dependent
  sizes must be rebuilt IN-TRANSACTION on structural edits and payload
  resizes (`fields::size_fixups` + `apply_structural`) — an export-time-only
  fixup is too late and truncates the edit;︈︈ Preserve keeps sizes consistent,⁭⁭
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

- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F045 — webp VP8 lossy bitstream header access: new
  `webp/vp8.rs` — frame tag (keyframe/version/show_frame), keyframe header
  dims/scale, partition sizes, quant/filter/segment fields; the bool-coded
  coefficient payload stays an opaque span;︎︎ issues webp.vp8.* never repair;
  typed Preserve field edits (cross-byte fields need adapter lowering — the
  generic Bits encoder is single-byte only),︆︆ raw payload ops;‍‍ extend the
  vp8_data() fixture to a real keyframe header, truncation cuts
  byte-preserving; targeted webp then ONE gate; records D048 + TEST_PLAN
  Run 25 + FORMAT_MATRIX + INVENTORY W08–W12 + STATE; commit. Verify the
  header layout against RFC 6386 (S16, already in SOURCES — do not re-fetch).
  Planning note: quant/filter/segment fields live INSIDE the bool-coded first
  partition (RFC 6386 frame header) — expect to need a VP8 bool decoder; frame
  tag / start code / dims / partition sizes are raw byte fields (verify S16).
  Full text in STATE.json `next_action`.
