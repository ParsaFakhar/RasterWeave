//! Span tree: nodes, fields, source spans, stable paths, cross lookup
//! (F003; TASK 3.3/3.12; ARCHITECTURE §3; inventory C15/C51).
//!
//! The tree is an arena of [`Node`]s indexed by [`NodeId`]. Every node and
//! field keeps its source byte [`Span`] in *original-file coordinates*, so
//! unknown, malformed, reserved and trailing regions stay addressable and are
//! preserved verbatim by the piece-table document. Payload bytes are never
//! copied into the tree: nodes reference them by span (lazy payload model).
//!
//! Stable paths: `root/label[i]/label[j]/field` where `[i]` is the index among
//! same-label siblings. Generated paths always carry indices; resolution also
//! accepts an unindexed label when it is unique among siblings. Paths survive
//! reparse of identical structure and address ops in sessions (F008).

use serde::{Deserialize, Serialize};

/// Errors produced while building or addressing a tree.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TreeError {
    #[error("node id {0} does not exist")]
    NoSuchNode(usize),
    #[error("label {0:?} is empty or contains reserved path characters / [ ]")]
    InvalidLabel(String),
    #[error("field name {0:?} is empty or contains reserved path characters / [ ]")]
    InvalidFieldName(String),
    #[error("field name {0:?} collides with a child node label (ambiguous path)")]
    AmbiguousPath(String),
    #[error("duplicate field name {0:?} in the same node")]
    DuplicateField(String),
    #[error("tree depth overflow")]
    DepthOverflow,
    #[error("integrity violation: {0}")]
    Integrity(&'static str),
}

/// A byte range in original-file coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: u64,
    pub len: u64,
}

impl Span {
    pub fn new(start: u64, len: u64) -> Self {
        Self { start, len }
    }

    /// Checked exclusive end; `None` on overflow (never clamped).
    pub fn checked_end(&self) -> Option<u64> {
        self.start.checked_add(self.len)
    }

    /// Whether `offset` lies inside this span. Overflow ⇒ not contained.
    pub fn contains(&self, offset: u64) -> bool {
        match self.checked_end() {
            Some(end) => self.start <= offset && offset < end,
            None => false,
        }
    }

    /// Whether two spans share at least one byte. Overflow ⇒ no overlap.
    pub fn overlaps(&self, other: &Span) -> bool {
        match (self.checked_end(), other.checked_end()) {
            (Some(a), Some(b)) => self.start < b && other.start < a && self.len > 0 && other.len > 0,
            _ => false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Arena index of a node; stable for the lifetime of one tree.
pub type NodeId = usize;

/// What a node represents. Unknown/malformed/trailing content is *kept* as
/// its own node with a verbatim span — never dropped (TASK 3.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    /// Tree root (the file itself).
    Root,
    /// Generic grouping (chunk lists, IFD chains, box containers…).
    Container,
    /// A recognized format structure (chunk, segment, box, header…).
    Structure,
    /// Byte payload referenced by span, not interpreted (compressed data…).
    Payload,
    /// Unrecognized region, preserved verbatim.
    Opaque,
    /// Recognized but broken region, preserved verbatim.
    Malformed,
    /// Bytes after the logical end of the format, preserved verbatim.
    Trailing,
}

/// Preservation-relevant annotations, independent of [`NodeKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NodeFlags {
    /// Structure not recognized by the adapter.
    pub unknown: bool,
    /// Structure recognized but inconsistent/broken.
    pub malformed: bool,
    /// Located after the logical end of the file.
    pub trailing: bool,
    /// Reserved/padding region that must be retained.
    pub reserved: bool,
}

/// Byte order for fixed-width numeric field write-back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Endian {
    Little,
    Big,
}

/// Interpreted type of a field value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldTy {
    U8,
    U16,
    U32,
    U64,
    I64,
    F32,
    F64,
    Bytes,
    Text,
    Enum,
    Bits,
    Array,
}

/// An interpreted field value. The underlying bytes always remain in the
/// document; this is the *interpretation* layer of Engine 2 (TASK 3.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FieldValue {
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    I64(i64),
    F32(f32),
    F64(f64),
    Bytes(Vec<u8>),
    Text(String),
    Enum { raw: u64, name: Option<String> },
    Bits { raw: u64, width: u8 },
    Array(Vec<FieldValue>),
}

