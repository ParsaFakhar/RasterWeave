# INVENTORY — PNG (incl. APNG, PNG Third Edition)

Code: `png/{parse,fields,chunks,ancillary,zlib,idat,decode,pixels,filters,apng,export}.rs` (F014–F023 done).
Spec: W3C PNG Third Edition (S06/S07) — includes APNG + HDR chunks;︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ zlib RFC 1950,⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ deflate RFC 1951.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎
Ops legend: I R S N D U O L B T V X (see core.md). Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| P01 | A | Signature (8 bytes) | signature node + magic field; mismatch flagged, walk continues (parse.rs) | I R S B | IMPLEMENTED |
| P02 | B | Chunk walk/ordering | total chunk walk; length/type/data/CRC spans; ordering basics (parse.rs) | I O | IMPLEMENTED |
| P03 | B | Unknown/private chunks | unknown/private verbatim; ancillary/private/reserved/safe_to_copy bit fields | I R N D U O | IMPLEMENTED |
| P04 | B | IEND + trailing data | IEND node; post-IEND bytes as Trailing node + info issue | I R S T | IMPLEMENTED |
| P05 | B | Truncated/incomplete chunks | truncated chunks Malformed+issues; every-truncation totality test | I | IMPLEMENTED |
| P06 | C | Chunk length field | length field + png.chunk_length policy (recalc from span/preserve/explicit) on export | I R S L | IMPLEMENTED |
| P07 | R | Chunk CRC32 | CRC inspect/verify + png.chunk_crc policy (recalc/preserve/explicit); bad CRC kept in Raw | I R S | IMPLEMENTED |
| P08 | F | IHDR.width | U32 BE field; zero-dim issue; SetField edit tested | I R S V | IMPLEMENTED |
| P09 | F | IHDR.height | U32 BE field; zero-dim issue | I R S V | IMPLEMENTED |
| P10 | F/P | IHDR.bitdepth | U8 field; depth-vs-colortype validity issue | I R S V | IMPLEMENTED |
| P11 | P | IHDR.colortype | Enum field w/ names; undefined-type + combo issues | I R S V | IMPLEMENTED |
| P12 | G | IHDR.compression method | Enum field; !=0 flagged, still editable | I R S | IMPLEMENTED |
| P13 | G | IHDR.filter method | method Enum field; per-row filter bytes F021 | I R S | IMPLEMENTED |
| P14 | G | IHDR.interlace | Enum none/adam7; >1 flagged; pass layout F019 | I R S | IMPLEMENTED |
| P15 | K | PLTE entries + count | entry nodes r/g/b under data; count derived; length/count/forbidden rules | I R S N D U O L | IMPLEMENTED |
| P16 | K | tRNS (palette form) | alpha nodes; count rule incl. tRNS-before-PLTE retroactive check | I R S N D L | IMPLEMENTED |
| P17 | K | tRNS (gray/RGB form) | gray U16 / RGB 3xU16 fields; length + forbidden rules | I R S | IMPLEMENTED |
| P18 | I | IDAT chunks (multi) | idat_nodes list + concat view (idat::{idat_segments,collect_stream}, current coords); split_idat/merge_idats (single RawReplace, correct frames, contiguity enforced); raw payload replace/truncate/extend tested | I R S N D U O T | IMPLEMENTED |
| P19 | G | zlib header CMF/FLG | zlib_header node on first IDAT: cmf/flg U8 + cm/cinfo/fcheck/fdict/flevel bit fields (SetField-tested); method/window/check-bit/dict issues (zlib.rs + idat.rs) | I R S B | IMPLEMENTED |
| P20 | H | Deflate block structure | zlib::inspect_deflate API: stored LEN/NLEN + data spans, fixed/dynamic canonical-Huffman walk to EOB, HLIT/HDIST/HCLEN, block caps, truncation/tree issues; bit-granular blocks in stream coords (API-level, not tree nodes); edits via P18 raw ops; trailing-after-trailer warning | I | IMPLEMENTED |
| P21 | R | Adler-32 | adler32 U32 BE field on the IDAT holding the trailer; png.adler32 policy Preserve/Explicit/Recalculate on export (Recalculate inflates the IDAT stream and computes the true value; incomplete decode = clear Policy error); stored-vs-computed mismatch reported at parse time (`png.adler_mismatch`); trailer split across IDATs has no single-span field (concat view + raw ops) | I R S V | IMPLEMENTED |
| P22 | L | Per-row filter bytes | `filters::FilteredLayout` maps every row's selector offset (packed + Adam7); `read_filtered`/`edit_filtered`/`set_filter_selector` re-deflate + replace IDAT; selector edits change reconstruction by design, round-trip tested | I R S V | IMPLEMENTED |
| P23 | L | Filtered residuals | `filters::FilteredScanlines::residual`/`overwrite_residual`: raw filtered bytes without unfiltering; offsets validated per row; trailing inflated bytes preserved; zlib level selectable | I R S V | IMPLEMENTED |
| P24 | L | Adam7 pass layout | `decode::adam7_passes` API: 7 passes, start/step/subimage dims (PASS_DIM/DIM tables); used by decode scatter | I | IMPLEMENTED |
| P25 | J | Pixel samples 8/16-bit | `decode::decode_png` + `to_rgba8`: own tolerant inflate, filters 0–4, packed 1/2/4/8/16-bit, palette/tRNS/gray forms, 16→8 preview downscale, partial renders with issue reporting; independent of structure | I R S | IMPLEMENTED |
| P26 | J | Palette indexes | `pixels::set_palette_index` (color type 3, validates PLTE range); native sample APIs cover all depths/channels; RGBA8 projection with exact/nearest palette match incl. tRNS alpha; palette entry RGB via `set_palette_entry`, per-index alpha via `set_palette_alpha` | I R S V | IMPLEMENTED |
| P27 | J | Re-encode IDAT | `pixels::{encode_stream,edit_pixels,reencode}`: Fixed(0–4)/Adaptive/PerRow filters, zlib level 0–9 (flate2), Adam7 preserved, incomplete decodes refused, IDAT run replaced by one generated chunk (single RawReplace), tree re-parsed; pixel edits lossless by default, RGBA8 conversions require Fidelity::AllowLossy | I R S V | IMPLEMENTED |
| P28 | Q | tEXt | keyword/text Latin-1 fields; 1–79/printable/null rules; Latin-1 SetField interception | I R S N D U | IMPLEMENTED |
| P29 | Q/I | zTXt | keyword + method fields; compressed_text payload; inflate F018/F019 | I R S N D U | IMPLEMENTED |
| P30 | Q | iTXt | keyword/flag/method/lang/translated/text fields; UTF-8 validation; compressed payload | I R S N D U | IMPLEMENTED |
| P31 | N | eXIf | recognized payload; shared EXIF engine F052 | I R S N D | PARTIAL |
| P32 | K | gAMA | gamma U32; zero + length issues | I R S N D | IMPLEMENTED |
| P33 | K | cHRM | 8×U32 chromaticity fields; length issue | I R S N D | IMPLEMENTED |
| P34 | K | sRGB | rendering_intent enum; undefined-value issue | I R S N D | IMPLEMENTED |
| P35 | K/N | iCCP | profile_name/method fields + compressed_profile payload; ICC engine F053 | I R S N D | PARTIAL |
| P36 | K | sBIT | per-channel U8 by colortype; 1–depth range issues | I R S N D | IMPLEMENTED |
| P37 | F | pHYs | x/y U32 + unit enum; length issue | I R S N D | IMPLEMENTED |
| P38 | N | tIME | year U16 + 5×U8; range issues incl. leap second | I R S N D | IMPLEMENTED |
| P39 | K | bKGD | index/gray/RGB forms by colortype; index-range issue | I R S N D | IMPLEMENTED |
| P40 | K | hIST | freq U16 fields; 2×PLTE-count length rule | I R S N D | IMPLEMENTED |
| P41 | K | sPLT | name/depth fields + entry nodes (8/16-bit); ragged-length issue | I R S N D | IMPLEMENTED |
| P42 | K | cICP (PNG3 HDR) | 4×U8 fields; full-range enum | I R S N D | IMPLEMENTED |
| P43 | K | mDCV (PNG3 HDR) | 8×U16 chromaticities + 2×U32 luminance; len 24 | I R S N D | IMPLEMENTED |
| P44 | K | cLLI (PNG3 HDR) | 2×U32 light levels; len 8 | I R S N D | IMPLEMENTED |
| P45 | M | acTL | `num_frames`/`num_plays` U32 BE fields; length 8 rule; num_frames>0 issue; single-instance + before-IDAT ordering (parse.rs/apng.rs) | I R S N D | IMPLEMENTED |
| P46 | M | fcTL | 26-byte schema: seq/width/height/x/y U32, delay_num/den U16, dispose_op (0–2) + blend_op (0–1) enums; length, zero-dim, enum, canvas-bounds issues; delay_den=0 info (apng.rs) | I R S N D U O | IMPLEMENTED |
| P47 | M/I | fdAT | sequence_number U32 + opaque `frame_data` payload child under data; length>=4 + empty-payload rules; raw frame-data bytes editable (apng.rs) | I R S N D U O T | IMPLEMENTED |
| P48 | M | Frame ops | `apng::{scan_model,renumber_sequences,delete_frame,duplicate_frame,move_frame,insert_frame}`; default-image frame protected; acTL num_frames maintained/created; one atomic RawReplace + re-parse; generated APNG fixtures (13 tests) | N D U O | IMPLEMENTED |
| P49 | S | Chunk dependency rules | critical+ancillary order/dup/iCCP-sRGB rules as issues; Preserve-mode op enforcement; APNG seq F022 | I | IMPLEMENTED |
| P50 | U | Malformed variants | bad CRC/length/order/dims vs data | I V | UNIMPLEMENTED |
| P51 | B | Round-trip fixture | serialize(parse(b))==b fixture tests incl. unknown/trailing/truncated (14 tests) | X | IMPLEMENTED |
| P52 | B | sTER (registered) | stereo mode enum; discovered F017 | I R S | IMPLEMENTED |
| P53 | F | oFFs (registered) | signed x/y offsets + unit enum; discovered F017 | I R S | IMPLEMENTED |
| P54 | F | sCAL (registered) | physical scale: unit + ASCII width/height; discovered F017 | I R S | IMPLEMENTED |
| P55 | G | pCAL (registered) | calibration name/zero/max/equation/count/unit fields; params payload; discovered F017 | I R S | IMPLEMENTED |
| P56 | R | dSIG (registered) | digital signature payload opaque verbatim; discovered F017 | I R | IMPLEMENTED |
| P57 | B | fRAc (registered) | fractal payload opaque verbatim; discovered F017 | I R | IMPLEMENTED |
| P58 | B/X | Export/reopen + session sidecar | `png::export::export`: policy serialize (Preserve recalcs CRC/length/Adler; Structural/Raw preserve) + fresh parse + SessionFile capture with `bytes_match_session` flag; combined smoke = insert/delete/reorder + tEXt/gAMA/IHDR edits + IDAT raw replace + pixel edit; session JSON round-trip + replay hash verify incl. forced path; oracle-png differential (geometry+samples). Pixel edits must run while the logical doc is decode-consistent (length-changing metadata edits last) | I R S N D U O X | IMPLEMENTED |
