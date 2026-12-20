# SOURCES — research log

Each entry: ID, URL, title, date accessed (`date -u +%F`),⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ topic/format, main takeaway, linked decisions.
Access status: CONFIRMED = fetched or returned with content this run;⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ REFERENCE = canonical URL recorded for implementation sessions,⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ not fetched this run (verify details then).︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ Never re-fetch a recorded URL unless an update is genuinely necessary.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢

## Toolchain and architecture

- **S01** — https://blog.rust-lang.org/2025/02/20/Rust-1.85.0/ — "Announcing Rust 1.85.0 and Rust 2024" — accessed 2026-12-11 — CONFIRMED (search). Rust 2024 edition stable since 1.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭85.‭0 (2025-02-20). → D004.
- **S02** — https://doc.rust-lang.org/edition-guide/rust-2024/cargo-resolver.html — "Cargo: Rust-version aware resolver" — accessed 2026-12-11 — CONFIRMED (search). `edition = "2024"` implies `resolver = "3"` (MSRV-aware dependency resolution).⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ → D004.
- **S03** — https://rust-lang.github.io/rfcs/3537-msrv-resolver.html — RFC 3537 MSRV-aware resolver — accessed 2026-12-11 — CONFIRMED (search). Resolver v3 default with edition 2024;︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ respects `rust-version`.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ → D004.
- **S04** — https://crates.io/api/v1/crates/ (per-crate API) — crates.︎io registry metadata — accessed 2026-12-11 — CONFIRMED (fetched). Current stable versions / MSRV / license:

  | crate | version | MSRV | license | note |
  |---|---|---|---|---|
  | image | 0.25.10 | 1.88.0 | MIT OR Apache-2.0 | umbrella; optional differential use only; F030 compositing oracle (oracle-gif-composite) — source inspected 2026-12-18: GifFrameIterator starts transparent, ignores LSD background for web compat, disposal Background->transparent / Any+Keep leave / Previous restore |
  | png | 0.18.1 | 1.73 | MIT OR Apache-2.0 | PNG oracle |
  | zune-jpeg | 0.5.15 | 1.77.1 | MIT OR Apache-2.0 OR Zlib | JPEG oracle (0.5.16-rc3 newest) |
  | image-webp | 0.2.5 | 1.80.1 | MIT OR Apache-2.0 | WebP oracle, updated 2026-12-02 |
  | gif | 0.14.2 | 1.62 | MIT OR Apache-2.0 | GIF oracle |
  | tiff | 0.11.3 | 1.85.0 | MIT | TIFF oracle |
  | jxl-oxide | 0.12.6 | (unset) | MIT OR Apache-2.0 | pure-Rust JXL decoder |
  | weezl | 0.2.1 | 1.88.0 | MIT OR Apache-2.0 | LZW (GIF/TIFF) |
  | flate2 | 1.1.11 | 1.67.0 | MIT OR Apache-2.0 | zlib; rust_backend = miniz_oxide |
  | miniz_oxide | 0.9.1 | (unset) | MIT OR Zlib OR Apache-2.0 | safe-Rust inflate/deflate |
  | rand_chacha | 0.10.0 | 1.85 | MIT OR Apache-2.0 | ChaCha8 seeded RNG |
  | sha2 | 0.11.3 | 1.88 | MIT OR Apache-2.0 | SHA-256 (digest 0.11 API) |
  | serde | 1.0.230 | 1.71 | MIT OR Apache-2.0 | |
  | serde_json | 1.0.157 | 1.71 | MIT OR Apache-2.0 | |
  | clap | 4.6.10 | 1.85 | MIT OR Apache-2.0 | CLI derive |
  | egui | 0.38.0 | 1.95 | MIT OR Apache-2.0 | released 2026-12-01 |
  | eframe | 0.38.0 | 1.95 | MIT OR Apache-2.0 | native + WASM |
  | thiserror | 2.0.21 | 1.77 | MIT OR Apache-2.0 | typed errors |
  | proptest | 1.12.0 | 1.88 | MIT OR Apache-2.0 | optional property tests |
  | exr | 1.74.3 | 1.83.0 | BSD-3-Clause | optional OpenEXR |
  | qoi | 0.4.1 | 1.61.0 | MIT/Apache-2.0 | last release 2022 — prefer own QOI impl |
  | bytemuck | 1.25.2 | (unset) | Zlib OR Apache-2.0 OR MIT | safe pixel-buffer casts |

  → D003, D004, D005, D006, D007, D008, D011.
