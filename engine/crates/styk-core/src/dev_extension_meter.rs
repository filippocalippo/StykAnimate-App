//! What the performance overlay measures: the interface thread's turns, the stage's pictures and the freezes.
//!
//! The front end reports each turn of its interface thread (from the start of its loop to the end of its frame's
//! encoding) and each new picture the stage shows (with the time from its demand when known). The meter keeps the
//! last [`TURNS`] turns and the last [`PICTURES`] pictures in fixed rings, allocates nothing after it is made, and
//! summarises them when asked: percentiles, the worst turn, pictures per second, late turns and freezes.
//!
//! A turn is late when it takes longer than the refresh budget; a freeze when it takes longer than the freeze limit
//! (50 ms unless tuned). Both are counted over the kept turns and the newest freeze is remembered so the overlay can
//! mark it for a while.

/// Turns kept: about four seconds at 60 Hz.
pub const TURNS: usize = 240;
/// Pictures kept, with their latencies.
pub const PICTURES: usize = 240;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    /// When the turn ended, in milliseconds on the front end's clock.
    pub at: f64,
    /// How long the interface thread worked in it.
    pub ms: f32,
    /// Something was moving (playback, a drag, a scrub): the turn was due a refresh after the one before, so a gap
    /// longer than one and a half refreshes is a dropped frame.
    pub continuous: bool,
}

/// What the person did that a picture answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Scrub,
    Pan,
    Zoom,
    Drag,
    Key,
}

impl Input {
    pub const ALL: [Input; 5] = [Input::Scrub, Input::Pan, Input::Zoom, Input::Drag, Input::Key];
    pub const fn name(self) -> &'static str {
        match self {
            Input::Scrub => "scrub",
            Input::Pan => "pan",
            Input::Zoom => "zoom",
            Input::Drag => "drag",
            Input::Key => "key",
        }
    }
    const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Picture {
    at: f64,
    latency: Option<f32>,
    /// The input it answered and the time from that input to the frame that showed it.
    input: Option<(Input, f32)>,
}

/// Percentiles of a set of durations, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub max: f32,
    pub count: usize,
}

impl Spread {
    /// The spread of `values` (sorted in place).
    pub fn of(values: &mut [f32]) -> Spread {
        if values.is_empty() {
            return Spread::default();
        }
        values.sort_unstable_by(f32::total_cmp);
        let at = |q: f32| values[(((values.len() - 1) as f32) * q).round() as usize];
        Spread { p50: at(0.50), p95: at(0.95), p99: at(0.99), max: values[values.len() - 1], count: values.len() }
    }
}

/// The overlay's numbers at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// The interface thread's time per turn.
    pub turns: Spread,
    /// The time between the ends of two turns (the frame interval while something draws).
    pub intervals: Spread,
    /// New stage pictures shown in the last second.
    pub pictures_per_second: f32,
    /// From a demand to its picture on show.
    pub latency: Spread,
    /// From an input to the frame showing its picture, by kind of input ([`Input::ALL`] order).
    pub inputs: [Spread; 5],
    /// Gaps over one and a half refreshes between turns that were due one after the other.
    pub dropped: usize,
    /// Kept turns longer than the refresh budget.
    pub late: usize,
    /// Kept turns longer than the freeze limit.
    pub freezes: usize,
    /// The newest freeze: when it ended and how long it took.
    pub last_freeze: Option<(f64, f32)>,
}

/// The rings and the limits they are judged by.
#[derive(Clone, Debug)]
pub struct Meter {
    turns: [Turn; TURNS],
    turn_count: usize,
    pictures: [Picture; PICTURES],
    picture_count: usize,
    /// The refresh budget, in milliseconds (16.7 at 60 Hz).
    pub budget: f32,
    /// A turn at least this long is a freeze.
    pub freeze: f32,
    last_freeze: Option<(f64, f32)>,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter::new(1000.0 / 60.0, 50.0)
    }
}

impl Meter {
    pub fn new(budget: f32, freeze: f32) -> Meter {
        Meter { turns: [Turn::default(); TURNS], turn_count: 0, pictures: [Picture::default(); PICTURES], picture_count: 0, budget, freeze, last_freeze: None }
    }

    /// Forgets every turn and picture (the overlay was closed and opens again).
    pub fn clear(&mut self) {
        self.turn_count = 0;
        self.picture_count = 0;
        self.last_freeze = None;
    }

    /// One turn of the interface thread ended at `at` after `ms` of work; `continuous` when something was moving.
    pub fn turn(&mut self, at: f64, ms: f32, continuous: bool) {
        if !at.is_finite() || !ms.is_finite() || ms < 0.0 {
            return;
        }
        self.turns[self.turn_count % TURNS] = Turn { at, ms, continuous };
        self.turn_count += 1;
        if ms >= self.freeze {
            self.last_freeze = Some((at, ms));
        }
    }

    /// A new picture appeared on the stage at `at`; `latency` is the time since its demand, `input` the input it
    /// answered and the time since that input, when known.
    pub fn picture(&mut self, at: f64, latency: Option<f32>, input: Option<(Input, f32)>) {
        if !at.is_finite() {
            return;
        }
        let fine = |l: &f32| l.is_finite() && *l >= 0.0;
        self.pictures[self.picture_count % PICTURES] = Picture { at, latency: latency.filter(fine), input: input.filter(|(_, l)| fine(l)) };
        self.picture_count += 1;
    }

