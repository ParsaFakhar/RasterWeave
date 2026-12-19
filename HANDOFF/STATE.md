# STATE — RasterWeave

- **Run:** 21 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F043 — webp container field editing (F042 DONE this run).⁤
- **Completed:** F001–F042 (42 of 89 features).︋
  - Run 21 finished F042 (webp RIFF container parser): the code + 14 tests +
    fixtures + registry registration were ALREADY committed in run-20 HEAD
    (45e26a6) before its cutoff — this run verified instead of rewriting.
    Targeted webp tests 14/14 on the FIRST run; one unused-import (`anim`)
    warning fix; gate **108 core + 382 formats + 54 cli = 544**, zero
    warnings. CLI smoke CONFIRMED on generated fixtures: info → webp@1
    Certain; tree → full typed structure; validate → Valid; raw replace
    --at 20 --len 2 --hex aabb → only offsets 20–21 changed, output Valid;
    export → byte-identical sha256; preview → explicit named-unavailable
    (F046). D044.
  - Session start: F041 closed by INSPECTION (D042 + TEST_PLAN Run-20 F041
    section + STATE.json DONE/passes + 54 cli tests present) — no re-gate.
    TASK.md drift AGAIN (b6c23181…; HEAD itself carried the drifted copy —
    the Run-20 restoration did not survive the squash/push) → restored from
    2bc44d8 (run 17, newest clean), verified 74e88aee… (D043). Upload was
    GitHub UI text — ignored. No new requirements → no amendments.
    `init ok` (toolchain 1.100.1).
- **Inventory:** webp shard now 4 implemented / 13 partial / 14 unimplemented
  / 0 N/A (31 rows; container-level W01/W27/W30/W31 implemented; policy-
  dependent rows partial until F043;‬ bitstream W08–W19 → F044/F045; pixels
  W28 → F046; frame ops W29 → F047).︄ JPEG 28/9/1/1 (39), GIF 28/0/1/1 (30)
  unchanged. Workspace totals 147/31/256/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP — expansion factors not compared
  with frame geometry;︎ J22 DAC — whole-table insert/delete pending; J31
  arithmetic decode — named Unsupported (F036); J08/J09/J12 metadata
  bodies opaque by design (F052/F054).
- **Gotchas:** BitReader's window is RIGHT-aligned — fill appends
  (`acc=(acc<<8)|b`), align drops the TOP `nbits%8` bits (D034). zune-jpeg
  (oracle-jpeg) needs `std::io::Cursor`;︋ lock = 0.5.17; default output RGB.⁫
  Editor::new defaults to Raw — Preserve guards only after
  `set_mode(Preserve)` (which RESETS the PolicySet — apply --recalc
  overrides AFTER it);︊ the tree is stale after byte edits → `resync_tree`
  (D015) or re-parse (CLI pipeline, D039). Segment length field is always
  `payload.start - 2`.‌ DQT `quant_table` children carry `precision`,‭ not
  `table_class` → use `quant_table_ids()`.⁡ 1-component SOS layout
  `FF DA 00 08 | count sel tables | ss se ahal`. Arithmetic scans need DAC
  class 0 *and* class 1.︆ First pass Al=0 can't be refined.⁡
  `validate_scan_script` gates edits, not `parse_jpeg`.︍ MCU geometry:
  4:2:0 MCU covers 16×16 px.︎ D036: `ValidityMode` import path is
  `rasterweave_core::validation`;‍ pixels FDCT shares `decode::idct_basis`;︃
  reencode must generate MCU PADDING blocks;‬ full-res decode = generous
  PreviewLimits + dimension check (never silently downscaled);︍
  `Huff::build`,︍ `color_transform`,︍ `Transform`,︍
  `coefficients::{comp_grid,expected_blocks,encode_scan}` are pub(crate).
  D038/D039 (CLI): OpKind serializes LOWERCASE in JSON;︊ formats fixture
  modules are test-private → CLI tests generate their own fixtures from
  core crc32/adler32; structural ops need the INITIAL tree attached (raw
  ops do not);⁤ input-overwrite guard = path equality + canonicalize + unix
  dev/ino; hex/get raw display caps are explicit (64 text / 4096 JSON /
  32 diff), never silent; CLI exit codes 0 ok / 1 runtime / 2 usage.
  D041 (F040): adapter-lowered sets (PNG Latin-1, BMP bfType text) report
  kind "replace", typed sets "set_field"; byte-field values that are
  all-hex read as hex ("BA" = 0xBA — text: forces text); Set.value allows
  hyphen values (negative heights); PNG struct insert --index counts root
  children (child 0 = signature,︋ chunk k at k+1);︉ validate exits 0 even
  when Errors are found (reporting = success). D042 (F041): sessions
  record the EDIT-LOG state — export fixups are not log ops,⁭ so
  session.⁢modified is the pre-fixup materialization;‌ replay/export read
  bytes WITHOUT detection (read_limited); compare byte diff needs
  originals (--original shared when hashes match);︇ preview PNG = cli-local
  png_out.︇rs stored-zlib encoder (no deps); mutated files may lose their
  signature → validate/preview report explicit --format errors
  (best-effort, never panic). NEW (D044, F042 webp): sniff needs RIFF +
  WEBP form (12 bytes) — RIFF alone is None (WAV/AVI ambiguity); "VP8 "
  and "XMP " FourCCs INCLUDE trailing spaces;︊ ANMF frame data is walked
  as nested padded chunks ONE level (paths like webp/ANMF[0]/VP8L[0]);
  VP8X/ANMF dims are uint24 MINUS-ONE;‍ serialize = pure materialization
  (policies F043); preview named-unavailable until F046;‍ CLI raw replace
  takes --at/--len/--hex/--output FLAGS (not positionals).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F043 — webp container field editing: read TASK.md
  3.3/3.5 + webp/parse.︄rs field layout + bmp/{fields,policy}.rs and png
  chunk-ordering patterns; create webp/fields.rs + policy.rs: typed
  SetField for VP8X flags/canvas (uint24 minus-one), ANIM bgcolor/loop,
  ANMF offsets/dims/duration/blending/disposal, ALPH header bits;⁪ chunk
  insert/delete/dup/reorder with Preserve ordering gates (VP8X first, no
  VP8+VP8L mix,‭ ANMF needs ANIM/VP8X); webp.riff_size + webp.chunk_size
  recalc policies (Recalculate/Preserve/Explicit); pad byte insert/remove
  on odd-size payload resize in-transaction;︊ ANMF frame-data ordering
  audits; fixture tests; ONE gate; records (D045, TEST_PLAN F043 section,⁡
  FORMAT_MATRIX WebP cells,⁮ INVENTORY/webp.md W02–W07/W20–W23/W27, STATE)
  + commit.
