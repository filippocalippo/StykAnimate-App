//! The stage under fingers and pens: every rule that changes what the editor does under a finger or a pen
//! (`docs/native/stage.md`, "Touch").
//!
//! The front end recognises what its platform recognises best and sends it as the stage's events: a pinch as `Zoom`
//! and `Pan`, a long press as `ContextMenu`, a double tap as `DoubleClick`. Every finger's own events still arrive as
//! [`Pointer`]s of [`PointerKind::Finger`], and what they mean is decided here:
//!
//! - One finger is the tool, as the mouse's left button; its press edits nothing until it leaves its slop.
//! - A second finger ends what the first began. Lifted together, quickly and still, two fingers undo and three redo
//!   (not while playing, not during a stroke). Otherwise the pair is one gesture whose meaning comes from the first
//!   finger: on a joint the joint keeps following it and its segment stretches ([`Together::Stretch`]); on a figure's
//!   origin or artwork the line between the fingers rotates and scales the figure ([`Together::Twist`]); anywhere else
//!   the front end's pinch moves the view ([`Together::View`]). A finger that taps while the first stays down adds the
//!   figure under it to the selection, or takes it out.
//! - A long press cancels the edit its press began, then opens the menu of what is under it (not in Draw, not while
//!   playing or drafting a polygon).
//! - The modifier dock ([`ModifierDock`]) is the touch interface's right button, Shift, Ctrl and Alt: which buttons a
//!   workspace's tool offers, which are latched or held, and the keys a pen's or a finger's events then carry.
//! - The device ([`Device`]): whether the touch interface is on (the setting against the primary pointer) and the form
//!   factor the front end lays out for.
//!
//! The rules are plain data here; `Core`'s side (`touch_stage`) applies them to the stage, the tools and the history.

use super::input::{Button, Pointer, PointerKind, PointerPhase};
use styk_services::input::Modifiers;

/// The longest a multi-finger tap may take, from the first finger down to the last one up (ms).
pub const MULTI_TAP_MS: u64 = 360;
/// How far a finger of a multi-finger tap may wander (logical px): one and a half fingertip slops.
pub const MULTI_TAP_SLOP: f64 = 15.0;
/// A window whose shorter side is under this many logical px is laid out as a phone.
pub const PHONE_MAX: f32 = 600.0;

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 { (b[0] - a[0]).hypot(b[1] - a[1]) }

/// The pointer id of the click a tap that adds sends Build (no platform pointer has it).
const TAP_POINTER: u32 = u32::MAX - 1;

// ---------------------------------------------------------------------------------------------------------------------
// The device and its form factor

/// What a front end lays out for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// The desktop interface (mouse, trackpad and keyboard): the touch interface is off.
    #[default]
    Desktop,
    Phone,
    Tablet,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Landscape,
    Portrait,
}

/// The form factor and how the device is held (today's `data-form`, `data-orient`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormFactor {
    pub form: Form,
    pub orientation: Orientation,
}

impl FormFactor {
    /// The form factor of a window `width`×`height` in logical px: a shorter side under [`PHONE_MAX`] is a phone, and the
    /// window is on its side when it is at least as wide as it is tall. Without the touch interface it is the desktop.
    pub fn of(width: f32, height: f32, touch: bool) -> FormFactor {
        let (w, h) = (if width.is_finite() { width.max(0.0) } else { 0.0 }, if height.is_finite() { height.max(0.0) } else { 0.0 });
        let orientation = if w >= h { Orientation::Landscape } else { Orientation::Portrait };
        let form = if !touch { Form::Desktop } else if w.min(h) < PHONE_MAX { Form::Phone } else { Form::Tablet };
        FormFactor { form, orientation }
    }
    pub fn touch(self) -> bool { self.form != Form::Desktop }
}

/// What the front end knows of the device and its window (sent again when the window turns or resizes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Device {
    /// The primary pointer is coarse: a phone or a tablet (`(pointer: coarse)`), not a laptop whose screen also takes touch.
    pub coarse: bool,
    /// The window in logical px.
    pub width: f32,
    pub height: f32,
}

/// Whether the touch interface is on: Settings › Interface › Touch interface is On, or Automatic on a coarse primary
/// pointer (today's `resolveTouch`). An unknown value is Automatic.
pub fn touch_interface(setting: &str, coarse: bool) -> bool {
    match setting { "on" => true, "off" => false, _ => coarse }
}

// ---------------------------------------------------------------------------------------------------------------------
// The modifier dock

/// A button of the modifier dock: what the right mouse button and the Shift, Ctrl and Alt keys do during a drag, named
/// for what each does with the tool (today's `MODIFIERS` in `modifier-dock.mjs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modifier {
    /// The right button: bends a joint.
    Bend,
    /// Ctrl: a joint's drag changes its segment's length.
    Stretch,
    /// Shift: a tap adds the figure to the selection.
    Add,
    /// Alt: a joint's drag rotates and scales the whole figure.
    Transform,
    /// R held: drags move the joints' handles.
    Handles,
    /// D held: a 3D part's drag moves it toward or away.
    Depth,
    /// Shift in Draw: a straight line from the last stroke.
    Line,
    /// Alt in Draw: picks a colour from the canvas.
    Pick,
    /// Ctrl in Draw: a drag resizes the brush.
    Size,
    /// Alt in Draw's selection: removes from it.
    Subtract,
    /// Shift in Draw's shapes: snaps the angles to 15°.
    Snap,
}

/// A key a stage drag reads while it is held, which has no mouse or modifier-key equivalent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldKey {
    /// R: `handle-edit-hold`.
    HandleEdit,
    /// D: `depth-hold`.
    Depth,
}

impl Modifier {
    pub const ALL: [Modifier; 11] = [Modifier::Bend, Modifier::Stretch, Modifier::Add, Modifier::Transform, Modifier::Handles,
        Modifier::Depth, Modifier::Line, Modifier::Pick, Modifier::Size, Modifier::Subtract, Modifier::Snap];

