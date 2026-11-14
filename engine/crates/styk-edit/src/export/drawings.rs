//! Drawing cels made ordinary pictures for a Pivot file, which cannot carry tile blobs: `flattenDrawingFigures` of
//! `src/drawing-flatten.mjs`, which today's app runs on the codec request the engine makes ([`super::Exported::drawings`]).
//!
//! Each version 2 drawing figure becomes a sprite whose PNG covers the cel's artwork at its own resolution (the largest
//! reduced level that fits [`MAX_PIXELS`] past it), with its anchor moved into the picture's pixels, so it is placed
//! exactly where the cel was. Version 1 cels keep their PNG. The movieclip documents a figure or the document holds are
//! flattened the same way.

use styk_doc::{Blob, Obj, Value};
use styk_drawing::tiles::{Tile, TileStore};
use std::sync::Arc;

use crate::EditError;

/// The flattened picture's pixel limit (`flattenedDrawingPNG`'s `maxPixels`): a larger cel takes its largest reduced
/// level that fits, at most four halvings down.
pub const MAX_PIXELS: i64 = 16 * 1024 * 1024;

/// The 1×1 transparent carrier a cel with no artwork keeps (`EMPTY_PNG`).
const EMPTY_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";

/// What [`flatten_drawings`] did: the figures flattened, and how many of them took a reduced level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flattened {
    pub drawings: usize,
    pub downsampled: usize,
}

/// A flattened cel: its PNG, its size, the reduction (`scale`, a power of two) and where its pixel (0, 0) is in the
/// cel's pixels.
struct Flat {
    png: Vec<u8>,
    width: i64,
    height: i64,
    scale: i64,
    x: i64,
    y: i64,
    level: usize,
}

fn invalid(key: &str) -> EditError {
    EditError::Invalid(key.into())
}

fn num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

/// A number as JSON keeps it: what is not finite is written `null`, as `JSON.stringify` does.
fn number(value: f64) -> Value {
    if value.is_finite() { Value::Num(value) } else { Value::Null }
}

fn point(x: f64, y: f64) -> Value {
    let mut point = Obj::new();
    point.set("x", number(x));
    point.set("y", number(y));
    Value::object(point)
}

/// `flattenedDrawingPNG({store})`: the cel's artwork as one PNG, or nothing when the cel has none.
fn flattened(store: &TileStore) -> Option<Flat> {
    let bounds = store.bounds()?;
    let mut level = None;
    let mut k = 0;
    while (bounds.width * bounds.height) as f64 / (1u64 << (2 * k)) as f64 > MAX_PIXELS as f64 && k < 4 {
        k += 1;
        level = Some(styk_drawing::levels::level_store(store, k));
    }
    let level = level.as_ref().unwrap_or(store);
    let f = 1i64 << k;
    let x = bounds.x.div_euclid(f);
    let y = bounds.y.div_euclid(f);
    let ceil = |value: i64| -(-value).div_euclid(f);
    let width = (ceil(bounds.x + bounds.width) - x).max(1);
    let height = (ceil(bounds.y + bounds.height) - y).max(1);
    let pixels = level.read_rect(x, y, width, height);
    let png = styk_drawing::png::encode_drawing_png(&pixels, width as usize, height as usize);
    Some(Flat { png, width, height, scale: f, x: x * f, y: y * f, level: k })
}

/// The cel's tiles as its `styk_tiles` holds them (`decodeTileBlob`, `tileStoreFromList`).
fn tiles(asset: &Value) -> Result<TileStore, EditError> {
    let mut store = TileStore::new();
    let Some(field) = asset.get("styk_tiles").filter(|field| field.truthy()) else { return Ok(store) };
    let bytes = field.payload_bytes().ok_or_else(|| invalid("errors.drawingModel.invalidDrawingTileBlob"))?;
    let decoded = styk_drawing::codec::decode_tile_blob(&bytes, None, styk_drawing::codec::TILE_BLOB_MAX_PIXELS as f64).map_err(|error| invalid(&error.to_string()))?;
    for tile in decoded {
        store.insert(Tile::new(tile.tx, tile.ty, tile.pixels));
    }
    Ok(store)
}

