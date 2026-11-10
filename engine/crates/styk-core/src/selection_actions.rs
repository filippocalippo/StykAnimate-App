//! The selection's commands the Inspector, the menus and the keys offer (`src/app.mjs` `actions`): rotate, flip, reset the
//! pose or the colours, centre, order (one step, or to the front or back of the layer or the selection), alignment,
//! duplicate, delete, and the figures' clipboard (copy, cut, the pastes), each over Edit together's frames when it
//! reaches two or more.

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

/// How many figures are selected on the frame on show.
fn selected(context: &Context<'_>) -> usize {
    context.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.uids.len())).unwrap_or(0)
}

pub fn run(context: &mut Context<'_>, id: CommandId) -> Result<(), Msg> {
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
        C::Mirror | C::MirrorVertical => {
            let axis = Value::str(if id == C::Mirror { "horizontal" } else { "vertical" });
            match range {
                Some(frames) => call(context, "mirrorFiguresInFrames", &[axis, frames]),
                None => call(context, "mirrorFigure", &[axis]),
            }
        }
        C::LayerFront | C::LayerBack => match range {
            Some(frames) => call(context, "orderFiguresInFrames", &[Value::str(if id == C::LayerFront { "front" } else { "back" }), frames]),
            None => call(context, if id == C::LayerFront { "bringToFront" } else { "sendToBack" }, &[]),
        },
        // `orderSelection(direction)`: within the selection's own figure (its segments' drawing order).
        C::SelectionUp | C::SelectionDown | C::SelectionFront | C::SelectionBack => {
            let direction = match id {
                C::SelectionUp => Value::Num(1.0),
                C::SelectionDown => Value::Num(-1.0),
                C::SelectionFront => Value::str("front"),
                _ => Value::str("back"),
            };
            call(context, "orderSelection", &[direction, object(&[("frameIndices", range.unwrap_or(Value::Null))])])
        }
        C::ResetPose => match range {
            Some(frames) => call(context, "resetPoseInFrames", &[frames]),
            None => call(context, "resetPose", &[]),
        },
        C::Center => match range {
            Some(frames) => call(context, "centerFiguresInFrames", &[frames]),
            None => call(context, "centerFigure", &[]),
        },
        C::Duplicate => match range {
            Some(frames) => call(context, "duplicateInFrames", &[frames]),
            None if selected(context) > 1 => call(context, "duplicateSelection", &[]),
            None => call(context, "duplicateFigure", &[]),
        },
        C::Delete => match range {
            Some(frames) => call(context, "deleteFiguresInFrames", &[frames]),
            None => call(context, "deleteSelection", &[]),
        },
        // The figures' clipboard is the documents' shared one (`Documents::call` keeps it across tabs).
        C::Copy => call(context, "copySelection", &[]),
        C::Cut => match range {
            Some(frames) => {
                call(context, "copySelection", &[object(&[("inPlace", Value::Bool(true))])])?;
                call(context, "deleteFiguresInFrames", &[frames])
            }
            None => call(context, "cutSelection", &[]),
        },
        C::Paste | C::PasteInPlace | C::PasteInstance | C::PasteUnique => {
            let mode = match id {
                C::PasteInstance => "instance",
                C::PasteUnique => "unique",
                _ => "default",
            };
            let mut options = vec![("pasteMode", Value::str(mode))];
            if id == C::PasteInPlace {
                options.push(("offset", Value::Num(0.0)));
            }
            let options = object(&options);
            match range {
                Some(frames) => call(context, "pasteFiguresInFrames", &[frames, options]),
                None => call(context, "pasteSelection", &[options]),
            }
        }
        // `select-all`: every figure of the frame on show, except those on a locked layer (`selectMany`).
        C::SelectAll => {
            let document = context.documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
            let locked: Vec<String> = document.records().ok().and_then(|records| records.path(&["_styk", "layers", "byId"]).and_then(Value::as_obj).map(|layers| layers.iter().filter(|(_, layer)| matches!(layer.get("locked"), Some(Value::Bool(true)))).map(|(id, _)| id.to_string()).collect())).unwrap_or_default();
            let frame = document.frame_records().map_err(|_| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
            let records = document.records().ok().cloned();
            let uids: Vec<f64> = frame.get("objects").and_then(Value::elements).map(|objects| objects.iter().filter_map(|object| {
                let uid = object.get("unique_id").and_then(Value::as_f64)?;
                let layer = records.as_ref().map(|records| crate::inspector::facts::layer_of(records, uid as u32));
                (!layer.is_some_and(|layer| locked.iter().any(|id| **id == *layer))).then_some(uid)
            }).collect()).unwrap_or_default();
            call(context, "selectMany", &[Value::nums(&uids)])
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
