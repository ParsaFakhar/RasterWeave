# INVENTORY — JBIG2

Planned code: `crates/rasterweave-formats/src/jbig2/{parse,fields}.rs` (F073–F074).
Spec: ITU-T T.88 / ISO 14492 (S21). Standalone files and PDF-embedded streams.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| N01 | A | File header id string | standalone only (8-byte magic) | I R S | UNIMPLEMENTED |
| N02 | P | Header flags | sequential/random-access, page count known | I R S B | UNIMPLEMENTED |
| N03 | E | Page count field | when known | I R S | UNIMPLEMENTED |
| N04 | B | PDF-embedded extraction | no file header; segment stream only | I R | UNIMPLEMENTED |
| N05 | B/E | Segment header | number, type, page assoc, length | I R S L | UNIMPLEMENTED |
| N06 | C | Segment data length | u32; unknown-length form (0xFFFFFFFF) | I R S L | UNIMPLEMENTED |
| N07 | S/E | Referred-to segments | retention flags, reference chains | I R S N D | UNIMPLEMENTED |
| N08 | F | Page info segment | dims, resolution, flags, striping | I R S | UNIMPLEMENTED |
| N09 | F | Region info | x/y/w/h, comb operator | I R S N D | UNIMPLEMENTED |
| N10 | I | Immediate generic region | MMR or arithmetic coded | I R S T | UNIMPLEMENTED |
| N11 | I | Intermediate generic region | | I R S T | UNIMPLEMENTED |
| N12 | I | Refinement region | | I R S T | UNIMPLEMENTED |
| N13 | O | Halftone region + pattern dict | grid, patterns | I R S | UNIMPLEMENTED |
| N14 | H/O | Symbol dictionary | symbol bitmaps, Huffman/arithmetic | I R S | UNIMPLEMENTED |
| N15 | O | Text region | symbol instances, S/T coords | I R S | UNIMPLEMENTED |
| N16 | H | Custom Huffman tables | table definitions | I R S N D | UNIMPLEMENTED |
| N17 | I/H | MQ arithmetic-coded spans | opaque raw ops; decoder feasibility F074 | I R S B T | UNIMPLEMENTED |
| N18 | B | Extension segments | reserved/extension types verbatim | I R N D | UNIMPLEMENTED |
| N19 | B | End-of-stripe / end-of-file | terminators | I R S N D | UNIMPLEMENTED |
| N20 | M | Page striping | striped pages, stripe height | I R S | UNIMPLEMENTED |
| N21 | B | Segment ops | insert/delete/reorder with ref consistency | N D U O | UNIMPLEMENTED |
| N22 | U | Malformed variants | bad lengths/refs/page assoc | I V | UNIMPLEMENTED |
| N23 | B | Round-trip fixture | minimal generated segment stream | X | UNIMPLEMENTED |
| N24 | J | Pixel editing | bilevel samples; depends on decode strategy | I | UNIMPLEMENTED |
