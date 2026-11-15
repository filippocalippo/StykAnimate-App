//! `styk boxsheet <model.json> <texture.png> <out.png> [options]`: a box model (the JSON of docs/engine/boxes.md, read by
//! `styk_eval::boxes::parse_model`) drawn at every view through the engine's own evaluation, draw list and CPU rasterizer, as one
//! contact sheet: how a model's shape is checked against the real engine.
//!
//! Cells run left to right, then top to bottom: facing 0 (the front toward the viewer), then one step more each, turning the
//! front toward the viewer's right. Each cell holds the figure with its middle height at the cell's centre, or its origin there
//! when it rolls (it rolls about its origin).
//!
//!   --steps 8|16        views of a full turn (default the model's)
//!   --facing D          one view, facing D degrees, repeatable: one cell each, in the order given (with --walk or --tween: the
//!                       strip's facing, the first)
//!   --roll D            the whole figure rolled D degrees, clockwise as the viewer sees it, repeatable: each roll a row of the
//!                       cells (with --walk: the strip's, the first; with --tween: the first and the last are the two keys)
//!   --tween N           N frames of the engine's own tween between a key rolled the first --roll and one rolled the last (a fall),
//!                       their facing, turns, tilts and swings alike, one cell each
//!   --turn PART=D       a part's turn (by its id in the model), repeatable
//!   --tilt PART=D       a part's tilt, repeatable
//!   --swing PART=D      a part's swing from its rest direction, degrees (its children swing with it), repeatable
//!   --walk N            N frames of a walk instead of the views: each --swing is an amplitude, one cycle over the N frames
//!   --columns N         cells a row (default 8)
//!   --zoom Z            pixels a texel (default 4)
//!   --cell T            a cell's side in texels (default: what the model reaches, every way, twice, and a margin)
//!   --document PATH     also write the document drawn (JSON), for `styk render` (the GPU) or the app
//!   --hold ITEM.json ITEM.png PART
//!                       in each cell, an item (a box model, as `src/game-art/item-shapes.mjs` makes one) joined to PART of the
//!                       model as Join joins it: it starts at PART's handle, takes PART's orientation when it inherits, and is
//!                       drawn in front of or behind the model by PART's depth (docs/engine/boxes.md, Joins)
//!   --hold-facing D     the held item's own facing, degrees (default 0)
//!   --hold-swing D      the held item's swing from its rest direction, degrees (default 0)
//!   --hold-unit U       the held item's texels in the model's (default 1)
//!   --held-by-stick     the model is held by the hand of a made-up stick figure in each cell, as an item a stick figure holds

use styk_eval::boxes::{self, Pose};

struct Options {
    steps: Option<u32>,
    facings: Vec<f64>,
    rolls: Vec<f64>,
    tween: Option<usize>,
    turns: Vec<(String, f64)>,
    tilts: Vec<(String, f64)>,
    swings: Vec<(String, f64)>,
    walk: Option<usize>,
    columns: usize,
    zoom: f64,
    cell: Option<f64>,
    document: Option<String>,
    /// An item's model, its picture and the part of the sheet's model that holds it.
    hold: Option<(String, String, String)>,
    hold_facing: f64,
    hold_swing: f64,
    hold_unit: f64,
    held_by_stick: bool,
}

