//! Worlds as the document stores them, changed by an edit: what an edit of a world writes into its record (sharing every chunk the
//! edit did not change, and giving a chunk the edit made one array however many worlds take it), the history entry that holds the
//! records before and after (`CommandKind::BlockWorlds`), what that entry weighs, and the document's limit on distinct chunks.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use styk_blocks::{Chunk, ChunkKey, Edit, World};
use styk_doc::{Nums, Obj, Value};

use crate::history::{Command, CommandKind, Direction};
use crate::{EditError, Editor};

/// The arrays a commit made for the chunks its edits produced, by the chunk's address: a chunk carried into several keys is one
/// array in every world that takes it, as it is one chunk. The chunks are held so that no address is reused while it is.
#[derive(Default)]
pub(crate) struct Made {
    arrays: HashMap<usize, (Arc<Chunk>, Value)>,
}

impl Made {
    fn array(&mut self, chunk: &Arc<Chunk>) -> Value {
        let at = Arc::as_ptr(chunk) as usize;
        self.arrays.entry(at).or_insert_with(|| (chunk.clone(), chunk_array(chunk))).1.clone()
    }
}

/// A chunk's 4,096 cells as the document stores them: a packed array of numbers, row-major.
pub(crate) fn chunk_array(chunk: &Chunk) -> Value {
    Value::Nums(Arc::new(Nums::F32(chunk.cells().iter().map(|&value| value as f32).collect())))
}

/// The address of a stored chunk's array, which tells chunks apart as the store shares them.
pub(crate) fn array_address(chunk: &Value) -> Option<usize> {
    match chunk {
        Value::Nums(numbers) => Some(Arc::as_ptr(numbers) as usize),
        Value::Arr(items) => Some(Arc::as_ptr(items) as usize),
        _ => None,
    }
}

fn damaged() -> EditError {
    EditError::Invalid("errors.blocks.invalidBlockWorld".into())
}

/// The record `record` with `edit` written into it: `at` and `cells` in the stored order, each chunk the edit did not touch the very
/// array it was, each chunk it made the array `made` gives it, a chunk it emptied gone; `at` itself kept when no chunk came or went.
/// Every other field of the record is kept.
pub(crate) fn written(record: &Value, edit: &Edit, made: &mut Made) -> Result<Value, EditError> {
    let at = match record.get("at") {
        Some(at) => at.numbers().ok_or_else(damaged)?,
        None => Vec::new(),
    };
    let keys = styk_blocks::stored_keys(at).map_err(|_| damaged())?;
    let cells: Vec<Value> = record.get("cells").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
    if cells.len() != keys.len() {
        return Err(damaged());
    }
    let mut out_keys: Vec<ChunkKey> = Vec::with_capacity(keys.len() + edit.changes.len());
    let mut out_cells: Vec<Value> = Vec::with_capacity(keys.len() + edit.changes.len());
    let (mut old, mut changes) = (keys.iter().zip(cells).peekable(), edit.changes.iter().peekable());
    loop {
        let take_old = match (old.peek(), changes.peek()) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some((key, _)), Some(change)) => **key < change.key,
        };
        if take_old {
            let (key, array) = old.next().expect("peeked");
            out_keys.push(*key);
            out_cells.push(array);
            continue;
        }
        let change = changes.next().expect("peeked");
        // The chunk the record held at this key, if any, is the one the change replaces.
        if old.peek().is_some_and(|(key, _)| **key == change.key) {
            old.next();
        }
        if let Some(after) = &change.after {
            out_keys.push(change.key);
            out_cells.push(made.array(after));
        }
    }
    let mut next = record.as_obj().cloned().unwrap_or_default();
    if out_keys != keys {
        let at: Vec<f64> = out_keys.iter().flat_map(|key| [key.cx as f64, key.cy as f64]).collect();
        next.set("at", if at.is_empty() { Value::array(Vec::new()) } else { Value::nums(&at) });
    }
    next.set("cells", Value::array(out_cells));
    Ok(Value::object(next))
}

/// The chunks the worlds of `table` list, a chunk several worlds share counted in each: never fewer than [`distinct_chunks`].
fn listed_chunks(table: &Obj) -> usize {
    table.iter().map(|(_, record)| record.get("cells").and_then(Value::array_len).unwrap_or(0)).sum()
}

/// The chunks of the document's worlds `table`, counted once each by the array that holds them, as the load counts them.
fn distinct_chunks(table: &Obj) -> usize {
    let mut seen: HashSet<usize> = HashSet::new();
    for (_, record) in table.iter() {
        for chunk in record.get("cells").and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default() {
            if let Some(at) = array_address(&chunk) {
                seen.insert(at);
            }
        }
    }
    seen.len()
}

/// The worlds an entry changed, each by id with its record before and after the change.
pub type WorldRecords = Arc<Vec<(String, Value, Value)>>;

impl Editor {
    /// The record of world `id`.
    pub(crate) fn world_record(&self, id: &str) -> Option<Value> {
        self.report.path(&["_styk", "blockWorlds", id]).cloned()
    }

