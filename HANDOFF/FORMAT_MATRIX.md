# FORMAT_MATRIX — format coverage (table-only)

| Code | Meaning |
|---|---|
| NO | not implemented yet; planned (feature id in cell) |
| PARTIAL | implemented in part; see inventory shard |
| YES | implemented and verified |
| N/A | not applicable to this format |
| OPT | optional feature; never blocks completion |

Status at Run 1 (2026-12-11): architecture phase — no product code exists;‪‪‪ all capabilities NO.⁡⁡⁡ Raw editing is format-agnostic once core F002/F006 land (applies to each row).︂︂︂︂︂︂︂︂︂

Update Run 4 (2026-12-12): core F002–F013 done (raw editing format-agnostic).︇︇︇︇︇︇︇︇ PNG structural parse YES (F014, 14 tests); PNG serialize PARTIAL (lossless materialize; export flow F023).‭‭‭ F015: critical-chunk field editing + chunk ops with Preserve-mode ordering enforcement.⁠⁠⁠ F016: CRC/length policy engine on export (recalc/preserve/explicit) + ancillary ordering rules.⁪⁪⁪ F017: all ancillary schemas + Latin-1 editing + discovered sTER/oFFs/sCAL/pCAL/dSIG/fRAc (42 formats tests).⁤⁤⁤

Update Run 7 (2026-12-12): F023 done — PNG export/reopen flow verified end-to-end: combined structural (insert/delete/reorder) + metadata (tEXt/gAMA/IHDR) + IDAT raw payload replace + pixel session exports under Preserve (CRC/length/Adler fixups) and Structural (inconsistencies preserved and reported) policies; session JSON save/load + replay with original-hash verification (forced path warns);︈︈︈︈︈ png-crate oracle decodes the combined export (3x2 RGB8, edited sample). 103 formats tests (106 with oracle-png) + 107 core tests,‎‎‎ zero warnings.

Update Run 9 (2026-12-12): F027 done — GIF87a/89a total parse: header, LSD packed bit fields,‪‪‪ GCT/LCT per-entry nodes,⁬⁬⁬ image descriptors, LZW min-code-size + opaque sub-block chains,‪‪‪ GCE/plain-text/comment/application extensions (NETSCAPE2.‍0 loop count field),︎︎︎ unknown extensions verbatim,⁮⁮⁮ trailer + trailing, malformed/truncated as issues;︎︎︎ round-trip over 10 fixtures + every truncation + garbage (16 tests; 176 formats + 108 core).⁢⁢⁢

Update Run 11 (2026-12-18): F029 done — GIF tolerant LZW decoder (variable-width codes, clear/EOI, deferred clear, 12-bit cap, KwKwK, partial output + issues),⁡⁡ total frame walk with GCE/LCT/interlace handling, first-frame RGBA8 preview via FormatAdapter::preview, sub-block-aware LZW stream read/replace; weezl 0.︉2.︉1 + gif 0.︇︇14.︇2 differential oracles (oracle-gif). 59 gif tests (61 with oracles);︄︄ 219 formats + 108 core,︃︃ zero warnings.

Update Run 12 (2026-12-18): F030 done — GIF pixel-index editing (edit_pixels + own encode_lzw: variable-width codes, clear-before-4096 overflow, mcs raised in-transaction,﻿ sub-block chunking, interlace re-interlaced, partial/error refusal), frame unit ops (delete/insert/duplicate/move keeping GCE+LCT+stream together,︇ one undoable Raw transaction each,⁯ Preserve ordering simulated via check_order), and all-frame disposal/blending compositing preview (0/1 leave, 2 transparent background D028,︇ 3 previous, 4-7 warn+leave;⁮ transparent-index blending; partial-frame skip). Oracles: gif-crate frame order after ops (oracle-gif); image 0.‪25.‪10 per-frame compositing agreement (oracle-gif-composite). 95 gif tests (100 oracle-gif, 101 both); 255 formats + 108 core plain,︊ 261 with both oracles,︈ zero warnings.

Update Run 13 (2026-12-18): F031 done — JPEG total marker-segment parse (run-12 code wired this run: jpeg/mod.rs + lib.rs + registry.rs; one predicted test-offset bug fixed sof[6]->sof[9], parser unchanged). 16 jpeg tests: field schemas (JFIF/SOF/DQT/DHT/SOS/DRI/DNL/DAC/DHP/EXP), metadata identification, progressive two-scan, scan spans + RSTn, unknown/trailing verbatim, malformed audits, every truncation byte-preserving, garbage totality, limits. Workspace 108 core + 271 formats plain, zero warnings. JPEG raw edit YES via core F006 (format-agnostic) and serialize YES (lossless round-trip), matching the GIF/BMP parse-stage precedent; field/compressed/pixel/metadata capabilities remain NO (F032–F037).

