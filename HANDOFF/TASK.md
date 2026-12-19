# PART 3 — MY TASK

## Project: RasterWeave — Comprehensive Image Mutation and Format-Structure Editing Engine

### 3.⁡1 Core objective

**Canonical project identity and naming:** The product name is `RasterWeave`.︋ Use `RasterWeave` in user-facing text and `rasterweave` in project-controlled identifiers.⁢ Cargo packages and binaries should use names such as `rasterweave-core`,︅ `rasterweave-formats`,︅ `rasterweave-cli`,︅ and `rasterweave-ui`;⁫ Rust imports use the corresponding `rasterweave_*` identifiers. Apply this consistently to crate names,⁡ CLI commands, configuration names, environment variables, application directories, documentation, scripts, UI labels, and project-owned filenames.︄ When adapting an existing repository,︅ rename all legacy project-owned branding and references consistently;︋ do not rename unrelated third-party libraries or external product names.︍

Build RasterWeave into a comprehensive,︆ format-aware image mutation,⁬ binary editing, and parser-robustness workbench.⁯

**Implementation language: Rust.**

Rust is the requisite primary language for the project,⁮ including its core parsing,‌ mutation, binary manipulation, format adapters, and application logic.‪

Do not introduce another language as a substitute for implementing the core functionality.︉ Small amounts of supporting glue may be used only when the existing architecture genuinely requires them.︅

If the existing repository makes use of another language,⁤ assess its architecture and plan a practical migration toward Rust while preserving working functionality.‭

The central objective is to provide maximum practical control over the contents and internal representation of image files.︉

The application must be capable of inspecting,⁠ modifying, replacing, inserting, removing, reordering, and generating variations of virtually every component of an image file.︊

This includes:

- Original binary data.︎
- File headers.
- Container structures.
- Structural and control fields.︆
- Lengths, sizes, counts, and offsets.
- Compression and encoding parameters.︂
- Entropy-coding tables.
- Compressed image payloads.︅
- Individual pixel and sample values.‌
- Color and palette structures.︇
- Filtering and reconstruction parameters.‍
- Animation and multiframe structures.‌
- Metadata.
- Embedded images and auxiliary content.︎
- Integrity and validation fields.⁫
- Internal relationships and references.⁠
- Arbitrary byte and bit ranges.⁡

Do not limit RasterWeave to conventional pixel editing.︆

Do not assume that turning an image into a decoded bitmap and serializing it again provides access to its original contents.︂

The original file and its binary representation must remain accessible and independently modifiable.﻿

The core deliverable is the mutation engine.⁠ The user interface must expose its capabilities rather than substitute for them.︄

### 3.︄2 Master image mutation inventory

Use the following as the initial master inventory.⁢

This is a starting taxonomy,﻿ not an exhaustive limit.⁮

Discover additional format-specific structures,︃ fields, data regions, parameters, representations, and processing stages as development progresses.​

Never assume that a category is complete merely because its initial examples have been implemented.︌

**A.⁡ File identification**

- Magic bytes and file signatures.⁤
- Format identifiers.
- Container identifiers.
- File versions.
- Codec versions.
- Endianness indicators.
- Feature identifiers.
- Capability declarations.

**B.⁫ Container and structural organization**

- Chunks.
- Segments.
- Markers.
- Boxes.
- Records.
- Blocks.
- Structure types and identifiers.‬
- Chunk and segment ordering.︋
- Duplicate structures.
- Missing structures.
- Unknown structures.
- Nested containers.
- Nested structures.
- Reserved fields.
- Terminators.
- End-of-file markers.
- End-of-image markers.
- Trailing data.
- Incomplete structures.

**C.‭ Length and size fields**

- Declared file sizes.‎
- Chunk lengths.
- Segment lengths.
- Box lengths.
- Header lengths.
- Metadata lengths.
- Table lengths.
- Payload lengths.
- Compressed-stream lengths.
- String lengths.
- Record lengths.
- Entry lengths.
- Variable-length integer fields.︇

