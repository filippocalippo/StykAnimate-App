//! Document tree → typed [`Document`]: the views evaluation reads.

use styk_doc::fanout::{self, Fanout, Sequential};
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use styk_doc::{Obj, Value};

use crate::doc::*;
use crate::text::parse_svg_path;
use crate::Error;

// Private pose-conversion eligibility, not a document or parity limit. Larger
// records retain the original converter without a new raw-field scan.
const POSE_FIELD_REUSE_LIMIT: usize = 64;

fn warning_free_stack(raw: &Value, count: usize) -> bool {
    raw.as_arr().is_some_and(|items| items.len() <= crate::vfx::parse::STACK_LIMIT && items.len() == count)
}

fn warning_free_vfx(raw: &Value, stacks: &crate::vfx::Stacks) -> bool {
    let Some(owner) = raw.as_obj() else { return false };
    // Equal cardinalities exclude invalid keys/effects, duplicates and removed
    // generators. The stack limit excludes the warning that drops nothing.
    owner.len() == stacks.entries.len() && owner.iter().zip(&stacks.entries)
        .all(|((_, raw), (_, effects))| warning_free_stack(raw, effects.len()))
}

/// Builds the typed views of a document and keeps them while their source
/// records are unchanged.
///
/// One loader lives as long as one document lineage (every revision of the open
/// project). [`Loader::document`] reuses the typed figure, keyframe and pose source
/// of every record whose tree node is the node it was built from, so after an edit
/// only the records the edit replaced are converted again.
#[derive(Clone)]
pub struct Loader {
    /// The lifetime/accounting owner shared by this lineage's typed clip
    /// resources. Cloning a Loader must preserve it along with those resources.
    scene_budget: Arc<crate::geometry::SceneBudget>,
    /// One image table shared by the root document and every nested movieclip.
    /// Append-only: an index, once handed out, names the same image for good. An image is in it once, however
    /// many records, revisions or copies of its payload (an undo that builds a record anew) name it.
    pub images: Vec<ImageData>,
    /// Records read leniently or ignored (invalid effect records).
    pub notes: Vec<String>,
    /// Image index by the address of its payload (a blob's bytes or a string's text), while the payload exists.
    image_of: HashMap<usize, (Payload, u32)>,
    /// The tiles of a drawing cel by the address of the payload they were read from (a figure record that changed only in
    /// its bounds or revision names the same payload): read once, shared by every view of them.
    tile_sets: HashMap<usize, (Payload, Arc<TileSet>)>,
    /// Within one [`Loader::document`] load, drawing cel tile sets by payload length and hash so duplicate inline cels
    /// in the same document share one parsed tile set and one GPU atlas placement; cleared after each load so a newly
    /// parsed document still gets distinct cel identities.
    tile_sets_by_content: HashMap<(usize, u64), Vec<Weak<TileSet>>>,
    /// The images with the same length and hash, to find an image whose payload was made anew.
    images_by_content: HashMap<(usize, u64), Vec<u32>>,
    /// Typed views by the address of the record they were built from. The source
    /// is held (without keeping it alive, see [`Source`]) so the address cannot be reused by another record.
    figures: HashMap<usize, (Source, Arc<Figure>)>,
    keyframes: HashMap<usize, (Source, Arc<Keyframe>)>,
    /// Resolved style overlays by base figure (address; the figure is held) and overlay key.
    styled: HashMap<(usize, String), (Arc<Figure>, Arc<Figure>)>,
    /// The figures (addresses, in order) the styles of the frames in `settled` were last resolved against, and those frames (by address; weakly,
    /// so that an address names one frame while it is here): a frame found resolved against these figures is not looked at again.
    settled_against: Vec<usize>,
    settled: HashMap<usize, Weak<Keyframe>>,
    /// Effect clips by the address of the `vfxClips` record they were built from.
    vfx_clips: HashMap<usize, (Source, Option<Arc<crate::vfx::Clips>>)>,
    /// Layer sheet tracks by the address of the track record they were built from.
    tracks: HashMap<usize, (Source, Arc<SheetTrack>)>,
    /// Property channels by the address of the animation record they were built from.
    animations: HashMap<usize, (Source, Option<Arc<crate::channels::Animation>>)>,
    /// Box parts by the address of the segment's `_stykBox` record they were read from (or why it could not be read): a
    /// figure redefined around unchanged parts (a new name, a new picture) reads none of them again.
    box_parts: HashMap<usize, (Source, Result<Arc<crate::boxes::Part>, String>)>,
    /// Block chunks by the address of the stored array of 4,096 numbers they were read from (`cells[i]` of a world record):
    /// keys, history entries and copies that share a stored chunk share one typed chunk, read once.
    block_chunks: HashMap<usize, (Node, Arc<styk_blocks::Chunk>)>,
    /// Block worlds by the address of the world record (`None`: one that could not be read, noted when it was).
    block_worlds: HashMap<usize, (Source, Option<Arc<crate::blocks::BlockWorld>>)>,
    /// Palette entries by the address of the entry record, and the whole palette by the address of its array.
    block_defs: HashMap<usize, (Source, crate::blocks::BlockDef)>,
    block_palette: Option<(Node, Arc<[crate::blocks::BlockDef]>)>,
    /// Records converted (not reused) by the last [`Loader::document`] call.
    pub converted: Converted,
}

/// How much of a document [`Loader::document`] had to convert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Converted {
    pub figures: usize,
    pub keyframes: usize,
}

/// The record a typed view was made from. It does not keep the record alive: the view is dropped
/// ([`Loader::release_unused`]) once nothing else holds the record, whoever else caches views of it (a record that
/// each of several loaders held would be held by all of them for ever). While it exists the record's allocation is
/// not reused, so an address names one record only.
#[derive(Clone)]
struct Source(Weak<Obj>);

impl Source {
    fn of(value: &Value) -> Source {
        Source(match value {
            Value::Obj(object) => Arc::downgrade(object),
            _ => Weak::new(),
        })
    }

    /// Whether something still holds the record.
    fn held(&self) -> bool {
        self.0.strong_count() > 0
    }
}

/// An array a typed view was made from, held as [`Source`] holds a record: a packed array of numbers or an ordinary one.
#[derive(Clone)]
enum Node {
    Nums(Weak<styk_doc::Nums>),
    Arr(Weak<Vec<Value>>),
}

impl Node {
    /// The array and its address; `None` for a value that is not an array.
    fn of(value: &Value) -> Option<(usize, Node)> {
        match value {
            Value::Nums(numbers) => Some((Arc::as_ptr(numbers) as usize, Node::Nums(Arc::downgrade(numbers)))),
            Value::Arr(items) => Some((Arc::as_ptr(items) as usize, Node::Arr(Arc::downgrade(items)))),
            _ => None,
        }
    }

    fn held(&self) -> bool {
        match self {
            Node::Nums(numbers) => numbers.strong_count() > 0,
            Node::Arr(items) => items.strong_count() > 0,
        }
    }

    /// Whether both name the same array.
    fn same(&self, other: &Node) -> bool {
        match (self, other) {
            (Node::Nums(a), Node::Nums(b)) => a.ptr_eq(b),
            (Node::Arr(a), Node::Arr(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}

/// A drawing cel's tile payload, read: its tiles, the tiles drawn at each level and the identity of the pixels.
struct TileSet {
    tiles: Vec<(i32, i32, Arc<[u8]>)>,
    levels: Vec<Vec<(i32, i32)>>,
    identity: Arc<()>,
    /// What decoding the pixels resolves ([`DrawingTiles::decoded_bounds`], [`DrawingTiles::tile_ink`]): a property of the payload, so every
    /// view of it shares them.
    decoded_bounds: Arc<std::sync::OnceLock<Option<[f64; 4]>>>,
    tile_ink: Arc<std::sync::OnceLock<Arc<HashMap<(i32, i32), [i64; 4]>>>>,
}

/// The payload of an image field, held without keeping it alive (as [`Source`] does for records).
#[derive(Clone)]
enum Payload {
    Bytes(Weak<[u8]>),
    Text(Weak<str>),
}

impl Payload {
    fn held(&self) -> bool {
        match self {
            Payload::Bytes(bytes) => bytes.strong_count() > 0,
            Payload::Text(text) => text.strong_count() > 0,
        }
    }
}

/// A hash of `bytes` (eight at a time; not a cryptographic one): images whose length and hash agree are compared
/// byte by byte.
fn content_hash(bytes: &[u8]) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut hash = bytes.len() as u64 ^ K;
    let mut words = bytes.chunks_exact(8);
    for word in &mut words {
        hash = (hash ^ u64::from_le_bytes(word.try_into().expect("eight bytes"))).wrapping_mul(K).rotate_left(29);
    }
    for &byte in words.remainder() {
        hash = (hash ^ byte as u64).wrapping_mul(K).rotate_left(29);
    }
    hash ^ (hash >> 32)
}

/// The address of a container node, the identity typed views are cached by.
fn node_address(value: &Value) -> Option<usize> {
    match value {
        Value::Obj(object) => Some(Arc::as_ptr(object) as usize),
        _ => None,
    }
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}
fn int(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_f64).map(|f| f as i64)
}
fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(Value::truthy)
}
fn rgb(v: Option<&Value>) -> Option<[u8; 3]> {
    let a = v?.numbers()?;
    if a.len() != 3 || a.iter().any(|c| c.fract() != 0.0 || !(0.0..=255.0).contains(c)) {
        return None;
    }
    Some([a[0] as u8, a[1] as u8, a[2] as u8])
}
fn point(v: Option<&Value>) -> Option<[f64; 2]> {
    let v = v?;
    Some([num(v, "x")?, num(v, "y")?])
}

pub fn easing(v: Option<&Value>) -> Option<Easing> {
    let v = v?;
    let mode = match v.get("interpolation").and_then(Value::as_str) {
        Some("auto") => EasingMode::Auto,
        Some("bezier") => EasingMode::Bezier,
        Some("ease-in") => EasingMode::EaseIn,
        Some("ease-out") => EasingMode::EaseOut,
        Some("constant") | Some("hold") => EasingMode::Constant,
        _ => EasingMode::Linear,
    };
    let mut bezier = Easing::LINEAR.bezier;
    if let Some(b) = v.get("bezier").and_then(Value::elements)
        && b.len() == 4
    {
        for (i, x) in b.iter().enumerate() {
            bezier[i] = x.as_f64().unwrap_or(bezier[i]);
        }
    }
    Some(Easing { mode, bezier })
}

/// The numbers of an array value, shared (single allocation, no intermediate `Vec`).
fn numbers_of(v: Option<&Value>) -> Option<Arc<[f64]>> {
    match v? {
        Value::Nums(n) => Some(match &**n {
            styk_doc::Nums::F64(s) => Arc::from(&**s),
            styk_doc::Nums::F32(s) => s.iter().map(|&x| x as f64).collect(),
        }),
        Value::Arr(a) => a.iter().map(Value::as_f64).collect::<Option<Arc<[f64]>>>(),
        _ => None,
    }
}

pub fn paint(v: Option<&Value>) -> Option<Arc<Paint>> {
    let v = v?;
    let stops: Vec<PaintStop> = v
        .get("stops")?
        .as_arr()?
        .iter()
        .filter_map(|s| {
            Some(PaintStop {
                offset: num(s, "offset")?.clamp(0.0, 1.0),
                rgb: rgb(s.get("color"))?,
                opacity: num(s, "opacity").unwrap_or(1.0).clamp(0.0, 1.0),
            })
        })
        .collect();
    if stops.is_empty() {
        return None;
    }
    let mut stops = stops;
    stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    Some(Arc::new(Paint {
        kind: match v.get("type").and_then(Value::as_str) {
            Some("solid") => PaintKind::Solid,
            Some("radial") => PaintKind::Radial,
            Some("angular") => PaintKind::Angular,
            Some("diamond") => PaintKind::Diamond,
            _ => PaintKind::Linear,
        },
        angle: num(v, "angle").unwrap_or(0.0),
        stops,
    }))
}

impl Default for Loader {
    fn default() -> Self {
        Loader::new()
    }
}

impl Loader {
    pub fn new() -> Self {
        Self::with_scene_limits(crate::geometry::SceneBudget::DEFAULT_BYTES, crate::geometry::SceneBudget::DEFAULT_ENTRIES)
    }

