# STATE — RasterWeave

- **Run:** 17 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** F037 — jpeg DCT coefficient + pixel editing, re-encode.
- **Completed:** F001–F036.
  - Run 17 finished F036 (JPEG lenient baseline decode). Run-16's decoder +
    tests survived inside the "run 16" squash commit; the four LAST_RUN §3
    fixes were applied exactly as diagnosed (debug scaffolding removed;
    BitReader fill/align right-aligned window; truncation classified by
    reader eof/marker state; two test premises corrected) → **18/18 decode
    tests green on the first run**. zune-jpeg oracle fixed (Cursor reader;
    lock resolves 0.5.17, default output RGB) → **19/19, ±2/px** on 5 fixture
    cases (4:2:0, colored 32×24, DRI=1, quant=3, grayscale). Gate:
    **108 core + 342 formats**, zero warnings. D034.
  - Run 17 session start: 10th TASK.md harness watermark drift restored from
    1b2ea6a (hash verified 74e88aee…); jpeg.md shard restored from ce50329
    (clean, content-identical). D035. Upload was GitHub UI text — ignored.
- **Inventory:** JPEG 25 implemented / 9 partial / 4 unimplemented / 1 N/A
  (39 rows). GIF 28/0/1/1 (G18 XMP unimplemented, F054). Workspace totals
  140/18/276/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP — expansion factors not compared with
  frame geometry; J22 DAC — whole-table insert/delete pending; J31 arithmetic
  decode — F036 reports it as named Unsupported; J08/J09/J12 metadata bodies
  opaque by design (F052/F054).
- **Gotchas:** BitReader's window is RIGHT-aligned — fill appends
  (`acc=(acc<<8)|b`), align drops the TOP `nbits%8` bits; never
  position-insert into a partially consumed window (D034). zune-jpeg
  (oracle-jpeg) needs `std::io::Cursor` (BufRead+Seek); lock = 0.5.17;
  default output RGB even for grayscale. Editor::new defaults to Raw —
  Preserve guards only apply after `set_mode(Preserve)`; the tree is stale
  after byte edits → `resync_tree` (D015). Segment length field is always
  `payload.start - 2`. DQT `quant_table` children carry `precision`, not
  `table_class` → use `quant_table_ids()`. 1-component SOS layout
  `FF DA 00 08 | count sel tables | ss se ahal` (ss@+6, se@+7, ahal@+8).
  Arithmetic scans need DAC class 0 *and* class 1 entries. First pass with
  Al=0 is full precision and cannot be refined. `validate_scan_script` is
  deliberately not wired into `parse_jpeg`; it gates edits and surfaces via
  CLI (F038). MCU geometry: 4:2:0 MCU covers 16×16 px — a 32×32 image is
  4 MCUs (an 8×8 or 16×16 image is ONE).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F037 — coefficient inspection/editing via own entropy
  decode (reuse decode.rs BitReader/Huff/decode_block machinery; per-block
  coefficients with scan/block addressing; write back by re-entropy-coding
  the affected scan with the same tables/geometry, restart slots kept, one
  undoable transaction); pixel edits via decode → explicit re-encode with
  controlled quality/tables/sampling (never implicit re-encode of untouched
  regions); J32/J33/J34. Plan first, implement in slices with targeted
  tests, own gate at the end.
