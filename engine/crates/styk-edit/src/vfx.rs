//! Read-only seams for the native VFX panel. Mutations remain session commands.
use crate::EditError;
use styk_doc::{Obj, Value};
/// `layerIdForUid`: projections use the session's assignment/default rule.
pub fn layer_of(layers: Option<&Value>, uid: u32) -> String {
    crate::frame::layer_of(layers, uid)
}

pub fn presets() -> &'static Value {
    crate::vfx_stack::presets()
}
pub fn connected_conflict(frame: &Value, uid: u32) -> bool {
    crate::vfx_stack::check_connected_frame(frame, &Value::Num(f64::from(uid))).is_err()
}
/// Exact editor validation, including key easing, used for a stored preset's prospective clip.
pub fn validate_clips(clips: &[Value]) -> Result<(), EditError> {
    crate::vfx_clips::check_clips(clips, &[])
}

/// The existing `sampleVfxClip` record projection, usable on the facts worker without creating another session.
pub fn sample_clip(record: &Value, tick: f64) -> Result<Value, EditError> {
    let mut state = Obj::new();
    state.set("version", Value::Num(1.0));
    state.set("clips", Value::array(vec![record.clone()]));
    let mut notes = Vec::new();
    let clips = styk_eval::vfx::parse::clips(Some(&Value::object(state)), &mut notes);
    let Some(clip) = clips.as_ref().and_then(|clips| clips.clips.first()) else {
        return Err(EditError::Unported(format!(
            "an effect clip the engine does not read ({})",
            notes.join("; ")
        )));
    };
    let age = clip.time(tick);
    let mut effects: Vec<_> = record
        .get("effects")
        .and_then(Value::elements)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    for channel in &clip.channels {
        let value =
            styk_eval::vfx::clips::sample_keys(&channel.keys, age, channel.discrete, channel.color);
        let Some(effect) = effects.get_mut(channel.effect).and_then(Value::make_obj) else {
            continue;
        };
        match channel.field {
            styk_eval::vfx::Field::Enabled => effect.set(
                "enabled",
                Value::Bool(match &value {
                    styk_eval::vfx::ParamValue::Num(n) => *n != 0.0 && !n.is_nan(),
                    styk_eval::vfx::ParamValue::Paint(_) => true,
                }),
            ),
            styk_eval::vfx::Field::Param(index) => {
                let name = clip.effects[channel.effect].kind().specs()[index].name;
                let mut params = effect
                    .get("params")
                    .and_then(Value::as_obj)
                    .cloned()
                    .unwrap_or_default();
                params.set(
                    name,
                    match &value {
                        styk_eval::vfx::ParamValue::Num(n) => Value::Num(*n),
                        styk_eval::vfx::ParamValue::Paint(paint) => {
                            styk_eval::records::paint_record(paint)
                        }
                    },
                );
                effect.set("params", Value::object(params));
            }
        }
    }
    Ok(Value::array(effects))
}
