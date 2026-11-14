//! Build Figure's helpers that need no open document: the rig examples ([`styk_edit::rig_examples`]) and the fill
//! ([`styk_edit::fill`]). Plain calls on the interface thread; `src/engine/engine-build.mjs` is their caller.

use styk_edit::fill::{self, FillPolygon, Point, Region, Stroke};
use styk_edit::rig_examples;
use wasm_bindgen::prelude::*;

/// The gallery's examples as JSON: `[{id, name, description?, control}, …]` in the order it lists them.
#[wasm_bindgen]
pub fn rig_examples() -> String {
    let mut out = String::from("[");
    for (i, example) in rig_examples::gallery().enumerate() {
        let mut entry = styk_doc::Obj::new();
        entry.set("id", styk_doc::Value::str(example.id));
        entry.set("name", styk_doc::Value::str(example.name));
        if let Some(description) = example.description {
            entry.set("description", styk_doc::Value::str(description));
        }
        entry.set("control", styk_doc::Value::Num(example.control as f64));
        if i > 0 {
            out.push(',');
        }
        out.push_str(&styk_doc::json::to_string(&styk_doc::Value::object(entry)));
    }
    out.push(']');
    out
}

/// The document of the example `id` as JSON text (`styk_edit::rig_examples::document`), or `undefined` for an id
/// no example has.
#[wasm_bindgen]
pub fn rig_example_document(id: &str) -> Option<String> {
    rig_examples::document_json(id)
}

fn point(words: &[f64], at: usize) -> Point {
    Point {
        x: words[at],
        y: words[at + 1],
    }
}

/// The strokes packed by `engine-build.mjs`: per segment `visible (1 or 0), primitive code, parent id, segment id,
/// start x, start y, end x, end y, n`, then `n` points as x, y (`n` is -1 for a segment without a point list).
fn strokes(words: &[f64]) -> Result<Vec<(usize, Option<(usize, usize)>)>, JsError> {
    let (mut list, mut at) = (Vec::new(), 0);
    while at < words.len() {
        if at + 9 > words.len() {
            return Err(JsError::new("a stroke is cut short"));
        }
        let count = words[at + 8];
        let points = if count < 0.0 {
            None
        } else {
            // At most the points the rest of the words can hold (this also refuses NaN).
            if !(count <= ((words.len() - at - 9) / 2) as f64) {
                return Err(JsError::new("a stroke's points are cut short"));
            }
            Some((at + 9, count as usize))
        };
        list.push((at, points));
        at += 9 + points.map_or(0, |(_, count)| count * 2);
    }
    Ok(list)
}

/// The closed shapes of one figure's outline (`styk_edit::fill::enclosed_regions`), held for the bucket's questions
/// while that outline is on show.
#[wasm_bindgen]
pub struct FillRegions {
    regions: Vec<Region>,
}

#[wasm_bindgen]
impl FillRegions {
    /// The shapes `strokes` (packed as above) enclose.
    #[wasm_bindgen(constructor)]
    pub fn new(words: &[f64]) -> Result<FillRegions, JsError> {
        let list = strokes(words)?;
        let lists: Vec<Option<Vec<Point>>> = list
            .iter()
            .map(|(_, points)| {
                points.map(|(from, count)| (0..count).map(|i| point(words, from + i * 2)).collect())
            })
            .collect();
        let strokes: Vec<Stroke> = list
            .iter()
            .zip(&lists)
            .map(|((at, _), points)| Stroke {
                visible: words[*at] != 0.0,
                primitive_code: words[at + 1],
                start_id: words[at + 2],
                end_id: words[at + 3],
                start: point(words, at + 4),
                end: point(words, at + 6),
                points: points.as_deref(),
            })
            .collect();
        Ok(FillRegions {
            regions: fill::enclosed_regions(&strokes),
        })
    }

    /// How many shapes there are.
    pub fn count(&self) -> usize {
        self.regions.len()
    }

    /// The index of the shape the bucket fills at (`x`, `y`), or -1 when the point is in none.
    pub fn at(&self, x: f64, y: f64) -> i32 {
        fill::region_at(&self.regions, Point { x, y }).map_or(-1, |i| i as i32)
    }

    /// Shape `index` packed: the number of joints, the joint ids, the area, then the outline's points as x, y.
    pub fn region(&self, index: usize) -> Result<Vec<f64>, JsError> {
        let region = self
            .regions
            .get(index)
            .ok_or_else(|| JsError::new("no such shape"))?;
        let mut words = Vec::with_capacity(2 + region.ids.len() + region.points.len() * 2);
        words.push(region.ids.len() as f64);
        words.extend_from_slice(&region.ids);
        words.push(region.area);
        for p in &region.points {
            words.push(p.x);
            words.push(p.y);
        }
        Ok(words)
    }
}

/// The fill a click at (`x`, `y`) picks (`styk_edit::fill::fill_at`): its index among `polygons`, or -1. `polygons` is
/// packed per fill as `culled (1 or 0), alpha, z, n`, then `n` points as x, y.
#[wasm_bindgen]
pub fn fill_at(words: &[f64], x: f64, y: f64) -> Result<i32, JsError> {
    let (mut heads, mut at) = (Vec::new(), 0);
    while at < words.len() {
        if at + 4 > words.len() {
            return Err(JsError::new("a fill is cut short"));
        }
        let count = words[at + 3];
        if !(count >= 0.0 && count <= ((words.len() - at - 4) / 2) as f64) {
            return Err(JsError::new("a fill's points are cut short"));
        }
        let count = count as usize;
        heads.push((at, count));
        at += 4 + count * 2;
    }
    let outlines: Vec<Vec<Point>> = heads
        .iter()
        .map(|&(at, count)| (0..count).map(|i| point(words, at + 4 + i * 2)).collect())
        .collect();
    let polygons: Vec<FillPolygon> = heads
        .iter()
        .zip(&outlines)
        .map(|(&(at, _), points)| FillPolygon {
            culled: words[at] != 0.0,
            alpha: words[at + 1],
            z: words[at + 2],
            points,
        })
        .collect();
    Ok(fill::fill_at(&polygons, Point { x, y }).map_or(-1, |i| i as i32))
}
