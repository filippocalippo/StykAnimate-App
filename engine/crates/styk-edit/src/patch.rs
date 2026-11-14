//! Document patches: what a call changed in the report, as a short list of operations
//! the JavaScript read view applies (D19, docs/engine/editing.md "Phase 3").
//!
//! The store is copy-on-write: a call replaces the containers on the paths to what it
//! changed and shares everything else. [`diff`] therefore walks only into nodes that
//! differ by identity, and its cost follows the size of the change, not of the document.
//!
//! Operations (JSON objects), applied in order with JavaScript's own assignment rules
//! (integer-like keys first, the rest in insertion order: the store keeps the same order):
//!
//! - `{"p": path, "v": value}`: set the value at `path` (a new key is appended);
//! - `{"p": path, "x": 1}`: delete the key at `path`;
//! - `{"p": path, "a": [ref, …]}`: rebuild the array at `path`; a ref is the index of an
//!   element of the array before (kept as it was) or `{"v": value}`;
//! - `{"p": path, "o": [[key], [key, value], …]}`: rebuild the object at `path` in this
//!   key order; `[key]` keeps the value the key had before.
//!
//! A path is a list of object keys (strings) and array indices (numbers). The root is
//! never replaced: an empty path only appears in an `o` operation.

use std::collections::HashMap;
use std::sync::Arc;

use styk_doc::{Obj, Shape, Value};

/// The operations that turn `before` into `after` (both report roots).
pub fn diff(before: &Value, after: &Value) -> Value {
    let mut ops = Vec::new();
    let mut path = Vec::new();
    walk(before, after, &mut path, &mut ops);
    Value::array(ops)
}

/// The tables the read view fetches the records of when something reads them (src/lazy-table.mjs). The array tables are named by their key
/// in the report (`keyframes`, `figure_types`: their records are told by index); the tables of records by key are named by their path with
/// dots, and listed here with the path. The block worlds (`_styk.blockWorlds`) are one the interface never reads: a patch names the worlds a
/// call added or changed and never carries their cells.
const KEYED: [(&str, [&str; 2]); 2] = [("_styk.frameSources", ["_styk", "frameSources"]), ("_styk.blockWorlds", ["_styk", "blockWorlds"])];

/// The records of its lazy tables the read view holds, as the call's view names them (`lazy`). A table that is not named is held whole.
#[derive(Default)]
pub struct Known {
    arrays: HashMap<String, std::collections::HashSet<usize>>,
    keyed: HashMap<String, std::collections::HashSet<String>>,
}

impl Known {
    /// A view that holds the records at `indices` of the array table `table`.
    pub fn with_array(mut self, table: &str, indices: &[usize]) -> Known {
        self.arrays.insert(table.to_string(), indices.iter().copied().collect());
        self
    }

    /// A view that holds the records under `keys` of the table `table` of records by key.
    pub fn with_keyed(mut self, table: &str, keys: &[&str]) -> Known {
        self.keyed.insert(table.to_string(), keys.iter().map(|key| key.to_string()).collect());
        self
    }
}

/// The records the read view has fetched, from the view of a call (`{"lazy": {"keyframes": [3, 4], "_styk.frameSources": ["frame-9"]}}`), or
/// `None` when it holds no lazy table.
pub fn known(view: &Value) -> Option<Known> {
    let lazy = view.get("lazy")?.as_obj()?;
    let mut known = Known::default();
    for (table, held) in lazy.iter() {
        let items: Vec<Value> = held.elements().map(|list| list.iter().collect()).unwrap_or_default();
        if KEYED.iter().any(|(name, _)| *name == &**table) {
            known.keyed.insert(table.to_string(), items.iter().filter_map(|key| key.as_str().map(str::to_string)).collect());
        } else {
            known.arrays.insert(table.to_string(), items.iter().filter_map(Value::as_f64).map(|index| index as usize).collect());
        }
    }
    Some(known)
}

fn path_of(op: &Value) -> Option<Vec<Value>> {
    Some(op.get("p")?.elements()?.iter().collect())
}

/// `ops` as a view that fetches the records of its tables on demand receives them: a change inside a record the view has not fetched comes
/// as the record whole (`collapse_unfetched`), and the records of a table of records by key come as keys alone (`unfetch_entries`).
pub fn for_lazy(ops: Value, after: &Value, known: &Known) -> Value {
    unfetch_entries(collapse_unfetched(ops, after, known), known)
}