impl FieldValue {
    pub fn ty(&self) -> FieldTy {
        match self {
            Self::U8(_) => FieldTy::U8,
            Self::U16(_) => FieldTy::U16,
            Self::U32(_) => FieldTy::U32,
            Self::U64(_) => FieldTy::U64,
            Self::I64(_) => FieldTy::I64,
            Self::F32(_) => FieldTy::F32,
            Self::F64(_) => FieldTy::F64,
            Self::Bytes(_) => FieldTy::Bytes,
            Self::Text(_) => FieldTy::Text,
            Self::Enum { .. } => FieldTy::Enum,
            Self::Bits { .. } => FieldTy::Bits,
            Self::Array(_) => FieldTy::Array,
        }
    }

    /// Integer-like view used by generic set/compare paths. Non-integer
    /// values (floats, bytes, text, arrays) return `None`.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::U8(v) => Some(u64::from(*v)),
            Self::U16(v) => Some(u64::from(*v)),
            Self::U32(v) => Some(u64::from(*v)),
            Self::U64(v) => Some(*v),
            Self::I64(v) => u64::try_from(*v).ok(),
            Self::Enum { raw, .. } => Some(*raw),
            Self::Bits { raw, .. } => Some(*raw),
            _ => None,
        }
    }
}

/// One interpreted field: name, source span, value, and the encoding metadata
/// needed to write an edited value back to bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    /// Where the field's bytes live (original coordinates).
    pub span: Span,
    pub value: FieldValue,
    /// Byte order for fixed-width numerics; `None` for bytes/text/arrays.
    pub endian: Option<Endian>,
    /// For `Bits` values: shift of the bit run from the LSB of the first span
    /// byte. `None` for whole-byte fields.
    pub bit_offset: Option<u8>,
}

impl Field {
    pub fn new(name: impl Into<String>, span: Span, value: FieldValue) -> Self {
        Self { name: name.into(), span, value, endian: None, bit_offset: None }
    }

    pub fn with_endian(mut self, endian: Endian) -> Self {
        self.endian = Some(endian);
        self
    }

    pub fn with_bit_offset(mut self, shift: u8) -> Self {
        self.bit_offset = Some(shift);
        self
    }
}

/// A tree node. `id` is its arena index; children/parent are arena links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub kind: NodeKind,
    pub label: String,
    /// Source span in original-file coordinates.
    pub span: Span,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub fields: Vec<Field>,
    pub flags: NodeFlags,
    /// Distance from the root (root = 0); used for innermost-hit lookup.
    pub depth: u32,
}

/// An arena-backed structure tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StructureTree {
    nodes: Vec<Node>,
    root: NodeId,
}

