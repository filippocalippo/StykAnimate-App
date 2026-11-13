//! How far the picture is from the sound during playback: on each frame playback chooses while the audio clock runs,
//! the frame's time minus the clock's (seconds; positive is the picture ahead). `STYK_AUDIO_SYNC=1` keeps the samples
//! and prints their summary when playback stops; nothing is kept otherwise.

/// The samples of one playback: (milliseconds since it began, offset in seconds).
#[derive(Default)]
pub struct Probe {
    samples: Vec<(u64, f64)>,
    start: Option<u64>,
}

/// The summary of a playback's offsets, in milliseconds.
#[derive(Debug, PartialEq)]
pub struct Report {
    pub frames: usize,
    pub seconds: f64,
    pub mean: f64,
    pub worst: f64,
    pub p95: f64,
    /// The mean offset over the first and over the last ten seconds, and their difference: the drift.
    pub first: f64,
    pub last: f64,
    pub drift: f64,
}

impl Probe {
    pub fn from_env() -> Option<Probe> {
        std::env::var_os("STYK_AUDIO_SYNC").map(|_| Probe::default())
    }
    pub fn record(&mut self, now: u64, offset: f64) {
        if self.samples.len() >= 1 << 20 || !offset.is_finite() {
            return;
        }
        let start = *self.start.get_or_insert(now);
        self.samples.push((now.saturating_sub(start), offset));
    }
    /// The summary, and the samples cleared for the next playback.
    pub fn take(&mut self) -> Option<Report> {
        let samples = std::mem::take(&mut self.samples);
        self.start = None;
        let (first_at, last_at) = (samples.first()?.0, samples.last()?.0);
        let ms: Vec<f64> = samples.iter().map(|(_, offset)| offset * 1000.).collect();
        let mean = ms.iter().sum::<f64>() / ms.len() as f64;
        let mut magnitudes: Vec<f64> = ms.iter().map(|v| v.abs()).collect();
        magnitudes.sort_by(f64::total_cmp);
        let window = |from: u64, to: u64| {
            let inside: Vec<f64> = samples.iter().filter(|(at, _)| (from..=to).contains(at)).map(|(_, offset)| offset * 1000.).collect();
            if inside.is_empty() { f64::NAN } else { inside.iter().sum::<f64>() / inside.len() as f64 }
        };
        let first = window(first_at, first_at + 10_000);
        let last = window(last_at.saturating_sub(10_000), last_at);
        Some(Report {
            frames: ms.len(),
            seconds: (last_at - first_at) as f64 / 1000.,
            mean,
            worst: *magnitudes.last()?,
            p95: magnitudes[(magnitudes.len() * 95 / 100).min(magnitudes.len() - 1)],
            first,
            last,
            drift: last - first,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_picture_that_slowly_falls_behind_reports_its_drift() {
        let mut probe = Probe::default();
        // 60 seconds at 24 frames a second, the picture losing 1 ms every 10 seconds.
        for frame in 0..1440u64 {
            let at = 1000 + frame * 1000 / 24;
            probe.record(at, -(frame as f64 / 24.) / 10. / 1000.);
        }
        let report = probe.take().unwrap();
        assert_eq!(report.frames, 1440);
        assert!((report.drift - -5.).abs() < 0.2, "{report:?}");
        assert!(report.worst > 5.8 && report.worst < 6.0, "{report:?}");
        assert!(probe.take().is_none(), "the samples were cleared");
    }
}