    /// Sets aggregate derived Scene retention limits for a new document
    /// lineage. Revisions and nested clips created by this loader share them.
    pub fn with_scene_limits(bytes: usize, entries: usize) -> Self {
        Loader {
            scene_budget: Arc::new(crate::geometry::SceneBudget::with_limits(bytes, entries)),
            images: Vec::new(),
            notes: Vec::new(),
            image_of: HashMap::new(),
            tile_sets: HashMap::new(),
            tile_sets_by_content: HashMap::new(),
            images_by_content: HashMap::new(),
            figures: HashMap::new(),
            keyframes: HashMap::new(),
            styled: HashMap::new(),
            tracks: HashMap::new(),
            settled_against: Vec::new(),
            settled: HashMap::new(),
            vfx_clips: HashMap::new(),
            animations: HashMap::new(),
            box_parts: HashMap::new(),
            block_chunks: HashMap::new(),
            block_worlds: HashMap::new(),
            block_defs: HashMap::new(),
            block_palette: None,
            converted: Converted::default(),
        }
    }

    pub fn scene_budget(&self) -> &Arc<crate::geometry::SceneBudget> {
        &self.scene_budget
    }

    fn image(&mut self, v: &Value, keys: &[&str]) -> Option<u32> {
        for key in keys {
            let Some(field) = v.get(*key) else { continue };
            // The same payload (the same blob, or the same string) is one image, however
            // many records or revisions name it.
            let (identity, payload) = match field {
                Value::Blob(blob) => (blob.bytes.as_ptr() as usize, Payload::Bytes(Arc::downgrade(&blob.bytes))),
                Value::Str(text) => (text.as_ptr() as usize, Payload::Text(Arc::downgrade(text))),
                _ => continue,
            };
            if let Some(&(_, index)) = self.image_of.get(&identity) {
                return Some(index);
            }
            if let Some(bytes) = field.payload_bytes()
                && !bytes.is_empty()
            {
                // The same picture in a payload made anew is the picture the table has.
                let content = (bytes.len(), content_hash(&bytes));
                let index = match self.images_by_content.get(&content).and_then(|known| known.iter().copied().find(|&at| *self.images[at as usize].bytes == *bytes)) {
                    Some(index) => index,
                    None => {
                        self.images.push(ImageData { bytes, color_key: None });
                        let index = self.images.len() as u32 - 1;
                        self.images_by_content.entry(content).or_default().push(index);
                        index
                    }
                };
                self.image_of.insert(identity, (payload, index));
                return Some(index);
            }
        }
        None
    }


    /// The typed views of `d`, reusing those of records unchanged since the last call.
    pub fn document(&mut self, d: &Value, name: &str) -> Result<Document, Error> {
        self.document_with(d, name, &Sequential)
    }

    /// The document, with the keyframes that have no view yet converted side by side on `fan`: the views, the notes and the
    /// refusal are those of converting them in order.
    pub fn document_with(&mut self, d: &Value, name: &str, fan: &dyn Fanout) -> Result<Document, Error> {
        self.converted = Converted::default();
        self.tile_sets_by_content.clear();
        let result = self.nested_document(d, name, fan);
        self.tile_sets_by_content.clear();
        let mut document = result?;
        document.images = self.images.clone();
        // Each distinct note once, and a bounded number of them however many revisions are read.
        let mut notes: Vec<String> = Vec::new();
        for note in self.notes.drain(..) {
            if notes.len() < 64 && !notes.contains(&note) {
                notes.push(note);
            }
        }
        self.notes = notes;
        document.notes = self.notes.clone();
        if document.name.is_empty() {
            document.name = name.to_string();
        }
        Ok(document)
    }

