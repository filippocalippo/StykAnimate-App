//! Building the output document: objects whose keys come out in the order the JavaScript wrote them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use styk_doc::{Obj, Shape, Value};

thread_local! {
    /// The shapes of the objects built so far, by their keys: a document repeats a few dozen key lists millions of times.
    static SHAPES: RefCell<HashMap<Vec<&'static str>, Arc<Shape>>> = RefCell::new(HashMap::new());
}

/// An object with these keys in this order. None of the keys may look like an array index (they would sort first in
/// JavaScript); [`obj_indexed`] takes those.
pub(crate) fn obj(entries: &[(&'static str, Value)]) -> Value {
    let keys: Vec<&'static str> = entries.iter().map(|(key, _)| *key).collect();
    let shape = SHAPES.with(|shapes| {
        let mut shapes = shapes.borrow_mut();
        if let Some(shape) = shapes.get(&keys) {
            return shape.clone();
        }
        let shape = Shape::new(keys.iter().map(|key| Arc::from(*key)).collect::<Vec<Arc<str>>>());
        shapes.insert(keys, shape.clone());
        shape
    });
    Value::object(Obj::from_shape(shape, entries.iter().map(|(_, value)| value.clone()).collect()))
}

/// An object built as `object[key] = value` builds it, in turn: integer keys first, ascending.
pub(crate) fn obj_indexed(entries: impl IntoIterator<Item = (String, Value)>) -> Value {
    let mut object = Obj::new();
    object.set_all(entries);
    Value::object(object)
}

/// An object from entries some of which may be absent (`undefined` properties `JSON.stringify` leaves out).
pub(crate) fn obj_some(entries: &[(&'static str, Option<Value>)]) -> Value {
    let present: Vec<(&'static str, Value)> = entries.iter().filter_map(|(key, value)| value.clone().map(|value| (*key, value))).collect();
    obj(&present)
}

pub(crate) fn num(value: f64) -> Value {
    Value::Num(value)
}

pub(crate) fn text(value: &str) -> Value {
    Value::str(value)
}

pub(crate) fn arr(items: Vec<Value>) -> Value {
    Value::array(items)
}

/// `[]` or a packed list of numbers.
pub(crate) fn nums(values: &[f64]) -> Value {
    Value::nums(values)
}

/// A copy of `object` with `key` set (as an assignment does: an existing key keeps its place).
pub(crate) fn with(object: &Value, key: &str, value: Value) -> Value {
    let mut copy = object.as_obj().cloned().unwrap_or_default();
    copy.set(key, value);
    Value::object(copy)
}