/// One figure: flattened when it is a version 2 drawing. Returns whether it was, and whether it took a reduced level.
fn flatten_figure(figure: &mut Value) -> Result<Option<bool>, EditError> {
    let drawing = figure.path(&["_styk", "drawing", "version"]).and_then(Value::as_f64) == Some(2.0);
    let Some(asset) = figure.get("image_assets").and_then(|assets| assets.item(0)).filter(|asset| asset.truthy()) else { return Ok(None) };
    if !drawing {
        return Ok(None);
    }
    let anchor = asset.get("drawing_anchor").filter(|anchor| !anchor.is_null()).or_else(|| asset.get("anchor_start").filter(|anchor| !anchor.is_null())).cloned();
    let (ax, ay) = anchor.map_or((0.0, 0.0), |anchor| (num(&anchor, "x").unwrap_or(f64::NAN), num(&anchor, "y").unwrap_or(f64::NAN)));
    let flat = flattened(&tiles(&asset)?);
    let downsampled = flat.as_ref().is_some_and(|flat| flat.level > 0);
    let Some(asset) = figure.make_obj().and_then(|figure| figure.get_mut("image_assets")).and_then(Value::make_arr).and_then(|assets| assets.get_mut(0)).and_then(Value::make_obj) else { return Ok(None) };
    match flat {
        Some(flat) => {
            let angle = asset.get("anchor_angle_rad").and_then(Value::as_f64).unwrap_or(0.0);
            let length = asset.get("anchor_length").and_then(Value::as_f64).unwrap_or(f64::NAN);
            let start = (ax - flat.x as f64, ay - flat.y as f64);
            asset.set("data_url", Value::Blob(Arc::new(Blob { prefix: Arc::from("data:image/png;base64,"), bytes: Arc::from(flat.png) })));
            asset.set("width", Value::Num(flat.width as f64));
            asset.set("height", Value::Num(flat.height as f64));
            asset.set("display_width", Value::Num((flat.width * flat.scale) as f64));
            asset.set("display_height", Value::Num((flat.height * flat.scale) as f64));
            asset.set("anchor_start", point(start.0, start.1));
            asset.set("anchor_end", point(start.0 + length * styk_math::cos(angle), start.1 + length * styk_math::sin(angle)));
        }
        None => {
            asset.set("data_url", Value::str(EMPTY_PNG));
            for key in ["width", "height", "display_width", "display_height"] {
                asset.set(key, Value::Num(1.0));
            }
        }
    }
    asset.remove("styk_tiles");
    asset.remove("drawing_anchor");
    if let Some(styk) = figure.make_obj().and_then(|figure| figure.get_mut("_styk")).and_then(Value::make_obj) {
        styk.remove("drawing");
    }
    Ok(Some(downsampled))
}

/// `flattenDrawingFigures(document)`: every version 2 drawing figure of `document` and of the movieclip documents it holds,
/// made an ordinary sprite placed where the cel was. `stop` is asked between figures; a stopped flattening answers
/// [`super::CANCELLED`].
pub fn flatten_drawings(document: &mut Value, stop: &dyn Fn() -> bool) -> Result<Flattened, EditError> {
    let mut done = Flattened::default();
    flatten_into(document, stop, &mut done)?;
    Ok(done)
}

