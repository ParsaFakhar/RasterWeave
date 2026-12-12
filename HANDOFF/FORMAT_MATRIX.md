# FORMAT_MATRIX — format coverage (table-only)

| Code | Meaning |
|---|---|
| NO | not implemented yet; planned (feature id in cell) |
| PARTIAL | implemented in part; see inventory shard |
| YES | implemented and verified |
| N/A | not applicable to this format |
| OPT | optional feature; never blocks completion |

Status at Run 1 (2026-12-11): architecture phase — no product code exists;‪‪‪‪‪ all capabilities NO.⁡⁡⁡⁡⁡ Raw editing is format-agnostic once core F002/F006 land (applies to each row).︂︂︂︂︂

Update Run 4 (2026-12-12): core F002–F013 done (raw editing format-agnostic).︇︇︇︇ PNG structural parse YES (F014, 14 tests); PNG serialize PARTIAL (lossless materialize; export flow F023).‭‭‭‭ F015: critical-chunk field editing + chunk ops with Preserve-mode ordering enforcement.⁠⁠⁠⁠ F016: CRC/length policy engine on export (recalc/preserve/explicit) + ancillary ordering rules.⁪⁪⁪⁪ F017: all ancillary schemas + Latin-1 editing + discovered sTER/oFFs/sCAL/pCAL/dSIG/fRAc (42 formats tests).⁤⁤⁤⁤

Update Run 7 (2026-12-12): F023 done — PNG export/reopen flow verified end-to-end: combined structural (insert/delete/reorder) + metadata (tEXt/gAMA/IHDR) + IDAT raw payload replace + pixel session exports under Preserve (CRC/length/Adler fixups) and Structural (inconsistencies preserved and reported) policies; session JSON save/load + replay with original-hash verification (forced path warns);︈ png-crate oracle decodes the combined export (3x2 RGB8, edited sample). 103 formats tests (106 with oracle-png) + 107 core tests,‎ zero warnings.

Update Run 6 (2026-12-12): F022 done — APNG acTL/fcTL/fdAT schemas + frame model,︂ cross-chunk validation (frame count, sequence continuity, ordering, per-frame data), and frame ops (renumber/delete/duplicate/move/insert) as atomic RawReplace + re-parse.︉ 99 formats + 107 core tests.︊

Update Run 5 (2026-12-12): F018 done — zlib CMF/FLG bit-field editing + check issues,︋︋︋ deflate block inspection API (stored/fixed/dynamic), IDAT concat view + split/merge ops, adler32 field + png.⁭⁭⁭adler32 policy (Preserve/Explicit; Recalculate gated on F019).︍︍︍ Fixtures now decode-valid (flate2 dev-dep). 54 formats + 107 core tests.︊︊︊

