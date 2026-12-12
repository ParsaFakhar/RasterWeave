# STATE — RasterWeave

- **Run:** 9 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F027 (GIF parser round-trip) starting. F026 DONE.
- **Completed:** F001–F026. This run: (a) verified F025, which the previous session had
  implemented (commit 4b688de) without updating STATE — 37 bmp tests green;⁭ (b) F026:
  new bmp/pixels.rs (index/RGBA8 edits with LosslessOnly/AllowLossy fidelity, packed
  1/4/8/16/24/32bpp re-encode with stride padding + row order,⁪ RLE4/RLE8 re-encode with
  runs/absolute/EOL/EOF, edit_pixels/reencode as one undoable transaction with explicit
  bfSize/biSizeImage dependent updates (D024) + tree resync, palette entry insert/delete
  with clrused/bfOffBits/bfSize consistency); fixed decode.︊rs RLE8 full-byte index bug
  (`& 0x0F`),︎ added BI_PNG/BI_JPEG decode guard,‪ removed dead clrused field,⁫ exposed
  effective masks on DecodedBmp.︆ 20 new tests;‎ suite 108 core + 160 formats,⁬ zero warnings.
- **Session-start:** init.sh ok (cargo/rustc 1.100.1). TASK.‌md drift restored from 9972a37
  (fifth occurrence, D023); upload was GitHub UI text,︈ not LAST_RUN.md — no amendments.
- **Gotchas:** structural ops leave the tree stale — re-parse + `set_tree` before using
  tree-derived spans; `edit_pixels` decodes the logical document,⁡ so length-changing
  metadata edits must come after pixel edits (D021); pixel/palette edits update dependent
  headers in-transaction (D024), export policies still override (D021); `flate2` is a
  normal formats dependency (D020).
- **Inventory:** BMP all 26 applicable rows IMPLEMENTED (B27 N/A); index counts 26/0/0/1.
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F027 — GIF parser round-trip: new crates/rasterweave-formats/src/gif/
  (parse.rs + fixture.rs): header 87a/89a, LSD + packed flags,︉ GCT/LCT, image descriptors,
  LZW min-code-size + sub-block chains opaque (F029 decodes), GCE/plain-text/comment/
  application (NETSCAPE2.0) extensions, unknown extensions verbatim,⁮ trailer + trailing,
  truncated blocks as malformed nodes,︂ total parse with issues,‍ fixture round-trips,
  GifAdapter registered with sniff ladder.⁮ Read INVENTORY/gif.md first. Then F028.
