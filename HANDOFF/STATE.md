# STATE — RasterWeave

- **Run:** 6 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** F023 (export/reopen + mutation smoke) IN_PROGRESS. F019–F022 DONE.
- **Completed:** F001–F022. F019 own tolerant inflate/filters/Adam7/RGBA8; F020 native pixel/palette editing + IDAT re-encode (D020); F021 filtered-stream layout + selector/residual editing; F022 APNG: `png/apng.rs` with acTL/fcTL/fdAT typed schemas and validity issues, `scan_model` frame model (fcTL + IDAT-or-fdAT grouping, default-image relation), cross-chunk validation (missing/late acTL, frame-count mismatch, sequence continuity, fdAT-before-fcTL, multiple pre-IDAT fcTL, empty frames), and frame ops `renumber_sequences`/`delete_frame`/`duplicate_frame`/`move_frame`/`insert_frame` as one atomic RawReplace + re-parse. Default-image frame protected; `insert_frame` validates zlib + exact filtered size and creates acTL when absent. 99 formats tests + 107 core tests pass, no warnings.
- **Session-start drift:** TASK.md hash mismatch a third time (working tree b6c23181… vs recorded 74e88aee…; commit 016108d did not actually contain the restoration). Restored from 9972a37, verified, committed (`chore: restore TASK.md integrity hash (third drift)`); D019 already records the pattern.
- **Gotchas:** structural ops leave the tree stale by design — re-parse + `set_tree` before using tree-derived spans; parallel edit_file calls on the same file race (use one atomic python multi-replace script per file). `flate2` is a normal formats dependency (D020).
- **Inventory:** PNG P18–P27 and P45–P48 IMPLEMENTED; F023 export/reopen next.
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F023 — export/reopen + mutation smoke: combined structural + metadata + payload + pixel session on generated fixtures, export with CRC/length recalc policies, reopen with own parser (and `png` oracle under `oracle-png`), session save/replay hash comparison; then F024 (BMP parser).
