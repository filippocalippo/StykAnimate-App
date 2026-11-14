//! Layers whose keys own their content (docs/engine/blocks.md "Commands"): a drawing layer's key shows a drawing cel, a block
//! layer's key a carrier figure that names its world. What the commands share about them: the kind of a layer, the refusal of what
//! such a layer cannot hold, and the one way a copied key, a pasted key or a pasted figure forks the content its definition owns
//! (`Editor::fork_content`), which the copy of a key on the timeline (`drawingKey`, `sheetMoveFrames` with `copy`), the timeline's
//! paste and the figure clipboard's paste all call.

use styk_doc::{Obj, Value};

use crate::{EditError, Editor};

/// What a layer holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerKind {
    /// Figures of any kind.
    Figures,
    /// One drawing cel a key (`byId[id].drawing`).
    Drawing,
    /// One block world a key, through its carrier (`byId[id].blocks`).
    Blocks,
}

/// The kind of the user layer `id` of the layer state `layers` (`_styk.layers`); a permanent track or an unknown layer holds figures.
pub(crate) fn layer_kind(layers: Option<&Value>, id: &str) -> LayerKind {
    let Some(layer) = layers.and_then(|layers| layers.path(&["byId", id])) else { return LayerKind::Figures };
    if layer.path(&["drawing", "version"]).and_then(Value::as_f64) == Some(1.0) {
        LayerKind::Drawing
    } else if layer.get("blocks").is_some_and(Value::is_object) {
        LayerKind::Blocks
    } else {
        LayerKind::Figures
    }
}

/// Whether `figure` is a drawing cel.
pub(crate) fn is_cel(figure: &Value) -> bool {
    figure.path(&["_styk", "drawing"]).is_some_and(Value::truthy)
}

/// The world a block carrier names, or `None` for any other figure.
pub(crate) fn carrier_world(figure: &Value) -> Option<&str> {
    figure.path(&["_styk", "blocks", "world"]).and_then(Value::as_str)
}

/// Whether `figure` owns content a copy must fork: a drawing cel or a block carrier.
pub(crate) fn owns_content(figure: &Value) -> bool {
    is_cel(figure) || carrier_world(figure).is_some()
}

/// What forking definitions made, for the command to publish with them.
#[derive(Debug, Default)]
pub(crate) struct Forks {
    /// Cels copied within the document, from and to: the interface copies their pixels (`Editor::drawing_forks`).
    pub cels: Vec<(String, String)>,
    /// Worlds added, each a copy of the world its carrier forked (sharing every chunk), by id.
    pub worlds: Vec<(String, Value)>,
    /// The next number of a world identity (`world-<n>`), once looked up.
    next_world: Option<u64>,
}

impl Forks {
    /// The world record `id` this fork made, to set the layer it lands on.
    pub(crate) fn world_mut(&mut self, id: &str) -> Option<&mut Value> {
        self.worlds.iter_mut().find(|(world, _)| world == id).map(|(_, record)| record)
    }
}

impl Editor {
    /// A world identity the document and `forks` do not use: `world-<n>`, after the largest number either holds.
    pub(crate) fn next_world_id(&self, forks: &mut Forks) -> String {
        let next = *forks.next_world.get_or_insert_with(|| {
            let table = self.report.path(&["_styk", "blockWorlds"]).and_then(Value::as_obj);
            let largest = table.into_iter().flat_map(|table| table.keys()).filter_map(|id| id.strip_prefix("world-").and_then(|n| n.parse::<u64>().ok())).max().unwrap_or(0);
            largest + 1
        });
        forks.next_world = Some(next + 1);
        format!("world-{next}")
    }

    /// A copy of `definition` as the figure type `type_id`, owning content of its own where the definition owns some: a drawing cel
    /// gets a cel identity of its own (and, copied within this document, a fork whose pixels the interface copies); a block carrier gets a
    /// world of its own, a copy of the world it named (`world` finds it by id) that shares every chunk until an edit, on the layer
    /// `layer` when given. Any other definition is copied with its new type alone. A carrier whose world cannot be found is refused.
    pub(crate) fn fork_content(&mut self, definition: &Value, type_id: f64, foreign: bool, layer: Option<&str>, world: &dyn Fn(&str) -> Option<Value>, forks: &mut Forks) -> Result<Value, EditError> {
        let mut copy = definition.as_obj().cloned().unwrap_or_default();
        copy.set("figure_type_id", Value::Num(type_id));
        if is_cel(definition) {
            let cel = format!("cel-{}", self.draw_uuid()?);
            let mut styk = copy.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
            let mut drawing = styk.get("drawing").and_then(Value::as_obj).cloned().unwrap_or_default();
            if let Some(from) = drawing.get("celId").and_then(Value::as_str).filter(|_| !foreign) {
                forks.cels.push((from.to_string(), cel.clone()));
            }
            drawing.set("celId", Value::str(&cel));
            styk.set("drawing", Value::object(drawing));
            copy.set("_styk", Value::object(styk));
        } else if let Some(from) = carrier_world(definition) {
            let mut record = world(from).and_then(|record| record.as_obj().cloned()).ok_or_else(|| EditError::Invalid("errors.blocks.aBlockKeyNamesAMissingWorld".into()))?;
            if let Some(layer) = layer {
                record.set("layer", Value::str(layer));
            }
            let id = self.next_world_id(forks);
            forks.worlds.push((id.clone(), Value::object(record)));
            let mut styk = copy.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
            let mut blocks = styk.get("blocks").and_then(Value::as_obj).cloned().unwrap_or_default();
            blocks.set("world", Value::str(&id));
            styk.set("blocks", Value::object(blocks));
            copy.set("_styk", Value::object(styk));
        }
        Ok(Value::object(copy))
    }

    /// The document's worlds table (`_styk.blockWorlds`), shared: what a fork looks the worlds it copies up in.
    pub(crate) fn worlds_table(&self) -> Option<Value> {
        self.report.path(&["_styk", "blockWorlds"]).cloned()
    }

    /// The kind of the user layer `id`.
    pub(crate) fn layer_kind(&self, id: &str) -> LayerKind {
        layer_kind(self.report.path(&["_styk", "layers"]), id)
    }

    /// What a figure inserted on the active layer would be refused for: a drawing layer holds only drawing cels and a block layer only
    /// its blocks.
    pub(crate) fn refuse_on_content_layer(&self) -> Result<(), EditError> {
        match self.layer_kind(&self.active_layer()) {
            LayerKind::Figures => Ok(()),
            LayerKind::Drawing => Err(EditError::Invalid("errors.editorLayerSheet.drawingLayersAcceptOneDrawingCelAtA".into())),
            LayerKind::Blocks => Err(EditError::Invalid("errors.blocks.blockLayersHoldOnlyBlocks".into())),
        }
    }
}

/// `{...object, [key]: value}`.
pub(crate) fn with_field(object: &Value, key: &str, value: Value) -> Value {
    let mut record = object.as_obj().cloned().unwrap_or_else(Obj::new);
    record.set(key, value);
    Value::object(record)
}
