//! Decoded sound to the 48 kHz stereo the core mixes at: a downmix of any channel layout to stereo, then a streaming
//! band-limited resampler.
//!
//! The desktop gets both from FFmpeg (`-ac 2 -ar 48000`, `docs/native/audio.md`, decision 1); a phone has no FFmpeg, and
//! Android's media codec decodes at the recording's own rate and layout. The downmix is FFmpeg's default matrix (a mono
//! recording at -3 dB on both sides; centre and surrounds at -3 dB into their side, the low-frequency channel left out,
//! each side scaled so that it cannot exceed full scale); the resampler is a Kaiser-windowed sinc, polyphase, with the
//! exact phase of every output frame for every ratio of two common rates. Neither is FFmpeg's to the sample: a recording
//! decoded on a phone sounds the same and is not byte-equal (that is accepted for playback: a project keeps the
//! recording's original bytes, never what a phone decoded).
//!
//! Plain Rust, no allocation per frame: what a decode needs is allocated when it starts and bounded by the rates.

use styk_services::audio::RATE;

/// The low-frequency channel is left out of the downmix (FFmpeg's `lfe_mix_level` 0); centre and surrounds go to their side
/// at -3 dB (`center_mix_level`, `surround_mix_level`), and a mono recording to both sides at -3 dB.
const MINUS_3_DB: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Android's channel bits (`AudioFormat.CHANNEL_OUT_*`), the meaning of a format's `channel-mask`.
mod bit {
    pub const FRONT_LEFT: u32 = 0x4;
    pub const FRONT_RIGHT: u32 = 0x8;
    pub const FRONT_CENTER: u32 = 0x10;
    pub const LOW_FREQUENCY: u32 = 0x20;
    pub const BACK_LEFT: u32 = 0x40;
    pub const BACK_RIGHT: u32 = 0x80;
    pub const FRONT_LEFT_OF_CENTER: u32 = 0x100;
    pub const FRONT_RIGHT_OF_CENTER: u32 = 0x200;
    pub const BACK_CENTER: u32 = 0x400;
    pub const SIDE_LEFT: u32 = 0x800;
    pub const SIDE_RIGHT: u32 = 0x1000;
}

/// Android's layout for a channel count when the decoder gives no mask (`AudioFormat`'s default masks).
fn default_mask(channels: usize) -> u32 {
    use bit::*;
    let (stereo, quad, five) = (FRONT_LEFT | FRONT_RIGHT, FRONT_LEFT | FRONT_RIGHT | BACK_LEFT | BACK_RIGHT, FRONT_LEFT | FRONT_RIGHT | FRONT_CENTER | BACK_LEFT | BACK_RIGHT);
    match channels {
        1 => FRONT_CENTER,
        2 => stereo,
        3 => stereo | FRONT_CENTER,
        4 => quad,
        5 => five,
        6 => five | LOW_FREQUENCY,
        7 => five | LOW_FREQUENCY | BACK_CENTER,
        _ => five | LOW_FREQUENCY | SIDE_LEFT | SIDE_RIGHT,
    }
}

/// Any channel layout to stereo, as `-ac 2` does.
#[derive(Clone, Debug, PartialEq)]
pub struct Downmix {
    channels: usize,
    /// The left and right gain of each input channel.
    gains: Vec<(f32, f32)>,
}