    /// One document of the tree: the project, or a movieclip's own.
    fn nested_document(&mut self, d: &Value, name: &str, fan: &dyn Fanout) -> Result<Document, Error> {
        let version = int(d, "version").unwrap_or(5) as u32;
        if !(2..=5).contains(&version) {
            return Err(Error::Format(format!("Expected a decoded Pivot 2-5 scene, found version {version}")));
        }
        let canvas = [int(d, "canvas_width").unwrap_or(640) as u32, int(d, "canvas_height").unwrap_or(480) as u32];
        let mut fps = num(d, "fps").unwrap_or(24.0);
        if version < 5
            && let Some(delay) = num(d, "frame_delay_ms").filter(|&v| v > 0.0)
        {
            fps = round_half_even(1000.0 / delay);
        }
        let styk = d.get("_styk").cloned().unwrap_or(Value::Null);
        let mut figures = Vec::new();
        for f in d.get("figure_types").and_then(Value::as_arr).into_iter().flatten() {
            figures.push(self.cached_figure(f, version)?);
        }
        let records: &[Value] = d.get("keyframes").and_then(Value::as_arr).unwrap_or_default();
        let keyframes = self.keyframes_of(records, fan)?;
        // Where each frame's record is: its resolved styles are kept there for the next read.
        let addresses: Vec<Option<usize>> = records.iter().map(node_address).collect();
        let mut backgrounds = Vec::new();
        for b in d.get("backgrounds").and_then(Value::as_arr).into_iter().flatten() {
            backgrounds.push(self.background(b));
        }
        let mut frame_sources = HashMap::new();
        let mut source_addresses: Vec<(Arc<str>, usize)> = Vec::new();
        if let Some(Value::Obj(sources)) = styk.get("frameSources") {
            for (id, frame) in sources.iter() {
                frame_sources.insert(id.clone(), self.cached_keyframe(frame)?);
                if let Some(address) = node_address(frame) {
                    source_addresses.push((id.clone(), address));
                }
            }
        }
        let layers = styk.get("layers").filter(|v| v.is_object()).map(|l| Arc::new(layers(l)));
        let block_palette = self.block_palette(styk.get("blockPalette"));
        let block_worlds = self.block_worlds(styk.get("blockWorlds"));
        let sheet = styk.get("layerSheet").filter(|v| v.is_object()).map(|s| Arc::new(self.sheet(s)));
        let camera_motion = styk
            .get("cameraMotion")
            .and_then(|m| m.get("clips"))
            .and_then(Value::as_arr)
            .map(|clips| clips.iter().filter_map(camera_motion_clip).collect())
            .unwrap_or_default();
        let vfx_clips = self.cached_vfx_clips(styk.get("vfxClips"));
        fn channels(animation: Option<&Value>) -> &[Value] {
            animation.and_then(|a| a.get("channels")).and_then(Value::as_arr).unwrap_or(&[])
        }
        // The channels the native timeline is evaluated with: a layer sheet's imported keys
        // sample its `legacyAnimation` (`legacySheetReport`); `_styk.animation` is not read then.
        let animation = match &sheet {
            Some(_) => self.cached_animation(styk.path(&["layerSheet", "legacyAnimation"])),
            None => self.cached_animation(styk.get("animation")),
        };
        let effect_channels = [styk.get("animation"), styk.path(&["layerSheet", "legacyAnimation"])]
            .into_iter()
            .any(|animation| channels(animation).iter().any(|c| c.get("property").and_then(Value::as_str).is_some_and(crate::vfx::parse::is_vfx_property)));
        // Source effects remain visible to the document-level effect census.
        let source_vfx = styk.path(&["movieclipSource", "document"]).is_some_and(raw_has_vfx);
        let auto_easing = match d.get("auto_easing") {
            Some(v) => truthy(Some(v)),
            None => version >= 5,
        };
        let movieclip_source = match styk.get("movieclipSource") {
            Some(source) if source.get("document").is_some_and(Value::is_object) => {
                let mut retained = source.get("document").unwrap().as_obj().cloned().unwrap();
                if source.get("inheritFigures").is_some_and(Value::truthy) {
                    retained.set(
                        "figure_types",
                        d.get("figure_types").cloned().unwrap_or(Value::Null),
                    );
                }
                let document = Arc::new(self.nested_document(&Value::object(retained), name, fan)?);
                let ticks = d
                    .get("keyframes")
                    .and_then(Value::as_arr)
                    .map(|frames| {
                        frames
                            .iter()
                            .map(|frame| {
                                frame
                                    .path(&["_styk", "movieclipSourceTick"])
                                    .and_then(Value::as_f64)
                                    .filter(|n| n.is_finite())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Arc::new(MovieclipSource { document, ticks }))
            }
            _ => None,
        };
        let mut doc = Document {
            scene_budget: self.scene_budget.clone(),
            name: styk.get("name").and_then(Value::as_str).unwrap_or(name).to_string(),
            version,
            canvas,
            fps,
            auto_easing,
            figures,
            keyframes,
            backgrounds,
            images: Vec::new(),
            layers,
            sheet,
            frame_sources,
            camera_motion,
            vfx_clips,
            vfx_elsewhere: effect_channels || source_vfx,
            animation,
            notes: Vec::new(),
            figure_index: HashMap::new(),
            origins: false,
            movieclip_source,
            block_palette,
            block_worlds,
        };
        doc.origins = doc.figures.iter().any(|f| f.origin.is_some());
        doc.reindex_figures();
        self.resolve_styles(&mut doc);
        // Frames whose styled figures were resolved are cached resolved: the next read of an
        // unchanged record and figure finds nothing stale.
        let resolved = doc.keyframes.iter().zip(&addresses).filter_map(|(frame, address)| Some((address.as_ref()?, frame)));
        let sources = source_addresses.iter().filter_map(|(id, address)| Some((address, doc.frame_sources.get(id)?)));
        for (address, frame) in resolved.chain(sources) {
            if let Some(entry) = self.keyframes.get_mut(address)
                && !Arc::ptr_eq(&entry.1, frame)
            {
                entry.1 = frame.clone();
            }
        }
        Ok(doc)
    }

    fn cached_figure(&mut self, f: &Value, version: u32) -> Result<Arc<Figure>, Error> {
        if let Some(address) = node_address(f) {
            if let Some((_, figure)) = self.figures.get(&address) {
                return Ok(figure.clone());
            }
            let figure = Arc::new(self.figure(f, version)?);
            self.converted.figures += 1;
            self.figures.insert(address, (Source::of(f), figure.clone()));
            return Ok(figure);
        }
        Ok(Arc::new(self.figure(f, version)?))
    }

    /// The effect clips of a `vfxClips` record, reused while the record is unchanged.
    fn cached_vfx_clips(&mut self, v: Option<&Value>) -> Option<Arc<crate::vfx::Clips>> {
        let v = v?;
        let Some(address) = node_address(v) else { return crate::vfx::parse::clips(Some(v), &mut self.notes) };
        if let Some((_, clips)) = self.vfx_clips.get(&address) {
            return clips.clone();
        }
        let clips = crate::vfx::parse::clips(Some(v), &mut self.notes);
        self.vfx_clips.insert(address, (Source::of(v), clips.clone()));
        clips
    }

    /// The property channels of an animation record, reused while the record is unchanged.
    fn cached_animation(&mut self, v: Option<&Value>) -> Option<Arc<crate::channels::Animation>> {
        let v = v?;
        let Some(address) = node_address(v) else { return crate::channels::parse(Some(v), &mut self.notes) };
        if let Some((_, animation)) = self.animations.get(&address) {
            return animation.clone();
        }
        let animation = crate::channels::parse(Some(v), &mut self.notes);
        self.animations.insert(address, (Source::of(v), animation.clone()));
        animation
    }

    /// `_styk.blockPalette`: each entry read once per record, its picture interned in the document's images; the whole palette
    /// shared while its array is unchanged.
    fn block_palette(&mut self, v: Option<&Value>) -> Arc<[crate::blocks::BlockDef]> {
        let Some((_, node)) = v.and_then(Node::of) else { return Arc::from(Vec::new()) };
        if let Some((held, palette)) = &self.block_palette
            && held.same(&node)
        {
            return palette.clone();
        }
        let entries: Vec<Value> = v.and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
        let mut palette = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let cached = node_address(entry).and_then(|at| self.block_defs.get(&at)).map(|(_, def)| def.clone());
            let def = match cached {
                Some(def) => def,
                None => {
                    let image = self.image(entry, &["data_url"]);
                    let Some(def) = crate::blocks::definition(entry, image) else {
                        self.notes.push(format!("block {} of the palette has no id: it is drawn as nothing", index + 1));
                        palette.push(crate::blocks::BlockDef { id: Arc::from(""), name: Arc::from(""), image: None, frames: 1, frametime: 1, order: Arc::from(Vec::new()), tint: None, mean: [0; 4] });
                        continue;
                    };
                    if def.image.is_none() {
                        self.notes.push(format!("the picture of block {} cannot be read", def.id));
                    }
                    if let Some(at) = node_address(entry) {
                        self.block_defs.insert(at, (Source::of(entry), def.clone()));
                    }
                    def
                }
            };
            palette.push(def);
        }
        let palette: Arc<[crate::blocks::BlockDef]> = Arc::from(palette);
        self.block_palette = Some((node, palette.clone()));
        palette
    }

    /// `_styk.blockWorlds`: every world read once per record, each chunk once per stored array, so worlds that share chunks
    /// (the keys of a layer, a copied key) share them typed too. A world that cannot be read is left out and noted.
    fn block_worlds(&mut self, v: Option<&Value>) -> HashMap<Arc<str>, Arc<crate::blocks::BlockWorld>> {
        let mut worlds = HashMap::new();
        let Some(Value::Obj(table)) = v else { return worlds };
        for (id, record) in table.iter() {
            let address = node_address(record);
            let cached = address.and_then(|at| self.block_worlds.get(&at)).map(|(_, world)| world.clone());
            let world = match cached {
                Some(world) => world,
                None => {
                    let world = match self.block_world(record) {
                        Ok(world) => Some(Arc::new(world)),
                        Err(reason) => {
                            self.notes.push(format!("block world {id} is left out: {reason}"));
                            None
                        }
                    };
                    if let Some(at) = address {
                        self.block_worlds.insert(at, (Source::of(record), world.clone()));
                    }
                    world
                }
            };
            if let Some(world) = world {
                worlds.insert(id.clone(), world);
            }
        }
        worlds
    }

    /// One world record: `{version: 1, layer, at, cells}`.
    fn block_world(&mut self, record: &Value) -> Result<crate::blocks::BlockWorld, String> {
        if record.get("version").and_then(Value::as_f64) != Some(1.0) {
            return Err("its version is not 1".into());
        }
        let layer: Arc<str> = Arc::from(record.get("layer").and_then(Value::as_str).ok_or("it names no layer")?);
        let at = match record.get("at") {
            Some(at) => at.numbers().ok_or("its chunk places are not numbers")?,
            None => Vec::new(),
        };
        let keys = styk_blocks::stored_keys(at).map_err(|error| error.to_string())?;
        let cells: Vec<Value> = record.get("cells").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
        if cells.len() != keys.len() {
            return Err(format!("it places {} chunks and holds {}", keys.len(), cells.len()));
        }
        let mut chunks = Vec::with_capacity(keys.len());
        for (index, (key, stored)) in keys.into_iter().zip(&cells).enumerate() {
            let node = Node::of(stored);
            let cached = node.as_ref().and_then(|(at, _)| self.block_chunks.get(at)).map(|(_, chunk)| chunk.clone());
            let chunk = match cached {
                Some(chunk) => chunk,
                None => {
                    let numbers: Box<dyn Iterator<Item = f64>> = match stored {
                        Value::Nums(numbers) => Box::new(numbers.iter()),
                        Value::Arr(items) => Box::new(items.iter().map(|v| v.as_f64().unwrap_or(f64::NAN))),
                        _ => return Err(format!("chunk {index} is not a list of numbers")),
                    };
                    let chunk = Arc::new(styk_blocks::Chunk::from_stored(numbers, styk_blocks::MAX_VALUE, index).map_err(|error| error.to_string())?);
                    if let Some((at, node)) = node {
                        self.block_chunks.insert(at, (node, chunk.clone()));
                    }
                    chunk
                }
            };
            chunks.push((key, chunk));
        }
        let world = styk_blocks::World::from_chunks(chunks).map_err(|error| error.to_string())?;
        Ok(crate::blocks::BlockWorld { layer, world })
    }

    /// The views of `records`, in order: the cached ones as they are, the others converted (side by side when there are enough of
    /// them), cached, and their notes taken in the order of the records.
    fn keyframes_of(&mut self, records: &[Value], fan: &dyn Fanout) -> Result<Vec<Arc<Keyframe>>, Error> {
        let mut known: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let missing: Vec<usize> = (0..records.len()).filter(|&at| node_address(&records[at]).is_none_or(|address| !self.keyframes.contains_key(&address) && known.insert(address))).collect();
        if fan.cancelled() {
            return Err(Error::Format("the load was cancelled".into()));
        }
        let cuts = fanout::ranges(fan, missing.len());
        if cuts.len() <= 1 {
            return records.iter().map(|k| self.cached_keyframe(k)).collect();
        }
        // Each piece converts its records with notes of its own; they are joined below in the order the records have.
        let pieces: Vec<Vec<Value>> = cuts.iter().map(|cut| missing[cut.clone()].iter().map(|&at| records[at].clone()).collect()).collect();
        let converted = fanout::map(fan, pieces, |piece: Vec<Value>| {
            let mut notes = Vec::new();
            let frames: Vec<Result<Keyframe, Error>> = piece.iter().map(|k| Self::keyframe_in(&mut notes, k)).collect();
            (frames, notes)
        })
        .map_err(|_| Error::Format("a worker stopped while the document was being read".into()))?;
        let mut made: HashMap<usize, Arc<Keyframe>> = HashMap::new();
        let mut at = 0;
        for (frames, notes) in converted {
            // A piece's notes are those of the records it converted; a refusal ends the walk where converting in order would have.
            for frame in frames {
                made.insert(missing[at], Arc::new(frame?));
                at += 1;
            }
            self.notes.extend(notes);
        }
        let mut views = Vec::with_capacity(records.len());
        for (index, k) in records.iter().enumerate() {
            match made.remove(&index) {
                Some(frame) => {
                    self.converted.keyframes += 1;
                    if let Some(address) = node_address(k) {
                        self.keyframes.insert(address, (Source::of(k), frame.clone()));
                    }
                    views.push(frame);
                }
                None => views.push(self.cached_keyframe(k)?),
            }
        }
        Ok(views)
    }

    fn cached_keyframe(&mut self, k: &Value) -> Result<Arc<Keyframe>, Error> {
        if let Some(address) = node_address(k) {
            if let Some((_, frame)) = self.keyframes.get(&address) {
                return Ok(frame.clone());
            }
            let frame = Arc::new(self.keyframe(k)?);
            self.converted.keyframes += 1;
            self.keyframes.insert(address, (Source::of(k), frame.clone()));
            return Ok(frame);
        }
        Ok(Arc::new(self.keyframe(k)?))
    }

    /// Takes the views of the keyframes and pose sources of `report` that another loader made (`doc` is the document it made of `report`), so
    /// that the next document this loader converts does not make them anew. A record already viewed keeps its view. Both loaders are the same
    /// converter: a record's view does not depend on which made it.
    pub fn adopt_views(&mut self, report: &Value, doc: &Document) {
        let mut take = |record: &Value, typed: &Arc<Keyframe>| {
            if let Some(address) = node_address(record) {
                self.keyframes.entry(address).or_insert_with(|| (Source::of(record), typed.clone()));
            }
        };
        if let Some(records) = report.get("keyframes").and_then(Value::elements) {
            for (record, typed) in records.iter().zip(&doc.keyframes) { take(&record, typed); }
        }
        if let Some(Value::Obj(sources)) = report.path(&["_styk", "frameSources"]) {
            for (id, record) in sources.iter() {
                if let Some(typed) = doc.frame_sources.get(id) { take(record, typed); }
            }
        }
    }

    /// How many block views the loader holds: chunks, worlds, palette entries, and whether it holds a palette.
    pub fn cached_block_records(&self) -> [usize; 4] {
        [self.block_chunks.len(), self.block_worlds.len(), self.block_defs.len(), self.block_palette.is_some() as usize]
    }

    /// How many typed records the loader holds: figures, keyframes, effect clips, animations and styled figures.
    pub fn cached_records(&self) -> [usize; 5] {
        [self.figures.len(), self.keyframes.len(), self.vfx_clips.len(), self.animations.len(), self.styled.len()]
    }

    /// Forgets the views of records that nothing holds any more (not the document, not its history, not another
    /// loader's document). Call after converting a revision.
    pub fn release_unused(&mut self) {
        self.figures.retain(|_, (source, _)| source.held());
        self.keyframes.retain(|_, (source, _)| source.held());
        self.vfx_clips.retain(|_, (source, _)| source.held());
        self.animations.retain(|_, (source, _)| source.held());
        self.tracks.retain(|_, (source, _)| source.held());
        self.box_parts.retain(|_, (source, _)| source.held());
        self.block_chunks.retain(|_, (node, _)| node.held());
        self.block_worlds.retain(|_, (source, _)| source.held());
        self.block_defs.retain(|_, (source, _)| source.held());
        if self.block_palette.as_ref().is_some_and(|(node, _)| !node.held()) {
            self.block_palette = None;
        }
        self.image_of.retain(|_, (payload, _)| payload.held());
        self.tile_sets.retain(|_, (payload, _)| payload.held());
        self.tile_sets_by_content.retain(|_, list| {
            list.retain(|entry| entry.strong_count() > 0);
            !list.is_empty()
        });
        let live: std::collections::HashSet<usize> = self.figures.values().map(|(_, figure)| Arc::as_ptr(figure) as usize).collect();
        self.styled.retain(|(base, _), _| live.contains(base));
    }

    fn figure(&mut self, f: &Value, version: u32) -> Result<Figure, Error> {
        let id = int(f, "figure_type_id").ok_or_else(|| Error::Format("Figure without an id".into()))? as u32;
        let styk = f.get("_styk").cloned().unwrap_or(Value::Null);
        let segs = f.get("segments").and_then(Value::as_arr).unwrap_or_default();
        let mut segments = Vec::with_capacity(segs.len());
        for (i, s) in segs.iter().enumerate() {
            segments.push(self.segment(s, i));
        }
        let mut polyfills = Vec::new();
        for p in f.get("polyfills").and_then(Value::as_arr).into_iter().flatten() {
            let joints = p
                .get("segment_ids")
                .and_then(Value::numbers)
                .unwrap_or_default()
                .into_iter()
                .map(|v| v as u32)
                .collect();
            polyfills.push(Polyfill {
                id: int(p, "polyfill_id").map(|v| v as u32).unwrap_or(polyfills.len() as u32 + 1),
                joints,
                rgb: rgb(p.get("color_rgb")).unwrap_or([0, 0, 0]),
                alpha: match num(p, "alpha_raw") {
                    Some(a) => 1.0 - a / 255.0,
                    None => num(p, "color_alpha").unwrap_or(1.0),
                },
                z: num(p, "z_order").unwrap_or(0.0),
                surface: p.get("_stykSurface").and_then(crate::spatial::parse_surface),
            });
        }
        let is_drawing = styk.get("drawing").is_some();
        // A carrier of a block layer's key: it names the world the key shows (`crate::blocks`).
        let block_world: Option<Arc<str>> = styk.path(&["blocks", "world"]).and_then(Value::as_str).filter(|id| !id.is_empty()).map(Arc::from);
        let pixels_per_unit = styk.get("drawing").and_then(|d| num(d, "pixelsPerUnit")).unwrap_or(1.0);
        let drawing_bounds = styk.path(&["drawing", "bounds"]).and_then(|b| Some([num(b, "x")?, num(b, "y")?, num(b, "width")?, num(b, "height")?]));
        let cel_id: Option<Arc<str>> = styk.path(&["drawing", "celId"]).and_then(Value::as_str).filter(|id| !id.is_empty()).map(Arc::from);
        let mut images = Vec::new();
        for a in f.get("image_assets").and_then(Value::as_arr).into_iter().flatten() {
            images.push(self.image_asset(a, is_drawing, pixels_per_unit, drawing_bounds, cel_id.as_ref()));
        }
        let mut texts = Vec::new();
        for a in f.get("text_assets").and_then(Value::as_arr).into_iter().flatten() {
            if let Some(t) = text_asset(a) {
                texts.push(t);
            }
        }
        let outline = f.get("segment_decode").and_then(|d| d.get("global_style")).and_then(|s| {
            let width = match int(s, "u28") {
                Some(bits) => f32::from_bits(bits as u32) as f64,
                None => num(s, "outline_thickness")?,
            };
            (width > 0.0 && width.is_finite()).then(|| Outline {
                width,
                rgb: rgb(s.get("rgb")).unwrap_or([0, 0, 0]),
                alpha: 1.0 - num(s, "u30").unwrap_or(0.0) / 255.0,
            })
        });
        let movieclip = match styk.get("movieclip") {
            Some(m) => self.movieclip(m)?,
            None => None,
        };
        let _ = version;
        let plan = plan_figure(&segments, &polyfills);
        // The editor refuses a figure whose origin does not fit its segments; here it is left out and noted.
        let origin = styk.get("animationOrigin").filter(|o| o.is_object()).and_then(|o| match crate::origin::compile(o, &segments) {
            Ok(origin) => Some(Arc::new(origin)),
            Err(reason) => {
                self.notes.push(format!("figure {id}: {reason}"));
                None
            }
        });
        // A mesh is compiled against the figure's joints once (`spatialMeshPlan`). The
        // editor rejects a file whose mesh is invalid; here it is left out and noted.
        let mesh = styk.get("spatialMesh").and_then(|mesh| match crate::spatial::MeshPlan::compile(mesh, &|id| plan.index_of.get(&id).copied()) {
            Ok(mesh) => Some(Arc::new(mesh)),
            Err(reason) => {
                self.notes.push(format!("figure {id}: {reason}"));
                None
            }
        });
        let mesh_colors: Arc<[[u8; 3]]> = mesh.as_ref().map(|mesh| mesh.palette.as_slice().into()).unwrap_or_else(|| Arc::from(Vec::new()));
        // Box parts are read against the figure's box record once (`styk_eval::boxes`). A figure whose box records do not
        // make sense is drawn from its segments alone, and noted; the store keeps the records as they are.
        let parts: Vec<Option<Result<Arc<crate::boxes::Part>, String>>> = segs.iter().map(|s| self.box_part(s.get("_stykBox").filter(|v| !v.is_null()))).collect();
        let box_figure = match crate::boxes::compile(styk.get("box"), &parts, &segments, &plan) {
            Ok(found) => {
                if found.is_some() {
                    for (segment, part) in segments.iter_mut().zip(parts) {
                        segment.box_part = part.and_then(Result::ok);
                    }
                }
                found.map(Arc::new)
            }
            Err(reason) => {
                self.notes.push(format!("figure {id}: its boxes are left out: {reason}"));
                None
            }
        };
        Ok(Figure {
            id,
            name: f.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            segments,
            polyfills,
            images,
            texts,
            outline,
            segment_colors: styk.get("colorMode").and_then(Value::as_str) == Some("segments"),
            is_drawing,
            movieclip,
            mesh,
            mesh_colors,
            origin,
            plan,
            base: None,
            box_figure,
            block_world,
            block_entity: styk.get("blockEntity").filter(|v| num(v, "version") == Some(1.0)).and_then(|v| crate::blocks::definition(v, None)).map(Arc::new),
        })
    }

    /// A segment's box part, read once per `_stykBox` record.
    fn box_part(&mut self, v: Option<&Value>) -> Option<Result<Arc<crate::boxes::Part>, String>> {
        let v = v?;
        let read = || crate::boxes::parse_part(v).map(Arc::new);
        let Some(address) = node_address(v) else { return Some(read()) };
        if let Some((_, part)) = self.box_parts.get(&address) {
            return Some(part.clone());
        }
        let part = read();
        self.box_parts.insert(address, (Source::of(v), part.clone()));
        Some(part)
    }

    fn segment(&mut self, s: &Value, i: usize) -> Segment {
        let prim = int(s, "primitive_code")
            .and_then(|c| Prim::from_code(c as u8))
            .or_else(|| match s.get("segment_kind").and_then(Value::as_str) {
                Some("circle") => Some(Prim::Circle),
                Some("image") => Some(Prim::Image),
                Some("circleFill") => Some(Prim::CircleFill),
                Some("circleClear") => Some(Prim::CircleClear),
                Some("text") => Some(Prim::Text),
                Some("squareLine") => Some(Prim::SquareLine),
                _ => None,
            })
            .unwrap_or(Prim::Line);
        // A node part of a box figure (a hand) is a place to join to, not something posed: static whatever its bits say
        // (docs/engine/boxes.md, Joins), decided here so that a figure made before the rule reads the same.
        let node = s.get("_stykBox").and_then(|b| b.get("node")).is_some_and(|v| matches!(v, Value::Bool(true)));
        let is_static = if node {
            true
        } else if let Some(aux) = int(s, "aux_code") {
            aux & 1 != 0
        } else if let Some(raw) = s.get("static_raw") {
            truthy(Some(raw))
        } else if let Some(b) = s.get("flag_bits").and_then(|f| f.get("is_static")) {
            truthy(Some(b))
        } else if let Some(b) = s.get("is_static") {
            truthy(Some(b))
        } else {
            int(s, "flags").unwrap_or(0) & 256 != 0
        };
        let extra = s.get("extra").and_then(Value::elements);
        let extra_at = |k: usize| extra.and_then(|e| e.get(k)).and_then(|v| v.as_f64());
        let asset = num(s, "extra_u16")
            .or_else(|| extra_at(0))
            .or_else(|| num(s, "image_asset_index"))
            .or_else(|| num(s, "sprite_index"))
            .unwrap_or(0.0) as u32;
        let reverse = num(s, "extra_u8_a").or_else(|| extra_at(1)).unwrap_or(0.0) != 0.0;
        let mirror = num(s, "extra_u8_b").or_else(|| extra_at(2)).unwrap_or(0.0) != 0.0;
        let thickness = num(s, "thickness").unwrap_or(0.0);
        let sticknodes = s.get("_sticknodes").and_then(crate::sticknodes::parse);
        Segment {
            id: int(s, "segment_id").unwrap_or(i as i64 + 1) as u32,
            parent: int(s, "parent_id").unwrap_or(0) as u32,
            length: num(s, "length").unwrap_or(0.0),
            angle: num(s, "angle_rad").unwrap_or(0.0),
            thickness,
            bend: num(s, "bend_rad").unwrap_or(0.0),
            prim,
            is_static,
            control_detail: s.get("_stykControl").and_then(|c| c.get("level")).and_then(Value::as_str) == Some("detail"),
            rgb: rgb(s.get("color_rgb")).unwrap_or([0, 0, 0]),
            alpha: match num(s, "transparency") {
                Some(t) => 1.0 - t / 255.0,
                None => num(s, "color_alpha").unwrap_or(1.0),
            },
            secondary: s.get("secondary").filter(|v| v.is_object()).and_then(|v| Some((rgb(v.get("rgb"))?, num(v, "a")? as u8))),
            z: num(s, "z_order").unwrap_or(i as f64 + 1.0),
            visible: match s.get("visible") {
                Some(Value::Bool(b)) => *b,
                _ => true,
            },
            asset,
            reverse,
            mirror,
            paint: paint(s.get("paint")),
            sticknodes_shape: sticknodes,
            name: s.get("name").and_then(Value::as_str).map(str::to_string),
            rig: s.get("_stykRig").and_then(crate::rig::parse).map(Arc::new),
            choice_scale: s.get("_stykPoseChoice").and_then(|choice| num(choice, "hidden")) == Some(0.0),
            box_part: None,
        }
    }

    fn image_asset(&mut self, a: &Value, smooth: bool, pixels_per_unit: f64, bounds: Option<[f64; 4]>, cel_id: Option<&Arc<str>>) -> ImageAsset {
        let index = ["asset_index", "table_index", "image_index", "sprite_index"]
            .iter()
            .find_map(|k| num(a, k))
            .unwrap_or(0.0) as u32;
        let mut start = point(a.get("anchor_start")).or_else(|| point(a.get("pivot"))).unwrap_or([0.0, 0.0]);
        let mut end = point(a.get("anchor_end")).or_else(|| point(a.get("endpoint"))).unwrap_or([1.0, 0.0]);
        if a.get("anchor_start").is_none()
            && a.get("pivot").is_none()
            && let (Some(w), Some(h)) = (num(a, "width"), num(a, "height"))
        {
            start = [0.0, h];
            end = [w, h];
        }
        let anchor_length = num(a, "anchor_length").filter(|v| *v > 0.0).unwrap_or_else(|| (end[0] - start[0]).hypot(end[1] - start[1]));
        let anchor_angle = num(a, "anchor_angle_rad").unwrap_or_else(|| (end[1] - start[1]).atan2(end[0] - start[0]));
        let display_size = match (num(a, "display_width"), num(a, "display_height")) {
            (Some(w), Some(h)) => Some([w, h]),
            _ => None,
        };
        let tiles = a.get("styk_tiles").and_then(|field| {
            let anchor = point(a.get("drawing_anchor")).unwrap_or(start);
            let (identity, payload) = match field {
                Value::Blob(blob) => (blob.bytes.as_ptr() as usize, Payload::Bytes(Arc::downgrade(&blob.bytes))),
                Value::Str(text) => (text.as_ptr() as usize, Payload::Text(Arc::downgrade(text))),
                _ => return None,
            };
            let set = match self.tile_sets.get(&identity) {
                Some((_, set)) => set.clone(),
                None => {
                    let bytes = field.payload_bytes()?;
                    let content = (bytes.len(), content_hash(&bytes));
                    let tiles = crate::drawing::parse_tiles(&bytes)?;
                    let existing = self.tile_sets_by_content.get(&content).and_then(|known| {
                        known.iter().filter_map(Weak::upgrade).find(|set| {
                            set.tiles.len() == tiles.len()
                                && set.tiles.iter().zip(&tiles).all(|((ax, ay, ab), (bx, by, bb))| ax == bx && ay == by && **ab == **bb)
                        })
                    });
                    let set = match existing {
                        Some(set) => set,
                        None => {
                            let levels = crate::drawing::level_tiles(&tiles);
                            let set = Arc::new(TileSet { tiles, levels, identity: Arc::new(()), decoded_bounds: Arc::default(), tile_ink: Arc::default() });
                            self.tile_sets_by_content.entry(content).or_default().push(Arc::downgrade(&set));
                            set
                        }
                    };
                    self.tile_sets.insert(identity, (payload, set.clone()));
                    set
                }
            };
            Some(Arc::new(DrawingTiles { anchor, pixels_per_unit, bounds, decoded_bounds: set.decoded_bounds.clone(), tile_ink: set.tile_ink.clone(), inherited_ink: Default::default(), tiles: set.tiles.clone(), levels: set.levels.clone(), identity: set.identity.clone() }))
        });
        let image = if tiles.is_some() { None } else { self.image(a, &["data_url", "data_base64", "data_uri"]) };
        let size = match (num(a, "width"), num(a, "height")) {
            (Some(w), Some(h)) => Some([w, h]),
            _ => None,
        };
        let cel = cel_id.map(|id| CelRef { id: id.clone(), anchor: point(a.get("drawing_anchor")).unwrap_or(start) });
        ImageAsset { index, anchor_start: start, anchor_end: end, anchor_length, anchor_angle, display_size, size, image, smooth, tiles, cel }
    }

    fn movieclip(&mut self, m: &Value) -> Result<Option<Arc<Movieclip>>, Error> {
        let Some(doc) = m.get("document").filter(|v| v.is_object()) else { return Ok(None) };
        let document = Arc::new(self.nested_document(doc, "movieclip", &Sequential)?);
        // Attached meshes: one per local frame. An invalid one leaves the clip without meshes.
        let meshes = m.get("spatialMeshes").and_then(Value::elements).and_then(|meshes| {
            let parsed: Option<Vec<Arc<crate::spatial::ClipMesh>>> = meshes.iter().map(|mesh| crate::spatial::ClipMesh::parse(&mesh).map(Arc::new)).collect();
            if parsed.is_none() {
                self.notes.push("a movieclip's 3D meshes are not valid indexed meshes".to_string());
            }
            parsed.filter(|meshes| !meshes.is_empty()).map(Arc::from)
        });
        let drawing_sets: Vec<Vec<f64>> = m
            .get("drawingSets")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .map(|set| set.get("views").and_then(Value::as_arr).into_iter().flatten().map(|view| num(view, "frame").unwrap_or(f64::NAN)).collect())
            .collect();
        // `validateDrawingSets` refuses rotation without 3 × steps views per set; it is left out here.
        let drawing_rotation = m.get("drawingRotation").filter(|r| r.is_object()).and_then(|r| {
            let rotation = DrawingRotation { steps: num(r, "steps")? as u32, tilt_threshold: num(r, "tiltThreshold")? };
            let fits = rotation.steps >= 2 && !drawing_sets.is_empty() && drawing_sets.iter().all(|views| views.len() == rotation.steps as usize * 3);
            if !fits {
                self.notes.push("a movieclip's rotating drawings do not have three views per direction".to_string());
            }
            fits.then_some(rotation)
        });
        Ok(Some(Arc::new(Movieclip {
            duration: num(m, "duration").unwrap_or(1.0),
            source_start: num(m, "sourceStart").unwrap_or(0.0),
            pivot: point(m.get("pivot")).unwrap_or([0.0, 0.0]),
            meshes,
            drawing_sets,
            drawing_rotation,
            prepared: Arc::new(crate::eval::Prepared::new(document.clone())),
            document,
            cache: Default::default(),
        })))
    }

    fn object(notes: &mut Vec<String>, o: &Value) -> Option<Object> {
        Self::object_reusing_ik(notes, o, None)
    }

    fn object_reusing_ik<'a>(notes: &mut Vec<String>, o: &'a Value, previous: Option<(&Value, &Object)>) -> Option<Object> {
        let obj = o.as_obj()?;
        let mut uid_f: Option<f64> = None;
        let mut fig_f: Option<f64> = None;
        let mut root_x_f: Option<f64> = None;
        let mut root_y_f: Option<f64> = None;
        let mut scale_f: Option<f64> = None;
        let mut color_f: Option<f64> = None;
        let mut field28: Option<f64> = None;
        let mut transparency_fallback: Option<f64> = None;
        let mut image_text_flags = false;
        let mut angles_val: Option<&Value> = None;
        let mut len_flag = false;
        let mut lengths_val: Option<&Value> = None;
        let mut bend_flag = false;
        let mut bends_val: Option<&Value> = None;
        let mut join_val: Option<&Value> = None;
        let mut movieclip_val: Option<&Value> = None;
        let mut z_index_f: Option<f64> = None;
        let mut style_val: Option<&Value> = None;
        let mut styk_val: Option<&Value> = None;
        let mut sticknodes_shapes_val: Option<&Value> = None;
        let mut ik_val: Option<&Value> = None;
        let mut vfx_val: Option<&Value> = None;
        let mut vfx_scope = false;
        let mut vfx_connected_val: Option<&Value> = None;
        let mut spatial_val: Option<&Value> = None;
        let mut sticknodes_sprite_val: Option<&Value> = None;
        let mut box_pose_val: Option<&Value> = None;
        let mut origin_val: Option<&Value> = None;
        let mut color_transition_val: Option<&Value> = None;
        let mut visit = |key: &str, val: &'a Value| match key {
            "unique_id" => uid_f = val.as_f64(),
            "figure_type_id" => fig_f = val.as_f64(),
            "root_x" => root_x_f = val.as_f64(),
            "root_y" => root_y_f = val.as_f64(),
            "scale" => scale_f = val.as_f64(),
            "color_override_raw" => color_f = val.as_f64(),
            "field28" => field28 = val.as_f64(),
            "transparency" => transparency_fallback = val.as_f64(),
            "image_text_flags" => image_text_flags = val.truthy(),
            "angles" => angles_val = Some(val),
            "len_flag" => len_flag = val.truthy(),
            "lengths" => lengths_val = Some(val),
            "bend_flag" => bend_flag = val.truthy(),
            "bends" => bends_val = Some(val),
            "join" => join_val = Some(val),
            "_stykMovieclip" => movieclip_val = Some(val),
            "_stykZIndex" => z_index_f = val.as_f64(),
            "_stykStyle" => style_val = Some(val),
            "_styk" => styk_val = Some(val),
            "_sticknodesShapes" => sticknodes_shapes_val = Some(val),
            "_stykIK" => ik_val = Some(val),
            "_stykVfx" => vfx_val = Some(val),
            "_stykVfxScope" => vfx_scope = val.as_f64() == Some(1.0),
            "_vfxConnectedEffects" => vfx_connected_val = Some(val),
            "_stykSpatial" => spatial_val = Some(val),
            "_sticknodesSprite" => sticknodes_sprite_val = Some(val),
            "_stykBox" => box_pose_val = Some(val),
            "_stykAnimationOrigin" => origin_val = Some(val),
            "color_transition" => color_transition_val = Some(val),
            _ => {}
        };
        // Match `styk_doc::Obj::get`: both narrow scan and probed wide shapes resolve the first
        // occurrence of a duplicate key, so iterating in reverse lets earlier keys win.
        let keys = obj.shape().keys();
        let vals = obj.values();
        for i in (0..keys.len()).rev() {
            visit(&keys[i], &vals[i]);
        }
        let root = [root_x_f.unwrap_or(0.0), root_y_f.unwrap_or(0.0)];
        let scale = scale_f.unwrap_or(1.0);
        let color = color_f.unwrap_or(0.0) as i64 as u32;
        let z_index = z_index_f.unwrap_or(0.0);
        let uid = uid_f? as i64 as u32;
        let figure = fig_f? as i64 as u32;
        if let Some(object) = previous.and_then(|(raw, typed)| {
            // The bound precedes iteration; sharing a Shape also proves exact
            // field presence/order. Unknown fields participate in the guard.
            if obj.len() > POSE_FIELD_REUSE_LIMIT || typed.uid != uid || typed.figure != figure {
                return None;
            }
            let old = raw.as_obj()?;
            if !Arc::ptr_eq(obj.shape(), old.shape()) { return None; }
            // Rich conversion and overlay resolution keep their existing owner.
            if style_val.is_some()
                || sticknodes_sprite_val.is_some()
                || sticknodes_shapes_val.is_some()
                || movieclip_val.is_some()
                || spatial_val.is_some()
                || box_pose_val.is_some()
                || origin_val.is_some()
                || color_transition_val.is_some()
                || typed.style.is_some()
                || typed.sticknodes_sprite.is_some()
                || typed.figure_override.is_some()
            { return None; }
            let mut changed = [false; 4];
            for ((key, value), old) in obj.iter().zip(old.values()) {
                match &**key {
                    "angles" => changed[0] |= !value.same_node(old),
                    "root_x" => changed[1] |= !value.same_node(old),
                    "root_y" => changed[2] |= !value.same_node(old),
                    "scale" => changed[3] |= !value.same_node(old),
                    _ if value.same_node(old) => {},
                    _ => return None,
                }
            }
            match vfx_val.filter(|value| value.truthy()) {
                None if typed.vfx.is_none() => {},
                Some(value) if value.as_obj().is_some_and(|owner| owner.len() <= POSE_FIELD_REUSE_LIMIT)
                    && typed.vfx.as_ref().is_some_and(|stacks| warning_free_vfx(value, stacks)) => {},
                _ => return None,
            }
            match vfx_connected_val {
                None if typed.vfx_connected.is_none() => {},
                Some(value) if typed.vfx_connected.as_ref().is_some_and(|stack| warning_free_stack(value, stack.len())) => {},
                _ => return None,
            }
            let mut object = typed.clone();
            if changed[0] { object.angles = numbers_of(o.get("angles")).unwrap_or_else(|| Arc::from(Vec::new())); }
            if changed[1] { object.root[0] = num(o, "root_x").unwrap_or(0.0); }
            if changed[2] { object.root[1] = num(o, "root_y").unwrap_or(0.0); }
            if changed[3] { object.scale = num(o, "scale").unwrap_or(1.0); }
            // The predecessor is Loader's complete edit-frame output. Restore
            // constructor metadata before the unchanged wrapper assigns it.
            object.clip_time = None;
            object.figure_override = None;
            Some(object)
        }) { return Some(object); }
        let lengths = if len_flag { numbers_of(lengths_val) } else { None };
        let bends = if bend_flag { numbers_of(bends_val) } else { None };
        let join = join_val.filter(|j| j.is_object()).and_then(|j| {
            Some(Join { slot: int(j, "target_object_slot")? as u32, handle: int(j, "target_handle_id").unwrap_or(0) as u32 })
        });
        // `validateSticknodesObject` refuses a sprite without a finite ratio and pivot; it is left out here.
        let sticknodes_sprite = sticknodes_sprite_val.filter(|s| s.is_object()).and_then(|s| {
            let sprite = crate::sticknodes::Sprite { ratio: num(s, "ratio")?, pivot: [num(s, "pivotX")?, num(s, "pivotY")?] };
            if !sprite.ratio.is_finite() || !sprite.pivot.iter().all(|p| p.is_finite()) {
                return None;
            }
            Some(Arc::new(sprite))
        });
        if sticknodes_sprite_val.is_some() && sticknodes_sprite.is_none() {
            notes.push(format!("object {uid}: a Stick Nodes sprite without a finite ratio and pivot is drawn unstretched"));
        }
        let movieclip = movieclip_val.filter(|v| v.is_object()).map(playback);
        Some(Object {
            uid,
            figure,
            root,
            scale,
            color,
            transparency: field28.or(transparency_fallback).unwrap_or(0.0),
            image_text_flags,
            angles: numbers_of(angles_val).unwrap_or_else(|| Arc::from(Vec::new())),
            lengths,
            bends,
            join,
            movieclip,
            clip_time: None,
            z_index,
            style: style_val.and_then(|s| crate::style::parse(Some(s), styk_val.and_then(|st| st.get("colorMode")))),
            sticknodes_shapes: match sticknodes_shapes_val {
                Some(Value::Obj(map)) => Some(Arc::new(
                    map.iter().filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, crate::sticknodes::parse(v)?))).collect(),
                )),
                _ => None,
            },
            figure_override: None,
            ik: ik_val.and_then(|table| {
                previous.filter(|(raw, typed)| typed.uid == uid && typed.figure == figure
                    && table.is_object()
                    && raw.get("_stykIK").is_some_and(|old| table.same_node(old)))
                    .and_then(|(_, typed)| typed.ik.clone())
                    .or_else(|| crate::ik::parse::table(Some(table)).map(Arc::new))
            }),
            vfx: vfx_val.and_then(|value| {
                if !value.truthy() {
                    return None;
                }
                previous.and_then(|(raw, typed)| {
                    if typed.uid != uid || typed.figure != figure { return None; }
                    if !raw.get("_stykVfx").is_some_and(|old| value.same_node(old)) { return None; }
                    let stacks = typed.vfx.as_ref()?;
                    if !warning_free_vfx(value, stacks) { return None; }
                    Some(stacks.clone())
                }).or_else(|| crate::vfx::parse::stacks(Some(value), &mut *notes))
            }),
            vfx_scope,
            vfx_connected: vfx_connected_val.map(|v| Arc::from(crate::vfx::parse::stack(v, &mut *notes))),
            spatial: spatial_val.and_then(crate::spatial::parse_pose).map(Arc::new),
            sticknodes_sprite,
            origin: origin_val.and_then(crate::origin::parse_pose).map(Arc::new),
            // An unchanged record of the same figure keeps the pose read from it.
            block_pose: o.get("_stykBlock").and_then(crate::block_entity::Pose::read).map(Arc::new),
            box_pose: previous.filter(|(raw, typed)| typed.uid == uid && typed.figure == figure && typed.box_pose.is_some()
                && box_pose_val.is_some_and(|pose| raw.get("_stykBox").is_some_and(|old| pose.same_node(old))))
                .and_then(|(_, typed)| typed.box_pose.clone())
                .or_else(|| match box_pose_val.filter(|v| !v.is_null()).map(crate::boxes::parse_pose) {
                    None => None,
                    Some(Ok(pose)) => Some(Arc::new(pose)),
                    Some(Err(reason)) => {
                        notes.push(format!("object {uid}: its box pose is left out: {reason}"));
                        None
                    }
                }),
            color_transition: color_transition_val.filter(|c| c.is_object()).map(|c| {
                Arc::new(ColorTransition { from: js_uint32(num(c, "from")), to: js_uint32(num(c, "to")), t: num(c, "t").unwrap_or(f64::NAN) })
            }),
        })
    }

    pub fn keyframe(&mut self, k: &Value) -> Result<Keyframe, Error> {
        Self::keyframe_in(&mut self.notes, k)
    }

    /// The typed view of a keyframe record, noting what it cannot draw in `notes`: it reads nothing else of the loader, so keyframes
    /// are converted side by side (`Loader::document_with`).
    fn keyframe_in(notes: &mut Vec<String>, k: &Value) -> Result<Keyframe, Error> {
        let objects: Vec<Arc<Object>> = k
            .get("objects")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .filter_map(|o| Self::object(notes, o))
            .map(Arc::new)
            .collect();
        let vfx = crate::vfx::parse::stacks(k.get("_stykVfx"), notes);
        Ok(Self::keyframe_of(k, objects, vfx))
    }

    /// The pose the editor is showing, which it evaluated itself: a keyframe-shaped
    /// record whose `objects` hold either a pose or `null`, meaning "the object in
    /// this slot is the one `previous` had". Only changed poses cross the boundary
    /// while a gesture runs. Figures come from `doc`.
    pub fn edit_frame(&mut self, value: &Value, previous: Option<&crate::eval::Frame>, doc: &Document) -> Result<crate::eval::Frame, Error> {
        self.edit_frame_with_ik(value, previous, None, doc, &|| false)
    }

    /// Converts an edit frame with the previous coherent raw/typed record from
    /// the same document/Loader lineage. Unchanged `_stykIK` object nodes and
    /// warning-free `_stykVfx` object nodes in the same UID/figure slot reuse
    /// their parsed immutable tables. Ambiguous or warning-producing effects
    /// retain the original parse and notes; other pose fields and frame metadata
    /// follow the original conversion.
    /// Plain records with at most 64 fields may retain the parsed Object when
    /// only angle/root/scale nodes differ within the same Shape. Changed pose
    /// fields use the original conversion; clip/style metadata is assigned by
    /// the same wrapper. Larger, rich or diagnostic-producing records reparse.
    /// `previous_record` must be the complete record represented by `previous`,
    /// successfully converted by this Loader in `doc`'s current lineage.
    /// `value` may use the same null delta convention as [`Self::edit_frame`].
    pub fn edit_frame_reusing_ik(&mut self, value: &Value, previous_record: &Value, previous: &crate::eval::Frame, doc: &Document) -> Result<crate::eval::Frame, Error> {
        self.edit_frame_with_ik(value, Some(previous), Some(previous_record), doc, &|| false)
    }

    pub(crate) fn edit_frame_cancellable(&mut self, value: &Value, doc: &Document, cancelled: &dyn Fn() -> bool) -> Result<crate::eval::Frame, Error> {
        self.edit_frame_with_ik(value, None, None, doc, cancelled)
    }

    fn edit_frame_with_ik(&mut self, value: &Value, previous: Option<&crate::eval::Frame>, previous_record: Option<&Value>, doc: &Document, cancelled: &dyn Fn() -> bool) -> Result<crate::eval::Frame, Error> {
        let check = || if cancelled() { Err(Error::Format("evaluation cancelled".into())) } else { Ok(()) };
        check()?;
        let items = value.get("objects").and_then(Value::as_arr).unwrap_or(&[]);
        let previous_items = previous_record.and_then(|record| record.get("objects")).and_then(Value::as_arr)
            .filter(|old| old.len() == items.len() && previous.is_some_and(|frame| frame.objects.len() == items.len()));
        let mut objects = Vec::with_capacity(items.len());
        for (slot, item) in items.iter().enumerate() {
            check()?;
            if item.is_null() {
                let kept = previous.and_then(|frame| frame.objects.get(slot)).ok_or_else(|| Error::Format(format!("the edit frame keeps object {slot}, which the previous frame does not have")))?;
                objects.push(kept.clone());
                continue;
            }
            let prior = previous_items.and_then(|old| old.get(slot)).zip(previous.and_then(|frame| frame.objects.get(slot)))
                .map(|(raw, typed)| (raw, typed.as_ref()));
            let mut object = Self::object_reusing_ik(&mut self.notes, item, prior).ok_or_else(|| Error::Format(format!("object {slot} of the edit frame has no identity or figure")))?;
            // The editor has already chosen each clip's local time.
            object.clip_time = match item.get("_movieclipSample") {
                Some(Value::Num(time)) => Some(*time),
                Some(_) => None,
                None => Some(object.movieclip.as_ref().map_or(0.0, |playback| playback.offset)),
            };
            let mut object = Arc::new(object);
            if let Some(base) = doc.figure(object.figure) {
                self.styled_object_cancellable(base, &mut object, cancelled).ok_or_else(|| Error::Format("evaluation cancelled".into()))?;
            }
            objects.push(object);
        }
        // The scene stack the editor composed with its clips (`vfxStack(frame)`)
        // replaces the frame's own when present.
        let vfx = match value.get("_vfxTimelineScene") {
            Some(scene) => {
                let stack = crate::vfx::parse::stack(scene, &mut self.notes);
                Some(Arc::new(crate::vfx::Stacks { entries: vec![(crate::vfx::StackKey::Figure, Arc::from(stack))] }))
            }
            None => crate::vfx::parse::stacks(value.get("_stykVfx"), &mut self.notes),
        };
        check()?;
        let key = Self::keyframe_of(value, objects, vfx);
        let count = key.objects.len();
        Ok(crate::eval::Frame {
            tick: num(value, "tick").unwrap_or(0.0),
            retained_vfx_tick: num(value, "_vfxTimelineTick"),
            objects: key.objects,
            draw_order: key.draw_order,
            camera: key.camera,
            background: key.background,
            background_b: key.background_b,
            background_mix: key.background_mix,
            origins: vec![None; count],
            continuations: key.continuations,
            background_color: key.background_color,
            pose_vfx: key.vfx,
            vfx: None,
            export_vfx: Vec::new(),
            parallax: None,
        })
    }

    /// A keyframe around already converted objects.
    fn keyframe_of(k: &Value, objects: Vec<Arc<Object>>, vfx: Option<Arc<crate::vfx::Stacks>>) -> Keyframe {
        let draw_order = k
            .get("object_draw_order")
            .and_then(Value::numbers)
            .map(|v| v.into_iter().map(|x| x as u32).collect::<Vec<_>>())
            .filter(|v| v.len() == objects.len())
            .unwrap_or_else(|| (0..objects.len() as u32).collect());
        let camera = k.get("camera").filter(|c| c.is_object()).map(|c| Camera {
            x: num(c, "x").unwrap_or(0.0),
            y: num(c, "y").unwrap_or(0.0),
            scale: num(c, "scale").unwrap_or(1.0),
            angle: num(c, "angle_rad").unwrap_or(0.0),
            is_default: truthy(c.get("is_default")),
            motion_offset: c.get("_parallaxMotionOffset").filter(|p| p.is_object()).map(|p| [num(p, "x").unwrap_or(0.0), num(p, "y").unwrap_or(0.0)]),
        });
        let styk = k.get("_styk");
        let mut frame = Keyframe {
            duration: int(k, "duration_raw").unwrap_or(1).max(0) as u32,
            retained_vfx_tick: num(k, "_vfxTimelineTick"),
            objects,
            draw_order,
            camera,
            background: int(k, "background_id").unwrap_or(0) as u32,
            background_b: int(k, "background_id_b").unwrap_or(0) as u32,
            background_mix: num(k, "background_mix").unwrap_or(0.0),
            easing: styk.and_then(|s| easing(s.get("easing"))),
            frame_id: styk.and_then(|s| s.get("frameId")).and_then(Value::as_str).map(Arc::from),
            slot_of: HashMap::new(),
            background_color: num(k, "_stykBackgroundColor").map(|v| v as i64 as u32),
            continuations: styk
                .and_then(|s| s.get("movieclipContinuations"))
                .and_then(Value::as_arr)
                .into_iter()
                .flatten()
                .filter_map(|c| Some((int(c, "uid")? as u32, playback(c.get("playback")?))))
                .collect(),
            vfx,
            has_vfx: false,
        };
        frame.reindex();
        frame
    }

    fn background(&mut self, b: &Value) -> Background {
        let id = int(b, "background_id").unwrap_or(0) as u32;
        if let Some(p) = paint(b.get("paint")) {
            return Background { id, kind: BackgroundKind::Paint(p) };
        }
        let kind = int(b, "kind").unwrap_or(0);
        let kind = match kind {
            3 | 4 => {
                let (a, c) = (num(b, "color_a").unwrap_or(0.0) as u32, num(b, "color_b").unwrap_or(0.0) as u32);
                let g = (num(b, "x1").unwrap_or(0.0), num(b, "y1").unwrap_or(0.0), num(b, "x2").unwrap_or(1.0), num(b, "y2").unwrap_or(1.0));
                if kind == 3 {
                    BackgroundKind::Linear { a, b: c, x1: g.0, y1: g.1, x2: g.2, y2: g.3 }
                } else {
                    BackgroundKind::Radial { a, b: c, x1: g.0, y1: g.1, x2: g.2, y2: g.3 }
                }
            }
            2 => BackgroundKind::Solid { argb: num(b, "color").unwrap_or(0.0) as u32 },
            _ if b.get("color").is_some() => BackgroundKind::Solid { argb: num(b, "color").unwrap_or(0.0) as u32 },
            _ => BackgroundKind::Image { image: self.image(b, &["data_url", "data_base64", "data_uri"]) },
        };
        Background { id, kind }
    }

    fn sheet(&mut self, s: &Value) -> LayerSheet {
        let mut tracks = HashMap::new();
        if let Some(Value::Obj(map)) = s.get("tracks") {
            for (id, t) in map.iter() {
                tracks.insert(id.to_string(), self.sheet_track(t));
            }
        }
        LayerSheet { duration: int(s, "duration").unwrap_or(1).max(1) as u32, tracks }
    }

    /// One track of a layer sheet, reused while its record is the one it was made from: a pose on one layer replaces that layer's track and no other.
    fn sheet_track(&mut self, t: &Value) -> Arc<SheetTrack> {
        let address = node_address(t);
        if let Some((_, track)) = address.and_then(|address| self.tracks.get(&address)) {
            return track.clone();
        }
        let track = Arc::new(Self::convert_sheet_track(t));
        if let Some(address) = address {
            self.tracks.insert(address, (Source::of(t), track.clone()));
        }
        track
    }

    fn convert_sheet_track(t: &Value) -> SheetTrack {
        let keys = t
            .get("keys")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .map(|k| SheetKey {
                tick: int(k, "tick").unwrap_or(0) as u32,
                easing: if k.get("interpolation").is_some() { easing(Some(k)) } else { None },
                hidden: truthy(k.get("hidden")),
                patch_only: truthy(k.get("patchOnly")),
                value: match num(k, "sourceTick") {
                    Some(t) => SheetValue::SourceTick(t),
                    None => SheetValue::Frame(
                        k.get("value").and_then(|v| v.get("frameId")).and_then(Value::as_str).map(Arc::from),
                    ),
                },
                movieclip_patches: k
                    .get("movieclipPatches")
                    .and_then(Value::as_arr)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        Some(MovieclipPatch {
                            uid: int(p, "uid")? as u32,
                            frame_id: Arc::from(p.get("frameId")?.as_str()?),
                            replacement_uid: int(p, "replacementUid").map(|v| v as u32),
                            order_index: int(p, "orderIndex").map(|v| v as u32),
                        })
                    })
                    .collect(),
            })
            .collect();
        SheetTrack { end: int(t, "end").unwrap_or(0) as u32, keys }
    }
}