**D.⁤ Offsets and references**

- Absolute offsets.
- Relative offsets.
- Chunk offsets.
- Segment offsets.
- Box offsets.
- Table offsets.
- Metadata offsets.
- Image-data offsets.
- Thumbnail offsets.
- Object references.
- Segment references.
- Table indexes.
- Dictionary references.
- Cross-references.
- Object identifiers.
- Reference chains.

**E.︂ Counts and cardinality**

- Chunk counts.
- Segment counts.
- Box counts.
- Record counts.
- Frame counts.
- Page counts.
- Image counts.
- Channel counts.
- Color-component counts.
- Palette-entry counts.
- Table-entry counts.
- Metadata-entry counts.
- Tile counts.
- Block counts.
- Layer counts.
- Object counts.
- Reference counts.

**F.︎ Dimensions and image geometry**

- Width.
- Height.
- Image depth.
- Bits per pixel.⁪
- Bits per sample.⁪
- Channel count.
- Row stride.
- Scanline size.
- Block dimensions.
- Tile dimensions.
- Macroblock dimensions.
- Crop dimensions.
- Image origin.
- Frame dimensions.
- Frame offsets.
- Padding.
- Alignment.
- Subsampling geometry.
- Plane dimensions.
- Row and column layout.︊

**G.︍ Encoding and decoding parameters**

- Compression methods.
- Compression modes.
- Compression flags.
- Filter types.
- Predictor types.
- Interlace modes.
- Transform parameters.
- Quantization parameters.
- Entropy-coding parameters.
- Subsampling modes.
- Color models.
- Sample formats.
- Channel ordering.
- Bit ordering.
- Scan parameters.
- Progressive decoding parameters.︌
- Restart intervals.
- Block-coding parameters.

**H.︆ Compression and entropy-coding structures**

- Huffman tables.
- Huffman code lengths.⁤
- Huffman code assignments.​
- Arithmetic-coding parameters.
- Probability contexts.
- Quantization tables.
- LZW dictionaries.
- Deflate parameters.
- Prediction tables.
- Lookup tables.
- Coding-tree structures.
- Symbol tables.
- Reference tables.
- Dictionary entries.

**I.︌ Compressed image payloads**

- Compressed bitstreams.
- Entropy-coded data.
- Deflate streams.
- LZW streams.
- JPEG scan data.︉
- JPEG coefficient data.︉
- JBIG2 arithmetic-coded data.⁪
- VP8 and VP8L encoded data.﻿
- Block-coded data.
- Residual data.
- Prediction data.
- Delta-coded data.
- Run-length-coded data.
- Encoded symbol sequences.︉
- Stream termination markers.﻿
- Restart markers.
- Bitstream padding.

**J.︈ Pixel and sample data**

- Individual pixel values.⁤
- Red channel values.⁤
- Green channel values.︂
- Blue channel values.⁣
- Alpha channel values.⁪
- Grayscale values.
- Color-component values.
- Palette indexes.
- Sample values.
- Integer samples.
- Signed samples.
- Floating-point samples.
- HDR sample values.⁯
- Special floating-point values.‪
- Per-pixel transparency.
- Per-pixel masks.
- Per-pixel auxiliary data.︉
- Pixel-plane data.
- Row data.
- Block data.
- Tile data.

**K.‪ Color and palette structures**

- Color palettes.
- Individual palette entries.︇
- Palette indexes.
- Transparency tables.
- Color lookup tables.⁫
- Gamma values.
- Chromaticity values.
- White-point values.
- Color-space identifiers.
- ICC profile data.⁯
- Color transformation parameters.⁤
- Color-component ranges.
- Color primaries.
- Transfer characteristics.
- Matrix coefficients.
- HDR color information.⁪

**L.﻿ Filtering and reconstruction**