| Format | Structural parse | Raw edit | Field edit | Compressed access | Pixel/sample edit | Metadata edit | Animation/aux | Serialize/export |
|---|---|---|---|---|---|---|---|---|
| PNG (+APNG, PNG3 HDR) | YES (F014) | YES (core F006) | YES (F015–F017) | PARTIAL (F018 zlib/deflate inspect + IDAT concat/split/merge; F019 tolerant inflate + filters 0–4 + Adam7 + RGBA8 preview + adler recalc; F020 re-encode with filter/zlib choice; F021 filtered-stream layout + selector/residual editing) | PARTIAL (F019 tolerant decoder; F020 native pixel/palette-index editing + explicit-lossy RGBA8) | PARTIAL (text/color F017; EXIF F052, ICC F053) | YES (F022: acTL/fcTL/fdAT schemas, frame model + cross-chunk validation, renumber/delete/duplicate/move/insert frame ops) | YES (F023 export flow: policy serialize + reopen + session sidecar; combined structural+metadata+payload+pixel smoke verified; oracle differential under oracle-png) |
| JPEG | NO (F031) | NO (F006) | NO (F032/F035) | NO (F033) | NO (F036/F037) | NO (F034/F052–F054) | N/A | NO (F031) |
| GIF | NO (F027) | NO (F006) | NO (F028) | NO (F029) | NO (F030) | NO (F028/F054) | NO (F028/F030) | NO (F027) |
| BMP | NO (F024) | NO (F006) | NO (F025) | NO (F026 RLE) | NO (F026) | NO (F025 V4/V5) | N/A | NO (F024) |
| TIFF/EXIF (+BigTIFF) | NO (F048) | NO (F006) | NO (F049) | NO (F050) | NO (F051) | NO (F052–F054) | NO (pages F049) | NO (F048) |
| WebP | NO (F042) | NO (F006) | NO (F043–F045) | NO (F044/F045) | NO (F046) | NO (F047) | NO (F047) | NO (F042) |
| ICO/CUR | NO (F055) | NO (F006) | NO (F055) | NO (via PNG/BMP) | NO (F056) | N/A | NO (multi-entry F055) | NO (F055) |
| HEIF/HEIC | NO (F063/F064) | NO (F006) | NO (F064) | NO (opaque hvcC/mdat) | NO (F066 strategy) | NO (F064/F052) | NO (F064 items) | NO (F063) |
| AVIF | NO (F063/F065) | NO (F006) | NO (F065) | NO (opaque av1C/mdat) | NO (F066 strategy) | NO (F065) | NO (F065 grid/avis/gainmap) | NO (F063) |
| JPEG XL | NO (F067) | NO (F006) | NO (F068) | NO (F067 spans) | NO (F069 strategy) | NO (F067 Exif/xml) | NO (F068 anim header) | NO (F067) |
| JPEG 2000 | NO (F070) | NO (F006) | NO (F071) | NO (F071 packets) | NO (F072 strategy) | NO (F070 xml/uuid) | N/A (multi-tile F071) | NO (F070) |
| JBIG2 | NO (F073) | NO (F006) | NO (F074) | NO (F073 MQ spans) | NO (F074 strategy) | N/A | NO (pages/striping F073) | NO (F073) |
| TGA | NO (F075) | NO (F006) | NO (F075) | NO (F075 RLE) | NO (F075) | NO (ext area) | N/A | NO (F075) |
| PNM/PAM | NO (F076) | NO (F006) | NO (F076) | N/A | NO (F076) | NO (comments) | N/A | NO (F076) |
| QOI | NO (F077) | NO (F006) | NO (F077) | NO (F077 ops) | NO (F077) | N/A | N/A | NO (F077) |
| Radiance HDR | NO (F078) | NO (F006) | NO (F078) | NO (F078 RLE) | NO (F078 float) | NO (F078 vars) | N/A | NO (F078) |
| PSD/PSB | NO (F079) | NO (F006) | NO (F079) | NO (F079 RLE/zip) | NO (F079 best-effort) | NO (F079 resources) | NO (layers F079) | NO (F079) |
| DDS | NO (F081) | NO (F006) | NO (F081) | NO (BCn raw) | NO (F081 uncompressed) | N/A | NO (mipmaps F081) | NO (F081) |
| OpenEXR (OPT) | NO (F080 OPT) | NO (F006) | NO (F080 OPT) | NO (F080 OPT) | NO (F080 OPT) | NO (F080 OPT) | NO (parts OPT) | NO (F080 OPT) |

| Format | Oracle decoder (valid files) | Lenient decoder plan | Decode status | Known limitations (current) |
|---|---|---|---|---|
| PNG | png 0.18.1 | own tolerant inflate + filters + Adam7 + RGBA8 (F019) | NO | none structural; zlib/deflate inspection F018; adler recalc from decoded bytes F019 |
| JPEG | zune-jpeg 0.5.15 | own tolerant baseline Huffman+IDCT (F036); progressive later | NO | arithmetic/lossless decode strategy pending |
| GIF | gif 0.14.2 / weezl 0.2.1 | own tolerant LZW (F029) | NO | — |
| BMP | image 0.25.10 (OPT) | own decoder incl. RLE4/8 (F026) | NO | embedded PNG/JPEG BMP opaque |
| TIFF/EXIF | tiff 0.11.3 | own uncompressed/PackBits/LZW/Deflate (F051) | NO | JPEG/CCITT-in-TIFF decode pending |
| WebP | image-webp 0.2.5 | own tolerant VP8L; VP8 oracle-first (F046) | NO | VP8 tolerant decode pending |
| ICO/CUR | via BMP/PNG | via BMP/PNG engines (F056) | NO | — |
| HEIF/HEIC | none adopted yet | strategy F066 (HEVC oracle feasibility) | NO | HEVC decode likely oracle-less; document |
| AVIF | rav1d candidate (S31) | strategy F066 | NO | build cost/MSRV evaluation pending |
| JPEG XL | jxl-oxide 0.12.6 | oracle preview; mutated-file behavior measured (F069) | NO | no pure-Rust encoder known; pixel re-encode limit |
| JPEG 2000 | none known pure-Rust | strategy F072 | NO | decode may remain unsupported; document |
| JBIG2 | none known pure-Rust | MQ feasibility F074 | NO | decode may remain unsupported; document |
| TGA/PNM/QOI/HDR | image (OPT) | own decoders (F075–F078) | NO | — |
| PSD/PSB | none | composite best-effort (F079, D013) | NO | zip/RLE channel decode partial scope |
| DDS | none | uncompressed only; BCn raw (F081, D013) | NO | BCn pixel decode documented limit |
| OpenEXR | exr 1.74.3 (OPT) | oracle (F080 OPT) | NO | optional |
