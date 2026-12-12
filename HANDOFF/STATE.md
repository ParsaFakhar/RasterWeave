# STATE — RasterWeave

- **Run:** 5 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F019 (png tolerant inflate + scanline reconstruction) IN_PROGRESS. F018 DONE this run.⁤
- **Completed:** F001–F018. This run: recovered run-4's interrupted F018 — `zlib.rs` had been committed uncompiled (not wired into mod.︅rs,‍ `i32::from(u32)` bug, test deref bug);︌ fixed, wired, tested. Added `png/idat.rs`: IDAT concat view (`idat_segments`/`collect_stream`,‌ current coords), `split_idat`/`merge_idats` (single RawReplace each,︆ correct frames, contiguity enforced, Preserve-mode result-order check),⁪ parse-time `decorate_zlib` (zlib_header bit fields on first IDAT,⁫ adler32 field on trailer-holding IDAT,⁯ stream issues attached).⁬ `png.adler32` export policy: Preserve/Explicit work; Recalculate is a clear Policy error until F019.‎ `png.zlib_trailing` warning for bytes after the trailer.﻿ flate2 (rust_backend) adopted as formats dev-dep;‎ all structural fixtures upgraded to decode-valid zlib streams;︆ two F016 policy tests updated (dynamic offsets + adler override).︍ 107 core + 54 formats tests pass,⁠ zero warnings.
- **Session-start drift:** TASK.︎md hash mismatch again — run 4's D017 restoration was never committed.﻿ Restored from 9972a37 and committed this time (D018); hash matches task_sha256.
- **Gotchas:** structural ops leave the tree stale by design — re-parse + `set_tree` before using tree-derived spans;︆ parallel edit_file calls on the same file race (use one atomic python multi-replace script per file).⁯
- **Inventory:** PNG P18/P19/P20 IMPLEMENTED; P21 PARTIAL (adler Recalculate + value verification need F019 decode).︊
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F019 — `png/decode.rs`: own tolerant inflate (partial output + issues on malformed input,‌ `Limits::max_inflate` cap, flate2 oracle tests),⁤ scanline reconstruction (filters 0–4, bpp/stride from IHDR,︅ Adam7 pass layout),⁮ `PngAdapter::preview` via F013 contract,﻿ `png.adler32` Recalculate from decoded bytes + stored-vs-computed parse issue;︇ then F020.
