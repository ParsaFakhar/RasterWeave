# INVENTORY — TIFF / EXIF (classic + BigTIFF)

Planned code: `crates/rasterweave-formats/src/tiff/{parse,fields,decode}.rs` (F048–F051), `src/exif/` (F052, shared engine).
Spec: TIFF 6.0 (S11), BigTIFF (S12), Exif 3.⁣0 DC-008-2023 (S13).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| T01 | A | Byte order II/MM | endianness indicator | I R S | UNIMPLEMENTED |
| T02 | A | Magic 42 / BigTIFF 43 | version identifiers | I R S | UNIMPLEMENTED |
| T03 | C | BigTIFF offset/entry sizes | 8-byte offsets, u64 counts | I R S | UNIMPLEMENTED |
| T04 | D | First IFD offset | | I R S | UNIMPLEMENTED |
| T05 | E | IFD entry count | recalc policy on tag ops | I R S L | UNIMPLEMENTED |
| T06 | P | Tag id/type/count | type identifiers, value fitting rules | I R S | UNIMPLEMENTED |
| T07 | D | Value-or-offset resolution | inline vs out-of-line; offset repair | I R S | UNIMPLEMENTED |
| T08 | B | IFD chain / next-IFD offset | pages; cycle caps | I R S N D O | UNIMPLEMENTED |
| T09 | B | SubIFDs (tag 330) | nested directories | I R S N D | UNIMPLEMENTED |
| T10 | B | Unknown/private tags | verbatim preservation | I R S N D U O | UNIMPLEMENTED |
| T11 | D/E | StripOffsets/StripByteCounts (273/279) | recalc policies | I R S L | UNIMPLEMENTED |
| T12 | D/E | TileOffsets/TileByteCounts (324/325) | tile geometry | I R S L | UNIMPLEMENTED |
| T13 | F | TileWidth/TileLength (322/323) | | I R S | UNIMPLEMENTED |
| T14 | G/P | Compression (259) | none/LZW/deflate/JPEG/PackBits/CCITT | I R S V | UNIMPLEMENTED |
| T15 | G/L | Predictor (317) | none/horizontal/float | I R S | UNIMPLEMENTED |
| T16 | K/P | PhotometricInterpretation (262) | min-is-black/white/palette/RGB/YCbCr… | I R S | UNIMPLEMENTED |
| T17 | E/F | SamplesPerPixel (277) | | I R S | UNIMPLEMENTED |
| T18 | F | BitsPerSample (258) | per-channel array | I R S N D | UNIMPLEMENTED |
| T19 | P | ExtraSamples (338) | assoc/unassoc alpha, depth | I R S | UNIMPLEMENTED |
| T20 | G | PlanarConfiguration (284) | chunky/planar | I R S | UNIMPLEMENTED |
| T21 | K | ColorMap (320) | palette | I R S N D L | UNIMPLEMENTED |
| T22 | K | TransferFunction (301) | | I R S | UNIMPLEMENTED |
| T23 | K | WhitePoint/PrimaryChromaticities (318/319) | | I R S | UNIMPLEMENTED |
| T24 | F | X/YResolution, ResolutionUnit (282/283/296) | rationals | I R S | UNIMPLEMENTED |
| T25 | Q/N | ImageDescription/Software/DateTime/Artist/Copyright | ASCII strings, terminators | I R S | UNIMPLEMENTED |
| T26 | N | ExifIFD pointer (34665) | via shared exif engine | I R S | UNIMPLEMENTED |
| T27 | N | GPS IFD (34853) | GPS tags | I R S N D | UNIMPLEMENTED |
| T28 | N | Interop IFD (40965) | | I R S | UNIMPLEMENTED |
| T29 | N | MakerNote (37500) | opaque preservation, offset quirks | I R S | UNIMPLEMENTED |
| T30 | O | IFD1 thumbnail | extract/replace/edit | I R S N D | UNIMPLEMENTED |
| T31 | N | XMP tag (700) | via F054 | I R S N D | UNIMPLEMENTED |
| T32 | N | IPTC tag (33723) | via F054 | I R S N D | UNIMPLEMENTED |
| T33 | K/N | ICC tag (34675) | via F053 | I R S N D | UNIMPLEMENTED |
| T34 | I | Strip/tile raw payloads | replace/truncate/extend | I R S T | UNIMPLEMENTED |
| T35 | I/H | LZW/Deflate/PackBits streams | inspect/edit; tolerant decode | I R S | UNIMPLEMENTED |
| T36 | J | Pixel samples | tolerant decode -> edit -> re-encode | I R S | UNIMPLEMENTED |
| T37 | S | Reference chains/cycles | IFD->SubIFD->… caps | I | UNIMPLEMENTED |
| T38 | B | Free space/trailing | verbatim | I R T | UNIMPLEMENTED |
| T39 | U | Malformed variants | bad offsets/counts/types | I V | UNIMPLEMENTED |
| T40 | B | Round-trip fixtures | LE/BE, BigTIFF, multi-page | X | UNIMPLEMENTED |
| T41 | N | Exif 3.0 UTF-8 tags | new string type handling | I R S | UNIMPLEMENTED |
| T42 | B | DNG private tags | discover during implementation | I R | UNIMPLEMENTED |
