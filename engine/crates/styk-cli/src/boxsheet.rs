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
//!   --offset PART=X,Y   a part moved from where it hangs, X to the viewer's right and Y up in texels of the model as the figure
//!                       stands upright and unmirrored (it rolls with the figure; what hangs from the part moves with it), repeatable
//!   --tween-offset PART=X,Y
//!                       with --tween: PART's offset at the tween's second key, in place of its --offset (an arm stretching out),
//!                       repeatable
//!   --tween-back        with --tween: a third key as the first, the N frames spread over the way there and back (out and back)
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
//!   --depth-check PATH  also judge the order the engine draws the faces in against a depth test, which draws every pixel from the
//!                       nearest face there that has ink: each cell's pixels drawn otherwise, written to PATH as JSON (one sample a
//!                       pixel at its centre, both pictures from the same face records, so only the order tells them apart); not
//!                       with --hold or --held-by-stick
//!   --truth PATH        with --depth-check: the depth-tested sheet as a picture

use styk_eval::boxes::{self, Pose};

struct Options {
    steps: Option<u32>,
    facings: Vec<f64>,
    rolls: Vec<f64>,
    tween: Option<usize>,
    turns: Vec<(String, f64)>,
    tilts: Vec<(String, f64)>,
    swings: Vec<(String, f64)>,
    offsets: Vec<(String, [f64; 2])>,
    tween_offsets: Vec<(String, [f64; 2])>,
    tween_back: bool,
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
    depth_check: Option<String>,
    truth: Option<String>,
}