    /// The kept turns, oldest first.
    pub fn turns(&self) -> impl Iterator<Item = &Turn> {
        let kept = self.turn_count.min(TURNS);
        let start = self.turn_count - kept;
        (start..self.turn_count).map(move |i| &self.turns[i % TURNS])
    }

    /// Whether `ms` is over the refresh budget, or a freeze.
    pub fn judge(&self, ms: f32) -> (bool, bool) {
        (ms > self.budget, ms >= self.freeze)
    }

    /// The numbers at `now` (on the same clock as the reports).
    pub fn summary(&self, now: f64) -> Summary {
        let mut work = [0f32; TURNS];
        let mut n = 0;
        let (mut late, mut freezes) = (0, 0);
        for turn in self.turns() {
            work[n] = turn.ms;
            n += 1;
            late += usize::from(turn.ms > self.budget);
            freezes += usize::from(turn.ms >= self.freeze);
        }
        let turns = Spread::of(&mut work[..n]);
        let mut gaps = [0f32; TURNS];
        let mut g = 0;
        let mut previous: Option<Turn> = None;
        let mut dropped = 0;
        for turn in self.turns() {
            if let Some(before) = previous {
                let gap = (turn.at - before.at) as f32;
                gaps[g] = gap;
                g += 1;
                dropped += usize::from(turn.continuous && before.continuous && gap > 1.5 * self.budget);
            }
            previous = Some(*turn);
        }
        let intervals = Spread::of(&mut gaps[..g]);
        let kept = self.picture_count.min(PICTURES);
        let start = self.picture_count - kept;
        let mut latencies = [0f32; PICTURES];
        let mut l = 0;
        let mut by_input = [[0f32; PICTURES]; 5];
        let mut counts = [0usize; 5];
        let mut recent = 0;
        for i in start..self.picture_count {
            let picture = self.pictures[i % PICTURES];
            if now - picture.at <= 1000.0 {
                recent += 1;
            }
            if let Some(latency) = picture.latency {
                latencies[l] = latency;
                l += 1;
            }
            if let Some((input, ms)) = picture.input {
                by_input[input.index()][counts[input.index()]] = ms;
                counts[input.index()] += 1;
            }
        }
        let inputs = std::array::from_fn(|i| Spread::of(&mut by_input[i][..counts[i]]));
        Summary { turns, intervals, pictures_per_second: recent as f32, latency: Spread::of(&mut latencies[..l]), inputs, dropped, late, freezes, last_freeze: self.last_freeze }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_the_worst_turn_come_from_the_kept_turns_only() {
        let mut meter = Meter::new(16.7, 50.0);
        // An old slow turn that falls out of the ring.
        meter.turn(0.0, 400.0, false);
        for i in 0..TURNS {
            meter.turn(16.0 * (i + 1) as f64, (i % 10) as f32 + 1.0, true);
        }
        let summary = meter.summary(16.0 * TURNS as f64);
        assert_eq!(summary.turns.count, TURNS);
        assert_eq!(summary.turns.max, 10.0, "the 400 ms turn is no longer kept");
        assert_eq!(summary.turns.p50, 6.0);
        assert_eq!(summary.turns.p95, 10.0);
        assert_eq!(summary.intervals.p50, 16.0);
        assert_eq!((summary.late, summary.freezes), (0, 0));
        assert_eq!(summary.last_freeze, Some((0.0, 400.0)), "the newest freeze is remembered for the overlay's mark");
    }

    #[test]
    fn late_turns_and_freezes_are_judged_by_the_budget_and_the_freeze_limit() {
        let mut meter = Meter::new(16.7, 50.0);
        for (at, ms) in [(10.0, 5.0), (30.0, 17.0), (100.0, 60.0), (120.0, 49.9)] {
            meter.turn(at, ms, true);
        }
        // An idle gap is no dropped frame.
        meter.turn(5000.0, 1.0, false);
        let summary = meter.summary(120.0);
        assert_eq!(summary.late, 3);
        assert_eq!(summary.freezes, 1);
        assert_eq!(summary.dropped, 1, "the 70 ms gap between two moving turns; not 30 to 10, not the idle one");
        assert_eq!(summary.last_freeze, Some((100.0, 60.0)));
        assert_eq!(meter.judge(17.0), (true, false));
        assert_eq!(meter.judge(50.0), (true, true));
    }

    #[test]
    fn pictures_per_second_count_the_last_second_and_latency_only_known_demands() {
        let mut meter = Meter::default();
        for i in 0..30 {
            meter.picture(f64::from(i) * 50.0, (i % 2 == 0).then_some(20.0 + i as f32), (i % 3 == 0).then_some((Input::Scrub, 10.0 + i as f32)));
        }
        let summary = meter.summary(1450.0);
        assert_eq!(summary.pictures_per_second, 21.0, "pictures from 450 ms to 1450 ms");
        assert_eq!(summary.latency.count, 15);
        assert_eq!(summary.latency.max, 48.0);
        assert_eq!(summary.inputs[0].count, 10, "every third picture answered a scrub");
        assert_eq!(summary.inputs[0].max, 37.0);
        assert_eq!(summary.inputs[1].count, 0);
        meter.clear();
        assert_eq!(meter.summary(1450.0), Summary::default());
    }

    #[test]
    fn nonsense_reports_are_ignored() {
        let mut meter = Meter::default();
        meter.turn(f64::NAN, 1.0, true);
        meter.turn(1.0, -3.0, true);
        meter.picture(f64::INFINITY, Some(1.0), None);
        assert_eq!(meter.summary(0.0), Summary::default());
    }
}
