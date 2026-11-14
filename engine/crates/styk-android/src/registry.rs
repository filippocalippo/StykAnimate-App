//! The objects Kotlin holds, by number.
//!
//! Kotlin never holds a pointer: it holds a number (a `long`) that names an object here. Numbers count up from 1 and are
//! never reused, so a closed object's number, or one Kotlin made up, answers "closed" instead of reaching freed memory; and
//! every call takes its own reference, so an object closed on one thread while another thread is inside a call on it is
//! freed when that call returns, never under it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::failure::Failure;

pub struct Registry<T> {
    what: &'static str,
    next: AtomicU64,
    objects: Mutex<HashMap<u64, Arc<T>>>,
}

impl<T> Registry<T> {
    /// A registry of objects called `what` in messages ("document", "stage").
    pub fn new(what: &'static str) -> Registry<T> {
        Registry { what, next: AtomicU64::new(1), objects: Mutex::new(HashMap::new()) }
    }

    /// Keeps `object` and returns its number (never 0).
    pub fn insert(&self, object: T) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.objects.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Arc::new(object));
        id
    }

    /// The object `id` names.
    pub fn get(&self, id: u64) -> Result<Arc<T>, Failure> {
        self.objects.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned().ok_or_else(|| Failure::Error(format!("this {} is closed", self.what)))
    }

    /// Lets go of the object `id` names: it is freed once no call holds it. `None` if it was closed already.
    pub fn remove(&self, id: u64) -> Option<Arc<T>> {
        self.objects.lock().unwrap_or_else(|e| e.into_inner()).remove(&id)
    }

    /// How many objects are open.
    pub fn len(&self) -> usize {
        self.objects.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_name_one_object_each_and_are_never_reused() {
        let registry = Registry::new("document");
        let a = registry.insert("a");
        let b = registry.insert("b");
        assert!(a != 0 && b != 0 && a != b);
        assert_eq!(*registry.get(a).unwrap(), "a");
        assert!(registry.remove(a).is_some());
        assert_eq!(registry.get(a).unwrap_err(), Failure::Error("this document is closed".into()));
        assert!(registry.remove(a).is_none(), "closing twice is harmless");
        let c = registry.insert("c");
        assert!(c != a, "a closed number is not given again");
        assert_eq!(registry.get(0).unwrap_err().message(), "this document is closed");
        assert_eq!(registry.len(), 2);
    }

    #[test]
    fn an_object_closed_during_a_call_lives_until_the_call_ends() {
        let registry = Registry::new("stage");
        let id = registry.insert(vec![1, 2, 3]);
        let held = registry.get(id).unwrap();
        let removed = registry.remove(id).unwrap();
        drop(removed);
        assert_eq!(*held, vec![1, 2, 3], "the call's own reference keeps it");
        assert_eq!(Arc::strong_count(&held), 1);
        assert!(registry.is_empty());
    }
}
