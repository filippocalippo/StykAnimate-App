//! Effect lanes: every effect clip on the timeline, as a block under the layer of what it is on (today's
//! `src/vfx-clip-timeline.mjs`: `appendVfxRows`, `paintVfxRow` and its gestures). A clip's block runs from its first frame
//! to its end ("Always" clips run the whole animation), with its fades, the particles' tail after its end, a beam's
//! charge-up and its keys (the frames where one of its values is keyed). Overlapping clips of one layer stack in lanes.
//!
//! The front end draws [`Model`] and reports presses in frames, never in pixels: [`Event::Press`] names the lane and the
//! frame under the finger, with how many frames the finger's tolerance spans, and the core picks the clip, its edge, a
//! fade handle or a key as today's timeline does (`pickClip`, `trimEdge`, `pickKey`). A drag changes nothing until it is
//! released: the model shows its preview, and the release is one edit (`setVfxClip`, `trimVfxClipStart`,
//! `moveVfxClipKeys`), one undo step. The clip commands (copy, duplicate, paste, turn off, delete) are the effects panel's
//! own (`vfx-*`), run on the selected clip, so their rules exist once.

use std::sync::Arc;

use styk_doc::{Obj, Value};

use crate::commands::CommandId;
use crate::i18n::{Label, Msg};
use crate::identity::DocumentId;
use crate::vfx::model::Target;

/// The furthest frame a clip reaches (`src/vfx-clips.mjs`'s limit).
pub const LAST_FRAME: u32 = 10_000_000;

/// Which clips the lanes show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Every clip, under its layer: the phone's timeline (each layer with its effects under it).
    #[default]
    All,
    /// Only the clips of the effects panel's target, the selected figure or the scene: today's desktop timeline, which
    /// shows the lanes of what the effects panel is on.
    Target,
}

/// What part of a clip a press took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The block: a drag moves the clip.
    Body,
    /// Its first frame: a drag trims the start, keeping the keys where they are in time (`trimVfxClipStart`).
    Start,
    /// Its end: a drag makes it longer or shorter.
    End,
    /// The fade handles of the selected clip.
    FadeIn,
    FadeOut,
    /// A key, at this clip-local frame: a drag moves it (every visible channel's key there).
    Key(u32),
}

/// A fade handle the front end drew for the selected clip and the press landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    FadeIn,
    FadeOut,
}

/// One effect clip as a lane shows it. Frames are scene frames from 0; `end` is the frame after its last.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: Arc<str>,
    /// Its name, or its first effect's ("Glow"), or "Effects".
    pub name: Label,
    /// Its first effect's glyph (`effects` for a group of several).
    pub icon: &'static str,
    pub target: Target,
    pub start: u32,
    /// `None`: "Always", the whole animation.
    pub end: Option<u32>,
    /// Clip-local frames skipped at its start (a trimmed start keeps its keys' timing).
    pub offset: u32,
    pub enabled: bool,
    pub selected: bool,
    pub fade_in: u32,
    pub fade_out: u32,
    /// Frames after its end during which its particles are still seen (hatched after the block).
    pub tail: u32,
    /// A beam's charge-up, in frames from its start (shaded inside the block), or 0.
    pub charge: u32,
    /// The frames (scene frames) holding a key of one of its visible channels, in order, inside the block.
    pub keys: Arc<[u32]>,
    /// Its layer is locked or out of the layer focus: it is shown, never edited.
    pub locked: bool,
}

impl Clip {
    /// The frame a drawn block ends at: its end, or the animation's for an "Always" clip.
    pub fn shown_end(&self, total: u32) -> u32 { self.end.unwrap_or(total.max(self.start + 1)) }
}

/// One lane: the clips of one layer (or of the scene) that do not overlap.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    /// The layer the lane sits under (`scene` for the scene's effects, which sit under the Scene row).
    pub layer: Arc<str>,
    /// Its place under that layer, from 0.
    pub index: usize,
    /// "Effects", then "Lane 2", "Lane 3"…
    pub name: Label,
    pub locked: bool,
    pub clips: Vec<Clip>,
}

/// The key the person chose (pressed or moved), as today's `_selectedVfxKey`.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectedKey {
    pub clip: Arc<str>,
    /// Clip-local frame.
    pub tick: u32,
    /// The channels it moves and deletes with: the clip's visible ones.
    pub properties: Arc<[Arc<str>]>,
}

/// What the lanes show now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub document: Option<DocumentId>,
    pub revision: u64,
    pub filter: Filter,
    /// Frames in the animation ("Always" clips run to here).
    pub total: u32,
    /// Lanes in sheet order: the scene's first, then each layer's in the order of the layer list.
    pub lanes: Vec<Lane>,
    pub selected: Option<Arc<str>>,
    pub key: Option<SelectedKey>,
    /// A press is held on a clip and the model shows its preview.
    pub dragging: bool,
}

