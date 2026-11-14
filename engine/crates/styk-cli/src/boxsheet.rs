//! `styk boxsheet <model.json> <texture.png> <out.png> [options]`: a box model (the JSON of docs/engine/boxes.md, read by
//! `styk_eval::boxes::parse_model`) drawn at every view through the engine's own evaluation, draw list and CPU rasterizer, as one
//! contact sheet: how a model's shape is checked against the real engine.
//!
//! Cells run left to right, then top to bottom: facing 0 (the front toward the viewer), then one step more each, turning the
//! front toward the viewer's right. Each cell holds the figure with its middle height at the cell's centre.
//!
//!   --steps 8|16        views of a full turn (default the model's)
//!   --facing D          one view only, facing D degrees (with --walk: the strip's facing)
//!   --turn PART=D       a part's turn (by its id in the model), repeatable
//!   --tilt PART=D       a part's tilt, repeatable
//!   --swing PART=D      a part's swing from its rest direction, degrees (its children swing with it), repeatable
//!   --walk N            N frames of a walk instead of the views: each --swing is an amplitude, one cycle over the N frames
//!   --columns N         cells a row (default 8)
//!   --zoom Z            pixels a texel (default 4)
//!   --cell T            a cell's side in texels (default: what the model reaches, every way, twice, and a margin)
//!   --document PATH     also write the document drawn (JSON), for `styk render` (the GPU) or the app

use styk_eval::boxes::{self, Pose};

struct Options {
    steps: Option<u32>,
    facing: Option<f64>,
    turns: Vec<(String, f64)>,
    tilts: Vec<(String, f64)>,
    swings: Vec<(String, f64)>,
    walk: Option<usize>,
    columns: usize,
    zoom: f64,
    cell: Option<f64>,
    document: Option<String>,
}

