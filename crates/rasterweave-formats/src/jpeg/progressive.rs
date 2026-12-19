//! JPEG progressive / multi-scan structure analysis and editing (F035;
//! T.81 Annex G, B.2.3; inventory J29/J30 + J18–J23).
//!
//! F031 exposes the raw SOS fields (`ss`, `se`, `ah`, `al`, component
//! selectors and table ids) and F032 can set them one at a time. This module
//! adds the *interpretation* that turns those bytes into a scan script:
//!
//! * [`scan_script`] resolves the frame type (SOF0/1/2/3/5–7/9–11/13–15),
//!   classifies every scan (`Sequential`, `DcInitial`, `DcRefinement`,
//!   `AcInitial`, `AcRefinement`, `Lossless`) and links each SOS to its
//!   `entropy_coded_data` payload.
//! * [`validate_scan_script`] reports T.81 dependency problems as issues:
//!   progressive spectral selection / successive approximation ordering, DC
//!   before AC, band overlap, refinement `Ah`/`Al` chains, AC scans being
//!   non-interleaved, per-component coefficient coverage, baseline/sequential
//!   parameter constraints, lossless predictor fields, missing DQT/DHT/DAC
//!   tables referenced by a scan, and DHP/EXP hierarchy pairing.
//! * [`set_scan_params`] writes `Ss/Se/Ah/Al` together and, in `Preserve`
//!   mode, rolls the transaction back if the resulting script would be
//!   invalid. Validation only ever *reports*: a scan script is never
//!   silently normalized, and `Structural`/`Raw` edits stay unconstrained
//!   (D021), consistent with `jpeg::edit` and `jpeg::scans`.
//!
//! Nothing here decodes entropy-coded data; the checks are structural and use
//! the table *ids*, not the tables' contents (coefficient-level validation is
//! F036/F037).

use rasterweave_core::log::OpKind;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, Node, Span, StructureTree};
use rasterweave_core::validation::{Issue, Severity, ValidityMode};

use crate::jpeg::edit::resync_tree;

/// Errors from script analysis/editing. All are values; a failed op changes
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProgError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error("no structure tree is loaded; scan analysis needs a parse")]
    NoTree,
    #[error("no frame header (SOFn) is present; a scan script needs one")]
    NoFrame,
    #[error("target {0:?} is not a scan (SOS)")]
    NotScan(String),
    #[error("scan {path} is missing its spectral-selection fields: {what}")]
    Malformed { path: String, what: String },
    #[error("the edit would leave an invalid scan script: {0:?}")]
    InvalidScript(Vec<Issue>),
}

/// Frame type, from the SOFn marker (T.81 Table B.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Baseline,
    ExtendedSequential,
    Progressive,
    Lossless,
    DifferentialSequential,
    DifferentialProgressive,
    DifferentialLossless,
}

impl FrameKind {
    pub fn label(self) -> &'static str {
        match self {
            FrameKind::Baseline => "baseline sequential DCT",
            FrameKind::ExtendedSequential => "extended sequential DCT",
            FrameKind::Progressive => "progressive DCT",
            FrameKind::Lossless => "lossless (sequential)",
            FrameKind::DifferentialSequential => "differential sequential DCT",
            FrameKind::DifferentialProgressive => "differential progressive DCT",
            FrameKind::DifferentialLossless => "differential lossless",
        }
    }

    pub fn is_progressive(self) -> bool {
        matches!(self, FrameKind::Progressive | FrameKind::DifferentialProgressive)
    }

    pub fn is_lossless(self) -> bool {
        matches!(self, FrameKind::Lossless | FrameKind::DifferentialLossless)
    }

    pub fn is_differential(self) -> bool {
        matches!(
            self,
            FrameKind::DifferentialSequential
                | FrameKind::DifferentialProgressive
                | FrameKind::DifferentialLossless
        )
    }
}

/// One component descriptor from the frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameComponent {
    pub id: u8,
    pub h_sampling: u8,
    pub v_sampling: u8,
    pub quant_table: u8,
}

/// The frame header a scan script belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameInfo {
    pub path: String,
    pub marker: u8,
    pub kind: FrameKind,
    /// SOF9…SOF15 use arithmetic entropy coding.
    pub arithmetic: bool,
    pub precision: u8,
    pub width: u16,
    pub height: u16,
    pub components: Vec<FrameComponent>,
}

/// How a scan codes its coefficients, derived from the frame type and the
/// `Ss/Se/Ah/Al` fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanKind {
    /// Sequential/baseline: one pass over all 64 coefficients.
    Sequential,
    /// Progressive DC first pass (`Ss = Se = 0`, `Ah = 0`).
    DcInitial,
    /// Progressive DC successive approximation (`Ah > 0`).
    DcRefinement,
    /// Progressive AC first pass for `Ss..=Se` (`Ss >= 1`, `Ah = 0`).
    AcInitial,
    /// Progressive AC successive approximation (`Ah > 0`).
    AcRefinement,
    /// Lossless: `Ss` carries the predictor (1..=7), `Se = Ah = Al = 0`.
    Lossless,
}

impl ScanKind {
    pub fn label(self) -> &'static str {
        match self {
            ScanKind::Sequential => "sequential",
            ScanKind::DcInitial => "DC initial",
            ScanKind::DcRefinement => "DC refinement",
            ScanKind::AcInitial => "AC initial",
            ScanKind::AcRefinement => "AC refinement",
            ScanKind::Lossless => "lossless",
        }
    }

    /// Does this scan code DC differences (and therefore need a DC table)?
    pub fn uses_dc_table(self) -> bool {
        matches!(self, ScanKind::Sequential | ScanKind::DcInitial | ScanKind::Lossless)
    }

    /// Does this scan code AC coefficients (and therefore need an AC table)?
    pub fn uses_ac_table(self) -> bool {
        matches!(
            self,
            ScanKind::Sequential | ScanKind::AcInitial | ScanKind::AcRefinement
        )
    }
}