impl Model {
    /// The lanes under one layer.
    pub fn lanes_of<'a>(&'a self, layer: &'a str) -> impl Iterator<Item = &'a Lane> + 'a { self.lanes.iter().filter(move |lane| &*lane.layer == layer) }
    pub fn clip(&self, id: &str) -> Option<&Clip> { self.lanes.iter().flat_map(|lane| &lane.clips).find(|clip| &*clip.id == id) }
}

/// What the front end sends about the lanes.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Filter(Filter),
    /// Chooses a clip (its figure is selected, or the scene for the scene's clips), and the effects panel opens on it.
    Select(Arc<str>),
    /// Nothing chosen (today's Escape in the lanes).
    Deselect,
    /// A finger down on lane `lane` under `layer`, at frame `tick` (fractional: where in the frame). `slop`: the frames a
    /// finger's tolerance spans (today: 6 pixels); `keys`: the press is on the lane's key strip; `handle`: it is on a
    /// fade handle the front end drew for the selected clip. On no clip it moves the playhead there.
    Press { layer: String, lane: usize, tick: f64, slop: f64, keys: bool, handle: Option<Handle> },
    /// The finger at frame `tick` now.
    Drag { tick: f64 },
    /// The finger up: the drag becomes one edit.
    Release,
    /// The system took the finger, or the person cancelled: nothing changes.
    Cancel,
    /// The chosen key one frame later (`+1`) or earlier (`-1`), ten with `shift`.
    StepKey { direction: i32, shift: bool },
    /// Deletes the chosen key, else the chosen clip.
    Delete,
    /// One of the effects panel's clip commands on the chosen clip: `vfx-copy`, `vfx-duplicate`, `vfx-paste` (onto its
    /// target), `vfx-enable` (on or off), `vfx-delete`.
    Run(CommandId),
    /// The same on any clip (the Effects tab's row menus, `vfx-move-up` and `vfx-move-down` too), without choosing it.
    RunOn(Arc<str>, CommandId),
}

/// A clip's timing, as the gesture changes it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Timing {
    start: u32,
    duration: Option<u32>,
    offset: u32,
    fade_in: u32,
    fade_out: u32,
}

/// A press held on a clip.
#[derive(Clone, Debug)]
struct Gesture {
    document: DocumentId,
    lineage: u64,
    clip: Arc<str>,
    part: Part,
    from: f64,
    delta: i64,
    original: Timing,
    properties: Arc<[Arc<str>]>,
}

impl Gesture {
    /// Today's patch for the drag so far (`_pointerMove`): clamped to the clip and to the furthest frame.
    fn patch(&self) -> Timing {
        let c = self.original;
        let mut t = c;
        let delta = self.delta;
        let clamp = |value: i64, low: i64, high: i64| value.max(low).min(high.max(low));
        let Some(duration) = c.duration else { return t };
        let (start, duration, last) = (i64::from(c.start), i64::from(duration), i64::from(LAST_FRAME));
        match self.part {
            Part::Body => t.start = clamp(start + delta, 0, last - duration) as u32,
            Part::End => t.duration = Some(clamp(duration + delta, 1, last - start) as u32),
            Part::Start => {
                let delta = clamp(delta, -start, duration - 1);
                t.start = (start + delta) as u32;
                t.duration = Some((duration - delta) as u32);
                t.offset = (i64::from(c.offset) + delta).max(0) as u32;
            }
            Part::FadeIn => t.fade_in = clamp(i64::from(c.fade_in) + delta, 0, duration) as u32,
            Part::FadeOut => t.fade_out = clamp(i64::from(c.fade_out) - delta, 0, duration) as u32,
            Part::Key(_) => {}
        }
        t
    }
    /// Where a moved key lands, clip-local.
    fn key_to(&self) -> Option<u32> {
        let Part::Key(from) = self.part else { return None };
        Some((i64::from(from) + self.delta).clamp(0, i64::from(LAST_FRAME)) as u32)
    }
}

/// What the lanes keep between turns.
#[derive(Default)]
pub struct Lanes {
    model: Model,
    /// What the model was made from: the document, its lineage and revision, the filter, the target, the selection, the
    /// visible channels.
    made: Option<Made>,
    selected: Option<(DocumentId, u64, Arc<str>)>,
    key: Option<(DocumentId, u64, SelectedKey)>,
    gesture: Option<Gesture>,
    /// A clip chosen whose effects panel row is not projected yet: chosen there when it is.
    adopt: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Made {
    document: DocumentId,
    lineage: u64,
    revision: u64,
    total: u32,
    filter: Filter,
    target: Option<Target>,
    selected: Option<Arc<str>>,
    key: Option<SelectedKey>,
    channels: u64,
    gesture: Option<(Arc<str>, Part, i64)>,
}

impl Lanes {
    pub fn model(&self) -> &Model { &self.model }
    pub fn filter(&self) -> Filter { self.model.filter }
    pub fn dragging(&self) -> bool { self.gesture.is_some() }