impl Downmix {
    /// `channels` interleaved channels laid out as `mask` (Android's channel bits; 0 when the decoder does not say).
    pub fn new(channels: usize, mask: u32) -> Downmix {
        use bit::*;
        let channels = channels.max(1);
        if channels == 1 {
            return Downmix { channels, gains: vec![(MINUS_3_DB, MINUS_3_DB)] };
        }
        let mask = if mask.count_ones() as usize == channels { mask } else { default_mask(channels) };
        // The channels of a mask are interleaved in the order of their bits.
        let mut bits = (0..32).map(|b| 1u32 << b).filter(|b| mask & b != 0);
        let mut gains: Vec<(f32, f32)> = (0..channels)
            .map(|_| match bits.next().unwrap_or(0) {
                FRONT_LEFT => (1.0, 0.0),
                FRONT_RIGHT => (0.0, 1.0),
                FRONT_CENTER => (MINUS_3_DB, MINUS_3_DB),
                LOW_FREQUENCY => (0.0, 0.0),
                BACK_LEFT | SIDE_LEFT | FRONT_LEFT_OF_CENTER => (MINUS_3_DB, 0.0),
                BACK_RIGHT | SIDE_RIGHT | FRONT_RIGHT_OF_CENTER => (0.0, MINUS_3_DB),
                BACK_CENTER => (0.5, 0.5),
                // A channel Android has no name for: the first two are the pair, the rest are left out.
                _ => (0.0, 0.0),
            })
            .collect();
        if gains.iter().all(|&(l, r)| l == 0.0 && r == 0.0) {
            gains[0] = (1.0, 0.0);
            gains[1] = (0.0, 1.0);
        }
        // Each side scaled so that full scale on every channel stays within full scale (FFmpeg's normalization).
        let left: f32 = gains.iter().map(|g| g.0).sum();
        let right: f32 = gains.iter().map(|g| g.1).sum();
        let scale = left.max(right).max(1.0);
        for gain in &mut gains {
            gain.0 /= scale;
            gain.1 /= scale;
        }
        Downmix { channels, gains }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// One interleaved input frame to a stereo frame.
    #[inline]
    pub fn frame(&self, input: &[f32]) -> [f32; 2] {
        if self.channels == 2 {
            return [input[0], input[1]];
        }
        let mut out = [0.0f32; 2];
        for (sample, (l, r)) in input.iter().zip(&self.gains) {
            out[0] += sample * l;
            out[1] += sample * r;
        }
        out
    }
}

/// Zero crossings of the sinc on each side, in units of the lower of the two rates' periods: the filter is 64 such periods
/// long. With the Kaiser window below, the passband is flat to within 0.1 dB up to about 19 kHz of a 44.1 kHz recording and
/// what folds back is at least 90 dB down.
const ZERO_CROSSINGS: f64 = 32.0;
/// The cut-off as a fraction of the lower Nyquist frequency.
const ROLLOFF: f64 = 0.95;
/// Kaiser's beta for about 90 dB of stopband attenuation.
const BETA: f64 = 9.0;
/// Exact phases are kept up to this many; a ratio needing more (two unusual rates) uses the nearest of this many, an error
/// below 1/8192 of an input period.
const MAX_PHASES: u64 = 4096;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The modified Bessel function of the first kind, order 0 (its series; converges quickly for the betas used).
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, half) = (1.0, 1.0, x / 2.0);
    for k in 1..64 {
        term *= half / k as f64;
        let add = term * term;
        sum += add;
        if add < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// A streaming resampler of stereo frames from `input_rate` to [`RATE`].
///
/// Output frame `k` is the input at time `k * input_rate / 48000` (in input frames), so the output is aligned with the input
/// with no delay: the filter looks ahead, and [`Resampler::finish`] supplies the silence after the end it needs. A
/// recording of `n` frames gives `round(n * 48000 / input_rate)` frames.
pub struct Resampler {
    /// Output frames per `up` input frames is `up / down` (the rates' ratio reduced).
    up: u64,
    down: u64,
    /// The filter: `phases` rows of `taps` coefficients, row `p` for an output that falls `p / phases` of an input period
    /// after an input frame. Empty for 48 kHz input (copied as it is).
    phases: u64,
    taps: usize,
    table: Vec<f32>,
    /// Input frames not yet consumed, from absolute input frame `base` (negative at first: the silence before the start).
    pending: Vec<[f32; 2]>,
    start: usize,
    base: i64,
    /// Input frames pushed, and output frames made.
    pushed: u64,
    made: u64,
}

impl Resampler {
    pub fn new(input_rate: u32) -> Resampler {
        let input_rate = input_rate.max(1) as u64;
        let g = gcd(RATE as u64, input_rate);
        let (up, down) = (RATE as u64 / g, input_rate / g);
        if up == down {
            return Resampler { up, down, phases: 1, taps: 0, table: Vec::new(), pending: Vec::new(), start: 0, base: 0, pushed: 0, made: 0 };
        }
        // The cut-off in cycles per input frame: half the lower rate, less the roll-off.
        let cutoff = 0.5 * (RATE as f64 / input_rate as f64).min(1.0) * ROLLOFF;
        let half = (ZERO_CROSSINGS / (2.0 * cutoff)).ceil() as usize;
        let taps = 2 * half;
        let phases = up.min(MAX_PHASES);
        let mut table = vec![0.0f32; phases as usize * taps];
        let norm = bessel_i0(BETA);
        let mut row = vec![0.0f64; taps];
        for p in 0..phases as usize {
            let fraction = p as f64 / phases as f64;
            for (j, coefficient) in row.iter_mut().enumerate() {
                // Distance in input frames from the output's time to input `first + j`.
                let distance = j as f64 - (half as f64 - 1.0) - fraction;
                let x = distance / half as f64;
                let window = if x.abs() >= 1.0 { 0.0 } else { bessel_i0(BETA * (1.0 - x * x).sqrt()) / norm };
                let argument = 2.0 * cutoff * distance;
                let sinc = if argument == 0.0 { 1.0 } else { (std::f64::consts::PI * argument).sin() / (std::f64::consts::PI * argument) };
                *coefficient = 2.0 * cutoff * sinc * window;
            }
            // Each phase passes a constant unchanged.
            let sum: f64 = row.iter().sum();
            for (j, coefficient) in row.iter().enumerate() {
                table[p * taps + j] = (coefficient / sum) as f32;
            }
        }
        let silence = half - 1;
        Resampler { up, down, phases, taps, table, pending: vec![[0.0; 2]; silence], start: 0, base: -(silence as i64), pushed: 0, made: 0 }
    }

    /// Whether frames pass unchanged (48 kHz input).
    pub fn is_identity(&self) -> bool {
        self.taps == 0
    }

    /// Output frames that `input_frames` frames of input give in all.
    pub fn output_frames(&self, input_frames: u64) -> u64 {
        (input_frames as u128 * self.up as u128 + self.down as u128 / 2).div_euclid(self.down as u128) as u64
    }

    /// The first input frame output `k` reads, and its phase.
    #[inline]
    fn place(&self, k: u64) -> (i64, usize) {
        let time = k as u128 * self.down as u128;
        let (mut whole, remainder) = ((time / self.up as u128) as i64, (time % self.up as u128) as u64);
        let mut phase = if self.phases == self.up {
            remainder
        } else {
            ((remainder as u128 * self.phases as u128 + self.up as u128 / 2) / self.up as u128) as u64
        };
        if phase == self.phases {
            phase = 0;
            whole += 1;
        }
        (whole - (self.taps as i64 / 2 - 1), phase as usize)
    }

    /// Adds input frames and hands every output frame they complete to `out`.
    pub fn push(&mut self, frames: &[[f32; 2]], out: &mut dyn FnMut(&[[f32; 2]])) {
        self.pushed += frames.len() as u64;
        if self.is_identity() {
            self.made += frames.len() as u64;
            out(frames);
            return;
        }
        self.pending.extend_from_slice(frames);
        self.drain(u64::MAX, out);
    }

    /// The end of the input: the frames still owed, with silence after the end where the filter reaches past it.
    pub fn finish(&mut self, out: &mut dyn FnMut(&[[f32; 2]])) {
        if self.is_identity() {
            return;
        }
        let total = self.output_frames(self.pushed);
        self.pending.extend(std::iter::repeat_n([0.0f32; 2], self.taps));
        self.drain(total, out);
    }

    fn drain(&mut self, limit: u64, out: &mut dyn FnMut(&[[f32; 2]])) {
        const BLOCK: usize = 1024;
        let mut block = [[0.0f32; 2]; BLOCK];
        let mut filled = 0;
        let available = self.base + (self.pending.len() - self.start) as i64;
        while self.made < limit {
            let (first, phase) = self.place(self.made);
            if first + self.taps as i64 > available {
                break;
            }
            let at = self.start + (first - self.base) as usize;
            let input = &self.pending[at..at + self.taps];
            let row = &self.table[phase * self.taps..(phase + 1) * self.taps];
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for (frame, coefficient) in input.iter().zip(row) {
                left += frame[0] * coefficient;
                right += frame[1] * coefficient;
            }
            block[filled] = [left, right];
            filled += 1;
            self.made += 1;
            if filled == BLOCK {
                out(&block);
                filled = 0;
            }
        }
        if filled > 0 {
            out(&block[..filled]);
        }
        // Input before what the next output reads is done with.
        let (next, _) = self.place(self.made);
        let done = (next - self.base).clamp(0, (self.pending.len() - self.start) as i64) as usize;
        self.start += done;
        self.base += done as i64;
        if self.start > 4096 && self.start * 2 > self.pending.len() {
            self.pending.drain(..self.start);
            self.start = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, frequency: f64, frames: usize, amplitude: f64) -> Vec<[f32; 2]> {
        (0..frames).map(|i| {
            let v = (amplitude * (2.0 * std::f64::consts::PI * frequency * i as f64 / rate as f64).sin()) as f32;
            [v, -v]
        }).collect()
    }

    fn resample(rate: u32, input: &[[f32; 2]], chunk: usize) -> Vec<[f32; 2]> {
        let mut resampler = Resampler::new(rate);
        let mut out = Vec::new();
        for part in input.chunks(chunk.max(1)) {
            resampler.push(part, &mut |frames| out.extend_from_slice(frames));
        }
        resampler.finish(&mut |frames| out.extend_from_slice(frames));
        out
    }

    /// The amplitude and phase of `frequency` in `signal` (a least-squares fit of a sine and a cosine), and the error left.
    fn fit(signal: &[f32], rate: f64, frequency: f64) -> (f64, f64, f64) {
        let (mut ss, mut cc, mut sc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, &y) in signal.iter().enumerate() {
            let w = 2.0 * std::f64::consts::PI * frequency * i as f64 / rate;
            let (s, c) = (w.sin(), w.cos());
            ss += s * s;
            cc += c * c;
            sc += s * c;
            ys += y as f64 * s;
            yc += y as f64 * c;
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
        let residual: f64 = signal.iter().enumerate().map(|(i, &y)| {
            let w = 2.0 * std::f64::consts::PI * frequency * i as f64 / rate;
            let e = y as f64 - (a * w.sin() + b * w.cos());
            e * e
        }).sum::<f64>();
        ((a * a + b * b).sqrt(), b.atan2(a), (residual / signal.len() as f64).sqrt())
    }

    #[test]
    fn the_length_is_the_input_s_duration_at_48_khz() {
        for (rate, frames) in [(44_100, 44_100), (44_100, 88_201), (22_050, 1), (8_000, 8_000), (96_000, 96_001), (11_025, 5), (44_101, 44_101), (192_000, 9_600)] {
            let input = tone(rate, 440.0, frames, 0.5);
            let out = resample(rate, &input, 777);
            let expected = (frames as u128 * 48_000 + rate as u128 / 2) / rate as u128;
            assert_eq!(out.len() as u128, expected, "{rate} Hz, {frames} frames");
        }
        // 48 kHz passes unchanged, sample for sample.
        let input = tone(48_000, 1000.0, 4800, 0.25);
        assert_eq!(resample(48_000, &input, 100), input);
    }

    #[test]
    fn a_tone_keeps_its_level_frequency_and_phase_whatever_the_chunks() {
        // 1 kHz at 44.1 kHz: at 48 kHz the same tone, same amplitude, same phase (no delay), and nothing else.
        let input = tone(44_100, 1000.0, 44_100, 0.5);
        let whole = resample(44_100, &input, usize::MAX);
        let left: Vec<f32> = whole[2000..46_000].iter().map(|f| f[0]).collect();
        let (amplitude, phase, residual) = fit(&left, 48_000.0, 1000.0);
        let expected_phase = 2.0 * std::f64::consts::PI * 1000.0 * 2000.0 / 48_000.0;
        let wrapped = (phase - expected_phase).rem_euclid(2.0 * std::f64::consts::PI);
        let phase_error = wrapped.min(2.0 * std::f64::consts::PI - wrapped);
        assert!((amplitude - 0.5).abs() < 0.5 * 0.001, "amplitude {amplitude}");
        assert!(phase_error < 1e-3, "phase off by {phase_error} rad");
        assert!(residual < 0.5 * 1e-4, "residual {residual} (below -86 dB)");
        // Fed one frame at a time, or in odd chunks, the output is the same bit for bit.
        assert_eq!(resample(44_100, &input, 1), whole);
        assert_eq!(resample(44_100, &input, 4093), whole);
        // The right channel is the left's negative: channels do not leak into each other.
        assert!(whole.iter().all(|f| f[0] == -f[1]));
    }

    #[test]
    fn what_cannot_exist_at_48_khz_is_filtered_out_when_downsampling() {
        // A 30 kHz tone at 96 kHz is above 48 kHz's Nyquist frequency: it must not fold back to 18 kHz.
        let input = tone(96_000, 30_000.0, 96_000, 0.5);
        let out = resample(96_000, &input, 4096);
        let rms = (out[1000..47_000].iter().map(|f| (f[0] as f64).powi(2)).sum::<f64>() / 46_000.0).sqrt();
        assert!(rms < 0.5 * 10f64.powf(-80.0 / 20.0), "folded back at {} dB", 20.0 * (rms / 0.5).log10());
        // While 10 kHz passes at its level.
        let input = tone(96_000, 10_000.0, 96_000, 0.5);
        let out: Vec<f32> = resample(96_000, &input, 4096)[1000..47_000].iter().map(|f| f[0]).collect();
        let (amplitude, _, _) = fit(&out, 48_000.0, 10_000.0);
        assert!((amplitude - 0.5).abs() < 0.5 * 0.002, "amplitude {amplitude}");
    }

    #[test]
    fn an_unusual_ratio_uses_the_nearest_phase_and_stays_clean() {
        // 44101 Hz and 48000 Hz have no common factor: 48000 phases would be needed, 4096 are used.
        let input = tone(44_101, 1000.0, 44_101, 0.5);
        let out: Vec<f32> = resample(44_101, &input, 1000)[2000..46_000].iter().map(|f| f[0]).collect();
        let (amplitude, _, residual) = fit(&out, 48_000.0, 1000.0);
        assert!((amplitude - 0.5).abs() < 0.5 * 0.001);
        assert!(residual < 0.5 * 1e-4, "residual {residual}");
    }

    #[test]
    fn silence_stays_silence_and_a_constant_stays_constant() {
        let out = resample(22_050, &vec![[0.0; 2]; 10_000], 333);
        assert!(out.iter().all(|f| *f == [0.0, 0.0]));
        let out = resample(32_000, &vec![[0.25, -0.5]; 32_000], 1000);
        // Away from the edges (where the silence around the recording is part of the filter).
        for f in &out[200..47_800] {
            assert!((f[0] - 0.25).abs() < 1e-5 && (f[1] + 0.5).abs() < 1e-5, "{f:?}");
        }
    }

    #[test]
    fn layouts_downmix_as_ffmpeg_does() {
        // Mono: both sides at -3 dB (FFmpeg's `-ac 2` of a mono file gives 1399 for 1978).
        let mono = Downmix::new(1, 0);
        assert_eq!(mono.frame(&[1978.0]).map(f32::round), [1399.0, 1399.0]);
        // 5.1 with the same signal everywhere: FFmpeg gives the signal back on both sides (1 + 2 * -3 dB, normalized).
        let six = Downmix::new(6, 0);
        let out = six.frame(&[1978.0; 6]);
        assert!((out[0] - 1978.0).abs() < 0.01 && (out[1] - 1978.0).abs() < 0.01, "{out:?}");
        // The low-frequency channel alone is left out; the front pair alone passes at its normalized level.
        assert_eq!(six.frame(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0]), [0.0, 0.0]);
        let front = six.frame(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!((front[0] - 1.0 / (1.0 + 2.0 * MINUS_3_DB)).abs() < 1e-6 && front[1] == 0.0);
        // Stereo is copied.
        assert_eq!(Downmix::new(2, 0).frame(&[0.5, -0.25]), [0.5, -0.25]);
        // A mask that does not match the count falls back to the count's layout.
        assert_eq!(Downmix::new(6, bit::FRONT_LEFT | bit::FRONT_RIGHT), six);
        // Channels Android has no name for: the first two play as the pair.
        let odd = Downmix::new(2, 0x8000_0000 | 0x4000_0000);
        assert_eq!(odd.frame(&[0.5, 0.25]), [0.5, 0.25]);
    }
}
