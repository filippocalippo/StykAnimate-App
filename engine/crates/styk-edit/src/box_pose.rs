//! Box figures in the editor (docs/engine/boxes.md "Commands", the feature's contract docs/BLOCKS.md): a figure made from a box
//! model and its picture (`insertBoxFigure`), its views changed (`setBoxFacing`, `setBoxPart`, `stepBoxTurn`, `setBoxSteps`), a
//! part moved from where it hangs or put back (`setBoxPart`, `moveBoxPart`, `resetBoxPart`), its flip, a new skin or shape for every
//! instance (`replaceBoxPicture`, `replaceBoxModel`), and what the interface reads of a pose (`getBoxPose`).
//!
//! **A change of view keeps every swing.** A part's stored angle is its swing plus its rest direction in the view on show
//! (`styk_eval::boxes`, "A swing"). A command that changes a view works out every part's rest angle before and after with the
//! engine's own functions (`boxes::rest_angles`, `Model::rest_angles`) and moves each stored angle by the change of its part's
//! rest angle: the part whose turn or tilt changed and every part whose view follows it, whatever the evaluation's rule for what a
//! part carries. No rest direction is worked out here.
//!
//! Turns, tilts and the facing are stored in degrees as given and rounded to a view when evaluated; a step command lands on a
//! whole step. A part's offset is stored in texels of the figure's own frame (`boxes::PartPose::offset`) and changes no view, so no
//! stored angle moves with it. Each command is one history entry, or part of the gesture that is open (`object_edit`): a dragged turn of many
//! steps is one undo.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use styk_doc::{Blob, Obj, Value};
use styk_eval::boxes::{self, Orientation, PartPose, Pose};
use styk_eval::doc::Figure;

use crate::record::{num, uid};
use crate::sheet::items;
use crate::{EditError, Editor};

/// The prefix of a PNG picture's data URL, as every picture of the document is stored.
const PNG_PREFIX: &str = "data:image/png;base64,";
/// The largest side of a box figure's picture in pixels: the largest texture drawn eight times finer.
const MAX_PICTURE_SIDE: u32 = 8192;
/// Scene units a texel when the caller does not say: a character 32 texels tall stands 128 units tall.
const DEFAULT_UNIT: f64 = 4.0;
/// How far apart two coordinates of a model may be and still count as each other's mirror image (texels).
const TWIN_TOLERANCE: f64 = 1e-6;
/// How far from its rest direction a part's stored angle may be and still be at rest for `resetBoxPart` (radians): the rounding of
/// a turn worked out in floating point, never a swing a person made.
const REST_TOLERANCE: f64 = 1e-12;

fn invalid(key: &str) -> EditError {
    EditError::Invalid(key.into())
}

/// Whether `figure` (a definition as stored) is a box figure: it carries `_styk.box`.
pub(crate) fn is_box_figure(figure: &Value) -> bool {
    figure.path(&["_styk", "box"]).is_some_and(Value::is_object)
}

/// The width and height a PNG's header gives, `None` for bytes that are not a PNG.
fn png_size(bytes: &[u8]) -> Option<[u32; 2]> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let word = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Some([word(16), word(20)])
}

/// A box figure's picture as the document stores it: PNG bytes handed over as bytes (a blob, `call_with_bytes`) become the
/// blob of a PNG data URL sharing them, a PNG data URL stays as given. Its size must be the texture's, or a whole multiple of it
/// the same on both sides (a picture drawn finer), and at most [`MAX_PICTURE_SIDE`] pixels a side.
fn picture_value(picture: &Value, texture: [u32; 2]) -> Result<Value, EditError> {
    let refused = || invalid("errors.boxFigures.thePictureIsNotAPngOfTheShapesSize");
    let (stored, bytes) = match picture {
        Value::Blob(blob) if blob.prefix.is_empty() || &*blob.prefix == PNG_PREFIX => {
            (Value::Blob(Arc::new(Blob { prefix: Arc::from(PNG_PREFIX), bytes: blob.bytes.clone() })), blob.bytes.clone())
        }
        Value::Str(text) if text.starts_with(PNG_PREFIX) => (picture.clone(), picture.payload_bytes().ok_or_else(refused)?),
        _ => return Err(refused()),
    };
    let [width, height] = png_size(&bytes).ok_or_else(refused)?;
    let fits = width > 0 && width <= MAX_PICTURE_SIDE && height <= MAX_PICTURE_SIDE && width % texture[0] == 0 && height % texture[1] == 0 && width / texture[0] == height / texture[1];
    if !fits {
        return Err(refused());
    }
    Ok(stored)
}

/// The definition and the pose record of the figure `insertBoxFigure` makes from `options` (`{model, picture, name?, facing?, steps?,
/// unit?, source?}`), before it is inserted: the figure at the origin with every part at rest in its view. Without `needs_picture` the
/// picture may be absent (the figure then names none): what `boxFigureRecord` answers for a preview the interface draws.
fn box_figure_record(options: &Value, needs_picture: bool) -> Result<(Value, Value), EditError> {
    let record = options.get("model").filter(|m| m.is_object()).ok_or_else(|| invalid("errors.boxFigures.theShapeCannotBeRead"))?;
    let model = boxes::parse_model(record).map_err(|_| invalid("errors.boxFigures.theShapeCannotBeRead"))?;
    let picture = match options.get("picture").filter(|p| !p.is_null()) {
        None if !needs_picture => None,
        given => Some(picture_value(given.unwrap_or(&Value::Null), model.texture)?),
    };
    let unit = match options.get("unit").filter(|v| !v.is_null()) {
        None => DEFAULT_UNIT,
        Some(v) => v.as_f64().filter(|u| u.is_finite() && *u > 0.0 && *u <= 1000.0).ok_or_else(|| invalid("errors.boxFigures.chooseAPositiveSize"))?,
    };
    let facing = degrees(options.get("facing"))?.unwrap_or(0.0);
    let steps = match options.get("steps").filter(|v| !v.is_null()) {
        None => None,
        Some(value) => Some(steps_value(value)?),
    };
    let source = options.get("source").filter(|v| !v.is_null());
    if source.is_some_and(|s| !s.is_object()) {
        return Err(invalid("errors.boxFigures.theSourceIsNotARecord"));
    }
    let name = match options.get("name").filter(|v| !v.is_null()) {
        None => model.name.clone(),
        Some(name) => name.as_str().map(str::trim).filter(|n| !n.is_empty() && n.encode_utf16().count() <= 160).ok_or_else(|| invalid("errors.boxFigures.chooseANameOf1To160Characters"))?.to_string(),
    };
    let mut figure = boxes::figure_from_model(record, &model, 1, "", unit).as_obj().cloned().unwrap_or_default();
    figure.set("name", Value::str(&name));
    if let Some(picture) = picture
        && let Some(asset) = figure.get_mut("image_assets").and_then(Value::make_arr).and_then(|a| a.get_mut(0)).and_then(Value::make_obj)
    {
        asset.set("data_url", picture);
        asset.set("mime_type", Value::str("image/png"));
    }
    let mut styk = figure.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
    let mut header = styk.get("box").and_then(Value::as_obj).cloned().unwrap_or_default();
    if let Some(source) = source {
        header.set("source", source.clone());
    }
    styk.set("box", Value::object(header));
    figure.set("_styk", Value::object(styk));
    let figure = Value::object(figure);
    // Every part at rest in the view it is placed in.
    let pose = Pose { facing, steps, ..Pose::default() };
    let mut object = crate::figures::create_object(&figure, 1, 0.0, 0.0).as_obj().cloned().unwrap_or_default();
    object.set("angles", Value::nums(&model.rest_angles(Some(&pose), unit, false)));
    if pose != Pose::default() {
        object.set("_stykBox", pose_record(None, &pose));
    }
    Ok((figure, Value::object(object)))
}

/// `{x, y}` of finite numbers.
fn point(value: &Value) -> Option<[f64; 2]> {
    let (x, y) = (num(value, "x")?, num(value, "y")?);
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

/// A finite angle in degrees, `None` when absent.
fn degrees(value: Option<&Value>) -> Result<Option<f64>, EditError> {
    match value.filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v.as_f64().filter(|n| n.is_finite()).map(Some).ok_or_else(|| invalid("errors.boxFigures.anglesMustBeFiniteDegrees")),
    }
}

/// A view count: 8 or 16.
fn steps_value(value: &Value) -> Result<u32, EditError> {
    value.as_f64().filter(|n| boxes::STEPS.iter().any(|&s| s as f64 == *n)).map(|n| n as u32).ok_or_else(|| invalid("errors.boxFigures.chooseEightOrSixteenViews"))
}

/// `value` moved `by` whole steps of `steps` views a turn: from the step it shows ([`boxes::step_index`]'s rounding), wrapped
/// into the half turn either side of the front, in degrees.
fn stepped(value: f64, steps: u32, by: f64) -> f64 {
    let count = steps as f64;
    let index = (value * count / 360.0).round() + by;
    let half = count / 2.0;
    let wrapped = (index + half - 1.0).rem_euclid(count) - half + 1.0;
    let degrees = wrapped * 360.0 / count;
    if degrees == 0.0 { 0.0 } else { degrees }
}