impl StructureTree {
    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Preorder walk over all node ids.
    pub fn walk(&self) -> Walk<'_> {
        Walk { tree: self, stack: vec![self.root] }
    }

    fn segment_for(&self, id: NodeId) -> Option<String> {
        let node = self.node(id)?;
        let parent = node.parent?;
        let parent_node = self.node(parent)?;
        let index = parent_node
            .children
            .iter()
            .filter(|&&c| self.node(c).map(|n| n.label == node.label).unwrap_or(false))
            .position(|&c| c == id)?;
        Some(format!("{}[{}]", node.label, index))
    }

    /// Stable path of a node, e.g. `png/chunk[3]`. Root path is its label.
    pub fn node_path(&self, id: NodeId) -> Option<String> {
        let mut segments = Vec::new();
        let mut cur = id;
        loop {
            let node = self.node(cur)?;
            match node.parent {
                None => {
                    segments.push(node.label.clone());
                    break;
                }
                Some(parent) => {
                    segments.push(self.segment_for(cur)?);
                    cur = parent;
                }
            }
        }
        segments.reverse();
        Some(segments.join("/"))
    }

    /// Stable path of a field: its node's path plus `/field_name`.
    pub fn field_path(&self, node: NodeId, field_index: usize) -> Option<String> {
        let field = self.node(node)?.fields.get(field_index)?;
        Some(format!("{}/{}", self.node_path(node)?, field.name))
    }

    /// Resolve a stable path to a node or a field.
    pub fn resolve_path(&self, path: &str) -> Option<PathTarget> {
        let mut segments = path.split('/');
        let root_label = segments.next()?;
        if root_label != self.node(self.root)?.label {
            return None;
        }
        let mut cur = self.root;
        let mut remaining: Vec<&str> = segments.collect();
        while let Some(seg) = remaining.first().copied() {
            remaining.remove(0);
            let (label, index) = parse_segment(seg)?;
            let node = self.node(cur)?;
            let matches: Vec<NodeId> = node
                .children
                .iter()
                .copied()
                .filter(|&c| self.node(c).map(|n| n.label == label).unwrap_or(false))
                .collect();
            let chosen = match index {
                Some(i) => matches.get(i).copied(),
                None => {
                    if matches.len() == 1 {
                        matches.first().copied()
                    } else if matches.is_empty() && remaining.is_empty() {
                        // Last segment may name a field of the current node.
                        let fi = node.fields.iter().position(|f| f.name == label)?;
                        return Some(PathTarget::Field(cur, fi));
                    } else {
                        None
                    }
                }
            };
            cur = chosen?;
        }
        Some(PathTarget::Node(cur))
    }

    /// Innermost node whose span contains `offset` (original coordinates).
    /// Ties: greatest depth, then smallest span, then lowest id.
    pub fn node_at_offset(&self, offset: u64) -> Option<NodeId> {
        let mut best: Option<NodeId> = None;
        for (id, node) in self.nodes.iter().enumerate() {
            if !node.span.contains(offset) {
                continue;
            }
            best = Some(match best {
                None => id,
                Some(b) => {
                    let bn = self.node(b)?;
                    if (node.depth, std::cmp::Reverse(node.span.len), std::cmp::Reverse(id))
                        > (bn.depth, std::cmp::Reverse(bn.span.len), std::cmp::Reverse(b))
                    {
                        id
                    } else {
                        b
                    }
                }
            });
        }
        best
    }

    /// Innermost field whose span contains `offset`. Ties: deepest node,
    /// smallest field span, lowest node id, lowest field index.
    pub fn field_at_offset(&self, offset: u64) -> Option<(NodeId, usize)> {
        let mut best: Option<(NodeId, usize)> = None;
        for (id, node) in self.nodes.iter().enumerate() {
            for (fi, field) in node.fields.iter().enumerate() {
                if !field.span.contains(offset) {
                    continue;
                }
                best = Some(match best {
                    None => (id, fi),
                    Some((bid, bfi)) => {
                        let bn = self.node(bid)?;
                        let bf = bn.fields.get(bfi)?;
                        let key = (node.depth, std::cmp::Reverse(field.span.len), std::cmp::Reverse(id), std::cmp::Reverse(fi));
                        let bkey = (bn.depth, std::cmp::Reverse(bf.span.len), std::cmp::Reverse(bid), std::cmp::Reverse(bfi));
                        if key > bkey { (id, fi) } else { (bid, bfi) }
                    }
                });
            }
        }
        best
    }

    /// All nodes whose spans overlap `range`, in arena order.
    pub fn nodes_overlapping(&self, range: Span) -> Vec<NodeId> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.span.overlaps(&range))
            .map(|(id, _)| id)
            .collect()
    }

    /// All fields whose spans overlap `range`, in arena order.
    pub fn fields_overlapping(&self, range: Span) -> Vec<(NodeId, usize)> {
        let mut out = Vec::new();
        for (id, node) in self.nodes.iter().enumerate() {
            for (fi, field) in node.fields.iter().enumerate() {
                if field.span.overlaps(&range) {
                    out.push((id, fi));
                }
            }
        }
        out
    }

    /// Verify arena links (used after deserialization; builders guarantee it).
    pub fn check_integrity(&self) -> Result<(), TreeError> {
        let root = self.node(self.root).ok_or(TreeError::Integrity("missing root"))?;
        if root.parent.is_some() {
            return Err(TreeError::Integrity("root has a parent"));
        }
        for (id, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                let p = self.node(parent).ok_or(TreeError::Integrity("child has missing parent"))?;
                if !p.children.contains(&id) {
                    return Err(TreeError::Integrity("parent does not list child"));
                }
                let expected = p.depth.checked_add(1).ok_or(TreeError::DepthOverflow)?;
                if node.depth != expected {
                    return Err(TreeError::Integrity("depth mismatch"));
                }
            }
            for &child in &node.children {
                let c = self.node(child).ok_or(TreeError::Integrity("missing child"))?;
                if c.parent != Some(id) {
                    return Err(TreeError::Integrity("child parent mismatch"));
                }
            }
        }
        Ok(())
    }
}