    /// Its name in the catalogue.
    pub const fn label(self) -> &'static str {
        match self {
            Modifier::Bend => "modifierDock.bend", Modifier::Stretch => "modifierDock.stretch", Modifier::Add => "modifierDock.add",
            Modifier::Transform => "modifierDock.transform", Modifier::Handles => "modifierDock.handles", Modifier::Depth => "modifierDock.depth",
            Modifier::Line => "modifierDock.line", Modifier::Pick => "modifierDock.pick", Modifier::Size => "modifierDock.size",
            Modifier::Subtract => "modifierDock.subtract", Modifier::Snap => "modifierDock.snap",
        }
    }
    /// What it does, for the button's tooltip and its accessible description.
    pub const fn hint(self) -> &'static str {
        match self {
            Modifier::Bend => "modifierDock.dragAJointToBendItTheRight",
            Modifier::Stretch => "modifierDock.dragAJointToChangeItsLengthCtrl",
            Modifier::Add => "modifierDock.tapFiguresToAddThemToTheSelection",
            Modifier::Transform => "modifierDock.dragAJointToRotateAndScaleThe",
            Modifier::Handles => "modifierDock.dragJointsToMoveTheirHandlesHoldR",
            Modifier::Depth => "modifierDock.dragA3dPartTowardOrAwayFrom",
            Modifier::Line => "modifierDock.aStraightLineFromTheLastStrokeShift",
            Modifier::Pick => "modifierDock.pickAColourFromTheCanvasAlt",
            Modifier::Size => "modifierDock.dragToResizeTheBrushCtrl",
            Modifier::Subtract => "modifierDock.removeFromTheSelectionAlt",
            Modifier::Snap => "modifierDock.snapAnglesTo15Shift",
        }
    }
    /// Its glyph (`styk-design`'s icon names).
    pub const fn icon(self) -> &'static str {
        match self {
            Modifier::Bend => "bend", Modifier::Stretch => "stretch-horizontal", Modifier::Add => "plus", Modifier::Transform => "transform",
            Modifier::Handles => "nodes", Modifier::Depth => "depth", Modifier::Line => "line", Modifier::Pick => "eyedropper",
            Modifier::Size => "maximize", Modifier::Subtract => "minus", Modifier::Snap => "magnet",
        }
    }
    /// The keys it holds on a stage event.
    pub const fn keys(self) -> Modifiers {
        match self {
            Modifier::Stretch | Modifier::Size => Modifiers::CTRL,
            Modifier::Add | Modifier::Line | Modifier::Snap => Modifiers::SHIFT,
            Modifier::Transform | Modifier::Pick | Modifier::Subtract => Modifiers::ALT,
            Modifier::Bend | Modifier::Handles | Modifier::Depth => Modifiers::NONE,
        }
    }
    /// It presses the right button instead of the left.
    pub const fn secondary(self) -> bool { matches!(self, Modifier::Bend) }
    /// The held key it stands for, if it is one.
    pub const fn held(self) -> Option<HeldKey> {
        match self { Modifier::Handles => Some(HeldKey::HandleEdit), Modifier::Depth => Some(HeldKey::Depth), _ => None }
    }
}

/// A workspace's tool, as the dock names it (today's `MODIFIER_SETS` keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockTool {
    /// Animate: Select and pose, the Tweener, Pan.
    Select, Tweener, Pan,
    /// Build's rail.
    BuildSelect, BuildRig, Line, Chain, Circle, Polygon, BuildPan,
    /// Draw's rail.
    Brush, Eraser, Fill, Lasso, Shape, Transform, DrawPan,
}

/// The buttons a tool offers, in order (today's `MODIFIER_SETS`; Pan offers none). `spatial`: the selected figure has
/// 3D parts, which Animate's posing tool can move in depth.
///
/// Bend is today's right-button drag: the core's tools bend with Select and pose ([`bends`]); Build's own tools do not
/// take the right button yet, so [`ModifierDock`] offers Bend only where it does something.
pub fn modifiers_for(tool: DockTool, spatial: bool) -> Vec<Modifier> {
    use Modifier as M;
    let mut names: Vec<Modifier> = match tool {
        DockTool::Select => vec![M::Bend, M::Stretch, M::Add, M::Transform, M::Handles],
        DockTool::Tweener => vec![M::Add],
        DockTool::BuildSelect | DockTool::BuildRig => vec![M::Bend, M::Stretch, M::Add],
        DockTool::Line | DockTool::Chain | DockTool::Circle => vec![M::Bend, M::Add],
        DockTool::Polygon => vec![M::Add],
        DockTool::Brush => vec![M::Line, M::Pick, M::Size],
        DockTool::Eraser => vec![M::Line, M::Size],
        DockTool::Fill => vec![M::Pick],
        DockTool::Lasso => vec![M::Add, M::Subtract],
        DockTool::Shape => vec![M::Snap],
        DockTool::Transform => vec![M::Add],
        DockTool::Pan | DockTool::BuildPan | DockTool::DrawPan => Vec::new(),
    };
    if spatial && tool == DockTool::Select { names.push(M::Depth); }
    names
}

/// Whether a tool's drags read the right button as a bend (Select and pose, in Animate and in Build): the dock offers Bend there.
pub const fn bends(tool: DockTool) -> bool { matches!(tool, DockTool::Select | DockTool::BuildSelect) }

/// How a dock button was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A finger went down on it, at this time (ms): held, it is a one-off for the stage's other fingers.
    Down(u64),
    /// That finger lifted: a quick tap that steered nothing latches the button, or releases its latch.
    Up(u64),
    /// The finger was lost: the hold ends, nothing latches.
    Cancel,
    /// A click without a pointer (the keyboard, assistive technology): latches or releases.
    Toggle,
}

/// Longer than this (ms) and a press of a button is a hold, not a tap that latches it.
pub const LATCH_TAP_MS: u64 = 350;

/// The modifier dock's state: what the tool offers, what is latched and what is held now.
#[derive(Clone, Debug, Default)]
pub struct ModifierDock {
    tool: Option<(DockTool, bool)>,
    offered: Vec<Modifier>,
    latched: Vec<Modifier>,
    /// Buttons held now, with when they went down and whether a stage event was shaped while they were.
    held: Vec<(Modifier, u64, bool)>,
    /// The held keys last applied to the stage's drags.
    applied: Vec<HeldKey>,
}