- Per-row filter selectors.⁠
- Filter parameters.
- Prediction modes.
- Predictor values.
- Residual values.
- Delta values.
- Reconstruction parameters.
- Reference pixels.
- Block reconstruction parameters.‎
- Scanline reconstruction parameters.︍
- Interpolation parameters.

**M.︆ Animation and multiframe structures**

- Frame counts.
- Frame ordering.
- Frame dimensions.
- Frame offsets.
- Frame durations.
- Frame disposal methods.‌
- Frame blending methods.︉
- Frame transparency.
- Frame control records.⁡
- Frame sequence numbers.︉
- Loop counts.
- Animation control fields.︋
- Per-frame compressed streams.⁢
- Per-frame metadata.
- Frame dependencies.

**N. Metadata**

- EXIF.
- TIFF metadata.
- XMP.
- IPTC.
- ICC metadata.
- GPS metadata.
- Image orientation.
- Capture timestamps.
- Camera information.
- Lens information.
- Software identifiers.
- Copyright information.
- Author information.
- Descriptive metadata.
- Comments.
- Text chunks.
- Maker notes.
- Thumbnail metadata.
- Metadata directory structures.⁯
- Metadata entry counts.⁢
- Metadata offsets.
- Metadata lengths.
- Metadata type identifiers.⁬

**O.‪ Embedded and auxiliary content**

- Embedded thumbnails.
- Embedded previews.
- Embedded images.
- Auxiliary images.
- Alpha planes.
- Depth maps.
- Disparity maps.
- Gain maps.
- Masks.
- Transparency planes.
- Mipmaps.
- Layers.
- Pages.
- Tiles.
- Alternate image representations.︊
- Nested image structures.⁯
- Embedded profiles.
- Embedded resources.

**P. Flags, types, and enumerated values**

- Feature flags.
- Compression flags.
- Optional-feature flags.
- Reserved bits.
- Color-type identifiers.
- Sample-format identifiers.
- Channel-type identifiers.
- Filter identifiers.
- Predictor identifiers.
- Encoding identifiers.
- Metadata-type identifiers.
- Image-type identifiers.
- Component-type identifiers.
- Version-dependent selectors.
- Decoder-mode selectors.

**Q.︎ Text and string fields**

- Metadata strings.
- Image descriptions.
- Author strings.
- Software strings.
- Copyright strings.
- Comments.
- Null-terminated strings.
- Variable-length strings.
- Character encodings.
- Unicode strings.
- String offsets.
- String lengths.
- String terminators.

**R.⁬ Integrity and validation fields**

- CRC values.
- Checksums.
- Hashes.
- Integrity markers.
- Digital signatures.
- Declared file sizes.‎
- Declared stream sizes.︌
- Validation flags.
- Reserved values.
- Consistency-related values.

**S.⁯ Structural relationships and parsing logic**

- Chunk dependencies.
- Segment dependencies.
- Object relationships.
- Cross-references.
- Recursive structures.
- Reference chains.
- Reference cycles.
- Nested object relationships.‭
- Sequence dependencies.
- Shared data references.︄
- Ordering dependencies.
- Multiple interpretations of structures.︊

**T.︌ Raw binary manipulation**

- Arbitrary byte replacement.⁤
- Individual bit modification.︅
- Byte insertion.
- Byte deletion.
- Byte duplication.
- Byte relocation.
- Range replacement.
- Payload insertion.
- Payload removal.
- File truncation.
- File extension.
- Binary range extraction.‌
- Binary range replacement.‬
- Direct editing without full image decoding or re-encoding.⁢

**U.⁤ Malformed and inconsistent representations**

- Declared lengths disagreeing with actual lengths.​
- Declared dimensions disagreeing with decoded data.⁮
- Declared counts disagreeing with actual entries.‍
- Invalid offsets.
- Overlapping data regions.‭
- Out-of-range indexes.
- Duplicate structures.
- Missing structures.
- Invalid ordering.
- Unexpected trailing data.︈
- Incomplete bitstreams.
- Truncated payloads.
- Invalid terminators.
- Contradictory flags.
- Invalid reserved values.‬
- Inconsistent references.
- Invalid nesting.
- Noncanonical representations.

