//! The cel a stroke paints: the exposure under the playhead of a drawing layer (the session's `drawingTarget`), the cel's
//! pixels-to-document matrix (`drawingMatrix` of `src/drawing-model.mjs`), and the figure and object of a cel the first
//! stroke on a blank exposure creates (`prepareDrawingCel`, `createDrawingFigure`).

use super::mapping::Matrix;
use styk_doc::{Value, json};
use std::sync::Arc;

/// Where a stroke lands in the document.
#[derive(Clone, Debug)]
pub struct Target {
    pub layer: String,
    pub tick: f64,
    pub key: String,
    pub start: f64,
    pub end: f64,
    pub cel: String,
    /// The stroke creates the cel (the exposure was blank): the commit carries `figure` and `object`.
    pub created: bool,
    pub figure: Value,
    pub object: Value,
    /// Cel pixels per document unit.
    pub ppu: f64,
    /// Cel pixels to document units.
    pub matrix: Matrix,
    /// The cel's published tiles (`styk_tiles`), decoded on the drawing worker.
    pub blob: Option<Arc<[u8]>>,
    /// The cel definition's `revision`.
    pub revision: f64,
}

/// The carrier PNG every v2 cel has (`EMPTY_PNG`).
pub const EMPTY_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";

fn num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

/// The figure definition of cel `cel` among the document's records.
pub fn figure_of(records: &Value, cel: &str) -> Option<Value> {
    records.get("figure_types")?.elements()?.into_iter().find(|figure| figure.path(&["_styk", "drawing", "celId"]).and_then(Value::as_str) == Some(cel))
}

/// `drawingMatrix(item, drawing_anchor)` for a cel's one image segment posed by `object`: tile pixels to document units.
/// The segment starts at the object's root and runs `length × scale` along its angle.
pub fn matrix(figure: &Value, object: &Value) -> Option<Matrix> {
    let asset = figure.get("image_assets")?.item(0)?;
    let segment = figure.get("segments")?.item(0)?;
    let scale = num(object, "scale").unwrap_or(1.0);
    let length = num(&segment, "length").unwrap_or(256.0);
    let angle = object.get("angles").and_then(|angles| angles.item(0)).and_then(|a| a.as_f64()).unwrap_or(0.0);
    let start = (num(object, "root_x").unwrap_or(0.0), num(object, "root_y").unwrap_or(0.0));
    let end = (start.0 + styk_math::cos(angle) * length * scale, start.1 + styk_math::sin(angle) * length * scale);
    let flag = |key: &str, index: usize| {
        segment.get(key).and_then(Value::as_f64).or_else(|| segment.get("extra").and_then(|e| e.item(index)).and_then(|v| v.as_f64())).unwrap_or(0.0) != 0.0
    };
    let reverse = flag("extra_u8_a", 1);
    let mirror = flag("extra_u8_b", 2) != (num(object, "image_text_flags").unwrap_or(0.0) != 0.0);
    let anchor_angle = num(&asset, "anchor_angle_rad").unwrap_or(0.0);
    let anchor_length = num(&asset, "anchor_length").unwrap_or(256.0);
    let anchor = asset.get("drawing_anchor").or_else(|| asset.get("anchor_start")).cloned().unwrap_or(Value::Null);
    let (ax, ay) = (num(&anchor, "x").unwrap_or(0.0), num(&anchor, "y").unwrap_or(0.0));
    let origin = if reverse { end } else { start };
    let item_angle = styk_math::atan2(end.1 - start.1, end.0 - start.0);
    let turn = (if mirror { item_angle + anchor_angle - std::f64::consts::PI } else { item_angle - anchor_angle }) + if reverse { std::f64::consts::PI } else { 0.0 };
    let s = styk_math::hypot(end.0 - start.0, end.1 - start.1) / anchor_length;
    if !(s.is_finite() && s > 0.0) {
        return None;
    }
    let (c, sn, m) = (styk_math::cos(turn) * s, styk_math::sin(turn) * s, if mirror { -1.0 } else { 1.0 });
    Some([c * m, sn * m, -sn, c, origin.0 - c * m * ax + sn * ay, origin.1 - sn * m * ax - c * ay])
}