/// `ops` with every change inside a record of a lazy table that the view has not fetched replaced by the record whole, taken from
/// `after`: the view cannot apply a change to a record it does not hold, and the record it fetches later is the session's. A
/// change inside a record the view holds, and the rebuilds of the table itself, are kept as they are.
pub fn collapse_unfetched(ops: Value, after: &Value, known: &Known) -> Value {
    let Some(list) = ops.as_arr() else { return ops };
    // The path of the record a change enters without the view holding it.
    let enters_unfetched = |op: &Value| -> Option<Vec<Value>> {
        let path = path_of(op)?;
        if let (Some(Value::Str(table)), Some(Value::Num(index))) = (path.first(), path.get(1)) {
            if path.len() >= 3 && known.arrays.get(&**table).is_some_and(|held| !held.contains(&(*index as usize))) { return Some(path[..2].to_vec()); }
        }
        for (name, table) in KEYED {
            let Some(held) = known.keyed.get(name) else { continue };
            let at = table.len();
            if path.len() >= at + 2 && path.iter().zip(table).all(|(step, key)| matches!(step, Value::Str(text) if &**text == key)) {
                if let Value::Str(key) = &path[at] {
                    if !held.contains(&**key) { return Some(path[..=at].to_vec()); }
                }
            }
        }
        None
    };
    if !list.iter().any(|op| enters_unfetched(op).is_some()) { return ops; }
    let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for change in list.iter() {
        let Some(record_path) = enters_unfetched(change) else { out.push(change.clone()); continue };
        if !done.insert(styk_doc::json::to_string(&Value::array(record_path.clone()))) { continue; }
        let mut node: Option<Value> = Some(after.clone());
        for step in &record_path {
            node = match (step, node) {
                (Value::Str(key), Some(value)) => value.get(key).cloned(),
                (Value::Num(index), Some(value)) => value.item(*index as usize),
                _ => None,
            };
        }
        match node {
            Some(record) => out.push(op(&record_path, "v", record)),
            None => out.push(change.clone()),
        }
    }
    Value::array(out)
}

/// What a table knows of a record without holding it (src/lazy-table.mjs `ROW`): a keyframe's `frame_row`, a figure type's `figure_row`.
fn row_of(table: &str, record: &Value) -> Value {
    match table {
        "keyframes" => crate::frame_row(record),
        _ => crate::figure_row(record),
    }
}

/// `ops` with the records the view does not hold left out of the operations that set them. A record of an array table (`keyframes`,
/// `figure_types`) set at an index, or met in a rebuild of the table, comes as its row (`{p, lz: row}`, `{lz: row}` among the refs): the
/// view keeps the place and fetches the record when something reads it. For a table of records by key (`_styk.frameSources`), the table set, rebuilt
/// or given an entry, `lz`, names the keys the view then holds unfetched (`{p, lz: [key, …]}` for the table, `{p, lz: 1}` for an entry;
/// `[key, null, 1]` for an entry of a rebuilt table). A change inside a record the view holds is left as it is.
pub fn unfetch_entries(ops: Value, known: &Known) -> Value {
    let Some(list) = ops.as_arr() else { return ops };
    let mut changed = false;
    let rewritten: Vec<Value> = list.iter().map(|change| {
        let Some(path) = path_of(change) else { return change.clone() };
        if let Some(Value::Str(table)) = path.first() && known.arrays.contains_key(&**table) {
            if path.len() == 2 && matches!(path[1], Value::Num(_)) && let Some(record) = change.get("v") {
                changed = true;
                return op(&path, "lz", row_of(table, record));
            }
            if path.len() == 1 && let Some(refs) = change.get("a").and_then(Value::elements) {
                changed = true;
                let refs = refs.iter().map(|item| match item.get("v") {
                    Some(record) => Value::object(Obj::from_shape(Shape::new(vec![Arc::from("lz")]), vec![row_of(table, record)])),
                    None => item,
                }).collect();
                return op(&path, "a", Value::array(refs));
            }
        }
        for (name, table) in KEYED {
            if !known.keyed.contains_key(name) { continue; }
            let at = table.len();
            if path.len() < at || !path.iter().zip(table).all(|(step, key)| matches!(step, Value::Str(text) if &**text == key)) { continue; }
            if path.len() == at {
                if let Some(value) = change.get("v").and_then(Value::as_obj) {
                    changed = true;
                    return op(&path, "lz", Value::array(value.keys().map(|key| Value::Str(key.clone())).collect()));
                }
                if let Some(entries) = change.get("o").and_then(Value::elements) {
                    changed = true;
                    let entries = entries.iter().map(|entry| match entry.item(0) {
                        Some(key) if entry.array_len() == Some(2) => Value::array(vec![key, Value::Null, Value::Num(1.0)]),
                        _ => entry,
                    }).collect();
                    return op(&path, "o", Value::array(entries));
                }
            } else if path.len() == at + 1 && change.get("v").is_some() {
                changed = true;
                return op(&path, "lz", Value::Num(1.0));
            }
        }
        change.clone()
    }).collect();
    if changed { Value::array(rewritten) } else { ops }
}