fn options(rest: &[String]) -> Result<Options, String> {
    let mut options = Options { steps: None, facings: Vec::new(), rolls: Vec::new(), tween: None, turns: Vec::new(), tilts: Vec::new(), swings: Vec::new(), walk: None, columns: 8, zoom: 4.0, cell: None, document: None, hold: None, hold_facing: 0.0, hold_swing: 0.0, hold_unit: 1.0, held_by_stick: false };
    let mut args = rest.iter();
    let number = |value: Option<&String>, name: &str| -> Result<f64, String> { value.and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).ok_or(format!("{name} needs a number")) };
    let pair = |value: Option<&String>, name: &str| -> Result<(String, f64), String> {
        let (part, degrees) = value.and_then(|v| v.split_once('=')).ok_or(format!("{name} needs PART=DEGREES"))?;
        Ok((part.to_string(), degrees.parse::<f64>().map_err(|_| format!("{name} {part}: not a number"))?))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--steps" => options.steps = Some(number(args.next(), "--steps")? as u32),
            "--facing" => options.facings.push(number(args.next(), "--facing")?),
            "--roll" => options.rolls.push(number(args.next(), "--roll")?),
            "--tween" => options.tween = Some(number(args.next(), "--tween")?.max(2.0) as usize),
            "--turn" => options.turns.push(pair(args.next(), "--turn")?),
            "--tilt" => options.tilts.push(pair(args.next(), "--tilt")?),
            "--swing" => options.swings.push(pair(args.next(), "--swing")?),
            "--walk" => options.walk = Some(number(args.next(), "--walk")?.max(1.0) as usize),
            "--columns" => options.columns = number(args.next(), "--columns")?.max(1.0) as usize,
            "--zoom" => options.zoom = number(args.next(), "--zoom")?,
            "--cell" => options.cell = Some(number(args.next(), "--cell")?),
            "--document" => options.document = Some(args.next().ok_or("--document needs a path")?.clone()),
            "--hold" => {
                let mut next = || args.next().cloned().ok_or("--hold needs ITEM.json ITEM.png PART");
                options.hold = Some((next()?, next()?, next()?));
            }
            "--hold-facing" => options.hold_facing = number(args.next(), "--hold-facing")?,
            "--hold-swing" => options.hold_swing = number(args.next(), "--hold-swing")?,
            "--hold-unit" => options.hold_unit = number(args.next(), "--hold-unit")?.max(0.01),
            "--held-by-stick" => options.held_by_stick = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    if options.steps.is_some_and(|steps| !boxes::STEPS.contains(&steps)) {
        return Err("--steps is 8 or 16".into());
    }
    if options.hold.is_some() && options.held_by_stick {
        return Err("--hold and --held-by-stick are one or the other".into());
    }
    if options.walk.is_some() && options.tween.is_some() {
        return Err("--walk and --tween are one or the other".into());
    }
    Ok(options)
}