impl ModifierDock {
    /// Follows the workspace's tool: the offered buttons change, and what was latched ends with its tool.
    pub fn sync(&mut self, tool: DockTool, spatial: bool) {
        if self.tool == Some((tool, spatial)) { return; }
        if self.tool.is_some() { self.latched.clear(); self.held.clear(); }
        self.tool = Some((tool, spatial));
        self.offered = modifiers_for(tool, spatial).into_iter().filter(|m| *m != Modifier::Bend || bends(tool)).collect();
    }
    /// The buttons the tool offers, in order (none: the dock is hidden).
    pub fn offered(&self) -> &[Modifier] { &self.offered }
    /// The buttons on now, latched or held, in the offered order.
    pub fn active(&self) -> Vec<Modifier> {
        self.offered.iter().copied().filter(|m| self.latched.contains(m) || self.held.iter().any(|(h, ..)| h == m)).collect()
    }
    pub fn latched(&self, modifier: Modifier) -> bool { self.latched.contains(&modifier) }
    pub fn held(&self, modifier: Modifier) -> bool { self.held.iter().any(|(m, ..)| *m == modifier) }

    /// A button's press, release, loss or click. A button the tool does not offer does nothing.
    pub fn act(&mut self, modifier: Modifier, press: Press) {
        if !self.offered.contains(&modifier) { return; }
        let toggle = |latched: &mut Vec<Modifier>| if let Some(at) = latched.iter().position(|m| *m == modifier) { latched.remove(at); } else { latched.push(modifier); };
        match press {
            Press::Down(time) => { self.held.retain(|(m, ..)| *m != modifier); self.held.push((modifier, time, false)); }
            Press::Up(time) => {
                let Some(at) = self.held.iter().position(|(m, ..)| *m == modifier) else { return };
                let (_, down, used) = self.held.remove(at);
                if !used && time.saturating_sub(down) < LATCH_TAP_MS { toggle(&mut self.latched); }
            }
            Press::Cancel => self.held.retain(|(m, ..)| *m != modifier),
            Press::Toggle => toggle(&mut self.latched),
        }
    }

    /// Every held button lets go (the window lost focus); latched ones stay.
    pub fn release_held(&mut self) { self.held.clear(); }

    /// A pen's or a finger's stage event as the desktop's handlers expect it while buttons are on: the keys held, and the
    /// right button for a bend. A mouse keeps its own buttons and keys. A button held while the event is shaped is a
    /// one-off: lifting it latches nothing.
    pub fn shape(&mut self, mut pointer: Pointer) -> Pointer {
        if pointer.kind == PointerKind::Mouse { return pointer; }
        let active = self.active();
        if active.is_empty() { return pointer; }
        for (_, _, used) in &mut self.held { *used = true; }
        for modifier in active {
            pointer.modifiers = pointer.modifiers | modifier.keys();
            if modifier.secondary() && pointer.button == Button::Left { pointer.button = Button::Right; }
        }
        pointer
    }

    /// The held keys that went on or off since the last call, for the stage's drags (R and D held, today's `setHeld`).
    pub fn holds_changed(&mut self) -> Vec<(HeldKey, bool)> {
        let now: Vec<HeldKey> = self.active().into_iter().filter_map(Modifier::held).collect();
        let mut changes: Vec<(HeldKey, bool)> = self.applied.iter().filter(|key| !now.contains(key)).map(|key| (*key, false)).collect();
        changes.extend(now.iter().filter(|key| !self.applied.contains(key)).map(|key| (*key, true)));
        self.applied = now;
        changes
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Fingers

/// What a gesture of several fingers is, decided when the second finger lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Together {
    /// The front end's pinch zooms and pans the view; no finger reaches the tools until it lifts.
    View,
    /// The first finger keeps dragging its joint, and the segment stretches to follow it while another finger is down.
    Stretch,
    /// The line between the first two fingers rotates and scales the first finger's figure, about its origin.
    Twist,
    /// A long press opened a menu: the finger is ignored until it lifts.
    Held,
}

/// A finger on the stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finger {
    pub id: u32,
    /// Where it landed and where it is now (logical stage px).
    pub start: [f64; 2],
    pub last: [f64; 2],
    /// When it landed (ms).
    pub time: u64,
}

/// The fingers of one gesture, from the first finger down until the last one lifts (today's `createMultiTap` and the
/// pinch's "the finger still down is ignored until it lifts").
#[derive(Clone, Debug, Default)]
pub struct Fingers {
    down: Vec<Finger>,
    start: u64,
    most: usize,
    wandered: bool,
    together: Option<Together>,
    /// Where the first two fingers were when the second landed: a twist turns from there.
    pair: Option<[[f64; 2]; 2]>,
    /// A tap of another finger while the first stays down, until it is known not to be part of a multi-finger tap.
    tap: Option<[f64; 2]>,
}

/// What a finger's lift came to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lift {
    /// The finger was the first of its gesture.
    pub first: bool,
    /// It was the last finger: a two- or three-finger tap (its count), or 0.
    pub taps: usize,
    /// A tap that adds the figure under it to the selection, due now.
    pub add: Option<[f64; 2]>,
}

impl Fingers {
    /// A finger landed. Returns how many are down now.
    pub fn down(&mut self, pointer: &Pointer) -> usize {
        if self.down.is_empty() { *self = Fingers { start: pointer.time, ..Fingers::default() }; }
        self.down.retain(|finger| finger.id != pointer.id);
        self.down.push(Finger { id: pointer.id, start: pointer.point, last: pointer.point, time: pointer.time });
        self.most = self.most.max(self.down.len());
        self.down.len()
    }

    /// A finger moved; `None` for a finger this gesture does not know.
    pub fn moved(&mut self, pointer: &Pointer) -> Option<Finger> {
        let finger = self.down.iter_mut().find(|finger| finger.id == pointer.id)?;
        finger.last = pointer.point;
        if distance(finger.start, finger.last) > MULTI_TAP_SLOP { self.wandered = true; }
        Some(*finger)
    }

