# STATE — RasterWeave

- **Run:** 20 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F042 — webp RIFF container parser (F040 + F041 DONE this run).⁤
- **Completed:** F001–F041 (41 of 89 features).︋
  - Run 20 finished F040 (CLI structural editing: set/struct/validate;
    code+tests written in Run 19, verified here with ONE fix cycle — clap
    negative values, lowered-kind expectations, "BA"-is-hex, PNG
    signature-child index; gate 517) and F041 (CLI session/mutate/preview:
    mutate --seed with 7 strategies + --session capture; session
    save|replay|export|import|compare with hash-verified replay; preview →
    cli-local stored-zlib RGBA PNG writer; 13 tests, e2e used the max 2 fix
    cycles — mutated signatures make validate/preview report explicit
    unknown-format errors). Final gate: **108 core + 368 formats + 54 cli
    = 530**, zero warnings. D041/D042.
  - Session start: F039 closed by INSPECTION (D039 + Run-19 records +
    STATE.json DONE/passes). TASK.md drift again (b6c23181…); HEAD itself
    carried the drifted copy → restored from 1b2ea6a, verified 74e88aee…
    (D040). Upload was GitHub UI text — ignored. No new requirements → no
    amendments. `init ok` (toolchain 1.100.1).
- **Inventory:** unchanged this run — JPEG 28 implemented / 9 partial /
  1 unimplemented / 1 N/A (39 rows; J35 EXIF thumbnail → F052).⁤⁤ GIF
  28/0/1/1 (G18 XMP → F054).︆︆ Workspace totals 143/18/273/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP — expansion factors not compared
  with frame geometry;︎︎ J22 DAC — whole-table insert/delete pending; J31
  arithmetic decode — named Unsupported (F036); J08/J09/J12 metadata
  bodies opaque by design (F052/F054).
- **Gotchas:** BitReader's window is RIGHT-aligned — fill appends
  (`acc=(acc<<8)|b`), align drops the TOP `nbits%8` bits (D034). zune-jpeg
  (oracle-jpeg) needs `std::io::Cursor`;︋︋ lock = 0.5.17; default output RGB.⁫⁫
  Editor::new defaults to Raw — Preserve guards only after
  `set_mode(Preserve)` (which RESETS the PolicySet — apply --recalc
  overrides AFTER it);︊︊ the tree is stale after byte edits → `resync_tree`
  (D015) or re-parse (CLI pipeline, D039). Segment length field is always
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
  NEW (D038/D039, CLI): OpKind serializes LOWERCASE in JSON;︊︊ formats
  fixture modules are test-private → CLI tests generate their own fixtures
  from core crc32/adler32; structural ops need the INITIAL tree attached
  (raw ops do not);⁤⁤ input-overwrite guard = path equality + canonicalize +
  unix dev/ino; hex/get raw display caps are explicit (64 text / 4096 JSON
  / 32 diff), never silent; CLI exit codes 0 ok / 1 runtime / 2 usage. NEW (D041, F040): adapter-lowered sets (PNG Latin-1, BMP bfType text) report kind "replace", typed sets "set_field"; byte-field values that are all-hex read as hex ("BA" = 0xBA — text: forces text); Set.︆value allows hyphen values (negative heights); PNG struct insert --index counts root children (child 0 = signature,︋ chunk k at k+1);︉ validate exits 0 even when Errors are found (reporting = success). NEW (D042, F041): sessions record the EDIT-LOG state — export fixups are not log ops,⁭ so session.⁢modified is the pre-fixup materialization;‌ replay/export read bytes WITHOUT detection (read_limited); compare byte diff needs originals (--original shared when hashes match);︇ preview PNG = cli-local png_out.︇rs stored-zlib encoder (no deps); mutated files may lose their signature → validate/preview report explicit --format errors (best-effort, never panic).

- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F042 — webp RIFF container parser round-trip: read
  TASK.︃md WebP sections + registry.⁤rs/adapter trait + the png/parse.rs
  preservation pattern; create formats/src/webp/ (mod.rs + parse.rs):
  RIFF header + declared size,⁢ WEBP fourcc, VP8/VP8L/VP8X/ANIM/ANMF/ALPH/
  ICCP/EXIF/XMP chunks, unknown chunks verbatim,‭ pad byte, truncated
  handling; sniff + total parse + byte-identical round-trip;⁣ register in
  default_registry; fixture tests; ONE gate; records (D043, TEST_PLAN
  Run 20 F042,⁢ FORMAT_MATRIX, INVENTORY/webp.md, STATE) + commit.