fn layers(l: &Value) -> Layers {
    let order: Vec<String> = l.get("order").and_then(Value::as_arr).into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
    let mut assignments = HashMap::new();
    if let Some(Value::Obj(map)) = l.get("assignments") {
        for (uid, layer) in map.iter() {
            if let (Ok(uid), Some(layer)) = (uid.parse::<u32>(), layer.as_str()) {
                assignments.insert(uid, layer.to_string());
            }
        }
    }
    let hidden = match l.get("byId") {
        Some(Value::Obj(map)) => map
            .iter()
            .filter(|(_, v)| v.get("visible") == Some(&Value::Bool(false)))
            .map(|(k, _)| k.to_string())
            .collect(),
        _ => vec![],
    };
    let fixed_visible = |id: &str| l.get("fixed").and_then(|f| f.get(id)).and_then(|v| v.get("visible")) != Some(&Value::Bool(false));
    // `parallaxResolver`: the layers of `order` whose parallax is on. The editor refuses a
    // file whose parallax is malformed (`validateParallax`); such a layer is left still here.
    let parallax = order_parallax(l, &order);
    let blocks = order.iter().filter_map(|id| Some((id.clone(), crate::blocks::layer(l.path(&["byId", id])?)?))).collect();
    let default_layer = l.get("defaultLayerId").and_then(Value::as_str).unwrap_or("layer-1").to_string();
    let mut order_map: HashMap<&str, usize> = HashMap::with_capacity(order.len());
    for (index, id) in order.iter().enumerate() {
        order_map.entry(id.as_str()).or_insert(index);
    }
    let default_order = order_map.get(default_layer.as_str()).copied().unwrap_or(0);
    let uid_order = assignments.iter().map(|(&uid, layer)| (uid, order_map.get(layer.as_str()).copied().unwrap_or(0))).collect();
    Layers {
        order,
        assignments,
        default_layer,
        hidden,
        camera_visible: fixed_visible("camera"),
        scene_visible: fixed_visible("scene"),
        parallax,
        blocks,
        uid_order,
        default_order,
    }
}

