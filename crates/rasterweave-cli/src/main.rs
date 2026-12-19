//! RasterWeave CLI — foundation, raw and structural commands (F038–F040,
//! HANDOFF/ARCHITECTURE.md §8).
//!
//! Landed here: `info`, `sniff`, `tree`, `hex`, `get`, `export`,
//! `raw replace|insert|delete|bits|extract|move|truncate|extend`, `diff`,
//! `set`, `struct insert|delete|dup|reorder`, `validate`,
//! with global `--mode`, `--recalc`, `--json`, `--format`. Later features
//! extend the same surface: `preview`,
//! `mutate`, `session` (F041/F082+). All commands call the same core APIs as
//! the UI — no engine logic lives in this crate.
//!
//! Exit codes: 0 success, 1 runtime error (message on stderr), 2 usage error
//! (clap). Edits/exports never overwrite the input unless `--in-place`.

#![forbid(unsafe_code)]

mod cmds;
mod load;
mod render;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};
use rasterweave_core::validation::{RecalcPolicy, ValidityMode};

/// CLI error type: any engine/IO error, plus plain-message failures.
pub(crate) type CliResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Clap-facing mirror of [`ValidityMode`] (TASK 3.5).
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ModeArg {
    /// Keep the file format-correct: dependent values are recalculated.
    Preserve,
    /// Keep structure, allow controlled inconsistencies.
    Structural,
    /// Arbitrary raw bytes: nothing is recalculated or repaired.
    Raw,
    /// Mixed edits: per-class policies via --recalc.
    Combined,
}