    /// A finger lifted at `time`; `None` for a finger this gesture does not know.
    pub fn up(&mut self, pointer: &Pointer) -> Option<Lift> {
        let at = self.down.iter().position(|finger| finger.id == pointer.id)?;
        let mut finger = self.down.remove(at);
        finger.last = pointer.point;
        if distance(finger.start, finger.last) > MULTI_TAP_SLOP { self.wandered = true; }
        let mut lift = Lift { first: at == 0, ..Lift::default() };
        let quick = pointer.time.saturating_sub(self.start) <= MULTI_TAP_MS;
        // Another finger's quick, still tap while the first stays down adds what is under it (once it cannot be a
        // multi-finger tap any more).
        if at > 0 && !self.down.is_empty() && distance(finger.start, finger.last) < PointerKind::Finger.slop()
            && pointer.time.saturating_sub(finger.time) <= MULTI_TAP_MS {
            if quick && self.tap.is_none() { self.tap = Some(finger.last); } else { lift.add = self.take_tap().or(Some(finger.last)); }
        }
        if self.down.is_empty() {
            lift.taps = if quick && !self.wandered && (2..=3).contains(&self.most) { self.most } else { 0 };
            let pending = self.tap.take();
            if lift.taps == 0 { lift.add = lift.add.or(pending); }
        }
        Some(lift)
    }


    /// The tap waiting to be added, now that the gesture cannot be a multi-finger tap (time passed, a finger moved or
    /// another landed). It ends the gesture's chance of being a multi-finger tap.
    pub fn take_tap(&mut self) -> Option<[f64; 2]> {
        let tap = self.tap.take();
        if tap.is_some() { self.wandered = true; }
        tap
    }

    /// The tap waiting to be added, if the gesture's multi-finger window has passed at `time`.
    pub fn due_tap(&mut self, time: u64) -> Option<[f64; 2]> {
        if time.saturating_sub(self.start) > MULTI_TAP_MS { self.take_tap() } else { None }
    }

    /// A finger was cancelled: it leaves the gesture, which is no tap any more.
    pub fn cancel(&mut self, id: u32) -> bool {
        let known = self.down.iter().any(|finger| finger.id == id);
        self.down.retain(|finger| finger.id != id);
        self.wandered = true;
        self.tap = None;
        known
    }

    pub fn count(&self) -> usize { self.down.len() }
    pub fn first(&self) -> Option<Finger> { self.down.first().copied() }
    pub fn second(&self) -> Option<Finger> { self.down.get(1).copied() }
    pub fn is_first(&self, id: u32) -> bool { self.down.first().is_some_and(|finger| finger.id == id) }
    pub fn together(&self) -> Option<Together> { self.together }

    /// The meaning of the fingers together, from the second finger on (with the first two fingers' places then).
    pub fn set_together(&mut self, together: Together) {
        self.together = Some(together);
        if let (Some(a), Some(b)) = (self.first(), self.second()) { self.pair = Some([a.last, b.start]); }
    }

    /// Where the first two fingers were when the pair formed, and where they are now; `moved` once either left its slop.
    pub fn pair(&self) -> Option<([[f64; 2]; 2], [[f64; 2]; 2], bool)> {
        let (start, a, b) = (self.pair?, self.first()?, self.second()?);
        let moved = distance(start[0], a.last) >= PointerKind::Finger.slop() || distance(start[1], b.last) >= PointerKind::Finger.slop();
        Some((start, [a.last, b.last], moved))
    }

    /// The fingers steer an edit: the front end's pinch does not move the view meanwhile.
    pub fn steering(&self) -> bool { matches!(self.together, Some(Together::Stretch | Together::Twist)) && !self.down.is_empty() }
}

/// Everything touch the core keeps: the device, the fingers, the dock and whether a pen has been used.
#[derive(Clone, Debug, Default)]
pub struct Touch {
    device: Option<Device>,
    pub(crate) fingers: Fingers,
    pub(crate) dock: ModifierDock,
    /// A pen has drawn or posed in this session: from then on a finger pans in Draw (Draw with a finger: Until a pen is
    /// used).
    pub(crate) pen_seen: bool,
    /// The finger whose press began Draw's stroke in progress: a second finger takes that stroke back (never a pen's).
    pub(crate) finger_stroke: Option<u32>,
    /// Whether the selected figure has 3D parts, for the document's revision and selection it was read for.
    pub(crate) spatial: Option<((crate::identity::DocumentId, u64, Option<u32>), bool)>,
    /// What applies to the last thing a long press (or a right press) landed on (`crate::actions`).
    pub(crate) actions: Option<crate::actions::Actions>,
}

impl Touch {
    pub fn set_device(&mut self, device: Device) { self.device = Some(device); }
    pub fn device(&self) -> Option<Device> { self.device }
    /// Whether the touch interface is on, for this value of Settings › Interface › Touch interface.
    pub fn active(&self, setting: &str) -> bool { touch_interface(setting, self.device.is_some_and(|device| device.coarse)) }
    /// The form factor to lay out for, for this value of the setting.
    pub fn form(&self, setting: &str) -> FormFactor {
        let device = self.device.unwrap_or_default();
        FormFactor::of(device.width, device.height, self.active(setting))
    }
    /// The modifier dock: its buttons and what is on.
    pub fn dock(&self) -> &ModifierDock { &self.dock }
    pub fn fingers(&self) -> &Fingers { &self.fingers }
    pub fn pen_seen(&self) -> bool { self.pen_seen }
}

/// Whether a finger draws in Draw (Settings › Interface › Draw with a finger: `auto` until a pen is used, `always`,
/// `never`). Until a pen is used draws only in the touch interface; elsewhere a finger pans, as today.
pub fn finger_draws(setting: &str, touch: bool, pen_seen: bool) -> bool {
    match setting { "always" => true, "never" => false, _ => touch && !pen_seen }
}

// ---------------------------------------------------------------------------------------------------------------------
// The core's side

#[cfg(feature = "engine")]
mod core_side {
    use super::*;
    use crate::app::Core;
    use crate::commands::{Command, CommandId, Effect};
    use crate::settings::SettingId;
    use crate::stage::Event;

    impl Core {
        /// The touch state a front end draws: the dock's buttons, the form factor, whether the touch interface is on.
        pub fn touch(&self) -> &Touch { &self.touch }