/// How the figure counts of the poses changed between `before` and `after`: `(uid, delta)` over the keyframes and the retained pose sources, the
/// poses that left counted down and those that joined counted up, in the order the figures are met (the poses that left first). Poses are told
/// apart by node, as the patch's array rebuilds are, and only a table that changed is looked at; a figure is found by a map, so the cost is that of
/// the poses that changed.
pub fn pose_changes(before: &Value, after: &Value) -> Vec<(u32, i64)> {
    let mut poses: Vec<(Value, i64)> = Vec::new();
    let mut at: styk_doc::fast::FastMap<usize, usize> = Default::default();
    let tables = |root: &Value| -> (Option<Value>, Option<Value>) { (root.get("keyframes").cloned(), root.path(&["_styk", "frameSources"]).cloned()) };
    let (old, new) = (tables(before), tables(after));
    let same = |a: &Option<Value>, b: &Option<Value>| match (a, b) { (Some(a), Some(b)) => a.same_node(b), (None, None) => true, _ => false };
    let mut count = |table: &Option<Value>, sign: i64| {
        let records: Vec<Value> = match table {
            Some(Value::Obj(object)) => object.values().to_vec(),
            Some(other) => other.elements().map(|items| items.iter().collect()).unwrap_or_default(),
            None => Vec::new(),
        };
        for record in records {
            if let Some(address) = node_address(&record) {
                let slot = *at.entry(address).or_insert_with(|| { poses.push((record.clone(), 0)); poses.len() - 1 });
                poses[slot].1 += sign;
            }
        }
    };
    for (a, b) in [(&old.0, &new.0), (&old.1, &new.1)] {
        if same(a, b) { continue; }
        count(a, -1);
        count(b, 1);
    }
    let mut deltas: Vec<(u32, i64)> = Vec::new();
    let mut place: styk_doc::fast::FastMap<u32, usize> = Default::default();
    for (record, net) in poses.iter().filter(|(_, net)| *net != 0) {
        let Some(objects) = record.get("objects").and_then(Value::elements) else { continue };
        for object in objects.iter() {
            let Some(uid) = crate::record::uid(&object) else { continue };
            let slot = *place.entry(uid).or_insert_with(|| { deltas.push((uid, 0)); deltas.len() - 1 });
            deltas[slot].1 += net;
        }
    }
    deltas.retain(|(_, amount)| *amount != 0);
    deltas
}

/// How many poses hold each figure, over the keyframes and the retained pose sources, for the tables as the last call left them. A call moves it by
/// the poses it changed (`pose_changes`) and says which figures began or ceased to appear in any pose: the read view keeps which figures each layer
/// holds, and needs no more. Built from the document when the tables are not those the index was left at (the first call, or a call that changed
/// the document with a view that did not ask).
#[derive(Default)]
pub struct LayerIndex {
    keyframes: Option<Value>,
    sources: Option<Value>,
    counts: styk_doc::fast::FastMap<u32, i64>,
}

impl LayerIndex {
    /// The figures that appeared in a pose and those that no longer appear in any, through the call that turned `before` into `after`.
    pub fn moved(&mut self, before: &Value, after: &Value) -> (Vec<u32>, Vec<u32>) {
        fn same(held: &Option<Value>, table: Option<&Value>) -> bool {
            match (held, table) { (Some(a), Some(b)) => a.same_node(b), (None, None) => true, _ => false }
        }
        fn sources(root: &Value) -> Option<&Value> {
            root.path(&["_styk", "frameSources"])
        }
        if !same(&self.keyframes, before.get("keyframes")) || !same(&self.sources, sources(before)) {
            self.counts.clear();
            for table in [before.get("keyframes"), sources(before)].into_iter().flatten() {
                let records: Vec<Value> = match table { Value::Obj(object) => object.values().to_vec(), other => other.elements().map(|items| items.iter().collect()).unwrap_or_default() };
                for record in records {
                    for object in record.get("objects").and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default() {
                        if let Some(uid) = crate::record::uid(&object) { *self.counts.entry(uid).or_default() += 1; }
                    }
                }
            }
        }
        let (mut appeared, mut gone) = (Vec::new(), Vec::new());
        for (uid, delta) in pose_changes(before, after) {
            let held = self.counts.entry(uid).or_default();
            let (was, now) = (*held, *held + delta);
            *held = now;
            if now <= 0 { self.counts.remove(&uid); }
            if was <= 0 && now > 0 { appeared.push(uid); } else if was > 0 && now <= 0 { gone.push(uid); }
        }
        self.keyframes = after.get("keyframes").cloned();
        self.sources = sources(after).cloned();
        (appeared, gone)
    }
}

/// `ops` as the read view receives them: the payloads they would carry (the pictures and originals a file lifts
/// out of its skeleton) are named by token (`S2P:<token>`, `styk_doc::payload`) for the view to ask for when
/// something reads them, and a string that looks like a marker is escaped (`S2E:` before it). Everything else
/// is as it was. The flag says whether any was named, for the interface to look for them.
pub fn for_view(ops: Value) -> (Value, bool) {
    let Some(list) = ops.as_arr() else { return (ops, false) };
    let mut changed = false;
    let list: Vec<Value> = list.iter().map(|op| match view_op(op) {
        Some(op) => { changed = true; op }
        None => op.clone(),
    }).collect();
    if changed { (Value::array(list), true) } else { (ops, false) }
}

