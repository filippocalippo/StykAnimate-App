//! The in-process navigation/input seam used by the widget and automation.
#[cfg(feature = "engine")]
use super::Host;
#[cfg(feature = "engine")]
use crate::frames;
use styk_services::input::{Modifiers, PenSample};
#[cfg(feature = "engine")]
use styk_services::input::{InputEvent, Phase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Move,
    Up,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub id: u32,
    pub phase: PointerPhase,
    /// Logical stage coordinates, matching styk-auto/1 (not screen input).
    pub point: [f64; 2],
    pub button: Button,
    pub modifiers: Modifiers,
    /// What made the event: a mouse, a pen or a finger (its slop, the touch gestures, finger drawing).
    pub kind: PointerKind,
    /// When it happened, in milliseconds on the front end's monotonic clock (Android's `MotionEvent.getEventTime`). Only
    /// differences are read: how quickly fingers lifted for a multi-finger tap.
    pub time: u64,
}

/// What a pointer event came from (the browser's `pointerType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PointerKind {
    #[default]
    Mouse,
    /// A pen's tip or its eraser end.
    Pen,
    Finger,
}

impl PointerKind {
    /// How far a press may travel, in logical pixels, and still be a tap: a tap on a joint selects it and moves nothing
    /// (today's `SLOP` in `pen-input.mjs`: a pen wobbles a few pixels, a fingertip more; a mouse is exact).
    pub const fn slop(self) -> f64 {
        match self {
            PointerKind::Mouse => 0.0,
            PointerKind::Pen => 5.0,
            PointerKind::Finger => 10.0,
        }
    }

    /// How near a press must be to a joint to take it, in logical pixels (at least; a larger handle reaches further).
    /// A mouse and a pen keep today's 8. A fingertip covers far more: half of the 48 dp touch target Android asks for,
    /// so a finger three millimetres off a joint still takes it, and between two joints the nearer one wins.
    pub const fn reach(self) -> f64 {
        match self {
            PointerKind::Mouse | PointerKind::Pen => 8.0,
            PointerKind::Finger => 24.0,
        }
    }

    /// How far beside a segment's line a press still takes its body, in logical pixels (today's 8 for a mouse).
    pub const fn segment_reach(self) -> f64 {
        match self {
            PointerKind::Mouse | PointerKind::Pen => 8.0,
            PointerKind::Finger => 20.0,
        }
    }

    /// The kind of a platform sample's device.
    pub const fn of(tool: styk_services::input::Tool) -> PointerKind {
        match tool {
            styk_services::input::Tool::Pen | styk_services::input::Tool::Eraser => PointerKind::Pen,
            styk_services::input::Tool::Touch => PointerKind::Finger,
            styk_services::input::Tool::Mouse => PointerKind::Mouse,
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Navigation {
    pub pan_tool: bool,
    pub space: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputResult {
    ViewChanged,
    Captured,
    Route(Pointer),
    Cancel(Option<u32>),
}

/// Pen data is never reduced to a mouse event: the original pressure, provenance,
/// timestamps and terminal events reach the Draw workspace's existing input owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StagePen {
    pub original: PenSample,
    pub stage: [f64; 2],
    pub document: [f64; 2],
}

#[cfg(feature = "engine")]
impl Host {
    pub fn pointer(
        &mut self,
        pointer: Pointer,
        navigation: Navigation,
    ) -> Result<InputResult, frames::Error> {
        if !pointer.point.iter().all(|x| x.is_finite()) {
            return Err(frames::Error::InvalidRequest);
        }
        if pointer.phase == PointerPhase::Down {
            self.wheel.cancel();
        }
        if pointer.phase == PointerPhase::Cancel {
            if self.pan_gesture.is_some_and(|g| g.0 == pointer.id) {
                self.pan_gesture = None;
            }
            return Ok(InputResult::Cancel(Some(pointer.id)));
        }
        if pointer.phase == PointerPhase::Down
            && self.pan_gesture.is_none()
            && (pointer.button == Button::Middle || navigation.space || navigation.pan_tool)
        {
            self.pan_gesture = Some((pointer.id, pointer.point, self.view.pan));
            return Ok(InputResult::Captured);
        }
        if let Some((id, start, pan)) = self.pan_gesture
            && id == pointer.id
        {
            if pointer.phase == PointerPhase::Move {
                let mut view = self.view;
                view.pan = [
                    pan[0] + pointer.point[0] - start[0],
                    pan[1] + pointer.point[1] - start[1],
                ];
                self.set_view(view)?;
                return Ok(InputResult::ViewChanged);
            }
            if pointer.phase == PointerPhase::Up {
                self.pan_gesture = None;
            }
            return Ok(InputResult::Captured);
        }
        Ok(InputResult::Route(pointer))
    }

    /// The window lost focus: a captured pan drag ends where it stands (the view keeps what it had).
    pub fn cancel_gestures(&mut self) {
        self.pan_gesture = None;
    }

    pub fn pen_sample(
        &self,
        sample: PenSample,
        camera: Option<&crate::engine::doc::Camera>,
    ) -> StagePen {
        let window = [sample.x / self.viewport.dpr, sample.y / self.viewport.dpr];
        let stage = self.viewport.window_to_stage(window);
        StagePen {
            original: sample,
            stage,
            document: self.view.stage_to_document(stage, self.canvas, camera),
        }
    }

    /// An automation pen sample already in logical stage coordinates takes the
    /// same physical-window route as the platform's fake and real input sources.
    pub fn automation_pen(&self, mut sample: PenSample) -> InputEvent {
        let window = self.viewport.stage_to_window([sample.x, sample.y]);
        sample.x = window[0] * self.viewport.dpr;
        sample.y = window[1] * self.viewport.dpr;
        InputEvent::Sample(sample)
    }

    pub fn pen_navigation(
        &mut self,
        event: InputEvent,
        navigation: Navigation,
    ) -> Result<InputResult, frames::Error> {
        match event {
            InputEvent::Sample(sample) => {
                let point = self.pen_sample(sample, None).stage;
                self.pointer(
                    Pointer {
                        id: sample.pointer,
                        phase: match sample.phase {
                            Phase::Down => PointerPhase::Down,
                            Phase::Hover | Phase::Move => PointerPhase::Move,
                            Phase::Up => PointerPhase::Up,
                        },
                        point,
                        button: Button::Left,
                        modifiers: sample.modifiers,
                        kind: PointerKind::of(sample.tool),
                        time: sample.time_ns / 1_000_000,
                    },
                    navigation,
                )
            }
            InputEvent::Interrupted { pointer, .. } => {
                if self.pan_gesture.is_some_and(|g| g.0 == pointer) {
                    self.pan_gesture = None;
                }
                Ok(InputResult::Cancel(Some(pointer)))
            }
            InputEvent::Overflowed { .. } => {
                self.pan_gesture = None;
                Ok(InputResult::Cancel(None))
            }
        }
    }
}
