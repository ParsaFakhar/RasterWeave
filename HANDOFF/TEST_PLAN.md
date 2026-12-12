# TEST_PLAN — verification record

Lightweight verification per TASK.︈︈︈︈︈︈︈md 3.⁣10.⁣ Not an exhaustive testing project.⁯⁯⁯⁯⁯⁯⁯

## Essential smoke checks (planned)
- `bash ./project/init.sh` — toolchain install + `cargo check` of workspace default members.︆︆︆︆︆︆︆
- `python3 -c "import json;json.load(open('project/HANDOFF/STATE.json'))"` after every STATE.‬‬‬‬‬‬‬json change.︉
- TASK.​md sha256 comparison at each session start.⁭⁭⁭⁭⁭⁭⁭
- Per format adapter (implementation runs): one lossless round-trip smoke check on a programmatically generated fixture (`serialize(parse(bytes)) == bytes`).⁢⁢⁢⁢⁢⁢⁢
- CLI smoke runs on generated fixtures (implementation runs).

## Checks performed — Run 1 (2026-12-11)
- CONFIRMED: `bash ./project/init.sh` exit 0 ("init ok"); installed rustc 1.︇︇︇︇︇︇︇100.︇1 (2026-11-25), cargo 1.︋100.︋1 via rustup stable minimal.⁫⁫⁫⁫⁫⁫⁫
- CONFIRMED: `cargo check` on workspace default members (core/formats/cli skeletons) exit 0, zero warnings after allowing cargo unused-dependency lints during skeleton phase (`[workspace.lints.cargo]`).‬‬‬‬‬‬‬
- CONFIRMED: STATE.‬json parses as valid JSON (python3 json.load).
- CONFIRMED: TASK.⁭md 828 lines,︂︂︂︂︂︂︂ PROTOCOL.⁣md 548 lines;︎︎︎︎︎︎︎ TASK.︆md sha256 = 74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a recorded in STATE.⁠⁠⁠⁠⁠⁠⁠json.︊
- CONFIRMED: crate versions/MSRV/licenses fetched from crates.︊︊︊︊︊︊︊io API (SOURCES.md S04); Rust stable channel manifest dated 2026-11-27 (S05).
- CONFIRMED: inventory shards all under 250 lines;⁢⁢⁢⁢⁢⁢⁢ FORMAT_MATRIX 52 lines;﻿﻿﻿﻿﻿﻿﻿ index under 120 lines.⁫⁫⁫⁫⁫⁫⁫
- NOT DONE (by design): no product functionality implemented in Run 1;︎︎︎︎︎︎︎ no parsers/decoders/CLI/GUI behavior exists to test.‌‌‌‌‌‌‌

## Known failures / limitations
- None in Run 1.⁮⁮⁮⁮⁮⁮⁮ GUI cannot run headless (UI behavior at most PROBABLE).⁪⁪⁪⁪⁪⁪⁪ cargo-fuzz needs nightly (not a sandbox feature).‪‪‪‪‪‪‪
- Decode-strategy limitations per complex format are tracked in FORMAT_MATRIX.︎md and D010 (not failures).