/// The stored form of `pose` over `old` (the record it replaces, read; its fields this engine does not read are kept): the facing,
/// the roll when it is not 0, the pose's own view count when it has one, and an entry for each part whose turn, tilt or offset is not
/// 0, by segment id ascending (as JavaScript orders such keys).
fn pose_record(old: Option<&Value>, pose: &Pose) -> Value {
    let mut record = old.and_then(Value::as_obj).cloned().unwrap_or_default();
    record.set("facing", Value::Num(if pose.facing == 0.0 { 0.0 } else { pose.facing }));
    if pose.roll != 0.0 {
        record.set("roll", Value::Num(pose.roll));
    } else {
        record.remove("roll");
    }
    match pose.steps {
        Some(steps) => record.set("steps", Value::Num(steps as f64)),
        None => {
            record.remove("steps");
        }
    }
    let old_parts = old.and_then(|o| o.get("parts")).and_then(Value::as_obj);
    // The entries the pose has and those the old record had (a part turned back to 0 keeps what else its entry held).
    let ids: std::collections::BTreeSet<u32> = pose.parts.keys().copied().chain(old_parts.into_iter().flat_map(|p| p.keys().filter_map(|k| k.parse::<u32>().ok()))).collect();
    let mut parts = Obj::new();
    for id in ids {
        let part = pose.part(id);
        let key = id.to_string();
        let mut entry = old_parts.and_then(|p| p.get(&key)).and_then(Value::as_obj).cloned().unwrap_or_default();
        for (name, value) in [("turn", part.turn), ("tilt", part.tilt)] {
            if value != 0.0 {
                entry.set(name, Value::Num(value));
            } else {
                entry.remove(name);
            }
        }
        boxes::store_offset(&mut entry, part.offset);
        if !entry.is_empty() {
            parts.set(&key, Value::object(entry));
        }
    }
    if parts.is_empty() {
        record.remove("parts");
    } else {
        record.set("parts", Value::object(parts));
    }
    Value::object(record)
}

/// The pose an object's record holds, as the evaluation reads it: `None` for none, and for one the evaluation leaves out (it is
/// drawn as if it had none, so a command starts from there and writes a pose it can read).
fn read_pose(object: &Value) -> Option<Pose> {
    object.get("_stykBox").filter(|v| !v.is_null()).and_then(|v| boxes::parse_pose(v).ok())
}

/// The scale and mirror an object is drawn with, as the evaluation reads them.
fn drawn_as(object: &Value) -> (f64, bool) {
    (num(object, "scale").unwrap_or(1.0), object.get("image_text_flags").is_some_and(Value::truthy))
}

/// The rest angle of every segment of `figure`, by index, in `pose`, its root inheriting `held` (the orientation of the part it is
/// held by, [`held_orientation`]): what the evaluation draws its swings from.
fn rest_angles(figure: &Figure, pose: Option<&Pose>, held: Option<&Orientation>, (scale, mirror): (f64, bool)) -> Vec<f64> {
    let mut out = vec![0.0; figure.segments.len()];
    boxes::rest_angles_held(figure, pose, held, scale, mirror, &mut out);
    out
}

/// The angles of `object` as stored, one for each of the definition's segments (its own angle where the pose has none).
fn stored_angles(object: &Value, definition: &Value) -> Vec<f64> {
    let own: Vec<Value> = object.get("angles").and_then(Value::elements).map(|e| e.iter().collect()).unwrap_or_default();
    items(definition.get("segments")).iter().enumerate().map(|(i, segment)| own.get(i).and_then(Value::as_f64).or_else(|| num(segment, "angle_rad")).unwrap_or(0.0)).collect()
}

/// `object`'s angles moved by the change from the rest angles `old` to `new`, so every part keeps its swing; `None` when no rest
/// angle changed.
fn shifted_angles(object: &Value, definition: &Value, old: &[f64], new: &[f64]) -> Option<Value> {
    (old != new).then(|| {
        let angles: Vec<f64> = stored_angles(object, definition).into_iter().enumerate().map(|(i, angle)| angle + (new.get(i).copied().unwrap_or(0.0) - old.get(i).copied().unwrap_or(0.0))).collect();
        Value::nums(&angles)
    })
}

/// `object`'s record with its pose `after` in place of `before`, every part keeping its swing: each stored angle moves by the
/// change of its part's rest angle. `held` is what the figure inherits from the part it is held by, which this change leaves alone.
fn reposed(object: &Value, definition: &Value, figure: &Figure, held: Option<&Orientation>, before: Option<&Pose>, after: &Pose) -> Obj {
    let drawn = drawn_as(object);
    let (old, new) = (rest_angles(figure, before, held, drawn), rest_angles(figure, Some(after), held, drawn));
    let mut record = object.as_obj().cloned().unwrap_or_default();
    if let Some(angles) = shifted_angles(object, definition, &old, &new) {
        record.set("angles", angles);
    }
    let stored = object.get("_stykBox").filter(|_| before.is_some());
    record.set("_stykBox", pose_record(stored, after));
    record.remove("runtime_segments");
    record
}

/// How long a chain of figures holding one another is followed.
const MAX_HOLD_DEPTH: usize = 64;

/// The slot in `objects` of the figure `object` is joined to, and the segment id of the handle it is joined at (none at the root).
fn holder(objects: &[Value], object: &Value) -> Option<(usize, u32)> {
    let join = object.get("join").filter(|join| join.is_object())?;
    let handle = num(join, "target_handle_id").filter(|h| *h >= 1.0)? as u32;
    let slot = match num(join, "target_unique_id") {
        Some(target) => objects.iter().position(|o| num(o, "unique_id") == Some(target)),
        None => crate::record::join_target(object),
    }?;
    Some((slot, handle))
}

/// Where the figure at `slot` of `objects` is held after a flip that flips its holder (`flipped` says which slots the command flips):
/// the holder's slot and the segment id of the mirror-image part of the one it is held at, which the flip gives that part's pose
/// ([`twins`]; a sword in a raised right hand goes to the left hand, raised now), so the flipped picture is the mirror image with
/// what was held still held. `None` when it is held by no part of a box figure the command flips, or the part has no mirror image.
fn mirrored_hold(document: &styk_eval::doc::Document, objects: &[Value], slot: usize, flipped: &dyn Fn(usize) -> bool) -> Option<(usize, u32)> {
    let (at, handle) = holder(objects, objects.get(slot)?)?;
    if !flipped(at) {
        return None;
    }
    let figure = document.figure(num(objects.get(at)?, "figure_type_id")? as u32)?;
    let boxes = figure.box_figure.as_deref()?;
    let index = figure.segments.iter().position(|s| s.id == handle)?;
    let position = boxes.position.get(index).copied().filter(|&p| p != u32::MAX)? as usize;
    let twin = *twins(figure, &boxes.order, &boxes.parent).get(position)?;
    (twin != position).then(|| (at, figure.segments[boxes.order[twin] as usize].id))
}

/// Each figure's box pose by slot: as stored ([`read_pose`]), or as a command is about to leave it.
type PoseOf<'a> = dyn Fn(usize) -> Option<Pose> + 'a;

/// The orientation the figure at `slot` of `objects` inherits from the part of a box figure it is held by, as the evaluation gives
/// it (`boxes::locate`, with what its holder inherits in turn): `None` for a figure that does not inherit (`_styk.box.inherit`) or
/// is held by no part of a box figure.
fn held_orientation(document: &styk_eval::doc::Document, objects: &[Value], slot: usize, depth: usize) -> Option<Orientation> {
    held_orientation_posed(document, objects, slot, depth, &|at| objects.get(at).and_then(read_pose))
}

/// [`held_orientation`] with each figure posed as `pose_of` says.
fn held_orientation_posed(document: &styk_eval::doc::Document, objects: &[Value], slot: usize, depth: usize, pose_of: &PoseOf) -> Option<Orientation> {
    let figure = document.figure(num(objects.get(slot)?, "figure_type_id")? as u32)?;
    if !figure.box_figure.as_ref()?.inherit {
        return None;
    }
    holder_orientation(document, objects, slot, depth, pose_of)
}

/// The orientation of the part of a box figure that the figure at `slot` of `objects` is joined to, each figure posed as `pose_of`
/// says: what that figure inherits when it asks to, whether or not it does. `None` when it is held by no part of a box figure.
fn holder_orientation(document: &styk_eval::doc::Document, objects: &[Value], slot: usize, depth: usize, pose_of: &PoseOf) -> Option<Orientation> {
    let object = objects.get(slot).filter(|_| depth <= MAX_HOLD_DEPTH)?;
    let (at, handle) = holder(objects, object)?;
    part_orientation(document, objects, at, handle, depth, pose_of)
}

/// The orientation of the part `handle` (a segment id) of the box figure at `at` of `objects`, each figure posed as `pose_of` says,
/// with what that figure inherits in turn (`depth` the length of the chain so far). `None` when it is not a part of a box figure.
fn part_orientation(document: &styk_eval::doc::Document, objects: &[Value], at: usize, handle: u32, depth: usize, pose_of: &PoseOf) -> Option<Orientation> {
    let holder_figure = document.figure(num(objects.get(at)?, "figure_type_id")? as u32)?;
    let index = holder_figure.segments.iter().position(|s| s.id == handle)?;
    let above = held_orientation_posed(document, objects, at, depth + 1, pose_of);
    Some(boxes::locate(holder_figure, pose_of(at).as_ref(), above.as_ref(), index)?.orientation)
}

