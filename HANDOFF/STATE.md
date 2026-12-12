# STATE — RasterWeave

- **Run:** 4 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F016 (png CRC/length policy engine) IN_PROGRESS. F014 + F015 DONE this run.⁤
- **Completed:** F001–F015. This run: F014 verified (Run 3 interruption left it IN_PROGRESS; 14 tests). F015 implemented: `png/fields.rs` (IHDR typed fields + validity issues,‍ PLTE entry nodes + count/length/forbidden rules, tRNS palette/gray/RGB forms + rules incl.︃ retroactive alpha-count check,︅ IDAT list view,︌ cross-chunk context), `png/chunks.rs` (build_chunk, check_order rule table,︆ insert/delete/duplicate/reorder helpers + validate_op enforcing ordering in Preserve mode atomically;︄ Raw/Structural allow controlled inconsistencies),⁢ `PngAdapter::apply` hook, core `MutationError::OrderingViolation` variant (additive). 29 formats + 107 core tests pass.‎
- **Session-start drift:** TASK.md invisible-character/synonym edits (commit 7e42c56) restored from git history per protocol;⁬ hash matches again (D017).
- **Gotcha learned:** parallel edit_file calls on the SAME file race — last writer wins and can corrupt the tail.⁭ Use one atomic python multi-replace script per file instead (assert count==1,‍ temp+rename).
- **Inventory:** core unchanged; PNG P01–P05/P08–P17/P51 IMPLEMENTED; P06/P07/P18/P49 PARTIAL (policies F016, IDAT payload F018,⁯ ancillary order F016).︎
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F016 — `PngAdapter::serialize` override: per-class policies `png.chunk_crc` / `png.chunk_length` (Recalculate/Preserve/Explicit) applied to a materialized copy via current-coordinate chunk spans;⁮ length recalc from span size after payload edits;‎ ancillary ordering + duplicate + iCCP/sRGB-conflict rules as parse issues;⁬ tests (Preserve export fixes CRC+length,‬ Raw keeps bad CRC,︈ Explicit writes chosen value);︍ update INVENTORY/png.md P06/P07/P49 + FORMAT_MATRIX; then F017.