/// Mutation support used by the Editor (F006): tree spans are maintained in
/// current-document coordinates across byte edits via interval mapping.
impl StructureTree {
    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id)
    }

    /// Insert a new child node at `index` among `parent`'s children.
    pub fn insert_child(
        &mut self,
        parent: NodeId,
        index: usize,
        kind: NodeKind,
        label: impl Into<String>,
        span: Span,
        flags: NodeFlags,
    ) -> Result<NodeId, TreeError> {
        let label = label.into();
        if !valid_label(&label) {
            return Err(TreeError::InvalidLabel(label));
        }
        let p = self.node(parent).ok_or(TreeError::NoSuchNode(parent))?;
        if index > p.children.len() {
            return Err(TreeError::Integrity("child index out of range"));
        }
        let depth = p.depth.checked_add(1).ok_or(TreeError::DepthOverflow)?;
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            label,
            span,
            parent: Some(parent),
            children: Vec::new(),
            fields: Vec::new(),
            flags,
            depth,
        });
        if let Some(p) = self.nodes.get_mut(parent) {
            p.children.insert(index, id);
        } else {
            return Err(TreeError::NoSuchNode(parent));
        }
        Ok(id)
    }

    /// Attach a field to an existing node (same checks as the builder).
    pub fn add_field_to(&mut self, node: NodeId, field: Field) -> Result<(), TreeError> {
        if !valid_label(&field.name) {
            return Err(TreeError::InvalidFieldName(field.name));
        }
        let n = self.nodes.get_mut(node).ok_or(TreeError::NoSuchNode(node))?;
        if n.fields.iter().any(|f| f.name == field.name) {
            return Err(TreeError::DuplicateField(field.name));
        }
        n.fields.push(field);
        Ok(())
    }

    /// Reorder one child within its parent (indices after removal).
    pub fn move_child(&mut self, parent: NodeId, from: usize, to: usize) -> Result<(), TreeError> {
        let p = self.nodes.get_mut(parent).ok_or(TreeError::NoSuchNode(parent))?;
        if from >= p.children.len() || to >= p.children.len() {
            return Err(TreeError::Integrity("move index out of range"));
        }
        let id = p.children.remove(from);
        p.children.insert(to, id);
        Ok(())
    }

    /// Shift every span in a subtree by a signed delta (current coordinates).
    /// Spans that would leave the u64 domain collapse and flag malformed.
    pub fn shift_subtree(&mut self, id: NodeId, delta: i64) -> Result<(), TreeError> {
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            let node = self.nodes.get_mut(cur).ok_or(TreeError::NoSuchNode(cur))?;
            node.span = shift_span(node.span, delta);
            if node.span.len == 0 {
                node.flags.malformed = true;
            }
            for f in &mut node.fields {
                f.span = shift_span(f.span, delta);
            }
            stack.extend(node.children.iter().copied());
        }
        Ok(())
    }

    /// Interval-map every span across a region replacement:
    /// `[start, start+removed)` becomes `added` new bytes.
    /// - Points before the region stay; points after it shift by the delta.
    /// - Interior points collapse to the region start (their bytes are gone);
    ///   a span exactly covering the region keeps its position with the new
    ///   length (in-place value edits stay addressable).
    /// - Spans that collapse to zero are flagged `malformed`, never dropped.
    pub fn apply_region_edit(&mut self, start: u64, removed: u64, added: u64) {
        for node in &mut self.nodes {
            let was_nonempty = node.span.len > 0;
            node.span = map_span(node.span, start, removed, added).unwrap_or(Span::new(start, 0));
            if was_nonempty && node.span.len == 0 {
                node.flags.malformed = true;
            }
            for f in &mut node.fields {
                f.span = map_span(f.span, start, removed, added).unwrap_or(Span::new(start, 0));
            }
        }
    }
}

fn shift_span(span: Span, delta: i64) -> Span {
    let start = i128::from(span.start) + i128::from(delta);
    match u64::try_from(start) {
        Ok(s) => Span::new(s, span.len),
        Err(_) => Span::new(0, 0),
    }
}

fn map_span(span: Span, start: u64, removed: u64, added: u64) -> Option<Span> {
    let end = start.checked_add(removed)?;
    let shift = |p: u64| p.checked_sub(removed)?.checked_add(added);
    if span.len == 0 {
        let s = if span.start <= start {
            span.start
        } else if span.start >= end {
            shift(span.start)?
        } else {
            start
        };
        return Some(Span::new(s, 0));
    }
    let e = span.checked_end()?;
    // Start points: before the region stay; at/after its end shift; interior
    // collapses. For pure inserts (end == start) a span starting exactly at
    // the insertion point shifts — the new bytes precede it.
    let ns = if span.start < start {
        span.start
    } else if span.start >= end {
        shift(span.start)?
    } else {
        start
    };
    let ne = if e <= start {
        e
    } else if e >= end {
        shift(e)?
    } else {
        start
    };
    Some(Span::new(ns, ne.checked_sub(ns)?))
}