/// Whether `object` (of the frame `objects`, figure definitions `figures`) takes its orientation from the part of a box figure it is
/// joined to: its definition asks to (`_styk.box.inherit`, an item) and the handle it is joined at is a part of a box figure. What
/// the evaluation inherits, read from the records as they are stored.
pub(crate) fn inherits_holder(figures: &[Value], objects: &[Value], object: &Value) -> bool {
    let definition = |o: &Value| figures.iter().find(|f| num(f, "figure_type_id").is_some_and(|id| Some(id) == num(o, "figure_type_id")));
    if !definition(object).is_some_and(|d| d.path(&["_styk", "box", "inherit"]) == Some(&Value::Bool(true))) {
        return false;
    }
    let Some((at, handle)) = holder(objects, object) else { return false };
    let Some(holding) = objects.get(at).and_then(definition).filter(|d| is_box_figure(d)) else { return false };
    items(holding.get("segments")).iter().any(|s| num(s, "segment_id") == Some(handle as f64) && s.get("_stykBox").is_some_and(Value::is_object))
}

/// A box figure turned whole by `delta` radians, as a command that turns a whole figure moves every stored angle by `delta` (rotate
/// figure, the figure transform, the inspector's Angle, range edits, a figure joined to a branch that turns): its roll turns by as
/// much, so the parts that hang from its root turn about its origin with the others and every part keeps its swing. A positive
/// `delta` and a positive roll both turn clockwise as the viewer sees it, so a pose drawn mirrored rolls the other way. A figure that
/// takes its orientation from the part holding it (`held`, [`inherits_holder`]: an item in a hand) is not rolled: that orientation
/// carries its holder's roll, and its own turn is a swing. A pose the evaluation does not read is left as it is.
pub(crate) fn roll_with_angles(definition: &Value, object: &mut Obj, delta: f64, held: bool) {
    if delta == 0.0 || held || !is_box_figure(definition) {
        return;
    }
    let stored = object.get("_stykBox").filter(|v| !v.is_null()).cloned();
    let pose = match &stored {
        None => Pose::default(),
        Some(record) => match boxes::parse_pose(record) {
            Ok(pose) => pose,
            Err(_) => return,
        },
    };
    let degrees = delta.to_degrees();
    let mirrored = object.get("image_text_flags").is_some_and(Value::truthy);
    let roll = pose.roll + if mirrored { -degrees } else { degrees };
    object.set("_stykBox", pose_record(stored.as_ref(), &Pose { roll, ..pose }));
}

/// Whether the figure at `slot` hangs, through one join or a chain of them, from the figure at `top`.
fn held_below(objects: &[Value], slot: usize, top: usize) -> bool {
    let mut at = slot;
    for _ in 0..=MAX_HOLD_DEPTH {
        match objects.get(at).and_then(|object| holder(objects, object)) {
            Some((above, _)) if above == top => return true,
            Some((above, _)) => at = above,
            None => return false,
        }
    }
    false
}

/// For each part of a box figure (by position in its order), the part that is its mirror image across the character's middle
/// (X = 0): the same pivot and end mirrored, the rest orientation mirrored, hanging from its parent's mirror image. A part on
/// the middle, or one with no such part, is its own. Two nodes are not asked for mirrored rests: a node draws nothing, and its rest
/// says how what it holds lies, which a game gives both hands alike (the player's `HAND_REST`, docs/GAME-ART.md).
fn twins(figure: &Figure, order: &[u32], parent: &[u32]) -> Vec<usize> {
    let parts: Vec<Option<&boxes::Part>> = order.iter().map(|&i| figure.segments.get(i as usize).and_then(|s| s.box_part.as_deref())).collect();
    let near = |a: f64, b: f64| (a - b).abs() <= TWIN_TOLERANCE;
    let mirrored = |a: [f64; 3], b: [f64; 3]| near(a[0], -b[0]) && near(a[1], b[1]) && near(a[2], b[2]);
    let rest_mirrored = |a: [f64; 3], b: [f64; 3]| near(a[0], b[0]) && near(a[1], -b[1]) && near(a[2], -b[2]);
    let mut twin: Vec<usize> = (0..parts.len()).collect();
    let mut matched = vec![false; parts.len()];
    for p in 0..parts.len() {
        let Some(part) = parts[p] else { continue };
        if matched[p] || (mirrored(part.pivot, part.pivot) && mirrored(part.end, part.end)) {
            continue;
        }
        // Parents come first, so a parent's twin is known.
        let parent_twin = parent.get(p).copied().filter(|&at| at != u32::MAX).map(|at| twin[at as usize] as u32).unwrap_or(u32::MAX);
        let found = (p + 1..parts.len()).find(|&q| {
            !matched[q] && parent.get(q).copied() == Some(parent_twin) && parts[q].is_some_and(|other| mirrored(part.pivot, other.pivot) && mirrored(part.end, other.end) && (part.node || rest_mirrored(part.rest, other.rest)) && part.node == other.node)
        });
        if let Some(q) = found {
            (twin[p], twin[q], matched[p], matched[q]) = (q, p, true, true);
        }
    }
    twin
}

/// `shown`, the pose of a box figure, flipped ([`Editor::box_mirror`]): the facing and the roll mirrored, and each part taking the
/// turn (mirrored), the tilt and the offset (mirrored: it is in the figure's own frame, which the flip mirrors) of its mirror-image
/// part; entries of segments that are not parts are kept. Upside down (`horizontal` false) it is rolled a half turn more: the mirror
/// image across the other axis, offsets with it.
fn mirrored_pose(figure: &Figure, shown: &Pose, horizontal: bool) -> Pose {
    let boxes = figure.box_figure.as_deref().expect("a box figure");
    let twin = twins(figure, &boxes.order, &boxes.parent);
    let id_at = |position: usize| figure.segments[boxes.order[position] as usize].id;
    let negated = |value: f64| if value == 0.0 { 0.0 } else { -value };
    let roll = if horizontal { negated(shown.roll) } else { 180.0 - shown.roll };
    let mut after = Pose { facing: -shown.facing, roll, steps: shown.steps, parts: BTreeMap::new() };
    for (id, part) in &shown.parts {
        if !figure.segments.iter().any(|s| s.id == *id && s.box_part.is_some()) {
            after.parts.insert(*id, *part);
        }
    }
    for (position, &other) in twin.iter().enumerate() {
        let from = shown.part(id_at(other));
        if from != PartPose::default() {
            after.parts.insert(id_at(position), PartPose { turn: negated(from.turn), tilt: from.tilt, offset: [negated(from.offset[0]), from.offset[1]] });
        }
    }
    after
}

/// What a pose command acts on: a figure's identity and its definition.
struct Target {
    uid: u32,
    definition: Value,
    figure: Arc<Figure>,
}

/// What a pose command changes a figure's pose from ([`Editor::change_box_poses`]): the pose on show and how the figure is drawn.
struct Shown<'a> {
    pose: &'a Pose,
    target: &'a Target,
    /// The views of a full turn in the pose.
    steps: u32,
    /// The orientation the figure inherits from the part holding it ([`held_orientation`]).
    held: Option<Orientation>,
    /// Its scale and mirror ([`drawn_as`]).
    drawn: (f64, bool),
}

impl Shown<'_> {
    /// The picture the figure's root is drawn with, at the scene's origin ([`boxes::Picture::root`]): what a part's offset is drawn
    /// through, scaled, mirrored and rolled with the figure.
    fn root_picture(&self) -> boxes::Picture {
        let figure = self.target.figure.box_figure.as_deref().expect("a target is a box figure");
        boxes::Picture::root(&boxes::root_of(figure, Some(self.pose), self.held.as_ref()), [0.0; 2], figure.unit * self.drawn.0, self.drawn.1)
    }
}

/// What `resetBoxPart` puts back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reset {
    Offset,
    View,
    Swing,
    All,
}

impl Reset {
    fn of(value: Option<&Value>) -> Result<Reset, EditError> {
        Ok(match value.filter(|v| !v.is_null()).map(|v| v.as_str()) {
            None => Reset::All,
            Some(Some("offset")) => Reset::Offset,
            Some(Some("view")) => Reset::View,
            Some(Some("swing")) => Reset::Swing,
            Some(Some("all")) => Reset::All,
            Some(_) => return Err(invalid("errors.boxFigures.chooseWhatToPutBack")),
        })
    }
}

/// A part's offset as a command gives it: `[x, y]`, finite texels within [`boxes::MAX_OFFSET`]; `None` when absent.
fn offset_value(value: Option<&Value>) -> Result<Option<[f64; 2]>, EditError> {
    match value.filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => {
            let numbers = v.numbers().filter(|n| n.len() == 2 && n.iter().all(|n| n.is_finite() && n.abs() <= boxes::MAX_OFFSET));
            numbers.map(|n| Some([unsigned_zero(n[0]), unsigned_zero(n[1])])).ok_or_else(|| invalid("errors.boxFigures.movePartsByANumberOfTexels"))
        }
    }
}

/// `value` with a negative zero made 0, as a stored value is written.
fn unsigned_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

