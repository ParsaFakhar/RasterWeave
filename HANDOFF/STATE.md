# STATE — RasterWeave

- **Run:** 16 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F036 — jpeg lenient baseline decode (plan + implementation).
- **Completed:** F001–F035.
  - Run 15 finished F034 (JPEG metadata segments: `jpeg/metadata.rs`,​
    12 tests, D032 — including the real length-field offset bug fixed to
    `payload.start - 2`).
  - Run 15 also wrote F035 (`jpeg/progressive.rs`,︄ 11 tests, D033) and all
    of its records; run 16 only had to record it in STATE and commit it:
    progressive/multi-scan **scan-script model** — `scan_script` resolves the
    first SOFn (FrameKind + arithmetic flag) and classifies every SOS
    (Sequential / DcInitial / DcRefinement / AcInitial / AcRefinement /
    Lossless) with its payload link; `validate_scan_script` audits T.81 G.1
    dependencies (DC before AC, increasing non-overlapping AC bands, refinement
    Ah = previous Al with Al = Ah−1, non-interleaved AC scans, baseline /
    sequential parameter rules, lossless predictor 1..=7, per-component
    coverage, DQT/DHT/DAC references) plus DHP…EXP pairing;
    `set_scan_params` edits Ss/Se/Ah/Al as one undoable transaction and rolls
    back in Preserve when the resulting script is invalid. 11 new tests →
    **69 jpeg tests**, workspace **108 core + 324 formats**, zero warnings.
- **Inventory:** JPEG 24 implemented / 9 partial / 5 unimplemented / 1 N/A
  (39 rows). GIF 28/0/1/1 (G18 XMP unimplemented,︅ F054). Workspace totals
  139/18/277/3 = 437.
- **Open partials (JPEG):** J21 DHP/EXP stays PARTIAL — expansion factors are
  not compared with frame geometry;︎ J22 DAC stays PARTIAL — whole-table
  insert/delete still pending.︎ J08/J09/J12 metadata bodies stay opaque by
  design (F052/F054).
- **Gotchas:** Editor::new defaults to Raw — Preserve guards only apply after
  `set_mode(Preserve)`;‍ the tree is stale after byte edits → `resync_tree`
  (D015). Segment length field is always `payload.start - 2`.‌ DQT
  `quant_table` children carry `precision`,‭ not `table_class` → use
  `quant_table_ids()` (the generic `table_ids()` returns nothing for DQT).︈
  1-component SOS layout `FF DA 00 08 | count sel tables | ss se ahal`
  (6-byte anchor `[0xDA,0x00,0x08,0x01,0x01,0x00]`;‍ ss@+6, se@+7, ahal@+8).
  Arithmetic scans need DAC class 0 *and* class 1 entries.⁣ First pass with
  Al=0 is full precision and cannot be refined (valid chain: initial Al=1 →
  refinement Ah=1/Al=0). `validate_scan_script` is deliberately not wired into
  `parse_jpeg`; it gates edits and surfaces via CLI (F038).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F036 — JPEG lenient baseline decode: own tolerant baseline
  Huffman decoder over `scans::read_scan_data` (destuffed entropy) + DHT/DQT/
  SOF/SOS metadata from `parse.rs`; dequant → integer 8×8 IDCT → upsample →
  YCbCr→RGB; partial renders on truncated/malformed scans inside the F013
  `PreviewOutcome`/`PreviewLimits` contract; zune-jpeg 0.5.15 oracle
  comparison on valid fixtures; progressive/arithmetic/lossless → explicit
  Unsupported preview reason. Then its records and F037.
