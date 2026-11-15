//! The document's palette of blocks (`_styk.blockPalette`): blocks added by id (`addBlockDefinitions`) and their pictures replaced by id
//! (`replaceBlockPictures`, a change of pack), each one entry. A cell holds a block's index plus one, so a block keeps its place for
//! good: adding appends, replacing keeps the index, and nothing here removes one.

use styk_doc::{Obj, Value};

use crate::history::{Command, CommandKind, Direction};
use crate::{EditError, Editor};

fn invalid(key: &str) -> EditError {
    EditError::Invalid(key.into())
}

/// The fields a block of the palette stores, in the order it stores them.
const FIELDS: [&str; 9] = ["id", "name", "data_url", "frames", "frametime", "order", "tint", "mean", "source"];
/// What a pack decides about a block, which a change of pack replaces whole: its look (the picture, its frames, their time and order,
/// its tint, its mean colour) and where the picture came from. Never the id, the name or a field this build does not know.
const PACK_FIELDS: [&str; 7] = ["data_url", "frames", "frametime", "order", "tint", "mean", "source"];

/// Field `key` of a block the interface gives, as the palette stores it: `frames` and `frametime` 1 when not given.
fn stored_field(given: &Obj, key: &str) -> Option<Value> {
    given.get(key).cloned().or_else(|| matches!(key, "frames" | "frametime").then_some(Value::Num(1.0)))
}

/// A block as the palette stores it, from what the interface gives: the known fields ([`stored_field`]).
pub(super) fn stored_block(given: &Value) -> Result<Value, EditError> {
    let given = given.as_obj().ok_or_else(|| invalid("errors.blocks.invalidBlock"))?;
    let mut block = Obj::new();
    for key in FIELDS {
        if let Some(value) = stored_field(given, key) {
            block.set(key, value);
        }
    }
    let block = Value::object(block);
    if !crate::load::valid_block(&block) {
        return Err(invalid("errors.blocks.invalidBlock"));
    }
    Ok(block)
}

/// The blocks a call gives (`[block, …]`).
fn given_blocks(blocks: &Value) -> Result<Vec<Value>, EditError> {
    blocks.elements().map(|items| items.iter().collect()).filter(|items: &Vec<Value>| !items.is_empty()).ok_or_else(|| invalid("errors.blocks.invalidBlock"))
}

impl Editor {
    fn block_palette(&self) -> Vec<Value> {
        self.report.path(&["_styk", "blockPalette"]).and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default()
    }

    /// Puts the palette `after` in the document (none takes it away) and records the change as one entry.
    fn publish_block_palette(&mut self, before: Option<Value>, after: Value, label: &str) -> Result<(), EditError> {
        if self.drag.is_some() {
            self.commit_drag()?;
        }
        set_palette(self, Some(&after));
        let selection = self.selection_state();
        self.record(Command {
            kind: CommandKind::BlockPalette { before, after: Some(after) },
            label: label.into(),
            before_selection: selection.clone(),
            after_selection: selection,
            before_revision: 0,
            after_revision: 0,
            layer_changes: Vec::new(),
            captured_source_bytes: 0,
            layers: false,
        })?;
        self.emit("edit", vec![("label", Value::str(label)), ("blocks", Value::Bool(true))]);
        Ok(())
    }

    /// `addBlockDefinitions([{id, name, data_url, frames, frametime, order, tint, mean, source}, …])`: the blocks the palette does not
    /// have yet are added after the others, as one entry. Answers the value a cell holds for each block given, in order (a block the
    /// palette had keeps its place, and its picture: `replaceBlockPictures` changes that).
    pub(crate) fn add_block_definitions(&mut self, blocks: &Value) -> Result<Value, EditError> {
        let given = given_blocks(blocks)?;
        let before = self.report.path(&["_styk", "blockPalette"]).cloned();
        let mut palette = self.block_palette();
        let mut values = Vec::with_capacity(given.len());
        let mut added = false;
        for block in &given {
            let block = stored_block(block)?;
            let id = block.get("id").and_then(Value::as_str).unwrap_or("");
            let at = match palette.iter().position(|entry| entry.get("id").and_then(Value::as_str) == Some(id)) {
                Some(at) => at,
                None => {
                    if palette.len() >= crate::load::MAX_BLOCK_PALETTE {
                        return Err(invalid("errors.blocks.thePaletteIsFull"));
                    }
                    palette.push(block.clone());
                    added = true;
                    palette.len() - 1
                }
            };
            values.push(Value::Num((at + 1) as f64));
        }
        if added {
            self.publish_block_palette(before, Value::array(palette), "Add blocks")?;
        }
        Ok(Value::array(values))
    }