fn order_parallax(l: &Value, order: &[String]) -> Vec<(String, LayerParallax)> {
    order
        .iter()
        .filter_map(|id| {
            let p = l.get("byId")?.get(id)?.get("parallax")?;
            if !truthy(p.get("enabled")) {
                return None;
            }
            let reference = p.get("reference")?;
            Some((id.clone(), LayerParallax { x: num(p, "x")?, y: num(p, "y")?, reference: [num(reference, "x")?, num(reference, "y")?] }))
        })
        .collect()
}

/// A camera motion clip of `_styk.cameraMotion.clips`.
pub fn camera_motion_clip(c: &Value) -> Option<CameraMotionClip> {
    let params = match c.get("params") {
        Some(Value::Obj(map)) => map.iter().filter_map(|(k, v)| Some((k.to_string(), v.as_f64()?))).collect(),
        _ => HashMap::new(),
    };
    Some(CameraMotionClip {
        kind: c.get("type")?.as_str()?.to_string(),
        start: num(c, "start")?,
        duration: num(c, "duration")?,
        enabled: c.get("enabled") != Some(&Value::Bool(false)),
        muted: c
            .get("mutedRanges")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .filter_map(|r| Some((num(r, "start")?, num(r, "end")?)))
            .collect(),
        params,
        targets: c
            .get("targets")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .filter_map(|t| Some((int(t, "uid")? as u32, num(t, "weight")?)))
            .collect(),
    })
}