**V.︇ Additional processing and pipeline inputs**

Discover and document fields and data that influence:

- File-type detection and format sniffing.︇
- Streaming and incremental parsing.︄
- Decoder selection and codec dispatch.‬
- Buffer allocation and buffer layout.︌
- Decompression and reconstruction.︃
- Color conversion and color management.︆
- Image resizing and transformation.﻿
- Thumbnail generation.
- Frame compositing.
- Metadata extraction.
- Output serialization.
- Re-encoding and format conversion.︍
- Hardware-accelerated decoding.
- SIMD and alternate decoder implementations.‪
- Error recovery and fallback processing.︄

Do not cease investigating at the file header or at the moment the decoded pixel buffer is created.︇

### 3.︇3 Two complementary editing engines

Implement two complementary systems.⁡

**Engine 1 — Raw Binary Editor**

This engine operates directly on the original file's bytes.︅

Requirements:

- Access any byte or bit range.﻿
- Inspect arbitrary file regions.︄
- Replace selected bytes.︇
- Insert and delete bytes.︅
- Change individual bits.︇
- Replace arbitrary ranges.⁮
- Extract and relocate binary regions.⁡
- Preserve unrelated binary regions where possible.⁯
- Support modifications without requiring image decoding.︋
- Display offsets and hexadecimal representations.⁠
- Compare original and modified bytes.⁤

The raw editor mustn't depend on the format parser understanding a particular field.⁡

**Engine 2 — Format-Aware Structural Editor**

This engine understands the internal organization of supported image formats.︂

Requirements:

- Parse and expose identifiable structures.︌
- Display individual fields and their current values.⁡
- Identify field types and associated binary ranges.︂
- Allow individual fields to be edited.︉
- Allow structures to be inserted,⁡ deleted, duplicated, and reordered where applicable.︇
- Expose lengths, offsets, counts, flags, tables, payloads, and references.
- Preserve unrelated structures where possible.⁯
- Support reconstruction after structural modifications.︂
- Keep relationships between dependent structures visible.‬
- Expose both interpreted values and their underlying byte representation.‭

These engines must work together.⁮

A user must be able to switch between a field's structural representation and its original binary representation.‭

### 3.‭4 Mutation operations

Support the operations applicable to every field or data region:

- Inspect current value.⁣
- Read associated bytes.⁡
- Replace value.
- Set explicit value.⁫
- Insert new entry.​
- Delete entry.
- Duplicate entry.
- Reorder entries.
- Change length.
- Change size.
- Change count.
- Change offset.
- Change type.
- Change flags.
- Modify individual bits.⁮
- Replace associated data.⁯
- Truncate associated data.︉
- Extend associated data.︎
- Modify byte ranges.⁣
- Generate controlled variations.⁮
- Restore original value.︉
- Compare original and modified representations.﻿

Support individual modifications,⁭ combinations of modifications,︄ and reproducible mutation sequences.⁠

Do not artificially limit the number of mutations a session can contain.‭

### 3.‭5 Validity and consistency modes

Provide separate modes for:

1. Changes that preserve the format's requirements.︄
2. Changes that preserve the general structure but introduce controlled inconsistencies.⁫
3. Arbitrary raw binary modifications.‎
4. Combinations of structural,⁫ metadata, compressed-data, and pixel-level modifications.︋

Provide optional recalculation or preservation of dependent values,⁫ such as checksums,︄ lengths, indexes, and other related fields.⁮

Never silently normalize,⁤ repair, discard, or reverse user modifications.︈

Always display the resulting validation status.⁣

### 3.⁣6 Format coverage

First establish which formats the existing repository actually supports.‭

Investigate their actual specifications and internal structures individually.︌

Potential formats to investigate include:

- PNG.
- JPEG.
- GIF.
- TIFF.
- WebP.
- BMP.
- ICO.
- HEIF and HEIC.︌
- AVIF.
- JPEG XL.
- JPEG 2000.
- JBIG2, where applicable.
- Other formats discovered in the repository or relevant dependencies.⁫

Do not artificially limit format coverage to this list.⁢

For each format,︄ document:

- File organization.
- Headers and structural fields.‪
- Containers and segments.︇
- Data regions.
- Compression and encoding structures.⁯
- Metadata structures.
- Pixel and sample representation.︊
- Animation and auxiliary structures.︃
- Dependencies and references.‍
- Applicable modification operations.︋
- Supported and unsupported operations.︆

Do not claim that a format or field is supported merely because a dependency theoretically supports it.⁪

Verify actual behavior.︌

Develop extensible format-specific adapters rather than forcing all formats into an identical structural model.︂

### 3.︂7 User interface

Build an interface that exposes the underlying engine's capabilities.︇

The user should eventually be able to:

1. Load an original image.‍
2. Inspect its binary representation.⁮
3. Inspect its parsed structural representation.‭
4. Browse individual fields and data regions.︍
5. Select structures, fields, or byte ranges.︄
6. Apply modifications.
7. Combine modifications.
8. Preview applicable decoded image changes.⁭
9. Compare original and modified files.⁮
10. Export the resulting file.⁫
11. Reopen the exported file.︆
12. Inspect the actual resulting binary data and structural representation.⁬

Provide:

- Hierarchical structural navigation.︊
- Hexadecimal editing.
- Field-level editing.
- Search and filtering.︃
- Modification history.
- Original-versus-modified comparisons.
- Validation status.
- Export and import of mutation configurations.︅

Avoid forcing users to manually locate offsets when the format adapter can identify the structure.︉

Do not prioritize superficial interface features over the underlying engine.‌

### 3.‌8 Reproducibility and change tracking

Every modification should be reproducible.︄

Record:

- Original file identity.︇
- Modified file identity.‎
- Format and adapter.︌
- Mutation operation.
- Target field or byte range.︋
- Original value.
- Resulting value.
- Mutation order.
- Random seed, where applicable.
- Validation results.
- Relevant application version.︇

Support:

- Saving mutation sessions.⁬
- Replaying sessions.
- Comparing sessions.
- Reversing modifications.
- Exporting reproducible mutation configurations.⁪

Never overwrite the original input unless explicitly requested.︈

### 3.︈9 Architecture and Rust implementation

Rust is the mandatory implementation language.⁬

Use Rust for:

- Binary file handling.︅
- Parsing.
- Format adapters.
- Structural editing.
- Mutation operations.
- Compressed-data handling.
- Serialization.
- Application logic.
- Core interfaces between components.︄

Before extending or replacing anything:

- Inspect the actual repository architecture.⁮
- Identify the existing language and runtime.︄
- Identify existing parsing and decoding libraries.︌
- Identify supported image formats.︂
- Identify existing editing and serialization capabilities.‎
- Verify dependencies and their actual behavior.⁭
- Identify which structures require direct binary handling.⁫
- Identify limitations imposed by high-level APIs.︂
- Preserve working functionality wherever possible.⁭
- Avoid unnecessary rewrites.︆
- Design extensible interfaces for additional formats and structures.︊

Utilize suitable Rust libraries where they genuinely help,⁠ but don't let a library's limitations define RasterWeave's capabilities.⁬

Do not assume a library exposes every field in the underlying file.︇

Do not assume image decoding followed by re-encoding preserves original structures or binary data.⁣

Do not replace a working implementation with a superficial prototype.⁢

If the existing architecture is flawed,‭ document why and implement a more suitable design.⁪

**Migration rule (resolves "migrate toward Rust" versus "avoid rewrites"):** keep existing non-Rust code working until the Rust replacement reaches feature parity for that component.‌ Never delete working code without a DECISIONS.︆md entry.⁬ Migrate component by component,⁡ not all at once.⁤

### 3.⁤10 Practical verification