    /// The clip chosen in the lanes, of `document` as it is now.
    pub fn selected(&self, document: DocumentId, lineage: u64) -> Option<&Arc<str>> {
        self.selected.as_ref().filter(|(id, l, _)| *id == document && *l == lineage).map(|(_, _, clip)| clip)
    }

    /// A clip the effects panel should choose once it projects it.
    pub(crate) fn take_adoption(&mut self) -> Option<Arc<str>> { self.adopt.take() }
    pub(crate) fn wants_adoption(&self) -> Option<&Arc<str>> { self.adopt.as_ref() }

    /// Rebuilds the model when what it shows changed. `report` is the document's records, `target` the effects panel's
    /// target (for [`Filter::Target`]), `panel_selected` the clip the effects panel has chosen, `channels` the visible
    /// channels of a clip (`None`: all) and `channel_version` changes whenever any of them changes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refresh(&mut self, document: Option<&crate::documents::Document>, total: u32, target: Option<Target>, panel_selected: Option<Arc<str>>, focus: Option<&styk_edit::FocusLock>, channels: &dyn Fn(&str) -> Option<Vec<Arc<str>>>, channel_version: u64) {
        let Some(document) = document else {
            self.model = Model { filter: self.model.filter, ..Model::default() };
            self.made = None;
            self.gesture = None;
            return;
        };
        let (id, lineage) = (document.id(), document.lineage());
        if self.selected.as_ref().is_some_and(|(d, l, _)| (*d, *l) != (id, lineage)) { self.selected = None; }
        if self.key.as_ref().is_some_and(|(d, l, _)| (*d, *l) != (id, lineage)) { self.key = None; }
        if self.gesture.as_ref().is_some_and(|g| (g.document, g.lineage) != (id, lineage)) { self.gesture = None; }
        // The effects panel's choice wins: choosing an effect there chooses its block here.
        if let Some(clip) = panel_selected.filter(|_| self.adopt.is_none()) {
            if self.selected.as_ref().is_none_or(|(_, _, chosen)| *chosen != clip) {
                self.key = None;
                self.selected = Some((id, lineage, clip));
            }
        }
        let Ok(report) = document.records() else { return };
        let revision = document.revision();
        let made = Made {
            document: id,
            lineage,
            revision,
            total,
            filter: self.model.filter,
            target: (self.model.filter == Filter::Target).then_some(target.clone()).flatten(),
            selected: self.selected.as_ref().map(|(_, _, clip)| clip.clone()),
            key: self.key.as_ref().map(|(_, _, key)| key.clone()),
            channels: channel_version,
            gesture: self.gesture.as_ref().map(|g| (g.clip.clone(), g.part, g.delta)),
        };
        if self.made.as_ref() == Some(&made) { return; }
        let clips = report.path(&["_styk", "vfxClips", "clips"]).and_then(Value::as_arr).map(|clips| clips.to_vec()).unwrap_or_default();
        // A clip chosen that no longer exists is chosen no more (deleted, or undone away).
        if let Some((_, _, chosen)) = &self.selected && !clips.iter().any(|clip| text(clip, "id") == &**chosen) {
            self.selected = None;
            self.key = None;
        }
        let typed: Vec<(Arc<str>, u32)> = document
            .with_document(|doc| doc.vfx_clips.as_ref().map(|clips| clips.clips.iter().map(|clip| (clip.id.clone(), styk_eval::vfx::generated::clip_tail(clip) as u32)).collect()).unwrap_or_default())
            .unwrap_or_default();
        let layers = report.path(&["_styk", "layers"]);
        let order: Vec<String> = layers.and_then(|l| l.get("order")).and_then(Value::as_arr).map(|order| order.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
        let locked = |layer: &str| {
            focus.is_some_and(|lock| lock.holds(layer))
                || layers.and_then(|l| l.path(&[if layer == "scene" { "fixed" } else { "byId" }, layer, "locked"])).is_some_and(Value::truthy)
        };
        let selected = self.selected.as_ref().map(|(_, _, clip)| clip.clone());
        let preview = self.gesture.as_ref().map(|g| (g.clip.clone(), g.patch(), g.key_to().zip(match g.part { Part::Key(from) => Some(from), _ => None })));
        // Clips by the layer they sit under, in saved order.
        let mut by_layer: Vec<(String, Vec<Clip>)> = Vec::new();
        for value in &clips {
            let Some(clip_target) = value.get("target").and_then(target_of) else { continue };
            if let (Filter::Target, Some(wanted)) = (self.model.filter, &target) {
                let same = match (wanted, &clip_target) {
                    (Target::Scene, Target::Scene) => true,
                    (Target::Scene, _) | (_, Target::Scene) => false,
                    (wanted, clip) => uid_of(wanted) == uid_of(clip),
                };
                if !same { continue; }
            }
            let layer = match &clip_target {
                Target::Scene => "scene".to_string(),
                Target::Figure(uid) | Target::Segment { uid, .. } => styk_edit::vfx::layer_of(layers, *uid),
            };
            let id: Arc<str> = Arc::from(text(value, "id"));
            let mut timing = timing(value);
            let mut moved_key = None;
            if let Some((clip, patch, key)) = &preview && *clip == id {
                timing = *patch;
                moved_key = *key;
            }
            let visible = channels(&id);
            let keys = key_frames(value, &timing, visible.as_deref(), moved_key);
            let effects = value.get("effects").and_then(Value::as_arr);
            let first = effects.and_then(|effects| effects.first());
            let kind = first.and_then(|effect| effect.get("type")).and_then(Value::as_str).and_then(styk_eval::vfx::Kind::from_name);
            let group = effects.is_some_and(|effects| effects.len() > 1);
            let name = Some(text(value, "name")).filter(|name| !name.is_empty()).map(Label::plain).unwrap_or_else(|| match first {
                Some(effect) => crate::vfx::effect_name(effect),
                None => Label::key("vfxClipTimeline.effects"),
            });
            let icon = if group { "effects" } else { kind.and_then(|kind| styk_eval::vfx::ui::effect(kind).get("icon")).and_then(Value::as_str).unwrap_or("effects") };
            let charge = effects
                .and_then(|effects| effects.iter().find(|effect| text(effect, "type") == "beam" && effect.get("enabled").is_none_or(Value::truthy)))
                .and_then(|beam| beam.path(&["params", "charge"]).and_then(Value::as_f64))
                .unwrap_or(0.0)
                .max(0.0) as u32;
            let clip = Clip {
                selected: selected.as_ref() == Some(&id),
                tail: if timing.duration.is_some() { typed.iter().find(|(clip, _)| *clip == id).map_or(0, |(_, tail)| *tail) } else { 0 },
                id,
                name,
                icon,
                target: clip_target,
                start: timing.start,
                end: timing.duration.map(|duration| timing.start + duration),
                offset: timing.offset,
                enabled: value.get("enabled").is_none_or(Value::truthy),
                fade_in: timing.fade_in,
                fade_out: timing.fade_out,
                charge,
                keys,
                locked: locked(&layer),
            };
            match by_layer.iter_mut().find(|(at, _)| *at == layer) {
                Some((_, list)) => list.push(clip),
                None => by_layer.push((layer, vec![clip])),
            }
        }
        // Sheet order: the scene's lanes, then each layer's in the layer list's order (a layer the list lacks last).
        let rank = |layer: &str| if layer == "scene" { 0 } else { order.iter().position(|id| id == layer).map_or(usize::MAX, |at| at + 1) };
        by_layer.sort_by_key(|(layer, _)| rank(layer));
        let mut lanes = Vec::new();
        for (layer, mut list) in by_layer {
            // `appendVfxRows`: by first frame, each clip in the first lane it fits after the last clip there.
            list.sort_by_key(|clip| clip.start);
            let mut packed: Vec<(u64, Vec<Clip>)> = Vec::new();
            for clip in list {
                let end = clip.end.map_or(u64::MAX, u64::from);
                match packed.iter_mut().find(|(last, _)| *last <= u64::from(clip.start)) {
                    Some((last, clips)) => { *last = end; clips.push(clip); }
                    None => packed.push((end, vec![clip])),
                }
            }
            let layer: Arc<str> = Arc::from(layer.as_str());
            for (index, (_, clips)) in packed.into_iter().enumerate() {
                let name = if index == 0 { Label::key("vfxClipTimeline.effects") } else { Label::Msg(Msg::new("vfxChannels.lane").with("count", (index + 1) as f64)) };
                lanes.push(Lane { layer: layer.clone(), index, name, locked: locked(&layer), clips });
            }
        }
        self.model = Model {
            document: Some(id),
            revision,
            filter: self.model.filter,
            total,
            lanes,
            selected,
            key: self.key.as_ref().map(|(_, _, key)| key.clone()),
            dragging: self.gesture.is_some(),
        };
        self.made = Some(made);
    }