fn text_asset(a: &Value) -> Option<TextAsset> {
    let bounds = a.get("bounds")?;
    let (left, bottom) = (num(bounds, "left")?, num(bounds, "bottom")?);
    let width = num(bounds, "width")?;
    let height = num(bounds, "height").unwrap_or(0.0);
    let glyphs: Vec<Arc<Glyph>> = a
        .get("glyphs")?
        .as_arr()?
        .iter()
        .map(|g| {
            let source = g.get("svg_path").and_then(Value::as_str).unwrap_or("");
            // `maskFor`: finite stored bounds of positive size, and a path to fill.
            let bounds = g.get("bounds").and_then(|b| Some([num(b, "left")?, num(b, "top")?, num(b, "right")?, num(b, "bottom")?]));
            let bounds = bounds.filter(|b| !source.is_empty() && b.iter().all(|v| v.is_finite()) && b[2] > b[0] && b[3] > b[1]);
            Arc::new(Glyph { path: parse_svg_path(source), bounds })
        })
        .collect();
    let placements = a
        .get("placements")?
        .as_arr()?
        .iter()
        .filter(|p| p.get("visible") != Some(&Value::Bool(false)))
        .filter_map(|p| {
            let g = int(p, "glyph_index")? as u32;
            let (x, y) = (num(p, "x")?, num(p, "y")?);
            ((g as usize) < glyphs.len()).then(|| (g, (x - left) as f32, (y - bottom) as f32))
        })
        .collect();
    let index = ["asset_index", "table_index"].iter().find_map(|k| num(a, k)).unwrap_or(0.0) as u32;
    Some(TextAsset { index, glyphs, placements, width, height })
}

