//! Input loading, detection and guarded parsing shared by all commands.
//!
//! Limits are checked BEFORE reading (file size) and parsing is wrapped in
//! the core panic backstop, so hostile input can never take the CLI down.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use rasterweave_core::adapter::{sniff_head, AdapterRegistry, Detection, ParseOutcome};
use rasterweave_core::limits::{guarded_parse, Limits};
use rasterweave_formats::default_registry;

use crate::{Cli, CliResult};

/// A loaded input file plus its detection verdict and the shared registry.
pub(crate) struct Loaded {
    pub bytes: Arc<[u8]>,
    pub detection: Detection,
    pub limits: Limits,
    pub registry: AdapterRegistry,
}

/// Read the file under resource limits and run the sniffing registry
/// (honouring an explicit `--format` override, which always warns).
pub(crate) fn load(cli: &Cli, path: &Path) -> CliResult<Loaded> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let limits = Limits::default();
    limits.check_file(meta.len())?;
    let bytes: Arc<[u8]> = fs::read(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into();
    let registry = default_registry();
    let detection = registry
        .detect_forced(sniff_head(&bytes), cli.format.as_deref())
        .map_err(|e| format!("{e}; registered adapters: {}", registry.ids().join(", ")))?;
    Ok(Loaded { bytes, detection, limits, registry })
}

/// A guarded parse with the chosen adapter.
pub(crate) struct Parsed {
    pub adapter: String,
    pub outcome: ParseOutcome,
    pub panicked: bool,
}

/// Parse with the detected (or forced) adapter. Unknown input is an explicit
/// error here — structural commands need a format; `hex`/`export` do not.
pub(crate) fn parse(loaded: &Loaded) -> CliResult<Parsed> {
    let Some(id) = loaded.detection.chosen.as_deref() else {
        return Err("no adapter recognized the input; force one with --format <id> \
                    (see `sniff`); raw `hex` and `export` work without a format"
            .into());
    };
    let adapter = loaded
        .registry
        .get(id)
        .ok_or_else(|| format!("adapter {id} is not registered"))?;
    let guarded = guarded_parse(adapter, &loaded.bytes, &loaded.limits);
    Ok(Parsed { adapter: id.to_string(), outcome: guarded.outcome, panicked: guarded.panicked })
}