        /// Settings › Interface › Touch interface and the device's pointer: the touch interface is on.
        pub fn touch_active(&self) -> bool { self.touch.active(self.settings.value(SettingId::TouchInterface).as_str().unwrap_or("auto")) }

        /// The form factor the front end lays out for (the band's and the dock's metrics read it).
        pub fn form_factor(&self) -> FormFactor { self.touch.form(self.settings.value(SettingId::TouchInterface).as_str().unwrap_or("auto")) }

        /// The dock's tool: the workspace's own.
        fn dock_tool(&self) -> DockTool {
            use crate::layout::Workspace;
            if self.builder.active() || self.dock.workspace() == Workspace::Rig {
                use crate::builder::Tool as B;
                return match self.builder.tool() { B::Rig => DockTool::BuildRig, B::Select => DockTool::BuildSelect, B::Line => DockTool::Line,
                    B::Chain => DockTool::Chain, B::Circle => DockTool::Circle, B::Polygon => DockTool::Polygon, B::Hand => DockTool::BuildPan };
            }
            if self.dock.workspace() == Workspace::Draw {
                use crate::drawing::studio::Tool as D;
                return match self.draw.studio().tool() { D::Brush => DockTool::Brush, D::Eraser => DockTool::Eraser, D::Fill => DockTool::Fill,
                    D::Select => DockTool::Lasso, D::Shape => DockTool::Shape, D::Transform => DockTool::Transform, D::Pan => DockTool::DrawPan };
            }
            match self.tool() { crate::stage::Tool::Select => DockTool::Select, crate::stage::Tool::Tweener => DockTool::Tweener, crate::stage::Tool::Hand => DockTool::Pan }
        }

        /// The dock follows the tool, the held keys it stands for reach the stage's drags, and Draw's strokes follow Draw
        /// with a finger (Until a pen is used draws with a finger only in the touch interface).
        fn sync_touch(&mut self) {
            use crate::drawing::stroke_input::FingerDraw;
            let tool = self.dock_tool();
            let spatial = self.selection_spatial();
            self.touch.dock.sync(tool, spatial);
            self.apply_holds();
            let finger = match self.settings.value(SettingId::FingerDraw).as_str() {
                Some("always") => FingerDraw::Always,
                Some("never") => FingerDraw::Never,
                _ if self.touch_active() => FingerDraw::Auto,
                _ => FingerDraw::Never,
            };
            self.draw.set_finger(finger);
        }
        /// Whether the selected figure has 3D parts (today's `segment._stykRig.spatial`, read as the inspector reads it):
        /// Animate's posing tool then offers Depth. Read again only when the document's revision or the selection changed.
        fn selection_spatial(&mut self) -> bool {
            let Some(document) = self.documents.active() else { return false };
            let Ok(view) = document.view() else { return self.touch.spatial.is_some_and(|(_, spatial)| spatial) };
            let key = (document.id(), document.revision(), view.selection.uid);
            if let Some((read, spatial)) = self.touch.spatial && read == key { return spatial; }
            let Some(uid) = view.selection.uid else { self.touch.spatial = Some((key, false)); return false };
            // The selected figure's type comes from the frame on show; until it is evaluated the fact is not known yet.
            let Some(frame) = document.frame_records_ready() else { return false };
            let figure = frame.get("objects").and_then(styk_doc::Value::as_arr).and_then(|objects| objects.iter()
                .find(|object| object.get("unique_id").and_then(styk_doc::Value::as_f64) == Some(f64::from(uid))))
                .and_then(|object| object.get("figure_type_id").and_then(styk_doc::Value::as_f64));
            let spatial = match (figure, document.records()) {
                (Some(figure), Ok(records)) => crate::inspector::contexts::spatial_origin(records, figure as u32),
                _ => false,
            };
            self.touch.spatial = Some((key, spatial));
            spatial
        }

        fn apply_holds(&mut self) {
            for (key, on) in self.touch.dock.holds_changed() {
                let hold = match key { HeldKey::HandleEdit => crate::tools::Hold::HandleEdit, HeldKey::Depth => crate::tools::Hold::Depth };
                if let Some(tools) = &mut self.tools { tools.set_hold(hold, on); }
            }
        }

        /// A stage event, read for what fingers and pens mean before the stage and its tools take it.
        pub(crate) fn touch_stage(&mut self, event: Event) -> Vec<Effect> {
            self.sync_touch();
            match event {
                Event::Device(device) => { self.touch.set_device(device); Vec::new() }
                Event::Modifier { modifier, press } => { self.touch.dock.act(modifier, press); self.apply_holds(); Vec::new() }
                // Two fingers steering a figure: the front end's pinch of the same fingers does not move the view.
                Event::Zoom { .. } | Event::Pan(_) if self.touch.fingers.steering() => Vec::new(),
                // A long press of a lone finger: the edit its press began ends first, so nothing moves; then the menu.
                Event::ContextMenu { .. } if self.touch.fingers.count() == 1 => self.hold(event),
                Event::Pointer(pointer) if pointer.kind == PointerKind::Pen => {
                    if pointer.phase == PointerPhase::Down { self.touch.pen_seen = true; }
                    let pointer = self.touch.dock.shape(pointer);
                    self.stage_event(Event::Pointer(pointer))
                }
                Event::Pointer(pointer) if pointer.kind == PointerKind::Finger => self.finger(pointer),
                // The window lost focus: no finger stays down, a two-finger turn is undone, a held dock button lets go.
                Event::Blur => {
                    let mut effects = self.end_twist(false);
                    self.touch.fingers = Fingers::default();
                    self.touch.dock.release_held();
                    self.apply_holds();
                    effects.extend(self.stage_event(event));
                    effects
                }
                event => self.stage_event(event),
            }
        }

        /// A long press: today's `holdable` (not in Draw, not while playing, not while a polygon is drafted).
        fn hold(&mut self, event: Event) -> Vec<Effect> {
            let holdable = self.dock.workspace() != crate::layout::Workspace::Draw && !self.timeline.playing() && !self.builder.drafting();
            let Some(finger) = self.touch.fingers.first().filter(|_| holdable && self.touch.fingers.together().is_none()) else { return Vec::new() };
            let mut effects = self.cancel_finger(finger);
            self.touch.fingers.set_together(Together::Held);
            effects.extend(self.stage_event(event));
            effects
        }