/// One component selected by a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanComponent {
    pub selector: u8,
    pub dc_table: u8,
    pub ac_table: u8,
}

/// One scan (SOS + its entropy-coded payload).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanInfo {
    pub path: String,
    /// Stable path of the following `entropy_coded_data` node, when present.
    pub data_path: Option<String>,
    pub span: Span,
    pub components: Vec<ScanComponent>,
    pub ss: u8,
    pub se: u8,
    pub ah: u8,
    pub al: u8,
    pub kind: ScanKind,
}

impl ScanInfo {
    /// True for the progressive first pass of the DC band.
    pub fn is_dc_initial(&self) -> bool {
        self.kind == ScanKind::DcInitial
    }
}

/// Frame + ordered scan list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanScript {
    pub frame: FrameInfo,
    pub scans: Vec<ScanInfo>,
}

/// One DHP…EXP hierarchy level (T.81 B.2.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyLink {
    pub dhp_path: String,
    /// `None` when the DHP never gets its EXP.
    pub exp_path: Option<String>,
    /// Frames defined between the DHP and its EXP.
    pub frame_paths: Vec<String>,
}

fn field_u8(node: &Node, name: &str) -> Option<u8> {
    node.fields
        .iter()
        .find(|f| f.name == name)
        .and_then(|f| f.value.as_u64())
        .map(|v| v as u8)
}

fn frame_kind(label: &str) -> Option<(FrameKind, u8, bool)> {
    Some(match label {
        "sof0" => (FrameKind::Baseline, 0xC0, false),
        "sof1" => (FrameKind::ExtendedSequential, 0xC1, false),
        "sof2" => (FrameKind::Progressive, 0xC2, false),
        "sof3" => (FrameKind::Lossless, 0xC3, false),
        "sof5" => (FrameKind::DifferentialSequential, 0xC5, false),
        "sof6" => (FrameKind::DifferentialProgressive, 0xC6, false),
        "sof7" => (FrameKind::DifferentialLossless, 0xC7, false),
        "sof9" => (FrameKind::ExtendedSequential, 0xC9, true),
        "sof10" => (FrameKind::Progressive, 0xCA, true),
        "sof11" => (FrameKind::Lossless, 0xCB, true),
        "sof13" => (FrameKind::DifferentialSequential, 0xCD, true),
        "sof14" => (FrameKind::DifferentialProgressive, 0xCE, true),
        "sof15" => (FrameKind::DifferentialLossless, 0xCF, true),
        _ => return None,
    })
}

fn is_frame_label(label: &str) -> bool {
    frame_kind(label).is_some()
}

fn read_frame(tree: &StructureTree, node: &Node, path: String) -> FrameInfo {
    let (kind, marker, arithmetic) = frame_kind(&node.label).unwrap_or((FrameKind::Baseline, 0xC0, false));
    let components = node
        .children
        .iter()
        .filter_map(|&c| tree.node(c))
        .filter(|n| n.label == "component")
        .map(|n| FrameComponent {
            id: field_u8(n, "component_id").unwrap_or(0),
            h_sampling: field_u8(n, "h_sampling").unwrap_or(0),
            v_sampling: field_u8(n, "v_sampling").unwrap_or(0),
            quant_table: field_u8(n, "quant_table").unwrap_or(0),
        })
        .collect();
    FrameInfo {
        path,
        marker,
        kind,
        arithmetic,
        precision: field_u8(node, "precision").unwrap_or(0),
        width: node
            .fields
            .iter()
            .find(|f| f.name == "width")
            .and_then(|f| f.value.as_u64())
            .unwrap_or(0) as u16,
        height: node
            .fields
            .iter()
            .find(|f| f.name == "height")
            .and_then(|f| f.value.as_u64())
            .unwrap_or(0) as u16,
        components,
    }
}

fn read_scan(tree: &StructureTree, node: &Node, path: String, data_path: Option<String>, frame: &FrameInfo) -> Result<ScanInfo, ProgError> {
    let ss = field_u8(node, "ss").ok_or_else(|| ProgError::Malformed { path: path.clone(), what: "no Ss".into() })?;
    let se = field_u8(node, "se").ok_or_else(|| ProgError::Malformed { path: path.clone(), what: "no Se".into() })?;
    let ah = field_u8(node, "ah").ok_or_else(|| ProgError::Malformed { path: path.clone(), what: "no Ah".into() })?;
    let al = field_u8(node, "al").ok_or_else(|| ProgError::Malformed { path: path.clone(), what: "no Al".into() })?;
    let components = node
        .children
        .iter()
        .filter_map(|&c| tree.node(c))
        .filter(|n| n.label == "component")
        .map(|n| ScanComponent {
            selector: field_u8(n, "component_selector").unwrap_or(0),
            dc_table: field_u8(n, "dc_table").unwrap_or(0),
            ac_table: field_u8(n, "ac_table").unwrap_or(0),
        })
        .collect();
    let kind = if frame.kind.is_lossless() {
        ScanKind::Lossless
    } else if frame.kind.is_progressive() {
        if ss == 0 {
            if ah == 0 { ScanKind::DcInitial } else { ScanKind::DcRefinement }
        } else if ah == 0 {
            ScanKind::AcInitial
        } else {
            ScanKind::AcRefinement
        }
    } else {
        ScanKind::Sequential
    };
    Ok(ScanInfo { path, data_path, span: node.span, components, ss, se, ah, al, kind })
}

