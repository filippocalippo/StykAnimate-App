//! Build's paint bucket and fill pick against today's: the engine's port (`styk_eval::picking`'s `enclosed_regions`,
//! `bucket_region`, `pick_fill`) finds the same closed regions, with the same handles in the same order and areas equal to
//! the bit, picks the same region under each probe and the same fill under each press as `src/builder-fill.mjs`
//! (`tests/support/builder-fill-reference.mjs` runs it in Node on outlines it makes: squares, shared sides, loose strokes,
//! hidden parts and circles, curves, ends that nearly meet, a jittered lattice, random crossings, stacked fills).
#![cfg(feature = "engine")]
use std::process::Command;
use styk_core::engine::picking::{bucket_region, enclosed_regions, pick_fill, FillEdge, FillShape};
use styk_core::engine::{json, Value};

fn reference() -> Value {
    let output = Command::new("node").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/builder-fill-reference.mjs")).output().expect("Node is a required source-parity prerequisite");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    json::parse(&output.stdout).unwrap()
}

fn pair(value: &Value) -> [f64; 2] {
    let numbers = value.numbers().expect("a point");
    [numbers[0], numbers[1]]
}

fn points(value: Option<&Value>) -> Vec<[f64; 2]> {
    value.and_then(Value::elements).map(|items| items.iter().map(|p| pair(&p)).collect()).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

#[test]
fn the_bucket_and_the_fill_pick_match_today_on_every_outline() {
    let cases = reference();
    let cases: Vec<Value> = cases.elements().unwrap().iter().collect();
    assert_eq!(cases.len(), 8);
    let mut regions_seen = 0;
    for case in &cases {
        let name = case.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
        // What `fill_edges` keeps of a figure's rows: its visible round and square lines.
        let edges: Vec<FillEdge> = case.get("segments").unwrap().elements().unwrap().iter()
            .filter(|row| row.get("visible").and_then(Value::as_bool) == Some(true) && matches!(number(row, "code") as u8, 0 | 6))
            .map(|row| FillEdge { start: pair(row.get("start").unwrap()), end: pair(row.get("end").unwrap()), points: points(row.get("points")), start_id: number(&row, "startId") as u32, end_id: number(&row, "endId") as u32 })
            .collect();
        let regions = enclosed_regions(&edges);
        let today: Vec<Value> = case.get("regions").unwrap().elements().unwrap().iter().collect();
        assert_eq!(regions.len(), today.len(), "{name}: {} regions against today's {}", regions.len(), today.len());
        for (at, (mine, theirs)) in regions.iter().zip(&today).enumerate() {
            let ids: Vec<u32> = theirs.get("ids").unwrap().numbers().unwrap().iter().map(|id| *id as u32).collect();
            assert_eq!(mine.ids, ids, "{name}[{at}]: the handles, in order");
            assert_eq!(mine.area.to_bits(), number(theirs, "area").to_bits(), "{name}[{at}]: the area, to the bit");
            assert_eq!(mine.points, points(theirs.get("points")), "{name}[{at}]: the boundary");
        }
        regions_seen += regions.len();
        let probes = points(case.get("probes"));
        let buckets = case.get("buckets").unwrap().numbers().unwrap();
        let picks = case.get("picks").unwrap().numbers().unwrap();
        let polys: Vec<(u32, Vec<[f64; 2]>, f64, f64, bool)> = case.get("polys").unwrap().elements().unwrap().iter()
            .map(|p| (number(&p, "index") as u32, points(p.get("points")), number(&p, "z"), number(&p, "alpha"), p.get("culled").and_then(Value::as_bool) == Some(true))).collect();
        let shapes: Vec<FillShape<'_>> = polys.iter().map(|(index, points, z, alpha, culled)| FillShape { index: *index, points, z: *z, alpha: *alpha, culled: *culled }).collect();
        for (at, probe) in probes.iter().enumerate() {
            let found = bucket_region(&regions, *probe).map_or(-1.0, |region| regions.iter().position(|r| std::ptr::eq(r, region)).unwrap() as f64);
            assert_eq!(found, buckets[at], "{name}: the region under probe {at} {probe:?}");
            assert_eq!(pick_fill(&shapes, *probe).map_or(-1.0, f64::from), picks[at], "{name}: the fill under probe {at} {probe:?}");
        }
    }
    assert!(regions_seen >= 20, "the outlines hold enough faces to mean something: {regions_seen}");
}
