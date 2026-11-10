//! The selection's commands the Inspector, the menus and the keys offer (`src/app.mjs` `actions`): rotate, flip, reset the
//! pose or the colours, centre, order (one step, or to the front or back of the layer or the selection), alignment,
//! duplicate, delete, add a figure, the figures' clipboard (copy, cut, the pastes), the selection's own commands (all,
//! invert, same type, the next or previous figure), the arrow nudges, and the selected movieclip's (unique, break apart,
//! bake, extend), each over Edit together's frames when it reaches two or more.

use styk_doc::{Obj, Value};

use crate::answers;
use crate::commands::{CommandId, Context};
use crate::i18n::Msg;
use crate::range::Range;

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut obj = Obj::new();
    for (key, value) in pairs {
        obj.set(key, value.clone());
    }
    Value::object(obj)
}

/// The app's figure-bounds callback (`boundsOf`), measured by the session from its geometry.
fn bounds_callback() -> Value {
    object(&[("boundsOf", object(&[("@boundsCallback", Value::str("app"))]))])
}

/// `shift`: the key that ran it held Shift (a nudge of ten); `paste_depth`: the Pasted figure depth setting.
pub fn run(context: &mut Context<'_>, id: CommandId, shift: bool, paste_depth: &str) -> Result<(), Msg> {
    let document = context.documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
    let doc = document.id();
    let range = Range::of(context.view, document).map(|range| range.value());
    let call = |context: &mut Context<'_>, method: &str, args: &[Value]| answers::call(context.documents, doc, method, args, context.session).map(|_| ());
    use CommandId as C;
    match id {
        C::Rotate => match range {
            Some(frames) => call(context, "rotateFiguresInFrames", &[Value::Num(std::f64::consts::PI / 12.0), frames]),
            None => call(context, "rotateFigure", &[Value::Num(std::f64::consts::PI / 12.0)]),
        },
        C::ResetColor => call(context, "resetFigureColors", &[object(&[("indices", range.unwrap_or(Value::Null))])]),
        C::LayerUp | C::LayerDown => {
            let step = Value::Num(if id == C::LayerUp { 1.0 } else { -1.0 });
            match range {
                Some(frames) => call(context, "orderFiguresInFrames", &[step, frames]),
                None => call(context, "moveSelectionLayer", &[step]),
            }
        }
        C::AlignLeft | C::AlignCenterX | C::AlignRight | C::AlignTop | C::AlignCenterY | C::AlignBottom => {
            let (axis, edge) = match id {
                C::AlignLeft => ("x", "start"),
                C::AlignCenterX => ("x", "center"),
                C::AlignRight => ("x", "end"),
                C::AlignTop => ("y", "start"),
                C::AlignCenterY => ("y", "center"),
                _ => ("y", "end"),
            };
            // `alignSelection(axis, edge)`: over the chosen frames, `alignFiguresInFrames` with the same callback.
            match range {
                Some(frames) => call(context, "alignFiguresInFrames", &[Value::str(axis), Value::str(edge), frames, bounds_callback()]),
                None => call(context, "alignSelection", &[Value::str(axis), Value::str(edge), bounds_callback()]),
            }
        }
        // The stage's edits of the selection (`src/app.mjs` `actions`): each one session call, one history entry.
        C::Delete => match range {
            Some(frames) => call(context, "deleteFiguresInFrames", &[frames]),
            None => call(context, "deleteSelection", &[]),
        },
        C::Duplicate => match range {
            Some(frames) => call(context, "duplicateInFrames", &[frames]),
            None if selected(context) > 1 => call(context, "duplicateSelection", &[]),
            None => call(context, "duplicateFigure", &[]),
        },
        C::Mirror | C::MirrorVertical => {
            let direction = Value::str(if id == C::Mirror { "horizontal" } else { "vertical" });
            match range {
                Some(frames) => call(context, "mirrorFiguresInFrames", &[direction, frames]),
                None => call(context, "mirrorFigure", &[direction]),
            }
        }
        C::Center => match range {
            Some(frames) => call(context, "centerFiguresInFrames", &[frames]),
            None => call(context, "centerFigure", &[]),
        },
        C::ResetPose => match range {
            Some(frames) => call(context, "resetPoseInFrames", &[frames]),
            None => call(context, "resetPose", &[]),
        },
        C::LayerFront | C::LayerBack => {
            let front = id == C::LayerFront;
            match range {
                Some(frames) => call(context, "orderFiguresInFrames", &[Value::str(if front { "front" } else { "back" }), frames]),
                None => call(context, if front { "bringToFront" } else { "sendToBack" }, &[]),
            }
        }
        C::SelectionFront | C::SelectionBack | C::SelectionUp | C::SelectionDown => {
            let direction = match id { C::SelectionFront => Value::str("front"), C::SelectionBack => Value::str("back"), C::SelectionUp => Value::Num(1.0), _ => Value::Num(-1.0) };
            call(context, "orderSelection", &[direction, object(&[("frameIndices", range.unwrap_or(Value::Null))])])
        }
        C::AddFigure => match range {
            Some(frames) => call(context, "addFigureInFrames", &[Value::Null, frames]),
            None => call(context, "addFigure", &[]),
        },
        C::Copy => call(context, "copySelection", &[]),
        C::Cut => match range {
            Some(frames) => {
                let copied = answers::call(context.documents, doc, "copySelection", &[object(&[("inPlace", Value::Bool(true))])], context.session)?;
                if copied.as_f64().is_some_and(|count| count > 0.0) { call(context, "deleteFiguresInFrames", &[frames]) } else { Ok(()) }
            }
            None => call(context, "cutSelection", &[]),
        },
        C::Paste | C::PasteInPlace | C::PasteInstance | C::PasteUnique => {
            let mode = match id { C::PasteInstance => "instance", C::PasteUnique => "unique", _ => "default" };
            let offset = if id == C::PasteInPlace { Value::Num(0.0) } else { Value::Null };
            let options = object(&[("pasteMode", Value::str(mode)), ("offset", offset), ("pasteDepth", Value::str(paste_depth))]);
            match range {
                Some(frames) => call(context, "pasteFiguresInFrames", &[frames, options]),
                None => call(context, "pasteSelection", &[options]),
            }
        }
        C::SelectAll | C::SelectInvert | C::PreviousFigure | C::NextFigure | C::SelectSame => {
            // The figures a person can select on the frame on show: not hidden, not locked, inside the layer focus.
            let figures = selectable(context).ok_or_else(|| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
            let view = context.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.clone())).unwrap_or_default();
            match id {
                C::SelectAll => call(context, "selectMany", &[ids(figures.iter().map(|f| f.0))]),
                C::SelectInvert => call(context, "selectMany", &[ids(figures.iter().map(|f| f.0).filter(|uid| !view.uids.contains(uid)))]),
                C::SelectSame => {
                    let types: Vec<f64> = figures.iter().filter(|f| view.uids.contains(&f.0)).map(|f| f.2).collect();
                    call(context, "selectMany", &[ids(figures.iter().filter(|f| types.contains(&f.2)).map(|f| f.0))])
                }
                _ => {
                    // `cycleFigure`: draw order, wrapping.
                    let mut order: Vec<&(u32, usize, f64)> = figures.iter().collect();
                    order.sort_by_key(|f| f.1);
                    if order.is_empty() { return Ok(()); }
                    let len = order.len() as i64;
                    let at = view.uid.and_then(|uid| order.iter().position(|f| f.0 == uid)).map_or(-1, |at| at as i64);
                    let step = if id == C::NextFigure { 1 } else { -1 };
                    let next = order[(at + step + len).rem_euclid(len) as usize].0;
                    call(context, "select", &[Value::Num(f64::from(next)), Value::Num(-1.0), object(&[("toggle", Value::Bool(false)), ("add", Value::Bool(false))])])
                }
            }
        }
        C::MoveLeft | C::MoveRight | C::MoveUp | C::MoveDown => {
            // Alt+Arrow: the selection one pixel (`moveSelected`), ten with Shift.
            let step = if shift { 10.0 } else { 1.0 };
            let (dx, dy) = match id { C::MoveLeft => (-step, 0.0), C::MoveRight => (step, 0.0), C::MoveUp => (0.0, -step), _ => (0.0, step) };
            match range {
                Some(frames) => call(context, "moveSelectionInFrames", &[Value::Num(dx), Value::Num(dy), frames]),
                None => call(context, "moveSelection", &[Value::Num(dx), Value::Num(dy)]),
            }
        }
        C::HandleLeft | C::HandleRight | C::HandleUp | C::HandleDown => {
            // Arrow keys: the selected handle one pixel (`nudgeHandle`); a figure origin moves its connected figures.
            let step = if shift { 10.0 } else { 1.0 };
            let (dx, dy) = match id { C::HandleLeft => (-step, 0.0), C::HandleRight => (step, 0.0), C::HandleUp => (0.0, -step), _ => (0.0, step) };
            call(context, "nudgeHandle", &[Value::Num(dx), Value::Num(dy), Value::object(Obj::new())])
        }
        // The selected movieclip (`movieclip-ui.mjs`): unique, broken apart on this frame, baked into the scene, laid on
        // the next keyframe.
        C::MovieclipUnique => call(context, "makeMovieclipUnique", &[]),
        C::MovieclipBreak => call(context, "breakApartMovieclip", &[]),
        C::MovieclipBake => call(context, "bakeMovieclip", &[]),
        C::MovieclipExtend => call(context, "addMovieclipToNextKeyframes", &[Value::Num(1.0)]),
        _ => Err(Msg::new("errors.engineOwner.notSupported")),
    }
}