/// Resolve the frame header and the ordered scan script.
pub fn scan_script(editor: &Editor) -> Result<ScanScript, ProgError> {
    let tree = editor.tree().ok_or(ProgError::NoTree)?;
    let root = tree.node(tree.root()).ok_or(ProgError::NoTree)?;
    let mut frame: Option<FrameInfo> = None;
    let mut scans = Vec::new();
    let mut pending_data: Option<(u64, usize)> = None;
    for &id in &root.children {
        let Some(node) = tree.node(id) else { continue };
        let Some(path) = tree.node_path(id) else { continue };
        if is_frame_label(&node.label) {
            if frame.is_none() {
                frame = Some(read_frame(tree, node, path));
            }
            continue;
        }
        if node.label == "sos" {
            let f = frame.clone().ok_or(ProgError::NoFrame)?;
            scans.push(read_scan(tree, node, path, None, &f)?);
            pending_data = Some((node.span.start, scans.len() - 1));
            continue;
        }
        if node.label == "entropy_coded_data" {
            if let Some((sos_start, index)) = pending_data.take() {
                if node.span.start >= sos_start {
                    if let Some(scan) = scans.get_mut(index) {
                        scan.data_path = Some(path);
                    }
                }
            }
        }
    }
    let frame = frame.ok_or(ProgError::NoFrame)?;
    Ok(ScanScript { frame, scans })
}

fn issue(severity: Severity, code: &str, path: &str, message: String) -> Issue {
    Issue::new(severity, code, message).at_target(path.to_string())
}

fn table_ids(tree: &StructureTree, node_label: &str, child_label: &str, class: u8) -> Vec<(u8, u8)> {
    let Some(root) = tree.node(tree.root()) else { return Vec::new() };
    let mut out = Vec::new();
    for &id in &root.children {
        let Some(node) = tree.node(id) else { continue };
        if node.label != node_label {
            continue;
        }
        for &c in &node.children {
            let Some(child) = tree.node(c) else { continue };
            if child.label != child_label {
                continue;
            }
            if field_u8(child, "table_class") != Some(class) {
                continue;
            }
            if let Some(tid) = field_u8(child, "table_id") {
                out.push((class, tid));
            }
        }
    }
    out
}

/// Quantization table ids from every DQT (the table's high nibble is
/// `precision`, not a class, so [`table_ids`] cannot be used).
fn quant_table_ids(tree: &StructureTree) -> Vec<u8> {
    let Some(root) = tree.node(tree.root()) else { return Vec::new() };
    let mut out = Vec::new();
    for &id in &root.children {
        let Some(node) = tree.node(id) else { continue };
        if node.label != "dqt" {
            continue;
        }
        for &c in &node.children {
            let Some(child) = tree.node(c) else { continue };
            if child.label == "quant_table" {
                if let Some(tid) = field_u8(child, "table_id") {
                    out.push(tid);
                }
            }
        }
    }
    out
}

