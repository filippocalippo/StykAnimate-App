//! The `effects` section: the effect lanes under the rows of the timeline's window, cut to its frames; the Effects tab's
//! groups; the chosen effect's values (the effects panel's chosen row); the Add sheet's catalogue while it is open.

use styk_core::timeline::effects::Filter;
use styk_core::vfx::model::{CatalogueId, Control, EffectRow, Field, PopupBody, RowId};
use styk_host::Host;

use super::Sources;
use crate::wire::Writer;

/// The chosen effect's row in the effects panel's model (a group's members follow it), with the fields `EffectEdit`
/// counts: the row's own, then each open member's.
pub(crate) fn open_fields(host: &Host) -> Option<(&EffectRow, Vec<&Field>)> {
    fn find<'a>(rows: &'a [EffectRow], chosen: &str) -> Option<&'a EffectRow> {
        rows.iter().find_map(|row| match &row.id {
            RowId::Clip(id) if &**id == chosen => Some(row),
            _ => find(&row.members, chosen),
        })
    }
    let chosen = host.core.effect_lanes().selected.clone()?;
    let row = find(&host.core.vfx().model().rows, &chosen)?;
    let mut fields: Vec<&Field> = row.fields.iter().collect();
    for member in &row.members {
        fields.extend(member.fields.iter());
    }
    Some((row, fields))
}