- **S05** — https://static.rust-lang.org/dist/channel-rust-stable.toml — Rust stable channel manifest — accessed 2026-12-11 — CONFIRMED (fetched). Stable channel dated 2026-11-27;︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ exact installed version recorded in TEST_PLAN.︍md after init.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪sh.︌ → D004.︍
- **S30** — https://code.visualstudio.com/blogs/2018/03/23/text-buffer-reimplementation — "Text Buffer Reimplementation" (VS Code) — accessed 2026-12-11 — CONFIRMED (search). Piece table over original + append-only add buffer;︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ piece-tree caching; basis for RasterWeave's edit representation.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ → D002.

## Format specifications

- **S06** — https://www.w3.org/TR/png-3/ — PNG Specification Third Edition (W3C REC 2025-06-24) — accessed 2026-12-11 — CONFIRMED (search). Third Edition adds APNG (acTL/fcTL/fdAT) and HDR (cICP, mDCV, cLLI); supersedes PNG 1.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯2/2nd ed for new work.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ → PNG adapter scope.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪
- **S07** — https://www.w3.org/news/2025/portable-network-graphics-png-specification-third-edition-is-now-a-w3c-recommendation/ — REC announcement — accessed 2026-12-11 — CONFIRMED (search).
- **S08** — https://www.itu.int/rec/T-REC-T.81/en — ITU-T T.81 / ISO 10918-1 (JPEG) — accessed 2026-12-11 — REFERENCE. Normative JPEG: markers, SOF variants, DQT/DHT, scans, restart, arithmetic coding.
- **S09** — https://www.w3.org/Graphics/JPEG/jfif3.pdf — JFIF 1.02 — accessed 2026-12-11 — REFERENCE. APP0 structure, density, embedded thumbnail.
- **S10** — https://www.w3.org/Graphics/GIF/spec-gif89a.txt — GIF89a — accessed 2026-12-11 — REFERENCE. Blocks, extensions, LZW, GCE, NETSCAPE looping is a de-facto app extension.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡
- **S11** — https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf — TIFF Revision 6.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠0 — accessed 2026-12-11 — CONFIRMED (search). IFD/tag framework, strips/tiles, compression tags.
- **S12** — https://www.awaresystems.be/imaging/tiff/bigtiff.html — BigTIFF — accessed 2026-12-11 — REFERENCE. Magic 43, 8-byte offsets/counts.
- **S13** — https://www.cipa.jp/e/std/history_sec.html — CIPA standards history (pointer verified) — accessed 2026-12-11 — CONFIRMED (search). Exif 3.‎0 = DC-008-Translation-2023 (UTF-8 support); PDF: https://www.cipa.jp/std/documents/e/DC-008-Translation-2023-E.pdf (REFERENCE).
- **S14** — https://developers.google.com/speed/webp/docs/riff_container — WebP RIFF container — accessed 2026-12-11 — REFERENCE. VP8 /VP8L/VP8X, ANIM/ANMF, ALPH, ICCP/EXIF/XMP chunks, pad byte.
- **S15** — https://developers.google.com/speed/webp/docs/webp_lossless_bitstream_specification — WebP lossless bitstream — accessed 2026-12-11 — REFERENCE. VP8L transforms, prefix/Huffman meta-codes, color cache.
- **S16** — https://datatracker.ietf.org/doc/html/rfc6386 — VP8 bitstream (RFC 6386) — accessed 2026-12-11 — REFERENCE. Lossy frame tag,​​​​​​​​​​​​​​​​​​ partitions, bool coding.
- **S17** — https://aomediacodec.github.io/av1-avif/ — AVIF specification — accessed 2026-12-11 — REFERENCE. AV1 in ISOBMFF/HEIF; av1C, colr, pixi, alpha auxl, grid.
- **S18** — https://nokiatech.github.io/heif/technical.html — HEIF technical overview (ISO/IEC 23008-12) — accessed 2026-12-11 — REFERENCE. meta/iloc/iinf/iprp/iref item model.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠
- **S19** — https://github.com/tirr-c/jxl-oxide — jxl-oxide (pure-Rust JPEG XL decoder) — accessed 2026-12-11 — CONFIRMED (search). Spec-conforming decoder; usable as oracle;︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ ISO 18181 is normative (paywalled); overview https://jpeg.org/jpegxl/ (REFERENCE).
- **S20** — https://jpeg.org/jpeg2000/ — JPEG 2000 overview (ISO/IEC 15444-1) — accessed 2026-12-11 — REFERENCE. JP2 boxes + codestream markers.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊
- **S21** — https://www.itu.int/rec/T-REC-T.88/en — ITU-T T.88 / ISO 14492 (JBIG2) — accessed 2026-12-11 — REFERENCE. Segments, MQ arithmetic coding.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭
- **S22** — https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader — BITMAPINFOHEADER (+ related wingdi docs) — accessed 2026-12-11 — REFERENCE. DIB header variants,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ masks, RLE.
- **S23** — https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10) — ICO format ("Icons") — accessed 2026-12-11 — REFERENCE. ICONDIR/ICONDIRENTRY, CUR hotspots, PNG-in-ICO.
- **S24** — https://www.color.org/specification/ICC.1-2022-05.pdf — ICC.1:2022 (profile v4.4) — accessed 2026-12-11 — REFERENCE. Profile header + tag table;⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ v2 profiles still widespread.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌
- **S25** — https://github.com/adobe/XMP-Toolkit-SDK/blob/main/docs/XMPSpecificationPart1.pdf — XMP Specification Part 1 — accessed 2026-12-11 — REFERENCE. RDF/XML packet model;⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ extended XMP in JPEG APP1.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤
- **S26** — https://qoiformat.org/qoi-specification.pdf — QOI specification — accessed 2026-12-11 — REFERENCE. Simple op stream;‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ own implementation preferred over stale `qoi` crate (S04).
- **S27** — https://floyd.lbl.gov/deskrad/help_html/theradiancergbeformat.htm — The Radiance RGBE Format — accessed 2026-12-11 — CONFIRMED (search). Shared-exponent RGBE; RLE scanlines; float/HDR sample vehicle.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉
- **S28** — https://github.com/DEAKSoftware/Truevision-TGA — Truevision TGA 2.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍0 spec mirror — accessed 2026-12-11 — CONFIRMED (search). Five file areas incl.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ developer/extension areas.
- **S29** — https://netpbm.sourceforge.net/doc/ppm.html (+ pam.html) — PNM/PAM formats — accessed 2026-12-11 — REFERENCE. P1–P7 headers, whitespace/comments, tupletype.
- **S31** — https://www.memorysafety.org/blog/porting-c-to-rust-for-av1/ — rav1d (dav1d ported to Rust) — accessed 2026-12-11 — CONFIRMED (search). Candidate AV1 oracle for AVIF/HEIF preview (F066); safe-intrinsics fork https://github.com/imazen/rav1d-safe exists. Evaluate build cost before adopting.​​​​​​​​​​​​​​​​​​
- **S32** — https://crates.io/crates/jxl-oxide — jxl-oxide 0.12.6 (2026-05-29) — accessed 2026-12-11 — CONFIRMED (search).
- **S33** — https://crates.io/crates/eframe — eframe/egui 0.38.0 (2026-12-01) — accessed 2026-12-11 — CONFIRMED (search). MSRV 1.95; native + web from one codebase.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ → D005.

- **S34** — https://github.com/webmproject/libwebp/blob/master/src/dec/vp8_dec.c — libwebp VP8 frame/partition parser (reference implementation) — accessed 2026-12-20 — CONFIRMED (raw fetched). `ParsePartitions`: the n−1 × uint24 LE size table is read right AFTER partition 0 (`buf += partition_length` first); n = 1<<log2 coefficient partitions, first n−1 sized from the table, last = remainder. Settled the F045 layout contradiction (D050); ParseFilterHeader/ParseSegmentHeader order corroborates S16 Annex A. S16 §3/§9.5 re-consulted the same day for the prose side.

## To investigate during implementation (not yet sourced)
- ISO/IEC 21496-1 gain-map metadata (AVIF/HEIF HDR) — investigate at F065.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮
- APNG details now inside S06 (Third Edition); old Mozilla APNG spec is historical only.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃
- PNG private/ancillary chunk registrations (e.g. caNv, prVW) — discover from fixtures/corpus.
- DNG private tags,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ HEIC sequence tracks,︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ JPEG XL jbrd — discover at the relevant adapter features.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮
