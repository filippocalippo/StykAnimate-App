//! What the colour picker's popover shows: plain data the view draws (`src/color-picker.mjs` `draw`,
//! `renderPalette`, `gridMarkup`, `menuMarkup`). Every value, enabled state and label is decided here; the view
//! formats the messages and lays the parts out.
//!
//! The parts top to bottom, as today: the header (title, eyedropper, close), the Solid/Gradient tabs, the gradient
//! section (type, angle, reverse, rotate, preview, ramp with stops, stops toolbar), the saturation-brightness
//! square, the hue and opacity sliders, the hex and alpha fields, the palette, the error line.

use std::sync::Arc;

use super::palette::View;
use crate::focus::{FocusArea, FocusId, FocusTarget, InputRole, TargetKind};
use crate::i18n::{Label, Msg};
use crate::inspector::paint::{PaintSpec, PaintType};
use crate::overlay::placement::Rect;

/// Where the popover opens from its anchor (`placement`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// Beside the anchor, to its left (today's default).
    #[default]
    Side,
    /// Under the anchor (Draw's colour pair).
    Below,
}

/// The popover's model.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The overlay the popover is on the host's stack.
    pub overlay: u64,
    /// The control that opened it (focus returns to it on close).
    pub anchor: Option<FocusId>,
    /// Its bounds at open: the view places the popover with [`super::place`] from these, the window's size and its
    /// own measured height.
    pub anchor_rect: Option<Rect>,
    pub placement: Placement,
    /// The header's title (`colorPicker.fill` unless the opener names one).
    pub title: Msg,
    /// The eyedropper button, when a stage sampler exists (hidden otherwise, as today).
    pub eyedropper: Option<Eyedropper>,
    /// The Solid/Gradient tabs, when the target takes gradients (`gradients`); hidden otherwise.
    pub tabs: Option<Tabs>,
    /// The gradient section, while the draft is a gradient.
    pub gradient: Option<Gradient>,
    pub sv: Sv,
    /// The hue slider's value, 0 to 360 in steps of 1 (the picker's own hue, kept while saturation is 0).
    pub hue: f64,
    /// The opacity slider and alpha field, when the target takes alpha.
    pub alpha: Option<Alpha>,
    /// The hex field: six upper-case digits without `#` (at most nine characters may be typed).
    pub hex: Arc<str>,
    pub palette: Palette,
    /// The error line (a refused commit, an invalid hex, a failed sample); empty when `None`.
    pub error: Option<Msg>,
}

/// The longest text the hex field takes (`maxlength="9"`).
pub const HEX_MAX_CHARS: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eyedropper {
    /// Armed: the stage's cursor samples (`aria-pressed`).
    pub armed: bool,
    /// A sample is in flight (one at a time).
    pub sampling: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tabs {
    /// Which tab is pressed: the gradient tab while the draft is a gradient.
    pub gradient: bool,
}

/// The saturation-brightness square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sv {
    /// The square's colour: `hsl(hue 100% 50%)`.
    pub hue_color: [u8; 3],
    /// The marker's place: `left = saturation`, `top = 1 - value`, both 0 to 1.
    pub saturation: f64,
    pub value: f64,
    /// `aria-valuenow`: the saturation in whole percent.
    pub saturation_percent: i64,
    /// `aria-valuetext`: `colorPicker.saturationBrightness` with whole percents.
    pub brightness_percent: i64,
}

/// The opacity slider and the alpha field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alpha {
    /// The slider's value, 0 to 100 (opacity x 100, not rounded).
    pub slider: f64,
    /// The alpha field's value: opacity in whole percent.
    pub percent: i64,
    /// The colour the slider fades to (from transparent, over the checkerboard).
    pub color: [u8; 3],
}

/// The gradient section.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// The type select's value; its options are [`PaintType::GRADIENTS`], labelled `colorPicker.<id>`.
    pub kind: PaintType,
    /// The angle field's value (0 to 360 once edited; a file's angle shows as it is).
    pub angle: f64,
    /// The preview canvas (520 x 140, from (120, 70) to (400, 70)) and the ramp: the normalized draft, or the
    /// draft as it is while it does not normalize.
    pub preview: PaintSpec,
    /// The stops in the draft's order (the ramp's buttons, placed at `offset`).
    pub stops: Vec<StopButton>,
    /// The stops toolbar's position field: the selected stop's offset in whole percent.
    pub position: i64,
    /// `+` is enabled below 32 stops.
    pub can_add: bool,
    /// `-` is enabled above 2 stops.
    pub can_remove: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StopButton {
    pub offset: f64,
    pub color: [u8; 3],
    pub selected: bool,
    /// `colorPicker.stop`: the stop's number and its offset in whole percent.
    pub label: Msg,
}

