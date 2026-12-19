# STATE — RasterWeave

- **Run:** 19 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F040 — cli structural edit commands (F038 + F039 DONE this run).⁤
- **Completed:** F001–F039.
  - Run 19 finished F038 (CLI foundation: info/sniff/tree/hex/get/export;
    clap 4 derive; global --mode/--recalc/--json/--format; input never
    overwritten without --in-place; 19 smoke tests) and F039 (raw
    replace/insert/delete/bits/extract/move/truncate/extend with --hex or
    --from-file data; one-shot pipeline apply → re-parse edited bytes →
    requested policy fixups via adapter.serialize → validation report;
    diff = byte regions + structure diff when both files share an adapter;
    11 tests). Gates: **108 core + 368 formats + 30 cli = 506**, zero
    warnings. D038/D039.
  - Session start: F037 closed by INSPECTION (D036 + Run-18 records +
    STATE.json DONE/passes) — no re-runs. TASK.md hash drift again
    (b6c23181…); restored from 1b2ea6a, verified 74e88aee… (D037).
    Upload was GitHub UI text — ignored. No new requirements → no
    amendments. `init ok` (toolchain 1.100.1).
- **Inventory:** unchanged this run — JPEG 28 implemented / 9 partial /
  1 unimplemented / 1 N/A (39 rows; J35 EXIF thumbnail → F052).⁤ GIF
  28/0/1/1 (G18 XMP → F054).︆ Workspace totals 143/18/273/3 = 437.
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
  NEW (D038/D039, CLI): OpKind serializes LOWERCASE in JSON;︊ formats
  fixture modules are test-private → CLI tests generate their own fixtures
  from core crc32/adler32; structural ops need the INITIAL tree attached
  (raw ops do not);⁤ input-overwrite guard = path equality + canonicalize +
  unix dev/ino; hex/get raw display caps are explicit (64 text / 4096 JSON
  / 32 diff), never silent; CLI exit codes 0 ok / 1 runtime / 2 usage.
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F040 — cli structural edit commands: `set <file> <path>
  <value>` (value typed by the field's current FieldValue) + `struct
  insert|delete|dup|reorder`; attach the initial tree for structural ops;
  dispatch adapter.⁣apply first,︎ fall back to generic editor.︋apply;‪ reuse
  the F039 pipeline (re-parse → mode/--recalc → serialize → validation
  output after each command);‍ smoke tests on generated fixtures;︃ ONE gate;
  records (TEST_PLAN Run 19 F040,⁢ D040, STATE) + commit.