/// `createDrawingFigure({pixelsPerUnit, figureTypeId, celId})`.
pub fn new_figure(type_id: f64, cel: &str, ppu: f64) -> Value {
    let text = format!(
        r#"{{"figure_type_id":{type_id},"name":"Drawing","segment_count":1,"segments":[{{"segment_id":1,"parent_id":0,"length":256,"angle_rad":0,"thickness":0,"bend_rad":0,"primitive_code":2,"aux_code":0,"flags":2,"segment_type":"image","segment_kind":"image","color_rgb":[0,0,0],"transparency":0,"extra_u16":0,"extra_u8_a":0,"extra_u8_b":0,"extra":[0,0,0],"visible":true,"z_order":1}}],"polyfills":[],"image_assets":[{{"kind":"image","asset_index":0,"table_index":0,"mime_type":"image/png","width":1,"height":1,"data_url":"{EMPTY_PNG}","anchor_start":{{"x":0,"y":0}},"anchor_end":{{"x":256,"y":0}},"anchor_length":256,"anchor_angle_rad":0,"display_width":1,"display_height":1,"drawing_anchor":{{"x":0,"y":0}}}}],"text_assets":[],"_styk":{{"sourceName":"Drawing","drawing":{{"version":2,"celId":"{cel}","pixelsPerUnit":{ppu},"revision":0,"bounds":null}}}}}}"#
    );
    json::parse(text.as_bytes()).unwrap_or(Value::Null)
}

/// `createObject(figure, uid, x, y, {scale: 1 / pixelsPerUnit})`: the cel's object at the document's origin.
pub fn new_object(type_id: f64, uid: f64, ppu: f64) -> Value {
    let scale = 1.0 / ppu;
    let text = format!(
        r#"{{"object_slot":0,"unique_id":{uid},"figure_type_id":{type_id},"root_x":0,"root_y":0,"scale":{scale},"color_override_raw":0,"field28":0,"angles":[0],"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":null}}"#
    );
    json::parse(text.as_bytes()).unwrap_or(Value::Null)
}

