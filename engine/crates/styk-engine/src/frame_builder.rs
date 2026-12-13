//! Worker-owned frame preparation, shared by the native scheduler and engine cache.
//! No document/store lock is held during evaluation or encoding.

use crate::{FrameData, Generation};
use std::sync::Arc;
use styk_eval::drawlist::{
    EncodeMemory, Ghost, Overrides, encode_composed, encode_composed_remembering,
};
use styk_eval::geometry::{
    BuildMemory, Scene, SceneSpares, build, build_remembering_plain, build_remembering_plain_over, build_reusing,
};
use styk_eval::onion::{GhostPlace, compose};

#[derive(Clone, Debug, PartialEq)]
pub struct Onion {
    pub tick: f64,
    pub opacity: f64,
    pub tint: Option<[u8; 3]>,
    pub on_top: bool,
    /// Additional figures excluded by this onion's layer/scope plan.
    pub hidden_uids: Vec<u32>,
}

/// Inputs that change world-space geometry. Size, zoom, pan and quality belong
/// to the renderer, but must still be part of its caller's presentation key.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub hidden_uids: Vec<u32>,
    pub effects: bool,
    pub camera: bool,
    pub clip_to_canvas: bool,
    pub background: Option<u32>,
    /// Figure drags, by stable object identity, in world units.
    pub translations: Vec<(u32, [f64; 2])>,
    /// Far to near, as in the engine's onion composition. Camera mode hides onions.
    pub onions: Vec<Onion>,
    /// The frame an editing session shows (a gesture in progress), drawn instead of the document at the tick.
    pub shown: Option<Shown>,
    /// The handles to make with the frame ([`FrameBuilder::take_handles`]); `None` makes none.
    pub handles: Option<HandleRequest>,
}

/// The joint handles to place over a frame (`styk_eval::picking::handles`), made from the same frame and scene as its draw
/// list so the two always agree. Radii are at a zoom of 1; the stage scales them to its view.
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct HandleRequest {
    pub selected_uid: Option<u32>,
    pub selected_uids: Vec<u32>,
    pub selected_joint: i32,
    pub show_unselected: bool,
    /// The Build workspace: handles drawn as its construction shows them.
    pub builder: bool,
    /// Static joints show their handles (Build's Static handles aid).
    pub show_static: bool,
    /// Only this figure shows handles (the one Build is building).
    pub only_uid: Option<u32>,
    /// Layers whose figures take no presses (locked): their handles are not shown, as the stage's pick skips them.
    pub locked_layers: Vec<String>,
    /// When a layer focus is on, the only layers whose handles show.
    pub focus_layers: Option<Vec<String>>,
    /// The Auto size setting: a joint's size follows its segment's length alone (on), or also its thickness (off).
    pub auto_size: bool,
    /// The smallest and the largest handle diameter, in screen pixels (the largest is twice the Handle radius setting).
    pub min_diameter: u16,
    pub max_diameter: u16,
    /// Today's rule for dense frames (`denseHandles`): above `budget` joints figures that are not selected show their
    /// origin only; once the frame shown before was dense (`was`), until it holds fewer than three quarters of the budget.
    pub dense: Option<DenseRule>,
}

/// When a frame is dense (today's `DENSE_HANDLE_BUDGET` and `DENSE_HANDLE_RELEASE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DenseRule {
    /// Above this many joints a frame is dense (today's 12,000).
    pub budget: u32,
    /// The frame shown before was dense: the rule holds until fewer than three quarters of the budget.
    pub was: bool,
}

impl DenseRule {
    /// Whether a frame of `joints` joints is dense.
    pub fn dense(self, joints: usize) -> bool {
        let limit = if self.was { u64::from(self.budget) * 3 / 4 } else { u64::from(self.budget) };
        joints as u64 > limit
    }
}

/// An editing session's frame on show and the scene built from it (`styk_edit::ShownScene`), for the views it was made
/// against. Used only while those are the generation's; the serial is its identity in a frame's key.
#[derive(Clone)]
pub struct Shown {
    pub serial: u64,
    pub prepared: Arc<styk_eval::eval::Prepared>,
    pub frame: Arc<styk_eval::eval::Frame>,
    pub scene: Arc<Scene>,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shown").field("serial", &self.serial).finish()
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hidden_uids: Vec::new(),
            effects: true,
            camera: true,
            clip_to_canvas: true,
            background: None,
            translations: Vec::new(),
            onions: Vec::new(),
            shown: None,
            handles: None,
        }
    }
}

