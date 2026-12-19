# STATE — RasterWeave

- **Run:** 22 (complete). **Next run:** 23, start at F044.
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** F044 — webp VP8L bitstream structural access.
- **Completed:** F001–F043 (43 of 89 features).
  - Run 22 finished F043 (webp container field editing): `webp/fields.rs` +
    `webp/policy.rs` were already written in Run 21 before its cutoff and
    verified ONCE this run (27/27 targeted webp tests, no rewrite). ONE real
    defect found by CLI smoke and fixed: container structural edits left the
    declared RIFF size stale, and because that size BOUNDS the next parse the
    edited tail was truncated into `trailing` (Preserve produced a corrupt
    file). Fix: `size_fixups` rebuilds every enclosing `chunk_size` + the RIFF
    body size from PRE-edit spans in the SAME transaction as the structural
    op; payload resizes add the RIFF fixup when the chunk's total length
    changes. Preserve only; Structural/Raw keep stale sizes (D021). 4 new
    tests; gate **108 core + 399 formats + 54 cli = 561**, zero warnings.
    D046. CLI smoke CONFIRMED: typed uint24 set changes exactly 1 byte;
    insert/delete of top-level and nested chunks keep sizes consistent.
  - Session start: TASK.md drift AGAIN (b6c23181…; HEAD b77db80 "run 21"
    carried the drifted copy — the Run-21 restoration did not survive the
    squash/push) → restored from 2bc44d8 (run 17, newest clean), verified
    74e88aee… (D045). Upload was GitHub UI boilerplate — ignored, no
    amendments. `init ok` (toolchain 1.100.1).
- **Inventory:** webp shard now 14 implemented / 3 partial / 14 unimplemented
  / 0 N/A (31 rows; container-level W01–W07/W20–W23/W27/W30/W31 implemented,
  metadata bodies W24–W26 partial, bitstreams W08–W19 → F044/F045, pixels
  W28 → F046, frame ops W29 → F047). JPEG 28/9/1/1 (39), GIF 28/0/1/1 (30),
  PNG 55/2/1/0 (58), BMP 26/0/0/1 (27) unchanged. Workspace totals
  157/21/256/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP — expansion factors not compared with
  frame geometry; J22 DAC — whole-table insert/delete pending; J31 arithmetic
  decode — named Unsupported (F036); J08/J09/J12 metadata bodies opaque by
  design (F052/F054). WebP partials: W24/W25/W26 (ICCP/EXIF/XMP bodies → F047).
- **Gotchas:** BitReader's window is RIGHT-aligned — fill appends
  (`acc=(acc<<8)|b`), align drops the TOP `nbits%8` bits (D034); it is
  MSB-first, so VP8L (LSB-first) needs its own reader. zune-jpeg
  (oracle-jpeg) needs `std::io::Cursor`; lock = 0.5.17; default output RGB.
  Editor::new defaults to Raw — Preserve guards only after
  `set_mode(Preserve)` (which RESETS the PolicySet — apply --recalc overrides
  AFTER it); the tree is stale after byte edits → `resync_tree` (D015) or
  re-parse (CLI pipeline, D039). Segment length field is always
  `payload.start - 2`. DQT `quant_table` children carry `precision`, not
  `table_class` → use `quant_table_ids()`. 1-component SOS layout
  `FF DA 00 08 | count sel tables | ss se ahal`. Arithmetic scans need DAC
  class 0 *and* class 1. First pass Al=0 can't be refined.
  `validate_scan_script` gates edits, not `parse_jpeg`. MCU geometry:
  4:2:0 MCU covers 16×16 px. D036: `ValidityMode` import path is
  `rasterweave_core::validation`; pixels FDCT shares `decode::idct_basis`;
  reencode must generate MCU PADDING blocks; full-res decode = generous
  PreviewLimits + dimension check (never silently downscaled);
  `Huff::build`, `color_transform`, `Transform`,
  `coefficients::{comp_grid,expected_blocks,encode_scan}` are pub(crate).
  D038/D039 (CLI): OpKind serializes LOWERCASE in JSON; formats fixture
  modules are test-private → CLI tests generate their own fixtures from core
  crc32/adler32; structural ops need the INITIAL tree attached (raw ops do
  not); input-overwrite guard = path equality + canonicalize + unix dev/ino;
  hex/get raw display caps are explicit (64 text / 4096 JSON / 32 diff),
  never silent; CLI exit codes 0 ok / 1 runtime / 2 usage. D041 (F040):
  adapter-lowered sets (PNG Latin-1, BMP bfType text) report kind "replace";
  byte-field values that are all-hex read as hex ("BA" = 0xBA — text: forces
  text); Set.value allows hyphen values; PNG struct insert --index counts
  root children (child 0 = signature, chunk k at k+1); `struct insert` writes
  raw node bytes VERBATIM (PNG precedent — supply FourCC+size+payload+pad
  yourself); validate exits 0 even when Errors are found (reporting =
  success). D042 (F041): sessions record the EDIT-LOG state — export fixups
  are not log ops, so session.modified is the pre-fixup materialization;
  replay/export read bytes WITHOUT detection (read_limited); compare byte
  diff needs originals; preview PNG = cli-local png_out.rs stored-zlib
  encoder. D044 (F042 webp): sniff needs RIFF + WEBP form (12 bytes);
  "VP8 " / "XMP " FourCCs INCLUDE trailing spaces; ANMF frame data is walked
  as nested padded chunks ONE level (paths like webp/ANMF[0]/VP8L[0]); VP8X/
  ANMF dims are uint24 MINUS-ONE; serialize = pure materialization;
  preview named-unavailable until F046; CLI raw replace takes FLAGS.
  D046 (F043 webp): the declared RIFF size BOUNDS the parse, so dependent
  sizes must be rebuilt IN-TRANSACTION on structural edits and payload
  resizes (`fields::size_fixups` + `apply_structural`) — an export-time-only
  fixup is too late and truncates the edit; Preserve keeps sizes consistent,
  Structural/Raw keep them stale and keep the pre-edit tree; typed uint24
  and 1-byte bit fields need NO adapter lowering (the generic encoder honors
  the span width); payload-Bytes lowering takes a NODE target
  (`webp/VP8L[0]/data`), the CLI `set` still needs a FIELD path.
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F044 — webp VP8L bitstream structural access: new
  `webp/vp8l.rs` with an LSB-first bit reader over the VP8L payload
  (signature 0x2F + version, 14-bit dims minus one, alpha_is_used, transform
  list incl. each transform's bits, color-cache params, the five prefix codes
  of the Huffman group, LZ77 stream span stays opaque), issues not repairs,
  safe field edits only (dims/alpha/version), fixture + truncation tests, ONE
  gate, records D047 + TEST_PLAN Run 23 + FORMAT_MATRIX + INVENTORY/webp.md
  W13–W19 + STATE, commit. Full text in STATE.json `next_action`.
