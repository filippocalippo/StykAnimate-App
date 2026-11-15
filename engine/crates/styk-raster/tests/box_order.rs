//! The faces of box figures are drawn in the order a depth test shows them (docs/engine/boxes.md, "The order of the parts" and
//! "Drawing"): shapes these tests make, each face a flat colour of its own, drawn through the engine's evaluation, draw list and this
//! CPU rasterizer, against a picture the test works out itself by casting a ray through every pixel. Each case is one that ordering
//! by the depth of the boxes' centres drew wrong: a coat around a box, a small box in front of a long one whose centre is nearer, a
//! long box across another at a three-quarter view; boxes that touch keep their order while another part swings; three boxes in a
//! circle, where no order is right, are wrong where one pair of them overlaps and nowhere else. Nothing of any game: the shapes and
//! the colours are the test's.

use styk_raster::{Edges, ViewParams};

/// Scene units a texel, and the size of the picture (scene units and pixels alike).
const UNIT: f64 = 4.0;
const SIZE: u32 = 200;
/// The figure's origin on the stage.
const ROOT: [f64; 2] = [100.0, 110.0];

/// A box of a test shape, in texels of the model: its minimum corner, its size and its own rotation about its centre (degrees, as
/// the stored form's `rotation`).
#[derive(Clone, Copy)]
struct Cube {
    origin: [f64; 3],
    size: [f64; 3],
    rotation: [f64; 3],
}

const fn cube(origin: [f64; 3], size: [f64; 3]) -> Cube {
    Cube { origin, size, rotation: [0.0; 3] }
}

/// The face names of the stored form, in the order of `styk_eval::boxes::Face::ALL`.
const FACES: [&str; 6] = ["front", "back", "right", "left", "top", "bottom"];

/// The flat colour of face `face` (an index into [`FACES`]) of the `at`th cube of a shape, counting every part's.
fn colour(at: usize, face: usize) -> [u8; 3] {
    [(30 + 60 * at) as u8, (20 + 40 * face) as u8, 128]
}

/// Where the picture of face `face` of the `at`th cube lies in the texture: a block of two texels of its colour.
fn picture_at(at: usize, face: usize) -> [u32; 2] {
    let n = (6 * at + face) as u32;
    [(n % 16) * 4, (n / 16) * 4]
}