/// A catalogue choice's id as `EffectAdd` sends it back.
pub(crate) fn choice_id(id: &CatalogueId) -> String {
    match id {
        CatalogueId::Effect(id) => format!("effect:{id}"),
        CatalogueId::Builtin(id) => format!("preset:{id}"),
        CatalogueId::User(id) => format!("mine:{id}"),
    }
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let window = sources.state.window;
    let p = host.core.presentation();
    let lanes = host.core.effect_lanes();
    let timeline = host.core.timeline().model();
    let (first, last) = (window.first_row as usize, window.first_row as usize + window.rows as usize);
    let rows: Vec<&str> = timeline.layers.iter().filter(|layer| layer.index >= first && layer.index < last).map(|layer| layer.id.as_str()).collect();
    let shown: Vec<_> = lanes.lanes.iter().filter(|lane| rows.contains(&&*lane.layer)).collect();
    let (from, to) = (window.first_frame, window.first_frame.saturating_add(window.frames));
    let total = lanes.total;
    let overview = host.core.vfx().overview();
    let open = open_fields(host);
    let catalogue = match host.core.vfx().model().popup.as_ref().map(|popup| &popup.body) {
        Some(PopupBody::Catalogue { mode, items, .. }) => Some((*mode, items)),
        _ => None,
    };
    let key = lanes.key.as_ref().map_or(-1, |key| key.tick.min(i32::MAX as u32) as i32);
    writer
        .root("Effects")
        .u64("document", lanes.document.map_or(0, |document| document.get()))
        .u8("filter", u8::from(lanes.filter == Filter::Target))
        .u32("total", total)
        .str("chosen", lanes.selected.as_deref().unwrap_or(""))
        .i32("key", key)
        .bool("dragging", lanes.dragging)
        .list("lanes", shown.len(), |i, rec| {
            let lane = shown[i];
            let clips: Vec<_> = lane.clips.iter().filter(|clip| clip.start < to && clip.shown_end(total).saturating_add(clip.tail) > from).collect();
            rec.str("layer", &lane.layer).u32("index", lane.index as u32).str("name", &p.label(&lane.name)).bool("locked", lane.locked).list("clips", clips.len(), |j, item| {
                let clip = clips[j];
                let keys: Vec<u32> = clip.keys.iter().copied().filter(|frame| *frame >= from && *frame < to).collect();
                let chosen_key = lanes.key.as_ref().filter(|key| key.clip == clip.id).map(|key| (key.tick + clip.start).saturating_sub(clip.offset));
                item.str("id", &clip.id)
                    .str("name", &p.label(&clip.name))
                    .str("icon", clip.icon)
                    .u32("start", clip.start)
                    .u32("end", clip.shown_end(total))
                    .bool("always", clip.end.is_none())
                    .bool("enabled", clip.enabled)
                    .bool("chosen", clip.selected)
                    .u32("fade_in", clip.fade_in)
                    .u32("fade_out", clip.fade_out)
                    .u32("tail", clip.tail)
                    .u32("charge", clip.charge)
                    .bool("locked", clip.locked)
                    .list("keys", keys.len(), |k, key| {
                        key.u32("frame", keys[k]).bool("chosen", chosen_key == Some(keys[k]));
                    });
            });
        })
        .list("groups", overview.groups.len(), |i, rec| {
            let group = &overview.groups[i];
            rec.bool("picture", group.place == styk_core::vfx::overview::Place::Picture)
                .str("layer", &group.layer)
                .str("name", &p.label(&group.name))
                .bool("locked", group.locked)
                .list("items", group.effects.len(), |j, item| {
                    let effect = &group.effects[j];
                    item.str("id", &effect.clip)
                        .str("name", &p.label(&effect.name))
                        .str("icon", effect.icon)
                        .str("category", &p.label(&effect.category))
                        .str("owner", &p.label(&effect.owner))
                        .bool("enabled", effect.enabled)
                        .bool("chosen", effect.selected)
                        .str("range", &effect.range.as_ref().map(|range| p.label(range)).unwrap_or_default())
                        .bool("first", effect.first)
                        .bool("last", effect.last)
                        .bool("locked", effect.locked);
                });
        })
        .list("open", usize::from(open.is_some()), |_, rec| {
            let Some((row, fields)) = &open else { return };
            rec.str("id", lanes.selected.as_deref().unwrap_or("")).str("name", &p.label(&row.name)).list("fields", fields.len(), |j, item| {
                let field = fields[j];
                let (kind, value, min, max, step, precision, unit, on, text) = match &field.control {
                    Control::Number(number) => {
                        let text = number.draft.as_ref().map(|draft| draft.text.clone()).unwrap_or_else(|| format!("{:.*}", number.precision, number.value));
                        (1u8, number.value, number.min, number.max, number.step, number.precision.min(255) as u8, number.unit, false, text)
                    }
                    Control::Toggle(on) => (2, f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0, "", *on, String::new()),
                    Control::Choice { value, options } => {
                        let text = options.iter().find(|option| option.value == *value).map(|option| p.label(&option.label)).unwrap_or_default();
                        (3, *value, f64::NAN, f64::NAN, f64::NAN, 0, "", false, text)
                    }
                    Control::Paint(paint) => (4, f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0, "", false, p.label(&paint.caption)),
                };
                let options: Vec<(f64, String, bool)> = match &field.control {
                    Control::Choice { options, .. } => options.iter().map(|option| (option.value, p.label(&option.label), !option.disabled)).collect(),
                    _ => Vec::new(),
                };
                item.str("label", &p.label(&field.label))
                    .u8("kind", kind)
                    .f64("value", value)
                    .f64("min", min)
                    .f64("max", max)
                    .f64("step", step)
                    .u8("precision", precision)
                    .str("unit", unit)
                    .bool("on", on)
                    .str("text", &text)
                    .list("options", options.len(), |k, option| {
                        let (value, label, enabled) = &options[k];
                        option.f64("value", *value).str("label", label).bool("enabled", *enabled);
                    })
                    .bool("key_available", field.key.is_some())
                    .i32("color", match &field.control {
                        Control::Paint(paint) => paint.stops.first().map_or(-1, |stop| i32::from_be_bytes([0, stop.color[0], stop.color[1], stop.color[2]])),
                        _ => -1,
                    })
                    .bool("keyed", field.key.as_ref().is_some_and(|key| key.animated))
                    .bool("on_key", field.key.as_ref().is_some_and(|key| key.on_key))
                    .bool("advanced", field.advanced)
                    .bool("enabled", !field.disabled);
            });
        })
        .list("catalogue", catalogue.map_or(0, |(_, items)| items.len()), |i, rec| {
            let Some((_, items)) = catalogue else { return };
            let item = &items[i];
            rec.str("id", &choice_id(&item.id))
                .str("name", &p.label(&item.name))
                .str("description", &p.label(&item.description))
                .str("category", &p.label(&item.category))
                .str("icon", item.icon)
                .bool("enabled", !item.disabled)
                .str("reason", &item.reason.as_ref().map(|reason| p.text(reason)).unwrap_or_default());
        })
        .bool("catalogue_open", catalogue.is_some())
        .bool("presets", catalogue.is_some_and(|(mode, _)| mode == styk_core::vfx::model::CatalogueMode::Presets))
        .done();
}
