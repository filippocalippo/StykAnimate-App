//! Build's fill against what the JavaScript answered for the same outlines: the closed shapes found (joints, outline
//! points and area, number for number), the shape the bucket takes at each point, and the fill a click picks.
//!
//! The fixtures under `tests/fixtures/fill/` were recorded once, from `main` at commit 6c05f59d (Node v24.11.0), by a
//! script kept outside the repository. The outlines are those of real figures as the engine evaluated them (the
//! bucket test's square and six rig examples) and shapes written for the awkward cases: a shape touching itself, nested
//! shapes (apart and joined by a stroke), shared edges, points on an edge and on a corner, open chains, curves, hidden
//! and circle strokes, ends just inside and just outside the merging distance, a joint with 70 strokes, overlapping
//! strokes, tiny and thin shapes and overlapping fills. For each, the script wrote the outline as JSON, read it back, and
//! recorded `enclosedRegions`, `bucketRegion` and `pickFigureFill` of `src/builder-fill.mjs` at every query point (a
//! grid over the outline, every stroke's start and midpoint, and the points the case names). From then on the
//! recordings are frozen: when the fill changes on purpose, change this test's expectations, not the recording.

use std::path::Path;

use styk_doc::{Obj, Value};
use styk_edit::fill::{self, FillPolygon, Point, Region, Stroke};

fn point(value: &Value) -> Point {
    Point {
        x: value.get("x").unwrap().as_f64().unwrap(),
        y: value.get("y").unwrap().as_f64().unwrap(),
    }
}

fn points(value: &Value) -> Vec<Point> {
    value
        .elements()
        .unwrap()
        .iter()
        .map(|p| point(&p))
        .collect()
}

fn region_value(region: &Region) -> Value {
    let mut object = Obj::new();
    object.set("ids", Value::nums(&region.ids));
    let points = region.points.iter().map(|p| {
        let mut point = Obj::new();
        point.set("x", Value::Num(p.x));
        point.set("y", Value::Num(p.y));
        Value::object(point)
    });
    object.set("points", Value::array(points.collect()));
    object.set("area", Value::Num(region.area));
    Value::object(object)
}

fn index_value(index: Option<usize>) -> Value {
    index.map_or(Value::Null, |i| Value::Num(i as f64))
}

#[test]
fn every_recorded_outline_gives_the_recorded_shapes_bucket_and_picks() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fill");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    assert!(files.len() >= 40, "the recorded outlines are there");
    let mut failures = Vec::new();
    let (mut shapes, mut inside, mut picked) = (0, 0, 0);
    for file in &files {
        let case = styk_doc::json::parse(&std::fs::read(file).unwrap()).unwrap();
        let name = case.get("name").unwrap().as_str().unwrap().to_owned();
        let geometry = case.get("geometry").unwrap();
        let segments: Vec<Value> = geometry
            .get("segments")
            .unwrap()
            .elements()
            .unwrap()
            .iter()
            .collect();
        let lists: Vec<Option<Vec<Point>>> = segments
            .iter()
            .map(|s| s.get("points").map(points))
            .collect();
        let strokes: Vec<Stroke> = segments
            .iter()
            .zip(&lists)
            .map(|(s, list)| {
                let seg = s.get("seg").unwrap();
                Stroke {
                    start_id: seg.get("parent_id").unwrap().as_f64().unwrap(),
                    end_id: seg.get("segment_id").unwrap().as_f64().unwrap(),
                    start: point(s.get("start").unwrap()),
                    end: point(s.get("end").unwrap()),
                    points: list.as_deref(),
                    visible: seg.get("visible").and_then(Value::as_bool) != Some(false),
                    primitive_code: seg
                        .get("primitive_code")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                }
            })
            .collect();
        let outlines: Vec<Vec<Point>> = geometry
            .get("polys")
            .unwrap()
            .elements()
            .unwrap()
            .iter()
            .map(|p| points(p.get("points").unwrap()))
            .collect();
        let polygons: Vec<FillPolygon> = geometry
            .get("polys")
            .unwrap()
            .elements()
            .unwrap()
            .iter()
            .zip(&outlines)
            .map(|(p, outline)| FillPolygon {
                points: outline,
                z: p.get("z").unwrap().as_f64().unwrap(),
                alpha: p.get("alpha").and_then(Value::as_f64).unwrap_or(f64::NAN),
                culled: p.get("culled").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect();
        let queries = points(case.get("queries").unwrap());
        let expected = case.get("expected").unwrap();

        let regions = fill::enclosed_regions(&strokes);
        let found =
            styk_doc::json::to_string(&Value::array(regions.iter().map(region_value).collect()));
        let recorded = styk_doc::json::to_string(expected.get("regions").unwrap());
        if found != recorded {
            failures.push(format!(
                "{name}: shapes\n  found:    {}\n  recorded: {}",
                &found[..found.len().min(400)],
                &recorded[..recorded.len().min(400)]
            ));
        }
        let bucket = Value::array(
            queries
                .iter()
                .map(|q| index_value(fill::region_at(&regions, *q)))
                .collect(),
        );
        if styk_doc::json::to_string(&bucket)
            != styk_doc::json::to_string(expected.get("bucket").unwrap())
        {
            failures.push(format!("{name}: the bucket's shape at the query points"));
        }
        let picks = Value::array(
            queries
                .iter()
                .map(|q| index_value(fill::fill_at(&polygons, *q)))
                .collect(),
        );
        if styk_doc::json::to_string(&picks)
            != styk_doc::json::to_string(expected.get("pick").unwrap())
        {
            failures.push(format!("{name}: the fill picked at the query points"));
        }
        shapes += regions.len();
        inside += queries
            .iter()
            .filter(|q| fill::region_at(&regions, **q).is_some())
            .count();
        picked += queries
            .iter()
            .filter(|q| fill::fill_at(&polygons, **q).is_some())
            .count();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // The recording found this many: a fixture that lost its cases would pass the comparison above vacuously.
    assert_eq!((shapes, inside, picked), (127, 2744, 765));
}

#[test]
fn a_point_on_the_outline_follows_the_ray_cast() {
    let square = [
        Point { x: 0.0, y: 0.0 },
        Point { x: 80.0, y: 0.0 },
        Point { x: 80.0, y: 80.0 },
        Point { x: 0.0, y: 80.0 },
    ];
    // The left and top edges count as inside, the right and bottom as outside: the even-odd ray cast's half-open rule.
    assert!(fill::point_in_fill(&square, Point { x: 0.0, y: 40.0 }));
    assert!(!fill::point_in_fill(&square, Point { x: 80.0, y: 40.0 }));
    assert!(fill::point_in_fill(&square, Point { x: 40.0, y: 0.0 }));
    assert!(!fill::point_in_fill(&square, Point { x: 40.0, y: 80.0 }));
    assert!(!fill::point_in_fill(&[], Point { x: 0.0, y: 0.0 }));
}
