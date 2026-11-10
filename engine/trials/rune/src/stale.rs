//! `STYK_STALE_CHECK=<file>`: a measurement that the view never shows something late. The view then runs on every
//! frame, and each frame whose elements (their keys, roles, words and resting rectangles) differ from the frame before
//! is written as one JSON line with `would`: whether `poll` would have run the view on that frame. A line with
//! `"would":false` on a frame that Rune's own log (`RUNE_FRAME_LOG`, its `why`) does not mark `input` is a change the
//! normal app would have shown late: something `State::changed` or a part's `poll` misses. `k` counts `poll`'s turns
//! from the first, as Rune's log counts frames. What follows the playhead live (`timeline::Follow`) moves without the
//! view by design and is left out. Nothing is measured without the variable. docs/native/performance.md.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Write;

struct Check {
    out: std::io::BufWriter<std::fs::File>,
    turn: u64,
    would: bool,
    last: HashMap<String, u64>,
}

thread_local! {
    static CHECK: RefCell<Option<Check>> = RefCell::new(std::env::var_os("STYK_STALE_CHECK").and_then(|path| {
        let file = std::fs::File::create(path).ok()?;
        Some(Check { out: std::io::BufWriter::new(file), turn: 0, would: false, last: HashMap::new() })
    }));
}

/// The elements that follow the playhead live: placed by the view, moved by a live value between its runs.
const FOLLOW: [&str; 7] = ["playhead-line", "playhead-tab", "playhead-audio", "card-playhead", "onion-range", "follow-cell", "timeline-readout"];

/// What `poll` returns: `would` normally, true on every turn while checking (recording `would`).
pub fn poll(would: bool) -> bool {
    CHECK.with_borrow_mut(|check| match check {
        Some(check) => {
            check.would = would;
            check.turn += 1;
            true
        }
        None => would,
    })
}

/// The frame is about to be drawn: its elements are compared with the last frame's.
pub fn frame<S>(rt: &rune::Runtime<S>) {
    CHECK.with_borrow_mut(|check| {
        let Some(check) = check else { return };
        let mut now = HashMap::new();
        for element in rt.elements() {
            if element.exiting || FOLLOW.iter().any(|key| element.path.contains(key) || element.key.as_deref() == Some(*key)) {
                continue;
            }
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (element.key.as_deref(), element.role, element.text.as_deref(), element.label.as_deref()).hash(&mut hasher);
            element.target.map(|v| (v * 2.0).round() as i64).hash(&mut hasher);
            now.insert(element.path.clone(), hasher.finish());
        }
        let mut diff: Vec<&str> = now.iter().filter(|(path, hash)| check.last.get(*path) != Some(*hash)).map(|(path, _)| path.as_str()).collect();
        diff.extend(check.last.keys().filter(|path| !now.contains_key(*path)).map(String::as_str));
        if !diff.is_empty() && !check.last.is_empty() {
            diff.sort_unstable();
            let shown: Vec<String> = diff.iter().take(6).map(|path| format!("{path:?}")).collect();
            let _ = writeln!(check.out, "{{\"k\":{},\"would\":{},\"count\":{},\"diff\":[{}]}}", check.turn.saturating_sub(1), check.would, diff.len(), shown.join(","));
            let _ = check.out.flush();
        }
        check.last = now;
    });
}