    pub(crate) fn set_filter(&mut self, filter: Filter) {
        self.model.filter = filter;
        self.made = None;
    }

    pub(crate) fn choose(&mut self, document: DocumentId, lineage: u64, clip: Option<Arc<str>>) {
        self.key = None;
        self.adopt = clip.clone();
        self.selected = clip.map(|clip| (document, lineage, clip));
        self.made = None;
    }

    pub(crate) fn choose_key(&mut self, document: DocumentId, lineage: u64, key: Option<SelectedKey>) {
        self.key = key.map(|key| (document, lineage, key));
        self.made = None;
    }

    pub(crate) fn chosen_key(&self, document: DocumentId, lineage: u64) -> Option<&SelectedKey> {
        self.key.as_ref().filter(|(d, l, _)| (*d, *l) == (document, lineage)).map(|(_, _, key)| key)
    }

    /// Today's `pickClip` and the part of it under the press: the selected clip's edge first, then the clip under the
    /// frame, then any clip whose edge is within reach; on it a fade handle, an edge, or (on the key strip) a key.
    pub(crate) fn pick(&self, layer: &str, lane: usize, tick: f64, slop: f64, keys: bool, handle: Option<Handle>) -> Option<(Arc<str>, Part)> {
        let lane = self.model.lanes_of(layer).find(|l| l.index == lane)?;
        let total = self.model.total;
        let slop = if slop.is_finite() { slop.max(0.0) } else { 0.0 };
        let edge = |clip: &Clip| -> Option<Part> {
            let end = clip.end?;
            let (left, right) = ((tick - f64::from(clip.start)).abs(), (tick - f64::from(end)).abs());
            (left.min(right) <= slop).then_some(if left <= right { Part::Start } else { Part::End })
        };
        let frame = tick.floor();
        let clip = lane.clips.iter().find(|clip| clip.selected && edge(clip).is_some())
            .or_else(|| lane.clips.iter().find(|clip| frame >= f64::from(clip.start) && frame < f64::from(clip.shown_end(total))))
            .or_else(|| lane.clips.iter().find(|clip| edge(clip).is_some()))?;
        if let Some(handle) = handle.filter(|_| clip.selected && clip.end.is_some()) {
            return Some((clip.id.clone(), if handle == Handle::FadeIn { Part::FadeIn } else { Part::FadeOut }));
        }
        if let Some(part) = edge(clip) { return Some((clip.id.clone(), part)); }
        if keys {
            // `pickKey`: the nearest key whose centre is within reach (today's 9 px against the edges' 6).
            let reach = slop * 1.5;
            let nearest = clip.keys.iter().map(|&key| (key, (f64::from(key) + 0.5 - tick).abs())).filter(|(_, distance)| *distance < reach.max(0.5))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((frame, _)) = nearest {
                let local = i64::from(frame) - i64::from(clip.start) + i64::from(clip.offset);
                return Some((clip.id.clone(), Part::Key(local.max(0) as u32)));
            }
        }
        Some((clip.id.clone(), Part::Body))
    }

