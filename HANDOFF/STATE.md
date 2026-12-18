# STATE — RasterWeave

- **Run:** 13 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** F032 (jpeg structural field + coding-table editing) IN_PROGRESS.
- **Completed:** F001–F031. This run: (a) session start per LAST_RUN — TASK.md
  hash drift restored from 9972a37 (D029, eighth occurrence); run bumped to 13.
  (b) F031 finished: run-12's jpeg/fixture.rs + jpeg/parse.rs verified present
  (264 + 968 lines), wired via new jpeg/mod.rs + lib.rs + registry.rs (registry
  test ids now include jpeg@1); compiled clean first try; 15/16 passed with the
  single failure exactly LAST_RUN's predicted test bug (sof[6] -> sof[9], the
  SOF count byte sits at segment offset 9 after the 4-byte header) — one-line
  test fix, parser untouched. Then 16/16 jpeg, workspace 108 core + 271 formats
  plain, cargo check --workspace --all-targets zero warnings. (c) F031 records:
  INVENTORY/jpeg.md 7 IMPLEMENTED / 24 PARTIAL (parse landed, editing/decode
  pending) / 7 UNIMPLEMENTED / 1 N/A; MUTATION_INVENTORY totals 122/33/279/3 =
  437; FORMAT_MATRIX JPEG row (structural parse YES, raw edit YES via core
  F006, serialize YES lossless round-trip — GIF/BMP parse-stage precedent;
  field/compressed/pixel/metadata still NO) + Run 13 update; TEST_PLAN; D029.
- **Verified counts:** jpeg 16/16; workspace 108 core + 271 formats plain;
  cargo check --workspace --all-targets zero warnings. GIF oracles not re-run
  (gif untouched; green in run 12 per LAST_RUN).
- **Gotchas:** Editor::new defaults to ValidityMode::Raw — ordering tests must
  set Preserve explicitly; structural ops leave the tree stale — re-parse +
  set_tree before using tree-derived spans; generic SetField needs endian
  metadata even on U8 fields (D026) — JPEG is BIG-endian, every field carries
  .with_endian(Endian::Big); jpeg segment spans start at the first fill FF so
  root children stay contiguous; scan_data children are span-only Payload (NO
  Bytes field — scans can be megabytes); FF00 stays in scan data, FFFF is fill,
  RSTn become restart_marker children; EOI -> trailing verbatim; nested SOI
  warned + preserved (multi-image walk deferred); SOF count byte is segment
  offset 9 (4-byte header + payload offset 5); `edit_pixels` decodes the logical
  document, so length-changing metadata edits come after pixel edits (D021);
  pixel/palette edits update dependent headers in-transaction (D024/D026),
  export policies still override (D021); GIF single-entry delete zero-pads
  (D026); palette ops never remap index references; oracle tests are cfg-gated —
  a green plain run says nothing about them.
- **Inventory:** JPEG 7 implemented / 24 partial / 7 unimplemented / 1 N/A
  (39 rows). GIF 28/0/1/1 (G18 XMP unimplemented, F054).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F032 — jpeg structural field + coding-table editing: new
  jpeg/edit.rs following gif/edit.rs + bmp/png policy patterns. Typed SetField
  on every F031 schema (SOFn precision/dims/components/sampling, DQT 8/16-bit
  values + ids, DHT class/counts/symbols, DRI, SOS selectors + Ss/Se/Ah/Al,
  JFIF, Adobe, COM); segment insert/delete/duplicate/reorder with Preserve
  ordering (SOI first, EOI last, tables before first SOS, SOF before SOS);
  segment length recalc in-transaction for size-changing edits (D024/D026) +
  jpeg.segment_length export policy class. Then records, then F033.