/// The texture: every face's block in its colour.
fn texture(cubes: usize) -> String {
    let mut picture = image::RgbaImage::new(64, 64);
    for at in 0..cubes {
        for face in 0..6 {
            let ([u, v], [r, g, b]) = (picture_at(at, face), colour(at, face));
            for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                picture.put_pixel(u + x, v + y, image::Rgba([r, g, b, 255]));
            }
        }
    }
    let mut png = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64(&png))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (k, &b)| n | (b as u32) << (16 - 8 * k));
        for k in 0..4 {
            out.push(if k <= chunk.len() { TABLE[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A shape: its parts, each hanging from the figure's root, each with its cubes.
type Shape = Vec<Vec<Cube>>;

/// The document of `shape` drawn at `facing` with 16 views a turn, one key a pose: `swings[key]` each part's swing in degrees, its
/// angles at rest in its view plus that (the rest angles come from a first reading of the same document).
fn document(shape: &Shape, facing: f64, swings: &[Vec<f64>]) -> styk_eval::doc::Document {
    let read = |angles: &[Vec<f64>]| styk_eval::open_bytes(document_json(shape, facing, angles).as_bytes(), "json", "order").expect("the test's document opens");
    let first = read(&vec![vec![0.0; shape.len()]; swings.len()]);
    assert!(first.notes.iter().all(|note| !note.contains("box")), "the shape is read as a box figure: {:?}", first.notes);
    let figure = first.figure(1).expect("the figure");
    let pose = first.keyframes[0].objects[0].box_pose.clone();
    let mut rest = vec![0.0; shape.len()];
    styk_eval::boxes::rest_angles(figure, pose.as_deref(), 1.0, false, &mut rest);
    let angles: Vec<Vec<f64>> = swings.iter().map(|swing| rest.iter().zip(swing).map(|(r, s)| r + s.to_radians()).collect()).collect();
    read(&angles)
}

fn document_json(shape: &Shape, facing: f64, angles: &[Vec<f64>]) -> String {
    let mut at = 0;
    let segments: Vec<String> = shape
        .iter()
        .enumerate()
        .map(|(part, cubes)| {
            let cubes: Vec<String> = cubes
                .iter()
                .map(|c| {
                    let faces: Vec<String> = FACES.iter().enumerate().map(|(face, name)| format!(r#""{name}":{{"uv":{:?},"size":[2,2]}}"#, picture_at(at, face))).collect();
                    at += 1;
                    format!(r#"{{"origin":{:?},"size":{:?},"rotation":{:?},"uv":{{{}}}}}"#, c.origin, c.size, c.rotation, faces.join(","))
                })
                .collect();
            // The part turns about the middle of its first cube, its bone pointing up from there.
            let c = cubes_middle(&shape[part][0]);
            format!(
                r#"{{"segment_id":{id},"parent_id":0,"length":10,"angle_rad":0,"thickness":0,"bend_rad":0,"primitive_code":2,"segment_type":"image","segment_kind":"image","extra_u16":0,"extra_u8_a":0,"extra_u8_b":0,"aux_code":0,"flags":2,"color_rgb":[0,0,0],"transparency":0,"visible":true,"z_order":{id},"name":"Part {id}","_stykBox":{{"pivot":{:?},"end":{:?},"cubes":[{}]}}}}"#,
                c,
                [c[0], c[1] + 4.0, c[2]],
                cubes.join(","),
                id = part + 1,
            )
        })
        .collect();
    let figure = format!(
        r#"{{"figure_type_id":1,"name":"Shape","segment_count":{},"segments":[{}],"image_assets":[{{"kind":"image","asset_index":0,"table_index":0,"data_url":"{}","width":64,"height":64}}],"_styk":{{"box":{{"version":1,"unit":{UNIT},"steps":16,"texture":{{"w":64,"h":64}}}}}}}}"#,
        shape.len(),
        segments.join(","),
        texture(at)
    );
    let keys: Vec<String> = angles
        .iter()
        .enumerate()
        .map(|(key, angles)| {
            format!(
                r#"{{"duration_raw":4,"background_id":0,"background_id_b":0,"background_mix":0,"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{{"object_slot":0,"unique_id":1,"figure_type_id":1,"root_x":{},"root_y":{},"scale":1,"color_override_raw":0,"field28":0,"angles":{:?},"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":null,"_stykBox":{{"facing":{facing},"steps":16}}}}],"object_count":1,"object_draw_order":[0],"object_draw_order_unique_ids":[1],"_styk":{{"frameId":"key-{key}"}}}}"#,
                ROOT[0], ROOT[1], angles
            )
        })
        .collect();
    format!(r#"{{"version":5,"canvas_width":{SIZE},"canvas_height":{SIZE},"fps":24,"auto_easing":true,"backgrounds":[],"figure_types":[{figure}],"keyframes":[{}]}}"#, keys.join(","))
}

fn cubes_middle(c: &Cube) -> [f64; 3] {
    std::array::from_fn(|k| c.origin[k] + c.size[k] / 2.0)
}

/// The engine's picture of `doc` at `tick` through the CPU rasterizer (straight RGBA), and its draw list.
fn drawn(doc: styk_eval::doc::Document, tick: f64) -> (Vec<u8>, styk_eval::drawlist::DrawList) {
    let assets = styk_eval::assets::Assets::build(&doc);
    let prepared = styk_eval::prepare(doc);
    let images = styk_raster::decode_all(&prepared.doc, &assets);
    let scene = styk_eval::geometry::build(&prepared.doc, &prepared.evaluate(tick));
    let list = styk_eval::drawlist::encode_with(&prepared.doc, &assets, &scene, &Default::default());
    let size = SIZE as f64;
    let view = ViewParams { matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], artboard: [0.0, 0.0, size, size], clip_to_artboard: true, clear: [0.0; 4], zoom: 1.0, pan: [0.0; 2], stretch: 1.0, camera_view: false, camera_limit: 2048.0 };
    (styk_raster::render(&list, &images, &view, [SIZE, SIZE], Edges::Smooth).straight(), list)
}

type M3 = [[f64; 3]; 3];

fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn apply(m: &M3, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| (0..3).map(|k| m[r][k] * v[k]).sum())
}

/// A turn of `degrees` about axis `axis`, counter-clockwise seen from the axis's positive end.
fn turn(axis: usize, degrees: f64) -> M3 {
    let (s, c) = degrees.to_radians().sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        1 => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

/// A cube of the shape as the view sees it (x right, y up, z toward the viewer): a corner and its three edges.
struct Seen {
    corner: [f64; 3],
    edges: [[f64; 3]; 3],
}

/// Every cube of `shape` seen with the figure facing `facing`: turned by its own rotation about its centre, then by the facing.
fn seen(shape: &Shape, facing: f64) -> Vec<Seen> {
    let view = turn(1, facing);
    shape
        .iter()
        .flatten()
        .map(|c| {
            let own = mul(&turn(2, c.rotation[2]), &mul(&turn(1, c.rotation[1]), &turn(0, c.rotation[0])));
            let (middle, m) = (cubes_middle(c), mul(&view, &own));
            let edges: [[f64; 3]; 3] = std::array::from_fn(|axis| apply(&m, std::array::from_fn(|k| if k == axis { c.size[k] } else { 0.0 })));
            let centre = apply(&view, middle);
            Seen { corner: std::array::from_fn(|k| centre[k] - (edges[0][k] + edges[1][k] + edges[2][k]) / 2.0), edges }
        })
        .collect()
}

/// Where the line of sight through view point `(x, y)` meets `cube`: its depth nearest the viewer and the face it enters there
/// (an index into [`FACES`]); `None` where it misses.
fn hit(cube: &Seen, x: f64, y: f64) -> Option<(f64, usize)> {
    // The point (x, y, t) in the cube's own coordinates, each 0 to 1 inside: u = a + t·b.
    let [e0, e1, e2] = cube.edges;
    let det = e0[0] * (e1[1] * e2[2] - e1[2] * e2[1]) - e1[0] * (e0[1] * e2[2] - e0[2] * e2[1]) + e2[0] * (e0[1] * e1[2] - e0[2] * e1[1]);
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let planes = [cross(e1, e2), cross(e2, e0), cross(e0, e1)];
    let d = [x - cube.corner[0], y - cube.corner[1], -cube.corner[2]];
    let (mut low, mut high, mut face) = (f64::NEG_INFINITY, f64::INFINITY, None);
    for axis in 0..3 {
        let (a, b) = (dot(d, planes[axis]) / det, planes[axis][2] / det);
        if b == 0.0 {
            if !(0.0..=1.0).contains(&a) {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((0.0 - a) / b, (1.0 - a) / b);
        low = low.max(t0.min(t1));
        if t0.max(t1) < high {
            high = t0.max(t1);
            // Nearest the viewer where this coordinate reaches 1 going up (the face on its positive side), else 0.
            face = Some([[3, 2], [4, 5], [0, 1]][axis][usize::from(b < 0.0)]);
        }
    }
    (low <= high).then_some((high, face?))
}

/// The distance from `p` to the segment from `a` to `b`.
fn distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (e, d) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let length = e[0] * e[0] + e[1] * e[1];
    let t = if length > 0.0 { ((d[0] * e[0] + d[1] * e[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
    (d[0] - t * e[0]).hypot(d[1] - t * e[1])
}

/// The engine's picture of a pose of `shape` against the depth-tested one, pixel by pixel, away from every edge of every cube (where
/// the rasterizer blends edges): the pixels compared and, for each that differs, the cubes its line of sight meets.
fn compare(shape: &Shape, facing: f64, picture: &[u8]) -> (usize, Vec<Vec<usize>>) {
    let cubes = seen(shape, facing);
    // Every edge of every cube, in pixels.
    let pixel = |v: [f64; 3]| [ROOT[0] + UNIT * v[0], ROOT[1] - UNIT * v[1]];
    let mut edges = Vec::new();
    for cube in &cubes {
        for from in 0..8usize {
            for axis in 0..3 {
                if from >> axis & 1 == 0 {
                    let at = |corner: usize| std::array::from_fn(|k| cube.corner[k] + (0..3).filter(|&a| corner >> a & 1 == 1).map(|a| cube.edges[a][k]).sum::<f64>());
                    edges.push((pixel(at(from)), pixel(at(from | 1 << axis))));
                }
            }
        }
    }
    let (mut compared, mut wrong) = (0, Vec::new());
    for y in 0..SIZE as usize {
        for x in 0..SIZE as usize {
            let p = [x as f64 + 0.5, y as f64 + 0.5];
            if edges.iter().any(|&(a, b)| distance(p, a, b) < 1.5) {
                continue;
            }
            let (vx, vy) = ((p[0] - ROOT[0]) / UNIT, (ROOT[1] - p[1]) / UNIT);
            let hits: Vec<(usize, f64, usize)> = cubes.iter().enumerate().filter_map(|(at, cube)| hit(cube, vx, vy).map(|(depth, face)| (at, depth, face))).collect();
            let Some(&(at, _, face)) = hits.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            compared += 1;
            let drawn = &picture[(y * SIZE as usize + x) * 4..][..4];
            let expected = colour(at, face);
            if drawn[3] != 255 || (0..3).any(|k| drawn[k].abs_diff(expected[k]) > 2) {
                wrong.push(hits.iter().map(|h| h.0).collect());
            }
        }
    }
    (compared, wrong)
}

/// Draws `shape` at rest at each of `facings` and holds it to the depth-tested picture everywhere.
fn drawn_as_a_depth_test(what: &str, shape: &Shape, facings: &[f64]) {
    for &facing in facings {
        let (picture, _) = drawn(document(shape, facing, &[vec![0.0; shape.len()]]), 0.0);
        let (compared, wrong) = compare(shape, facing, &picture);
        assert!(compared > 200, "{what}, facing {facing}: {compared} pixels compared");
        assert!(wrong.is_empty(), "{what}, facing {facing}: {} of {compared} pixels drawn otherwise than a depth test draws them (lines of sight meeting cubes {:?})", wrong.len(), &wrong[..wrong.len().min(4)]);
    }
}

const SIXTEEN: [f64; 16] = [0.0, 22.5, 45.0, 67.5, 90.0, 112.5, 135.0, 157.5, 180.0, 202.5, 225.0, 247.5, 270.0, 292.5, 315.0, 337.5];

/// A coat around a box, as two parts: the box inside, listed after the coat, has the same centre, so ordering by centres drew it
/// over the coat from every side. The coat is in front wherever their pictures overlap.
#[test]
fn a_coat_around_a_box_is_drawn_over_it() {
    let shape = vec![vec![cube([-5.0, -1.0, -3.0], [10.0, 13.0, 6.0])], vec![cube([-4.0, 0.0, -2.0], [8.0, 12.0, 4.0])]];
    drawn_as_a_depth_test("a coat around a box", &shape, &SIXTEEN);
    // And as one part of two cubes, ordered face by face.
    drawn_as_a_depth_test("a coat around a box in one part", &vec![shape.concat()], &SIXTEEN);
}

/// A small box beside the far end of a long one, seen at three quarters, is in front of it there; its centre is farther than the long
/// box's, which reaches toward the viewer, so ordering by centres drew the long box over it.
#[test]
fn a_small_box_in_front_of_a_long_one_whose_centre_is_nearer() {
    let shape = vec![vec![cube([-2.0, 0.0, -30.0], [4.0, 8.0, 32.0])], vec![cube([-7.0, 2.0, -23.0], [2.0, 2.0, 2.0])]];
    drawn_as_a_depth_test("a small box before a long one", &shape, &[45.0, 22.5, 67.5, 0.0, 90.0]);
    drawn_as_a_depth_test("a small box before a long one in one part", &vec![shape.concat()], &[45.0, 22.5, 67.5]);
}

/// A long bar crossing in front of a body at three quarters, its centre far off to one side and farther than the body's.
#[test]
fn a_long_box_across_another_at_three_quarters() {
    let shape = vec![vec![cube([-6.0, 4.0, 3.0], [40.0, 2.0, 2.0])], vec![cube([-4.0, 0.0, -2.0], [8.0, 10.0, 4.0])]];
    drawn_as_a_depth_test("a long bar across a body", &shape, &SIXTEEN);
    drawn_as_a_depth_test("a long bar across a body in one part", &vec![shape.concat()], &SIXTEEN);
}

/// A head on a body touches it along a face: their pictures only meet along an edge, from every view, and every face is drawn as a
/// depth test draws it. While an arm swings across the body between two keys, the head and the body keep their order in every frame
/// (the order is decided once, in the draw list both renderers draw), and every frame is drawn as a depth test draws it.
#[test]
fn boxes_that_touch_keep_their_order() {
    let (body, head, arm) = (cube([-4.0, 0.0, -2.0], [8.0, 12.0, 4.0]), cube([-4.0, 12.0, -4.0], [8.0, 8.0, 8.0]), cube([-8.0, 1.0, -2.0], [4.0, 10.0, 4.0]));
    drawn_as_a_depth_test("a head on a body", &vec![vec![body], vec![head]], &SIXTEEN);
    let shape = vec![vec![body], vec![head], vec![arm]];
    for facing in [0.0, 45.0, 90.0, 135.0] {
        // The arm swings from 30 degrees back to 70 forward over the four frames between the keys.
        let doc = document(&shape, facing, &[vec![0.0, 0.0, -30.0], vec![0.0, 0.0, 70.0]]);
        let mut kept = None;
        for tick in 0..=4 {
            let (_, list) = drawn(doc.clone(), tick as f64);
            let order = order_of(&list, &shape);
            let place = |part: usize| order.iter().position(|&p| p == part);
            let head_after_body = place(1) > place(0);
            assert_eq!(*kept.get_or_insert(head_after_body), head_after_body, "facing {facing}, tick {tick}: the head and the body keep their order");
        }
    }
}

/// The parts in the order the list draws their first faces (each face's colour names its cube; here one cube a part).
fn order_of(list: &styk_eval::drawlist::DrawList, shape: &Shape) -> Vec<usize> {
    let mut order = Vec::new();
    for p in list.prims.iter().filter(|p| p.kind & styk_eval::drawlist::F_FACE != 0) {
        // The face's picture in pixels of the texture (the same as texels here), a reversed pair where it is flipped.
        let row = list.paints[p.paint as usize];
        let corner = [row[0].min(row[2]), row[1].min(row[3])];
        let at = (0..shape.len()).find(|&at| (0..6).any(|face| picture_at(at, face).iter().zip(corner).all(|(&texel, pixel)| (texel as f32 - pixel).abs() < 0.01)));
        if let Some(at) = at
            && !order.contains(&at)
        {
            order.push(at);
        }
    }
    order
}

/// Three bars along the sides of a triangle, each rising toward the viewer along its length so that at each corner one passes over
/// the next: a circle, where no order of the three is right. The guess breaks it at one place: the picture is wrong only where one
/// pair overlaps, and right where the other two do.
#[test]
fn three_boxes_in_a_circle_are_wrong_at_one_corner_only() {
    // Bars 18 texels long along the sides of a triangle of side 12, their middles at the sides' middles, each tilted so that its
    // depth rises from -3 to 3 along it (a turn about y), then turned to its side's direction (about z).
    let rise = -(6.0f64 / 18.0).atan().to_degrees();
    let bar = |middle: [f64; 2], direction: f64| Cube { origin: [middle[0] - 9.0, middle[1] - 1.0, -1.0], size: [18.0, 2.0, 2.0], rotation: [0.0, rise, direction] };
    let h = 12.0 * 3f64.sqrt() / 2.0;
    let (v0, v1, v2) = ([-6.0, -h / 3.0], [6.0, -h / 3.0], [0.0, 2.0 * h / 3.0]);
    let mid = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let bars = [bar(mid(v0, v1), 0.0), bar(mid(v1, v2), 120.0), bar(mid(v2, v0), 240.0)];
    for (what, shape) in [("three parts", bars.iter().map(|&b| vec![b]).collect::<Shape>()), ("one part", vec![bars.to_vec()])] {
        let (picture, _) = drawn(document(&shape, 0.0, &[vec![0.0; shape.len()]]), 0.0);
        let (compared, wrong) = compare(&shape, 0.0, &picture);
        assert!(compared > 500, "{what}: {compared} pixels compared");
        assert!(!wrong.is_empty(), "{what}: three bars in a circle cannot all be right");
        let pair = {
            let mut pair = wrong[0].clone();
            pair.sort();
            pair
        };
        assert_eq!(pair.len(), 2, "{what}: a wrong pixel lies where two bars overlap");
        for hits in &wrong {
            let mut hits = hits.clone();
            hits.sort();
            assert_eq!(hits, pair, "{what}: every wrong pixel lies where the same two bars overlap");
        }
    }
}