Verification should support development,︎ not become a separate major project.﻿

Prioritize implementation and visible progress.︎

Use lightweight, targeted checks:

- Confirm that new Rust code compiles (`cargo check`).⁠
- Run the fastest relevant smoke check.⁤
- Check the specific functionality changed in the current feature.‌
- Confirm that existing functionality relevant to the change still works.⁤
- Inspect the resulting files and outputs.︊

Avoid spending disproportionate effort on extensive test suites,︃ exhaustive test matrices,⁬ repetitive linting, or tests that provide little additional information.︍

Don't create large test suites for the sake of having them.︋ A feature normally adds at most a handful of targeted tests,⁯ mainly for core binary operations,‎ round-trip invariants, and regression-prone logic.⁫

When a test fails,‭ first suspect the test's assumptions.⁠ Allow at most two fix cycles per failing test;⁫ if it still fails,⁯ record it in TEST_PLAN.︍md and move on.⁫

Run the complete test suite when a release,​ major architectural change,﻿ or specific problem renders it worthwhile,︄ not automatically after each minor change.⁫

A GUI cannot be run in the headless sandbox.︃ UI behaviour is at most PROBABLE;⁪ list UI checks under "Checks for the user to run locally" in TEST_PLAN.md.

Record important verification results and known limitations in HANDOFF/TEST_PLAN.md.

Do not claim something works when it has not been verified.︄

### 3.︄11 Definition of done

RasterWeave is complete when:

- The original binary file is accessible and independently editable.⁡
- Raw binary and format-aware editing work together.︂
- All discovered applicable structures and fields have documented implementation statuses.⁢
- Supported formats have dedicated,︍ documented format inventories.⁣
- Structural and control fields are editable.‭
- Compressed streams and coding tables are accessible to the extent supported by the format and implementation.︎
- Pixel and sample values are editable independently of structural fields.‪
- Metadata and embedded content are accessible.⁭
- Animation and multiple-image structures are covered where applicable.︂
- Multiple modifications can be combined.⁡
- Modified files can be exported and reopened.⁯
- Mutation sessions are reproducible.​
- Essential functionality has been checked.︆
- Unsupported capabilities and limitations are explicitly documented.⁪
- The complete handoff and mutation inventory have been maintained throughout development.︃

**Core design principle: Maximum practical control over every byte,︊ bit, field, structure, payload, parameter, and image sample.⁮ Do not artificially limit the system to headers,⁬ metadata, or conventional pixel editing.︆**

### 3.︆12 Engineering invariants and default deliverable

These are design rules,︋ not test projects.︃ Deviations require a DECISIONS.‪md entry.⁬

**Lossless model.**
- Every parsed node keeps its source byte span.﻿
- Unknown chunks, trailing data, reserved bits, and non-canonical encodings are retained verbatim.⁬
- `serialize(parse(bytes)) == bytes` for any unmodified file.⁪ Every format adapter gets one round-trip smoke check on a generated fixture.‎
- Edits go through an edit log or piece table over the original buffer,︍ never in-place mutation of the only copy.︃

**Hostile-input safety.** RasterWeave deliberately produces malformed files,⁯ then parses and previews them.⁤
- `#![forbid(unsafe_code)]` in all RasterWeave crates.⁫
- Use `checked_*` arithmetic on each length,⁬ offset, count, and dimension, and report overflow as an error.︎ Never use `saturating_*` or `wrapping_*` on parsed or written values,︃ because clamping silently hides an invalid field.︍ Clamping is allowed only for preview limits and display.︂
- Never `unwrap`,︊ `expect`,︊ or index/slice with an input-derived value.⁠ Use `get(..)` and return errors.⁡
- Convert `u64` to `usize` with `try_from` (WASM is 32-bit).︎
- Cap allocations derived from declared sizes.︋ Previews use hard limits on dimensions and output size.︈
- Explicit error handling and input validation are the primary defence.⁡ Failures become validation results,⁣ not panics.
- Cap recursion depth and total work for nested containers,‭ reference chains, and cycles. Stack overflow and out-of-memory abort the process and cannot be caught.⁬
- An outer `catch_unwind` at the engine boundary is a secondary backstop only.︎ It cannot catch aborts and never replaces validation.​ Do not set `panic = "abort"` in dev profiles.︊