impl Editor {
    /// The box commands (`docs/engine/boxes.md`): `None` for another method.
    pub(crate) fn box_call(&mut self, method: &str, args: &[Value]) -> Option<Result<Value, EditError>> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        Some(match method {
            "insertBoxFigure" => self.insert_box_figure(&arg(0)),
            "setBoxFacing" => self.set_box_facing(&arg(0)).map(Value::Bool),
            "setBoxPart" => self.set_box_part(&arg(0)).map(Value::Bool),
            "moveBoxPart" => self.move_box_part(&arg(0)).map(Value::Bool),
            "resetBoxPart" => self.reset_box_part(&arg(0)).map(Value::Bool),
            "stepBoxTurn" => self.step_box_turn(&arg(0)).map(Value::Bool),
            "setBoxSteps" => self.set_box_steps(&arg(0)).map(Value::Bool),
            "replaceBoxPicture" => self.replace_box_picture(&arg(0)),
            "replaceBoxModel" => self.replace_box_model(&arg(0)),
            _ => return None,
        })
    }

    /// Whether the selected figure is a box figure.
    pub(crate) fn selected_box_figure(&self) -> bool {
        self.object().ok().flatten().is_some_and(|(_, object)| is_box_figure(&self.figure_value(&object)))
    }

    /// The typed definition of figure type `id`, a box figure whose boxes the engine reads.
    fn typed_box_figure(&self, id: Option<f64>) -> Result<Arc<Figure>, EditError> {
        let prepared = self.prepared()?;
        let figure = id.and_then(|id| prepared.doc.figure(id as u32)).cloned();
        figure.filter(|figure| figure.box_figure.is_some()).ok_or_else(|| invalid("errors.boxFigures.thisBoxFiguresShapeCannotBeRead"))
    }

    /// The figures a pose command acts on. `object` names one (a figure identity), which must be selected; without it the
    /// selected figure, or with `every` each selected box figure (the others are left alone). Each is a box figure on a layer
    /// that is not locked.
    fn box_targets(&self, object: Option<&Value>, every: bool) -> Result<Vec<Target>, EditError> {
        let named = match object.filter(|v| !v.is_null()) {
            None => None,
            Some(value) => Some(value.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= u32::MAX as f64).map(|n| n as u32).ok_or_else(|| invalid("errors.boxFigures.selectABoxFigure"))?),
        };
        let uids: Vec<u32> = match named {
            Some(id) if self.selection.uids.contains(&id) || self.selection.uid == Some(id) => vec![id],
            Some(_) => return Err(invalid("errors.boxFigures.selectTheBoxFigureFirst")),
            None if every => self.selection.uids.clone(),
            None => self.object()?.and_then(|(_, object)| uid(&object)).into_iter().collect(),
        };
        let frame = self.selection_frame()?;
        let mut targets = Vec::new();
        for id in uids {
            let Some(object) = frame.iter().find(|o| uid(o) == Some(id)) else { continue };
            let definition = self.figure_value(object);
            if !is_box_figure(&definition) {
                if every && named.is_none() {
                    continue;
                }
                return Err(invalid("errors.boxFigures.selectABoxFigure"));
            }
            if self.layer_locked(id) {
                return Err(invalid("errors.boxFigures.unlockTheLayerBeforeTurningTheFigure"));
            }
            let figure = self.typed_box_figure(num(&definition, "figure_type_id"))?;
            targets.push(Target { uid: id, definition, figure });
        }
        if targets.is_empty() {
            return Err(invalid("errors.boxFigures.selectABoxFigure"));
        }
        Ok(targets)
    }

    /// Each target's pose changed by `change` (given the pose on show and how the figure is drawn), every part keeping its swing, as
    /// one history entry or part of the open gesture. Answers whether a pose changed.
    fn change_box_poses(&mut self, label: &str, targets: Vec<Target>, change: impl Fn(&Shown) -> Result<Pose, EditError>) -> Result<bool, EditError> {
        let changed = Cell::new(false);
        let document = self.prepared()?.doc.clone();
        self.object_edit(label, |editor| {
            for target in &targets {
                // The frame as the targets before this one left it: a figure held by one of them already took its change.
                let objects = editor.frame_objects();
                let Some(slot) = objects.iter().position(|o| uid(o) == Some(target.uid)) else { continue };
                let before = read_pose(&objects[slot]);
                let shown = before.clone().unwrap_or_default();
                let boxes = target.figure.box_figure.as_deref().expect("a target is a box figure");
                let held = held_orientation(&document, &objects, slot, 0);
                let mut after = change(&Shown { pose: &shown, target, steps: shown.steps_in(boxes), held, drawn: drawn_as(&objects[slot]) })?;
                // A part at no turn, no tilt and no offset has no entry (the stored form leaves it out).
                after.parts.retain(|_, part| *part != PartPose::default());
                let mut was = shown;
                was.parts.retain(|_, part| *part != PartPose::default());
                if after == was {
                    continue;
                }
                let record = reposed(&objects[slot], &target.definition, &target.figure, held.as_ref(), before.as_ref(), &after);
                editor.replace_frame_object(slot, record);
                changed.set(true);
                editor.carry_to_held(&document, &objects, slot);
            }
            Ok(())
        })?;
        Ok(changed.get())
    }

    /// After the figure at `slot` changed its view (`before` is the frame as it was), every figure it holds that inherits the
    /// orientation of the part holding it (an item in a hand), through a chain of them too, keeps its swings: its stored angles move
    /// by the change of its rest angles from the orientation it inherited to the one it inherits now (`boxes::rest_angles_held`).
    /// Their own poses do not change. Such figures are joined to the changed one, so the gesture holds them.
    fn carry_to_held(&mut self, document: &styk_eval::doc::Document, before: &[Value], slot: usize) {
        let now = self.frame_objects();
        for (at, object) in now.iter().enumerate() {
            if at == slot || !held_below(&now, at, slot) {
                continue;
            }
            let (was, is) = (held_orientation(document, before, at, 0), held_orientation(document, &now, at, 0));
            if was == is {
                continue;
            }
            let Some(figure) = num(object, "figure_type_id").and_then(|id| document.figure(id as u32)) else { continue };
            let definition = self.figure_value(object);
            let (pose, drawn) = (read_pose(object), drawn_as(object));
            let (old, new) = (rest_angles(figure, pose.as_ref(), was.as_ref(), drawn), rest_angles(figure, pose.as_ref(), is.as_ref(), drawn));
            if let Some(angles) = shifted_angles(object, &definition, &old, &new) {
                let mut record = object.as_obj().cloned().unwrap_or_default();
                record.set("angles", angles);
                record.remove("runtime_segments");
                self.replace_frame_object(at, record);
            }
        }
    }

    /// The segment id `{segment}` names, a part of the target's figure.
    fn box_segment(target: &Target, segment: &Value) -> Result<u32, EditError> {
        let id = segment.as_f64().filter(|n| n.fract() == 0.0 && (1.0..=65535.0).contains(n)).map(|n| n as u32);
        id.filter(|id| target.figure.segments.iter().any(|s| s.id == *id && s.box_part.is_some())).ok_or_else(|| invalid("errors.boxFigures.chooseAPartOfTheBoxFigure"))
    }

    /// `setBoxFacing({object, facing})`: the figure turned to face `facing` degrees (0 the viewer; positive toward the viewer's right).
    fn set_box_facing(&mut self, options: &Value) -> Result<bool, EditError> {
        let facing = degrees(options.get("facing"))?.ok_or_else(|| invalid("errors.boxFigures.anglesMustBeFiniteDegrees"))?;
        let targets = self.box_targets(options.get("object"), false)?;
        self.change_box_poses("Turn figure", targets, |shown| Ok(Pose { facing, ..shown.pose.clone() }))
    }

    /// `setBoxPart({object, segment, turn?, tilt?, offset?, swing?})`: a part's own turn and tilt, degrees, its offset `[x, y]`, texels in
    /// the figure's own frame (`boxes::PartPose::offset`), and its swing, degrees in the picture from its rest direction in the view on
    /// show (after the turn and tilt given), as the app's angles turn: what Properties' Angle shows and writes. An absent one stays. One
    /// history entry, or part of the gesture open.
    fn set_box_part(&mut self, options: &Value) -> Result<bool, EditError> {
        let (turn, tilt, swing) = (degrees(options.get("turn"))?, degrees(options.get("tilt"))?, degrees(options.get("swing"))?);
        let offset = offset_value(options.get("offset"))?;
        let targets = self.box_targets(options.get("object"), false)?;
        let segment = Self::box_segment(&targets[0], &options.get("segment").cloned().unwrap_or(Value::Null))?;
        let (uid, figure) = (targets[0].uid, targets[0].figure.clone());
        let posed = turn.is_some() || tilt.is_some() || offset.is_some();
        let label = if !posed && swing.is_some() {
            "Swing part"
        } else if turn.is_none() && tilt.is_none() && offset.is_some() {
            "Move part"
        } else {
            "Turn part"
        };
        let changed = Cell::new(false);
        self.object_edit(label, |editor| {
            if posed {
                let turned = editor.change_box_poses(label, targets, |shown| {
                    let mut pose = shown.pose.clone();
                    let part = pose.parts.entry(segment).or_default();
                    *part = PartPose { turn: turn.unwrap_or(part.turn), tilt: tilt.unwrap_or(part.tilt), offset: offset.unwrap_or(part.offset) };
                    Ok(pose)
                })?;
                changed.set(turned);
            }
            if let Some(swing) = swing
                && editor.swing_box_parts(uid, &figure, &[(segment, swing.to_radians())])?
            {
                changed.set(true);
            }
            Ok(())
        })?;
        Ok(changed.get())
    }

    /// `moveBoxPart({object, segment, dx, dy})`: a part moved as a pointer moves it, `dx` and `dy` scene units (the pointer's move
    /// since the last call; an absent one is 0): its offset changes by that move as the figure's own frame has it, through the
    /// figure's roll (and the roll of the part holding it, for a figure that inherits one), mirror and scale, so the part and
    /// everything that hangs from it follow the pointer exactly. Each axis of the offset stays within `boxes::MAX_OFFSET`. Run during
    /// a drag (`beginDrag`, then a call for each move, then `commitDrag`), the whole move is one undo.
    fn move_box_part(&mut self, options: &Value) -> Result<bool, EditError> {
        let by = |key: &str| -> Result<f64, EditError> {
            match options.get(key).filter(|v| !v.is_null()) {
                None => Ok(0.0),
                Some(v) => v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| invalid("errors.boxFigures.movePartsByANumberOfTexels")),
            }
        };
        let (dx, dy) = (by("dx")?, by("dy")?);
        let targets = self.box_targets(options.get("object"), false)?;
        let segment = Self::box_segment(&targets[0], &options.get("segment").cloned().unwrap_or(Value::Null))?;
        if dx == 0.0 && dy == 0.0 {
            return Ok(false);
        }
        self.change_box_poses("Move part", targets, |shown| {
            let mut pose = shown.pose.clone();
            // A figure drawn at no size has nowhere to move a part to.
            let Some(by) = shown.root_picture().unshift([dx, dy]) else { return Ok(pose) };
            let part = pose.parts.entry(segment).or_default();
            part.offset = std::array::from_fn(|axis| unsigned_zero((part.offset[axis] + by[axis]).clamp(-boxes::MAX_OFFSET, boxes::MAX_OFFSET)));
            Ok(pose)
        })
    }

    /// `resetBoxPart({object, segment?, what?})`: a part put back as it hangs from its parent, or with no segment every part of the
    /// figure. `what` is `"offset"` (its offset taken away), `"view"` (its turn and tilt back to 0, every swing kept as any change of
    /// view keeps them), `"swing"` (its stored angle back on its rest direction in the view on show, what hangs from it and what it
    /// holds turning with it as a drag of its handle back to rest turns them) or `"all"` (the three, the default: the part at rest).
    /// One history entry, or part of the open gesture. The figure's facing and roll are its own, not a part's: they stay.
    fn reset_box_part(&mut self, options: &Value) -> Result<bool, EditError> {
        let what = Reset::of(options.get("what"))?;
        let targets = self.box_targets(options.get("object"), false)?;
        let segment = match options.get("segment").filter(|v| !v.is_null()) {
            None => None,
            Some(segment) => Some(Self::box_segment(&targets[0], segment)?),
        };
        let (uid, figure) = (targets[0].uid, targets[0].figure.clone());
        let boxes = figure.box_figure.as_deref().expect("a target is a box figure");
        // The parts put back, parents before children.
        let ids: Vec<u32> = boxes.order.iter().map(|&index| figure.segments[index as usize].id).filter(|id| segment.is_none_or(|s| s == *id)).collect();
        let changed = Cell::new(false);
        self.object_edit("Reset part", |editor| {
            if what != Reset::Swing {
                let moved = editor.change_box_poses("Reset part", targets, |shown| {
                    let mut pose = shown.pose.clone();
                    for (_, part) in pose.parts.iter_mut().filter(|(id, _)| ids.contains(id)) {
                        if what != Reset::View {
                            part.offset = [0.0; 2];
                        }
                        if what != Reset::Offset {
                            (part.turn, part.tilt) = (0.0, 0.0);
                        }
                    }
                    Ok(pose)
                })?;
                changed.set(moved);
            }
            let rest: Vec<(u32, f64)> = ids.iter().map(|&id| (id, 0.0)).collect();
            if matches!(what, Reset::Swing | Reset::All) && editor.swing_box_parts(uid, &figure, &rest)? {
                changed.set(true);
            }
            Ok(())
        })?;
        Ok(changed.get())
    }

    /// The parts `swings` names (by segment id, parents first) of the box figure `uid` swung to the swing given each (radians from its
    /// rest direction in the views on show; 0 puts it back at rest), each turned as a drag of its handle turns it: what hangs from it,
    /// and what is joined to that, turns by as much. Answers whether an angle changed.
    fn swing_box_parts(&mut self, uid: u32, figure: &Figure, swings: &[(u32, f64)]) -> Result<bool, EditError> {
        let document = self.prepared()?.doc.clone();
        let objects = self.frame_objects();
        let Some(slot) = objects.iter().position(|o| crate::record::uid(o) == Some(uid)) else { return Ok(false) };
        let definition = self.figure_value(&objects[slot]);
        let held = held_orientation(&document, &objects, slot, 0);
        // A swing changes no rest direction, so the rests are worked out once.
        let rests = rest_angles(figure, read_pose(&objects[slot]).as_ref(), held.as_ref(), drawn_as(&objects[slot]));
        let mut changed = false;
        for &(id, swing) in swings {
            let Some(index) = figure.segments.iter().position(|s| s.id == id) else { continue };
            // The angle as the turns of the parts above left it, and its rest plus the swing the nearest way round: exactly that, so a
            // part put back is at rest to the bit and setting what it has changes nothing.
            let angle = stored_angles(&self.frame_objects()[slot], &definition)[index];
            let delta = styk_math::shortest(rests[index] + swing - angle);
            if delta.abs() <= REST_TOLERANCE {
                continue;
            }
            let set = rests[index] + swing + ((angle + delta - rests[index] - swing) / std::f64::consts::TAU).round() * std::f64::consts::TAU;
            self.rotate_joint_by(slot, index, delta, true, false)?;
            if let Some(record) = self.frame_object_mut(slot) {
                crate::pose::set_item(record, "angles", index, set);
            }
            changed = true;
        }
        Ok(changed)
    }

    /// `stepBoxTurn({object, segment?, turn?, tilt?})`: whole steps either way, from the view on show. Without a segment the figure's
    /// facing turns (`tilt` then has nothing to tilt), and without an object every selected box figure does.
    fn step_box_turn(&mut self, options: &Value) -> Result<bool, EditError> {
        let whole = |key: &str| -> Result<f64, EditError> {
            match options.get(key).filter(|v| !v.is_null()) {
                None => Ok(0.0),
                Some(v) => v.as_f64().filter(|n| n.fract() == 0.0 && n.abs() <= 64.0).ok_or_else(|| invalid("errors.boxFigures.turnByWholeSteps")),
            }
        };
        let (turn, tilt) = (whole("turn")?, whole("tilt")?);
        let segment = options.get("segment").filter(|v| !v.is_null()).cloned();
        let targets = self.box_targets(options.get("object"), segment.is_none())?;
        let segment = match &segment {
            Some(segment) => Some(Self::box_segment(&targets[0], segment)?),
            None => None,
        };
        let label = if segment.is_some() { "Turn part" } else { "Turn figure" };
        self.change_box_poses(label, targets, |shown| {
            let (mut pose, steps) = (shown.pose.clone(), shown.steps);
            match segment {
                None if turn != 0.0 => pose.facing = stepped(pose.facing, steps, turn),
                None => {}
                Some(segment) => {
                    let part = pose.parts.entry(segment).or_default();
                    if turn != 0.0 {
                        part.turn = stepped(part.turn, steps, turn);
                    }
                    if tilt != 0.0 {
                        part.tilt = stepped(part.tilt, steps, tilt);
                    }
                }
            }
            Ok(pose)
        })
    }

    /// `setBoxSteps({object, steps})`: the views a full turn has in this pose, 8 or 16; `null` gives it the figure's own again.
    fn set_box_steps(&mut self, options: &Value) -> Result<bool, EditError> {
        let steps = match options.get("steps").filter(|v| !v.is_null()) {
            None => None,
            Some(value) => Some(steps_value(value)?),
        };
        let targets = self.box_targets(options.get("object"), true)?;
        self.change_box_poses("Change views", targets, |shown| Ok(Pose { steps, ..shown.pose.clone() }))
    }

    /// A flip of a box figure (`mirrorFigure`, `mirrorSelection`, `mirrorFiguresInFrames`), the figure at `slot` of `objects` (the
    /// frame before the flip; `flipped` says which of its figures the same command flips). Sideways (`horizontal`) it faces the
    /// other way and looks the same, its skin unmirrored: the facing, the roll, every part's turn and every swing are mirrored, and a
    /// part takes the turn, tilt and swing its mirror-image part had (an arm the other arm's), so a figure whose shape is symmetric
    /// shows the mirror image of its picture, lying the same way when it lies down. Upside down it is that turned a half turn more
    /// (the mirror image across the other axis). The mirror flag is left as it was. A figure that takes its orientation from the
    /// part holding it (an item in a hand) has its swings worked out from the rest directions that part gives it before and after
    /// (its holder flipped too when the command flips it). Answers its angles and box pose after, or `None` for a figure that is not
    /// a box figure (it flips as a picture does).
    pub(crate) fn box_mirror(&self, definition: &Value, objects: &[Value], slot: usize, flipped: &dyn Fn(usize) -> bool, horizontal: bool) -> Result<Option<(Value, Value)>, EditError> {
        if !is_box_figure(definition) {
            return Ok(None);
        }
        let figure = self.typed_box_figure(num(definition, "figure_type_id"))?;
        let boxes = figure.box_figure.as_deref().expect("a box figure");
        let object = objects.get(slot).ok_or_else(|| invalid("errors.boxFigures.selectABoxFigure"))?;
        let before = read_pose(object);
        let after = mirrored_pose(&figure, &before.clone().unwrap_or_default(), horizontal);
        let document = self.prepared()?.doc.clone();
        // What the figure inherits before, and after: the holder's own pose flipped when this command flips it too.
        let flipped_pose = |at: usize| {
            let pose = objects.get(at).and_then(read_pose);
            let holder = objects.get(at).and_then(|o| num(o, "figure_type_id")).and_then(|id| document.figure(id as u32)).filter(|f| f.box_figure.is_some());
            match holder.filter(|_| flipped(at)) {
                Some(holder) => Some(mirrored_pose(holder, &pose.unwrap_or_default(), horizontal)),
                None => pose,
            }
        };
        let held_before = held_orientation(&document, objects, slot, 0);
        // Held by a hand that has a mirror image, it is held by that one after ([`Editor::mirrored_join`]).
        let held_after = match mirrored_hold(&document, objects, slot, flipped) {
            Some((at, handle)) if boxes.inherit => part_orientation(&document, objects, at, handle, 0, &flipped_pose),
            Some(_) => None,
            None => held_orientation_posed(&document, objects, slot, 0, &flipped_pose),
        };
        let drawn = drawn_as(object);
        let (old, new) = (rest_angles(&figure, before.as_ref(), held_before.as_ref(), drawn), rest_angles(&figure, Some(&after), held_after.as_ref(), drawn));
        let twin = twins(&figure, &boxes.order, &boxes.parent);
        let stored = stored_angles(object, definition);
        let angles: Vec<f64> = (0..stored.len())
            .map(|index| {
                let position = boxes.position.get(index).copied().filter(|&p| p != u32::MAX);
                match position {
                    // The swing of the part's mirror image, mirrored, from the part's rest direction in the flipped view.
                    Some(position) => {
                        let source = boxes.order[twin[position as usize]] as usize;
                        new[index] - (stored[source] - old[source])
                    }
                    None if horizontal => std::f64::consts::PI - stored[index],
                    None => -stored[index],
                }
            })
            .collect();
        Ok(Some((Value::nums(&angles), pose_record(object.get("_stykBox").filter(|_| before.is_some()), &after))))
    }

    /// The join of the figure at `slot` of `objects` (the frame before a flip; `flipped` says which of its figures the command flips)
    /// after the flip: held at the mirror-image part of the part of a box figure it was held at, when the command flips that figure
    /// ([`mirrored_hold`]), whatever kind of figure it is; `None` when its join stays as it is.
    pub(crate) fn mirrored_join(&self, objects: &[Value], slot: usize, flipped: &dyn Fn(usize) -> bool) -> Result<Option<Value>, EditError> {
        let Some(join) = objects.get(slot).and_then(|object| object.get("join")).filter(|join| join.is_object()) else { return Ok(None) };
        let document = self.prepared()?.doc.clone();
        Ok(mirrored_hold(&document, objects, slot, flipped).map(|(_, handle)| {
            let mut moved = join.as_obj().cloned().unwrap_or_default();
            moved.set("target_handle_id", Value::Num(handle as f64));
            Value::object(moved)
        }))
    }

    /// `resetPose` of a box figure, the figure at `slot` of `objects`: it stands upright again (its roll taken away) with every part at
    /// rest in the views it has and where it hangs (its offset taken away; its facing, turns, tilts and view count kept, as a flipped
    /// figure stays flipped), in the orientation the part holding it gives it when it inherits one. A segment that is not a part takes
    /// its definition's angle. Answers its angles and its box pose (`None` when it stores none), or `None` for a figure that is not a box
    /// figure.
    pub(crate) fn box_reset(&self, definition: &Value, objects: &[Value], slot: usize) -> Result<Option<(Value, Option<Value>)>, EditError> {
        if !is_box_figure(definition) {
            return Ok(None);
        }
        let figure = self.typed_box_figure(num(definition, "figure_type_id"))?;
        let object = objects.get(slot).ok_or_else(|| invalid("errors.boxFigures.selectABoxFigure"))?;
        let before = read_pose(object);
        let mut upright = Pose { roll: 0.0, ..before.clone().unwrap_or_default() };
        for part in upright.parts.values_mut() {
            part.offset = [0.0; 2];
        }
        let document = self.prepared()?.doc.clone();
        let held = held_orientation(&document, objects, slot, 0);
        let rests = rest_angles(&figure, Some(&upright), held.as_ref(), drawn_as(object));
        let segments = items(definition.get("segments"));
        let angles: Vec<f64> = segments.iter().enumerate().map(|(index, segment)| if figure.segments.get(index).is_some_and(|s| s.box_part.is_some()) { rests[index] } else { num(segment, "angle_rad").unwrap_or(0.0) }).collect();
        let pose = object.get("_stykBox").filter(|_| before.is_some()).map(|stored| pose_record(Some(stored), &upright));
        Ok(Some((Value::nums(&angles), pose)))
    }

    /// `insertBoxFigure({model, picture, name?, at?, facing?, steps?, unit?, source?})`: a figure made from a box model (the JSON of
    /// `docs/engine/boxes.md`) and its picture (PNG bytes, or a PNG data URL), standing at `at` (the canvas's centre by default)
    /// with every part at rest in its view, on the active figure layer, as one history entry that keeps its new definition (the
    /// insertion a library figure takes). `source` (where its pictures came from, `docs/BLOCKS.md`) is stored on the figure, and a
    /// model's `item` and `inherit` marks with it (`figure_from_model`, [`box_figure_record`]). Answers the new figure's pose record,
    /// selected.
    fn insert_box_figure(&mut self, options: &Value) -> Result<Value, EditError> {
        self.refuse_on_content_layer()?;
        let (figure, object) = box_figure_record(options, true)?;
        let at = match options.get("at").filter(|v| !v.is_null()) {
            None => None,
            Some(value) => Some(point(value).ok_or_else(|| invalid("errors.editorRangeCommands.chooseAValidCanvasPosition"))?),
        };
        let mut frame = Obj::new();
        frame.set("objects", Value::array(vec![object]));
        let mut document = Obj::new();
        document.set("figure_types", Value::array(vec![figure]));
        document.set("keyframes", Value::array(vec![Value::object(frame)]));
        let mut placement = Obj::new();
        if let Some([x, y]) = at {
            let mut position = Obj::new();
            position.set("x", Value::Num(x));
            position.set("y", Value::Num(y));
            placement.set("position", Value::object(position));
        }
        self.import_figure_labelled(&Value::object(document), &Value::object(placement), "Add box figure")
    }

    /// The definition of figure type `id` (a box figure) and where it is in the table.
    fn box_definition(&self, id: &Value) -> Result<(usize, Value), EditError> {
        let figures = items(self.report.get("figure_types"));
        let index = figures.iter().position(|f| f.get("figure_type_id").is_some_and(|t| id.as_f64().is_some() && crate::history::js_strict_eq(t, id))).ok_or_else(|| invalid("errors.boxFigures.chooseABoxFigure"))?;
        if !is_box_figure(&figures[index]) {
            return Err(invalid("errors.boxFigures.chooseABoxFigure"));
        }
        Ok((index, figures[index].clone()))
    }

    /// `replaceBoxPicture({figure, picture, source?})`: a new skin on the same shape, every instance of figure type `figure` drawing
    /// it, as one history entry. The picture is the texture's size or a whole multiple of it; `source` replaces where the pictures
    /// came from (none given: the figure no longer says). Answers whether the picture changed.
    fn replace_box_picture(&mut self, options: &Value) -> Result<Value, EditError> {
        let (index, definition) = self.box_definition(options.get("figure").unwrap_or(&Value::Null))?;
        let texture = ["w", "h"].map(|key| definition.path(&["_styk", "box", "texture", key]).and_then(Value::as_f64).filter(|n| *n >= 1.0).unwrap_or(1.0) as u32);
        let picture = picture_value(options.get("picture").unwrap_or(&Value::Null), texture)?;
        let source = options.get("source").filter(|v| !v.is_null());
        if source.is_some_and(|s| !s.is_object()) {
            return Err(invalid("errors.boxFigures.theSourceIsNotARecord"));
        }
        let mut figure = definition.as_obj().cloned().unwrap_or_default();
        let asset = figure.get_mut("image_assets").and_then(Value::make_arr).and_then(|a| a.get_mut(0)).and_then(Value::make_obj).ok_or_else(|| invalid("errors.boxFigures.thisBoxFiguresShapeCannotBeRead"))?;
        let same = asset.get("data_url").is_some_and(|old| old.text() == picture.text());
        asset.set("data_url", picture);
        let mut styk = figure.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
        let mut header = styk.get("box").and_then(Value::as_obj).cloned().unwrap_or_default();
        let same = same && header.get("source") == source;
        if same {
            return Ok(Value::Bool(false));
        }
        match source {
            Some(source) => header.set("source", source.clone()),
            None => {
                header.remove("source");
            }
        }
        styk.set("box", Value::object(header));
        figure.set("_styk", Value::object(styk));
        let figure = Value::object(figure);
        crate::load::validate_definitions(&self.report, std::slice::from_ref(&figure))?;
        if self.drag.is_some() {
            self.commit_drag()?;
        }
        self.retained = None;
        self.publish_definition(index, figure, "Change skin")?;
        Ok(Value::Bool(true))
    }

    /// `replaceBoxModel({figure, model, picture?, source?})`: a new shape (with its skin, or keeping the one it has when the
    /// textures are the same size) for every instance of figure type `figure`, as one history entry. A part of the new shape takes
    /// the place of the old part of the same name (by its segment id when names repeat): it keeps that segment's id, so what is
    /// joined to it, its effects and every pose's turn, tilt and swing of it stay with it. Parts the new shape adds stand at rest;
    /// what was joined to a part that is gone stays where it was drawn. The figure keeps its name, its size a texel and its own
    /// settings. Answers the definition stored.
    fn replace_box_model(&mut self, options: &Value) -> Result<Value, EditError> {
        let (index, definition) = self.box_definition(options.get("figure").unwrap_or(&Value::Null))?;
        let old_figure = self.typed_box_figure(num(&definition, "figure_type_id"))?;
        let record = options.get("model").filter(|m| m.is_object()).ok_or_else(|| invalid("errors.boxFigures.theShapeCannotBeRead"))?;
        let model = boxes::parse_model(record).map_err(|_| invalid("errors.boxFigures.theShapeCannotBeRead"))?;
        let old_header = definition.path(&["_styk", "box"]).and_then(Value::as_obj).cloned().unwrap_or_default();
        let old_texture = old_header.get("texture").map(|t| ["w", "h"].map(|k| num(t, k).unwrap_or(0.0) as u32)).unwrap_or([0, 0]);
        let old_picture = definition.get("image_assets").and_then(|a| a.item(0)).and_then(|a| a.get("data_url").cloned());
        let picture = match options.get("picture").filter(|v| !v.is_null()) {
            Some(picture) => picture_value(picture, model.texture)?,
            None if old_texture == model.texture => old_picture.ok_or_else(|| invalid("errors.boxFigures.aNewShapeNeedsItsPicture"))?,
            None => return Err(invalid("errors.boxFigures.aNewShapeNeedsItsPicture")),
        };
        let source = options.get("source").filter(|v| !v.is_null());
        if source.is_some_and(|s| !s.is_object()) {
            return Err(invalid("errors.boxFigures.theSourceIsNotARecord"));
        }
        let unit = old_header.get("unit").and_then(Value::as_f64).unwrap_or(DEFAULT_UNIT);
        let type_id = num(&definition, "figure_type_id").unwrap_or(f64::NAN);

        // Which old segment each new part takes the place of: the part of the same name when names are unique on both sides, else
        // the segment with the part's own id.
        let old_parts: Vec<(usize, u32, Option<&str>)> = old_figure.segments.iter().enumerate().filter(|(_, s)| s.box_part.is_some()).map(|(i, s)| (i, s.id, s.name.as_deref())).collect();
        let mut counts: HashMap<&str, (u32, u32)> = HashMap::new();
        for name in old_parts.iter().filter_map(|(_, _, n)| *n) {
            counts.entry(name).or_default().0 += 1;
        }
        for part in &model.parts {
            counts.entry(part.name.as_str()).or_default().1 += 1;
        }
        let mut taken: Vec<u32> = Vec::new();
        let mut matched: Vec<Option<(usize, u32)>> = vec![None; model.parts.len()];
        for (i, part) in model.parts.iter().enumerate() {
            if counts.get(part.name.as_str()) != Some(&(1, 1)) {
                continue;
            }
            if let Some(&(at, id, _)) = old_parts.iter().find(|(_, _, n)| *n == Some(part.name.as_str())) {
                matched[i] = Some((at, id));
                taken.push(id);
            }
        }
        for (i, slot) in matched.iter_mut().enumerate() {
            let id = i as u32 + 1;
            if slot.is_some() || taken.contains(&id) {
                continue;
            }
            if let Some(&(at, _, _)) = old_parts.iter().find(|(_, old, _)| *old == id) {
                *slot = Some((at, id));
                taken.push(id);
            }
        }
        // The new segment ids: a matched part keeps its old segment's id, the others take ids no old segment had.
        let mut next = old_figure.segments.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let ids: Vec<u32> = matched
            .iter()
            .map(|slot| match slot {
                Some((_, id)) => *id,
                None => {
                    next += 1;
                    next - 1
                }
            })
            .collect();
        if ids.iter().any(|&id| id > 65535) {
            return Err(invalid("errors.editorBuilderBranch.figureJointCapacityReached"));
        }

        let made = boxes::figure_from_model(record, &model, type_id as u32, "", unit);
        let mut figure = definition.as_obj().cloned().unwrap_or_default();
        let segments: Vec<Value> = items(made.get("segments"))
            .into_iter()
            .map(|segment| {
                let mut segment = segment.as_obj().cloned().unwrap_or_default();
                let renumber = |key: &str, segment: &Obj| segment.get(key).and_then(Value::as_f64).filter(|n| *n >= 1.0).map(|n| ids[n as usize - 1]);
                if let Some(id) = renumber("segment_id", &segment) {
                    segment.set("segment_id", Value::Num(id as f64));
                }
                if let Some(parent) = renumber("parent_id", &segment) {
                    segment.set("parent_id", Value::Num(parent as f64));
                }
                Value::object(segment)
            })
            .collect();
        figure.set("segments", Value::array(segments));
        figure.set("segment_count", Value::Num(model.parts.len() as f64));
        // Fills and stacking arrays name the old segments: a box figure draws neither.
        for key in ["polyfills", "segment_z_raw", "poly_z_raw"] {
            if figure.contains(key) {
                figure.set(key, Value::array(Vec::new()));
            }
        }
        let mut assets = items(made.get("image_assets"));
        if let Some(asset) = assets.get_mut(0).and_then(Value::make_obj) {
            asset.set("data_url", picture);
            asset.set("mime_type", Value::str("image/png"));
        }
        figure.set("image_assets", Value::array(assets));
        let mut styk = definition.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
        let mut header = made.path(&["_styk", "box"]).and_then(Value::as_obj).cloned().unwrap_or_default();
        for (key, value) in old_header.iter() {
            if !["version", "unit", "steps", "texture", "source"].contains(&&**key) {
                header.set(key, value.clone());
            }
        }
        match source.or_else(|| old_header.get("source").filter(|_| options.get("picture").is_none_or(Value::is_null))) {
            Some(source) => header.set("source", source.clone()),
            None => {
                header.remove("source");
            }
        }
        styk.set("box", Value::object(header));
        figure.set("_styk", Value::object(styk));
        let replacement = Value::object(figure);
        crate::load::validate_definitions(&self.report, std::slice::from_ref(&replacement))?;

        // Each pose: its parts' turns and tilts under their kept ids, each matched part's swing from its old rest direction to its new.
        // A figure held by a part of a box figure has both worked out in the orientation that part gives it (an item in a hand), when
        // the old shape and the new one ask to inherit it.
        let new_ids: Vec<u32> = ids.clone();
        let document = self.prepared()?.doc.clone();
        let repose = |object: &mut Value, objects: &[Value], slot: usize| {
            let before = read_pose(object);
            let shown = before.clone().unwrap_or_default();
            let drawn = drawn_as(object);
            let held = holder_orientation(&document, objects, slot, 0, &|at| objects.get(at).and_then(read_pose));
            let old_rest = rest_angles(&old_figure, before.as_ref(), held.as_ref(), drawn);
            let stored = stored_angles(object, &definition);
            let mut after = Pose { facing: shown.facing, roll: shown.roll, steps: shown.steps, parts: BTreeMap::new() };
            for id in &new_ids {
                let part = shown.part(*id);
                if part != PartPose::default() {
                    after.parts.insert(*id, part);
                }
            }
            // `Model::rest_angles` names part `i` by id `i + 1`.
            let by_position = Pose { parts: new_ids.iter().enumerate().filter_map(|(i, id)| after.parts.get(id).map(|p| (i as u32 + 1, *p))).collect(), ..after.clone() };
            let new_rest = model.rest_angles_held(Some(&by_position), held.as_ref(), unit * drawn.0, drawn.1);
            let angles: Vec<f64> = matched.iter().enumerate().map(|(i, slot)| new_rest[i] + slot.map_or(0.0, |(at, _)| stored[at] - old_rest[at])).collect();
            let Some(record) = object.make_obj() else { return };
            record.set("angles", Value::nums(&angles));
            record.set("len_flag", Value::Num(0.0));
            record.set("lengths", Value::array(Vec::new()));
            record.set("bend_flag", Value::Num(0.0));
            record.set("bends", Value::array(Vec::new()));
            let stored = record.get("_stykBox").filter(|_| before.is_some()).cloned();
            if stored.is_some() || after != Pose::default() {
                record.set("_stykBox", pose_record(stored.as_ref(), &after));
            }
            record.remove("runtime_segments");
        };
        self.replace_definition_reposing(index, replacement, "Change shape", &repose)?;
        Ok(self.figure_at(index))
    }

    /// `boxFigureRecord({model, picture?, name?, facing?, steps?, unit?})`: `{figure, object}`, the definition and the pose record
    /// `insertBoxFigure` would insert for these options, without inserting anything ([`box_figure_record`]): a character the skin
    /// dialog previews before it is added. The picture may be left out (the figure then names none, and the interface gives the
    /// preview its own); the document is not read and nothing changes.
    pub(crate) fn interface_box_figure_record(&self, options: Option<Value>) -> Result<Option<Value>, EditError> {
        let (figure, object) = box_figure_record(&options.unwrap_or(Value::Null), false)?;
        let mut out = Obj::new();
        out.set("figure", figure);
        out.set("object", object);
        Ok(Some(Value::object(out)))
    }

    /// `getBoxPose({object})` (the selected figure by default): what the Facing and Turn controls and the parts' handles show of a box
    /// figure in the frame on show. `{object, figure, facing, roll, steps, ownSteps, figureSteps, view, orient, linear, parts: [{segment,
    /// index, parent, name, node, turn, tilt, offset, swing, view, seen, orient, linear, base, end}]}`: `roll` the pose's roll as stored (degrees, clockwise as the
    /// viewer sees it unmirrored, 0 for none), `steps` the views a turn has in this pose, `ownSteps` the pose's own count (`null`: the
    /// figure's); a part's `offset` `[x, y]` is its offset as stored (texels of the model in the figure's own frame, x to the viewer's
    /// right and y up as the figure stands upright and unmirrored; `[0, 0]` for none), its `swing` the degrees its stored angle is from its
    /// rest direction in the view on show (as the evaluation draws it: rolled, mirrored, under the hand holding it), wrapped to a half turn
    /// either way and 0 at rest, what Properties shows as its Angle, its `view` `{turn, tilt, steps, turnDegrees,
    /// tiltDegrees}` its own turn and tilt in its parent's frame as the evaluation rounds them (`PartGeometry::view`; the figure's own
    /// `view` is its facing), and `seen` `{turnDegrees, upright}` where it is seen from (`PartGeometry::orientation`): the turn about the
    /// upright axis after every part above it, and whether that turn is all of it (no tilt or rest of it or above it turns it too);
    /// `orient` its orientation, nine numbers row by row (`Orientation::matrix`: a point of the model about its pivot to the view, X
    /// to the viewer's right, Y up, Z toward the viewer, before the roll) and `linear` four (`Picture::linear`, row by row: the view's
    /// X and Y to the scene, its swing, the figure's scale, mirror and roll in it), so a point `p` of the part is drawn at `base +
    /// linear · (orient · (p − pivot)).xy`; the figure's own `orient` and `linear` are its root's (`boxes::root_of`, its facing after
    /// what a part holding it gives it, and `Picture::root`, unswung), what the parts at its root hang from;
    /// `base` `{x, y}` is where the part starts on the stage, scene units (its pivot as drawn, its offset and everything above it
    /// included: the start of its segment's row, `ObjectGeometry::starts`), the point a person drags to move it (`moveBoxPart`), and
    /// `end` `{x, y}` its handle (its segment's joint, `ObjectGeometry::ends`), the point dragged to swing it; both `null` when the frame
    /// does not place the figure; `parent` is the segment id of the part it hangs from (`null` at the root). `null` for a figure that is
    /// not a box figure.
    pub(crate) fn interface_box_pose(&self, options: Option<Value>) -> Result<Option<Value>, EditError> {
        let frame = self.selection_frame()?;
        let named = options.as_ref().and_then(|o| o.get("object")).and_then(Value::as_f64);
        let slot = match named {
            Some(id) => frame.iter().position(|o| num(o, "unique_id") == Some(id)),
            None => self.object()?.map(|(slot, _)| slot),
        };
        let Some(slot) = slot else { return Ok(Some(Value::Null)) };
        let object = &frame[slot];
        let definition = self.figure_value(object);
        if !is_box_figure(&definition) {
            return Ok(Some(Value::Null));
        }
        let Ok(figure) = self.typed_box_figure(num(&definition, "figure_type_id")) else { return Ok(Some(Value::Null)) };
        let boxes = figure.box_figure.as_deref().expect("a box figure");
        let (_, shown, scene) = self.evaluate_only(Some(&[slot]))?;
        let placed = shown.objects.iter().position(|o| Some(o.uid) == uid(object)).and_then(|at| scene.objects.get(at));
        let geometry = placed.map(|g| &g.boxes);
        let stage = |points: Option<&Vec<[f64; 2]>>, index: u32| match points.and_then(|p| p.get(index as usize)).filter(|p| p[0].is_finite() && p[1].is_finite()) {
            Some(&[x, y]) => {
                let mut point = Obj::new();
                point.set("x", Value::Num(x));
                point.set("y", Value::Num(y));
                Value::object(point)
            }
            None => Value::Null,
        };
        let pose = read_pose(object).unwrap_or_default();
        let steps = pose.steps_in(boxes);
        // Each part's swing: its stored angle less its rest angle in the views on show, under the orientation its hand gives it when held.
        let held = held_orientation(&self.prepared()?.doc, &frame, slot, 0);
        let (rests, stored) = (rest_angles(&figure, Some(&pose), held.as_ref(), drawn_as(object)), stored_angles(object, &definition));
        let swing = |index: usize| {
            let delta = styk_math::shortest(stored[index] - rests[index]);
            if delta.abs() <= REST_TOLERANCE { 0.0 } else { unsigned_zero(delta.to_degrees()) }
        };
        let view = |view: boxes::View| {
            let mut out = Obj::new();
            out.set("turn", Value::Num(view.turn as f64));
            out.set("tilt", Value::Num(view.tilt as f64));
            out.set("steps", Value::Num(view.steps as f64));
            out.set("turnDegrees", Value::Num(view.turn_degrees()));
            out.set("tiltDegrees", Value::Num(view.tilt_degrees()));
            Value::object(out)
        };
        // A rotation as nine numbers, row by row, and the view's X and Y to the scene as four: what the interface places a point by.
        let rows = |m: &boxes::Matrix| Value::nums(&[m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2]]);
        let plane = |l: &[[f64; 2]; 2]| Value::nums(&[l[0][0], l[0][1], l[1][0], l[1][1]]);
        let parts: Vec<Value> = boxes
            .order
            .iter()
            .enumerate()
            .map(|(position, &index)| {
                let segment = &figure.segments[index as usize];
                let part = pose.part(segment.id);
                let mut out = Obj::new();
                out.set("segment", Value::Num(segment.id as f64));
                out.set("index", Value::Num(index as f64));
                let parent = boxes.parent.get(position).copied().filter(|&p| p != u32::MAX).map(|p| figure.segments[boxes.order[p as usize] as usize].id);
                out.set("parent", parent.map_or(Value::Null, |id| Value::Num(id as f64)));
                out.set("name", segment.name.as_deref().map_or(Value::Null, Value::str));
                out.set("node", Value::Bool(segment.box_part.as_ref().is_some_and(|p| p.node)));
                out.set("turn", Value::Num(part.turn));
                out.set("tilt", Value::Num(part.tilt));
                out.set("offset", Value::nums(&part.offset));
                out.set("swing", Value::Num(swing(index as usize)));
                let built = geometry.and_then(|g| g.get(position));
                out.set("view", built.map_or(Value::Null, |g| view(g.view)));
                out.set("seen", built.map_or(Value::Null, |g| {
                    let mut seen = Obj::new();
                    seen.set("turnDegrees", Value::Num(g.orientation.turn as f64 * 22.5));
                    seen.set("upright", Value::Bool(g.orientation.before.is_none()));
                    Value::object(seen)
                }));
                out.set("orient", built.map_or(Value::Null, |g| rows(&g.orientation.matrix)));
                out.set("linear", built.map_or(Value::Null, |g| plane(&g.picture.linear)));
                out.set("base", stage(placed.map(|g| &g.starts), index));
                out.set("end", stage(placed.map(|g| &g.ends), index));
                Value::object(out)
            })
            .collect();
        let mut out = Obj::new();
        out.set("object", object.get("unique_id").cloned().unwrap_or(Value::Null));
        out.set("figure", definition.get("figure_type_id").cloned().unwrap_or(Value::Null));
        out.set("facing", Value::Num(pose.facing));
        out.set("roll", Value::Num(pose.roll));
        out.set("steps", Value::Num(steps as f64));
        out.set("ownSteps", pose.steps.map_or(Value::Null, |s| Value::Num(s as f64)));
        out.set("figureSteps", Value::Num(boxes.steps as f64));
        out.set("view", view(boxes::View::facing(Some(&pose), steps)));
        // The figure's root, what its parts hang from: its facing after what it inherits from a part holding it, and its picture.
        let held = held_orientation(&self.prepared()?.doc, &frame, slot, 0);
        let root = boxes::root_of(boxes, Some(&pose), held.as_ref());
        let (scale, mirror) = drawn_as(object);
        out.set("orient", rows(&root.matrix));
        out.set("linear", plane(&boxes::Picture::root(&root, [0.0; 2], boxes.unit * scale, mirror).linear));
        out.set("parts", Value::array(parts));
        Ok(Some(Value::object(out)))
    }
}