/// One worker's reuse state. The owner bounds retained derived bytes and retires
/// this state after sustained idleness or document close. Parallel object maps
/// still run through styk-eval's existing native parallel path.
#[derive(Default)]
pub struct FrameBuilder {
    lineage: u64,
    memory: BuildMemory,
    scene: Option<Scene>,
    encoded: EncodeMemory,
    handles: Option<Arc<styk_eval::picking::Handles>>,
}

impl FrameBuilder {
    /// Derived reuse buffers, using the geometry and encoder owners' accounting.
    /// Shared authored resources stay in the document's lifetime, not this budget.
    pub fn retained_bytes(&self) -> usize {
        self.memory.retained_bytes().saturating_add(self.scene.as_ref().map_or(0, |s| s.retained_bytes))
            .saturating_add(self.encoded.retained_bytes_checked().unwrap_or(usize::MAX))
    }

    /// The handles made with the last frame [`FrameBuilder::prepare`] returned, when its options asked for them.
    pub fn take_handles(&mut self) -> Option<Arc<styk_eval::picking::Handles>> {
        self.handles.take()
    }

    pub fn release_over(&mut self, bytes: usize) {
        if self.retained_bytes() > bytes { *self = Self::default(); }
    }

    pub fn prepare(
        &mut self,
        generation: &Generation,
        tick: f64,
        options: &Options,
        clock: impl Fn() -> f64,
        cancelled: impl Fn() -> bool,
    ) -> Option<FrameData> {
        self.prepare_inner(generation, tick, options, &clock, &cancelled, true, None)
    }

