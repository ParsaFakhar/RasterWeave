# MUTATION_INVENTORY — index

Details live in `INVENTORY/<format>.md` shards (one per format;︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ `core.md` = format-independent).
Statuses: IMPLEMENTED / PARTIAL / UNIMPLEMENTED / NOT APPLICABLE. New discoveries are appended,‪‪‪‪‪‪‪‪‪‪‪‪ never replace entries.‎‎‎‎‎‎‎‎‎‎‎‎
Run 1 (2026-12-11): architecture phase — 430 entries tracked,⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ all UNIMPLEMENTED except 3 NOT APPLICABLE.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ No product code exists yet.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇

## Categories (TASK.md 3.2)

| Cat | Scope |
|---|---|
| A | File identification: magic, format/container ids, versions, endianness, capability declarations |
| B | Container organization: chunks/segments/markers/boxes, ordering, unknown/nested/trailing, terminators |
| C | Length and size fields: declared sizes, chunk/segment/box/string lengths, varints |
| D | Offsets and references: absolute/relative, tables, thumbnails, cross-references, chains |
| E | Counts and cardinality: frames/pages/images/channels/palette/table entries |
| F | Dimensions and geometry: width/height/depth/bpp/stride/tiles/subsampling/origins/padding |
| G | Encoding/decoding parameters: compression, filters, predictors, interlace, quantization, scans |
| H | Compression/entropy structures: Huffman/arithmetic tables, quant tables, LZW dictionaries, coding trees |
| I | Compressed payloads: bitstreams, deflate/LZW/JPEG/VP8/JBIG2 data, restart markers, padding |
| J | Pixel and sample data: channels, palette indexes, int/float/HDR samples, masks, planes/rows/tiles |
| K | Color and palette: palettes, transparency tables, gamma/chromaticity/white point, ICC, HDR color |
| L | Filtering/reconstruction: row filters, predictors, residuals, deltas, reference pixels |
| M | Animation/multiframe: counts, ordering, durations, disposal/blending, loops, per-frame streams |
| N | Metadata: EXIF/TIFF/XMP/IPTC/ICC/GPS, orientation, timestamps, maker notes, directory structures |
| O | Embedded/auxiliary: thumbnails, previews, alpha/depth/gain maps, mipmaps, layers, pages, tiles |
| P | Flags/types/enums: feature flags, reserved bits, type identifiers, version selectors |
| Q | Text/strings: metadata strings, encodings, terminators, offsets/lengths |
| R | Integrity: CRC/checksums/hashes, signatures, declared sizes, validation flags |
| S | Relationships/parsing logic: dependencies, cross-refs, recursion/cycles, ordering, multi-interpretation |
| T | Raw binary manipulation: byte/bit ops, insert/delete/dup/relocate, truncate/extend, no-decode editing |
| U | Malformed representations: length/dim/count disagreements, invalid offsets/refs, truncation, noncanonical |
| V | Pipeline inputs: sniffing, streaming, dispatch, allocation, color mgmt, compositing, serialization, recovery |

## Per-format counts

| Shard | IMPLEMENTED | PARTIAL | UNIMPLEMENTED | NOT APPLICABLE | Total |
|---|---|---|---|---|---|
| [core](INVENTORY/core.md) | 33 | 4 | 15 | 0 | 52 |
| [png](INVENTORY/png.md) | 55 | 2 | 1 | 0 | 58 |
| [jpeg](INVENTORY/jpeg.md) | 28 | 9 | 1 | 1 | 39 |
| [gif](INVENTORY/gif.md) | 28 | 0 | 1 | 1 | 30 |
| [bmp](INVENTORY/bmp.md) | 26 | 0 | 0 | 1 | 27 |
| [tiff](INVENTORY/tiff.md) (incl. EXIF) | 0 | 0 | 42 | 0 | 42 |
| [webp](INVENTORY/webp.md) | 26 | 3 | 2 | 0 | 31 |
| [ico](INVENTORY/ico.md) | 0 | 0 | 16 | 0 | 16 |
| [isobmff](INVENTORY/isobmff.md) (HEIF/HEIC/AVIF) | 0 | 0 | 35 | 0 | 35 |
| [jxl](INVENTORY/jxl.md) | 0 | 0 | 25 | 0 | 25 |
| [jp2](INVENTORY/jp2.md) | 0 | 0 | 26 | 0 | 26 |
| [jbig2](INVENTORY/jbig2.md) | 0 | 0 | 24 | 0 | 24 |
| [extras](INVENTORY/extras.md) (TGA/PNM/QOI/HDR/PSD/DDS/EXR) | 0 | 0 | 32 | 0 | 32 |
| **Total** | **169** | **21** | **244** | **3** | **437** |

Feature mapping: STATE.json F002–F089 (89 features; 3 optional: F080 EXR, F088 proptest, F089 differential).

