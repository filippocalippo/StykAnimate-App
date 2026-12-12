//! The frame on show as the engine builds it, once for every reader (docs/engine/evaluation.md, "The interface's frame").
//!
//! The interface's geometry, the commands that read where a joint is and the stage that draws the frame all need the typed
//! frame of the record on show and the scene built from it. A [`ShownScene`] is that pair, kept for as long as the record
//! and the document's views are what it was made from, and built from the one before it: an object whose inputs did not
//! change is not built again ([`BuildMemory`]), so a gesture that moves one figure builds that figure and what hangs from
//! it, however many figures the frame has.

use std::sync::Arc;

use styk_doc::Value;
use styk_eval::eval::{Frame, Prepared};
use styk_eval::geometry::{BuildMemory, Scene};

use crate::{EditError, Editor};

/// Which effects the frame carries: a frame of a document with effects is two scenes, a frame of one without is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    /// The effects the editor composed into the record (clips included): what the interface reads.
    Composed,
    /// The effects of the document sampled at the frame's tick, as a prepared frame's are: what the stage draws.
    Sampled,
}

/// The frame on show, typed, and the scene built from it.
pub struct ShownScene {
    /// The views of the document the frame was converted against.
    pub prepared: Arc<Prepared>,
    /// The record the frame was made from.
    pub record: Value,
    /// The playhead it was made at: the time the stage samples the effect clips and the camera's motion at.
    pub tick: f64,
    pub frame: Arc<Frame>,
    pub scene: Arc<Scene>,
    /// The time the effect clips are read at (`_vfxTimelineTick`, when the record carries it) and the playhead on the camera-motion clips
    /// (when the document has any).
    pub times: (Option<f64>, Option<f64>),
    /// The build ([`BuildMemory::serial`]) that made the scene, and for each object the build that made its geometry: an object
    /// whose number is above that of a read has changed since the read.
    pub serial: u64,
    pub built_in: Vec<u64>,
    /// The draft of a block gesture in progress, drawn in place of the world it stands for ([`ShownScene::block_world`]).
    pub blocks: Option<crate::BlockOverlay>,
    /// Cached `app_bounds` across all slots, populated lazily on full geometry reads so
    /// subsequent `geometryGroups` upgrades do not recompute bounds over the entire scene.
    pub bounds_cache: std::sync::OnceLock<Vec<Option<[f64; 4]>>>,
    flavor: Flavor,
    /// The document has no effects to change it: both flavors of the frame are this one.
    plain: bool,
}

impl ShownScene {
    /// The cells the stage draws for the world `id` in place of the ones the document stores: the draft of a block gesture in progress
    /// over the world on show, else `None` (draw the stored world). What `Overrides::block_worlds` of the encoder is filled from.
    pub fn block_world(&self, id: &str) -> Option<&styk_blocks::World> {
        self.blocks.as_ref().filter(|overlay| &*overlay.world == id).map(|overlay| &*overlay.cells)
    }

    /// Every world drawn in place of the stored one, by id, as the encoder's `Overrides::block_worlds` lists them: the stage that shows this
    /// frame keeps them (`Stage::block_worlds`) and lends them to each draw.
    pub fn block_worlds(&self) -> impl Iterator<Item = (&str, &styk_blocks::World)> {
        self.blocks.iter().map(|overlay| (&*overlay.world, &*overlay.cells))
    }

    /// This frame and scene with the block gesture's draft `blocks` (nothing is built again: only the draft changed).
    fn with_blocks(&self, blocks: Option<crate::BlockOverlay>) -> ShownScene {
        ShownScene {
            prepared: self.prepared.clone(),
            record: self.record.clone(),
            tick: self.tick,
            frame: self.frame.clone(),
            scene: self.scene.clone(),
            times: self.times,
            serial: self.serial,
            built_in: self.built_in.clone(),
            blocks,
            bounds_cache: std::sync::OnceLock::new(),
            flavor: self.flavor,
            plain: self.plain,
        }
    }
}

/// Whether two drafts are the same draft (both none, or the same cells for the same world).
fn same_blocks(a: Option<&crate::BlockOverlay>, b: Option<&crate::BlockOverlay>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.world == b.world && Arc::ptr_eq(&a.cells, &b.cells),
        _ => false,
    }
}

/// What the editor keeps of its shown frames: the memory their builds share and the last of each flavor.
#[derive(Clone, Default)]
pub(crate) struct Scenes {
    memory: BuildMemory,
    held: [Option<Arc<ShownScene>>; 2],
}

impl Scenes {
    /// The frame held last, of either flavor.
    fn latest(&self) -> Option<Arc<ShownScene>> {
        self.held.iter().flatten().next().cloned()
    }