/// Result of resolving a stable path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathTarget {
    Node(NodeId),
    Field(NodeId, usize),
}

/// Preorder iterator over node ids.
pub struct Walk<'a> {
    tree: &'a StructureTree,
    stack: Vec<NodeId>,
}

impl Iterator for Walk<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        let id = self.stack.pop()?;
        if let Some(node) = self.tree.node(id) {
            // Push in reverse so children are visited in declared order.
            for &child in node.children.iter().rev() {
                self.stack.push(child);
            }
        }
        Some(id)
    }
}

fn valid_label(s: &str) -> bool {
    !s.is_empty() && !s.contains(['/', '[', ']'])
}

fn parse_segment(seg: &str) -> Option<(&str, Option<usize>)> {
    if let Some(open) = seg.rfind('[') {
        if !seg.ends_with(']') {
            return None;
        }
        let label = seg.get(..open)?;
        let digits = seg.get(open + 1..seg.len().checked_sub(1)?)?;
        if !valid_label(label) || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let index: usize = digits.parse().ok()?;
        Some((label, Some(index)))
    } else {
        if !valid_label(seg) {
            return None;
        }
        Some((seg, None))
    }
}

/// Builder guaranteeing arena integrity, valid labels, and unambiguous paths.
pub struct TreeBuilder {
    tree: StructureTree,
}

impl TreeBuilder {
    /// Start a tree with a root node covering the whole file span.
    pub fn new(root_label: impl Into<String>, root_span: Span) -> Result<Self, TreeError> {
        let label = root_label.into();
        if !valid_label(&label) {
            return Err(TreeError::InvalidLabel(label));
        }
        let root = Node {
            kind: NodeKind::Root,
            label,
            span: root_span,
            parent: None,
            children: Vec::new(),
            fields: Vec::new(),
            flags: NodeFlags::default(),
            depth: 0,
        };
        Ok(Self { tree: StructureTree { nodes: vec![root], root: 0 } })
    }

    /// The root node id of the tree under construction.
    pub fn root_id(&self) -> NodeId {
        self.tree.root
    }

    /// Append a child node under `parent`.
    pub fn add_node(
        &mut self,
        parent: NodeId,
        kind: NodeKind,
        label: impl Into<String>,
        span: Span,
        flags: NodeFlags,
    ) -> Result<NodeId, TreeError> {
        let label = label.into();
        if !valid_label(&label) {
            return Err(TreeError::InvalidLabel(label));
        }
        let depth = self
            .tree
            .node(parent)
            .ok_or(TreeError::NoSuchNode(parent))?
            .depth
            .checked_add(1)
            .ok_or(TreeError::DepthOverflow)?;
        let id = self.tree.nodes.len();
        self.tree.nodes.push(Node {
            kind,
            label,
            span,
            parent: Some(parent),
            children: Vec::new(),
            fields: Vec::new(),
            flags,
            depth,
        });
        if let Some(p) = self.tree.nodes.get_mut(parent) {
            p.children.push(id);
        } else {
            return Err(TreeError::NoSuchNode(parent));
        }
        Ok(id)
    }

    /// Attach an interpreted field to a node.
    pub fn add_field(&mut self, node: NodeId, field: Field) -> Result<(), TreeError> {
        if !valid_label(&field.name) {
            return Err(TreeError::InvalidFieldName(field.name));
        }
        let n = self.tree.nodes.get_mut(node).ok_or(TreeError::NoSuchNode(node))?;
        if n.fields.iter().any(|f| f.name == field.name) {
            return Err(TreeError::DuplicateField(field.name));
        }
        n.fields.push(field);
        Ok(())
    }

