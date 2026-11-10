use super::*;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Wide,
    Regular,
    Narrow,
    Compact,
    Minimal,
}
pub fn tier(width: f64) -> Tier {
    if width <= 660. {
        Tier::Minimal
    } else if width <= 800. {
        Tier::Compact
    } else if width <= 1180. {
        Tier::Narrow
    } else if width <= 1366. {
        Tier::Regular
    } else {
        Tier::Wide
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Strip,
    Sheet,
    Header,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FitState {
    pub folded: BTreeMap<GroupId, Fold>,
    pub sides: BTreeMap<GroupId, Side>,
    /// Absolute logical host sizes required to release an automatic fold.
    pub release: BTreeMap<GroupId, Size>,
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatHost {
    Os,
    InWindow,
    Sheet,
}
#[derive(Clone, Debug)]
pub struct Screen {
    pub key: u64,
    pub work: Rect,
    pub scale: f64,
    pub primary: bool,
}
#[derive(Clone, Debug)]
pub struct Env {
    pub window: Size,
    pub scale: f64,
    /// Host of the pointer coordinates passed to drop_zone/DragSession (None is the main window).
    pub hit_host: Option<FloatId>,
    pub screens: Vec<Screen>,
    pub setup: u64,
    pub float_host: FloatHost,
    pub previous: FitState,
    pub open: Option<GroupId>,
    /// Each group's tab widths as the views measure their names: where a dragged tab inserts ([`tab_cells`]).
    pub tabs: BTreeMap<GroupId, Vec<f64>>,
}
impl Env {
    pub fn new(w: f64, h: f64) -> Self {
        Self {
            window: Size { w, h },
            scale: 1.,
            hit_host: None,
            screens: vec![],
            setup: 0,
            float_host: FloatHost::Os,
            previous: FitState::default(),
            open: None,
            tabs: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub split: NodeId,
    pub index: usize,
    pub rect: Rect,
    pub axis: Axis,
    pub min: f64,
    pub max: f64,
    pub now: f64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solution {
    pub groups: BTreeMap<GroupId, Rect>,
    pub headers: BTreeMap<GroupId, Rect>,
    pub dividers: Vec<Divider>,
    /// Physical desktop frames (main-host physical coordinates for in-window hosts).
    pub floats: BTreeMap<FloatId, Rect>,
    /// Float-local logical content bounds; all group/header/divider geometry uses its host coordinates.
    pub float_contents: BTreeMap<FloatId, Rect>,
    pub float_scales: BTreeMap<FloatId, f64>,
    pub hosts: BTreeMap<GroupId, Option<FloatId>>,
    pub visible: BTreeSet<PanelId>,
    pub stages: BTreeMap<PanelId, Rect>,
    /// Tools overlay in the primary visible stage's host coordinates; absent when Tools is docked or no stage is visible.
    /// Today's rail is 52 x 220 (44 x 187 in a compact/low window), 12 px inside its side and vertically centred.
    pub tool_rail: Option<Rect>,
    pub strips: BTreeMap<GroupId, Rect>,
    pub sheets: BTreeMap<GroupId, Rect>,
    pub fit: FitState,
}
pub(super) fn group_min(g: &TabGroup) -> Size {
    g.tabs
        .iter()
        .filter_map(|p| spec(&p.kind))
        .fold(Size::default(), |a, s| Size {
            w: a.w.max(s.min.w),
            h: a.h.max(s.min.h),
        })
}
pub(super) fn axis(s: Size, a: Axis) -> f64 {
    if a == Axis::Horizontal { s.w } else { s.h }
}
#[cfg(test)]
thread_local! { pub(super) static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn fit_tree<'a>(
    n: &'a Node,
    rect: Rect,
    host: Option<FloatId>,
    window: Size,
    gap: f64,
    e: &Env,
    out: &mut Solution,
) -> super::summary::Summaries<'a> {
    let mut sums = super::summary::Summaries::new(n, gap);
    sums.positions(
        0,
        if host.is_some() {
            Side::Top
        } else {
            Side::Right
        },
        &mut out.fit.sides,
    );
    let candidates = sums.candidates();
    for item in &sums.items {
        out.hosts.insert(item.node.id(), host);
    }
    let t = tier(window.w);
    for &index in &candidates {
        let Node::Tabs(g) = sums.items[index].node else {
            continue;
        };
        let side = out.fit.sides[&g.id];
        // Design 3.2: compact/minimal fold left, top and bottom to strips, right to sheets.
        let compact = host.is_none() && matches!(t, Tier::Compact | Tier::Minimal);
        let low = host.is_none() && window.h <= 568. && side == Side::Bottom;
        let previous = e.previous.release.get(&g.id).copied();
        let held = previous.is_some_and(|size| window.w < size.w || window.h < size.h);
        let fold = if g.collapsed {
            Some(if host.is_some() {
                Fold::Header
            } else {
                Fold::Strip
            })
        } else if compact {
            Some(if side == Side::Right {
                Fold::Sheet
            } else {
                Fold::Strip
            })
        } else if low {
            Some(Fold::Strip)
        } else if held {
            e.previous.folded.get(&g.id).copied()
        } else {
            None
        };
        if let Some(fold) = fold {
            sums.fold(index, fold, side);
            out.fit.folded.insert(g.id, fold);
            if !g.collapsed {
                let mut release = previous.unwrap_or_default();
                if compact {
                    release.w = release.w.max(816.);
                }
                if low {
                    release.h = release.h.max(584.);
                }
                out.fit.release.insert(g.id, release);
            }
        }
    }
    for phase in [
        if host.is_some() {
            Fold::Header
        } else {
            Fold::Strip
        },
        Fold::Sheet,
    ] {
        for &index in &candidates {
            let m = sums.items[0].min;
            if m.w <= rect.w && m.h <= rect.h {
                break;
            }
            let Node::Tabs(g) = sums.items[index].node else {
                continue;
            };
            if out
                .fit
                .folded
                .get(&g.id)
                .is_some_and(|f| *f == Fold::Sheet || *f == phase)
            {
                continue;
            }
            let side = out.fit.sides[&g.id];
            let release = out.fit.release.entry(g.id).or_default();
            if m.w > rect.w {
                release.w = release.w.max(window.w + m.w - rect.w + 16.);
            }
            if m.h > rect.h {
                release.h = release.h.max(window.h + m.h - rect.h + 16.);
            }
            sums.fold(index, phase, side);
            out.fit.folded.insert(g.id, phase);
        }
    }
    sums
}
/// Pure fitting. Previous transient folds supply directional hysteresis; never save the returned rectangles.
pub fn solve(l: &Layout, e: &Env) -> Solution {
    let w = if e.window.w.is_finite() {
        e.window.w.max(0.)
    } else {
        0.
    };
    let h = if e.window.h.is_finite() {
        e.window.h.max(0.)
    } else {
        0.
    };
    let t = tier(w);
    let gap = match t {
        Tier::Compact | Tier::Minimal => 0.,
        Tier::Narrow => 4.,
        _ => 6.,
    };
    let band: f64 = if h >= 801. { 52. } else { 44. };
    let rect = Rect {
        x: if w <= 660. {
            4f64.min(w / 2.)
        } else {
            8f64.min(w / 2.)
        },
        y: (band + if h >= 801. { 8. } else { 6. }).min(h),
        w: (w - if w <= 660. { 8. } else { 16. }).max(0.),
        h: (h - band - if h >= 801. { 8. } else { 6. } - if h <= 568. { 4. } else { 8. }).max(0.),
    };
    let mut out = Solution {
        fit: FitState {
            width: w,
            height: h,
            ..Default::default()
        },
        ..Default::default()
    };

    if let Some(n) = &l.main {
        let sums = fit_tree(n, rect, None, Size { w, h }, gap, e, &mut out);
        place(n, rect, gap, &sums, &mut out);
    }
    for f in &l.floats {
        let (mut physical, scale) = fit_float_scaled(&f.frames, e);
        let mut content = Rect {
            x: 0.,
            y: 0.,
            w: physical.w / scale,
            h: physical.h / scale,
        };
        let sums = fit_tree(
            &f.root,
            content,
            Some(f.id),
            Size {
                w: content.w,
                h: content.h,
            },
            6.,
            e,
            &mut out,
        );
        if !sums.items[0].expanded {
            content.h = content.h.min(sums.items[0].min.h.max(44.));
            physical.h = content.h * scale;
        }
        out.floats.insert(f.id, physical);
        out.float_contents.insert(f.id, content);
        out.float_scales.insert(f.id, scale);
        place(&f.root, content, 6., &sums, &mut out);
    }
    if let Some(id) = e.open
        && out.fit.folded.contains_key(&id)
        && let Some(g) = l.groups().iter().find(|g| g.id == id)
    {
        let rect = out
            .hosts
            .get(&id)
            .copied()
            .flatten()
            .and_then(|id| out.float_contents.get(&id).copied())
            .unwrap_or(rect);
        let side = out.fit.sides.get(&id).copied().unwrap_or(Side::Right);
        let r = open_rectangle(rect, out.strips.get(&id).copied(), side, g.flyout_px);
        out.sheets.insert(id, r);
        if let Some(p) = g.tabs.get(g.active) {
            out.visible.insert(p.clone());
        }
    }
    if l.stage_tools.is_some() && out.visible.iter().any(|p| p.kind == "stage") {
        out.visible.insert(PanelId::new("tools"));
    }
    out.tool_rail = l.stage_tools.and_then(|side| {
        let stage = out.stages.iter().min_by_key(|(panel, _)| (panel.n, &panel.kind)).map(|(_, rect)| *rect)?;
        let compact = w <= 800. || h <= 568.;
        let (rail_w, rail_h) = if compact { (44., 187.) } else { (52., 220.) };
        let x = if side == Side::Right { stage.x + stage.w - 12. - rail_w } else { stage.x + 12. };
        Some(Rect { x, y: (stage.y + stage.h / 2. - rail_h / 2.).round(), w: rail_w, h: rail_h })
    });
    if l.joined_layers && out.visible.contains(&PanelId::new("timeline")) {
        out.visible.insert(PanelId::new("layers"));
    }
    out
}

/// Final host-local rectangle for an open flyout/sheet. The strip's inside edge anchors a flyout;
/// a sheet uses the corresponding host edge. Both are clamped to the host's content bounds.
fn open_rectangle(bounds: Rect, strip: Option<Rect>, side: Side, extent: f64) -> Rect {
    let mut available = bounds;
    if let Some(strip) = strip {
        match side {
            Side::Left => { available.x = (strip.x + strip.w + 8.).min(bounds.x + bounds.w); available.w = (bounds.x + bounds.w - available.x).max(0.); }
            Side::Right => available.w = (strip.x - 8. - bounds.x).clamp(0., bounds.w),
            Side::Top => { available.y = (strip.y + strip.h + 8.).min(bounds.y + bounds.h); available.h = (bounds.y + bounds.h - available.y).max(0.); }
            Side::Bottom => available.h = (strip.y - 8. - bounds.y).clamp(0., bounds.h),
        }
    }
    let extent = if extent.is_finite() { extent.max(0.) } else { 0. };
    match side {
        Side::Left => Rect { w: extent.min(available.w), ..available },
        Side::Right => { let w = extent.min(available.w); Rect { x: available.x + available.w - w, w, ..available } }
        Side::Top => Rect { h: extent.min(available.h), ..available },
        Side::Bottom => { let h = extent.min(available.h); Rect { y: available.y + available.h - h, h, ..available } }
    }
}

/// A divider's live, uncommitted candidate. The document held by LayoutState stays committed;
/// dropping this transaction cancels it. Release uses LayoutState's sole history/dirty policy.
#[derive(Clone, Debug)]
pub struct DividerDrag {
    origin: Layout,
    current: Layout,
    solution: Solution,
    pub split: NodeId,
    pub index: usize,
}
impl DividerDrag {
    pub fn new(layout: &Layout, solution: &Solution, split: NodeId, index: usize) -> Self {
        Self { origin: layout.clone(), current: layout.clone(), solution: solution.clone(), split, index }
    }
    pub fn layout(&self) -> &Layout { &self.current }
    pub fn moved(&mut self, delta: f64, workspace: Workspace) -> Result<(), LayoutError> {
        let mut next = self.origin.clone();
        next.resize_divider(&self.solution, self.split, self.index, delta, workspace)?;
        self.current = next;
        Ok(())
    }
    pub fn release(self, state: &mut LayoutState, workspace: Workspace) -> Result<bool, LayoutError> {
        if state.current != self.origin { return Err(LayoutError::InvalidTarget); }
        let changed = self.current != self.origin;
        state.commit(self.current, workspace)?;
        Ok(changed)
    }
}
fn node_max(n: &Node, a: Axis, total: f64) -> f64 {
    let Node::Tabs(g) = n else {
        return f64::INFINITY;
    };
    let max = g
        .tabs
        .iter()
        .map(|p| {
            spec(&p.kind)
                .and_then(|s| s.max)
                .map_or(f64::INFINITY, |s| axis(s, a))
        })
        .fold(0., f64::max);
    if a == Axis::Vertical && g.tabs.iter().any(|p| p.kind == "timeline") {
        max.min(total * 0.6)
    } else {
        max
    }
}
fn clamp_px(n: &Node, a: Axis, value: f64, total: f64) -> f64 {
    value.min(node_max(n, a, total))
}
fn place(n: &Node, r: Rect, gap: f64, sums: &super::summary::Summaries<'_>, out: &mut Solution) {
    match n {
        Node::Tabs(g) => {
            if let Some(f) = out.fit.folded.get(&g.id) {
                match f {
                    Fold::Header => {
                        out.headers.insert(
                            g.id,
                            Rect {
                                h: 44f64.min(r.h),
                                ..r
                            },
                        );
                    }
                    Fold::Strip => {
                        out.strips.insert(g.id, r);
                    }
                    Fold::Sheet => {
                        out.sheets.insert(g.id, r);
                    }
                }
                return;
            }
            out.groups.insert(g.id, r);
            out.headers.insert(
                g.id,
                Rect {
                    h: 40f64.min(r.h),
                    ..r
                },
            );
            if let Some(p) = g.tabs.get(g.active) {
                out.visible.insert(p.clone());
                if p.kind == "stage" {
                    out.stages.insert(
                        p.clone(),
                        Rect {
                            x: r.x,
                            y: r.y + 44f64.min(r.h),
                            w: r.w,
                            h: (r.h - 44.).max(0.),
                        },
                    );
                }
            }
        }
        Node::Split { id, axis: a, kids } => {
            let total = if *a == Axis::Horizontal { r.w } else { r.h };
            let gap = (if *a == Axis::Horizontal && gap > 0. {
                8.
            } else {
                gap
            })
            .min(total / (kids.len().max(1) as f64));
            let available = (total - gap * kids.len().saturating_sub(1) as f64).max(0.);
            let mins: Vec<_> = kids
                .iter()
                .map(|k| axis(sums.items[sums.indices[&k.node.id()]].min, *a))
                .collect();
            let minsum: f64 = mins.iter().sum();
            let mut sizes = mins.clone();
            let extra = (available - minsum).max(0.);
            let demands: Vec<_> = kids
                .iter()
                .zip(&mins)
                .map(|(k, m)| {
                    if !sums.items[sums.indices[&k.node.id()]].expanded {
                        0.
                    } else {
                        match k.size {
                            Sz::Px(v) => (clamp_px(&k.node, *a, v, available) - m).max(0.),
                            _ => 0.,
                        }
                    }
                })
                .collect();
            let demand: f64 = demands.iter().sum();
            let px_extra = extra.min(demand);
            for (s, d) in sizes.iter_mut().zip(&demands) {
                if demand > 0. {
                    *s += px_extra * d / demand
                }
            }
            let flex: f64 = kids
                .iter()
                .map(|k| {
                    if sums.items[sums.indices[&k.node.id()]].expanded {
                        match k.size {
                            Sz::Flex(v) => v,
                            _ => 0.,
                        }
                    } else {
                        0.
                    }
                })
                .sum();
            let remaining = extra - px_extra;
            let eligible: f64 = kids
                .iter()
                .zip(&sizes)
                .filter(|(k, _)| sums.items[sums.indices[&k.node.id()]].expanded)
                .map(|(_, v)| *v)
                .sum();
            let eligible_count = kids
                .iter()
                .filter(|k| sums.items[sums.indices[&k.node.id()]].expanded)
                .count()
                .max(1);
            for (i, k) in kids.iter().enumerate() {
                if !sums.items[sums.indices[&k.node.id()]].expanded {
                    continue;
                }
                if flex > 0. {
                    if let Sz::Flex(v) = k.size {
                        sizes[i] += remaining * v / flex
                    }
                } else {
                    sizes[i] += remaining
                        * if eligible > 0. {
                            sizes[i] / eligible
                        } else {
                            1. / eligible_count as f64
                        };
                }
            }
            if minsum > available && minsum > 0. {
                for s in &mut sizes {
                    *s *= available / minsum
                }
            }
            let mut at = if *a == Axis::Horizontal { r.x } else { r.y };
            for (i, k) in kids.iter().enumerate() {
                let child = if *a == Axis::Horizontal {
                    Rect {
                        x: at,
                        w: sizes[i],
                        ..r
                    }
                } else {
                    Rect {
                        y: at,
                        h: sizes[i],
                        ..r
                    }
                };
                place(&k.node, child, gap, sums, out);
                at += sizes[i];
                if i + 1 < kids.len() {
                    let dr = if *a == Axis::Horizontal {
                        Rect { x: at, w: gap, ..r }
                    } else {
                        Rect { y: at, h: gap, ..r }
                    };
                    out.dividers.push(Divider {
                        split: *id,
                        index: i,
                        rect: dr,
                        axis: *a,
                        min: mins[i].max(
                            sizes[i] + sizes[i + 1] - node_max(&kids[i + 1].node, *a, available),
                        ),
                        max: (sizes[i] + sizes[i + 1] - mins[i + 1])
                            .min(node_max(&kids[i].node, *a, available))
                            .max(mins[i]),
                        now: sizes[i],
                    });
                    at += gap;
                }
            }
        }
    }
}
pub fn fit_float(f: &Frames, e: &Env) -> Rect {
    fit_float_scaled(f, e).0
}
fn fit_float_scaled(f: &Frames, e: &Env) -> (Rect, f64) {
    let remembered = f
        .by_setup
        .iter()
        .find(|(k, _)| *k == e.setup)
        .or_else(|| f.by_setup.iter().find(|(k, _)| *k == 0))
        .map(|(_, r)| *r);
    let screen = remembered
        .and_then(|r| {
            e.screens
                .iter()
                .find(|s| s.work.contains(r.x + r.w / 2., r.y + 20.))
        })
        .or_else(|| e.screens.iter().find(|s| s.key == f.monitor))
        .or_else(|| e.screens.iter().find(|s| s.primary))
        .or(e.screens.first());
    let scale = if e.float_host == FloatHost::Os {
        screen.map_or(e.scale, |s| s.scale)
    } else {
        e.scale
    };
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.
    };
    let fallback = Rect {
        x: 0.,
        y: 0.,
        w: (e.window.w * scale).max(1.),
        h: (e.window.h * scale).max(1.),
    };
    let work = if e.float_host == FloatHost::Os {
        screen.map_or(fallback, |s| s.work)
    } else {
        fallback
    };
    let r = remembered.unwrap_or(Rect {
        x: work.x + f.relative.x * work.w,
        y: work.y + f.relative.y * work.h,
        w: f.relative.w * work.w,
        h: f.relative.h * work.h,
    });
    let w = r.w.min(work.w).max(1.);
    let h = r.h.min(work.h).max(1.);
    (
        Rect {
            x: r.x.clamp(work.x, work.x + (work.w - w).max(0.)),
            y: r.y.clamp(work.y, work.y + (work.h - h).max(0.)),
            w,
            h,
        },
        scale,
    )
}
/// Snap only when the caller's platform supports global window coordinates.
pub fn snap(mut r: Rect, targets: &[Rect], threshold: f64) -> Rect {
    let original = r;
    let mut dx = threshold.max(0.);
    let mut dy = dx;
    for t in targets {
        for x in [t.x, t.x + t.w, t.x - original.w, t.x + t.w - original.w] {
            let d = (x - original.x).abs();
            if d < dx {
                dx = d;
                r.x = x;
            }
        }
        for y in [t.y, t.y + t.h, t.y - original.h, t.y + t.h - original.h] {
            let d = (y - original.y).abs();
            if d < dy {
                dy = d;
                r.y = y;
            }
        }
    }
    r
}
/// Targets and their preview are derived from the same transaction used on release.
pub fn preview(
    l: &Layout,
    p: &PanelId,
    z: Zone,
    e: &Env,
    w: Workspace,
) -> Result<(Layout, Rect), LayoutError> {
    preview_of(l, p, None, z, e, w)
}

/// [`preview`] of a whole group's move when `group` is given (the group of `p`), else of `p` alone.
fn preview_of(
    l: &Layout,
    p: &PanelId,
    group: Option<GroupId>,
    z: Zone,
    e: &Env,
    w: Workspace,
) -> Result<(Layout, Rect), LayoutError> {
    let mut next = l.clone();
    next.apply(group.map_or_else(|| Operation::Move(p.clone(), z.clone()), |g| Operation::MoveGroup(g, z.clone())), w)?;
    let solution = solve(&next, e);
    let gid = next
        .groups()
        .iter()
        .find(|g| g.tabs.contains(p))
        .map(|g| g.id);
    let r = gid
        .and_then(|id| {
            solution
                .groups
                .get(&id)
                .or(solution.strips.get(&id))
                .or(solution.sheets.get(&id))
        })
        .copied()
        .or_else(|| solution.stages.values().next().copied())
        .ok_or(LayoutError::InvalidTarget)?;
    Ok((next, r))
}
pub fn drop_zone(l: &Layout, p: &PanelId, s: &Solution, e: &Env, x: f64, y: f64) -> Zone {
    for (id, r) in &s.headers {
        if s.hosts.get(id).copied().flatten() == e.hit_host && r.contains(x, y) {
            let count = l
                .groups()
                .iter()
                .find(|g| g.id == *id)
                .map_or(1, |g| g.tabs.len());
            // The tab goes before the first tab whose middle is right of the pointer: the cells the views draw.
            let index = tab_cells(*r, &tab_widths(e.tabs.get(id), count))
                .iter()
                .filter(|c| c.x + c.w / 2. < x)
                .count();
            return Zone::Tab { group: *id, index };
        }
    }
    for d in &s.dividers {
        if s.hosts.get(&d.split).copied().flatten() != e.hit_host {
            continue;
        }
        let r = Rect {
            x: d.rect.x - 5.,
            y: d.rect.y - 5.,
            w: d.rect.w + 10.,
            h: d.rect.h + 10.,
        };
        if r.contains(x, y) {
            return Zone::Between {
                split: d.split,
                index: d.index + 1,
            };
        }
    }
    if e.hit_host.is_none() && x >= 0. && y >= 0. && x < e.window.w && y < e.window.h {
        for (hit, side) in [
            (x < 16., Side::Left),
            (x > e.window.w - 16., Side::Right),
            (y < 16., Side::Top),
            (y > e.window.h - 16., Side::Bottom),
        ] {
            if hit {
                return Zone::WindowEdge { side };
            }
        }
    }
    for (id, r) in &s.groups {
        if s.hosts.get(id).copied().flatten() == e.hit_host && r.contains(x, y) {
            if p.kind == "tools"
                && l.groups()
                    .iter()
                    .any(|g| g.id == *id && g.tabs.iter().any(|p| p.kind == "stage"))
            {
                if x - r.x < 48. {
                    return Zone::StageTools { side: Side::Left };
                }
                if r.x + r.w - x < 48. {
                    return Zone::StageTools { side: Side::Right };
                }
            }
            let rx = (x - r.x) / r.w.max(1.);
            let ry = (y - r.y) / r.h.max(1.);
            for (hit, side) in [
                (rx < 0.25, Side::Left),
                (rx > 0.75, Side::Right),
                (ry < 0.25, Side::Top),
                (ry > 0.75, Side::Bottom),
            ] {
                if hit {
                    return Zone::Split { group: *id, side };
                }
            }
            return Zone::Tab {
                group: *id,
                index: usize::MAX,
            };
        }
    }
    let scale = e
        .hit_host
        .and_then(|id| s.float_scales.get(&id).copied())
        .unwrap_or(e.scale);
    let origin = e
        .hit_host
        .and_then(|id| s.floats.get(&id).copied())
        .unwrap_or_default();
    Zone::Float {
        rect: Rect {
            x: origin.x + x * scale,
            y: origin.y + y * scale,
            w: 320.,
            h: 400.,
        },
    }
}

/// A tab's width when the views have not said how wide its name is.
pub const TAB_WIDTH: f64 = 96.;

/// The widths of `count` tabs: the measured ones when they are known for every tab, else [`TAB_WIDTH`] each.
pub fn tab_widths(measured: Option<&Vec<f64>>, count: usize) -> Vec<f64> {
    match measured {
        Some(widths) if widths.len() == count && widths.iter().all(|w| w.is_finite() && *w > 0.) => widths.clone(),
        _ => vec![TAB_WIDTH; count],
    }
}

/// Where a group's tabs are in its header: side by side from the header's left, 12 points in plus the track's
/// 3, each as wide as `widths` says, 30 tall and centred on the header; narrowed in proportion when they do not fit.
/// Views draw tabs in these cells and a dragged tab inserts by them, so the drop index is the one under the pointer.
pub fn tab_cells(header: Rect, widths: &[f64]) -> Vec<Rect> {
    let inner = (header.w - 24. - 6. - 36.).max(0.);
    let total: f64 = widths.iter().sum();
    let fit = if total > inner && total > 0. { inner / total } else { 1. };
    let h = 30f64.min(header.h);
    let y = header.y + (header.h - h) / 2.;
    let mut x = header.x + 12. + 3.;
    widths
        .iter()
        .map(|w| {
            let cell = Rect { x, y, w: w * fit, h };
            x += w * fit;
            cell
        })
        .collect()
}

/// The smallest a subtree can be with every group in it shown: a float smaller than its root's would fold them.
pub fn node_min(node: &Node) -> Size {
    super::summary::Summaries::new(node, 6.).items[0].min
}

/// A drag owns a snapshot; no operation reaches the live layout until release.
#[derive(Clone, Debug)]
pub struct DragSession {
    pub source: PanelId,
    origin: Layout,
    pub zone: Option<Zone>,
    pub preview: Option<Rect>,
    bounds: Option<Rect>,
    /// The origin solved for the window it is dragged in: solved once, not on every sample.
    solved: Option<(Size, Solution)>,
    /// The whole group moves, not only `source` (its active tab).
    group: Option<GroupId>,
}
impl DragSession {
    pub fn new(layout: &Layout, source: PanelId) -> Result<Self, LayoutError> {
        if !layout.panels().contains(&source) {
            return Err(LayoutError::Missing);
        }
        Ok(Self {
            source,
            origin: layout.clone(),
            zone: None,
            preview: None,
            bounds: None,
            solved: None,
            group: None,
        })
    }
    /// A drag of a whole group (its header's empty part): it lands as one group, its tabs and active tab kept.
    pub fn for_group(layout: &Layout, group: GroupId) -> Result<Self, LayoutError> {
        let g = layout.groups().into_iter().find(|g| g.id == group).ok_or(LayoutError::Missing)?;
        let source = g.tabs.get(g.active).cloned().ok_or(LayoutError::Missing)?;
        Ok(Self { group: Some(group), ..Self::new(layout, source)? })
    }
    /// The group this drag moves whole, if it does.
    pub fn group(&self) -> Option<GroupId> {
        self.group
    }
    /// The pointer moved into another coordinate space (a float): the next sample is placed afresh.
    pub fn forget_bounds(&mut self) {
        self.bounds = None;
    }
    pub fn moved(&mut self, e: &Env, x: f64, y: f64, w: Workspace) -> Result<(), LayoutError> {
        if !x.is_finite() || !y.is_finite() {
            return Err(LayoutError::InvalidGeometry);
        }
        if self.solved.as_ref().is_none_or(|(size, _)| *size != e.window) {
            self.solved = Some((e.window, solve(&self.origin, e)));
        }
        let Some((_, solved)) = &self.solved else { return Err(LayoutError::Missing) };
        // A header and the window's edges always answer for themselves: the hold area of a split never covers them.
        let first = solved.headers.iter().any(|(id, r)| solved.hosts.get(id).copied().flatten() == e.hit_host && r.contains(x, y))
            || (e.hit_host.is_none() && (x < 16. || y < 16. || x > e.window.w - 16. || y > e.window.h - 16.));
        if !first
            && self.bounds.is_some_and(|r| {
                Rect {
                    x: r.x - 4.,
                    y: r.y - 4.,
                    w: r.w + 8.,
                    h: r.h + 8.,
                }
                .contains(x, y)
            })
        {
            return Ok(());
        }
        let zone = drop_zone(&self.origin, &self.source, solved, e, x, y);
        match preview_of(&self.origin, &self.source, self.group, zone.clone(), e, w) {
            Ok((_, r)) => {
                self.preview = Some(r);
                self.bounds = Some(zone_bounds(&zone, solved, e));
                self.zone = Some(zone);
                Ok(())
            }
            Err(err) => {
                self.zone = None;
                self.preview = None;
                self.bounds = None;
                Err(err)
            }
        }
    }
    pub fn release(
        self,
        layout: &mut Layout,
        w: Workspace,
    ) -> Result<Vec<LayoutEvent>, LayoutError> {
        if *layout != self.origin {
            return Err(LayoutError::InvalidTarget);
        }
        let zone = self.zone.ok_or(LayoutError::InvalidTarget)?;
        match self.group {
            Some(group) => layout.apply(Operation::MoveGroup(group, zone), w),
            None => layout.apply(Operation::Move(self.source, zone), w),
        }
    }
    /// Cancellation drops only the snapshot and preview; the live owner was never changed.
    pub fn cancel(self) {}
}
fn zone_bounds(zone: &Zone, s: &Solution, e: &Env) -> Rect {
    match zone {
        // The insertion index follows the pointer along the header: a tab zone has no area it is held in.
        Zone::Tab { .. } => Rect::default(),
        Zone::Split { group, side } => {
            let r = s.groups.get(group).copied().unwrap_or_default();
            match side {
                Side::Left => Rect { w: r.w * 0.25, ..r },
                Side::Right => Rect {
                    x: r.x + r.w * 0.75,
                    w: r.w * 0.25,
                    ..r
                },
                Side::Top => Rect { h: r.h * 0.25, ..r },
                Side::Bottom => Rect {
                    y: r.y + r.h * 0.75,
                    h: r.h * 0.25,
                    ..r
                },
            }
        }
        Zone::WindowEdge { side } => match side {
            Side::Left => Rect {
                x: 0.,
                y: 0.,
                w: 16.,
                h: e.window.h,
            },
            Side::Right => Rect {
                x: e.window.w - 16.,
                y: 0.,
                w: 16.,
                h: e.window.h,
            },
            Side::Top => Rect {
                x: 0.,
                y: 0.,
                w: e.window.w,
                h: 16.,
            },
            Side::Bottom => Rect {
                x: 0.,
                y: e.window.h - 16.,
                w: e.window.w,
                h: 16.,
            },
        },
        Zone::Between { split, index } => s
            .dividers
            .iter()
            .find(|d| d.split == *split && d.index + 1 == *index)
            .map(|d| d.rect)
            .unwrap_or_default(),
        // Float movement and tools targets recompute every sample.
        _ => Rect::default(),
    }
}

impl Env {
    /// Adapt S6's physical monitor records; no platform handles cross into docking.
    pub fn with_monitors(
        mut self,
        monitors: &[styk_services::shell::window_state::MonitorInfo],
    ) -> Self {
        use styk_services::shell::window_state::SetupKey;
        self.setup = SetupKey::of(monitors).0;
        self.screens = monitors
            .iter()
            .map(|m| Screen {
                key: SetupKey::of(&[*m]).0,
                work: Rect {
                    x: m.work.x as f64,
                    y: m.work.y as f64,
                    w: m.work.w as f64,
                    h: m.work.h as f64,
                },
                scale: m.scale_milli as f64 / 1000.,
                primary: m.primary,
            })
            .collect();
        self
    }
}
impl Layout {
    /// Only explicit placement updates saved physical frames; fitting and hotplug do not call this.
    pub fn place_float(
        &mut self,
        id: FloatId,
        frame: Rect,
        e: &Env,
        w: Workspace,
    ) -> Result<(), LayoutError> {
        if !frame.valid() {
            return Err(LayoutError::InvalidGeometry);
        }
        let screen = e
            .screens
            .iter()
            .find(|s| s.work.contains(frame.x + frame.w / 2., frame.y + 20.))
            .or_else(|| e.screens.iter().find(|s| s.primary))
            .or(e.screens.first())
            .ok_or(LayoutError::Missing)?;
        if !screen.work.valid() {
            return Err(LayoutError::InvalidGeometry);
        }
        let mut next = self.clone();
        let f = next
            .floats
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(LayoutError::Missing)?;
        f.frames.remember(e.setup, frame)?;
        f.frames.monitor = screen.key;
        f.frames.relative = Rect {
            x: (frame.x - screen.work.x) / screen.work.w,
            y: (frame.y - screen.work.y) / screen.work.h,
            w: frame.w / screen.work.w,
            h: frame.h / screen.work.h,
        };
        UnknownRecords::prune(&mut next);
        next.validate(w)?;
        *self = next;
        Ok(())
    }
}