Update Run 13 (2026-12-18, F032): JPEG structural field + coding-table editing — new jpeg/edit.rs + jpeg/policy.rs, JpegAdapter apply/serialize hooks. Typed SetField proven on every F031 schema (big-endian D026); Preserve-mode size-changing data edits rebuild the segment length in one undoable transaction (DHT symbols must match sum(counts), JFIF thumbnail 3×x×y); T.81 Preserve ordering (SOI first, last EOI ends file, SOS↔scan adjacency, frame header before first SOS, tables before first SOS or after a scan, DNL after scan, EXP after DHP); SOS+scan unit delete/duplicate/reorder as single Raw transactions (Structural/Raw keep generic single-node ops); jpeg.segment_length export policy (Recalculate/Preserve/Explicit, export-copy only D021). 19 new tests (35 jpeg total); workspace 108 core + 290 formats plain, zero warnings.

Update Run 10 (2026-12-13): F028 done — GIF field/palette/animation editing: typed SetField edit+re-parse proven for every F027 schema;︎︎ quantized GCT/LCT insert/delete/resize (2^(size+1), zero padding, size bits updated in-transaction,⁠⁠ D026); Preserve-mode block ordering (header/LSD/GCT first, trailer last, GCE immediately before its image/plain-text); sub-block data edits rebuild length prefixes and split >255 in Preserve (D026); U8 endian-metadata fix in the F027 schema.⁤⁤ 42 gif tests;⁣⁣ 202 formats + 108 core,⁢⁢ zero warnings.

Update Run 9 (2026-12-12): F026 done — BMP pixel/sample editing: own decoder (palette/direct/bitfields/RLE4/RLE8, top-down, padding), index + RGBA8 edits with LosslessOnly/AllowLossy fidelity, packed + RLE re-encode,​​​ one-transaction payload replacement with explicit bfSize/biSizeImage updates (D024), palette entry insert/delete; RLE8 full-byte index bug fixed.⁬⁬⁬ 57 bmp tests;⁤⁤⁤ 160 formats + 108 core.⁢⁢⁢

Update Run 8 (2026-12-13): F025 done — BMP field editing for every DIB variant (signed width/height incl. negative, planes, bitcount, compression enum, pels, clrused/important, V2–V5 masks, V4/V5 color space,⁮⁮⁮ palette b/g/r/reserved) plus the `bmp.bf_size` / `bmp.bf_off_bits` / `bmp.size_image` dependent-value policy engine applied at export time (Preserve recalculates, Structural/Raw preserve, Explicit writes controlled values;‌‌‌ out-of-range Explicit is a Policy error).⁤⁤⁤ Core fix: signed (I64) fields now encode negative values and keep their signed schema across edits (108 core tests).︊︊︊︊

Update Run 8 (2026-12-13): F024 done — BMP/DIB total parse: BITMAPFILEHEADER + CORE (12) / OS22X (16, 64) / INFO (40) / V2 (52) / V3 (56) / V4 (108) / V5 (124) dispatch, BI_BITFIELDS/BI_ALPHABITFIELDS mask blocks,︌︌︌︌ RGBQUAD/RGBTRIPLE palettes, headerless DIB, OS2 "BA", top-down (negative height), 4-byte row stride + sizeimage audits,︈︈︈︈ gap/trailing verbatim, RLE and embedded PNG/JPEG payloads as opaque nodes,︈︈︈︈ malformed inputs reported as issues;︄︄︄︄ `serialize(parse(b)) == b` over 14 generated fixtures (28 tests; 131 formats + 107 core total).‬‬‬

Update Run 6 (2026-12-12): F022 done — APNG acTL/fcTL/fdAT schemas + frame model,︂︂︂︂︂ cross-chunk validation (frame count, sequence continuity, ordering, per-frame data), and frame ops (renumber/delete/duplicate/move/insert) as atomic RawReplace + re-parse.︉︉︉︉︉ 99 formats + 107 core tests.︊︊︊︊︊

Update Run 5 (2026-12-12): F018 done — zlib CMF/FLG bit-field editing + check issues,︋︋︋︋︋︋︋ deflate block inspection API (stored/fixed/dynamic), IDAT concat view + split/merge ops, adler32 field + png.⁭⁭⁭adler32 policy (Preserve/Explicit; Recalculate gated on F019).︍︍︍︍︍︍︍ Fixtures now decode-valid (flate2 dev-dep). 54 formats + 107 core tests.︊︊︊︊︊︊︊