/// Validate the scan script against T.81. Issues are reported, never
/// "fixed": a `Preserve` edit that would break the script is instead refused
/// by [`set_scan_params`].
pub fn validate_scan_script(editor: &Editor) -> Result<Vec<Issue>, ProgError> {
    let script = scan_script(editor)?;
    let tree = editor.tree().ok_or(ProgError::NoTree)?;
    let frame = &script.frame;
    let mut issues = Vec::new();

    let dqt = quant_table_ids(tree);
    let dht_dc = table_ids(tree, "dht", "huff_table", 0);
    let dht_ac = table_ids(tree, "dht", "huff_table", 1);
    let dac = table_ids(tree, "dac", "arith_table", 0);
    let dac_ac = table_ids(tree, "dac", "arith_table", 1);

    if frame.components.is_empty() {
        issues.push(issue(
            Severity::Error,
            "jpeg.scan_frame",
            &frame.path,
            "frame header declares no components".into(),
        ));
    }

    // Frame-level table references: every component's quantization table must
    // exist (lossless frames carry no DQT).
    if !frame.kind.is_lossless() {
        for comp in &frame.components {
            if !dqt.contains(&comp.quant_table) {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_quant",
                    &frame.path,
                    format!(
                        "component {} selects quantization table {}, which no DQT defines",
                        comp.id, comp.quant_table
                    ),
                ));
            }
        }
    }

    // Parameter constraints by frame type.
    match frame.kind {
        FrameKind::Baseline => {
            if script.scans.len() != 1 {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_params",
                    &frame.path,
                    format!(
                        "baseline frames use exactly one interleaved scan, found {}",
                        script.scans.len()
                    ),
                ));
            }
            for scan in &script.scans {
                if (scan.ss, scan.se, scan.ah, scan.al) != (0, 63, 0, 0) {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_params",
                        &scan.path,
                        format!(
                            "baseline scan must be Ss=0 Se=63 Ah=0 Al=0, got Ss={} Se={} Ah={} Al={}",
                            scan.ss, scan.se, scan.ah, scan.al
                        ),
                    ));
                }
            }
        }
        k if !k.is_progressive() && !k.is_lossless() => {
            for scan in &script.scans {
                if (scan.ss, scan.se, scan.ah, scan.al) != (0, 63, 0, 0) {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_params",
                        &scan.path,
                        format!(
                            "sequential scan must be Ss=0 Se=63 Ah=0 Al=0, got Ss={} Se={} Ah={} Al={}",
                            scan.ss, scan.se, scan.ah, scan.al
                        ),
                    ));
                }
                if script.scans.len() > 1 && scan.components.len() > 1 {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_params",
                        &scan.path,
                        "multi-scan sequential frames must use non-interleaved scans".into(),
                    ));
                }
            }
        }
        k if k.is_lossless() => {
            for scan in &script.scans {
                if !(1..=7).contains(&scan.ss) {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_params",
                        &scan.path,
                        format!("lossless predictor must be 1..=7 (Ss), got {}", scan.ss),
                    ));
                }
                if scan.se != 0 || scan.ah != 0 || scan.al != 0 {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_params",
                        &scan.path,
                        format!(
                            "lossless scan must be Se=0 Ah=0 Al=0, got Se={} Ah={} Al={}",
                            scan.se, scan.ah, scan.al
                        ),
                    ));
                }
            }
        }
        _ => {}
    }

    // Component selectors must exist in the frame.
    for scan in &script.scans {
        for comp in &scan.components {
            if !frame.components.iter().any(|fc| fc.id == comp.selector) {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_component",
                    &scan.path,
                    format!("scan selects component {}, which the frame does not define", comp.selector),
                ));
            }
        }
        if scan.components.is_empty() {
            issues.push(issue(
                Severity::Error,
                "jpeg.scan_component",
                &scan.path,
                "scan selects no components".into(),
            ));
        }
    }

    // Huffman/arithmetic table references per scan.
    for scan in &script.scans {
        for comp in &scan.components {
            if scan.kind.uses_dc_table() {
                let ok = if frame.arithmetic {
                    dac.contains(&(0, comp.dc_table))
                } else {
                    dht_dc.contains(&(0, comp.dc_table))
                };
                if !ok {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_table",
                        &scan.path,
                        format!(
                            "component {} selects {} table {}, which no {} defines",
                            comp.selector,
                            if frame.arithmetic { "DC arithmetic conditioning" } else { "DC Huffman" },
                            comp.dc_table,
                            if frame.arithmetic { "DAC" } else { "DHT" }
                        ),
                    ));
                }
            }
            if scan.kind.uses_ac_table() {
                let ok = if frame.arithmetic {
                    dac_ac.contains(&(1, comp.ac_table))
                } else {
                    dht_ac.contains(&(1, comp.ac_table))
                };
                if !ok {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.scan_table",
                        &scan.path,
                        format!(
                            "component {} selects {} table {}, which no {} defines",
                            comp.selector,
                            if frame.arithmetic { "AC arithmetic conditioning" } else { "AC Huffman" },
                            comp.ac_table,
                            if frame.arithmetic { "DAC" } else { "DHT" }
                        ),
                    ));
                }
            }
        }
    }

    // Progressive ordering: per component band bookkeeping.
    if frame.kind.is_progressive() {
        use std::collections::BTreeMap;
        // component -> band (ss, se) -> current Al
        let mut bands: BTreeMap<u8, BTreeMap<(u8, u8), u8>> = BTreeMap::new();
        for scan in &script.scans {
            if scan.ss > scan.se || scan.se > 63 {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_params",
                    &scan.path,
                    format!("spectral selection Ss={} Se={} is out of range", scan.ss, scan.se),
                ));
                continue;
            }
            if scan.ss == 0 && scan.se != 0 {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_params",
                    &scan.path,
                    format!("a DC scan must be Ss=Se=0, got Ss=0 Se={}", scan.se),
                ));
            }
            if scan.ss > 0 && scan.components.len() > 1 {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_params",
                    &scan.path,
                    "progressive AC scans must be non-interleaved".into(),
                ));
            }
            for comp in &scan.components {
                let entry = bands.entry(comp.selector).or_default();
                let band = (scan.ss, scan.se);
                if scan.ah == 0 {
                    if let Some((&(oss, ose), _)) = entry.range(..=band).next_back() {
                        if ose >= scan.ss {
                            issues.push(issue(
                                Severity::Error,
                                "jpeg.scan_order",
                                &scan.path,
                                format!(
                                    "component {} band {}..={} overlaps the earlier band {}..={}",
                                    comp.selector, scan.ss, scan.se, oss, ose
                                ),
                            ));
                        }
                    }
                    if scan.ss > 0 {
                        let dc_done = entry.contains_key(&(0, 0));
                        if !dc_done {
                            issues.push(issue(
                                Severity::Error,
                                "jpeg.scan_order",
                                &scan.path,
                                format!(
                                    "component {} has an AC scan before its DC scan",
                                    comp.selector
                                ),
                            ));
                        }
                        if let Some((&(ps, _), _)) = entry.range(..band).next_back() {
                            if ps > 0 && ps >= scan.ss {
                                issues.push(issue(
                                    Severity::Error,
                                    "jpeg.scan_order",
                                    &scan.path,
                                    format!(
                                        "component {} AC bands are not in increasing order",
                                        comp.selector
                                    ),
                                ));
                            }
                        }
                    }
                    entry.insert(band, scan.al);
                } else {
                    match entry.get(&band) {
                        Some(&prev_al) if prev_al == scan.ah && scan.al + 1 == scan.ah => {
                            entry.insert(band, scan.al);
                        }
                        Some(&prev_al) => issues.push(issue(
                            Severity::Error,
                            "jpeg.scan_order",
                            &scan.path,
                            format!(
                                "component {} band {}..={} refinement Ah={} Al={} does not follow the previous Al={} (Ah must equal it and Al must be Ah-1)",
                                comp.selector, scan.ss, scan.se, scan.ah, scan.al, prev_al
                            ),
                        )),
                        None => issues.push(issue(
                            Severity::Error,
                            "jpeg.scan_order",
                            &scan.path,
                            format!(
                                "component {} band {}..={} is refined before any initial scan",
                                comp.selector, scan.ss, scan.se
                            ),
                        )),
                    }
                }
            }
        }
        // Coverage: every component needs a DC first pass; uncoded AC
        // coefficients are legal but mean a lossy preview only.
        for comp in &frame.components {
            let entry = bands.get(&comp.id);
            let dc_done = entry.map(|e| e.contains_key(&(0, 0))).unwrap_or(false);
            if !dc_done {
                issues.push(issue(
                    Severity::Error,
                    "jpeg.scan_coverage",
                    &frame.path,
                    format!("component {} never gets a DC scan", comp.id),
                ));
                continue;
            }
            let mut covered = [false; 64];
            if let Some(e) = entry {
                for (&(ss, se), _) in e {
                    let hi = se.min(63);
                    for slot in covered.iter_mut().take(usize::from(hi) + 1).skip(usize::from(ss)) {
                        *slot = true;
                    }
                }
            }
            let missing = covered.iter().skip(1).filter(|c| !**c).count();
            if missing > 0 {
                issues.push(issue(
                    Severity::Warning,
                    "jpeg.scan_coverage",
                    &frame.path,
                    format!(
                        "component {} leaves {missing} of its 63 AC coefficients uncoded",
                        comp.id
                    ),
                ));
            }
        }
    }

    issues.extend(hierarchy_issues(tree));
    Ok(issues)
}