pub fn run(args: &[String]) -> i32 {
    let [model_path, texture_path, out, rest @ ..] = args else {
        eprintln!("usage: styk boxsheet <model.json> <texture.png> <out.png> [--steps 8|16] [--facing D] [--roll D] [--tween N] [--turn PART=D] [--tilt PART=D] [--swing PART=D] [--walk N] [--columns N] [--zoom Z] [--cell T] [--document PATH] [--hold ITEM.json ITEM.png PART] [--hold-facing D] [--hold-swing D] [--hold-unit U] [--held-by-stick]");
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

/// A box model read from a file, with its picture as a data URL.
struct Loaded {
    record: styk_doc::Value,
    model: boxes::Model,
    url: String,
}

fn load(model_path: &str, texture_path: &str) -> Result<Loaded, String> {
    let record = styk_doc::json::parse(&std::fs::read(model_path).map_err(|e| format!("{model_path}: {e}"))?).map_err(|e| format!("{model_path}: {e}"))?;
    let model = boxes::parse_model(&record).map_err(|e| format!("{model_path}: {e}"))?;
    let png = std::fs::read(texture_path).map_err(|e| format!("{texture_path}: {e}"))?;
    let mut url = b"data:image/png;base64,".to_vec();
    styk_doc::json::base64_into(&png, &mut url);
    Ok(Loaded { record, model, url: String::from_utf8(url).expect("base64 is text") })
}

/// How far a model reaches from its middle height every way, and that middle height.
fn reach(model: &boxes::Model) -> (f64, f64) {
    let points: Vec<[f64; 3]> = model.parts.iter().flat_map(|part| part.part.cubes.iter().flat_map(|cube| cube.corners).chain([part.part.pivot, part.part.end])).collect();
    let (low, high) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| (low.min(p[1]), high.max(p[1])));
    let middle = if low.is_finite() { (low + high) / 2.0 } else { 0.0 };
    (points.iter().map(|p| (p[0] * p[0] + (p[1] - middle) * (p[1] - middle) + p[2] * p[2]).sqrt()).fold(1.0f64, f64::max), middle)
}

/// The figures of a sheet's document: the model (figure 1), a held item (2) and the stick figure that holds the model (3).
const MODEL_FIGURE: u32 = 1;
const ITEM_FIGURE: u32 = 2;
const STICK_FIGURE: u32 = 3;
/// The stick figure's hand, where it holds the model: the end of its arm (segment 2), 12 texels out from its shoulder.
const STICK_HAND: u32 = 2;

/// A made-up stick figure: a body standing up from its root, and an arm reaching out level from the top of it.
fn stick_figure() -> String {
    let segment = |id: u32, parent: u32, length: f64, angle: f64| {
        format!(r#"{{"segment_id":{id},"parent_id":{parent},"length":{length},"angle_rad":{angle},"thickness":2,"bend_rad":0,"primitive_code":0,"segment_type":"line","segment_kind":"line","aux_code":0,"flags":0,"color_rgb":[20,20,20],"transparency":0,"visible":true,"z_order":{id},"name":"Stick {id}"}}"#)
    };
    format!(r#"{{"figure_type_id":{STICK_FIGURE},"name":"Stick","segment_count":2,"segments":[{},{}]}}"#, segment(1, 0, 24.0, -std::f64::consts::FRAC_PI_2), segment(2, 1, 12.0, 0.0))
}

/// One object of a sheet: its figure, where it stands, its angles, its box pose and what it is joined to (a slot and a handle).
struct Placed {
    figure: u32,
    root: [f64; 2],
    angles: Vec<f64>,
    pose: Option<Pose>,
    join: Option<(usize, u32)>,
}

fn sheet(model_path: &str, texture_path: &str, out: &str, rest: &[String]) -> Result<String, String> {
    let options = options(rest)?;
    let main = load(model_path, texture_path)?;
    let model = &main.model;
    let held = match &options.hold {
        Some((item_model, item_picture, part)) => Some((load(item_model, item_picture)?, part.clone())),
        None => None,
    };
    let part_of = |id: &str| -> Result<usize, String> { model.parts.iter().position(|part| part.id == id).ok_or(format!("the model has no part {id:?}")) };
    for (id, _) in options.turns.iter().chain(&options.tilts).chain(&options.swings) {
        part_of(id)?;
    }
    let hand = match &held {
        Some((_, part)) => Some(part_of(part)? as u32 + 1),
        None => None,
    };
    let steps = options.steps.unwrap_or(model.steps);
    let rolls = if options.rolls.is_empty() { vec![0.0] } else { options.rolls.clone() };
    let strip_facing = options.facings.first().copied().unwrap_or(90.0);
    // Every cell: its facing, how far through a walk it is and its roll (a tween's cells are its frames, each drawn at its own tick).
    let cells: Vec<(f64, f64, f64)> = match (options.walk, options.tween) {
        (Some(frames), _) => (0..frames).map(|f| (strip_facing, f as f64 / frames as f64, rolls[0])).collect(),
        (None, Some(frames)) => (0..frames).map(|_| (strip_facing, 0.0, rolls[0])).collect(),
        (None, None) => {
            let facings: Vec<f64> = if options.facings.is_empty() { (0..steps).map(|step| step as f64 * 360.0 / steps as f64).collect() } else { options.facings.clone() };
            rolls.iter().flat_map(|&roll| facings.iter().map(move |&facing| (facing, 0.0, roll))).collect()
        }
    };
    // A cell holds the model however it turns: centred on its middle height, as far as any corner or end of it reaches from there, and
    // as far again as a held item reaches from its grip; a model a stick figure holds is centred on the hand, and one that rolls on
    // its origin, which it rolls about.
    let rolling = options.tween.is_some() || rolls.iter().any(|&roll| roll != 0.0);
    let (mut reach_of, mut middle) = reach(model);
    if rolling {
        reach_of += middle.abs();
        middle = 0.0;
    }
    if let Some((item, _)) = &held {
        let (item_reach, item_middle) = reach(&item.model);
        reach_of += (item_reach + item_middle.abs()) * options.hold_unit;
    }
    if options.held_by_stick {
        reach_of = reach_of.max(30.0) + 6.0;
        middle = 0.0;
    }
    let cell = options.cell.unwrap_or((reach_of * 2.0 + 8.0).ceil());
    let columns = options.columns.min(cells.len()).max(1);
    let rows = cells.len().div_ceil(columns);
    let canvas = [cell * columns as f64, cell * rows as f64];
    let mut figures = vec![styk_doc::json::to_string(&boxes::figure_from_model(&main.record, model, MODEL_FIGURE, &main.url, 1.0))];
    if let Some((item, _)) = &held {
        figures.push(styk_doc::json::to_string(&boxes::figure_from_model(&item.record, &item.model, ITEM_FIGURE, &item.url, options.hold_unit)));
    }
    if options.held_by_stick {
        figures.push(stick_figure());
    }
    // The objects of one key: every cell's model rolled as the cell says, or `roll` (a tween's second key).
    let key = |roll: Option<f64>| -> Result<Vec<Placed>, String> {
        let mut objects: Vec<Placed> = Vec::new();
        for (at, &(facing, phase, cell_roll)) in cells.iter().enumerate() {
            let mut pose = Pose { facing, roll: roll.unwrap_or(cell_roll), steps: Some(steps), ..Default::default() };
            for (id, degrees) in &options.turns {
                pose.parts.entry(part_of(id)? as u32 + 1).or_default().turn = *degrees;
            }
            for (id, degrees) in &options.tilts {
                pose.parts.entry(part_of(id)? as u32 + 1).or_default().tilt = *degrees;
            }
            // At rest in its views, rolled: every rest direction turns with the roll.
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
            if options.held_by_stick {
                // The stick figure stands left of the cell's middle, its hand at the middle.
                objects.push(Placed { figure: STICK_FIGURE, root: [root[0] - 12.0, root[1] + 24.0], angles: vec![-std::f64::consts::FRAC_PI_2, 0.0], pose: None, join: None });
                let slot = objects.len() - 1;
                objects.push(Placed { figure: MODEL_FIGURE, root, angles, pose: Some(pose), join: Some((slot, STICK_HAND)) });
                continue;
            }
            objects.push(Placed { figure: MODEL_FIGURE, root, angles, pose: Some(pose), join: None });
            if let (Some((item, _)), Some(hand)) = (&held, hand) {
                // Its angles are set once the hand's orientation is known (below).
                let pose = Pose { facing: options.hold_facing, ..Default::default() };
                objects.push(Placed { figure: ITEM_FIGURE, root, angles: vec![0.0; item.model.parts.len()], pose: Some(pose), join: Some((objects.len() - 1, hand)) });
            }
        }
        Ok(objects)
    };
    let mut keys = vec![key(None)?];
    let frames = options.tween.unwrap_or(1);
    if options.tween.is_some() {
        keys.push(key(Some(*rolls.last().expect("a roll")))?);
    }
    let duration = frames as u32 - 1;
    let mut document = document(canvas, &figures, &keys, duration);
    // A held item rests in the orientation it inherits from the hand (its swing is measured from there), which the hand's own figure
    // gives at each key: the document is read once to find it.
    if let (Some((item, _)), Some(hand)) = (&held, hand) {
        let doc = read(&document)?;
        let holder = doc.figure(MODEL_FIGURE).ok_or("the sheet has no model")?;
        let figure = doc.figure(ITEM_FIGURE).ok_or("the sheet has no item")?;
        let index = *holder.plan.index_of.get(&hand).ok_or("the model has no such part")? as usize;
        for objects in &mut keys {
            for at in 0..objects.len() {
                let Some((slot, _)) = objects[at].join else { continue };
                let found = boxes::locate(holder, objects[slot].pose.as_ref(), None, index).ok_or("the part that holds is not a part of the model")?;
                let mut angles = vec![0.0; item.model.parts.len()];
                boxes::rest_angles_held(figure, objects[at].pose.as_ref(), Some(&found.orientation), 1.0, false, &mut angles);
                objects[at].angles = angles.iter().map(|angle| angle + options.hold_swing.to_radians()).collect();
            }
        }
        document = self::document(canvas, &figures, &keys, duration);
    }
    if let Some(path) = &options.document {
        std::fs::write(path, &document).map_err(|e| format!("{path}: {e}"))?;
    }
    let prepared = styk_eval::prepare(read(&document)?);
    let assets = styk_eval::assets::Assets::build(&prepared.doc);
    // Decoding the texture tells the figure which faces have ink, as the app's decode does.
    let images = styk_raster::decode_all(&prepared.doc, &assets);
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
    // Each tick drawn whole; a tween's cell `i` is taken from the drawing of tick `i`.
    let mut pixels: Vec<u8> = Vec::new();
    let mut faces = 0;
    let (side, width) = ((cell * zoom).round() as usize, size[0] as usize * 4);
    for tick in 0..frames {
        let frame = prepared.evaluate(tick as f64);
        let scene = styk_eval::geometry::build(&prepared.doc, &frame);
        let list = crate::encode_frame(&prepared, &assets, tick as f64, &frame, &scene, true, false);
        faces += list.prims.iter().filter(|p| p.kind & styk_eval::drawlist::F_FACE != 0).count();
        let drawn = styk_raster::render(&list, &images, &view, size, styk_raster::Edges::Smooth).straight();
        if frames == 1 {
            pixels = drawn;
            break;
        }
        pixels.resize(drawn.len(), 0);
        let (column, row) = (tick % columns, tick / columns);
        for y in row * side..((row + 1) * side).min(size[1] as usize) {
            let span = y * width + column * side * 4..y * width + ((column + 1) * side * 4).min(width);
            pixels[span.clone()].copy_from_slice(&drawn[span]);
        }
    }
    image::save_buffer(out, &pixels, size[0], size[1], image::ColorType::Rgba8).map_err(|e| format!("{out}: {e}"))?;
    Ok(format!("{}: {} cells ({} views a turn), {} face records, {}×{} px → {out}", model.name, cells.len(), steps, faces, size[0], size[1]))
}

/// The sheet's document read, refused when a box figure of it was not read as one.
fn read(document: &str) -> Result<styk_eval::doc::Document, String> {
    let tree = styk_doc::json::parse(document.as_bytes()).map_err(|e| format!("the sheet's document: {e}"))?;
    let doc = styk_eval::from_value(&tree, "boxsheet").map_err(|e| format!("the sheet's document: {e}"))?;
    if let Some(note) = doc.notes.iter().find(|note| note.contains("box")) {
        return Err(format!("a figure was not read as a box figure: {note}"));
    }
    Ok(doc)
}

/// The sheet's document: a key for each list of objects (each holding them in the order given), the first lasting `duration` ticks
/// (at least one) before the second.
fn document(canvas: [f64; 2], figures: &[String], keys: &[Vec<Placed>], duration: u32) -> String {
    let keyframes: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(key, objects)| {
            let records: Vec<String> = objects.iter().enumerate().map(|(at, placed)| object(at, placed)).collect();
            format!(
                r#"{{"duration_raw":{},"background_id":0,"background_id_b":0,"background_mix":0,"_stykBackgroundColor":{},"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{}],"object_count":{},"object_draw_order":[{}],"object_draw_order_unique_ids":[{}],"_styk":{{"frameId":"sheet-{key}"}}}}"#,
                if key == 0 { duration.max(1) } else { 1 },
                0xff_8a_8f_96u32,
                records.join(","),
                records.len(),
                (0..records.len()).map(|i| i.to_string()).collect::<Vec<_>>().join(","),
                (1..=records.len()).map(|i| i.to_string()).collect::<Vec<_>>().join(","),
            )
        })
        .collect();
    format!(
        r#"{{"version":5,"canvas_width":{},"canvas_height":{},"fps":24,"auto_easing":true,"backgrounds":[],"figure_types":[{}],"keyframes":[{}]}}"#,
        canvas[0],
        canvas[1],
        figures.join(","),
        keyframes.join(","),
    )
}

/// One object of the sheet.
fn object(at: usize, placed: &Placed) -> String {
    let angles: Vec<String> = placed.angles.iter().map(|a| format!("{a:?}")).collect();
    let pose = placed.pose.as_ref().map_or(String::new(), |pose| {
        let parts: Vec<String> = pose.parts.iter().map(|(id, part)| format!(r#""{id}":{{"turn":{},"tilt":{}}}"#, part.turn, part.tilt)).collect();
        let steps = pose.steps.map_or(String::new(), |steps| format!(r#","steps":{steps}"#));
        let roll = if pose.roll == 0.0 { String::new() } else { format!(r#","roll":{:?}"#, pose.roll) };
        format!(r#","_stykBox":{{"facing":{}{roll}{steps},"parts":{{{}}}}}"#, pose.facing, parts.join(","))
    });
    let join = placed.join.map_or("null".to_string(), |(slot, handle)| format!(r#"{{"target_object_slot":{slot},"target_unique_id":{},"target_handle_id":{handle}}}"#, slot + 1));
    format!(
        r#"{{"object_slot":{at},"unique_id":{},"figure_type_id":{},"root_x":{},"root_y":{},"scale":1,"color_override_raw":0,"field28":0,"angles":[{}],"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":{join}{pose}}}"#,
        at + 1,
        placed.figure,
        placed.root[0],
        placed.root[1],
        angles.join(",")
    )
}