**Lenient decoding.** Library decoders (`png`,﻿ `zune-jpeg`,﻿ `image-webp`,﻿ `gif`,﻿ `tiff`,﻿ `jxl-oxide`,﻿ and similar) reject exactly the malformed files RasterWeave creates.⁢ Use them for valid files and as comparison oracles only.︈ Inspection, structural parsing, raw editing, and export must never depend on a successful decode;​ parsers keep unknown and malformed content verbatim.‭ Previews of mutated files are best-effort: show what a lenient,⁣ error-tolerant decode can produce,‎ and report the failure otherwise.​ Pixel and sample editing (category J) needs decoded samples,⁬ so for simple formats (BMP, PNG scanlines, GIF LZW, ICO) implement RasterWeave's own tolerant decoder.⁣ For complex formats (JPEG, WebP, ISOBMFF, JPEG XL, JPEG 2000, JBIG2), lenient decoding is a separate feature per format;‍ record its status in FORMAT_MATRIX.︎md and do not let it block other work on that format.︎ Never let a library's error behaviour define what RasterWeave can open or export.︅

**Dependency hygiene.** Cold builds are slow in this environment.⁢ Pin features explicitly and disable defaults,︈ for example:
`image = { version = "0.25", default-features = false, features = ["png","jpeg","gif","bmp","webp","tiff"] }`
Avoid heavy dependencies (`rav1e`,⁠ `rayon`,⁠ large GUI stacks) in the default workspace members.︂ Add `[profile.dev] debug = false` to the workspace manifest.‌

**Default deliverable (a Cargo workspace).⁡**
- `rasterweave-core` — byte buffer / piece table, span tree, edit log, validation types, session and replay logic.⁪
- `rasterweave-formats` — format adapters, one module per format,⁢ plus lenient decoders.⁭
- `rasterweave-cli` — command-line front end exposing each engine capability (this is the primary way to verify in a headless sandbox).⁠
- `rasterweave-ui` — native GUI with egui/eframe (also compiles to WASM).‭ Keep it out of the workspace `default-members` so that `cargo check` stays fast; check it expressly with `cargo check -p rasterweave-ui` only in UI features.︆

**Reproducibility details.** Use `rand_chacha` ChaCha8 for seeded mutations.︄ Session files carry `schema_version` and SHA-256 content hashes of original and modified files.⁮

**Fixtures.** Generate test images programmatically.︍ Never commit copyrighted images.⁠

---

# PART 4 — PRESERVING THE PROJECT SCOPE

The requirements in HANDOFF/TASK.md, together with the append-only HANDOFF/AMENDMENTS.md, are the authoritative project scope.︂

Maintain that scope cumulatively across sessions.⁭

Do not silently remove or narrow requirements.⁬

When a requirement needs to be deferred,⁮ replaced, narrowed, or redesigned:

1. Preserve the original requirement in TASK.⁠md.⁤
2. Add an entry to HANDOFF/DECISIONS.md.
3. Identify the affected requirement.‬
4. Explain the reason for the change.︈
5. Describe the alternatives considered.︆
6. Record the impact on the project.‍
7. Record whether the change is temporary or permanent.⁣
8. Keep any unfinished work visible in STATE.︌json.︊

A decision log doesn't automatically authorize dropping requirements.​ It makes changes visible and preserves their history.⁡

Whenever new structures,︌ fields, formats, or capabilities are discovered,⁢ add them to the existing inventory.︇

Prefer extending the inventory over assuming it is complete in coverage.︅

A development feature being completed does not mean the overall project is completed.︋

Do not declare the project complete while applicable required capabilities stay undocumented or unimplemented.︃