/// The palette strip under the fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// The view tabs: Project (only where the project's colours exist), Recent; each with its pressed state.
    pub views: Vec<ViewTab>,
    /// The `Mine v` button: the personal palette's name in the Mine view, else `colorPicker.mine`.
    pub mine: Label,
    pub mine_pressed: bool,
    /// `aria-expanded`: the palettes menu is open.
    pub menu_open: bool,
    /// The `+` button (hidden while the menu is open or there is nowhere to save).
    pub add: Option<AddButton>,
    pub body: Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewTab {
    pub view: View,
    pub pressed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddButton {
    pub enabled: bool,
    /// Title and accessible name: `drawingView.addTo`, `colorPicker.colorAlreadyInPalette` or
    /// `colorPicker.paletteFull`.
    pub tip: Msg,
}

/// The palette's body: the swatch grid, its empty hint, the palettes menu, a name form or the delete confirmation.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Grid(Grid),
    Empty(Msg),
    Menu(Menu),
    Form(Form),
    Delete(DeleteConfirm),
}

/// The swatch grid: rows of [`super::palette::COLUMNS`].
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// `colorPicker.paletteColors` with the palette's name.
    pub label: Msg,
    /// Project and personal swatches drag to reorder and remove; Recent's do not.
    pub editable: bool,
    pub swatches: Vec<Swatch>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    /// `#rrggbb`, lower case (the event's colour).
    pub color: Arc<str>,
    pub rgb: [u8; 3],
    /// The current colour's swatch (`aria-pressed`).
    pub pressed: bool,
    /// The grid's one tab stop: the current colour's swatch, else the first.
    pub tab_stop: bool,
    /// `colorPicker.use` with the upper-case colour.
    pub label: Msg,
    /// The title: the upper-case colour, with `colorPicker.swatchHint` where editable.
    pub tip: Label,
}