/// A new cel identity (`drawingId()`): `cel-` and a version 4 UUID from `seed`.
pub fn new_cel_id(seed: u64) -> String {
    // SplitMix64 of the seed: distinct seeds give distinct, well-spread identities.
    let mix = |mut z: u64| {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let (a, b) = (mix(seed), mix(seed ^ 0xA5A5_A5A5_A5A5_A5A5));
    format!("cel-{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, 0x8000 | (b >> 48 & 0x3fff), b & 0xffff_ffff_ffff)
}

/// What the session answered for `drawingTarget(layer, tick)`, made a [`Target`]: the cel it shows, else a new cel at
/// `new_ppu` pixels per unit.
pub fn target(records: &Value, layer: &str, tick: f64, answer: &Value, new_ppu: f64, seed: u64) -> Option<Target> {
    let key = answer.get("keyId").and_then(Value::as_str)?.to_string();
    let start = num(answer, "start").unwrap_or(tick);
    let end = num(answer, "end").unwrap_or(f64::INFINITY);
    match answer.get("celId").and_then(Value::as_str) {
        Some(cel) => {
            let figure = figure_of(records, cel)?;
            let object = answer.get("object").filter(|o| o.is_object())?.clone();
            let drawing = figure.path(&["_styk", "drawing"]).cloned().unwrap_or(Value::Null);
            let ppu = num(&drawing, "pixelsPerUnit").unwrap_or(1.0);
            let blob = figure.get("image_assets").and_then(|a| a.item(0)).and_then(|asset| asset.get("styk_tiles").and_then(Value::payload_bytes));
            Some(Target { layer: layer.into(), tick, key, start, end, cel: cel.into(), created: false, matrix: matrix(&figure, &object)?, figure, object, ppu, blob, revision: num(&drawing, "revision").unwrap_or(0.0) })
        }
        None => {
            let type_id = num(answer, "figureTypeId").unwrap_or(1.0);
            let uid = num(answer, "uid").unwrap_or(1.0);
            let cel = new_cel_id(seed);
            let figure = new_figure(type_id, &cel, new_ppu);
            let object = new_object(type_id, uid, new_ppu);
            Some(Target { layer: layer.into(), tick, key, start, end, matrix: matrix(&figure, &object)?, cel, created: true, figure, object, ppu: new_ppu, blob: None, revision: 0.0 })
        }
    }
}

impl Target {
    /// The commit's `target` argument (`{id, tick, keyId, celId, created, selectable, figure, object}`).
    pub fn commit_target(&self) -> Value {
        let mut o = styk_doc::Obj::new();
        o.set("id", Value::str(&self.layer));
        o.set("tick", Value::Num(self.tick));
        o.set("keyId", Value::str(&self.key));
        o.set("celId", Value::str(&self.cel));
        o.set("selectable", Value::Bool(true));
        if self.created {
            o.set("created", Value::Bool(true));
            o.set("figure", self.figure.clone());
            o.set("object", self.object.clone());
        }
        Value::object(o)
    }

    /// The cel's definition with its new tiles published: the blob as a data URL, its bounds and its next revision.
    pub fn published(figure: &Value, blob: &[u8], bounds: Option<[i64; 4]>, revision: f64) -> Value {
        let mut figure = figure.clone();
        let mut base64 = Vec::with_capacity(blob.len() * 4 / 3 + 4);
        json::base64_into(blob, &mut base64);
        let url = format!("data:application/x-styk-tiles;base64,{}", String::from_utf8_lossy(&base64));
        if let Some(asset) = figure.make_obj().and_then(|f| f.get_mut("image_assets")).and_then(Value::make_arr).and_then(|a| a.get_mut(0)).and_then(Value::make_obj) {
            if blob.is_empty() { asset.remove("styk_tiles"); } else { asset.set("styk_tiles", Value::str(&url)); }
        }
        if let Some(drawing) = figure.make_obj().and_then(|f| f.get_mut("_styk")).and_then(Value::make_obj).and_then(|s| s.get_mut("drawing")).and_then(Value::make_obj) {
            drawing.set("revision", Value::Num(revision));
            drawing.set(
                "bounds",
                bounds.map_or(Value::Null, |[x, y, w, h]| {
                    let mut b = styk_doc::Obj::new();
                    b.set("x", Value::Num(x as f64));
                    b.set("y", Value::Num(y as f64));
                    b.set("width", Value::Num(w as f64));
                    b.set("height", Value::Num(h as f64));
                    Value::object(b)
                }),
            );
        }
        figure
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_cel_sits_at_the_origin_at_its_resolution() {
        let figure = new_figure(7.0, "cel-x", 2.0);
        let object = new_object(7.0, 3.0, 2.0);
        assert_eq!(figure.path(&["_styk", "drawing", "pixelsPerUnit"]).and_then(Value::as_f64), Some(2.0));
        let m = matrix(&figure, &object).unwrap();
        for (got, want) in m.iter().zip([0.5, 0.0, 0.0, 0.5, 0.0, 0.0]) {
            assert!((got - want).abs() < 1e-12, "{m:?}");
        }
    }

    #[test]
    fn a_moved_and_turned_cel_maps_its_pixels_as_todays_drawing_matrix() {
        let figure = new_figure(2.0, "cel-y", 1.0);
        let mut object = new_object(2.0, 1.0, 1.0);
        let o = object.make_obj().unwrap();
        o.set("root_x", Value::Num(120.0));
        o.set("root_y", Value::Num(80.0));
        o.set("scale", Value::Num(0.5));
        o.set("angles", Value::array(vec![Value::Num(32f64.to_radians())]));
        let m = matrix(&figure, &object).unwrap();
        let (c, s) = (32f64.to_radians().cos() * 0.5, 32f64.to_radians().sin() * 0.5);
        for (got, want) in m.iter().zip([c, s, -s, c, 120.0, 80.0]) {
            assert!((got - want).abs() < 1e-9, "{m:?}");
        }
    }

    #[test]
    fn cel_identities_differ_and_look_like_todays() {
        let (a, b) = (new_cel_id(1), new_cel_id(2));
        assert_ne!(a, b);
        assert!(a.starts_with("cel-") && a.len() == 40, "{a}");
    }

    #[test]
    fn a_published_cel_carries_its_tiles_bounds_and_revision() {
        let figure = new_figure(2.0, "cel-z", 2.0);
        let out = Target::published(&figure, &[1, 2, 3], Some([0, -64, 64, 128]), 3.0);
        let asset = out.get("image_assets").and_then(|a| a.item(0)).unwrap();
        assert_eq!(asset.get("styk_tiles").and_then(Value::payload_bytes).as_deref(), Some(&[1u8, 2, 3][..]));
        assert_eq!(out.path(&["_styk", "drawing", "revision"]).and_then(Value::as_f64), Some(3.0));
        assert_eq!(out.path(&["_styk", "drawing", "bounds", "y"]).and_then(Value::as_f64), Some(-64.0));
    }
}
