//! What a capture shows in the profiler: each thread's spans nested for a flame view, the slowest spans, and every
//! span name's count and spread. Read from the capture's events off the interface thread, bounded by `max_spans`.
use crate::capture::Capture;
use serde_json::Value;
use std::collections::BTreeMap;

/// One span of a thread, at its depth in that thread's nesting.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub name: String,
    pub thread: u32,
    /// Microseconds on the trace clock.
    pub start: f64,
    pub duration: f64,
    pub depth: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: u32,
    pub name: String,
    /// Sorted by start; nested spans follow the span that contains them.
    pub spans: Vec<Span>,
    /// The deepest nesting.
    pub depth: u16,
}

/// A span name's count and spread, in microseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub name: String,
    pub count: usize,
    pub total: f64,
    pub mean: f64,
    pub p95: f64,
    pub max: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    /// The first and last instants of the capture, in microseconds.
    pub start: f64,
    pub end: f64,
    pub threads: Vec<Thread>,
    /// The longest spans, longest first.
    pub slowest: Vec<Span>,
    /// Every span name, by total time, largest first.
    pub named: Vec<Named>,
    /// More spans were captured than were read.
    pub truncated: bool,
}

/// Reads the capture's spans (`"ph":"X"`) and thread names (`"ph":"M"`, `thread_name`).
pub fn analyse(capture: &Capture, max_spans: usize, slowest: usize) -> Profile {
    let mut names = BTreeMap::<u32, String>::new();
    let mut by_thread = BTreeMap::<u32, Vec<Span>>::new();
    let mut profile = Profile { start: f64::INFINITY, end: f64::NEG_INFINITY, ..Profile::default() };
    let mut read = 0;
    for chunk in capture.chunks() {
        let Ok(event) = serde_json::from_slice::<Value>(chunk) else { continue };
        let thread = event.get("tid").and_then(Value::as_u64).unwrap_or(0) as u32;
        match event.get("ph").and_then(Value::as_str) {
            Some("M") if event.get("name").and_then(Value::as_str) == Some("thread_name") => {
                if let Some(name) = event.pointer("/args/name").and_then(Value::as_str) {
                    names.insert(thread, name.to_string());
                }
            }
            Some("X") => {
                if read == max_spans {
                    profile.truncated = true;
                    continue;
                }
                let (Some(start), Some(duration)) = (event.get("ts").and_then(Value::as_f64), event.get("dur").and_then(Value::as_f64)) else { continue };
                read += 1;
                profile.start = profile.start.min(start);
                profile.end = profile.end.max(start + duration);
                let name = event.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
                by_thread.entry(thread).or_default().push(Span { name, thread, start, duration, depth: 0 });
            }
            _ => {}
        }
    }
    if read == 0 {
        return Profile::default();
    }
    let mut named = BTreeMap::<String, Vec<f64>>::new();
    for (id, mut spans) in by_thread {
        // Outer spans first: the longer of two that start together contains the other.
        spans.sort_by(|a, b| a.start.total_cmp(&b.start).then(b.duration.total_cmp(&a.duration)));
        let mut open: Vec<f64> = Vec::new();
        let mut deepest = 0;
        for span in &mut spans {
            while open.last().is_some_and(|end| *end <= span.start) {
                open.pop();
            }
            span.depth = open.len().min(usize::from(u16::MAX)) as u16;
            deepest = deepest.max(span.depth);
            open.push(span.start + span.duration);
            named.entry(span.name.clone()).or_default().push(span.duration);
        }
        let name = names.get(&id).cloned().unwrap_or_else(|| format!("thread {id}"));
        profile.threads.push(Thread { id, name, spans, depth: deepest });
    }
    let mut all: Vec<&Span> = profile.threads.iter().flat_map(|t| &t.spans).collect();
    all.sort_by(|a, b| b.duration.total_cmp(&a.duration));
    profile.slowest = all.into_iter().take(slowest).cloned().collect();
    profile.named = named
        .into_iter()
        .map(|(name, mut values)| {
            values.sort_by(f64::total_cmp);
            let total: f64 = values.iter().sum();
            let count = values.len();
            Named { name, count, total, mean: total / count as f64, p95: values[((count - 1) as f64 * 0.95).round() as usize], max: values[count - 1] }
        })
        .collect();
    profile.named.sort_by(|a, b| b.total.total_cmp(&a.total));
    profile
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(events: &[&str]) -> Capture {
        let mut capture = Capture::new(64 * 1024).unwrap();
        for event in events {
            capture.push(event.as_bytes()).unwrap();
        }
        capture
    }

    #[test]
    fn spans_nest_per_thread_and_the_slowest_and_names_are_summarised() {
        let c = capture(&[
            r#"{"name":"thread_name","ph":"M","pid":1,"tid":1,"args":{"name":"interface"}}"#,
            r#"{"name":"ui.turn","ph":"X","pid":1,"tid":1,"ts":0,"dur":10}"#,
            r#"{"name":"ui.render","ph":"X","pid":1,"tid":1,"ts":2,"dur":5}"#,
            r#"{"name":"ui.encode","ph":"X","pid":1,"tid":1,"ts":3,"dur":1}"#,
            r#"{"name":"ui.turn","ph":"X","pid":1,"tid":1,"ts":16,"dur":30}"#,
            r#"{"name":"frame.build","ph":"X","pid":1,"tid":2,"ts":5,"dur":20}"#,
            r#"{"name":"stage.present","ph":"i","pid":1,"tid":1,"ts":9}"#,
        ]);
        let profile = analyse(&c, 100, 2);
        assert_eq!((profile.start, profile.end), (0.0, 46.0));
        let interface = &profile.threads[0];
        assert_eq!(interface.name, "interface");
        assert_eq!(interface.spans.iter().map(|s| (s.name.as_str(), s.depth)).collect::<Vec<_>>(), [("ui.turn", 0), ("ui.render", 1), ("ui.encode", 2), ("ui.turn", 0)]);
        assert_eq!(interface.depth, 2);
        assert_eq!(profile.threads[1].name, "thread 2");
        assert_eq!(profile.slowest.iter().map(|s| s.duration).collect::<Vec<_>>(), [30.0, 20.0]);
        let turn = profile.named.iter().find(|n| n.name == "ui.turn").unwrap();
        assert_eq!((turn.count, turn.total, turn.mean, turn.max), (2, 40.0, 20.0, 30.0));
        assert_eq!(profile.named[0].name, "ui.turn", "largest total first");
        assert!(!profile.truncated);
    }

    #[test]
    fn reading_stops_at_the_bound_and_says_so() {
        let c = capture(&[r#"{"name":"a","ph":"X","tid":1,"ts":0,"dur":1}"#, r#"{"name":"b","ph":"X","tid":1,"ts":2,"dur":1}"#, r#"{"name":"c","ph":"C","tid":1,"ts":3}"#]);
        let profile = analyse(&c, 1, 10);
        assert!(profile.truncated);
        assert_eq!(profile.named.len(), 1);
        assert_eq!(analyse(&capture(&[]), 10, 10), Profile::default());
    }
}
