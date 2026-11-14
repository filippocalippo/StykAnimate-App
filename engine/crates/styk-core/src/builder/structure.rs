//! The Structure panel's model: one figure definition as a tree of parts, then its fills (`buildRows`, `partName` and
//! `partGlyph` of `src/builder-outliner.mjs`). Built from the definition's record alone, so it is the same whatever
//! frame is on show.

use std::collections::{HashMap, HashSet};

use crate::engine::Value;
use crate::i18n::{Label, Msg};

/// A part's kind, as the tree names and draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Line,
    SquareLine,
    Circle,
    CircleFill,
    CircleOutline,
    Image,
    Text,
}

impl Kind {
    /// `segmentKind(segment)`: the record's kind name, else its type, else its primitive code; a line otherwise.
    pub fn of(segment: &Value) -> Kind {
        const CODES: [&str; 7] = ["line", "circle", "image", "circleFill", "circleClear", "text", "squareLine"];
        let name = segment.get("segment_kind").and_then(Value::as_str).map(str::to_string)
            .or_else(|| segment.get("segment_type").and_then(Value::as_str).map(str::to_string))
            .or_else(|| segment.get("primitive_code").and_then(Value::as_f64).and_then(|code| CODES.get(code as usize)).map(|name| (*name).to_string()));
        match name.as_deref() {
            Some("squareLine") => Kind::SquareLine,
            Some("circle") => Kind::Circle,
            Some("circleFill") => Kind::CircleFill,
            Some("circleClear") => Kind::CircleOutline,
            Some("image") => Kind::Image,
            Some("text") => Kind::Text,
            _ => Kind::Line,
        }
    }

    /// The kind's words (`KIND_LABEL`).
    pub fn label_key(self) -> &'static str {
        match self {
            Kind::Line => "builderOutliner.line",
            Kind::SquareLine => "builderOutliner.squareLine",
            Kind::Circle => "builderOutliner.circle",
            Kind::CircleFill => "builderOutliner.circleFill",
            Kind::CircleOutline => "builderOutliner.circleOutline",
            Kind::Image => "builderOutliner.image",
            Kind::Text => "builderOutliner.text",
        }
    }

    /// The kind's glyph (`KIND_ICON`).
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Line => "line",
            Kind::SquareLine => "square",
            Kind::Circle | Kind::CircleFill | Kind::CircleOutline => "circle",
            Kind::Image => "image",
            Kind::Text => "text",
        }
    }
}

/// The small letters after a part's name: what its rig and its flags make of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Badge {
    /// A connector's sliding joint ("C").
    Connector,
    /// A Smart Stretch driver ("↔").
    Stretch,
    /// A stretch follower ("F").
    Follower,
    /// A static joint ("S").
    Static,
    /// Hidden ("H").
    Hidden,
}

impl Badge {
    pub fn text(self) -> &'static str {
        match self {
            Badge::Connector => "C",
            Badge::Stretch => "↔",
            Badge::Follower => "F",
            Badge::Static => "S",
            Badge::Hidden => "H",
        }
    }
    pub fn title_key(self) -> &'static str {
        match self {
            Badge::Connector => "builderOutliner.connectorSlidingAttachmentJoint",
            Badge::Stretch => "builderOutliner.smartStretchDriver",
            Badge::Follower => "builderOutliner.stretchFollower",
            Badge::Static => "builderOutliner.staticJoint",
            Badge::Hidden => "builderOutliner.hidden",
        }
    }
}

/// One part of the tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The part's place in the definition's `segments` (the joint a selection names).
    pub index: usize,
    pub id: f64,
    pub depth: u16,
    pub kind: Kind,
    /// Its own name, else its kind and id ("Line 4").
    pub label: Label,
    pub children: bool,
    pub folded: bool,
    pub selected: bool,
    pub badges: Vec<Badge>,
}

/// One fill of the figure ("Fill 2").
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub index: usize,
    pub id: f64,
    pub color: [u8; 3],
    pub selected: bool,
}

/// The whole panel's tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub rows: Vec<Row>,
    pub fills: Vec<Fill>,
    /// Every part, folded or not ("12 parts").
    pub parts: usize,
}

fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// A part's name as Structure shows it: its own, else its kind and id.
pub fn part_label(segment: &Value) -> Label {
    match segment.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()) {
        Some(name) => Label::plain(name),
        None => {
            let kind = Kind::of(segment);
            let id = number(segment.get("segment_id")).unwrap_or(0.0);
            Label::Msg(Msg::new("builderOutliner.partNumber").with("kind", Msg::new(kind.label_key())).with("id", id))
        }
    }
}

fn badges(segment: &Value) -> Vec<Badge> {
    let rig = |key: &str| segment.path(&["_stykRig", key]).is_some_and(Value::truthy);
    let mut out = Vec::new();
    if rig("connector") { out.push(Badge::Connector); }
    if rig("stretch") { out.push(Badge::Stretch); }
    if rig("follow") { out.push(Badge::Follower); }
    if segment.get("static").is_some_and(Value::truthy) || segment.get("is_static").is_some_and(Value::truthy) { out.push(Badge::Static); }
    if matches!(segment.get("visible"), Some(Value::Bool(false))) { out.push(Badge::Hidden); }
    out
}

/// The parent of each part, as indices into `segments` (`None`: a root, or a parent that is not in the figure).
pub fn parents(segments: &[Value]) -> Vec<Option<usize>> {
    let by_id: HashMap<u64, usize> = segments.iter().enumerate()
        .filter_map(|(index, segment)| number(segment.get("segment_id")).map(|id| (id.to_bits(), index))).collect();
    segments.iter().map(|segment| {
        let parent = number(segment.get("parent_id")).unwrap_or(0.0);
        if parent == 0.0 { None } else { by_id.get(&parent.to_bits()).copied() }
    }).collect()
}

