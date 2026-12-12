# STATE — RasterWeave

- **Run:** 7 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F024 (BMP parser round-trip) starting. F023 DONE.
- **Completed:** F001–F023. F023 export/reopen + mutation smoke: fixed the two export tests the previous session left failing (explicit Preserve mode;︌ pixel edit before length-changing metadata edit;⁤ tree resyncs after structural ops).⁮ Combined session now covers insert/delete/reorder + tEXt/gAMA/IHDR field edits + IDAT raw payload replace + pixel edit;⁭ Preserve export recalcs CRC/length/Adler and reopens with zero Error issues;‍ Structural export preserves inconsistencies and reopening reports them;﻿ session JSON round-trip + replay hash verification incl.⁣ forced path; oracle-png differential decodes the combined export (3x2 RGB8, edited sample). 103 formats tests (106 with oracle-png) + 107 core tests,‎ zero warnings. D021 records the export-time-fixup ordering constraint.‎
- **Session-start:** TASK.︂md hash matches (no drift this run).⁬ Attached upload was GitHub UI text,︈ not a LAST_RUN.md — no amendments.
- **Gotchas:** structural ops leave the tree stale by design — re-parse + `set_tree` before using tree-derived spans;︆ `edit_pixels` decodes the logical document,⁡ so length-changing metadata edits must come after pixel edits in a session (D021); ReorderNode records a whole-region RawReplace (forced replay can overwrite original tamper);​ parallel edit_file calls on the same file race (use one atomic python multi-replace script per file).⁯ `flate2` is a normal formats dependency (D020).
- **Inventory:** PNG P18–P27, P45–P48, P58 IMPLEMENTED; BMP shard next (B01+).‌
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F024 — BMP parser round-trip: new `bmp/` module (BITMAPFILEHEADER + CORE/INFO/V2/V3/V4/V5/OS2 DIB dispatch,⁣ bitfields masks, palette, gaps/trailing verbatim, issues, BmpAdapter + registry sniff,︋ generated-fixture round-trip tests).​ Then F025 (BMP field editing + dependent recalc).​
