//! The camera's commands: level, reset, centre (on the figures, both ways or one), put on the figures, copy and paste.
//! Each over Edit together's frames when it reaches two or more, the frame on show otherwise.
//!
//! Copy and paste: The copied pose lives in the documents' shared clipboards (`Documents::call` keeps
//! them across tabs): there is no second copy here; whether Paste can run is a read of that clipboard.

use styk_doc::Value;

use crate::answers;
use crate::commands::{CommandId, Context};
use crate::documents::Documents;
use crate::i18n::Msg;
use crate::range::Range;

/// Whether a copied camera pose can be pasted.
pub fn can_paste(documents: &Documents) -> bool {
    documents.has_clipboard("camera")
}

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut obj = styk_doc::Obj::new();
    for (key, value) in pairs {
        obj.set(key, value.clone());
    }
    Value::object(obj)
}

pub fn run(context: &mut Context<'_>, id: CommandId) -> Result<(), Msg> {
    let document = context.documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
    let doc = document.id();
    match id {
        CommandId::CameraCopy => answers::call(context.documents, doc, "copyCamera", &[], context.session).map(|_| ()),
        // `pasteCamera(rangeFrames())`: the frames it pastes into, the frame on show by default.
        CommandId::CameraPaste => {
            let frames = Range::of(context.view, document).map_or(Value::Null, |range| range.value());
            answers::call(context.documents, doc, "pasteCamera", &[frames], context.session).map(|_| ())
        }
        CommandId::CameraLevel | CommandId::CameraReset | CommandId::CameraCenter | CommandId::CameraCenterX | CommandId::CameraCenterY | CommandId::CameraApplyFigures => {
            let frames = Range::of(context.view, document).map_or(Value::Null, |range| range.value());
            let (method, args) = match id {
                CommandId::CameraLevel => ("setCameraValues", vec![object(&[("angle_rad", Value::Num(0.0))]), frames]),
                CommandId::CameraReset => ("resetCamera", vec![frames]),
                CommandId::CameraApplyFigures => ("applyCameraToFigures", vec![frames]),
                // `centerCamera(axis, frames, {boundsOf})`: the session measures the figures itself.
                _ => {
                    let axis = match id {
                        CommandId::CameraCenterX => "x",
                        CommandId::CameraCenterY => "y",
                        _ => "both",
                    };
                    ("centerCamera", vec![Value::str(axis), frames, object(&[("boundsOf", object(&[("@boundsCallback", Value::str("app"))]))])])
                }
            };
            answers::call(context.documents, doc, method, &args, context.session).map(|_| ())
        }
        _ => Err(Msg::new("errors.engineOwner.notSupported")),
    }
}