/// A figure row's kind for a box figure (`figure_row`, `figureRow` in src/lazy-table.mjs): `Item` for an item, `Box` for any other
/// box figure; `None` for a figure that is not one.
pub(crate) fn box_row_kind(figure: &Value) -> Option<&'static str> {
    if !is_box_figure(figure) {
        return None;
    }
    Some(if figure.path(&["_styk", "box", "item"]).is_some_and(Value::truthy) { "Item" } else { "Box" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_lands_on_a_whole_step_within_half_a_turn_either_side() {
        assert_eq!(stepped(0.0, 8, 1.0), 45.0);
        assert_eq!(stepped(37.0, 8, 1.0), 90.0, "from the view on show");
        assert_eq!(stepped(180.0, 8, 1.0), -135.0);
        assert_eq!(stepped(-135.0, 8, -1.0), 180.0);
        assert_eq!(stepped(45.0, 8, -1.0), 0.0);
        assert_eq!(stepped(0.0, 16, -1.0), -22.5);
        assert_eq!(stepped(10.0, 16, 0.0), 0.0);
    }

    #[test]
    fn a_png_header_gives_its_size() {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&64u32.to_be_bytes());
        bytes.extend_from_slice(&32u32.to_be_bytes());
        assert_eq!(png_size(&bytes), Some([64, 32]));
        assert_eq!(png_size(&bytes[..20]), None);
        assert_eq!(png_size(b"GIF89a and more bytes than a header"), None);
    }

    #[test]
    fn a_pose_is_written_with_its_parts_ascending_and_unread_fields_kept() {
        let old = styk_doc::json::parse(br#"{"later":1,"facing":10,"parts":{"3":{"turn":45,"extra":true},"10":{"tilt":5}}}"#).unwrap();
        let mut pose = boxes::parse_pose(&old).unwrap();
        pose.parts.insert(2, PartPose { turn: 90.0, ..PartPose::default() });
        pose.parts.get_mut(&3).unwrap().turn = 0.0;
        pose.parts.get_mut(&10).unwrap().tilt = 0.0;
        let written = styk_doc::json::to_string(&pose_record(Some(&old), &pose));
        assert_eq!(written, r#"{"later":1,"facing":10,"parts":{"2":{"turn":90},"3":{"extra":true}}}"#);
    }
}
