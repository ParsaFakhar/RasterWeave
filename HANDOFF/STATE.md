# STATE — RasterWeave

- **Run:** 1 (complete at end of this session).
- **Current project status:** Run 1 architecture/discovery assignment finished. Phase transitions to IMPLEMENTATION. No product functionality exists yet — by design (Run 1 rules).
- **Current feature:** F001 DONE (passes: true). Next: F002 (core piece-table document).
- **Completed work (Run 1):**
  - Fresh repo (SOURCE: none), local git identity, .gitignore (target/, .run1-work/).
  - TASK.md verbatim (828 lines; sha256 74e88aee… recorded in STATE.json), PROTOCOL.md verbatim (548 lines), AMENDMENTS.md header.
  - Research: current stable Rust 1.100.1 / edition 2024 / resolver 3; crate versions verified via crates.io API 2026-12-11 (SOURCES.md S01–S33); PNG Third Edition (W3C REC 2025) confirmed as PNG baseline incl. APNG/HDR.
  - ARCHITECTURE.md blueprint; DECISIONS.md D001–D013.
  - Cargo workspace skeleton: rasterweave-core / -formats / -cli / -ui (ui outside default-members, MSRV 1.95; workspace MSRV 1.88). `cargo check` clean (exit 0, no warnings).
  - STATE.json roadmap: 89 features (F001–F089), tiers 1–3, dependency-ordered; 3 optional.
  - Mutation inventory: 13 shards, 430 entries (427 UNIMPLEMENTED, 3 N/A); FORMAT_MATRIX.md initialized for 19 format rows.
  - init.sh installs Rust (worked: rustc/cargo 1.100.1) and runs skeleton cargo check.
- **Important discoveries:** egui/eframe 0.38 MSRV is 1.95 (ui crate overrides workspace MSRV 1.88); rand_chacha is at 0.10, sha2 at 0.11, weezl 0.2.1 (MSRV 1.88) — pins updated accordingly; `qoi` crate stale since 2022 → own QOI impl; cargo 1.100 has unused-dependency lints (allowed during skeleton phase via workspace lints); no pure-Rust JPEG 2000/JBIG2/HEVC decoder known → per-format decode-strategy features (D010).
- **Current blockers:** none. GUI runtime and fuzzing are user-local checks (TEST_PLAN.md).
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F002 — implement `rasterweave-core` document model: immutable original buffer (Arc<[u8]>), append-only add buffer, Piece/piece-table materialization, checked u64 addressing (usize::try_from), original↔current OffsetMap; targeted tests for materialize round-trip and insert/delete/replace piece math; `cargo check` + run those tests; then continue F003 (span tree) in dependency order.