        /// The edit a finger's press began is undone (the stage's tools, Build's drag, Draw's stroke).
        fn cancel_finger(&mut self, finger: Finger) -> Vec<Effect> {
            if self.painting() && self.touch.finger_stroke.take() == Some(finger.id) && self.draw.discard() { return vec![Effect::RequestFrame]; }
            let cancel = Pointer { id: finger.id, phase: PointerPhase::Cancel, point: finger.last, button: Button::Left, modifiers: Modifiers::NONE, kind: PointerKind::Finger, time: 0 };
            self.stage_event(Event::Pointer(cancel))
        }

        /// One finger's event.
        fn finger(&mut self, pointer: Pointer) -> Vec<Effect> {
            let pointer = self.touch.dock.shape(pointer);
            match pointer.phase {
                PointerPhase::Down => {
                    let mut effects = Vec::new();
                    // A tap waiting for its gesture: another finger landing settles it.
                    if let Some(at) = self.touch.fingers.take_tap() { effects.extend(self.add_at(at)); }
                    let count = self.touch.fingers.down(&pointer);
                    if count == 1 { effects.extend(self.finger_tool(pointer)); return effects; }
                    if count == 2 { effects.extend(self.second_finger()); }
                    effects
                }
                PointerPhase::Move => {
                    let Some(finger) = self.touch.fingers.moved(&pointer) else { return Vec::new() };
                    let mut effects = Vec::new();
                    if self.touch.fingers.is_first(finger.id) && let Some(at) = self.touch.fingers.due_tap(pointer.time) { effects.extend(self.add_at(at)); }
                    match self.touch.fingers.together() {
                        None => effects.extend(self.finger_tool(pointer)),
                        Some(Together::Stretch) if self.touch.fingers.is_first(pointer.id) => effects.extend(self.stage_event(Event::Pointer(pointer))),
                        Some(Together::Twist) => effects.extend(self.twist()),
                        Some(_) => {}
                    }
                    effects
                }
                PointerPhase::Up => {
                    let together = self.touch.fingers.together();
                    let Some(lift) = self.touch.fingers.up(&pointer) else { return Vec::new() };
                    let mut effects = Vec::new();
                    // Two fingers undo and three redo, lifted together: whatever they began is undone first.
                    if lift.taps > 0 {
                        if together == Some(Together::Stretch) && lift.first { effects.extend(self.stage_event(Event::Pointer(Pointer { phase: PointerPhase::Cancel, ..pointer }))); }
                        effects.extend(self.end_twist(false));
                        effects.extend(self.multi_tap(lift.taps));
                        return effects;
                    }
                    match together {
                        None => effects.extend(self.finger_tool(pointer)),
                        // The joint's finger lifted: the stretch is committed, one history entry.
                        Some(Together::Stretch) if lift.first => effects.extend(self.stage_event(Event::Pointer(pointer))),
                        // The other finger lifted: the joint is posed again, without stretching.
                        Some(Together::Stretch) => if self.touch.fingers.count() == 1 && let Some(tools) = &mut self.tools { tools.set_stretch(false); },
                        Some(Together::Twist) if self.touch.fingers.count() < 2 => effects.extend(self.end_twist(true)),
                        Some(_) => {}
                    }
                    if let Some(at) = lift.add { effects.extend(self.add_at(at)); }
                    effects
                }
                PointerPhase::Cancel => {
                    let together = self.touch.fingers.together();
                    let first = self.touch.fingers.is_first(pointer.id);
                    if !self.touch.fingers.cancel(pointer.id) { return Vec::new(); }
                    match together {
                        Some(Together::Twist) => self.end_twist(false),
                        None | Some(Together::Stretch) if first => self.stage_event(Event::Pointer(pointer)),
                        _ => Vec::new(),
                    }
                }
            }
        }

        /// A lone finger is the tool, as the mouse's left button. In Draw a finger that does not draw pans (Draw with a
        /// finger), with the middle button's pan.
        fn finger_tool(&mut self, mut pointer: Pointer) -> Vec<Effect> {
            if pointer.phase == PointerPhase::Down {
                let cycle = self.touch_active() && !self.painting() && !self.builder.active() && !self.timeline.playing()
                    && self.settings.value(SettingId::GestureTapCycle).as_bool() == Some(true);
                if let Some(tools) = &mut self.tools { tools.cycle_taps(cycle); }
            }
            if self.painting() {
                let setting = self.settings.value(SettingId::FingerDraw);
                let draws = finger_draws(setting.as_str().unwrap_or("auto"), self.touch_active(), self.touch.pen_seen);
                if !draws && pointer.button == Button::Left { pointer.button = Button::Middle; }
                if pointer.phase == PointerPhase::Down { self.touch.finger_stroke = (draws && !self.draw.busy()).then_some(pointer.id); }
            }
            self.stage_event(Event::Pointer(pointer))
        }

        /// The second finger landed: what the first finger began ends, or carries on as the pair's gesture.
        fn second_finger(&mut self) -> Vec<Effect> {
            let Some(first) = self.touch.fingers.first() else { return Vec::new() };
            // Draw: the finger's stroke is taken back, and the fingers pinch.
            if self.painting() {
                self.touch.fingers.set_together(Together::View);
                let own = self.touch.finger_stroke.take() == Some(first.id);
                return if own && self.draw.discard() { vec![Effect::RequestFrame] } else { Vec::new() };
            }
            let stage = self.stage();
            let together = match (&mut self.tools, stage.as_deref()) {
                (Some(tools), Some(stage)) if !self.builder.active() => tools.second_finger(&mut self.documents, stage, &mut self.session),
                _ => Together::View,
            };
            self.touch.fingers.set_together(together);
            if together == Together::View { return self.cancel_finger(first); }
            vec![Effect::RequestFrame]
        }