/// The parts of the branch of `index` (itself and every descendant), in definition order.
pub fn branch(segments: &[Value], index: usize) -> Vec<usize> {
    let parents = parents(segments);
    let mut inside = vec![false; segments.len()];
    if index >= segments.len() { return Vec::new(); }
    inside[index] = true;
    // A child can come before its parent in the definition: repeat until nothing joins.
    loop {
        let mut grew = false;
        for (child, parent) in parents.iter().enumerate() {
            if !inside[child] && parent.is_some_and(|parent| inside[parent]) { inside[child] = true; grew = true; }
        }
        if !grew { break; }
    }
    (0..segments.len()).filter(|&i| inside[i]).collect()
}

/// The parts selected together, by their place in the definition: those whose `segment_id` (its bits) is among `ids`,
/// in definition order; the active part alone when the session names none.
pub fn parts_of(figure: &Value, ids: &[u64], active: Option<usize>) -> Vec<usize> {
    let mut parts: Vec<usize> = figure.get("segments").and_then(Value::elements).map(|segments| segments.iter().enumerate()
        .filter(|(_, segment)| number(segment.get("segment_id")).is_some_and(|id| ids.contains(&id.to_bits())))
        .map(|(index, _)| index).collect()).unwrap_or_default();
    if parts.is_empty() { parts.extend(active); }
    parts
}

/// `buildRows`: the forest in definition order, children under their parent, a part whose parent is missing (or that
/// sits in a cycle) as a root; then the fills. `folded` holds the ids of the parts whose children are hidden.
pub fn tree(figure: &Value, folded: &HashSet<u64>, selected: &[usize], selected_fill: Option<usize>) -> Tree {
    let segments: Vec<Value> = figure.get("segments").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
    let parents = parents(&segments);
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); segments.len()];
    let mut roots = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        match parent { Some(parent) if *parent != index => children[*parent].push(index), _ => roots.push(index) }
    }
    let mut rows = Vec::new();
    let mut seen = vec![false; segments.len()];
    let visit = |start: usize, rows: &mut Vec<Row>, seen: &mut Vec<bool>| {
        // Iterative: a figure of 30 000 chained parts is as deep as it is long.
        let mut stack = vec![(start, 0u16)];
        while let Some((index, depth)) = stack.pop() {
            if seen[index] { continue; }
            seen[index] = true;
            let segment = &segments[index];
            let id = number(segment.get("segment_id")).unwrap_or(0.0);
            let fold = folded.contains(&id.to_bits());
            rows.push(Row { index, id, depth, kind: Kind::of(segment), label: part_label(segment), children: !children[index].is_empty(), folded: fold, selected: selected.contains(&index), badges: badges(segment) });
            if !fold {
                for &child in children[index].iter().rev() { stack.push((child, depth.saturating_add(1))); }
            } else {
                // The folded branch is not drawn, but it is not an orphan either.
                let mut hidden = children[index].clone();
                while let Some(child) = hidden.pop() { if !seen[child] { seen[child] = true; hidden.extend(children[child].iter().copied()); } }
            }
        }
    };
    for root in roots { visit(root, &mut rows, &mut seen); }
    // Parts in a cycle have no root: each becomes one.
    for index in 0..segments.len() { if !seen[index] { visit(index, &mut rows, &mut seen); } }
    let fills = figure.get("polyfills").and_then(Value::elements).map(|items| items.iter().enumerate().map(|(index, fill)| {
        let rgb = fill.get("color_rgb").and_then(Value::numbers).unwrap_or_default();
        let channel = |i: usize| rgb.get(i).map_or(0, |v| v.clamp(0.0, 255.0) as u8);
        Fill { index, id: number(fill.get("polyfill_id")).unwrap_or(index as f64 + 1.0), color: [channel(0), channel(1), channel(2)], selected: selected_fill == Some(index) }
    }).collect()).unwrap_or_default();
    Tree { rows, fills, parts: segments.len() }
}

/// Where a dragged row lands on another (`dropPlan` of `src/builder-mode.mjs`): before it, after it, or as its first
/// child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Before,
    After,
    Child,
}

/// The `moveBuilderSegment` options of dropping part `dragged` on part `target` in `zone`: `{parentId, beforeId}`, or
/// `None` when the drop would put the part inside its own branch.
pub fn drop_plan(segments: &[Value], dragged: usize, target: usize, zone: Zone) -> Option<(f64, Option<f64>)> {
    if dragged >= segments.len() || target >= segments.len() || branch(segments, dragged).contains(&target) { return None; }
    let id = |index: usize| number(segments[index].get("segment_id")).unwrap_or(0.0);
    let parent_id = |index: usize| number(segments[index].get("parent_id")).unwrap_or(0.0);
    Some(match zone {
        Zone::Child => {
            let first = segments.iter().enumerate().find(|(index, segment)| *index != dragged && number(segment.get("parent_id")) == Some(id(target))).map(|(index, _)| id(index));
            (id(target), first)
        }
        Zone::Before => (parent_id(target), Some(id(target))),
        Zone::After => {
            let parent = parent_id(target);
            let next = segments.iter().enumerate().skip(target + 1).find(|(index, segment)| *index != dragged && number(segment.get("parent_id")).unwrap_or(0.0) == parent).map(|(index, _)| id(index));
            (parent, next)
        }
    })
}