fn options(rest: &[String]) -> Result<Options, String> {
    let mut options = Options { steps: None, facing: None, turns: Vec::new(), tilts: Vec::new(), swings: Vec::new(), walk: None, columns: 8, zoom: 4.0, cell: None, document: None };
    let mut args = rest.iter();
    let number = |value: Option<&String>, name: &str| -> Result<f64, String> { value.and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).ok_or(format!("{name} needs a number")) };
    let pair = |value: Option<&String>, name: &str| -> Result<(String, f64), String> {
        let (part, degrees) = value.and_then(|v| v.split_once('=')).ok_or(format!("{name} needs PART=DEGREES"))?;
        Ok((part.to_string(), degrees.parse::<f64>().map_err(|_| format!("{name} {part}: not a number"))?))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--steps" => options.steps = Some(number(args.next(), "--steps")? as u32),
            "--facing" => options.facing = Some(number(args.next(), "--facing")?),
            "--turn" => options.turns.push(pair(args.next(), "--turn")?),
            "--tilt" => options.tilts.push(pair(args.next(), "--tilt")?),
            "--swing" => options.swings.push(pair(args.next(), "--swing")?),
            "--walk" => options.walk = Some(number(args.next(), "--walk")?.max(1.0) as usize),
            "--columns" => options.columns = number(args.next(), "--columns")?.max(1.0) as usize,
            "--zoom" => options.zoom = number(args.next(), "--zoom")?,
            "--cell" => options.cell = Some(number(args.next(), "--cell")?),
            "--document" => options.document = Some(args.next().ok_or("--document needs a path")?.clone()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if options.steps.is_some_and(|steps| !boxes::STEPS.contains(&steps)) {
        return Err("--steps is 8 or 16".into());
    }
    Ok(options)
}

pub fn run(args: &[String]) -> i32 {
    let [model_path, texture_path, out, rest @ ..] = args else {
        eprintln!("usage: styk boxsheet <model.json> <texture.png> <out.png> [--steps 8|16] [--facing D] [--turn PART=D] [--tilt PART=D] [--swing PART=D] [--walk N] [--columns N] [--zoom Z] [--cell T] [--document PATH]");
        return 2;
    };
    match sheet(model_path, texture_path, out, rest) {
        Ok(summary) => {
            println!("{summary}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn sheet(model_path: &str, texture_path: &str, out: &str, rest: &[String]) -> Result<String, String> {
    let options = options(rest)?;
    let record = styk_doc::json::parse(&std::fs::read(model_path).map_err(|e| format!("{model_path}: {e}"))?).map_err(|e| format!("{model_path}: {e}"))?;
    let model = boxes::parse_model(&record).map_err(|e| format!("{model_path}: {e}"))?;
    let png = std::fs::read(texture_path).map_err(|e| format!("{texture_path}: {e}"))?;
    let mut url = b"data:image/png;base64,".to_vec();
    styk_doc::json::base64_into(&png, &mut url);
    let url = String::from_utf8(url).expect("base64 is text");
    let part_of = |id: &str| -> Result<usize, String> { model.parts.iter().position(|part| part.id == id).ok_or(format!("the model has no part {id:?}")) };
    for (id, _) in options.turns.iter().chain(&options.tilts).chain(&options.swings) {
        part_of(id)?;
    }
    let steps = options.steps.unwrap_or(model.steps);
    // Every cell: its facing and how far through a walk it is.
    let cells: Vec<(f64, f64)> = match (options.walk, options.facing) {
        (Some(frames), facing) => (0..frames).map(|f| (facing.unwrap_or(90.0), f as f64 / frames as f64)).collect(),
        (None, Some(facing)) => vec![(facing, 0.0)],
        (None, None) => (0..steps).map(|step| (step as f64 * 360.0 / steps as f64, 0.0)).collect(),
    };
    // A cell holds the model however it turns: centred on its middle height, as far as any corner or end of it reaches from there.
    let points: Vec<[f64; 3]> = model.parts.iter().flat_map(|part| part.part.cubes.iter().flat_map(|cube| cube.corners).chain([part.part.pivot, part.part.end])).collect();
    let (low, high) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| (low.min(p[1]), high.max(p[1])));
    let middle = if low.is_finite() { (low + high) / 2.0 } else { 0.0 };
    let reach = points.iter().map(|p| (p[0] * p[0] + (p[1] - middle) * (p[1] - middle) + p[2] * p[2]).sqrt()).fold(1.0f64, f64::max);
    let cell = options.cell.unwrap_or((reach * 2.0 + 8.0).ceil());
    let columns = options.columns.min(cells.len()).max(1);
    let rows = cells.len().div_ceil(columns);
    let canvas = [cell * columns as f64, cell * rows as f64];
    let figure = boxes::figure_from_model(&record, &model, 1, &url, 1.0);
    let mut objects = Vec::new();
    for (at, &(facing, phase)) in cells.iter().enumerate() {
        let mut pose = Pose { facing, steps: Some(steps), parts: Default::default() };
        for (id, degrees) in &options.turns {
            pose.parts.entry(part_of(id)? as u32 + 1).or_default().turn = *degrees;
        }
        for (id, degrees) in &options.tilts {
            pose.parts.entry(part_of(id)? as u32 + 1).or_default().tilt = *degrees;
        }
        let mut angles = model.rest_angles(Some(&pose), 1.0, false);
        for (id, degrees) in &options.swings {
            let swing = if options.walk.is_some() { degrees * (phase * std::f64::consts::TAU).sin() } else { *degrees };
            // A part swings with everything below it, as a drag of its handle swings it.
            let top = part_of(id)?;
            for (at, angle) in angles.iter_mut().enumerate() {
                let mut above = Some(at);
                while let Some(part) = above.filter(|&part| part != top) {
                    above = model.parts[part].parent;
                }
                if above == Some(top) {
                    *angle += swing.to_radians();
                }
            }
        }
        let (column, row) = (at % columns, at / columns);
        let root = [(column as f64 + 0.5) * cell, (row as f64 + 0.5) * cell + middle];
        objects.push(object(at, root, &angles, &pose));
    }
    let document = format!(
        r#"{{"version":5,"canvas_width":{},"canvas_height":{},"fps":24,"auto_easing":true,"backgrounds":[],"figure_types":[{}],"keyframes":[{{"duration_raw":1,"background_id":0,"background_id_b":0,"background_mix":0,"_stykBackgroundColor":{},"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{}],"object_count":{},"object_draw_order":[{}],"object_draw_order_unique_ids":[{}],"_styk":{{"frameId":"sheet"}}}}]}}"#,
        canvas[0],
        canvas[1],
        styk_doc::json::to_string(&figure),
        0xff_8a_8f_96u32,
        objects.join(","),
        objects.len(),
        (0..objects.len()).map(|i| i.to_string()).collect::<Vec<_>>().join(","),
        (1..=objects.len()).map(|i| i.to_string()).collect::<Vec<_>>().join(","),
    );
    if let Some(path) = &options.document {
        std::fs::write(path, &document).map_err(|e| format!("{path}: {e}"))?;
    }
    let tree = styk_doc::json::parse(document.as_bytes()).map_err(|e| format!("the sheet's document: {e}"))?;
    let doc = styk_eval::from_value(&tree, "boxsheet").map_err(|e| format!("the sheet's document: {e}"))?;
    if let Some(note) = doc.notes.iter().find(|note| note.contains("box")) {
        return Err(format!("the figure was not read as a box figure: {note}"));
    }
    let prepared = styk_eval::prepare(doc);
    let assets = styk_eval::assets::Assets::build(&prepared.doc);
    // Decoding the texture tells the figure which faces have ink, as the app's decode does.
    let images = styk_raster::decode_all(&prepared.doc, &assets);
    let frame = prepared.evaluate(0.0);
    let scene = styk_eval::geometry::build(&prepared.doc, &frame);
    let list = crate::encode_frame(&prepared, &assets, 0.0, &frame, &scene, true, false);
    let zoom = options.zoom;
    let size = [(canvas[0] * zoom).round() as u32, (canvas[1] * zoom).round() as u32];
    let view = styk_render::ViewParams {
        matrix: styk_eval::view::camera_matrix(&prepared.doc, None, zoom, [0.0, 0.0]),
        artboard: [0.0, 0.0, canvas[0] * zoom, canvas[1] * zoom],
        clip_to_artboard: true,
        clear: [0.16, 0.16, 0.17, 1.0],
        zoom,
        pan: [0.0, 0.0],
        stretch: 1.0,
        camera_view: false,
        camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
    };
    let pixels = styk_raster::render(&list, &images, &view, size, styk_raster::Edges::Smooth);
    image::save_buffer(out, &pixels.straight(), size[0], size[1], image::ColorType::Rgba8).map_err(|e| format!("{out}: {e}"))?;
    let faces = list.prims.iter().filter(|p| p.kind & styk_eval::drawlist::F_FACE != 0).count();
    Ok(format!("{}: {} cells ({} views a turn), {} face records, {}×{} px → {out}", model.name, cells.len(), steps, faces, size[0], size[1]))
}

/// One posed object of the sheet's figure.
fn object(at: usize, root: [f64; 2], angles: &[f64], pose: &Pose) -> String {
    let parts: Vec<String> = pose.parts.iter().map(|(id, part)| format!(r#""{id}":{{"turn":{},"tilt":{}}}"#, part.turn, part.tilt)).collect();
    let angles: Vec<String> = angles.iter().map(|a| format!("{a:?}")).collect();
    format!(
        r#"{{"object_slot":{at},"unique_id":{},"figure_type_id":1,"root_x":{},"root_y":{},"scale":1,"color_override_raw":0,"field28":0,"angles":[{}],"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":null,"_stykBox":{{"facing":{},"steps":{},"parts":{{{}}}}}}}"#,
        at + 1,
        root[0],
        root[1],
        angles.join(","),
        pose.facing,
        pose.steps.unwrap_or(8),
        parts.join(",")
    )
}