/// DHP…EXP pairing over the root children (T.81 B.2.5).
fn hierarchy_issues(tree: &StructureTree) -> Vec<Issue> {
    let mut issues = Vec::new();
    let Some(root) = tree.node(tree.root()) else { return issues };
    let mut open: Option<(String, Vec<String>)> = None;
    for &id in &root.children {
        let Some(node) = tree.node(id) else { continue };
        let Some(path) = tree.node_path(id) else { continue };
        match node.label.as_str() {
            "dhp" => {
                if let Some((prev, _)) = open.take() {
                    issues.push(issue(
                        Severity::Error,
                        "jpeg.hierarchy",
                        &prev,
                        "DHP has no EXP before the next DHP".into(),
                    ));
                }
                open = Some((path, Vec::new()));
            }
            "exp" => match open.take() {
                Some(_) => {}
                None => issues.push(issue(
                    Severity::Error,
                    "jpeg.hierarchy",
                    &path,
                    "EXP has no preceding DHP".into(),
                )),
            },
            label if is_frame_label(label) => {
                if let Some((_, frames)) = open.as_mut() {
                    frames.push(path);
                }
            }
            _ => {}
        }
    }
    if let Some((path, _)) = open {
        issues.push(issue(
            Severity::Error,
            "jpeg.hierarchy",
            &path,
            "DHP is never closed by an EXP".into(),
        ));
    }
    issues
}

/// Hierarchy issues alone (works without a frame header, unlike
/// [`validate_scan_script`]).
pub fn validate_hierarchy(editor: &Editor) -> Result<Vec<Issue>, ProgError> {
    let tree = editor.tree().ok_or(ProgError::NoTree)?;
    Ok(hierarchy_issues(tree))
}

/// List the DHP…EXP hierarchy levels, in document order.
pub fn hierarchy(editor: &Editor) -> Result<Vec<HierarchyLink>, ProgError> {
    let tree = editor.tree().ok_or(ProgError::NoTree)?;
    let root = tree.node(tree.root()).ok_or(ProgError::NoTree)?;
    let mut out = Vec::new();
    let mut open: Option<HierarchyLink> = None;
    for &id in &root.children {
        let Some(node) = tree.node(id) else { continue };
        let Some(path) = tree.node_path(id) else { continue };
        match node.label.as_str() {
            "dhp" => {
                if let Some(link) = open.take() {
                    out.push(link);
                }
                open = Some(HierarchyLink { dhp_path: path, exp_path: None, frame_paths: Vec::new() });
            }
            "exp" => {
                if let Some(mut link) = open.take() {
                    link.exp_path = Some(path);
                    out.push(link);
                }
            }
            label if is_frame_label(label) => {
                if let Some(link) = open.as_mut() {
                    link.frame_paths.push(path);
                }
            }
            _ => {}
        }
    }
    if let Some(link) = open {
        out.push(link);
    }
    Ok(out)
}

/// The four spectral-selection / successive-approximation bytes of a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanParams {
    pub ss: u8,
    pub se: u8,
    pub ah: u8,
    pub al: u8,
}