/// `documentHasVfx` over a document tree the engine does not convert.
fn raw_has_vfx(d: &Value) -> bool {
    raw_has_vfx_bounded(d, 0)
}

fn raw_has_vfx_bounded(d: &Value, depth: usize) -> bool {
    if depth >= 32 {
        return false;
    }
    let styk = d.get("_styk");
    if styk.and_then(|s| s.path(&["vfxClips", "clips"])).and_then(Value::array_len).is_some_and(|n| n > 0) {
        return true;
    }
    if styk.and_then(|s| s.get("vfxClips")).and_then(Value::as_arr).is_some_and(|c| !c.is_empty()) {
        return true;
    }
    let channels = [styk.and_then(|s| s.get("animation")), styk.and_then(|s| s.path(&["layerSheet", "legacyAnimation"]))];
    if channels.into_iter().flatten().filter_map(|a| a.get("channels")?.as_arr()).flatten().any(|c| c.get("property").and_then(Value::as_str).is_some_and(crate::vfx::parse::is_vfx_property)) {
        return true;
    }
    let has = |frame: &Value| frame.get("_stykVfx").is_some_and(Value::truthy) || frame.get("objects").and_then(Value::as_arr).is_some_and(|o| o.iter().any(|o| o.get("_stykVfx").is_some_and(Value::truthy)));
    if d.get("keyframes").and_then(Value::as_arr).is_some_and(|k| k.iter().any(has)) {
        return true;
    }
    if let Some(Value::Obj(sources)) = styk.and_then(|s| s.get("frameSources"))
        && sources.values().iter().any(has)
    {
        return true;
    }
    styk.and_then(|s| s.path(&["movieclipSource", "document"])).is_some_and(|doc| raw_has_vfx_bounded(doc, depth + 1))
        || d.get("figure_types").and_then(Value::as_arr).is_some_and(|f| f.iter().any(|f| f.path(&["_styk", "movieclip", "document"]).is_some_and(|doc| raw_has_vfx_bounded(doc, depth + 1))))
}