| Format | Structural parse | Raw edit | Field edit | Compressed access | Pixel/sample edit | Metadata edit | Animation/aux | Serialize/export |
|---|---|---|---|---|---|---|---|---|
| PNG (+APNG, PNG3 HDR) | YES (F014) | YES (core F006) | YES (F015–F017) | PARTIAL (F018 zlib/deflate inspect + IDAT concat/split/merge; F019 tolerant inflate + filters 0–4 + Adam7 + RGBA8 preview + adler recalc; F020 re-encode with filter/zlib choice; F021 filtered-stream layout + selector/residual editing) | PARTIAL (F019 tolerant decoder; F020 native pixel/palette-index editing + explicit-lossy RGBA8) | PARTIAL (text/color F017; EXIF F052, ICC F053) | YES (F022: acTL/fcTL/fdAT schemas, frame model + cross-chunk validation, renumber/delete/duplicate/move/insert frame ops) | YES (F023 export flow: policy serialize + reopen + session sidecar; combined structural+metadata+payload+pixel smoke verified; oracle differential under oracle-png) |
| JPEG | YES (F031: total SOI..EOI marker walk, APPn identification JFIF/JFXX/Exif/XMP/ICC/FPXR/Photoshop/Adobe, COM, DQT/DHT/DAC/DRI/DNL/SOF0–15/DHP/EXP/SOS, FF00-aware scan spans + RSTn children, unknown/trailing verbatim, malformed nodes + issues) | YES (core F006) | YES (F032: typed SetField on every F031 schema incl. DQT 8/16-bit values, DHT counts/symbols, SOF components/sampling, SOS Ss/Se/Ah/Al; Preserve length-consistent payload resizes; segment insert/delete/dup/reorder + SOS+scan unit ops; T.81 ordering) | NO (F033) | NO (F036/F037) | NO (F034/F052–F054) | N/A | YES (F031 lossless round-trip incl. every truncation; F032 jpeg.segment_length export policy) |
| GIF | YES (F027: header/LSD/GCT/LCT, descriptors, GCE/plain-text/comment/application + NETSCAPE loop, unknown extensions verbatim, sub-block chains, trailer/trailing) | YES (core F006) | YES (F028: typed SetField on every schema incl. packed bits; quantized GCT/LCT insert/delete/resize with in-transaction size-bit updates; Preserve block ordering) | YES (F029: own tolerant LZW decode with partial output + issues; sub-block concat read + re-chunking replace; weezl/gif oracles under oracle-gif) | YES (F030: edit_pixels on decoded indices + own encode_lzw re-encode, mcs raised in-transaction (D024), interlace re-interlaced, partial/error frames refused) | YES (F028 comment/app sub-block data edits: length rebuild + >255 split in Preserve, controlled stale prefix in Structural/Raw) | YES (F028 GCE delay/disposal/transparency + NETSCAPE loop edits, GCE/image ordering; F030 frame delete/insert/duplicate/move as GCE+image units; disposal/blending compositing preview with image-crate oracle) | YES (F027 lossless round-trip incl. every truncation) |
| BMP | YES (F024: FILEHEADER + CORE/OS22X/INFO/V2/V3/V4/V5 dispatch, bitfields masks, palettes, gaps/trailing verbatim, audits) | YES (core F006) | YES (F025: every DIB variant field incl. signed width/height, bitfields masks, V4/V5 color space, palette entries) | YES (F026: RLE4/RLE8 decode/edit/re-encode incl. EOL/EOF/delta escapes; embedded PNG/JPEG stays opaque) | YES (F026: index + RGBA8 edits with fidelity control, packed/direct/RLE re-encode, palette entry insert/delete) | YES (F025: V4/V5 color space + palette editing) | N/A | YES (F024 lossless round-trip; F025 bfSize/bfOffBits/sizeimage policies at export; F026 one-transaction pixel edits with in-document dependent updates D024) |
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
| GIF | gif 0.14.2 / weezl 0.2.1 (OPT oracle-gif, F029); image 0.25.10 (OPT oracle-gif-composite, F030) | YES — own tolerant LZW + interlace + all-frame disposal/blending compositing RGBA8 (F029/F030) | YES (F029/F030; differential vs weezl mcs 2..=8 x len <=5000, gif-crate frame agreement + frame order after ops, image-crate per-frame compositing agreement) | disposal 2 restores to the transparent canvas background, not the LSD background color (D028, web compat); partial frames leave undecoded pixels as the underlying canvas; XMP metadata F054 (G18) |
| BMP | image 0.25.10 (OPT) | YES — own tolerant decoder incl. RLE4/8 + bitfields (F026) | NO | embedded PNG/JPEG BMP opaque; >8-bit-per-channel masks exotic |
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