    /// The held frame of `flavor` made of `source` against `prepared`, if there is one.
    fn find(&self, source: &Value, tick: f64, prepared: &Arc<Prepared>, flavor: Flavor) -> Option<Arc<ShownScene>> {
        self.held.iter().flatten().find(|held| {
            (held.flavor == flavor || held.plain) && held.record.same_node(source) && Arc::ptr_eq(&held.prepared, prepared) && held.tick.to_bits() == tick.to_bits()
        }).cloned()
    }
}

impl Editor {
    /// The frame on show stays on show: the scenes kept to build the next frame over are let go of ([`BuildMemory::rest`]).
    pub fn rest(&self) {
        for cache in self.shown.borrow_mut().iter_mut() {
            cache.scenes.memory.rest();
        }
    }

    /// The frame on show (the motion-path edit's display with `motion`; `None` where it shows nothing), typed and built, in the
    /// effects of `flavor`.
    pub fn shown_scene(&self, motion: bool, flavor: Flavor) -> Result<Option<Arc<ShownScene>>, EditError> {
        let source = if motion {
            match self.motion_display_frame_worker()? {
                Some(record) => record,
                None => return Ok(None),
            }
        } else {
            self.shown_frame()?
        };
        let prepared = self.prepared()?;
        let blocks = self.block_overlay();
        let held = self.shown.borrow()[usize::from(motion)].scenes.find(&source, self.tick, &prepared, flavor);
        if let Some(held) = held {
            if same_blocks(held.blocks.as_ref(), blocks.as_ref()) {
                return Ok(Some(held));
            }
            // Only a block gesture's draft changed: the frame and its scene are the ones held.
            let shown = Arc::new(held.with_blocks(blocks));
            let mut caches = self.shown.borrow_mut();
            let scenes = &mut caches[usize::from(motion)].scenes;
            if shown.plain {
                scenes.held = [None, None];
            }
            scenes.held[usize::from(flavor == Flavor::Sampled)] = Some(shown.clone());
            return Ok(Some(shown));
        }
        let convert = crate::prof::scope("shown::convert");
        let mut frame = self.eval.borrow_mut().edit_frame(&source, &prepared).map_err(|error| EditError::Invalid(error.to_string()))?;
        frame.tick = self.tick;
        drop(convert);
        let keep = crate::prof::scope("shown::keep");
        // An object whose record holds the data the held frame's did is that frame's object: what a scene built of it was, it still is.
        let held = self.shown.borrow()[usize::from(motion)].scenes.latest();
        if let Some(held) = held {
            frame.keep_unchanged(&source, &held.frame, &held.record, &held.prepared.doc, &prepared.doc);
        }
        drop(keep);
        // A figure a box figure holds is drawn beside its holder, in front or behind by the part that holds it, as playback and
        // export draw it (`apply_box_holds`; a frame without a figure joined to a box figure is left as it is, after one pass).
        styk_eval::eval::apply_box_holds(&prepared.doc, &mut frame);
        let fields = frame.pose_vfx.is_some() || frame.objects.iter().any(|object| object.vfx.is_some() || object.vfx_connected.is_some());
        let plain = !(fields || prepared.has_vfx);
        if !plain {
            frame.vfx = match flavor {
                Flavor::Composed => styk_eval::vfx::frame::composed(&prepared.doc, &frame),
                Flavor::Sampled => styk_eval::vfx::frame::evaluate(&prepared.doc, &frame),
            };
        }
        let mut caches = self.shown.borrow_mut();
        let scenes = &mut caches[usize::from(motion)].scenes;
        let build = crate::prof::scope("shown::build");
        let scene = styk_eval::geometry::build_remembering_shared(&prepared.doc, &frame, &mut scenes.memory);
        drop(build);
        let moving_camera = self.report.path(&["_styk", "cameraMotion", "clips"]).and_then(Value::array_len).unwrap_or(0) > 0;
        let times = (source.get("_vfxTimelineTick").and_then(Value::as_f64), moving_camera.then_some(self.tick));
        let built_in = (0..frame.objects.len()).map(|slot| scenes.memory.built_in(slot)).collect();
        let shown = Arc::new(ShownScene {
            prepared, record: source, tick: self.tick, frame: Arc::new(frame), scene, times, serial: scenes.memory.serial(), built_in, blocks, bounds_cache: std::sync::OnceLock::new(), flavor, plain,
        });
        // A frame with no effects is both flavors: an older one of the other flavor would only keep its scene from being built over.
        if plain {
            scenes.held = [None, None];
        }
        scenes.held[usize::from(flavor == Flavor::Sampled)] = Some(shown.clone());
        Ok(Some(shown))
    }
}