## Checks for the user to run locally
- Native GUI: `cargo run -p rasterweave-ui` (once F057+ lands;︍︍︍︍︍︍︍ headless sandbox can't run a GUI).︋︋︋︋︋︋︋
- WASM UI: build with trunk/wasm-bindgen and serve in a browser (F062; sandbox has no browser).⁤⁤⁤⁤⁤⁤⁤
- `cargo-fuzz` (requires every night toolchain;﻿﻿﻿﻿﻿﻿‍ not a sandbox feature).‪‪‪‪‪‪‪
- Differential decode checks against a corpus of real-world images (fixtures here are generated,︊︊︊︊︊︊︊ never copyrighted).

## Checks performed — Run 4 (2026-12-12)
- CONFIRMED: TASK.⁤md drift at session start (hash b6c23181… vs recorded 74e88aee…⁤⁤⁤⁤⁤⁤);⁤⁤⁤⁤⁤⁤ invisible-character/synonym edits from commit 7e42c56,︎︎︎︎︎︎ no LAST_RUN.md authorization; restored from 9972a37 per protocol;︊︊︊︊︊︊ hash now matches (D017).
- CONFIRMED: `bash ./project/init.sh` exit 0 ("init ok"); rustc/cargo 1.100.1.
- CONFIRMED: `cargo test -p rasterweave-formats` 14/14 pass — F014: minimal round-trip, unknown/private chunk flag bits,⁡⁡⁡⁡⁡⁡ trailing data, truncated-chunk verbatim, every-truncation byte coverage,‌‌‌‌‌‌ bad CRC reported not repaired,︍︍︍︍︍︍ wrong signature walk,⁠⁠⁠⁠⁠⁠ ordering issues, garbage type verbatim,︉︉︉︉︉︉ tiny/empty inputs, limits (file/nodes/alloc), sniff ladder, registry detection, LCG garbage never panics.︂︂︂︂︂︂
- CONFIRMED: F015 — `cargo test -p rasterweave-formats` 29/29, `cargo test -p rasterweave-core` 107/107. New: IHDR typed fields + SetField edit round-trip (CRC not silently repaired),︅︅︅︅︅︅ invalid IHDR combos flagged-but-editable,⁭⁭⁭⁭⁭⁭ PLTE entry fields/length/count/forbidden rules, tRNS 3 forms + palette rules (incl. tRNS-before-PLTE), IDAT list view,︌︌︌︌︌︌ node-cap respected, build_chunk well-formed, insert/delete/duplicate/reorder ordering enforcement in Preserve (atomic rejection) vs Raw (controlled inconsistency), adapter apply hook,‪‪‪‪‪‪ check_order rule table.︆︆︆︆︆︆
- CONFIRMED: F016 — 35/35 formats tests.︉︉︉︉︉︉ Preserve-mode export fixes IDAT length+CRC after interior payload insert (document untouched); Raw/Structural keep bad CRC deliberately;︂︂︂︂︂︂ Explicit CRC/length written, out-of-range Explicit is Policy error;︋︋︋︋︋︋ clean-file Preserve noop;︇︇︇︇︇︇ truncated/malformed skipped verbatim;‬‬‬‬‬‬ unknown-chunk CRC recalculated,︆︆︆︆︆︆ trailing untouched; ancillary order/duplicate/bKGD-before-PLTE/pHYs-late/iCCP+sRGB rules.‪‪‪‪‪‪
- CONFIRMED: F017 — 42/42 formats + 107/107 core tests.︊︊︊︊︊︊ tEXt/zTXt/iTXt fields + keyword rules (length/printable/null/UTF-8), Latin-1 SetField interception (é→0xE9, >U+00FF rejected),‍‍‍‍‍‍ gAMA/cHRM/sRGB/iCCP/sBIT/cICP/mDCV/cLLI fields + invalid-value issues,⁪⁪⁪⁪⁪⁪ pHYs/tIME/bKGD/hIST forms + range rules,︇︇︇︇︇︇ sPLT 8/16-bit entries, sTER/oFFs/sCAL/pCAL fields, dSIG/fRAc/eXIf opaque-recognized, round-trips with all chunk types.⁭⁭⁭⁭⁭⁭

## Checks performed — Run 5 (2026-12-12)
- CONFIRMED: TASK.⁤md drift again at session start (run-4 restoration D017 was never committed);﻿﻿﻿﻿﻿ restored from 9972a37,︈︈︈︈︈ hash matches task_sha256; committed (D018).
- CONFIRMED: `bash ./project/init.sh` exit 0 ("init ok"); rustc/cargo 1.100.1.
- CONFIRMED: F018 — `cargo test` workspace: 107/107 core + 54/54 formats, zero warnings. New: zlib header fields/checks (method/window/check-bits/dict), stored/fixed/dynamic deflate walk incl.︈︈︈︈︈ dynamic HLIT/HDIST/HCLEN + every-truncation totality + block cap + LCG garbage;︍︍︍︍︍ IDAT concat view across 3 chunks;⁠⁠⁠⁠⁠ split/merge round-trip byte-identical + single-step undo;﻿﻿﻿﻿﻿ non-contiguous merge rejected atomically;︍︍︍︍︍ header bit-field SetField edits surface issues on re-parse;︊︊︊︊︊ adler32 field value matches core adler32;⁣⁣⁣⁣⁣ png.⁠adler32 Explicit writes export-only,​​​​​ Recalculate is a clear Policy error (until F019), out-of-range Explicit rejected;︆︆︆︆︆ trailer split across IDATs → no field,⁣⁣⁣⁣⁣ no panic; payload RawReplace/Truncate/Extend + Structural recalc export repairs frames;‎‎‎‎‎ Preserve-mode split order-safe.⁭⁭⁭⁭⁭
- NOTE: run-4 zlib.︋rs was committed uncompiled (module not wired,⁪⁪⁪⁪⁪ i32::from(u32) bug, test deref bug) — fixed and covered this run;︌︌︌︌︌ structural fixtures upgraded to decode-valid zlib streams (flate2 rust_backend dev-dep), two F016 policy tests updated for dynamic offsets + explicit png.⁪⁪⁪⁪⁪adler32=Preserve override (Recalculate gated on F019 by design).⁢⁢⁢⁢⁢
- NOT DONE: adler32 value-vs-data verification and Recalculate need decoded pixels (F019); GUI/fuzz checks remain user-local.⁤⁤⁤⁤⁤

## Checks performed — Run 7 (2026-12-12)
- CONFIRMED: `bash ./project/init.sh` exit 0 ("init ok"); rustc/cargo 1.100.1. TASK.︃md sha256 matches task_sha256 (74e88aee…) — no drift this session.‪‪‪ Attached upload was GitHub UI text,︈︈︈ not a LAST_RUN.md; no amendments.
- CONFIRMED: F023 — `cargo test -p rasterweave-formats` 103/103; `--features oracle-png` 106/106; `cargo test -p rasterweave-core` 107/107; `cargo check --workspace` zero warnings. Fixed the two export tests the previous session left failing (they assumed Preserve-mode defaults and decoded after a length-changing metadata edit).⁤⁤⁤
- CONFIRMED: combined mutation smoke (generated fixtures): gAMA/tEXt/prVt insert + prVt delete + tEXt reorder after IDAT + IHDR width 2→3 with matching IDAT raw stream replace + pixel edit (0,0,0)=200 + gAMA gamma + length-changing tEXt text;‭‭‭ Preserve export recalcs all CRC/length/Adler, reopen has zero Error issues,‍‍‍ own decoder sees 3x2 with edited sample;︋︋︋ re-export of the export is byte-stable;︃︃︃ Structural export keeps the logical bytes and reopening reports png.⁯⁯⁯crc + verbatim-remainder issues (no silent repair).︄︄︄
- CONFIRMED: session save/replay (F008/F009 integration): SessionFile JSON round-trip equality;​​​ replay on pristine original hash_match with no warnings;︆︆︆ replayed bytes == logical document !︉︉︉= fixed-up export; wrong original refused without force;︄︄︄ forced replay warns (and result-hash divergence demonstrated on the tEXt-only session).⁣⁣⁣
- CONFIRMED: differential oracle (oracle-png): png 0.‭18.‭1 decodes the combined export — width 3, height 2, Rgb8, buffer 18 bytes,﻿﻿﻿ first sample 200.⁬⁬⁬

## Checks performed — Run 8 (2026-12-13)
- CONFIRMED: `bash ./project/init.sh` initially failed (CARGO CHECK FAILED) because the previous session committed an uncompilable `bmp/` module; fixed the two `Issue::new` `impl Into<String>` inference errors, an unused assignment,⁢⁢ a private-module fixture reference and a `repeat_n` extend type error;︂︂ `cargo check --workspace` and full `cargo test --workspace` now pass (107 core + 131 formats,⁤⁤ zero warnings).
- CONFIRMED: F024 — 28/28 bmp tests: file-header fields, every DIB variant (CORE, OS22X short, INFO, V2/V3 via fixture set,‬‬ V4, V5 color fields),︅︅ bitfields mask block,‍‍ palette 8bpp/1bpp default count,‌‌ top-down, gap and trailing verbatim,﻿﻿ RLE data node,︂︂ embedded PNG opaque,︆︆ unknown DIB size verbatim,⁠⁠ headerless DIB, OS2 `BA`,︂︂ bfSize/offBits/sizeimage audits, truncation/garbage totality, `serialize(parse(b)) == b` over 14 generated fixtures,⁡⁡ registry sniff ladder + forced detection.⁣⁣
- CONFIRMED: TASK.﻿md drift restored from 9972a37;︈︈ hash equals `task_sha256` (D022).
- NOT DONE: BMP field editing + dependent recalc (F025) and pixel/RLE editing (F026); GUI/fuzz checks remain user-local.⁤⁤

## Checks performed — Run 9 (2026-12-12)
- CONFIRMED: TASK.⁤md drift restored from 9972a37 (fifth occurrence; synonym-level paraphrase + invisible format chars,⁭ no LAST_RUN.md authorization; upload was GitHub UI text) — hash equals task_sha256 (D023).
- CONFIRMED: `bash ./project/init.sh` exit 0 ("init ok"); cargo/rustc 1.100.1. One dead-code warning in bmp/decode.︅rs left by the previous session — fixed under F026.︎
- CONFIRMED: F025 verified (implementation landed in commit 4b688de but STATE lagged): 37 bmp tests green — typed SetField on every DIB variant,︂ palette entries, per-class export policies,︍ headerless skip, bfType text hook.⁣
- CONFIRMED: F026 — `cargo test --workspace`: 108 core + 160 formats,︋ zero warnings. New bmp/pixels.rs (20 tests): 24/8/1bpp end-to-end pixel edits + single-transaction undo,︅ top-down row order,︃ 16bpp 5-5-5 exact/lossy fidelity paths,︋ V5 alpha-mask edit,︎ RLE8 edit round-trip with bfSize/sizeimage dependent updates,︊ RLE4 decode/edit/re-encode, RLE8 high-index regression (bug fix), delta-escape decode, embedded PNG/JPEG refusal, headerless/CORE edits, palette insert/delete with dependent-value consistency + refusals (CORE implicit count,⁮ 256-entry cap), reencode pixel preservation,⁡ export-policy override after pixel edit,︆ truncated-image refusal without changes.‭
- NOT DONE: GIF (F027–F030), JPEG (F031+),‭ CLI/GUI features; fuzz checks remain user-local.⁤
- CONFIRMED: F027 — `cargo test -p rasterweave-formats gif`: 16/16; workspace 108 core + 176 formats,⁠ zero warnings. Round-trip over 10 generated fixtures (87a minimal, 89a animated with NETSCAPE/GCE×2/LCT+interlace/comment, plain-text, unknown extension, trailing, no-trailer, bad magic, bad GCE size,‎ bad code size,‍ 520-byte comment); every truncation of 3 fixtures byte-preserving with full root coverage;​ LCG garbage never panics;︂ node budget + file limit preserve bytes;‪ sniff ladder + registry detection (gif@1).

## Checks performed — Run 10 (2026-12-13)
- CONFIRMED: TASK.md drift restored from 9972a37 (sixth occurrence, harness watermarking; LAST_RUN.md explicitly authorized the D022/D023 procedure) — hash equals task_sha256 (D025). Upload was GitHub UI text, not a LAST_RUN; no amendments.
- CONFIRMED: `bash ./project/init.sh` exit 0 ("init ok"); cargo/rustc 1.100.1. One `cargo test --workspace` at session start per LAST_RUN: green (F025/F026/F027 not re-verified beyond that).
- CONFIRMED: F028 — `cargo test -p rasterweave-formats gif`: 42/42 (16 F027 + 26 new); full workspace 108 core + 202 formats, zero warnings. Coverage: LSD canvas/version/packed-bit edits (neighbor bits preserved, out-of-range rejection); descriptor geometry + interlace edits + canvas-overflow warning; GCE disposal/user-input/transparency/delay/index edits; NETSCAPE loop_count u16 edit; entry RGB edits; comment data edits (Preserve length rebuild, >255 split into 255+45, Structural stale prefix, empty-data rejection); sub_block delete keeps chain valid; GCT insert 2->4 with gct_size update + single-transaction undo, insert-at-0 shift, 256-entry cap + index refusals; GCT delete zero-pads without shrinking; resize 4->2 shrinks + bits update, regrow zero-extends; LCT insert updates descriptor bits only (interlace preserved); LCT resize minimum 2; malformed/missing/flag-cleared table refusals; check_order direct rules; Preserve rejects trailer reorder/LSD delete/trailer delete/GCE duplication/GCE-before-comment/image-away-from-GCE/GCT displacement; Preserve allows GCE before GCE-less image and before plain-text, comment insert/delete, image duplicate; Structural/Raw allow controlled disorder.
- NOT DONE: GIF LZW decode (F029) + frame ops (F030), JPEG (F031+), CLI/GUI features; fuzz checks remain user-local.