    /// A frame made from nothing kept, but for the buffers of a scene a frame before it left on this thread (`spares`): its scene is built
    /// in them ([`styk_eval::geometry::build_reusing`], the same scene) and gives them back once its list is made.
    pub(crate) fn prepare_fresh(
        generation: &Generation,
        tick: f64,
        options: &Options,
        clock: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
        mut spares: Option<&mut SceneSpares>,
    ) -> FrameData {
        // The existing synchronous worker entry is never cancelled.
        let mut builder = Self::default();
        let data = builder
            .prepare_inner(generation, tick, options, &|| clock(), &|| false, false, spares.as_deref_mut())
            .expect("uncancelled preparation");
        if let (Some(spares), Some(scene)) = (spares, builder.scene.take()) {
            spares.recycle(scene);
        }
        data
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_inner(
        &mut self,
        generation: &Generation,
        tick: f64,
        options: &Options,
        clock: &impl Fn() -> f64,
        cancelled: &impl Fn() -> bool,
        reuse: bool,
        spares: Option<&mut SceneSpares>,
    ) -> Option<FrameData> {
        if cancelled() {
            return None;
        }
        let started = clock();
        if self.lineage != generation.lineage {
            *self = Self {
                lineage: generation.lineage,
                ..Self::default()
            };
        }
        let prepared = &generation.prepared;
        let doc = &prepared.doc;
        // A session's frame on show, typed and built, is drawn as it is: only what its gesture moved was built again.
        let shown = options.shown.as_ref().filter(|shown| Arc::ptr_eq(&shown.prepared, prepared));
        // A live gesture has a prepared scene of its own. Bypassing that scene loses
        // the preview, and a direct encoder cannot build an editable handle overlay.
        let direct_allowed = !reuse
            && shown.is_none()
            && options.handles.is_none()
            && options.onions.is_empty()
            && options.translations.is_empty()
            && (!options.effects || generation.anchors.is_none());
        // Direct evaluation-to-drawlist fast path for plain 2D playback/seek frames: skips allocating
        // intermediate Frame/Scene/ObjectOut buffers and runs culling inline.
        if direct_allowed
            && let Some(direct) = styk_eval::drawlist::try_encode_prepared_direct(
                prepared,
                &generation.assets,
                tick,
                &options.hidden_uids,
                options.background,
                options.effects,
                options.clip_to_canvas,
            )
        {
            return Some(FrameData {
                generation: generation.id,
                tick,
                list: Arc::new(direct.list),
                camera: direct.camera,
                background: direct.background,
                ms: (clock() - started) as f32,
            });
        }
        let evaluated;
        let frame: &styk_eval::eval::Frame = match shown {
            Some(shown) => &shown.frame,
            None => {
                evaluated = prepared.evaluate(tick);
                &evaluated
            }
        };
        if cancelled() {
            return None;
        }
        if direct_allowed
            && (!options.camera || frame.parallax.is_none())
            && let Some(list) = styk_eval::drawlist::try_encode_frame_direct(
                doc,
                &generation.assets,
                frame,
                &options.hidden_uids,
                options.background,
                options.effects,
                options.clip_to_canvas,
            )
        {
            return Some(FrameData {
                generation: generation.id,
                tick,
                list: Arc::new(list),
                camera: frame.camera,
                background: (frame.background, frame.background_b, frame.background_mix),
                ms: (clock() - started) as f32,
            });
        }
        if shown.is_some() {
        } else if reuse {
            match &self.scene {
                Some(previous) => {
                    if let Some(scene) =
                        build_remembering_plain_over(doc, &frame, &mut self.memory, previous)
                    {
                        self.scene = Some(scene);
                    }
                }
                None => self.scene = Some(build_remembering_plain(doc, &frame, &mut self.memory)),
            }
        } else {
            self.scene = Some(match spares {
                Some(spares) => build_reusing(doc, &frame, spares),
                None => build(doc, &frame),
            });
        }
        let scene: &Scene = match shown {
            Some(shown) => &shown.scene,
            None => self.scene.as_ref()?,
        };
        if cancelled() {
            return None;
        }
        let hidden = crate::frames::hidden_slots(generation, &frame, &options.hidden_uids);
        self.handles = options.handles.as_ref().and_then(|request| {
            use std::collections::HashSet;
            // The same figures the stage's pick leaves out (`styk_core::tools`): hidden layers, locked layers, layers
            // outside the focus.
            let mut hidden: HashSet<u32> = options.hidden_uids.iter().copied().collect();
            let mut locked: HashSet<u32> = HashSet::new();
            if let Some(layers) = &doc.layers {
                for object in &frame.objects {
                    let layer = layers.layer_of(object.uid);
                    if layers.hidden.iter().any(|id| id == layer) {
                        hidden.insert(object.uid);
                    }
                    if request.locked_layers.iter().any(|id| id == layer) || request.focus_layers.as_ref().is_some_and(|focus| !focus.iter().any(|id| id == layer)) {
                        locked.insert(object.uid);
                    }
                }
            }
            if let Some(only) = request.only_uid {
                hidden.extend(frame.objects.iter().map(|object| object.uid).filter(|uid| *uid != only));
            }
            let selected: HashSet<u32> = request.selected_uids.iter().copied().collect();
            // In a dense frame the figures not selected show their origin only, as with Show unselected off.
            let dense = request.show_unselected
                && request.dense.is_some_and(|rule| rule.dense(styk_eval::picking::joint_count(scene, frame, Some(&hidden), Some(&locked))));
            let handle_options = styk_eval::picking::HandleOptions {
                selected_uid: request.selected_uid,
                selected_uids: Some(&selected),
                selected_joint: request.selected_joint,
                hidden_uids: Some(&hidden),
                locked_uids: Some(&locked),
                show_unselected: request.show_unselected && !dense,
                builder: request.builder,
                show_static: request.show_static,
                auto_size: request.auto_size,
                min_diameter: f64::from(request.min_diameter),
                max_diameter: f64::from(request.max_diameter),
                ..Default::default()
            };
            let mut handles = styk_eval::picking::handles(scene, frame, &handle_options).ok()?;
            handles.dense = dense;
            // A figure drawn moved by a drag carries its handles with it.
            for handle in &mut handles.handles {
                if let Some((_, offset)) = options.translations.iter().find(|(uid, _)| *uid == handle.uid) {
                    handle.point = [handle.point[0] + offset[0], handle.point[1] + offset[1]];
                }
            }
            Some(Arc::new(handles))
        });
        let moved: Vec<_> = options
            .translations
            .iter()
            .filter_map(|(uid, offset)| {
                frame
                    .objects
                    .iter()
                    .position(|o| o.uid == *uid)
                    .map(|slot| (slot as u32, *offset))
            })
            .collect();
        let translations = frame
            .parallax
            .as_ref()
            .filter(|_| options.camera)
            .map(|p| p.translations(&moved))
            .unwrap_or_else(|| moved.clone());
        let mut batch = generation
            .anchors
            .as_ref()
            .filter(|_| options.effects)
            .and_then(|anchors| {
                // The sampler uses the engine's function-pointer clock only to enforce
                // a deadline. This worker has none, as in frames::produce.
                let sampler = anchors.sampler(no_deadline_clock, f64::INFINITY);
                styk_eval::vfx::generated::build(
                    prepared,
                    &frame,
                    scene,
                    Some(tick),
                    Some(&sampler),
                    1.0,
                )
            });
        if let Some(batch) = batch.as_mut().filter(|_| {
            !options.translations.is_empty()
                || (options.camera && frame.parallax.is_some() && doc.layers.is_some())
        }) {
            batch.offset(|uid| {
                let depth = frame
                    .parallax
                    .as_ref()
                    .filter(|_| options.camera)
                    .zip(doc.layers.as_deref())
                    .map_or([0.0; 2], |(parallax, layers)| parallax.of_uid(layers, uid));
                Some(
                    match options.translations.iter().find(|(id, _)| *id == uid) {
                        Some((_, offset)) => [depth[0] + offset[0], depth[1] + offset[1]],
                        None => depth,
                    },
                )
            });
        }
        // The noise materials its particles sample: an export makes any that are not made yet here (on its worker). A frame
        // for the screen does not wait for them: until the workers have made them (queued when the document was published)
        // it draws soft stand-ins and says so, and prepared frames are made again when the last is ready
        // (`Engine::materials_ready`), so playback never stops for them.
        if !options.clip_to_canvas && batch.as_ref().is_some_and(|b| b.draws.iter().any(|d| d.material >= 0)) {
            styk_eval::vfx::generated::atlas::prepare();
        }
        if cancelled() {
            return None;
        }
        let mut ghosts = Vec::new();
        if !options.camera {
            for onion in &options.onions {
                if cancelled() {
                    return None;
                }
                let mut ghost = prepared.evaluate(onion.tick);
                ghost.vfx = None;
                let mut hidden =
                    crate::frames::hidden_slots(generation, &ghost, &options.hidden_uids);
                if !onion.hidden_uids.is_empty() {
                    hidden.resize(ghost.objects.len(), false);
                    for (slot, object) in ghost.objects.iter().enumerate() {
                        hidden[slot] |= onion.hidden_uids.contains(&object.uid);
                    }
                }
                let scene = build(doc, &ghost);
                ghosts.push((ghost, scene, hidden));
            }
        }
        let places: Vec<_> = ghosts
            .iter()
            .zip(&options.onions)
            .map(|((frame, scene, hidden), onion)| GhostPlace {
                frame,
                scene,
                hidden,
                show_on_top: onion.on_top,
            })
            .collect();
        let order =
            (!places.is_empty()).then(|| compose(doc.layers.as_deref(), &frame, scene, &places));
        let ghosts: Vec<_> = ghosts
            .iter()
            .zip(&options.onions)
            .map(|((_, scene, hidden), onion)| Ghost {
                scene,
                hidden,
                opacity: onion.opacity,
                tint: onion.tint,
            })
            .collect();
        let overrides = Overrides {
            hidden: &hidden,
            translations: &translations,
            background: options.background,
            bypass_effects: !options.effects,
            generators: batch.as_ref(),
            ..Default::default()
        };
        let mut list = if reuse {
            encode_composed_remembering(
                doc,
                &generation.assets,
                scene,
                &overrides,
                &ghosts,
                order.as_deref(),
                &mut self.encoded,
            )
        } else {
            encode_composed(
                doc,
                &generation.assets,
                scene,
                &overrides,
                &ghosts,
                order.as_deref(),
            )
        };
        if options.clip_to_canvas {
            styk_eval::drawlist::cull_outside(&mut list, doc, scene.camera.as_ref());
        }
        if cancelled() {
            return None;
        }
        Some(FrameData {
            generation: generation.id,
            tick,
            list: Arc::new(list),
            camera: scene.camera,
            background: scene.background,
            ms: (clock() - started) as f32,
        })
    }
}

fn no_deadline_clock() -> f64 {
    0.0
}