        /// The pair turned or spread: the figure follows (its drag begins once a finger leaves its slop).
        fn twist(&mut self) -> Vec<Effect> {
            let Some((start, now, moved)) = self.touch.fingers.pair() else { return Vec::new() };
            if !moved && !self.tools.as_ref().is_some_and(crate::tools::Tools::twisting) { return Vec::new(); }
            let stage = self.stage();
            let (Some(tools), Some(stage)) = (&mut self.tools, stage) else { return Vec::new() };
            match tools.twist(start, now, &mut self.documents, &stage, &mut self.session) {
                Ok(()) => vec![Effect::RequestFrame],
                Err(message) => {
                    self.touch.fingers.set_together(Together::View);
                    vec![Effect::Notice(crate::commands::Notice { message, severity: crate::commands::Severity::Warning })]
                }
            }
        }

        /// The pair's figure transform ends: committed as one history entry, or undone.
        fn end_twist(&mut self, commit: bool) -> Vec<Effect> {
            let stage = self.stage();
            let Some(tools) = &mut self.tools else { return Vec::new() };
            if !tools.twisting() { return Vec::new(); }
            match tools.end_twist(commit, &mut self.documents, stage.as_deref(), &mut self.session) {
                Ok(()) => vec![Effect::RequestFrame],
                Err(message) => vec![Effect::Notice(crate::commands::Notice { message, severity: crate::commands::Severity::Warning }), Effect::RequestFrame],
            }
        }

        /// A tap that adds the figure under it to the selection, or takes it out (Shift's click, without a key).
        fn add_at(&mut self, at: [f64; 2]) -> Vec<Effect> {
            // In Build the tap is Shift's click there: its tools toggle the part under it into the selection.
            if self.builder.active() {
                let tap = |phase| Pointer { id: TAP_POINTER, phase, point: at, button: Button::Left, modifiers: Modifiers::SHIFT, kind: PointerKind::Finger, time: 0 };
                let mut effects = self.stage_event(Event::Pointer(tap(PointerPhase::Down)));
                effects.extend(self.stage_event(Event::Pointer(tap(PointerPhase::Up))));
                return effects;
            }
            let stage = self.stage();
            let (Some(tools), Some(stage)) = (&mut self.tools, stage) else { return Vec::new() };
            match tools.toggle_at(at, &mut self.documents, &stage, &self.view) {
                Ok(()) => Vec::new(),
                Err(message) => vec![Effect::Notice(crate::commands::Notice { message, severity: crate::commands::Severity::Warning })],
            }
        }

        /// Two fingers undo and three redo: not while playing, not during a stroke (today's guards), and not when
        /// Settings › Gestures turned the taps off.
        fn multi_tap(&mut self, taps: usize) -> Vec<Effect> {
            if self.timeline.playing() || self.draw.busy() || self.settings.value(SettingId::GestureMultiTap).as_bool() == Some(false) { return Vec::new(); }
            self.dispatch(Command::Run(if taps == 2 { CommandId::Undo } else { CommandId::Redo }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finger(id: u32, phase: PointerPhase, point: [f64; 2], time: u64) -> Pointer {
        Pointer { id, phase, point, button: Button::Left, modifiers: Modifiers::NONE, kind: PointerKind::Finger, time }
    }

    #[test]
    fn a_still_finger_may_wander_a_little_and_a_pen_less() {
        assert_eq!(PointerKind::Finger.slop(), 10.0);
        assert_eq!(PointerKind::Pen.slop(), 5.0);
        assert_eq!(PointerKind::Mouse.slop(), 0.0, "a mouse is exact");
        assert_eq!(PointerKind::of(styk_services::input::Tool::Eraser), PointerKind::Pen);
        assert_eq!(PointerKind::of(styk_services::input::Tool::Touch), PointerKind::Finger);
    }

    #[test]
    fn fingers_that_land_and_lift_together_quickly_and_still_are_a_two_or_three_finger_tap() {
        // Today's `createMultiTap` cases (tests/touch-gestures.test.mjs).
        let mut taps = Fingers::default();
        taps.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 0));
        taps.down(&finger(2, PointerPhase::Down, [60.0, 0.0], 20));
        assert_eq!(taps.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 120)).unwrap().taps, 0, "a finger is still down");
        assert_eq!(taps.up(&finger(2, PointerPhase::Up, [60.0, 0.0], 140)).unwrap().taps, 2);

