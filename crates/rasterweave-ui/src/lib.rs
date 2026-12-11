//! RasterWeave UI (skeleton — Run 1 architecture phase, no functionality yet).
//!
//! Planned panes (HANDOFF/ARCHITECTURE.md §9, features F057–F062):
//! StructureTree, FieldInspector, HexView (bit editor), Preview (best-effort decode),
//! History (undo/redo, sessions), Validation, Diff. All logic lives in core/formats;
//! the UI only calls the same `Document` API the CLI uses.
//! Native + wasm32-unknown-unknown via eframe/glow; no threads by default on WASM.

#![forbid(unsafe_code)]