    /// Finish: reject field names that collide with child labels (they would
    /// make paths ambiguous).
    pub fn build(self) -> Result<StructureTree, TreeError> {
        for node in &self.tree.nodes {
            for field in &node.fields {
                let collides = node.children.iter().any(|&c| {
                    self.tree.node(c).map(|n| n.label == field.name).unwrap_or(false)
                });
                if collides {
                    return Err(TreeError::AmbiguousPath(field.name.clone()));
                }
            }
        }
        self.tree.check_integrity()?;
        Ok(self.tree)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PNG-like fixture tree with an opaque trailing region.
    fn fixture() -> Result<(StructureTree, NodeId, NodeId, NodeId), TreeError> {
        let mut b = TreeBuilder::new("png", Span::new(0, 100))?;
        let root = b.tree.root();
        let sig = b.add_node(root, NodeKind::Structure, "signature", Span::new(0, 8), NodeFlags::default())?;
        let ihdr = b.add_node(root, NodeKind::Structure, "IHDR", Span::new(8, 33), NodeFlags::default())?;
        b.add_field(ihdr, Field::new("width", Span::new(16, 4), FieldValue::U32(32)).with_endian(Endian::Big))?;
        b.add_field(ihdr, Field::new("height", Span::new(20, 4), FieldValue::U32(16)).with_endian(Endian::Big))?;
        b.add_field(ihdr, Field::new("bit_depth", Span::new(24, 1), FieldValue::U8(8)))?;
        let idat = b.add_node(root, NodeKind::Structure, "IDAT", Span::new(33, 37), NodeFlags::default())?;
        let _payload = b.add_node(idat, NodeKind::Payload, "zlib", Span::new(41, 25), NodeFlags::default())?;
        let trailing = b.add_node(
            root,
            NodeKind::Trailing,
            "garbage",
            Span::new(70, 30),
            NodeFlags { unknown: true, trailing: true, ..NodeFlags::default() },
        )?;
        let _ = sig;
        Ok((b.build()?, root, ihdr, trailing))
    }

    #[test]
    fn paths_roundtrip() -> Result<(), TreeError> {
        let (tree, root, ihdr, trailing) = fixture()?;
        assert_eq!(tree.node_path(root).as_deref(), Some("png"));
        assert_eq!(tree.node_path(ihdr).as_deref(), Some("png/IHDR[0]"));
        assert_eq!(tree.node_path(trailing).as_deref(), Some("png/garbage[0]"));
        assert_eq!(tree.field_path(ihdr, 0).as_deref(), Some("png/IHDR[0]/width"));
        for id in tree.walk() {
            let path = tree.node_path(id).ok_or(TreeError::Integrity("path"))?;
            assert_eq!(tree.resolve_path(&path), Some(PathTarget::Node(id)));
            let node = tree.node(id).ok_or(TreeError::Integrity("node"))?;
            for fi in 0..node.fields.len() {
                let fp = tree.field_path(id, fi).ok_or(TreeError::Integrity("field path"))?;
                assert_eq!(tree.resolve_path(&fp), Some(PathTarget::Field(id, fi)));
            }
        }
        // Unindexed unique labels resolve too.
        assert_eq!(tree.resolve_path("png/IHDR"), Some(PathTarget::Node(ihdr)));
        assert_eq!(tree.resolve_path("png/IHDR/width"), Some(PathTarget::Field(ihdr, 0)));
        Ok(())
    }

    #[test]
    fn duplicate_labels_indexed() -> Result<(), TreeError> {
        let mut b = TreeBuilder::new("png", Span::new(0, 50))?;
        let root = b.tree.root();
        let t0 = b.add_node(root, NodeKind::Structure, "tEXt", Span::new(0, 10), NodeFlags::default())?;
        let t1 = b.add_node(root, NodeKind::Structure, "tEXt", Span::new(10, 10), NodeFlags::default())?;
        let tree = b.build()?;
        assert_eq!(tree.node_path(t0).as_deref(), Some("png/tEXt[0]"));
        assert_eq!(tree.node_path(t1).as_deref(), Some("png/tEXt[1]"));
        assert_eq!(tree.resolve_path("png/tEXt"), None); // ambiguous
        assert_eq!(tree.resolve_path("png/tEXt[1]"), Some(PathTarget::Node(t1)));
        assert_eq!(tree.resolve_path("png/tEXt[2]"), None);
        Ok(())
    }

    #[test]
    fn offset_cross_lookup() -> Result<(), TreeError> {
        let (tree, root, ihdr, trailing) = fixture()?;
        assert_eq!(tree.node_at_offset(18), Some(ihdr)); // innermost, not root
        assert_eq!(tree.field_at_offset(18), Some((ihdr, 0))); // width
        assert_eq!(tree.field_at_offset(24), Some((ihdr, 2))); // bit_depth
        assert_eq!(tree.node_at_offset(75), Some(trailing));
        assert_eq!(tree.field_at_offset(75), None); // opaque: no fields
        assert_eq!(tree.node_at_offset(45).and_then(|id| tree.node(id)).map(|n| n.label.clone()), Some("zlib".into()));
        assert_eq!(tree.node_at_offset(100), None); // past end
        let _ = root;
        // Range queries.
        let hits = tree.fields_overlapping(Span::new(18, 8)); // 18..26 covers width, height, bit_depth
        assert_eq!(hits, vec![(ihdr, 0), (ihdr, 1), (ihdr, 2)]);
        let nodes = tree.nodes_overlapping(Span::new(69, 2));
        assert!(nodes.contains(&trailing));
        Ok(())
    }

    #[test]
    fn flags_and_kinds_preserved() -> Result<(), TreeError> {
        let (tree, _, _, trailing) = fixture()?;
        let n = tree.node(trailing).ok_or(TreeError::Integrity("node"))?;
        assert_eq!(n.kind, NodeKind::Trailing);
        assert!(n.flags.unknown && n.flags.trailing && !n.flags.malformed);
        assert_eq!(n.span, Span::new(70, 30));
        Ok(())
    }

    #[test]
    fn invalid_labels_rejected() -> Result<(), TreeError> {
        assert!(TreeBuilder::new("a/b", Span::new(0, 1)).is_err());
        assert!(TreeBuilder::new("", Span::new(0, 1)).is_err());
        let mut b = TreeBuilder::new("ok", Span::new(0, 10))?;
        let root = b.tree.root();
        assert!(b.add_node(root, NodeKind::Opaque, "x[0]", Span::new(0, 1), NodeFlags::default()).is_err());
        assert!(b.add_field(root, Field::new("a/b", Span::new(0, 1), FieldValue::U8(0))).is_err());
        assert!(b.add_field(999, Field::new("x", Span::new(0, 1), FieldValue::U8(0))).is_err());
        Ok(())
    }

    #[test]
    fn ambiguous_field_child_collision_rejected() -> Result<(), TreeError> {
        let mut b = TreeBuilder::new("root", Span::new(0, 10))?;
        let root = b.tree.root();
        let _child = b.add_node(root, NodeKind::Structure, "width", Span::new(0, 4), NodeFlags::default())?;
        b.add_field(root, Field::new("width", Span::new(4, 4), FieldValue::U32(1)))?;
        assert!(matches!(b.build(), Err(TreeError::AmbiguousPath(_))));
        Ok(())
    }

    #[test]
    fn duplicate_field_rejected() -> Result<(), TreeError> {
        let mut b = TreeBuilder::new("root", Span::new(0, 10))?;
        let root = b.tree.root();
        b.add_field(root, Field::new("x", Span::new(0, 1), FieldValue::U8(1)))?;
        assert!(matches!(
            b.add_field(root, Field::new("x", Span::new(1, 1), FieldValue::U8(2))),
            Err(TreeError::DuplicateField(_))
        ));
        Ok(())
    }

    #[test]
    fn walk_is_preorder() -> Result<(), TreeError> {
        let (tree, root, ihdr, _) = fixture()?;
        let order: Vec<NodeId> = tree.walk().collect();
        assert_eq!(order.first(), Some(&root));
        let ihdr_pos = order.iter().position(|&i| i == ihdr).ok_or(TreeError::Integrity("pos"))?;
        // IHDR appears before IDAT and trailing; payload child right after IDAT.
        let idat = tree.resolve_path("png/IDAT").ok_or(TreeError::Integrity("resolve"))?;
        if let PathTarget::Node(idat) = idat {
            let idat_pos = order.iter().position(|&i| i == idat).ok_or(TreeError::Integrity("pos"))?;
            assert!(ihdr_pos < idat_pos);
            let payload = *tree.node(idat).ok_or(TreeError::Integrity("node"))?.children.first().ok_or(TreeError::Integrity("child"))?;
            assert_eq!(order.get(idat_pos + 1), Some(&payload));
        }
        assert_eq!(order.len(), tree.node_count());
        Ok(())
    }

    #[test]
    fn span_helpers_checked() {
        let s = Span::new(u64::MAX - 1, 2);
        assert_eq!(s.checked_end(), None);
        assert!(!s.contains(u64::MAX - 1));
        assert!(!s.overlaps(&Span::new(0, 10)));
        let a = Span::new(4, 4);
        assert!(a.contains(4) && a.contains(7) && !a.contains(8));
        assert!(a.overlaps(&Span::new(7, 2)) && !a.overlaps(&Span::new(8, 2)));
        assert!(!a.overlaps(&Span::new(4, 0)));
    }

    #[test]
    fn region_edit_mapping() -> Result<(), TreeError> {
        let mut b = TreeBuilder::new("root", Span::new(0, 100))?;
        let root = b.tree.root();
        let a = b.add_node(root, NodeKind::Structure, "a", Span::new(10, 10), NodeFlags::default())?;
        let c = b.add_node(root, NodeKind::Structure, "c", Span::new(30, 10), NodeFlags::default())?;
        b.add_field(a, Field::new("v", Span::new(12, 4), FieldValue::U32(1)))?;
        let mut tree = b.build()?;
        // In-place same-width replacement of the field: span unchanged.
        tree.apply_region_edit(12, 4, 4);
        assert_eq!(tree.node(a).ok_or(TreeError::Integrity("node"))?.span, Span::new(10, 10));
        assert_eq!(tree.node(a).ok_or(TreeError::Integrity("node"))?.fields[0].span, Span::new(12, 4));
        // Insert 5 bytes at 25 (between a and c): a unchanged, c shifts.
        tree.apply_region_edit(25, 0, 5);
        assert_eq!(tree.node(a).ok_or(TreeError::Integrity("node"))?.span, Span::new(10, 10));
        assert_eq!(tree.node(c).ok_or(TreeError::Integrity("node"))?.span, Span::new(35, 10));
        assert_eq!(tree.node(root).ok_or(TreeError::Integrity("node"))?.span, Span::new(0, 105));
        // Delete c entirely: collapses to zero and flags malformed.
        tree.apply_region_edit(35, 10, 0);
        assert_eq!(tree.node(c).ok_or(TreeError::Integrity("node"))?.span.len, 0);
        assert!(tree.node(c).ok_or(TreeError::Integrity("node"))?.flags.malformed);
        assert_eq!(tree.node(root).ok_or(TreeError::Integrity("node"))?.span, Span::new(0, 95));
        Ok(())
    }

    #[test]
    fn insert_move_shift() -> Result<(), TreeError> {
        let mut b = TreeBuilder::new("root", Span::new(0, 30))?;
        let root = b.tree.root();
        let x = b.add_node(root, NodeKind::Structure, "x", Span::new(0, 10), NodeFlags::default())?;
        let y = b.add_node(root, NodeKind::Structure, "y", Span::new(10, 10), NodeFlags::default())?;
        let mut tree = b.build()?;
        let z = tree.insert_child(root, 1, NodeKind::Structure, "z", Span::new(10, 5), NodeFlags::default())?;
        assert_eq!(tree.node(root).ok_or(TreeError::Integrity("node"))?.children, vec![x, z, y]);
        assert_eq!(tree.node_path(z).as_deref(), Some("root/z[0]"));
        tree.move_child(root, 2, 0)?; // y first
        assert_eq!(tree.node(root).ok_or(TreeError::Integrity("node"))?.children, vec![y, x, z]);
        tree.shift_subtree(y, 15)?;
        assert_eq!(tree.node(y).ok_or(TreeError::Integrity("node"))?.span, Span::new(25, 10));
        assert!(tree.insert_child(root, 99, NodeKind::Opaque, "q", Span::new(0, 1), NodeFlags::default()).is_err());
        assert!(tree.insert_child(999, 0, NodeKind::Opaque, "q", Span::new(0, 1), NodeFlags::default()).is_err());
        tree.check_integrity()?;
        Ok(())
    }

    #[test]
    fn field_value_views() {
        assert_eq!(FieldValue::U32(7).as_u64(), Some(7));
        assert_eq!(FieldValue::I64(-1).as_u64(), None);
        assert_eq!(FieldValue::Enum { raw: 3, name: Some("x".into()) }.as_u64(), Some(3));
        assert_eq!(FieldValue::Bits { raw: 5, width: 3 }.as_u64(), Some(5));
        assert_eq!(FieldValue::F32(1.5).as_u64(), None);
        assert_eq!(FieldValue::U16(9).ty(), FieldTy::U16);
        assert_eq!(FieldValue::Array(vec![FieldValue::U8(1)]).ty(), FieldTy::Array);
    }
}