impl Loader {
    /// Gives an object the figure it draws with: its style overlay resolved, then its
    /// Stick Nodes sprite's stretch and pivot applied to the figure's pictures, sharing
    /// identical results. Returns whether the object changed.
    fn styled_object(&mut self, base: &Arc<Figure>, object: &mut Arc<Object>) -> bool {
        self.styled_object_cancellable(base, object, &|| false).expect("uncancelled style")
    }

    fn styled_object_cancellable(&mut self, base: &Arc<Figure>, object: &mut Arc<Object>, cancelled: &dyn Fn() -> bool) -> Option<bool> {
        if cancelled() { return None; }
        let (style, sprite) = (object.style.clone(), object.sticknodes_sprite.clone());
        if style.is_none() && sprite.is_none() {
            return Some(false);
        }
        if object.figure_override.as_ref().is_some_and(|resolved| resolved.base.as_ref().is_some_and(|b| Arc::ptr_eq(b, base))) {
            return Some(false);
        }
        let mut key = style.as_ref().map_or_else(String::new, |style| style.key.clone());
        if let Some(sprite) = &sprite {
            key.push_str(&format!("\u{1}sprite {:x} {:x} {:x}", sprite.ratio.to_bits(), sprite.pivot[0].to_bits(), sprite.pivot[1].to_bits()));
        }
        let resolved = match self.styled.entry((Arc::as_ptr(base) as usize, key)) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().1.clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut figure = match &style {
                    Some(style) => crate::style::resolve_cancellable(base, style, cancelled)?,
                    None => (**base).clone(),
                };
                if let Some(sprite) = &sprite {
                    crate::sticknodes::sprite_figure(&mut figure, sprite);
                }
                if cancelled() { return None; }
                figure.base = Some(base.clone());
                entry.insert((base.clone(), Arc::new(figure))).1.clone()
            }
        };
        Arc::make_mut(object).figure_override = Some(resolved);
        Some(true)
    }

    /// A frame converted against an earlier document, brought to `doc`: an object whose style overlay or Stick Nodes sprite was resolved
    /// against a figure that `doc` defines another way is resolved again, as converting its record against `doc` would. Whether any was. A
    /// frame kept across documents (an onion skin's pose, which is kept while its record is the same) must pass through here, or it draws
    /// the figures it was resolved against.
    pub fn restyle_frame(&mut self, frame: &mut Arc<crate::eval::Frame>, doc: &Document) -> bool {
        let stale = |object: &Arc<Object>| {
            (object.style.is_some() || object.sticknodes_sprite.is_some())
                && doc.figure(object.figure).is_some_and(|base| !object.figure_override.as_ref().is_some_and(|resolved| resolved.base.as_ref().is_some_and(|b| Arc::ptr_eq(b, base))))
        };
        if !frame.objects.iter().any(stale) {
            return false;
        }
        for object in Arc::make_mut(frame).objects.iter_mut() {
            if let Some(base) = doc.figure(object.figure) {
                self.styled_object(base, object);
            }
        }
        true
    }

    /// Resolves the style overlays of every frame of `doc`. A frame resolved against
    /// figures that have not changed since is kept as it is.
    fn resolve_styles(&mut self, doc: &mut Document) {
        let figures: HashMap<u32, Arc<Figure>> = doc.figures.iter().map(|f| (f.id, f.clone())).collect();
        // Frames resolved against the figures this document has are not looked at again: a published document has the figures of the one
        // before it but for the ones an edit replaced, and nearly all of its frames are the same.
        let against: Vec<usize> = doc.figures.iter().map(|f| Arc::as_ptr(f) as usize).collect();
        let mut settled = std::mem::take(&mut self.settled);
        if self.settled_against != against {
            settled.clear();
            self.settled_against = against;
        }
        settled.retain(|_, frame| frame.strong_count() > 0);
        let mut fix = |frame: &mut Arc<Keyframe>| {
            let address = Arc::as_ptr(frame) as usize;
            if settled.get(&address).is_some_and(|held| std::ptr::eq(held.as_ptr(), Arc::as_ptr(frame))) {
                return;
            }
            let stale = |object: &Arc<Object>| {
                if object.style.is_none() && object.sticknodes_sprite.is_none() {
                    return false;
                }
                match (&object.figure_override, figures.get(&object.figure)) {
                    (_, None) => false,
                    (Some(resolved), Some(base)) => !resolved.base.as_ref().is_some_and(|b| Arc::ptr_eq(b, base)),
                    (None, Some(_)) => true,
                }
            };
            if !frame.objects.iter().any(stale) {
                settled.insert(address, Arc::downgrade(frame));
                return;
            }
            let resolved = Arc::make_mut(frame);
            for object in resolved.objects.iter_mut() {
                if let Some(base) = figures.get(&object.figure) {
                    self.styled_object(base, object);
                }
            }
            settled.insert(Arc::as_ptr(frame) as usize, Arc::downgrade(frame));
        };
        for k in doc.keyframes.iter_mut() {
            fix(k);
        }
        for k in doc.frame_sources.values_mut() {
            fix(k);
        }
        self.settled = settled;
    }
}

/// `Number(value) >>> 0`: JavaScript's ToUint32 of a number (zero for none, NaN or infinity).
fn js_uint32(value: Option<f64>) -> u32 {
    match value {
        Some(v) if v.is_finite() => v.trunc().rem_euclid(4294967296.0) as u32,
        _ => 0,
    }
}

/// `_stykMovieclip` playback settings (`playbackSettings`).
pub fn playback(p: &Value) -> Arc<MovieclipPlayback> {
    Arc::new(MovieclipPlayback {
        start: num(p, "start").unwrap_or(0.0),
        end: num(p, "end"),
        offset: num(p, "offset").unwrap_or(0.0),
        speed: num(p, "speed").unwrap_or(1.0),
        mode: match p.get("mode").and_then(Value::as_str) {
            Some("once") => MovieclipMode::Once,
            Some("hold") => MovieclipMode::Hold,
            Some("single") => MovieclipMode::Single,
            _ => MovieclipMode::Loop,
        },
        presence: p.get("clock").and_then(Value::as_str) == Some("presence"),
        restarts: p
            .get("restarts")
            .and_then(Value::as_arr)
            .into_iter()
            .flatten()
            .filter_map(|k| Some((num(k, "tick")?, num(k, "offset")?)))
            .collect(),
    })
}

/// Rounds half to even (Python's `round`, which the Pivot codec uses for frame rates).
fn round_half_even(v: f64) -> f64 {
    let floor = v.floor();
    let fraction = v - floor;
    if fraction < 0.5 {
        floor
    } else if fraction > 0.5 {
        floor + 1.0
    } else {
        floor + (floor % 2.0).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_has_vfx_detects_object_clips_in_nested_movieclips() {
        let doc = styk_doc::json::parse(br#"{
            "figure_types": [{
                "_styk": {
                    "movieclip": {
                        "document": {
                            "_styk": {
                                "vfxClips": { "clips": [{ "id": "c1" }] }
                            }
                        }
                    }
                }
            }]
        }"#).expect("valid json");
        assert!(raw_has_vfx(&doc));
    }
}