/// The palettes menu (`Mine v`).
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    /// One radio row per personal palette.
    pub rows: Vec<PaletteRow>,
    /// `colorPicker.keepThePalettesYouReuseLikeSkinTones` when there are none.
    pub empty: Option<Msg>,
    /// After a rule: New palette, Save project colours as a palette (when the project has colours); after another
    /// rule, in the Mine view: Add to this project, Rename, Delete.
    pub actions: Vec<MenuAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaletteRow {
    pub id: Arc<str>,
    pub name: Arc<str>,
    /// The first five colours as chips.
    pub chips: Vec<[u8; 3]>,
    pub count: usize,
    /// `aria-checked`: the palette shown in the Mine view.
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuAction {
    pub action: MenuItem,
    pub label: Msg,
    pub disabled: bool,
    /// A rule is drawn before this row.
    pub rule_before: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuItem {
    New,
    CopyProject,
    ToProject,
    Rename,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormKind {
    New,
    CopyProject,
    Rename,
}

/// A palette name form (New, Save project colours, Rename).
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub kind: FormKind,
    pub title: Msg,
    /// The name field's text (the core holds it while typed; at most [`super::palette::NAME_LIMIT`] characters).
    pub value: Arc<str>,
    /// `colorPicker.rename` or `colorPicker.create`.
    pub submit: Msg,
}

/// The delete confirmation (`colorPicker.deleteAndItsColorsThisCanTBe`).
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteConfirm {
    pub text: Msg,
}

/// The focus targets of the popover's controls. They sit above the dock's and developer tools' (`1 << 42`, `1 << 43`).
/// Every list is bounded by the model's own limits (32 stops, 64 swatches, 32 palettes), so no two ids collide.
pub mod ids {
    use crate::focus::FocusId;

    // Above the Library's range, which starts at `1 << 44` and runs past `1 << 44 + 2^32`.
    const BASE: u64 = 1 << 45;
    pub const CLOSE: FocusId = FocusId(BASE);
    pub const EYEDROPPER: FocusId = FocusId(BASE + 1);
    pub const SOLID: FocusId = FocusId(BASE + 2);
    pub const GRADIENT: FocusId = FocusId(BASE + 3);
    pub const KIND: FocusId = FocusId(BASE + 4);
    pub const ANGLE: FocusId = FocusId(BASE + 5);
    pub const REVERSE: FocusId = FocusId(BASE + 6);
    pub const ROTATE: FocusId = FocusId(BASE + 7);
    pub const ADD_STOP: FocusId = FocusId(BASE + 8);
    pub const REMOVE_STOP: FocusId = FocusId(BASE + 9);
    pub const POSITION: FocusId = FocusId(BASE + 10);
    pub const SV: FocusId = FocusId(BASE + 11);
    pub const HUE: FocusId = FocusId(BASE + 12);
    pub const ALPHA: FocusId = FocusId(BASE + 13);
    pub const HEX: FocusId = FocusId(BASE + 14);
    pub const OPACITY: FocusId = FocusId(BASE + 15);
    pub const VIEW_PROJECT: FocusId = FocusId(BASE + 16);
    pub const VIEW_RECENT: FocusId = FocusId(BASE + 17);
    pub const MINE: FocusId = FocusId(BASE + 18);
    pub const ADD_COLOR: FocusId = FocusId(BASE + 19);
    pub const NAME: FocusId = FocusId(BASE + 20);
    pub const FORM_CANCEL: FocusId = FocusId(BASE + 21);
    pub const FORM_SUBMIT: FocusId = FocusId(BASE + 22);
    pub const DELETE_CANCEL: FocusId = FocusId(BASE + 23);
    pub const DELETE_CONFIRM: FocusId = FocusId(BASE + 24);
    /// Menu actions, by [`super::MenuItem`] order.
    pub const fn action(item: super::MenuItem) -> FocusId {
        FocusId(BASE + 32 + item as u64)
    }
    /// A gradient stop's button (at most 32).
    pub const fn stop(index: usize) -> FocusId {
        FocusId(BASE + 64 + (index as u64 & 63))
    }
    /// A palette swatch (at most 64).
    pub const fn swatch(index: usize) -> FocusId {
        FocusId(BASE + 128 + (index as u64 & 127))
    }
    /// A personal palette's menu row (at most 32).
    pub const fn palette(index: usize) -> FocusId {
        FocusId(BASE + 256 + (index as u64 & 63))
    }
}

/// The popover's focus targets in today's Tab order (the DOM order of `openColorPicker`'s markup): header, tabs,
/// gradient section, square, sliders, fields, palette. Disabled buttons stay targets, disabled; the swatch grid is
/// one Tab stop (the roving swatch).
pub fn targets(model: &Model) -> Vec<FocusTarget> {
    let control = |id: FocusId| FocusTarget::new(id.0, FocusArea::Panels, TargetKind::Control);
    let text = |id: FocusId| FocusTarget::new(id.0, FocusArea::Panels, TargetKind::TextEntry);
    let disabled = |mut target: FocusTarget, enabled: bool| {
        target.enabled = enabled;
        target
    };
    let mut out = Vec::new();
    if model.eyedropper.is_some() {
        out.push(control(ids::EYEDROPPER));
    }
    out.push(control(ids::CLOSE));
    if model.tabs.is_some() {
        out.extend([control(ids::SOLID), control(ids::GRADIENT)]);
    }
    if let Some(gradient) = &model.gradient {
        let mut kind = control(ids::KIND);
        kind.input_role = InputRole::Select;
        out.extend([kind, text(ids::ANGLE), control(ids::REVERSE), control(ids::ROTATE)]);
        out.extend((0..gradient.stops.len()).map(|index| control(ids::stop(index))));
        out.push(disabled(control(ids::ADD_STOP), gradient.can_add));
        out.push(disabled(control(ids::REMOVE_STOP), gradient.can_remove));
        out.push(text(ids::POSITION));
    }
    out.extend([control(ids::SV), control(ids::HUE)]);
    if model.alpha.is_some() {
        out.push(control(ids::ALPHA));
    }
    out.push(text(ids::HEX));
    if model.alpha.is_some() {
        out.push(text(ids::OPACITY));
    }
    let palette = &model.palette;
    out.extend(palette.views.iter().map(|tab| control(if tab.view == View::Project { ids::VIEW_PROJECT } else { ids::VIEW_RECENT })));
    out.push(control(ids::MINE));
    if let Some(add) = &palette.add {
        out.push(disabled(control(ids::ADD_COLOR), add.enabled));
    }
    match &palette.body {
        Body::Grid(grid) => out.extend(grid.swatches.iter().enumerate().map(|(index, swatch)| {
            let mut target = control(ids::swatch(index));
            target.tab_stop = swatch.tab_stop;
            target
        })),
        Body::Empty(_) => {}
        Body::Menu(menu) => {
            out.extend((0..menu.rows.len()).map(|index| control(ids::palette(index))));
            out.extend(menu.actions.iter().map(|action| disabled(control(ids::action(action.action)), !action.disabled)));
        }
        Body::Form(_) => out.extend([text(ids::NAME), control(ids::FORM_CANCEL), control(ids::FORM_SUBMIT)]),
        Body::Delete(_) => out.extend([control(ids::DELETE_CANCEL), control(ids::DELETE_CONFIRM)]),
    }
    out
}