    /// Holds a press on `clip`. A clip that runs "Always" moves only its keys.
    pub(crate) fn begin(&mut self, document: &crate::documents::Document, clip: Arc<str>, part: Part, tick: f64, properties: Arc<[Arc<str>]>) -> bool {
        let Ok(report) = document.records() else { return false };
        let Some(value) = clip_value(report, &clip) else { return false };
        let original = timing(&value);
        if original.duration.is_none() && !matches!(part, Part::Key(_)) { return false; }
        self.gesture = Some(Gesture { document: document.id(), lineage: document.lineage(), clip, part, from: tick, delta: 0, original, properties });
        self.made = None;
        true
    }

    pub(crate) fn drag(&mut self, tick: f64) {
        if let Some(gesture) = &mut self.gesture && tick.is_finite() {
            // `Math.round((clientX - g.x) / pxPerTick)`.
            let delta = js_round(tick - gesture.from) as i64;
            if delta != gesture.delta { gesture.delta = delta; self.made = None; }
        }
    }

    pub(crate) fn cancel(&mut self) -> bool {
        self.made = None;
        self.gesture.take().is_some()
    }

    /// Ends the press: the session call its drag makes, if it changed anything (`None` for a press that did not move).
    pub(crate) fn release(&mut self) -> Option<Release> {
        let gesture = self.gesture.take()?;
        self.made = None;
        let id = Value::str(&gesture.clip);
        if let Some(to) = gesture.key_to() {
            let Part::Key(from) = gesture.part else { return None };
            if to == from { return None; }
            let options = object(&[("properties", Value::array(gesture.properties.iter().map(|p| Value::str(p)).collect()))]);
            return Some(Release {
                method: "moveVfxClipKeys",
                args: vec![id, Value::Num(f64::from(from)), Value::Num(f64::from(to)), options],
                key: Some(SelectedKey { clip: gesture.clip.clone(), tick: to, properties: gesture.properties.clone() }),
                seek: Some((i64::from(to) + i64::from(gesture.original.start) - i64::from(gesture.original.offset)).max(0) as f64),
            });
        }
        let (before, after) = (gesture.original, gesture.patch());
        if before == after { return None; }
        if gesture.part == Part::Start {
            return Some(Release { method: "trimVfxClipStart", args: vec![id, Value::Num(f64::from(after.start))], key: None, seek: None });
        }
        let mut patch = Obj::new();
        if after.start != before.start { patch.set("start", Value::Num(f64::from(after.start))); }
        if after.duration != before.duration { patch.set("duration", after.duration.map_or(Value::Null, |d| Value::Num(f64::from(d)))); }
        if after.fade_in != before.fade_in { patch.set("fadeIn", Value::Num(f64::from(after.fade_in))); }
        if after.fade_out != before.fade_out { patch.set("fadeOut", Value::Num(f64::from(after.fade_out))); }
        Some(Release { method: "setVfxClip", args: vec![id, Value::object(patch)], key: None, seek: None })
    }
}

/// The session call a released drag makes, the key it leaves chosen and where the playhead goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Release {
    pub method: &'static str,
    pub args: Vec<Value>,
    pub key: Option<SelectedKey>,
    pub seek: Option<f64>,
}