fn options(rest: &[String]) -> Result<Options, String> {
    let mut options = Options { steps: None, facings: Vec::new(), rolls: Vec::new(), tween: None, turns: Vec::new(), tilts: Vec::new(), swings: Vec::new(), offsets: Vec::new(), tween_offsets: Vec::new(), tween_back: false, walk: None, columns: 8, zoom: 4.0, cell: None, document: None, hold: None, hold_facing: 0.0, hold_swing: 0.0, hold_unit: 1.0, held_by_stick: false, depth_check: None, truth: None };
    let mut args = rest.iter();
    let number = |value: Option<&String>, name: &str| -> Result<f64, String> { value.and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).ok_or(format!("{name} needs a number")) };
    let pair = |value: Option<&String>, name: &str| -> Result<(String, f64), String> {
        let (part, degrees) = value.and_then(|v| v.split_once('=')).ok_or(format!("{name} needs PART=DEGREES"))?;
        Ok((part.to_string(), degrees.parse::<f64>().map_err(|_| format!("{name} {part}: not a number"))?))
    };
    let point = |value: Option<&String>, name: &str| -> Result<(String, [f64; 2]), String> {
        let (part, xy) = value.and_then(|v| v.split_once('=')).ok_or(format!("{name} needs PART=X,Y"))?;
        let (x, y) = xy.split_once(',').ok_or(format!("{name} {part}: needs X,Y"))?;
        let number = |text: &str| text.trim().parse::<f64>().ok().filter(|n| n.is_finite() && n.abs() <= boxes::MAX_OFFSET).ok_or(format!("{name} {part}: not a number within {} texels", boxes::MAX_OFFSET));
        Ok((part.to_string(), [number(x)?, number(y)?]))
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
            "--offset" => options.offsets.push(point(args.next(), "--offset")?),
            "--tween-offset" => options.tween_offsets.push(point(args.next(), "--tween-offset")?),
            "--tween-back" => options.tween_back = true,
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
            "--depth-check" => options.depth_check = Some(args.next().ok_or("--depth-check needs a path")?.clone()),
            "--truth" => options.truth = Some(args.next().ok_or("--truth needs a path")?.clone()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if options.depth_check.is_some() && (options.hold.is_some() || options.held_by_stick) {
        return Err("--depth-check judges one model a cell: not with --hold or --held-by-stick".into());
    }
    if options.truth.is_some() && options.depth_check.is_none() {
        return Err("--truth needs --depth-check".into());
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
    if options.tween.is_none() && (options.tween_back || !options.tween_offsets.is_empty()) {
        return Err("--tween-offset and --tween-back need --tween".into());
    }
    Ok(options)
}

pub fn run(args: &[String]) -> i32 {
    let [model_path, texture_path, out, rest @ ..] = args else {
        eprintln!("usage: styk boxsheet <model.json> <texture.png> <out.png> [--steps 8|16] [--facing D] [--roll D] [--tween N] [--turn PART=D] [--tilt PART=D] [--swing PART=D] [--offset PART=X,Y] [--tween-offset PART=X,Y] [--tween-back] [--walk N] [--columns N] [--zoom Z] [--cell T] [--document PATH] [--hold ITEM.json ITEM.png PART] [--hold-facing D] [--hold-swing D] [--hold-unit U] [--held-by-stick]");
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
    for id in options.turns.iter().chain(&options.tilts).chain(&options.swings).map(|(id, _)| id).chain(options.offsets.iter().chain(&options.tween_offsets).map(|(id, _)| id)) {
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
    // A part moved from where it hangs reaches as much farther.
    reach_of += options.offsets.iter().chain(&options.tween_offsets).map(|(_, [x, y])| x.hypot(*y)).fold(0.0, f64::max);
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
    // The objects of one key: every cell's model rolled as the cell says, or `roll` (a tween's second key), its parts moved by
    // `offsets`.
    let key = |roll: Option<f64>, offsets: &[(String, [f64; 2])]| -> Result<Vec<Placed>, String> {
        let mut objects: Vec<Placed> = Vec::new();
        for (at, &(facing, phase, cell_roll)) in cells.iter().enumerate() {
            let mut pose = Pose { facing, roll: roll.unwrap_or(cell_roll), steps: Some(steps), ..Default::default() };
            for (id, degrees) in &options.turns {
                pose.parts.entry(part_of(id)? as u32 + 1).or_default().turn = *degrees;
            }
            for (id, degrees) in &options.tilts {
                pose.parts.entry(part_of(id)? as u32 + 1).or_default().tilt = *degrees;
            }
            for (id, offset) in offsets {
                pose.parts.entry(part_of(id)? as u32 + 1).or_default().offset = *offset;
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
    let mut keys = vec![key(None, &options.offsets)?];
    let frames = options.tween.unwrap_or(1);
    // A tween's keys last its frames between them: one interval, or there and back (the way there the longer half).
    let mut durations = vec![(frames as u32 - 1).max(1)];
    if options.tween.is_some() {
        // The second key's offsets: each --tween-offset in place of its part's --offset.
        let mut moved: Vec<(String, [f64; 2])> = options.offsets.iter().filter(|(id, _)| !options.tween_offsets.iter().any(|(other, _)| other == id)).cloned().collect();
        moved.extend(options.tween_offsets.iter().cloned());
        keys.push(key(Some(*rolls.last().expect("a roll")), &moved)?);
        durations.push(1);
        if options.tween_back {
            let there = (frames as u32 - 1).div_ceil(2).max(1);
            durations = vec![there, (frames as u32 - 1 - there).max(1), 1];
            keys.push(key(None, &options.offsets)?);
        }
    }
    let mut document = document(canvas, &figures, &keys, &durations);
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
        document = self::document(canvas, &figures, &keys, &durations);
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
    let mut check = match &options.depth_check {
        Some(_) => {
            let picture = image::open(texture_path).map_err(|e| format!("{texture_path}: {e}"))?.to_rgba8();
            Some(DepthCheck::new(picture, size, side, columns, cells.len()))
        }
        None => None,
    };
    for tick in 0..frames {
        let frame = prepared.evaluate(tick as f64);
        let scene = styk_eval::geometry::build(&prepared.doc, &frame);
        let list = crate::encode_frame(&prepared, &assets, tick as f64, &frame, &scene, true, false);
        faces += list.prims.iter().filter(|p| p.kind & styk_eval::drawlist::F_FACE != 0).count();
        if let Some(check) = check.as_mut() {
            // One object a cell; a tween's cell `i` is its object at tick `i`.
            let taken: Vec<usize> = if frames == 1 { (0..cells.len()).collect() } else { vec![tick] };
            for at in taken {
                check.cell(&scene, view.matrix, at);
            }
        }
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
    let mut summary = format!("{}: {} cells ({} views a turn), {} face records, {}×{} px → {out}", model.name, cells.len(), steps, faces, size[0], size[1]);
    if let (Some(check), Some(path)) = (check, &options.depth_check) {
        let rows: Vec<String> = cells
            .iter()
            .zip(&check.cells)
            .map(|(&(facing, _, roll), judged)| {
                let found = judged.found;
                format!(
                    r#"{{"facing":{facing},"roll":{roll},"covered":{},"wrong":{},"free":{},"ordered":{},"interleaved":{},"crossing":{},"circles":{},"untested":{}}}"#,
                    judged.covered, judged.wrong, judged.free, found.ordered, found.interleaved, found.crossing, found.circles, found.untested
                )
            })
            .collect();
        let sum = |of: fn(&Judged) -> usize| check.cells.iter().map(of).sum::<usize>();
        let (covered, wrong, free) = (sum(|c| c.covered), sum(|c| c.wrong), sum(|c| c.free));
        std::fs::write(path, format!(r#"{{"name":{:?},"steps":{steps},"covered":{covered},"wrong":{wrong},"free":{free},"cells":[{}]}}"#, model.name, rows.join(","))).map_err(|e| format!("{path}: {e}"))?;
        if let Some(truth) = &options.truth {
            image::save_buffer(truth, &check.truth, size[0], size[1], image::ColorType::Rgba8).map_err(|e| format!("{truth}: {e}"))?;
        }
        summary += &format!("; drawn otherwise by a depth test: {wrong} of {covered} pixels → {path}");
    }
    Ok(summary)
}

/// The order of a sheet's faces judged against a depth test (`--depth-check`): the pictures are made here from the faces the engine
/// encodes, one sample a pixel at its centre, so they differ only where their orders do. Besides the engine's order and the depth
/// test, a third order puts every face of the figure on its own (`boxes::order_solids`), as if a part could be drawn in pieces:
/// what is left wrong then is where faces pass through each other, which no order of whole faces can draw.
struct DepthCheck {
    picture: image::RgbaImage,
    size: [u32; 2],
    side: usize,
    columns: usize,
    cells: Vec<Judged>,
    /// The depth-tested sheet (straight RGBA).
    truth: Vec<u8>,
}

/// What the check found in one cell.
#[derive(Clone, Copy, Default)]
struct Judged {
    /// Pixels a face covers.
    covered: usize,
    /// Pixels a depth test draws otherwise than the engine's order.
    wrong: usize,
    /// Pixels a depth test draws otherwise than an order of every face on its own.
    free: usize,
    /// How the engine found the order of the parts (`boxes::order_parts`).
    found: boxes::Ordered,
}

/// One face record as the check draws it: where its picture's upper-left corner is drawn and its two edges from there (pixels), its
/// depth there and along each edge, its picture in texels, its layer, its place in the order the engine draws, and the face it lies
/// on (itself for a face of layer 0).
struct CheckedFace {
    o: [f64; 2],
    u: [f64; 2],
    v: [f64; 2],
    z: [f64; 3],
    rect: boxes::FaceRect,
    layer: u8,
    order: u32,
    base: u32,
}

/// The sheet's background, as the check draws it.
const BACKGROUND: [u8; 4] = [41, 41, 43, 255];

impl DepthCheck {
    fn new(picture: image::RgbaImage, size: [u32; 2], side: usize, columns: usize, cells: usize) -> DepthCheck {
        let truth = BACKGROUND.repeat(size[0] as usize * size[1] as usize);
        DepthCheck { picture, size, side, columns, cells: vec![Judged::default(); cells], truth }
    }

    /// Judges cell `at`, the box figure in slot `at` of `scene`, drawn through `matrix` (the sheet's view).
    fn cell(&mut self, scene: &styk_eval::geometry::Scene, matrix: [f64; 6], at: usize) {
        let to_pixel = |p: [f64; 2]| [matrix[0] * p[0] + matrix[2] * p[1] + matrix[4], matrix[1] * p[0] + matrix[3] * p[1] + matrix[5]];
        let mut faces: Vec<CheckedFace> = Vec::new();
        let mut texture = [1, 1];
        for it in scene.items.iter().filter(|it| it.slot as usize == at && it.flags & styk_eval::geometry::ITEM_BOX != 0) {
            let Some(fig) = scene.figures.get(it.figure as usize) else { continue };
            let (Some(figure), Some((part, picture))) = (fig.box_figure.as_deref(), styk_eval::geometry::box_picture(scene, fig, it)) else { continue };
            texture = figure.texture;
            let position = figure.position[it.index as usize] as usize;
            let Some(depth) = scene.objects.get(at).and_then(|object| object.boxes.get(position)).map(|placed| placed.depth) else { continue };
            let ink = figure.ink();
            // The faces of layer 0 of this part so far, by cube and face: what a second layer's face lies on.
            let mut bases: Vec<(usize, u8, u32)> = Vec::new();
            boxes::part_faces(&picture, part, |cube| ink.map_or(boxes::ALL_FACES, |ink| ink.faces(figure, position, cube)), |cube, quad| {
                let shape = &part.cubes[cube];
                let Some(rect) = shape.faces[quad.face as usize] else { return };
                let corners = boxes::view_corners(&picture, shape);
                let [ul, ur, _, ll] = quad.face.corners().map(usize::from);
                let [o, u, v] = [ul, ur, ll].map(|c| to_pixel(picture.place(corners[c])));
                let order = faces.len() as u32;
                let under = shape.under.map_or(cube, usize::from);
                let base = match bases.iter().find(|&&(c, f, _)| c == under && f == quad.face as u8) {
                    Some(&(_, _, base)) if shape.layer == 1 => base,
                    _ => {
                        bases.push((cube, quad.face as u8, order));
                        order
                    }
                };
                faces.push(CheckedFace {
                    o,
                    u: [u[0] - o[0], u[1] - o[1]],
                    v: [v[0] - o[0], v[1] - o[1]],
                    z: [depth + corners[ul][2], corners[ur][2] - corners[ul][2], corners[ll][2] - corners[ul][2]],
                    rect,
                    layer: shape.layer,
                    order,
                    base,
                });
            });
        }
        // Every face of layer 0 on its own, in the order of the guess (the depth of its centre, farther first), then ordered.
        let mut guess: Vec<(f64, u32)> = faces.iter().filter(|face| face.base == face.order).map(|face| (face.z[0] + (face.z[1] + face.z[2]) / 2.0, face.order)).collect();
        guess.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let solids: Vec<boxes::Solid> = guess
            .iter()
            .map(|&(depth, order)| {
                let face = &faces[order as usize];
                let centre = [face.o[0] + (face.u[0] + face.v[0]) / 2.0, face.o[1] + (face.u[1] + face.v[1]) / 2.0, depth];
                boxes::Solid::flat(centre, [face.u[0] / 2.0, face.u[1] / 2.0, face.z[1] / 2.0], [face.v[0] / 2.0, face.v[1] / 2.0, face.z[2] / 2.0])
            })
            .collect();
        let mut free = Vec::new();
        boxes::order_solids(&solids, &mut free);
        let mut rank = vec![u32::MAX; faces.len()];
        for (place, &at) in free.iter().enumerate() {
            rank[guess[at as usize].1 as usize] = place as u32;
        }
        // Every face's samples: (pixel, depth, layer, order, colour), the transparent ones left out.
        let (column, row) = (at % self.columns, at / self.columns);
        let [x0, y0] = [column * self.side, row * self.side];
        let [x1, y1] = [(x0 + self.side).min(self.size[0] as usize), (y0 + self.side).min(self.size[1] as usize)];
        let scale = [self.picture.width() as f64 / texture[0] as f64, self.picture.height() as f64 / texture[1] as f64];
        let mut samples: Vec<(usize, f64, u8, u32, [u8; 4])> = Vec::new();
        for face in &faces {
            let det = face.u[0] * face.v[1] - face.u[1] * face.v[0];
            if det == 0.0 {
                continue;
            }
            let corners = [face.o, [face.o[0] + face.u[0], face.o[1] + face.u[1]], [face.o[0] + face.v[0], face.o[1] + face.v[1]], [face.o[0] + face.u[0] + face.v[0], face.o[1] + face.u[1] + face.v[1]]];
            let low = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::INFINITY, f64::min);
            let high = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::NEG_INFINITY, f64::max);
            let (px0, px1) = ((low(0).floor().max(x0 as f64)) as usize, (high(0).ceil().min(x1 as f64)).max(0.0) as usize);
            let (py0, py1) = ((low(1).floor().max(y0 as f64)) as usize, (high(1).ceil().min(y1 as f64)).max(0.0) as usize);
            let [ru0, rv0, ru1, rv1] = face.rect.bounds();
            for y in py0..py1 {
                for x in px0..px1 {
                    let d = [x as f64 + 0.5 - face.o[0], y as f64 + 0.5 - face.o[1]];
                    let s = (d[0] * face.v[1] - d[1] * face.v[0]) / det;
                    let t = (face.u[0] * d[1] - face.u[1] * d[0]) / det;
                    if !(0.0..1.0).contains(&s) || !(0.0..1.0).contains(&t) {
                        continue;
                    }
                    // The texel, clamped half a pixel of the picture inside the face's rectangle, as the renderers sample it.
                    let texel = |at: f64, low: f64, high: f64, scale: f64| (at * scale).max(low * scale + 0.5).min(high * scale - 0.5).floor().max(0.0) as u32;
                    let tx = texel(face.rect.u + s * face.rect.w, ru0, ru1, scale[0]).min(self.picture.width() - 1);
                    let ty = texel(face.rect.v + t * face.rect.h, rv0, rv1, scale[1]).min(self.picture.height() - 1);
                    let colour = self.picture.get_pixel(tx, ty).0;
                    if colour[3] == 0 {
                        continue;
                    }
                    samples.push((y * self.size[0] as usize + x, face.z[0] + s * face.z[1] + t * face.z[2], face.layer, face.order, colour));
                }
            }
        }
        samples.sort_by(|a, b| a.0.cmp(&b.0).then(a.3.cmp(&b.3)));
        let over = |stack: &mut dyn Iterator<Item = [u8; 4]>| {
            let mut out = [BACKGROUND[0] as f64, BACKGROUND[1] as f64, BACKGROUND[2] as f64];
            for colour in stack {
                let a = colour[3] as f64 / 255.0;
                for k in 0..3 {
                    out[k] = colour[k] as f64 * a + out[k] * (1.0 - a);
                }
            }
            out.map(|v| v.round().clamp(0.0, 255.0) as u8)
        };
        let mut judged = Judged::default();
        let mut start = 0;
        let mut sorted: Vec<(f64, u8, u32, [u8; 4])> = Vec::new();
        while start < samples.len() {
            let pixel = samples[start].0;
            let end = start + samples[start..].iter().take_while(|s| s.0 == pixel).count();
            let painted = over(&mut samples[start..end].iter().map(|s| s.4));
            sorted.clear();
            sorted.extend(samples[start..end].iter().map(|s| (s.1, s.2, s.3, s.4)));
            // Every face on its own: by the rank of the face it lies on, a second layer after it.
            sorted.sort_by_key(|s| (rank[faces[s.2 as usize].base as usize], s.1, s.2));
            let pieces = over(&mut sorted.iter().map(|s| s.3));
            // Farther first; a second layer over the face under it (they lie at the same depth), then the engine's order.
            sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            let tested = over(&mut sorted.iter().map(|s| s.3));
            judged.covered += 1;
            judged.wrong += usize::from(painted != tested);
            judged.free += usize::from(pieces != tested);
            self.truth[pixel * 4..pixel * 4 + 3].copy_from_slice(&tested);
            start = end;
        }
        // How the engine found the order of the parts: the parts in the order of the guess, as the geometry gives them.
        if let (Some(object), Some(fig)) = (scene.objects.get(at), scene.items.iter().find(|it| it.slot as usize == at).and_then(|it| scene.figures.get(it.figure as usize)))
            && let Some(figure) = fig.box_figure.as_deref()
        {
            let mut parts: Vec<(f64, u32)> = figure.order.iter().enumerate().filter(|(position, _)| object.boxes.get(*position).is_some()).map(|(position, &index)| (object.boxes[position].centre_depth, index)).collect();
            parts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut order = Vec::new();
            judged.found = boxes::order_parts(parts.iter().filter_map(|&(_, index)| Some((fig.segments[index as usize].box_part.as_deref()?, &object.boxes[figure.position[index as usize] as usize]))), &mut order);
        }
        self.cells[at] = judged;
    }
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

/// The sheet's document: a key for each list of objects (each holding them in the order given), each lasting its `durations` ticks
/// before the next.
fn document(canvas: [f64; 2], figures: &[String], keys: &[Vec<Placed>], durations: &[u32]) -> String {
    let keyframes: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(key, objects)| {
            let records: Vec<String> = objects.iter().enumerate().map(|(at, placed)| object(at, placed)).collect();
            format!(
                r#"{{"duration_raw":{},"background_id":0,"background_id_b":0,"background_mix":0,"_stykBackgroundColor":{},"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{}],"object_count":{},"object_draw_order":[{}],"object_draw_order_unique_ids":[{}],"_styk":{{"frameId":"sheet-{key}"}}}}"#,
                durations.get(key).copied().unwrap_or(1),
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
        let parts: Vec<String> = pose
            .parts
            .iter()
            .map(|(id, part)| {
                let offset = if part.offset == [0.0; 2] { String::new() } else { format!(r#","offset":[{:?},{:?}]"#, part.offset[0], part.offset[1]) };
                format!(r#""{id}":{{"turn":{},"tilt":{}{offset}}}"#, part.turn, part.tilt)
            })
            .collect();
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