fn flatten_into(document: &mut Value, stop: &dyn Fn() -> bool, done: &mut Flattened) -> Result<(), EditError> {
    let count = document.get("figure_types").and_then(Value::array_len).unwrap_or(0);
    for index in 0..count {
        if stop() {
            return Err(invalid(super::CANCELLED));
        }
        let Some(figure) = document.make_obj().and_then(|document| document.get_mut("figure_types")).and_then(Value::make_arr).and_then(|figures| figures.get_mut(index)) else { continue };
        if let Some(downsampled) = flatten_figure(figure)? {
            done.drawings += 1;
            done.downsampled += usize::from(downsampled);
        }
        if figure.path(&["_styk", "movieclip", "document"]).is_some_and(Value::truthy)
            && let Some(inner) = figure.make_obj().and_then(|f| f.get_mut("_styk")).and_then(Value::make_obj).and_then(|s| s.get_mut("movieclip")).and_then(Value::make_obj).and_then(|m| m.get_mut("document"))
        {
            flatten_into(inner, stop, done)?;
        }
    }
    if document.path(&["_styk", "movieclipSource", "document"]).is_some_and(Value::truthy)
        && let Some(inner) = document.make_obj().and_then(|d| d.get_mut("_styk")).and_then(Value::make_obj).and_then(|s| s.get_mut("movieclipSource")).and_then(Value::make_obj).and_then(|m| m.get_mut("document"))
    {
        flatten_into(inner, stop, done)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_doc::json;
    use styk_drawing::tiles::TILE;

    /// A version 2 cel figure whose tiles are `tiles` (tile coordinates and a colour each), anchored at `anchor`.
    fn cel(tiles: &[(i32, i32, [u8; 4])], anchor: (f64, f64)) -> Value {
        let mut encoder = styk_drawing::codec::TileEncoder::new();
        let encoded: Vec<_> = tiles.iter().map(|&(tx, ty, colour)| {
            let pixels: Vec<u8> = (0..TILE * TILE).flat_map(|i| if i % 3 == 0 { colour } else { [0; 4] }).collect();
            styk_drawing::codec::EncodedTile { tx, ty, png: encoder.encode(&pixels) }
        }).collect();
        let blob = styk_drawing::codec::assemble_tile_blob(&encoded).unwrap();
        let mut url = b"data:application/x-styk-tiles;base64,".to_vec();
        json::base64_into(&blob, &mut url);
        let text = format!(r#"{{"figure_type_id":4,"name":"Drawing","segments":[{{"segment_id":1,"length":256,"segment_type":"image"}}],"image_assets":[{{"kind":"image","mime_type":"image/png","width":1,"height":1,"data_url":"{EMPTY_PNG}","anchor_start":{{"x":{0},"y":{1}}},"anchor_end":{{"x":{2},"y":{1}}},"anchor_length":256,"anchor_angle_rad":0,"display_width":1,"display_height":1,"drawing_anchor":{{"x":{0},"y":{1}}},"styk_tiles":"{3}"}}],"_styk":{{"sourceName":"Drawing","drawing":{{"version":2,"celId":"cel-a","pixelsPerUnit":1,"revision":3,"bounds":null}}}}}}"#,
            anchor.0, anchor.1, anchor.0 + 256.0, std::str::from_utf8(&url).unwrap());
        json::parse(text.as_bytes()).unwrap()
    }

    fn document(figures: Vec<Value>) -> Value {
        let mut document = Obj::new();
        document.set("figure_types", Value::array(figures));
        Value::object(document)
    }

    #[test]
    fn a_cel_becomes_a_picture_of_its_artwork_placed_where_it_was() {
        let mut doc = document(vec![cel(&[(1, 2, [255, 0, 0, 255]), (3, 2, [0, 0, 255, 128])], (10.0, -5.0))]);
        assert_eq!(flatten_drawings(&mut doc, &|| false).unwrap(), Flattened { drawings: 1, downsampled: 0 });
        let figure = doc.get("figure_types").and_then(|f| f.item(0)).unwrap();
        assert!(figure.path(&["_styk", "drawing"]).is_none(), "an ordinary sprite now");
        let asset = figure.get("image_assets").and_then(|a| a.item(0)).unwrap();
        assert!(asset.get("styk_tiles").is_none() && asset.get("drawing_anchor").is_none());
        // The artwork spans tiles (1, 2) to (3, 2); its first pixel is at x 64, y 128 and every third pixel of a tile is painted.
        let (x, y) = (64, 128);
        let (width, height) = (asset.get("width").and_then(Value::as_f64).unwrap(), asset.get("height").and_then(Value::as_f64).unwrap());
        assert_eq!((width, height), (3.0 * 64.0, 64.0), "the artwork's bounds");
        assert_eq!(asset.get("display_width").and_then(Value::as_f64), Some(width));
        assert_eq!(json::to_string(asset.get("anchor_start").unwrap()), format!(r#"{{"x":{},"y":{}}}"#, 10 - x, -5 - y), "the drawing anchor in the picture's pixels");
        assert_eq!(json::to_string(asset.get("anchor_end").unwrap()), format!(r#"{{"x":{},"y":{}}}"#, 10 - x + 256, -5 - y));
        let png = styk_drawing::png::decode_png(&asset.get("data_url").and_then(Value::payload_bytes).unwrap(), None).unwrap();
        assert_eq!((png.width, png.height), (width as usize, height as usize));
        let at = |px: usize, py: usize| &png.pixels[(py * png.width + px) * 4..][..4];
        assert_eq!(at(0, 0), [255, 0, 0, 255]);
        assert_eq!(at(128, 0), [0, 0, 255, 128], "the third tile, two tiles on");
        assert_eq!(at(64, 0), [0, 0, 0, 0], "the empty tile between");
        assert!(asset.get("data_url").and_then(Value::text).is_some_and(|text| text.starts_with("data:image/png;base64,")));
    }

    #[test]
    fn an_empty_cel_keeps_the_transparent_carrier_and_version_1_cels_are_left_alone() {
        let mut v1 = cel(&[], (0.0, 0.0));
        v1.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().set("drawing", json::parse(br#"{"version":1,"celId":"cel-b"}"#).unwrap());
        let mut doc = document(vec![cel(&[], (0.0, 0.0)), v1.clone()]);
        assert_eq!(flatten_drawings(&mut doc, &|| false).unwrap().drawings, 1);
        let empty = doc.get("figure_types").and_then(|f| f.item(0)).unwrap();
        let asset = empty.get("image_assets").and_then(|a| a.item(0)).unwrap();
        assert_eq!(asset.get("data_url").and_then(Value::as_str), Some(EMPTY_PNG));
        assert_eq!(asset.get("width").and_then(Value::as_f64), Some(1.0));
        assert_eq!(doc.get("figure_types").and_then(|f| f.item(1)).unwrap(), v1, "a version 1 cel keeps its PNG and metadata");
    }

    #[test]
    fn the_cels_of_a_movieclip_and_of_its_source_document_are_flattened_too_and_a_stop_is_heard() {
        let inner = document(vec![cel(&[(0, 0, [1, 2, 3, 255])], (0.0, 0.0))]);
        let mut clip = cel(&[], (0.0, 0.0));
        clip.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().remove("drawing");
        let mut movieclip = Obj::new();
        movieclip.set("document", inner.clone());
        clip.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().set("movieclip", Value::object(movieclip));
        let mut doc = document(vec![clip]);
        let mut source = Obj::new();
        source.set("document", inner);
        let mut styk = Obj::new();
        styk.set("movieclipSource", Value::object(source));
        doc.make_obj().unwrap().set("_styk", Value::object(styk));
        assert!(matches!(flatten_drawings(&mut doc.clone(), &|| true), Err(EditError::Invalid(message)) if message == super::super::CANCELLED));
        assert_eq!(flatten_drawings(&mut doc, &|| false).unwrap().drawings, 2);
        assert!(doc.path(&["_styk", "movieclipSource", "document", "figure_types"]).and_then(|f| f.item(0)).unwrap().path(&["_styk", "drawing"]).is_none());
    }

    #[test]
    fn a_cel_past_the_pixel_limit_is_written_at_its_largest_reduced_level_that_fits() {
        // Two painted tiles 4096 pixels apart: 4160 pixels square of artwork, more than 16 Mpx, so half the size (one level).
        let mut doc = document(vec![cel(&[(0, 0, [9, 9, 9, 255]), (64, 64, [9, 9, 9, 255])], (0.0, 0.0))]);
        assert_eq!(flatten_drawings(&mut doc, &|| false).unwrap(), Flattened { drawings: 1, downsampled: 1 });
        let figure = doc.get("figure_types").and_then(|f| f.item(0)).unwrap();
        let asset = figure.get("image_assets").and_then(|a| a.item(0)).unwrap();
        let width = asset.get("width").and_then(Value::as_f64).unwrap();
        assert!(width * width <= MAX_PIXELS as f64 && width > 2000.0, "{width}");
        assert_eq!(asset.get("display_width").and_then(Value::as_f64), Some(width * 2.0), "shown at the cel's size");
    }
}
