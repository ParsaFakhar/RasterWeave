# STATE — RasterWeave

- **Run:** 8 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F025 (BMP field editing + dependent recalc) starting. F024 DONE.
- **Completed:** F001–F024. F024 (BMP parser round-trip): finished the module the previous
  session left uncompilable (two `Issue::new` `.into()` inference errors, one unused
  assignment, one private-module fixture reference,⁤ one `repeat_n` extend type error).︂
  Total parse of BITMAPFILEHEADER + CORE 12 / OS22X 16 & 64 / INFO 40 / V2 52 / V3 56 /
  V4 108 / V5 124, BI_BITFIELDS/BI_ALPHABITFIELDS mask blocks,︌ RGBQUAD/RGBTRIPLE
  palettes, headerless DIB, OS2 `BA`,︂ top-down negative height,‎ row-stride/sizeimage
  audits, gap + trailing verbatim,‌ RLE and embedded PNG/JPEG payloads opaque,︍ malformed
  inputs as issues;⁣ `serialize(parse(b)) == b` over 14 generated fixtures (28 tests).
  131 formats + 107 core tests,︊ zero warnings.
- **Session-start:** `bash ./project/init.sh` failed (CARGO CHECK FAILED) on the
  uncompilable bmp module — fixed and re-verified.‎ TASK.​md hash drifted again
  (b6c23181…, commit 3fa816e); no LAST_RUN.md authorization, restored from 9972a37
  (hash now matches `task_sha256`),︈ recorded as D022.⁭ Attached upload was GitHub UI
  text, not a LAST_RUN.md — no amendments.
- **Gotchas:** structural ops leave the tree stale — re-parse + `set_tree` before using
  tree-derived spans; `edit_pixels` decodes the logical document,⁡ so length-changing
  metadata edits must come after pixel edits (D021); `flate2` is a normal formats
  dependency (D020).
- **Inventory:** BMP B16/B23/B24/B25/B26 IMPLEMENTED, B01–B15/B17–B22 PARTIAL (parse
  done, edit ops pending F025/F026); index counts refreshed (core 33/4/15, png 55/2/1).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F025 — BMP field editing + dependent recalc: typed setters for every
  DIB variant field (bfType/bfSize/bfReserved/bfOffBits, width/height incl. top-down
  sign, planes, bitcount, compression, sizeimage, pels, clrused/clrimportant, V2–V5
  masks and color space),︋ palette entry editing,‌ and a Preserve/Recalculate/Explicit
  policy engine for bfSize/bfOffBits/biSizeImage applied at serialize time only
  (D021) plus an adapter `apply` hook for dependent-field updates.‪ Then F026.
