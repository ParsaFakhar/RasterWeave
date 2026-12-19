# STATE — RasterWeave

- **Run:** 18 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F038 — cli foundation commands (F037 DONE this run).⁤
- **Completed:** F001–F037.
  - Run 18 finished F037 (JPEG coefficient + pixel editing,⁫ re-encode). The
    run-17 squash had landed the J32 coefficient slice (coefficients.rs +
    10 tests) but it had NEVER COMPILED — fixed the test-module imports
    (ValidityMode is in `validation`, not `ops`), derived Debug on the test
    Opts, removed 3 warnings; no J32 logic changed. New `jpeg/pixels.rs`
    (J33/J34): full-res RGBA inspection (lenient, partial+issues);
    `set_pixels` region edit re-transforms ONLY intersecting blocks (float
    FDCT sharing the decoder's orthonormal basis; untouched blocks keep
    exact RAW coefficients, untouched scans byte-identical; one undoable
    transaction; incomplete affected scans refused); `reencode` with
    explicit ReencodeParams (quality 1..=100, Standard-scaled Annex K or
    custom 8-bit quant tables, S444/S422/S420 sampling, restart interval),
    Annex K.3.3 Huffman tables, coding-region splice preserving
    APPn/COM/trailing bytes, Preserve re-parse+order+scan gate with
    rollback; YCCK/CMYK refused by name (inspection still renders).
    16 new tests green on the first run. Gate: **108 core + 368 formats**,
    zero warnings. D036.
  - Session start: all LAST_RUN §1 markers green;︃ TASK.︆md hash matched
    74e88aee… (no drift). Upload was GitHub UI text — ignored.
- **Inventory:** JPEG 28 implemented / 9 partial / 1 unimplemented / 1 N/A
  (39 rows; J35 EXIF thumbnail unimplemented → F052).⁬ GIF 28/0/1/1 (G18 XMP
  unimplemented, F054). Workspace totals 143/18/273/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP — expansion factors not compared
  with frame geometry;︎ J22 DAC — whole-table insert/delete pending; J31
  arithmetic decode — named Unsupported (F036); J08/J09/J12 metadata bodies
  opaque by design (F052/F054).
- **Gotchas:** BitReader's window is RIGHT-aligned — fill appends
  (`acc=(acc<<8)|b`), align drops the TOP `nbits%8` bits (D034). zune-jpeg
  (oracle-jpeg) needs `std::io::Cursor`;︋ lock = 0.5.17; default output RGB.⁫
  Editor::new defaults to Raw — Preserve guards only after
  `set_mode(Preserve)`;⁪ the tree is stale after byte edits → `resync_tree`
  (D015). Segment length field is always `payload.start - 2`.‌ DQT
  `quant_table` children carry `precision`,‭ not `table_class` → use
  `quant_table_ids()`.⁡ 1-component SOS layout
  `FF DA 00 08 | count sel tables | ss se ahal`. Arithmetic scans need DAC
  class 0 *and* class 1.︆ First pass Al=0 can't be refined.⁡
  `validate_scan_script` gates edits, not `parse_jpeg` (F038 CLI surfaces
  it). MCU geometry: 4:2:0 MCU covers 16×16 px.︎ NEW (D036):
  `ValidityMode` import path is `rasterweave_core::validation` (the ops
  re-export is private);︋ pixels FDCT shares `decode::idct_basis`
  (pub(crate)); reencode must generate MCU PADDING blocks (block_coords
  mirrors encode_scan's walk — the decoder skips storing them);⁫ full-res
  decode = generous PreviewLimits + dimension check under
  Limits::default().max_alloc (never silently downscaled); `Huff::build`,
  `color_transform`, `Transform`, `coefficients::{comp_grid,expected_blocks,
  encode_scan}` are pub(crate) for reuse.
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F038 — cli foundation commands: clap 4 derive; info/sniff
  (adapter registry + confidence), tree (--json), hex range dump, get field
  by path, export bytes; global --mode/--recalc/--json flags; never
  overwrite the input without an explicit flag. Read TASK.md's CLI section
  and the core adapter/tree/ops APIs first; implement in slices with CLI
  smoke tests on generated fixtures; own gate at the end.