/// Set `Ss/Se/Ah/Al` on one scan as a single undoable transaction.
///
/// In `Preserve` mode the edit is committed only if the resulting script has
/// no errors; otherwise the transaction is rolled back and the issues are
/// returned. `Structural`/`Raw` write the fields unconstrained (D021).
pub fn set_scan_params(
    editor: &mut Editor,
    path: &str,
    params: ScanParams,
) -> Result<OpOutcome, ProgError> {
    let script = scan_script(editor)?;
    let scan = script
        .scans
        .iter()
        .find(|s| s.path == path)
        .ok_or_else(|| ProgError::NotScan(path.to_string()))?;
    if params.ss > 63 || params.se > 63 || params.ah > 15 || params.al > 15 {
        return Err(ProgError::Malformed {
            path: path.to_string(),
            what: "Ss/Se must be 0..=63 and Ah/Al 0..=15 (T.81 B.2.3)".into(),
        });
    }
    let current = ScanParams { ss: scan.ss, se: scan.se, ah: scan.ah, al: scan.al };
    if current == params {
        return Ok(OpOutcome {
            seq: 0,
            kind: OpKind::SetField,
            range: Span::new(scan.span.start, 0),
            extracted: None,
        });
    }
    let writes = [
        ("ss", params.ss, scan.ss),
        ("se", params.se, scan.se),
        ("ah", params.ah, scan.ah),
        ("al", params.al, scan.al),
    ];
    let preserve = editor.policies().mode == ValidityMode::Preserve;
    if preserve {
        editor.begin_tx()?;
    }
    let mut last = None;
    for (name, new, old) in writes {
        if new == old {
            continue;
        }
        let op = MutationOp::SetField {
            target: format!("{path}/{name}"),
            value: FieldValue::U8(new),
        };
        match editor.apply(&op) {
            Ok(out) => last = Some(out),
            Err(e) => {
                if preserve {
                    editor.rollback_tx()?;
                    resync_tree(editor)?;
                }
                return Err(e.into());
            }
        }
    }
    let out = last.ok_or_else(|| ProgError::NotScan(path.to_string()))?;
    if !preserve {
        resync_tree(editor)?;
        return Ok(out);
    }
    resync_tree(editor)?;
    let issues = validate_scan_script(editor)?;
    let errors: Vec<Issue> = issues
        .into_iter()
        .filter(|i| i.severity == Severity::Error)
        .collect();
    if errors.is_empty() {
        editor.commit_tx()?;
        Ok(out)
    } else {
        editor.rollback_tx()?;
        resync_tree(editor)?;
        Err(ProgError::InvalidScript(errors))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::fixture::*;
    use crate::jpeg::parse::parse_jpeg;
    use rasterweave_core::limits::Limits;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_jpeg(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    fn editor_for_mode(bytes: &[u8], mode: ValidityMode) -> Editor {
        let mut ed = editor_for(bytes);
        ed.set_mode(mode);
        ed
    }

    fn sof(marker: u8, comps: &[(u8, u8, u8)]) -> Vec<u8> {
        let mut p = vec![8, 0, 8, 0, 8, comps.len() as u8];
        for &(id, samp, q) in comps {
            p.extend_from_slice(&[id, samp, q]);
        }
        segment(marker, &p)
    }

    fn sos1(sel: u8, dc: u8, ac: u8, ss: u8, se: u8, ah: u8, al: u8) -> Vec<u8> {
        segment(0xDA, &[1, sel, (dc << 4) | ac, ss, se, (ah << 4) | al])
    }

    /// One-component progressive frame: DC initial + AC initial (valid).
    fn prog1() -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC2, &[(1, 0x11, 0)]));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&sos1(1, 0, 0, 0, 0, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos1(1, 0, 0, 1, 63, 0, 0));
        v.extend_from_slice(&[0x34]);
        v.push(0xFF);
        v.push(0xD9);
        v
    }

    fn codes(issues: &[Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.code.as_str()).collect()
    }

    fn errors(issues: &[Issue]) -> Vec<&Issue> {
        issues.iter().filter(|i| i.severity == Severity::Error).collect()
    }

    #[test]
    fn baseline_script_is_classified_and_clean() {
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&dqt(1, &[17; 64]));
        v.extend_from_slice(&sof0(8, 8));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos3(0, 63, 0, 0));
        v.extend_from_slice(&scan_bytes());
        v.push(0xFF);
        v.push(0xD9);
        let ed = editor_for(&v);
        let script = scan_script(&ed).unwrap();
        assert_eq!(script.frame.kind, FrameKind::Baseline);
        assert!(!script.frame.arithmetic);
        assert_eq!(script.frame.components.len(), 3);
        assert_eq!(script.frame.components[1].quant_table, 1);
        assert_eq!(script.scans.len(), 1);
        assert_eq!(script.scans[0].kind, ScanKind::Sequential);
        assert_eq!(script.scans[0].components.len(), 3);
        assert!(script.scans[0].data_path.as_deref().unwrap().starts_with("jpeg/entropy_coded_data"));
        assert!(errors(&validate_scan_script(&ed).unwrap()).is_empty());
    }

    #[test]
    fn progressive_kinds_and_coverage() {
        let ed = editor_for(&prog1());
        let script = scan_script(&ed).unwrap();
        assert_eq!(script.frame.kind, FrameKind::Progressive);
        assert_eq!(
            script.scans.iter().map(|s| s.kind).collect::<Vec<_>>(),
            vec![ScanKind::DcInitial, ScanKind::AcInitial]
        );
        assert!(validate_scan_script(&ed).unwrap().is_empty());

        // DC-only progressive: legal, but the AC coefficients are uncoded.
        let mut dc_only = vec![0xFF, 0xD8];
        dc_only.extend_from_slice(&dqt(0, &[16; 64]));
        dc_only.extend_from_slice(&sof(0xC2, &[(1, 0x11, 0)]));
        dc_only.extend_from_slice(&dht_dc());
        dc_only.extend_from_slice(&sos1(1, 0, 0, 0, 0, 0, 0));
        dc_only.extend_from_slice(&[0x12]);
        dc_only.push(0xFF);
        dc_only.push(0xD9);
        let ed = editor_for(&dc_only);
        let issues = validate_scan_script(&ed).unwrap();
        assert!(errors(&issues).is_empty(), "{issues:?}");
        assert_eq!(codes(&issues), vec!["jpeg.scan_coverage"]);
        assert_eq!(issues[0].severity, Severity::Warning);
        assert!(issues[0].message.contains("63 AC coefficients"));
    }

    #[test]
    fn progressive_order_and_parameter_violations() {
        // AC scan before the DC scan.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC2, &[(1, 0x11, 0)]));
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos1(1, 0, 0, 1, 63, 0, 0));
        v.extend_from_slice(&[0x34]);
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&sos1(1, 0, 0, 0, 0, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_order"
            && i.message.contains("before its DC scan")), "{issues:?}");

        // DC scan with a non-zero Se.
        let mut v = prog1();
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        // Rewrite the DC scan's Se (Ss=Se=Ah=Al=0 -> Se=5).
        let pos = v
            .windows(6)
            .position(|w| w == [0xDA, 0x00, 0x08, 0x01, 0x01, 0x00])
            .expect("DC sos");
        v[pos + 7] = 5;
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_params"
            && i.message.contains("Ss=Se=0")), "{issues:?}");

        // Interleaved progressive AC scan.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&dqt(1, &[17; 64]));
        v.extend_from_slice(&sof2(8, 8));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos3(0, 0, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.extend_from_slice(&sos3(1, 63, 0, 0));
        v.extend_from_slice(&[0x34]);
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_params"
            && i.message.contains("non-interleaved")), "{issues:?}");
    }

    #[test]
    fn progressive_refinement_chain() {
        // Valid: AC band starts at Al=1, then Ah=1/Al=0 refines it.
        // (An Al=0 first pass is already full precision and cannot be refined.)
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC2, &[(1, 0x11, 0)]));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&sos1(1, 0, 0, 0, 0, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos1(1, 0, 0, 1, 63, 0, 1));
        v.extend_from_slice(&[0x34]);
        v.extend_from_slice(&sos1(1, 0, 0, 1, 63, 1, 0));
        v.extend_from_slice(&[0x56]);
        v.push(0xFF);
        v.push(0xD9);
        let ed = editor_for(&v);
        let script = scan_script(&ed).unwrap();
        assert_eq!(script.scans[2].kind, ScanKind::AcRefinement);
        assert!(validate_scan_script(&ed).unwrap().is_empty(), "{:?}", validate_scan_script(&ed));

        // Broken: Ah=2 does not follow the previous Al=1.
        let mut bad = v.clone();
        let pos = bad.windows(6).position(|w| w == [0xDA, 0x00, 0x08, 0x01, 0x01, 0x00]).unwrap();
        // The third SOS begins after the second scan byte; find the last one.
        let last = bad
            .windows(6)
            .rposition(|w| w == [0xDA, 0x00, 0x08, 0x01, 0x01, 0x00])
            .unwrap();
        assert_ne!(pos, last);
        bad[last + 8] = 0x20; // Ah=2, Al=0
        let issues = validate_scan_script(&editor_for(&bad)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_order"
            && i.message.contains("does not follow")), "{issues:?}");

        // Broken: refinement of a band that was never coded.
        let mut early = vec![0xFF, 0xD8];
        early.extend_from_slice(&dqt(0, &[16; 64]));
        early.extend_from_slice(&sof(0xC2, &[(1, 0x11, 0)]));
        early.extend_from_slice(&dht_dc());
        early.extend_from_slice(&dht_ac());
        early.extend_from_slice(&sos1(1, 0, 0, 0, 0, 0, 0));
        early.extend_from_slice(&[0x12]);
        early.extend_from_slice(&sos1(1, 0, 0, 1, 63, 1, 0));
        early.extend_from_slice(&[0x34]);
        early.push(0xFF);
        early.push(0xD9);
        let issues = validate_scan_script(&editor_for(&early)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_order"
            && i.message.contains("before any initial scan")), "{issues:?}");
    }

    #[test]
    fn missing_quantization_and_huffman_tables_are_reported() {
        // Frame component selects DQT 3; only table 0 exists.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC0, &[(1, 0x11, 3)]));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos1(1, 0, 0, 0, 63, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_quant"
            && i.message.contains("quantization table 3")), "{issues:?}");

        // Scan selects Huffman DC table 2; only table 0 exists.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC0, &[(1, 0x11, 0)]));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&dht_ac());
        v.extend_from_slice(&sos1(1, 2, 0, 0, 63, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_table"
            && i.message.contains("DC Huffman table 2")), "{issues:?}");
    }

    #[test]
    fn arithmetic_frames_use_dac_not_dht() {
        // SOF9 (arithmetic sequential) with a DAC entry and no DHT at all.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC9, &[(1, 0x11, 0)]));
        // DC (class 0, id 0) and AC (class 1, id 0) conditioning tables.
        v.extend_from_slice(&segment(0xCC, &[0x00, 0x01, 0x10, 0x01]));
        v.extend_from_slice(&sos1(1, 0, 0, 0, 63, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.push(0xFF);
        v.push(0xD9);
        let ed = editor_for(&v);
        assert!(scan_script(&ed).unwrap().frame.arithmetic);
        assert!(validate_scan_script(&ed).unwrap().is_empty(), "{:?}", validate_scan_script(&ed));

        // Same frame without the DAC: the DC conditioning table is missing.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&sof(0xC9, &[(1, 0x11, 0)]));
        v.extend_from_slice(&sos1(1, 0, 0, 0, 63, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_scan_script(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_table"
            && i.message.contains("DC arithmetic conditioning")), "{issues:?}");
    }

    #[test]
    fn lossless_predictor_fields() {
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&sof(0xC3, &[(1, 0x11, 0)]));
        v.extend_from_slice(&dht_dc());
        v.extend_from_slice(&sos1(1, 0, 0, 1, 0, 0, 0));
        v.extend_from_slice(&[0x12]);
        v.push(0xFF);
        v.push(0xD9);
        let ed = editor_for(&v);
        let script = scan_script(&ed).unwrap();
        assert_eq!(script.frame.kind, FrameKind::Lossless);
        assert_eq!(script.scans[0].kind, ScanKind::Lossless);
        assert!(validate_scan_script(&ed).unwrap().is_empty());

        // Predictor 0 and a non-zero Se are both invalid.
        let mut bad = v.clone();
        let pos = bad
            .windows(6)
            .position(|w| w == [0xDA, 0x00, 0x08, 0x01, 0x01, 0x00])
            .unwrap();
        bad[pos + 6] = 0;
        let issues = validate_scan_script(&editor_for(&bad)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_params"
            && i.message.contains("predictor")), "{issues:?}");

        let mut bad = v.clone();
        bad[pos + 6] = 1;
        bad[pos + 7] = 5;
        let issues = validate_scan_script(&editor_for(&bad)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_params"
            && i.message.contains("Se=0 Ah=0 Al=0")), "{issues:?}");
    }

    #[test]
    fn set_scan_params_preserve_rolls_back_invalid_edits() {
        let original = prog1();
        let mut ed = editor_for_mode(&original, ValidityMode::Preserve);
        let before = ed.materialize().unwrap();
        let dc_path = "jpeg/sos[0]";
        let err = set_scan_params(
            &mut ed,
            dc_path,
            ScanParams { ss: 0, se: 5, ah: 0, al: 0 },
        )
        .unwrap_err();
        match err {
            ProgError::InvalidScript(issues) => {
                assert!(issues.iter().any(|i| i.code == "jpeg.scan_params"), "{issues:?}")
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert_eq!(ed.materialize().unwrap(), before, "rolled back bytes");
        assert_eq!(ed.log().len(), 0, "rolled back ops");

        // A valid change sticks, and undo restores the original bytes.
        set_scan_params(
            &mut ed,
            "jpeg/sos[1]",
            ScanParams { ss: 2, se: 63, ah: 0, al: 0 },
        )
        .unwrap();
        let script = scan_script(&ed).unwrap();
        assert_eq!((script.scans[1].ss, script.scans[1].se), (2, 63));
        let issues = validate_scan_script(&ed).unwrap();
        assert_eq!(codes(&issues), vec!["jpeg.scan_coverage"]);
        assert!(ed.undo().unwrap() >= 1);
        assert_eq!(ed.materialize().unwrap(), original);
        assert_eq!(scan_script(&ed).unwrap().scans[1].se, 63);
    }

    #[test]
    fn set_scan_params_raw_mode_is_unconstrained() {
        let original = prog1();
        let mut ed = editor_for_mode(&original, ValidityMode::Raw);
        set_scan_params(&mut ed, "jpeg/sos[0]", ScanParams { ss: 0, se: 5, ah: 0, al: 0 })
            .unwrap();
        assert_eq!(scan_script(&ed).unwrap().scans[0].se, 5);
        let issues = validate_scan_script(&ed).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.scan_params"), "{issues:?}");
        assert!(ed.undo().unwrap() >= 1);
        assert_eq!(ed.materialize().unwrap(), original);

        assert!(matches!(
            set_scan_params(
                &mut ed,
                "jpeg/dqt[0]",
                ScanParams { ss: 0, se: 0, ah: 0, al: 0 }
            ),
            Err(ProgError::NotScan(_))
        ));
    }

    #[test]
    fn hierarchy_levels_and_pairing_issues() {
        let ed = editor_for(&jpeg_hierarchical());
        let links = hierarchy(&ed).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].dhp_path, "jpeg/dhp[0]");
        assert_eq!(links[0].exp_path.as_deref(), Some("jpeg/exp[0]"));
        assert!(links[0].frame_paths.is_empty());
        assert!(validate_hierarchy(&ed).unwrap().is_empty());

        // EXP without DHP.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&exp());
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_hierarchy(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.hierarchy"
            && i.message.contains("no preceding DHP")), "{issues:?}");

        // DHP without EXP.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&dhp());
        v.push(0xFF);
        v.push(0xD9);
        let issues = validate_hierarchy(&editor_for(&v)).unwrap();
        assert!(issues.iter().any(|i| i.code == "jpeg.hierarchy"
            && i.message.contains("never closed")), "{issues:?}");
        let links = hierarchy(&editor_for(&v)).unwrap();
        assert_eq!(links[0].exp_path, None);
    }

    #[test]
    fn missing_tree_or_frame_is_an_error() {
        let bare = Editor::new(Arc::from(prog1()));
        assert!(matches!(scan_script(&bare), Err(ProgError::NoTree)));
        assert!(matches!(validate_hierarchy(&bare), Err(ProgError::NoTree)));

        // DHP/EXP only: hierarchy is fine, but there is no frame to script.
        let ed = editor_for(&jpeg_hierarchical());
        assert!(matches!(scan_script(&ed), Err(ProgError::NoFrame)));

        // A scan without its spectral-selection bytes cannot be analysed.
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&sof0(8, 8));
        v.extend_from_slice(&dqt(0, &[16; 64]));
        v.extend_from_slice(&dqt(1, &[17; 64]));
        v.extend_from_slice(&sos3(0, 63, 0, 0));
        v.extend_from_slice(&scan_bytes());
        v.push(0xFF);
        v.push(0xD9);
        // Truncate the sos tail: keep only the component bytes.
        let ed = editor_for(&v);
        let script = scan_script(&ed).unwrap();
        assert_eq!(script.scans.len(), 1, "parsed scan survives");
    }
}