    /// `replaceBlockPictures([{id, data_url, frames, frametime, order, tint, mean, source}, …])`: what a pack decides about the blocks with
    /// these ids ([`PACK_FIELDS`]) replaced whole, as one entry (a change of pack): a field a record leaves out is one the new pack does
    /// not give (no animation order, no tint, no source) and goes, `frames` and `frametime` are 1 when not given. The id, the name and
    /// fields this build does not know stay; no cell changes. Every id must be in the palette.
    pub(crate) fn replace_block_pictures(&mut self, blocks: &Value) -> Result<bool, EditError> {
        let given = given_blocks(blocks)?;
        let before = self.report.path(&["_styk", "blockPalette"]).cloned();
        let mut palette = self.block_palette();
        for block in &given {
            let block = block.as_obj().ok_or_else(|| invalid("errors.blocks.invalidBlock"))?;
            let id = block.get("id").and_then(Value::as_str).ok_or_else(|| invalid("errors.blocks.invalidBlock"))?;
            let at = palette.iter().position(|entry| entry.get("id").and_then(Value::as_str) == Some(id)).ok_or_else(|| invalid("errors.blocks.blockNotInPalette"))?;
            let mut entry = palette[at].as_obj().cloned().unwrap_or_default();
            for key in PACK_FIELDS {
                match stored_field(block, key) {
                    Some(value) => entry.set(key, value),
                    None => {
                        entry.remove(key);
                    }
                }
            }
            let entry = Value::object(entry);
            if !crate::load::valid_block(&entry) {
                return Err(invalid("errors.blocks.invalidBlock"));
            }
            palette[at] = entry;
        }
        if before.as_ref().and_then(Value::elements).is_some_and(|old| old.len() == palette.len() && old.iter().zip(&palette).all(|(a, b)| a == *b)) {
            return Ok(false);
        }
        self.publish_block_palette(before, Value::array(palette), "Replace block pictures")?;
        Ok(true)
    }
}

/// The palette `value` in the document, or none.
fn set_palette(editor: &mut Editor, value: Option<&Value>) {
    let Some(report) = editor.report.make_obj() else { return };
    if !report.get("_styk").is_some_and(Value::is_object) {
        report.set("_styk", Value::object(Obj::new()));
    }
    let Some(styk) = report.get_mut("_styk").and_then(Value::make_obj) else { return };
    match value {
        Some(palette) => styk.set("blockPalette", palette.clone()),
        None => {
            styk.remove("blockPalette");
        }
    }
}

/// Undoes or redoes a palette entry.
pub(crate) fn apply_palette(editor: &mut Editor, command: &Command, direction: Direction) {
    let CommandKind::BlockPalette { before, after } = &command.kind else { return };
    let value = if direction == Direction::Before { before } else { after };
    set_palette(editor, value.as_ref());
    editor.revision = if direction == Direction::Before { command.before_revision } else { command.after_revision };
    editor.emit("history", vec![("label", Value::str(&command.label)), ("blocks", Value::Bool(true))]);
}

/// What a palette entry costs the history: the blocks that differ between before and after (the pictures, mostly), each once.
pub(crate) fn palette_weight(before: &Option<Value>, after: &Option<Value>, check: &mut impl FnMut() -> Result<(), EditError>) -> Result<f64, EditError> {
    let list = |value: &Option<Value>| value.as_ref().and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default();
    let (old, new) = (list(before), list(after));
    let address = |entry: &Value| entry.as_obj().map(|record| record as *const Obj as usize);
    let mut weight = 256.0;
    for (side, other) in [(&old, &new), (&new, &old)] {
        let others: std::collections::HashSet<usize> = other.iter().filter_map(address).collect();
        for entry in side {
            check()?;
            if !address(entry).is_some_and(|at| others.contains(&at)) {
                weight += (styk_doc::json::utf16_units_checked(entry, &mut *check)? * 2) as f64;
            }
        }
    }
    Ok(weight)
}