impl From<ModeArg> for ValidityMode {
    fn from(m: ModeArg) -> Self {
        match m {
            ModeArg::Preserve => Self::Preserve,
            ModeArg::Structural => Self::Structural,
            ModeArg::Raw => Self::Raw,
            ModeArg::Combined => Self::Combined,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "rasterweave",
    version,
    about = "RasterWeave — image mutation and format-structure editing engine",
    long_about = "Inspect and edit image files losslessly at the byte and structure level.\n\
                  Commands: info, sniff, tree, hex, get, export, raw, diff.\n\
                  Structural editing (set/struct/validate) lands with F040."
)]
pub(crate) struct Cli {
    /// Validity/consistency mode (affects export and edit commands).
    #[arg(long, global = true, value_enum, default_value = "raw")]
    pub mode: ModeArg,
    /// Per-class recalculation override CLASS=POLICY, repeatable.
    /// POLICY: recalculate | preserve | explicit:N (e.g. png.chunk_crc=recalculate).
    #[arg(long = "recalc", global = true, value_name = "CLASS=POLICY")]
    pub recalc: Vec<String>,
    /// Machine-readable JSON output on stdout.
    #[arg(long, global = true)]
    pub json: bool,
    /// Force a format adapter id (e.g. png@1); sniff disagreement is warned, never silent.
    #[arg(long = "format", global = true, value_name = "ADAPTER_ID")]
    pub format: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Detect the format and summarize the parse + validation status.
    Info { file: PathBuf },
    /// Sniff only: every matching adapter with confidence, conflicts, issues.
    Sniff { file: PathBuf },
    /// Dump the parsed structure tree; node/field paths address `get`.
    Tree { file: PathBuf },
    /// Hex dump a byte range (default: up to the first 256 bytes).
    Hex {
        file: PathBuf,
        /// Start offset, decimal or 0x-prefixed hex.
        #[arg(long, default_value = "0")]
        start: String,
        /// Byte count, decimal or 0x hex; the range must fit in the file.
        #[arg(long)]
        len: Option<String>,
        /// Dump from the start offset to end of file.
        #[arg(long, conflicts_with = "len")]
        all: bool,
    },
    /// Resolve a node/field path (from `tree`) and show its value and bytes.
    Get { file: PathBuf, path: String },
    /// Write the current document bytes out; never overwrites the input
    /// unless --in-place is explicit.
    Export {
        file: PathBuf,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Raw binary edits (F039): apply one op, serialize, write the result.
    /// The input is never overwritten without --in-place.
    Raw {
        #[command(subcommand)]
        cmd: RawCmd,
    },
    /// Byte + structure diff between two files (F039).
    Diff { original: PathBuf, modified: PathBuf },
    /// Set an interpreted field value by stable path (F040).
    Set {
        file: PathBuf,
        path: String,
        /// New value: integer (0x ok), float, text, or hex for byte fields
        /// (prefix hex:/text: to disambiguate).
        value: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Structural edits: insert/delete/dup/reorder nodes (F040).
    Struct {
        #[command(subcommand)]
        cmd: StructCmd,
    },
    /// Report parse validation status + issues without editing (F040).
    Validate { file: PathBuf },
}

/// Byte input for raw ops: exactly one of --hex / --from-file.
#[derive(Args)]
#[command(group(ArgGroup::new("data").required(true).args(["hex", "from_file"])))]
pub(crate) struct DataArgs {
    /// Bytes as a hex string, e.g. 424d or "42 4d".
    #[arg(long)]
    pub hex: Option<String>,
    /// Read the bytes from this file instead.
    #[arg(long = "from-file")]
    pub from_file: Option<PathBuf>,
}

/// Output destination: exactly one of -o / --in-place (input protection).
#[derive(Args)]
#[command(group(ArgGroup::new("dest").required(true).args(["output", "in_place"])))]
pub(crate) struct DestArgs {
    /// Destination path (must not be the input file).
    #[arg(short = 'o', long)]
    pub output: Option<PathBuf>,
    /// Explicitly write back to the input file itself.
    #[arg(long)]
    pub in_place: bool,
}

#[derive(Subcommand)]
pub(crate) enum RawCmd {
    /// Replace a byte range; the replacement length may differ.
    Replace {
        file: PathBuf,
        /// Range start offset (decimal or 0x hex).
        #[arg(long)]
        at: String,
        /// Range length in bytes.
        #[arg(long)]
        len: String,
        #[command(flatten)]
        data: DataArgs,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Insert bytes at an offset (0..=file length).
    Insert {
        file: PathBuf,
        /// Insertion offset.
        #[arg(long)]
        at: String,
        #[command(flatten)]
        data: DataArgs,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Delete a byte range.
    Delete {
        file: PathBuf,
        /// Range start offset.
        #[arg(long)]
        at: String,
        /// Range length in bytes.
        #[arg(long)]
        len: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Read-modify-write one byte: new = (old & !mask) | (value & mask).
    Bits {
        file: PathBuf,
        /// Byte offset.
        #[arg(long)]
        at: String,
        /// Bit mask (0..=255).
        #[arg(long)]
        mask: String,
        /// Value bits (0..=255, applied under the mask).
        #[arg(long)]
        value: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Extract a range (read-only): hex to stdout, or raw bytes to -o.
    Extract {
        file: PathBuf,
        /// Range start offset.
        #[arg(long)]
        at: String,
        /// Range length in bytes.
        #[arg(long)]
        len: String,
        /// Optional destination for the extracted bytes.
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
    /// Move a byte range to another offset (outside the range).
    Move {
        file: PathBuf,
        /// Range start offset.
        #[arg(long)]
        at: String,
        /// Range length in bytes.
        #[arg(long)]
        len: String,
        /// Destination offset; the moved bytes land at to - len.
        #[arg(long)]
        to: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Shorten a range to --new-len bytes (delete its tail).
    Truncate {
        file: PathBuf,
        /// Range start offset.
        #[arg(long)]
        at: String,
        /// Current range length in bytes.
        #[arg(long)]
        len: String,
        /// New (smaller) range length.
        #[arg(long = "new-len")]
        new_len: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Grow a range to --new-len bytes by repeating a pattern at its end.
    Extend {
        file: PathBuf,
        /// Range start offset.
        #[arg(long)]
        at: String,
        /// Current range length in bytes.
        #[arg(long)]
        len: String,
        /// New (larger) range length.
        #[arg(long = "new-len")]
        new_len: String,
        #[command(flatten)]
        data: DataArgs,
        #[command(flatten)]
        dest: DestArgs,
    },
}

#[derive(Subcommand)]
pub(crate) enum StructCmd {
    /// Insert raw bytes as a new child structure under --parent at --index.
    Insert {
        file: PathBuf,
        /// Parent node path (from `tree`).
        #[arg(long)]
        parent: String,
        /// Child index (0..=current child count).
        #[arg(long)]
        index: String,
        /// Label for the new node (e.g. a PNG chunk type).
        #[arg(long)]
        label: String,
        #[command(flatten)]
        data: DataArgs,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Delete a structure's bytes (node kept, collapsed + flagged).
    Delete {
        file: PathBuf,
        path: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Duplicate a structure's bytes immediately after it.
    Dup {
        file: PathBuf,
        path: String,
        #[command(flatten)]
        dest: DestArgs,
    },
    /// Move a structure to sibling index --to (contiguous siblings only).
    Reorder {
        file: PathBuf,
        path: String,
        /// Destination sibling index.
        #[arg(long)]
        to: String,
        #[command(flatten)]
        dest: DestArgs,
    },
}

/// Parse a decimal or 0x-prefixed integer (offsets, lengths, explicit values).
pub(crate) fn parse_int(s: &str) -> CliResult<u64> {
    let t = s.trim();
    let parsed = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => t.parse::<u64>(),
    };
    parsed.map_err(|_| format!("invalid integer {s:?} (decimal or 0x hex)").into())
}

/// Parse `--recalc CLASS=POLICY` items into per-class overrides.
pub(crate) fn parse_recalc(items: &[String]) -> CliResult<Vec<(String, RecalcPolicy)>> {
    let mut out = Vec::new();
    for item in items {
        let (class, pol) = item
            .split_once('=')
            .ok_or_else(|| format!("--recalc expects CLASS=POLICY, got {item:?}"))?;
        if class.is_empty() {
            return Err(format!("--recalc class is empty in {item:?}").into());
        }
        let policy = match pol {
            "recalculate" => RecalcPolicy::Recalculate,
            "preserve" => RecalcPolicy::Preserve,
            _ => {
                let n = pol.strip_prefix("explicit:").ok_or_else(|| {
                    format!("unknown recalc policy {pol:?} (recalculate | preserve | explicit:N)")
                })?;
                RecalcPolicy::Explicit(parse_int(n)?)
            }
        };
        out.push((class.to_string(), policy));
    }
    Ok(out)
}

fn main() -> ExitCode {
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    let code = match Cli::try_parse() {
        Ok(cli) => execute(&cli, &mut out, &mut err),
        Err(e) => {
            let rendered = e.render();
            let _ = if e.use_stderr() {
                write!(err, "{rendered}")
            } else {
                write!(out, "{rendered}")
            };
            e.exit_code()
        }
    };
    ExitCode::from(code as u8)
}

/// In-process entry point (also used by the smoke tests): dispatch one
/// command, writing normal output to `out` and errors to `err`.
pub(crate) fn execute(cli: &Cli, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let result = match &cli.command {
        Command::Info { file } => cmds::info(cli, file, out),
        Command::Sniff { file } => cmds::sniff(cli, file, out),
        Command::Tree { file } => cmds::tree(cli, file, out),
        Command::Hex { file, start, len, all } => cmds::hex(cli, file, start, len.as_deref(), *all, out),
        Command::Get { file, path } => cmds::get(cli, file, path, out),
        Command::Export { file, dest } => {
            cmds::export(cli, file, dest.output.as_deref(), dest.in_place, out)
        }
        Command::Raw { cmd } => cmds::raw(cli, cmd, out),
        Command::Diff { original, modified } => cmds::diff(cli, original, modified, out),
        Command::Set { file, path, value, dest } => cmds::set(cli, file, path, value, dest, out),
        Command::Struct { cmd } => cmds::struct_cmd(cli, cmd, out),
        Command::Validate { file } => cmds::validate(cli, file, out),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}