pub(crate) fn clip_value(report: &Value, id: &str) -> Option<Value> {
    report.path(&["_styk", "vfxClips", "clips"])?.as_arr()?.iter().find(|clip| text(clip, "id") == id).cloned()
}

/// The clip-local frames of the keys of `properties` (every keyed channel for `None`).
pub(crate) fn keyed_channels(clip: &Value, visible: Option<&[Arc<str>]>) -> Vec<Arc<str>> {
    let Some(keys) = clip.get("keys").and_then(Value::as_obj) else { return Vec::new() };
    keys.iter()
        .filter(|(property, channel)| channel.array_len().unwrap_or(0) > 0 && visible.is_none_or(|visible| visible.iter().any(|v| **v == ***property)))
        .map(|(property, _)| Arc::from(property.as_ref()))
        .collect()
}

/// The scene frames of the visible keys inside the clip, sorted and each once; a key being dragged shows where it goes.
fn key_frames(clip: &Value, timing: &Timing, visible: Option<&[Arc<str>]>, moved: Option<(u32, u32)>) -> Arc<[u32]> {
    let Some(keys) = clip.get("keys").and_then(Value::as_obj) else { return Arc::from([]) };
    let end = timing.duration.map(|duration| u64::from(timing.offset) + u64::from(duration));
    let mut frames: Vec<u32> = Vec::new();
    for (property, channel) in keys.iter() {
        if visible.is_some_and(|visible| !visible.iter().any(|v| &**v == property.as_ref())) { continue; }
        let Some(channel) = channel.as_arr() else { continue };
        for key in channel.iter() {
            let Some(mut local) = key.get("tick").and_then(Value::as_f64).filter(|t| *t >= 0.0).map(|t| t as u32) else { continue };
            if let Some((to, from)) = moved && local == from { local = to; }
            if local < timing.offset || end.is_some_and(|end| u64::from(local) >= end) { continue; }
            let frame = u64::from(local) + u64::from(timing.start) - u64::from(timing.offset);
            if let Ok(frame) = u32::try_from(frame) { frames.push(frame); }
        }
    }
    frames.sort_unstable();
    frames.dedup();
    Arc::from(frames)
}

fn timing(clip: &Value) -> Timing {
    let n = |key: &str| clip.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).map_or(0, |v| v.max(0.0).min(f64::from(LAST_FRAME)) as u32);
    Timing {
        start: n("start"),
        duration: clip.get("duration").and_then(Value::as_f64).map(|d| d.max(1.0).min(f64::from(LAST_FRAME)) as u32),
        offset: n("offset"),
        fade_in: n("fadeIn"),
        fade_out: n("fadeOut"),
    }
}

pub(crate) fn target_of(value: &Value) -> Option<Target> {
    let number = |key: &str| value.get(key).and_then(Value::as_f64).map_or(0, |n| n as u32);
    Some(match value.get("kind").and_then(Value::as_str)? {
        "scene" => Target::Scene,
        "figure" => Target::Figure(number("uid")),
        "segment" => Target::Segment { uid: number("uid"), handle: number("handleId"), figure_type: number("figureTypeId") },
        _ => return None,
    })
}