        for (id, x, time) in [(1, 0.0, 1000), (2, 60.0, 1010), (3, 30.0, 1020)] { taps.down(&finger(id, PointerPhase::Down, [x, 0.0], time)); }
        taps.up(&finger(3, PointerPhase::Up, [30.0, 0.0], 1100));
        taps.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 1110));
        assert_eq!(taps.up(&finger(2, PointerPhase::Up, [60.0, 0.0], 1120)).unwrap().taps, 3);

        taps.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 2000));
        taps.down(&finger(2, PointerPhase::Down, [60.0, 0.0], 2010));
        taps.moved(&finger(2, PointerPhase::Move, [120.0, 0.0], 2050));
        taps.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 2100));
        assert_eq!(taps.up(&finger(2, PointerPhase::Up, [120.0, 0.0], 2110)).unwrap().taps, 0, "a pinch is not a tap");

        taps.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 3000));
        taps.down(&finger(2, PointerPhase::Down, [60.0, 0.0], 3010));
        taps.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 3600));
        assert_eq!(taps.up(&finger(2, PointerPhase::Up, [60.0, 0.0], 3610)).unwrap().taps, 0, "a long press with two fingers is not a tap");

        taps.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 4000));
        assert_eq!(taps.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 4050)).unwrap().taps, 0, "one finger is the tools' tap");

        taps.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 5000));
        taps.down(&finger(2, PointerPhase::Down, [60.0, 0.0], 5010));
        assert!(taps.cancel(2));
        assert_eq!(taps.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 5050)).unwrap().taps, 0, "a cancelled finger ends the tap");
    }

    #[test]
    fn a_tap_of_another_finger_while_the_first_stays_down_adds_once_it_cannot_be_an_undo() {
        let mut fingers = Fingers::default();
        fingers.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 0));
        fingers.down(&finger(2, PointerPhase::Down, [80.0, 0.0], 500));
        let lift = fingers.up(&finger(2, PointerPhase::Up, [82.0, 1.0], 560)).unwrap();
        assert_eq!(lift.add, Some([82.0, 1.0]), "past the multi-finger window the tap adds at once");
        fingers.down(&finger(3, PointerPhase::Down, [120.0, 0.0], 700));
        assert_eq!(fingers.up(&finger(3, PointerPhase::Up, [120.0, 0.0], 720)).unwrap().add, Some([120.0, 0.0]), "one touch at a time");
        assert_eq!(fingers.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 900)).unwrap(), Lift { first: true, taps: 0, add: None });

        // Inside the window the tap waits: the first finger lifting quickly makes the pair an undo, not an add.
        fingers.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 1000));
        fingers.down(&finger(2, PointerPhase::Down, [80.0, 0.0], 1020));
        assert_eq!(fingers.up(&finger(2, PointerPhase::Up, [80.0, 0.0], 1080)).unwrap().add, None);
        assert_eq!(fingers.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 1100)).unwrap(), Lift { first: true, taps: 2, add: None });
        // The first finger staying down past the window adds the waiting tap.
        fingers.down(&finger(1, PointerPhase::Down, [0.0, 0.0], 2000));
        fingers.down(&finger(2, PointerPhase::Down, [80.0, 0.0], 2020));
        fingers.up(&finger(2, PointerPhase::Up, [80.0, 0.0], 2080));
        assert_eq!(fingers.due_tap(2200), None);
        assert_eq!(fingers.due_tap(2400), Some([80.0, 0.0]));
        assert_eq!(fingers.up(&finger(1, PointerPhase::Up, [0.0, 0.0], 2410)).unwrap().taps, 0, "the add ended the tap");
    }

    #[test]
    fn each_workspaces_tools_offer_their_own_modifiers_named_for_what_they_do() {
        use Modifier as M;
        // Today's `modifiersFor` (tests/touch-gestures.test.mjs).
        assert_eq!(modifiers_for(DockTool::Select, false), [M::Bend, M::Stretch, M::Add, M::Transform, M::Handles]);
        assert_eq!(modifiers_for(DockTool::Brush, false), [M::Line, M::Pick, M::Size]);
        assert_eq!(modifiers_for(DockTool::Lasso, false), [M::Add, M::Subtract]);
        assert!(modifiers_for(DockTool::Pan, false).is_empty(), "panning needs none");
        assert_eq!(modifiers_for(DockTool::Select, true).last(), Some(&M::Depth), "a figure with 3D parts adds Depth");
        assert!(!modifiers_for(DockTool::Brush, true).contains(&M::Depth));
        let mut dock = ModifierDock::default();
        dock.sync(DockTool::Select, false);
        assert_eq!(dock.offered(), [M::Bend, M::Stretch, M::Add, M::Transform, M::Handles], "Select and pose bends with the right button");
        dock.sync(DockTool::Line, false);
        assert_eq!(dock.offered(), [M::Add], "Build's drawing tools do not bend yet");
        for modifier in M::ALL { assert!(modifier.label().starts_with("modifierDock.") && modifier.hint().starts_with("modifierDock.")); }
    }

    #[test]
    fn a_tap_latches_a_button_a_hold_is_a_one_off_and_the_tool_ends_a_latch() {
        let mut dock = ModifierDock::default();
        dock.sync(DockTool::Select, false);
        dock.act(Modifier::Add, Press::Down(0));
        assert_eq!(dock.active(), [Modifier::Add], "held");
        dock.act(Modifier::Add, Press::Up(100));
        assert!(dock.latched(Modifier::Add), "a quick tap latches");
        dock.act(Modifier::Add, Press::Toggle);
        assert!(dock.active().is_empty(), "a click releases it");
        // Held while a finger works on the stage: a one-off.
        dock.act(Modifier::Stretch, Press::Down(1000));
        let shaped = dock.shape(Pointer { id: 3, phase: PointerPhase::Down, point: [0.0; 2], button: Button::Left, modifiers: Modifiers::NONE, kind: PointerKind::Finger, time: 1010 });
        assert!(shaped.modifiers.contains(Modifiers::CTRL));
        dock.act(Modifier::Stretch, Press::Up(1050));
        assert!(!dock.latched(Modifier::Stretch), "a hold that steered something latches nothing");
        // A mouse keeps its own keys.
        dock.act(Modifier::Transform, Press::Toggle);
        let mouse = dock.shape(Pointer { id: 1, phase: PointerPhase::Down, point: [0.0; 2], button: Button::Left, modifiers: Modifiers::NONE, kind: PointerKind::Mouse, time: 0 });
        assert_eq!(mouse.modifiers, Modifiers::NONE);
        dock.sync(DockTool::Tweener, false);
        assert!(dock.active().is_empty(), "a latched button ends with its tool");
        // A held key without a modifier-key equivalent goes on and off once.
        dock.sync(DockTool::Select, false);
        dock.act(Modifier::Handles, Press::Toggle);
        assert_eq!(dock.holds_changed(), [(HeldKey::HandleEdit, true)]);
        assert!(dock.holds_changed().is_empty());
        dock.act(Modifier::Handles, Press::Toggle);
        assert_eq!(dock.holds_changed(), [(HeldKey::HandleEdit, false)]);
    }

    #[test]
    fn the_touch_interface_and_the_form_factor_follow_the_device_and_the_setting() {
        assert!(touch_interface("auto", true) && !touch_interface("auto", false));
        assert!(touch_interface("on", false) && !touch_interface("off", true));
        assert!(touch_interface("nonsense", true), "an unknown value is Automatic");
        assert_eq!(FormFactor::of(390.0, 844.0, true), FormFactor { form: Form::Phone, orientation: Orientation::Portrait });
        assert_eq!(FormFactor::of(844.0, 390.0, true), FormFactor { form: Form::Phone, orientation: Orientation::Landscape });
        assert_eq!(FormFactor::of(820.0, 1180.0, true).form, Form::Tablet);
        assert_eq!(FormFactor::of(1440.0, 900.0, false).form, Form::Desktop, "without the touch interface it is the desktop");
        assert!(finger_draws("auto", true, false) && !finger_draws("auto", true, true), "until a pen is used");
        assert!(!finger_draws("auto", false, false), "the desktop layout leaves a finger panning");
        assert!(finger_draws("always", false, true) && !finger_draws("never", true, false));
    }
}