fn view_op(op: &Value) -> Option<Value> {
    let object = op.as_obj()?;
    let key = object.get("p").and_then(Value::as_arr).and_then(|path| path.last()).and_then(Value::as_str).unwrap_or("");
    let mut values: Vec<Value> = object.values().to_vec();
    let mut changed = false;
    for (name, slot) in object.keys().zip(values.iter_mut()) {
        let replaced = match &**name {
            "v" => view_value(slot, key),
            // The elements of a rebuilt array: a kept index or `{v}`.
            "a" => slot.as_arr().and_then(|refs| rewrite(refs, |item| item.get("v").and_then(|value| view_value(value, "")).map(|value| keyed("v", value)))),
            // The entries of a rebuilt object: `[key]` or `[key, value]`.
            "o" => slot.as_arr().and_then(|entries| rewrite(entries, |entry| {
                let entry = entry.as_arr()?;
                let value = view_value(entry.get(1)?, entry[0].as_str()?)?;
                Some(Value::array(vec![entry[0].clone(), value]))
            })),
            _ => None,
        };
        if let Some(replaced) = replaced { *slot = replaced; changed = true; }
    }
    changed.then(|| Value::object(Obj::from_shape(object.shape().clone(), values)))
}

fn keyed(key: &str, value: Value) -> Value {
    Value::object(Obj::from_shape(Shape::new(vec![Arc::from(key)]), vec![value]))
}

/// `items` with `change` applied to each element, or `None` when it changed none.
fn rewrite(items: &[Value], change: impl Fn(&Value) -> Option<Value>) -> Option<Value> {
    let mut changed = false;
    let items: Vec<Value> = items.iter().map(|item| match change(item) {
        Some(item) => { changed = true; item }
        None => item.clone(),
    }).collect();
    changed.then(|| Value::array(items))
}

/// `value` held under `key` as the view receives it, or `None` when that is the value itself.
fn view_value(value: &Value, key: &str) -> Option<Value> {
    match value {
        Value::Blob(blob) if styk_doc::payload::lifts(blob, key) => Some(Value::str(&format!("{}{}", styk_doc::payload::MARKER, styk_doc::payload::register(blob)))),
        Value::Str(text) if text.starts_with("S2P:") || text.starts_with("S2E:") => Some(Value::str(&format!("S2E:{text}"))),
        Value::Arr(items) => rewrite(items, |item| view_value(item, "")),
        Value::Obj(object) => {
            let mut values: Vec<Value> = object.values().to_vec();
            let mut changed = false;
            for (name, slot) in object.keys().zip(values.iter_mut()) {
                if let Some(replaced) = view_value(slot, name) { *slot = replaced; changed = true; }
            }
            changed.then(|| Value::object(Obj::from_shape(object.shape().clone(), values)))
        }
        _ => None,
    }
}

fn path_value(path: &[Value]) -> Value {
    Value::array(path.to_vec())
}

fn op(path: &[Value], key: &str, value: Value) -> Value {
    let keys: Vec<Arc<str>> = vec![Arc::from("p"), Arc::from(key)];
    Value::object(Obj::from_shape(Shape::new(keys), vec![path_value(path), value]))
}