fn uid_of(target: &Target) -> Option<u32> {
    match target {
        Target::Scene => None,
        Target::Figure(uid) | Target::Segment { uid, .. } => Some(*uid),
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str { value.get(key).and_then(Value::as_str).unwrap_or("") }

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut obj = Obj::new();
    for (key, value) in pairs { obj.set(key, value.clone()); }
    Value::object(obj)
}

/// JavaScript's `Math.round` (halves toward +∞).
fn js_round(value: f64) -> f64 { (value + 0.5).floor() }

impl crate::app::Core {
    /// The effect lanes the timeline shows under its layers ([`Model`]).
    pub fn effect_lanes(&self) -> &Model { self.lanes.model() }

    /// Makes the lanes and the effects overview again when what they show changed, and chooses in the effects panel the
    /// clip chosen in the lanes once the panel shows it (its projection runs on a worker).
    pub(crate) fn refresh_effects(&mut self) {
        if let Some(clip) = self.lanes.wants_adoption().cloned() {
            match self.vfx.adopt(&clip, &self.documents) {
                crate::vfx::overview::Adopted::Done | crate::vfx::overview::Adopted::Never => drop(self.lanes.take_adoption()),
                crate::vfx::overview::Adopted::Waiting => {}
            }
        }
        let total = self.timeline.model().total;
        let target = self.vfx.target();
        let selected = self.vfx.selected_clip();
        let version = self.vfx.channels_version();
        let document = self.documents.active();
        let focus = document.and_then(|document| document.view().ok().and_then(|view| view.focus_lock.cloned()));
        let vfx = &self.vfx;
        self.lanes.refresh(document, total, target, selected, focus.as_ref(), &|clip| vfx.visible_channels(clip), version);
        self.vfx.refresh_overview(&self.documents);
    }

    /// What the lanes' front end sends ([`Event`]).
    pub(crate) fn effects_event(&mut self, event: Event) -> Vec<crate::commands::Effect> {
        use crate::commands::{Command, Effect};
        let Some((id, lineage)) = self.documents.active().map(|document| (document.id(), document.lineage())) else { return Vec::new() };
        match event {
            Event::Filter(filter) => { self.lanes.set_filter(filter); Vec::new() }
            Event::Select(clip) => self.choose_effect(clip),
            Event::Deselect => {
                self.lanes.choose(id, lineage, None);
                self.vfx.deselect_clip();
                vec![Effect::RequestFrame]
            }
            Event::Press { layer, lane, tick, slop, keys, handle } => {
                if !tick.is_finite() { return Vec::new(); }
                self.lanes.cancel();
                let Some((clip, part)) = self.lanes.pick(&layer, lane, tick, slop, keys, handle) else {
                    // A press beside the clips moves the playhead there (`seek(hit.tick, {allowBeyondEnd: true})`).
                    return self.timeline_event(crate::timeline::Event::Action { id: CommandId::TimelineSeek, payload: crate::timeline::Payload::EffectKey(tick.floor().max(0.0)), now: self.now });
                };
                let mut effects = self.choose_effect(clip.clone());
                if self.lanes.model().clip(&clip).is_none_or(|shown| shown.locked) { return effects; }
                let Some(document) = self.documents.active() else { return effects };
                let Ok(report) = document.records() else { return effects };
                let visible = self.vfx.visible_channels(&clip);
                let properties: Arc<[Arc<str>]> = clip_value(report, &clip).map(|value| keyed_channels(&value, visible.as_deref())).unwrap_or_default().into();
                if let Part::Key(tick) = part {
                    self.lanes.choose_key(id, lineage, Some(SelectedKey { clip: clip.clone(), tick, properties: properties.clone() }));
                }
                if let Some(document) = self.documents.active() { self.lanes.begin(document, clip, part, tick, properties); }
                effects.push(Effect::RequestFrame);
                effects
            }
            Event::Drag { tick } => { self.lanes.drag(tick); Vec::new() }
            Event::Cancel => { self.lanes.cancel(); Vec::new() }
            Event::Release => {
                if !self.lanes.dragging() { return Vec::new(); }
                let mut effects = Vec::new();
                if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Effects(Event::Release))); return effects; }
                let Some(release) = self.lanes.release() else { return effects };
                match crate::answers::call(&mut self.documents, id, release.method, &release.args, &mut self.session) {
                    Ok(_) => {
                        if let Some(key) = release.key { self.lanes.choose_key(id, lineage, Some(key)); }
                        if let Some(tick) = release.seek {
                            effects.extend(self.timeline_event(crate::timeline::Event::Action { id: CommandId::TimelineSeek, payload: crate::timeline::Payload::EffectKey(tick), now: self.now }));
                        }
                        effects.push(Effect::RequestFrame);
                    }
                    Err(message) => effects.push(warn(message)),
                }
                effects
            }
            Event::StepKey { direction, shift } => {
                let Some(key) = self.lanes.chosen_key(id, lineage).cloned() else { return Vec::new() };
                let mut effects = Vec::new();
                if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Effects(Event::StepKey { direction, shift }))); return effects; }
                let step = i64::from(direction.signum()) * if shift { 10 } else { 1 };
                let to = (i64::from(key.tick) + step).clamp(0, i64::from(LAST_FRAME)) as u32;
                let options = object(&[("properties", Value::array(key.properties.iter().map(|p| Value::str(p)).collect()))]);
                match crate::answers::call(&mut self.documents, id, "moveVfxClipKeys", &[Value::str(&key.clip), Value::Num(f64::from(key.tick)), Value::Num(f64::from(to)), options], &mut self.session) {
                    Ok(_) => {
                        let clip = self.lanes.model().clip(&key.clip).map(|clip| (clip.start, clip.offset));
                        self.lanes.choose_key(id, lineage, Some(SelectedKey { tick: to, ..key }));
                        if let Some((start, offset)) = clip {
                            let tick = (i64::from(to) + i64::from(start) - i64::from(offset)).max(0) as f64;
                            effects.extend(self.timeline_event(crate::timeline::Event::Action { id: CommandId::TimelineSeek, payload: crate::timeline::Payload::EffectKey(tick), now: self.now }));
                        }
                        effects.push(Effect::RequestFrame);
                    }
                    Err(message) => effects.push(warn(message)),
                }
                effects
            }
            Event::Delete => {
                let Some(key) = self.lanes.chosen_key(id, lineage).cloned() else { return self.effects_event(Event::Run(CommandId::VfxDelete)) };
                let mut effects = Vec::new();
                if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Effects(Event::Delete))); return effects; }
                let options = object(&[("properties", Value::array(key.properties.iter().map(|p| Value::str(p)).collect()))]);
                match crate::answers::call(&mut self.documents, id, "deleteVfxClipKeys", &[Value::str(&key.clip), Value::Num(f64::from(key.tick)), options], &mut self.session) {
                    Ok(_) => { self.lanes.choose_key(id, lineage, None); effects.push(Effect::RequestFrame); }
                    Err(message) => effects.push(warn(message)),
                }
                effects
            }
            Event::Run(command) => match self.lanes.selected(id, lineage).cloned() {
                Some(clip) => self.effects_event(Event::RunOn(clip, command)),
                None => Vec::new(),
            },
            Event::RunOn(clip, command) => {
                let mut effects = Vec::new();
                if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Effects(Event::RunOn(clip, command)))); return effects; }
                match self.vfx.clip_command(&clip, command, &mut self.documents, &mut self.session, &mut effects) {
                    Ok(()) => {
                        if command == CommandId::VfxDelete && self.lanes.selected(id, lineage) == Some(&clip) { self.lanes.choose(id, lineage, None); }
                        effects.push(Effect::RequestFrame);
                    }
                    Err(message) => effects.push(warn(message)),
                }
                effects
            }
        }
    }

    /// Chooses an effect clip: its figure is selected, the lanes and the overview mark it and the effects panel turns to
    /// it (the scene, the figure or its connected group) and opens its values once it shows them (today's `_selectVfxRow`).
    pub(crate) fn choose_effect(&mut self, clip: Arc<str>) -> Vec<crate::commands::Effect> {
        use crate::commands::Effect;
        let Some(document) = self.documents.active() else { return Vec::new() };
        let (id, lineage) = (document.id(), document.lineage());
        let Some(target) = document.records().ok().and_then(|report| clip_value(report, &clip)).and_then(|value| value.get("target").and_then(target_of)) else {
            return vec![warn(Msg::new("errors.editorVfxClips.effectClipNotFound"))];
        };
        let selected = document.view().ok().and_then(|view| view.selection.uid);
        let mut effects = vec![Effect::RequestFrame];
        match target {
            Target::Figure(uid) | Target::Segment { uid, .. } if selected != Some(uid) => {
                if let Err(message) = crate::answers::call(&mut self.documents, id, "select", &[Value::Num(f64::from(uid)), Value::Num(-1.0), object(&[])], &mut self.session) {
                    effects.push(warn(message));
                }
            }
            _ => {}
        }
        self.lanes.choose(id, lineage, Some(clip));
        effects
    }
}

