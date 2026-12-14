//! The cel a stroke paints: the exposure under the playhead of a drawing layer (the session's `drawingTarget`), the cel's
//! pixels-to-document matrix (`drawingMatrix` of `src/drawing-model.mjs`), and the figure and object of a cel the first
//! stroke on a blank exposure creates (`prepareDrawingCel`, `createDrawingFigure`).

use super::mapping::Matrix;
use styk_doc::{Value, json};
use std::sync::Arc;

/// Where a stroke lands in the document.
#[derive(Clone, Debug)]
pub struct Target {
    /// Before Draw creates the first layer, the cel is only a worker and wet ink. Retain its identity seed
    /// to bind it to the real layer, key, figure type and object id at commit, never on a cancelled contact.
    pub(super) pending_layer: Option<u64>,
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
    /// Where the cel's worker finds its pixels (decoded on that worker, never here).
    pub source: Source,
    /// The cel definition's `revision`.
    pub revision: f64,
    /// The stroke migrates a version 1 cel (this one) to the version 2 cel `cel` (`migrateDrawingFigure`): the commit
    /// carries `figure` and `object`, and the worker starts from the old cel's pixels.
    pub migrated_from: Option<String>,
}

/// Where the worker of a cel finds its pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A cel with nothing painted on it.
    Blank,
    /// A version 2 cel's published tiles: its `styk_tiles` as the document holds it (the bytes, or a data URL's text).
    Tiles(Value),
    /// A version 1 cel's one dense PNG (its `data_url`), and where the PNG's pixel (0, 0) is among the cel's pixels (`crop`).
    Legacy { png: Value, crop: [i64; 2] },
}

/// The carrier PNG every v2 cel has (`EMPTY_PNG`).
pub const EMPTY_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";

/// What a published cel's `styk_tiles` text begins with.
pub const TILES_PREFIX: &str = "data:application/x-styk-tiles;base64,";

fn num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn point(x: f64, y: f64) -> Value {
    let mut point = styk_doc::Obj::new();
    point.set("x", Value::Num(x));
    point.set("y", Value::Num(y));
    Value::object(point)
}

/// The pixels of the cel `figure` defines, as its worker loads them.
pub fn source(figure: &Value) -> Source {
    let asset = figure.get("image_assets").and_then(|assets| assets.item(0));
    let drawing = figure.path(&["_styk", "drawing"]);
    if drawing.as_ref().and_then(|drawing| num(drawing, "version")) == Some(1.0) {
        let crop = drawing.as_ref().and_then(|drawing| drawing.get("crop").cloned()).unwrap_or(Value::Null);
        return match asset.and_then(|asset| asset.get("data_url").cloned()) {
            Some(png) => Source::Legacy { png, crop: [num(&crop, "x").unwrap_or(0.0) as i64, num(&crop, "y").unwrap_or(0.0) as i64] },
            None => Source::Blank,
        };
    }
    match asset.and_then(|asset| asset.get("styk_tiles").cloned()).filter(Value::truthy) {
        Some(tiles) => Source::Tiles(tiles),
        None => Source::Blank,
    }
}

impl Source {
    /// The cel's tiles: a version 1 PNG cut into tiles at its crop (`decode-legacy`), the tile blob's tiles with their
    /// PNGs. Runs on the cel's worker.
    pub fn decode(&self) -> Result<(styk_drawing::tiles::TileStore, Vec<styk_drawing::codec::DecodedTile>), String> {
        let mut store = styk_drawing::tiles::TileStore::new();
        match self {
            Source::Blank => Ok((store, Vec::new())),
            Source::Tiles(field) => {
                let blob = field.payload_bytes().ok_or("errors.drawingModel.invalidDrawingTileBlob")?;
                if blob.is_empty() { return Ok((store, Vec::new())); }
                let decoded = styk_drawing::codec::decode_tile_blob(&blob, None, 1e12).map_err(|error| error.to_string())?;
                Ok((store, decoded))
            }
            Source::Legacy { png, crop } => {
                let bytes = png.payload_bytes().ok_or("errors.drawingPng.invalidDrawingPngSignature")?;
                let image = styk_drawing::png::decode_png(&bytes, None).map_err(|error| error.to_string())?;
                store.write_rect(crop[0], crop[1], image.width as i64, image.height as i64, &image.pixels).map_err(|error| error.to_string())?;
                store.prune();
                Ok((store, Vec::new()))
            }
        }
    }
}