/// Whether two leaves need no operation: the same node, or equal scalars.
fn unchanged(before: &Value, after: &Value) -> bool {
    if before.same_node(after) { return true; }
    match (before, after) {
        // Bits, not `==`: 0 and -0 print alike but are different values.
        (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
        (Value::Str(a), Value::Str(b)) => a == b,
        _ => false,
    }
}

fn walk(before: &Value, after: &Value, path: &mut Vec<Value>, ops: &mut Vec<Value>) {
    if unchanged(before, after) { return; }
    // A block world's record is named whole: the read view never reads one, and walking into it would name each of its changed chunks
    // (a world brought in changes hundreds in every key) only for `for_lazy` to turn them into the record's name.
    if path.len() == 3 && matches!((&path[0], &path[1]), (Value::Str(a), Value::Str(b)) if &**a == "_styk" && &**b == "blockWorlds") {
        ops.push(op(path, "v", after.clone()));
        return;
    }
    match (before, after) {
        (Value::Obj(old), Value::Obj(new)) => object(old, new, path, ops),
        (Value::Arr(old), Value::Arr(new)) => array(old, new, path, ops),
        _ => ops.push(op(path, "v", after.clone())),
    }
}

/// The key order `delete` of the removed keys and assignment of the new ones produces:
/// JavaScript enumerates integer-like keys first, ascending, then the others in insertion
/// order (kept keys in their old order, then the new ones).
fn assigned_order(old: &Obj, new: &Obj) -> Vec<Arc<str>> {
    let kept = old.keys().filter(|key| new.contains(key));
    let added = new.keys().filter(|key| !old.contains(key));
    let (mut integers, others): (Vec<Arc<str>>, Vec<Arc<str>>) = kept.chain(added).cloned().partition(|key| styk_doc::index_key(key).is_some());
    integers.sort_by_key(|key| styk_doc::index_key(key));
    integers.extend(others);
    integers
}

fn object(old: &Obj, new: &Obj, path: &mut Vec<Value>, ops: &mut Vec<Value>) {
    let same_keys = old.len() == new.len() && old.keys().zip(new.keys()).all(|(a, b)| a == b);
    if same_keys {
        for ((key, a), b) in old.iter().zip(new.values()) {
            if unchanged(a, b) { continue; }
            path.push(Value::Str(key.clone()));
            walk(a, b, path, ops);
            path.pop();
        }
        return;
    }
    let order = assigned_order(old, new);
    if order.len() == new.len() && order.iter().zip(new.keys()).all(|(a, b)| a == b) {
        for (key, _) in old.iter() {
            if !new.contains(key) {
                path.push(Value::Str(key.clone()));
                ops.push(op(path, "x", Value::Num(1.0)));
                path.pop();
            }
        }
        for (key, b) in new.iter() {
            path.push(Value::Str(key.clone()));
            match old.get(key) {
                Some(a) => walk(a, b, path, ops),
                None => ops.push(op(path, "v", b.clone())),
            }
            path.pop();
        }
        return;
    }
    // Another order: rebuild, keeping what did not change.
    let refs = new.iter().map(|(key, b)| match old.get(key) {
        Some(a) if a.same_node(b) => Value::array(vec![Value::Str(key.clone())]),
        _ => Value::array(vec![Value::Str(key.clone()), b.clone()]),
    }).collect();
    ops.push(op(path, "o", Value::array(refs)));
}

fn array(old: &Arc<Vec<Value>>, new: &Arc<Vec<Value>>, path: &mut Vec<Value>, ops: &mut Vec<Value>) {
    let mut positions: Option<HashMap<usize, usize>> = None;
    let positions_of = |positions: &mut Option<HashMap<usize, usize>>| -> HashMap<usize, usize> {
        positions.take().unwrap_or_else(|| {
            let mut map = HashMap::with_capacity(old.len());
            for (index, value) in old.iter().enumerate() {
                if let Some(address) = node_address(value) { map.entry(address).or_insert(index); }
            }
            map
        })
    };
    if old.len() == new.len() {
        let changed: Vec<usize> = (0..old.len()).filter(|&index| !unchanged(&old[index], &new[index])).collect();
        if changed.is_empty() { return; }
        // An element that moved (it is still in the array, elsewhere): rebuild instead of
        // comparing the elements that now share its position.
        let map = positions_of(&mut positions);
        let moved = changed.iter().any(|&index| node_address(&new[index]).is_some_and(|address| map.contains_key(&address)));
        if !moved {
            for index in changed {
                path.push(Value::Num(index as f64));
                walk(&old[index], &new[index], path, ops);
                path.pop();
            }
            return;
        }
        positions = Some(map);
    }
    // Inserted, removed or moved elements: keep every element that is still the same node.
    let positions = positions_of(&mut positions);
    let refs = new.iter().enumerate().map(|(index, value)| {
        let kept = node_address(value).and_then(|address| positions.get(&address).copied())
            .or_else(|| old.get(index).filter(|old| unchanged(old, value)).map(|_| index));
        match kept {
            Some(at) => Value::Num(at as f64),
            None => Value::object(Obj::from_shape(Shape::new(vec![Arc::from("v")]), vec![value.clone()])),
        }
    }).collect();
    ops.push(op(path, "a", Value::array(refs)));
}

/// The identity of a shared container, for finding kept elements.
fn node_address(value: &Value) -> Option<usize> {
    match value {
        Value::Arr(a) => Some(Arc::as_ptr(a) as *const () as usize),
        Value::Nums(n) => Some(Arc::as_ptr(n) as *const () as usize),
        Value::Obj(o) => Some(Arc::as_ptr(o) as *const () as usize),
        Value::Blob(b) => Some(Arc::as_ptr(b) as *const () as usize),
        _ => None,
    }
}

/// Applies `ops` to `root` copy-on-write, as the JavaScript read view does.
pub fn apply(root: &Value, ops: &Value) -> Result<Value, String> {
    let mut root = root.clone();
    for op in ops.elements().ok_or("a patch is a list")?.iter() {
        let path: Vec<Value> = op.get("p").and_then(Value::elements).ok_or("an operation without a path")?.iter().collect();
        apply_one(&mut root, &path, &op)?;
    }
    Ok(root)
}

fn apply_one(node: &mut Value, path: &[Value], op: &Value) -> Result<(), String> {
    if path.is_empty() {
        let before = node.clone();
        *node = rebuild(&before, op)?;
        return Ok(());
    }
    let last = path.len() == 1;
    match &path[0] {
        Value::Str(key) => {
            let object = node.make_obj().ok_or_else(|| format!("{key}: not an object"))?;
            if last {
                if op.get("x").is_some() { object.remove(key); return Ok(()); }
                if let Some(value) = op.get("v") { object.set(key, value.clone()); return Ok(()); }
                let before = object.get(key).cloned().ok_or_else(|| format!("{key}: nothing to rebuild"))?;
                object.set(key, rebuild(&before, op)?);
                return Ok(());
            }
            let child = object.get_mut(key).ok_or_else(|| format!("{key}: missing"))?;
            apply_one(child, &path[1..], op)
        }
        Value::Num(index) => {
            let index = *index as usize;
            // Packed number arrays are leaves: they change whole.
            let items = node.make_arr().ok_or_else(|| format!("{index}: not an array"))?;
            let child = items.get_mut(index).ok_or_else(|| format!("{index}: out of range"))?;
            if last {
                if let Some(value) = op.get("v") { *child = value.clone(); return Ok(()); }
                let before = child.clone();
                *child = rebuild(&before, op)?;
                return Ok(());
            }
            apply_one(child, &path[1..], op)
        }
        _ => Err("a path step that is neither a key nor an index".into()),
    }
}

fn rebuild(before: &Value, op: &Value) -> Result<Value, String> {
    if let Some(refs) = op.get("a") {
        let old: Vec<Value> = before.elements().ok_or("rebuilding an array that is not one")?.iter().collect();
        let items = refs.elements().ok_or("array refs")?.iter().map(|item| match item.as_f64() {
            Some(at) => old.get(at as usize).cloned().ok_or_else(|| "an array ref out of range".to_string()),
            None => item.get("v").cloned().ok_or_else(|| "an array ref without a value".to_string()),
        }).collect::<Result<Vec<_>, _>>()?;
        return Ok(Value::array(items));
    }
    if let Some(refs) = op.get("o") {
        let old = before.as_obj().ok_or("rebuilding an object that is not one")?;
        let mut object = Obj::new();
        for item in refs.elements().ok_or("object refs")?.iter() {
            let key = item.item(0).and_then(|key| key.as_str().map(str::to_string)).ok_or("an object ref without a key")?;
            let value = match item.item(1) {
                Some(value) => value,
                None => old.get(&key).cloned().ok_or("an object ref to a missing key")?,
            };
            object.set(&key, value);
        }
        return Ok(Value::object(object));
    }
    Err("an operation that is neither set, delete nor rebuild".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Value { styk_doc::json::parse(text.as_bytes()).unwrap() }
    fn text(value: &Value) -> String { styk_doc::json::to_string(value) }

    fn roundtrip(before: &str, edit: impl Fn(&mut Value)) -> Value {
        let before = parse(before);
        let mut after = before.clone();
        edit(&mut after);
        let ops = diff(&before, &after);
        assert_eq!(text(&apply(&before, &ops).unwrap()), text(&after));
        ops
    }

    #[test]
    fn unchanged_documents_need_no_operation() {
        let ops = roundtrip(r#"{"a":[1,2],"b":{"c":"d"}}"#, |_| {});
        assert_eq!(text(&ops), "[]");
    }

    #[test]
    fn a_changed_leaf_is_one_set() {
        let ops = roundtrip(r#"{"a":[{"x":1},{"x":2}],"b":{"c":"d"}}"#, |doc| {
            let a = doc.make_obj().unwrap().get_mut("a").unwrap();
            a.make_arr().unwrap()[1].make_obj().unwrap().set("x", Value::Num(3.0));
        });
        assert_eq!(text(&ops), r#"[{"p":["a",1,"x"],"v":3}]"#);
    }

    #[test]
    fn added_and_removed_keys_follow_javascript_order() {
        roundtrip(r#"{"b":1,"a":2,"2":3}"#, |doc| {
            let o = doc.make_obj().unwrap();
            o.remove("b"); o.set("1", Value::Num(4.0)); o.set("z", Value::Num(5.0));
        });
    }

    #[test]
    fn inserted_elements_keep_the_others() {
        let ops = roundtrip(r#"{"k":[{"i":0},{"i":1},{"i":2}]}"#, |doc| {
            let k = doc.make_obj().unwrap().get_mut("k").unwrap().make_arr().unwrap();
            k.insert(1, parse(r#"{"i":9}"#)); k.remove(3);
        });
        assert_eq!(text(&ops), r#"[{"p":["k"],"a":[0,{"v":{"i":9}},1]}]"#);
    }

    #[test]
    fn reordered_keys_rebuild_the_object() {
        roundtrip(r#"{"o":{"a":1,"b":{"deep":true},"c":3}}"#, |doc| {
            let o = doc.make_obj().unwrap().get_mut("o").unwrap();
            let old = o.as_obj().unwrap().clone();
            let mut rebuilt = Obj::new();
            for key in ["c", "b", "a"] { rebuilt.set(key, old.get(key).unwrap().clone()); }
            *o = Value::object(rebuilt);
        });
    }

    fn edit_records(before: &Value, changes: &[(usize, &str, f64)]) -> Value {
        let mut after = before.clone();
        let table = after.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap();
        for (index, key, value) in changes { table[*index].make_obj().unwrap().set(key, Value::Num(*value)); }
        after
    }

    #[test]
    fn a_change_inside_a_record_the_view_lacks_comes_as_the_record_whole() {
        let before = parse(r#"{"keyframes":[{"d":1,"objects":[{"unique_id":1}]},{"d":2,"objects":[{"unique_id":2}]},{"d":3,"objects":[{"unique_id":3}]}],"x":1}"#);
        let after = edit_records(&before, &[(0, "d", 5.0), (0, "e", 6.0), (2, "d", 7.0)]);
        let ops = diff(&before, &after);
        assert_eq!(ops.elements().unwrap().len(), 3, "{}", text(&ops));
        let known = Known::default().with_array("keyframes", &[0]);
        let collapsed = collapse_unfetched(ops.clone(), &after, &known);
        let list = text(&collapsed);
        assert!(list.contains(r#"{"p":["keyframes",0,"d"],"v":5}"#) && list.contains(r#"{"p":["keyframes",0,"e"],"v":6}"#), "the record the view holds keeps its changes: {list}");
        assert!(list.contains(r#"{"p":["keyframes",2],"v":{"d":7,"objects":[{"unique_id":3}]}}"#), "the record it lacks comes whole: {list}");
        assert!(!list.contains(r#"["keyframes",2,"d"]"#));
        // Whatever the view holds, the patch still turns the document before into the one after.
        assert_eq!(text(&apply(&before, &collapsed).unwrap()), text(&after));
        // A view that holds nothing of the table gets every changed record whole, once each.
        let none = Known::default().with_array("keyframes", &[]);
        assert_eq!(collapse_unfetched(ops.clone(), &after, &none).elements().unwrap().len(), 2);
        // A table the view holds whole, and a rebuild of the table, are left alone.
        let other = Known::default().with_array("other", &[]);
        assert_eq!(text(&collapse_unfetched(ops.clone(), &after, &other)), text(&ops));
    }

    #[test]
    fn the_figures_poses_gained_and_lost_are_counted_over_keyframes_and_sources() {
        let before = parse(r#"{"keyframes":[{"objects":[{"unique_id":1},{"unique_id":2}]},{"objects":[{"unique_id":1}]}],"_styk":{"frameSources":{"a":{"objects":[{"unique_id":2}]}}}}"#);
        let mut after = before.clone();
        {
            let root = after.make_obj().unwrap();
            let keyframes = root.get_mut("keyframes").unwrap().make_arr().unwrap();
            // The second pose loses figure 1 and gains figure 3; a new pose holds figures 1 and 3.
            keyframes[1] = parse(r#"{"objects":[{"unique_id":3}]}"#);
            keyframes.push(parse(r#"{"objects":[{"unique_id":1},{"unique_id":3}]}"#));
            let sources = root.get_mut("_styk").unwrap().make_obj().unwrap().get_mut("frameSources").unwrap().make_obj().unwrap();
            sources.remove("a");
        }
        let changes = pose_changes(&before, &after);
        // Left: pose 1 (figure 1) and the source (figure 2); joined: figure 3, then the new pose (figures 1 and 3).
        assert_eq!(changes, vec![(3, 2), (2, -1)], "figure 1 lost one pose and gained one");
        assert!(pose_changes(&before, &before).is_empty());
    }

    #[test]
    fn the_records_of_a_table_by_key_come_as_keys_alone() {
        let before = parse(r#"{"_styk":{"frameSources":{"a":{"d":1},"b":{"d":2}}}}"#);
        let held = Known::default().with_keyed("_styk.frameSources", &["a"]);
        let for_view = |after: &Value| text(&for_lazy(diff(&before, after), after, &held));
        // A source the view lacks, changed inside: the entry is the view's to fetch again.
        let mut after = before.clone();
        after.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().get_mut("frameSources").unwrap().make_obj().unwrap().get_mut("b").unwrap().make_obj().unwrap().set("d", Value::Num(3.0));
        assert_eq!(for_view(&after), r#"[{"p":["_styk","frameSources","b"],"lz":1}]"#);
        // A source it holds, changed inside, keeps the change.
        let mut after = before.clone();
        after.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().get_mut("frameSources").unwrap().make_obj().unwrap().get_mut("a").unwrap().make_obj().unwrap().set("d", Value::Num(9.0));
        assert_eq!(for_view(&after), r#"[{"p":["_styk","frameSources","a","d"],"v":9}]"#);
        // The table set whole names its keys.
        let bare = parse(r#"{"_styk":{}}"#);
        let mut after = bare.clone();
        after.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().set("frameSources", parse(r#"{"x":{"d":1},"y":{"d":2}}"#));
        assert_eq!(text(&for_lazy(diff(&bare, &after), &after, &held)), r#"[{"p":["_styk","frameSources"],"lz":["x","y"]}]"#);
        // A new source is a key.
        let mut after = before.clone();
        after.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().get_mut("frameSources").unwrap().make_obj().unwrap().set("c", parse(r#"{"d":5}"#));
        assert_eq!(for_view(&after), r#"[{"p":["_styk","frameSources","c"],"lz":1}]"#);
    }

    #[test]
    fn the_records_of_an_array_table_the_view_lacks_come_as_their_rows() {
        let before = parse(r#"{"keyframes":[{"_styk":{"frameId":"f0"},"d":1},{"_styk":{"frameId":"f1"},"d":2}]}"#);
        let held = Known::default().with_array("keyframes", &[0]);
        // A record the view holds changes inside; one it lacks changes: it is a row, not a record.
        let mut after = before.clone();
        {
            let table = after.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap();
            table[0].make_obj().unwrap().set("d", Value::Num(5.0));
            table[1].make_obj().unwrap().set("d", Value::Num(6.0));
        }
        assert_eq!(text(&for_lazy(diff(&before, &after), &after, &held)), r#"[{"p":["keyframes",0,"d"],"v":5},{"p":["keyframes",1],"lz":{"id":"f1","background":null,"color":null,"duration":null,"figures":0}}]"#);
        // A rebuild names the new records by their rows.
        let mut inserted = before.clone();
        inserted.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap().insert(1, parse(r#"{"_styk":{"frameId":"new"},"d":9}"#));
        assert_eq!(text(&for_lazy(diff(&before, &inserted), &inserted, &held)), r#"[{"p":["keyframes"],"a":[0,{"lz":{"id":"new","background":null,"color":null,"duration":null,"figures":0}},1]}]"#);
    }

    #[test]
    fn the_layer_index_says_which_figures_appeared_and_which_no_pose_holds_any_more() {
        let before = parse(r#"{"keyframes":[{"objects":[{"unique_id":1},{"unique_id":2}]},{"objects":[{"unique_id":1}]}],"_styk":{"frameSources":{"a":{"objects":[{"unique_id":2}]}}}}"#);
        let mut after = before.clone();
        {
            let root = after.make_obj().unwrap();
            let keyframes = root.get_mut("keyframes").unwrap().make_arr().unwrap();
            keyframes[1] = parse(r#"{"objects":[{"unique_id":3}]}"#);
            keyframes.push(parse(r#"{"objects":[{"unique_id":1},{"unique_id":3}]}"#));
            root.get_mut("_styk").unwrap().make_obj().unwrap().get_mut("frameSources").unwrap().make_obj().unwrap().remove("a");
        }
        let mut index = LayerIndex::default();
        // Figure 3 appeared; figure 2 is still in the first pose, figure 1 in two.
        assert_eq!(index.moved(&before, &after), (vec![3], vec![]));
        // The first pose goes: figure 2 is in no pose, figure 1 still in the last. The index is the one the last call left, not counted again.
        let mut last = after.clone();
        last.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap().remove(0);
        assert_eq!(index.moved(&after, &last), (vec![], vec![2]));
        // A call the index was not told of (the tables are not those it was left at) is counted from the document before it.
        assert_eq!(index.moved(&before, &before), (vec![], vec![]));
    }

    #[test]
    fn negative_zero_is_a_change() {
        let ops = roundtrip(r#"{"a":0}"#, |doc| { doc.make_obj().unwrap().set("a", Value::Num(-0.0)); });
        assert_eq!(ops.elements().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;
    use styk_doc::{Blob, payload};

    fn picture(prefix: &str) -> Value {
        Value::Blob(Arc::new(Blob { prefix: Arc::from(prefix), bytes: Arc::from(vec![5u8; 60_000]) }))
    }
    fn text(value: &Value) -> String { styk_doc::json::to_string(value) }
    fn asset(blob: Value) -> Value {
        let mut object = Obj::new();
        object.set("data_url", blob);
        object.set("label", Value::str("S2P:7"));
        Value::object(object)
    }

    #[test]
    fn a_patch_names_the_pictures_it_carries_and_the_view_can_ask_for_them() {
        let blob = picture("data:image/png;base64,");
        let ops = Value::array(vec![
            op(&[Value::str("figure_types"), Value::Num(2.0)], "v", asset(blob.clone())),
            op(&[Value::str("figure_types")], "a", Value::array(vec![Value::Num(0.0), keyed("v", asset(blob.clone()))])),
            op(&[Value::str("backgrounds"), Value::Num(0.0)], "o", Value::array(vec![Value::array(vec![Value::str("kept")]), Value::array(vec![Value::str("data_url"), blob.clone()])])),
        ]);
        let (named, any) = for_view(ops);
        assert!(any);
        let json = text(&named);
        assert_eq!(json.matches("\"S2P:").count(), 3, "{json}");
        assert!(!json.contains("BQUFBQUF"), "no picture text is in the patch");
        assert!(json.contains("\"S2E:S2P:7\""), "a label that looks like a token is escaped");
        let token: u64 = json.split("\"S2P:").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
        assert_eq!(payload::text(token).unwrap(), blob.text().unwrap());
    }

    #[test]
    fn a_patch_without_pictures_is_the_patch() {
        let ops = Value::array(vec![op(&[Value::str("a")], "v", Value::Num(1.0)), op(&[Value::str("small")], "v", picture_small())]);
        let (named, any) = for_view(ops.clone());
        assert!(!any && named.same_node(&ops));
    }

    fn picture_small() -> Value { Value::Blob(Arc::new(Blob { prefix: Arc::from("data:image/png;base64,"), bytes: Arc::from(vec![1u8; 10]) })) }
}