fn warn(message: Msg) -> crate::commands::Effect {
    crate::commands::Effect::Notice(crate::commands::Notice { message, severity: crate::commands::Severity::Warning })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gesture(part: Part, delta: i64) -> Gesture {
        Gesture {
            document: DocumentId::preview(1),
            lineage: 1,
            clip: Arc::from("c"),
            part,
            from: 0.0,
            delta,
            original: Timing { start: 4, duration: Some(6), offset: 2, fade_in: 1, fade_out: 2 },
            properties: Arc::from([]),
        }
    }

    #[test]
    fn a_drag_clamps_as_todays_timeline_does() {
        // Move: never before frame 0.
        assert_eq!(gesture(Part::Body, -10).patch().start, 0);
        assert_eq!(gesture(Part::Body, 3).patch().start, 7);
        // End: at least one frame long.
        assert_eq!(gesture(Part::End, -10).patch().duration, Some(1));
        // Start: the end stays, the offset follows, never past the last frame or before 0.
        let trimmed = gesture(Part::Start, 2).patch();
        assert_eq!((trimmed.start, trimmed.duration, trimmed.offset), (6, Some(4), 4));
        let trimmed = gesture(Part::Start, 9).patch();
        assert_eq!((trimmed.start, trimmed.duration), (9, Some(1)), "a trim keeps one frame");
        let trimmed = gesture(Part::Start, -9).patch();
        assert_eq!((trimmed.start, trimmed.duration, trimmed.offset), (0, Some(10), 0));
        // Fades: inside the clip; the fade out grows as its handle goes left.
        assert_eq!(gesture(Part::FadeIn, 9).patch().fade_in, 6);
        assert_eq!(gesture(Part::FadeOut, -3).patch().fade_out, 5);
        assert_eq!(gesture(Part::FadeOut, 5).patch().fade_out, 0);
        // A key: never before frame 0.
        assert_eq!(gesture(Part::Key(3), -9).key_to(), Some(0));
        assert_eq!(js_round(-0.5), 0.0, "Math.round");
        assert_eq!(js_round(1.5), 2.0);
    }
}