/// `migrateDrawingFigure(figure, typeId, {celId})`: a version 1 cel as a version 2 cel `cel` of figure type `type_id`, with
/// the same anchors and segment, so that the same object poses its pixels where they were: the old PNG's pixel `p` is the
/// tile pixel `p + crop`, so the drawing anchor is `anchor_start + crop`. Its tiles are published by the stroke that made
/// it (its bounds with them).
pub fn migrate(figure: &Value, type_id: f64, cel: &str) -> Option<Value> {
    let old = figure.path(&["_styk", "drawing"])?;
    if num(&old, "version") != Some(1.0) { return None; }
    let crop = old.get("crop").cloned().unwrap_or(Value::Null);
    let (cx, cy) = (num(&crop, "x").unwrap_or(0.0), num(&crop, "y").unwrap_or(0.0));
    let mut copy = figure.clone();
    copy.make_obj()?.set("figure_type_id", Value::Num(type_id));
    let asset = copy.make_obj()?.get_mut("image_assets")?.make_arr()?.get_mut(0)?.make_obj()?;
    asset.remove("styk_tiles");
    let start = asset.get("anchor_start").cloned().unwrap_or(Value::Null);
    let end = asset.get("anchor_end").cloned().unwrap_or(Value::Null);
    let (sx, sy) = (num(&start, "x").unwrap_or(0.0), num(&start, "y").unwrap_or(0.0));
    let (ex, ey) = (num(&end, "x").unwrap_or(0.0), num(&end, "y").unwrap_or(0.0));
    let anchor = (sx + cx, sy + cy);
    asset.set("data_url", Value::str(EMPTY_PNG));
    for key in ["width", "height", "display_width", "display_height"] { asset.set(key, Value::Num(1.0)); }
    asset.set("anchor_start", point(anchor.0, anchor.1));
    asset.set("anchor_end", point(anchor.0 + ex - sx, anchor.1 + ey - sy));
    asset.set("drawing_anchor", point(anchor.0, anchor.1));
    let mut drawing = styk_doc::Obj::new();
    drawing.set("version", Value::Num(2.0));
    drawing.set("celId", Value::str(cel));
    drawing.set("pixelsPerUnit", old.get("pixelsPerUnit").cloned().unwrap_or(Value::Num(1.0)));
    drawing.set("revision", Value::Num(0.0));
    drawing.set("bounds", Value::Null);
    copy.make_obj()?.get_mut("_styk")?.make_obj()?.set("drawing", Value::object(drawing));
    Some(copy)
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

/// A newly opened document may contain a cel from an earlier process with the very same
/// relative-clock seed (including every fixed-clock test). Check only on creation/migration,
/// never on each sample. Re-running a provisional allocation with the same records is stable.
fn unused_cel_id(records: &Value, mut seed: u64) -> String {
    let candidate = new_cel_id(seed);
    if figure_of(records, &candidate).is_none() { return candidate; }
    // A series of cels created in the previous session often has consecutive seeds. Resolve a
    // collision in one scan, rather than rescanning the project for every occupied identity.
    let used: std::collections::HashSet<String> = records.get("figure_types")
        .and_then(Value::elements).into_iter().flatten()
        .filter_map(|figure| figure.path(&["_styk", "drawing", "celId"]).and_then(Value::as_str).map(str::to_owned))
        .collect();
    loop {
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let id = new_cel_id(seed);
        if !used.contains(&id) { return id; }
    }
}

/// What the session answered for `drawingTarget(layer, tick)`, made a [`Target`]: the cel it shows, else a new cel at
/// `new_ppu` pixels per unit. A version 1 cel becomes the version 2 cel the stroke migrates it to (`seed` names it), with
/// the next figure type the session answered: pixel edits migrate, as today's `pointerDown` does. Nothing here decodes
/// the cel's pixels: its worker does ([`Source`]).
pub fn target(records: &Value, layer: &str, tick: f64, answer: &Value, new_ppu: f64, seed: u64) -> Option<Target> {
    let key = answer.get("keyId").and_then(Value::as_str)?.to_string();
    let start = num(answer, "start").unwrap_or(tick);
    let end = num(answer, "end").unwrap_or(f64::INFINITY);
    match answer.get("celId").and_then(Value::as_str) {
        Some(cel) => {
            let figure = figure_of(records, cel)?;
            let mut object = answer.get("object").filter(|o| o.is_object())?.clone();
            let drawing = figure.path(&["_styk", "drawing"]).cloned().unwrap_or(Value::Null);
            let ppu = num(&drawing, "pixelsPerUnit").unwrap_or(1.0);
            let source = source(&figure);
            if num(&drawing, "version") == Some(1.0) {
                let type_id = num(answer, "figureTypeId").unwrap_or(1.0);
                let migrated_cel = unused_cel_id(records, seed);
                let migrated = migrate(&figure, type_id, &migrated_cel)?;
                object.make_obj()?.set("figure_type_id", Value::Num(type_id));
                return Some(Target { pending_layer: None, layer: layer.into(), tick, key, start, end, cel: migrated_cel, created: false, matrix: matrix(&migrated, &object)?, figure: migrated, object, ppu, source, revision: 0.0, migrated_from: Some(cel.into()) });
            }
            Some(Target { pending_layer: None, layer: layer.into(), tick, key, start, end, cel: cel.into(), created: false, matrix: matrix(&figure, &object)?, figure, object, ppu, source, revision: num(&drawing, "revision").unwrap_or(0.0), migrated_from: None })
        }
        None => {
            let type_id = num(answer, "figureTypeId").unwrap_or(1.0);
            let uid = num(answer, "uid").unwrap_or(1.0);
            let cel = unused_cel_id(records, seed);
            let figure = new_figure(type_id, &cel, new_ppu);
            let object = new_object(type_id, uid, new_ppu);
            Some(Target { pending_layer: None, layer: layer.into(), tick, key, start, end, matrix: matrix(&figure, &object)?, cel, created: true, figure, object, ppu: new_ppu, source: Source::Blank, revision: 0.0, migrated_from: None })
        }
    }
}

impl Target {
    /// A blank exposure has the same position, scale and pixels before its sheet identities are allocated.
    /// No provisional identifier is ever submitted to the document or included in a recovery copy.
    pub(super) fn pending(records: &Value, tick: f64, new_ppu: f64, seed: u64) -> Option<Target> {
        let mut blank = styk_doc::Obj::new();
        blank.set("keyId", Value::str(""));
        let mut provisional = target(records, "", tick, &Value::object(blank), new_ppu, seed)?;
        provisional.pending_layer = Some(seed);
        Some(provisional)
    }

    /// The commit's `target` argument (`{id, tick, keyId, celId, created, selectable, figure, object}`).
    pub fn commit_target(&self) -> Value {
        debug_assert!(self.pending_layer.is_none());
        let mut o = styk_doc::Obj::new();
        o.set("id", Value::str(&self.layer));
        o.set("tick", Value::Num(self.tick));
        o.set("keyId", Value::str(&self.key));
        o.set("celId", Value::str(&self.cel));
        o.set("selectable", Value::Bool(true));
        if self.created || self.migrated_from.is_some() {
            match &self.migrated_from {
                Some(from) => o.set("migratedFrom", Value::str(from)),
                None => o.set("created", Value::Bool(true)),
            }
            o.set("figure", self.figure.clone());
            o.set("object", self.object.clone());
        }
        Value::object(o)
    }

    /// The cel's definition with its new tiles published: the worker's blob, its bounds and its next revision. The blob is
    /// held as the bytes it is ([`Value::Blob`], the text of a data URL to every reader): no text is made of it here, on
    /// the interface thread, however large the cel; a save writes the bytes as they are.
    pub fn published(figure: &Value, blob: &Arc<[u8]>, bounds: Option<[i64; 4]>, revision: f64) -> Value {
        let mut figure = figure.clone();
        if let Some(asset) = figure.make_obj().and_then(|f| f.get_mut("image_assets")).and_then(Value::make_arr).and_then(|a| a.get_mut(0)).and_then(Value::make_obj) {
            if blob.is_empty() { asset.remove("styk_tiles"); } else { asset.set("styk_tiles", Value::Blob(Arc::new(styk_doc::Blob { prefix: Arc::from(TILES_PREFIX), bytes: blob.clone() }))); }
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
    fn reopening_with_the_same_clock_seed_never_reuses_a_cel() {
        let seed = 41_u64;
        let old = new_cel_id(seed);
        let occupied = new_cel_id(seed.wrapping_add(0x9E37_79B9_7F4A_7C15));
        let mut records = styk_doc::Obj::new();
        records.set("figure_types", Value::array(vec![new_figure(1., &old, 1.), new_figure(2., &occupied, 1.)]));
        let records = Value::object(records);
        let next = unused_cel_id(&records, seed);
        assert_ne!(next, old);
        assert_ne!(next, occupied);
        assert!(figure_of(&records, &next).is_none());
        let provisional = Target::pending(&records, 0., 1., seed).unwrap();
        assert_eq!(next, provisional.cel, "first-layer commit must use the same free identity as its preview");
        assert_eq!(unused_cel_id(&Value::Null, seed), old);
    }

    #[test]
    fn a_published_cel_carries_its_tiles_bounds_and_revision() {
        let figure = new_figure(2.0, "cel-z", 2.0);
        let blob: Arc<[u8]> = Arc::from(&[1u8, 2, 3][..]);
        let out = Target::published(&figure, &blob, Some([0, -64, 64, 128]), 3.0);
        let asset = out.get("image_assets").and_then(|a| a.item(0)).unwrap();
        let tiles = asset.get("styk_tiles").unwrap();
        assert_eq!(tiles.payload_bytes().as_deref(), Some(&[1u8, 2, 3][..]));
        // The worker's bytes themselves: publishing makes no copy or text of them, whatever the cel's size.
        assert!(matches!(tiles, Value::Blob(held) if Arc::ptr_eq(&held.bytes, &blob)));
        assert_eq!(tiles.text().as_deref(), Some("data:application/x-styk-tiles;base64,AQID"), "read as today's data URL");
        assert_eq!(out.path(&["_styk", "drawing", "revision"]).and_then(Value::as_f64), Some(3.0));
        assert_eq!(out.path(&["_styk", "drawing", "bounds", "y"]).and_then(Value::as_f64), Some(-64.0));
    }

    #[test]
    fn a_version_1_cel_migrates_to_a_version_2_cel_that_poses_its_pixels_where_they_were() {
        // A version 1 cel of a 96×64 PNG whose pixel (0, 0) is the drawing's pixel (40, 24), on a moved and turned object.
        let mut v1 = new_figure(3.0, "cel-old", 2.0);
        let o = v1.make_obj().unwrap();
        o.get_mut("_styk").unwrap().make_obj().unwrap().set("drawing", json::parse(br#"{"version":1,"celId":"cel-old","width":200,"height":120,"pixelsPerUnit":2,"origin":{"x":0,"y":0},"crop":{"x":40,"y":24,"width":96,"height":64},"revision":4,"empty":false}"#).unwrap());
        let asset = o.get_mut("image_assets").unwrap().make_arr().unwrap()[0].make_obj().unwrap();
        asset.remove("drawing_anchor");
        asset.set("anchor_start", point(10.0, 5.0));
        asset.set("anchor_end", point(266.0, 5.0));
        let mut object = new_object(3.0, 9.0, 2.0);
        let fields = object.make_obj().unwrap();
        fields.set("root_x", Value::Num(120.0));
        fields.set("angles", Value::array(vec![Value::Num(0.4)]));
        let before = matrix(&v1, &object).unwrap();
        let migrated = migrate(&v1, 7.0, "cel-new").unwrap();
        assert_eq!(migrated.get("figure_type_id").and_then(Value::as_f64), Some(7.0));
        assert_eq!(json::to_string(migrated.path(&["_styk", "drawing"]).unwrap()), r#"{"version":2,"celId":"cel-new","pixelsPerUnit":2,"revision":0,"bounds":null}"#);
        let asset = migrated.get("image_assets").and_then(|a| a.item(0)).unwrap();
        assert_eq!(json::to_string(asset.get("drawing_anchor").unwrap()), r#"{"x":50,"y":29}"#, "anchor_start + crop");
        let after = matrix(&migrated, &object).unwrap();
        // The old PNG's pixel p is the new cel's tile pixel p + crop: both land on the same document point.
        let map = |m: &Matrix, (x, y): (f64, f64)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        for p in [(0.0, 0.0), (95.0, 63.0), (17.0, 40.0)] {
            let (a, b) = (map(&before, p), map(&after, (p.0 + 40.0, p.1 + 24.0)));
            assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9, "{p:?}: {a:?} {b:?}");
        }
        assert!(matches!(source(&v1), Source::Legacy { crop: [40, 24], .. }), "the worker starts from the old PNG at its crop");
    }
}