fn selected(context: &Context<'_>) -> usize {
    context.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.uids.len())).unwrap_or(0)
}

fn ids(uids: impl IntoIterator<Item = u32>) -> Value {
    Value::array(uids.into_iter().map(|uid| Value::Num(f64::from(uid))).collect())
}

/// The figures of the frame on show a person can select (today's `!isHidden && !isLocked` filter): each with its draw
/// position and its figure type. `None` while the session has not made the frame on show.
pub(crate) fn selectable(context: &Context<'_>) -> Option<Vec<(u32, usize, f64)>> {
    let document = context.documents.active()?;
    let frame = document.frame_records_ready()?;
    let records = document.records().ok()?;
    let focus = context.view.layer_focus_lock(document.id(), document.lineage());
    let objects = frame.get("objects")?.as_arr()?;
    let order: Vec<usize> = frame.get("object_draw_order").and_then(Value::numbers).map(|order| order.into_iter().map(|slot| slot as usize).collect()).unwrap_or_else(|| (0..objects.len()).collect());
    document.with_document_ready(|doc| {
        objects.iter().enumerate().filter_map(|(slot, object)| {
            let uid = object.get("unique_id").and_then(Value::as_f64)? as u32;
            if let Some(layers) = &doc.layers {
                let layer = layers.layer_of(uid);
                if layers.hidden.iter().any(|id| id == layer) { return None; }
                if records.path(&["_styk", "layers", "byId", layer, "locked"]).is_some_and(|value| matches!(value, Value::Bool(true))) { return None; }
                if focus.as_ref().is_some_and(|focused| !focused.iter().any(|id| id == layer)) { return None; }
            }
            let position = order.iter().position(|&at| at == slot).unwrap_or(slot);
            Some((uid, position, object.get("figure_type_id").and_then(Value::as_f64).unwrap_or(-1.0)))
        }).collect()
    })
}
