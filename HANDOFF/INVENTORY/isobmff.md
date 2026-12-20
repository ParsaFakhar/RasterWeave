# INVENTORY — ISOBMFF: HEIF / HEIC / AVIF

Planned code: `crates/rasterweave-formats/src/isobmff/{parse,boxes}.rs` (F063), `heif.rs`/`avif.rs` (F064–F066).
Spec: ISO/IEC 23008-12 via S18,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ AVIF (S17), AV1 (rav1d candidate S31);︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ gain maps ISO 21496-1 (to investigate).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| H01 | B/C | Box size/type | u32 size; type FourCC | I R S L | UNIMPLEMENTED |
| H02 | C | largesize (size==1) | u64 extended size | I R S | UNIMPLEMENTED |
| H03 | C | size==0 to-EOF | last-box semantics | I R S | UNIMPLEMENTED |
| H04 | B | uuid extended type | 16-byte usertype | I R S | UNIMPLEMENTED |
| H05 | P | FullBox version/flags | | I R S B | UNIMPLEMENTED |
| H06 | A | ftyp major/minor/brands | heic/mif1/avif/avis… | I R S N D | UNIMPLEMENTED |
| H07 | B | meta container | FullBox; children | I R S | UNIMPLEMENTED |
| H08 | P | hdlr handler type | pict/auxv… | I R S | UNIMPLEMENTED |
| H09 | D | pitm primary item id | | I R S | UNIMPLEMENTED |
| H10 | E/B | iinf/infe | item count, ids, types, names | I R S N D U O | UNIMPLEMENTED |
| H11 | D/C | iloc | offset/length sizes, base offset, extents | I R S | UNIMPLEMENTED |
| H12 | D | Item offset/extent repair | recalc after any edit shifting mdat | S | UNIMPLEMENTED |
| H13 | I | idat inline item data | | I R S T | UNIMPLEMENTED |
| H14 | I | mdat payload | opaque spans; raw ops | I R S T | UNIMPLEMENTED |
| H15 | B | iprp/ipco | property container + ordered properties | I R S N D U O | UNIMPLEMENTED |
| H16 | F | ispe | image spatial extents (dims) | I R S V | UNIMPLEMENTED |
| H17 | G | av1C | AV1 config: profile/level/tier, flags | I R S | UNIMPLEMENTED |
| H18 | G | hvcC | HEVC config opaque (HEIC) | I R S | UNIMPLEMENTED |
| H19 | K | colr nclx | primaries/transfer/matrix/full-range | I R S | UNIMPLEMENTED |
| H20 | K/N | colr rICC/prof | ICC via F053 | I R S | UNIMPLEMENTED |
| H21 | P | pixi | per-channel bit depths | I R S | UNIMPLEMENTED |
| H22 | F | clap/irot/imir | crop, rotation, mirror | I R S N D | UNIMPLEMENTED |
| H23 | E/S | ipma associations | property<->item links, essential bit | I R S N D | UNIMPLEMENTED |
| H24 | S | iref references | dimg/thmb/cdsc/auxl/prem | I R S N D O | UNIMPLEMENTED |
| H25 | O/F | Grid derivation | dimg refs, rows/cols, output dims | I R S | UNIMPLEMENTED |
| H26 | O/J | Alpha auxiliary | auxl/urn prem, ALTR | I R S | UNIMPLEMENTED |
| H27 | O/K | Gain map items | ISO 21496-1 tmap (investigate F065) | I R S | UNIMPLEMENTED |
| H28 | N | Exif item | via F052 (tiff header offset quirk) | I R S N D | UNIMPLEMENTED |
| H29 | N | mime/XMP item | via F054 | I R S N D | UNIMPLEMENTED |
| H30 | O | Thumbnails | thmb refs | I R S N D | UNIMPLEMENTED |
| H31 | M | Animated avis sequences | track-based; structural access, scope noted | I R | UNIMPLEMENTED |
| H32 | B | Unknown boxes | verbatim; nesting caps | I R N D U O | UNIMPLEMENTED |
| H33 | U | Malformed variants | bad extents/refs/counts | I V | UNIMPLEMENTED |
| H34 | B | Round-trip fixture | minimal AVIF + HEIF-like structure | X | UNIMPLEMENTED |
| H35 | V | Decode strategy | rav1d evaluation; oracle-only until viable (F066) | I | UNIMPLEMENTED |