    /// Writes the edits `changes` made of worlds (each by id, an edit of the world its record holds now) into their records, as one
    /// entry labelled `label`. Refused, nothing changed, when the document would hold more distinct chunks than it may (a file of it
    /// would not open). Whether anything changed.
    pub(crate) fn write_worlds(&mut self, label: &str, changes: Vec<(String, Edit)>) -> Result<bool, EditError> {
        let mut made = Made::default();
        let mut worlds = Vec::with_capacity(changes.len());
        for (id, edit) in changes.into_iter().filter(|(_, edit)| !edit.is_empty()) {
            let before = self.world_record(&id).ok_or_else(|| EditError::Invalid("errors.blocks.aBlockKeyNamesAMissingWorld".into()))?;
            let after = written(&before, &edit, &mut made)?;
            worlds.push((id, before, after));
        }
        if worlds.is_empty() {
            return Ok(false);
        }
        let mut table = self.report.path(&["_styk", "blockWorlds"]).and_then(Value::as_obj).cloned().unwrap_or_default();
        for (id, _, after) in &worlds {
            table.set(id, after.clone());
        }
        // Counted by array only where the worlds list more chunks than the document may hold: keys share most of theirs.
        if listed_chunks(&table) > crate::load::MAX_BLOCK_CHUNKS && distinct_chunks(&table) > crate::load::MAX_BLOCK_CHUNKS {
            return Err(EditError::Invalid("errors.blocks.tooManyBlockChunks".into()));
        }
        let worlds: WorldRecords = Arc::new(worlds);
        set_worlds(self, &worlds, Direction::After);
        let selection = self.selection_state();
        self.record(Command {
            kind: CommandKind::BlockWorlds { worlds },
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
        Ok(true)
    }
}

/// Puts each world of `worlds` as it was before or after its entry.
fn set_worlds(editor: &mut Editor, worlds: &WorldRecords, direction: Direction) {
    let Some(table) = editor.worlds_mut() else { return };
    for (id, before, after) in worlds.iter() {
        table.set(id, if direction == Direction::Before { before.clone() } else { after.clone() });
    }
}

/// Undoes or redoes a `BlockWorlds` entry.
pub(crate) fn apply_worlds(editor: &mut Editor, command: &Command, direction: Direction) -> Result<(), EditError> {
    let CommandKind::BlockWorlds { worlds } = &command.kind else { return Ok(()) };
    set_worlds(editor, worlds, direction);
    let (selection, revision) = match direction {
        Direction::Before => (&command.before_selection, command.before_revision),
        Direction::After => (&command.after_selection, command.after_revision),
    };
    editor.restore_selection(selection)?;
    editor.revision = revision;
    editor.emit("history", vec![("label", Value::str(&command.label)), ("blocks", Value::Bool(true))]);
    Ok(())
}

/// What a `BlockWorlds` entry costs the history: the arrays of the chunks it changed, before and after, each once however many
/// worlds share it (an unchanged chunk is the document's, not the entry's), the `at` arrays that changed, and the records' other fields.
pub(crate) fn worlds_weight(worlds: &WorldRecords, check: &mut impl FnMut() -> Result<(), EditError>) -> Result<f64, EditError> {
    let mut counted: HashSet<usize> = HashSet::new();
    let mut bytes = 256.0;
    // Borrowed, not copied: a commit carried into nineteen keys reads every chunk of twenty worlds.
    fn arrays(record: &Value) -> &[Value] { record.get("cells").and_then(Value::as_arr).unwrap_or(&[]) }
    let heap = |array: &Value| match array {
        Value::Nums(numbers) => numbers.heap_bytes() as f64,
        Value::Arr(items) => (items.len() * std::mem::size_of::<Value>()) as f64,
        _ => 0.0,
    };
    for (id, before, after) in worlds.iter() {
        check()?;
        let (old, new) = (arrays(before), arrays(after));
        for (side, other) in [(&old, &new), (&new, &old)] {
            for array in not_held(side, other) {
                if let Some(at) = array_address(array)
                    && counted.insert(at)
                {
                    bytes += heap(array);
                }
            }
        }
        for record in [before, after] {
            if let Some(at) = record.get("at") {
                bytes += heap(at);
            }
        }
        bytes += 2.0 * (id.len() as f64 + 64.0);
    }
    Ok(bytes)
}

/// The arrays of `side` that `other` does not hold, by address, as an entry weighs them. Compared place by place first: an edit keeps
/// every array it did not touch where it was (`written`), so only the places that differ are looked for in the whole of `other` (by a
/// set when many differ, a whole layer replaced). A commit carried into nineteen keys changes a chunk or two of each.
fn not_held<'a>(side: &'a [Value], other: &[Value]) -> Vec<&'a Value> {
    let differ: Vec<&Value> = side.iter().enumerate().filter(|(at, array)| other.get(*at).and_then(array_address) != array_address(array)).map(|(_, array)| array).collect();
    if differ.len() <= 16 {
        return differ.into_iter().filter(|array| { let at = array_address(array); !other.iter().any(|held| array_address(held) == at) }).collect();
    }
    let held: HashSet<usize> = other.iter().filter_map(array_address).collect();
    differ.into_iter().filter(|array| !array_address(array).is_some_and(|at| held.contains(&at))).collect()
}

/// The cells `world` holds of the stored record `record`, read anew (a world the document's typed views have not read yet).
pub(crate) fn read_record(record: &Value) -> Result<World, EditError> {
    let at = record.get("at").and_then(Value::numbers).unwrap_or_default();
    let cells: Vec<Value> = record.get("cells").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
    let lists: Vec<Vec<f64>> = cells.iter().map(|chunk| chunk.numbers().ok_or_else(damaged)).collect::<Result<_, _>>()?;
    World::from_stored(at, lists, styk_blocks::MAX_VALUE).map_err(|_| damaged())
}
