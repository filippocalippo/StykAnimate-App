//! From what a decoder gives (interleaved PCM at the recording's rate and layout) to the file the core reads: a WAV of
//! 48 kHz stereo 16-bit, as FFmpeg writes it on the desktop (`-ar 48000 -ac 2 -c:a pcm_s16le -f wav -t 3600.001`).
//!
//! On the way the encoder's priming and padding are cut (the `encoder-delay` and `encoder-padding` Android's extractors read
//! from an MP3's LAME header or an MP4's edit list), so a recording lasts what it lasted when it was encoded, as FFmpeg's
//! gapless handling makes it last on the desktop. Memory is reserved through the caller before the output grows past what
//! was reserved, and the output stops at an hour, as the desktop's limit does. Plain Rust, tested on the desktop.

use styk_services::audio::{AudioError, RATE};

use super::resample::{Downmix, Resampler};

/// `-t 3600.001` at 48 kHz.
pub const MAX_FRAMES: u64 = 172_800_048;
/// The canonical header: `RIFF`, `fmt ` (PCM, 2 channels, 48 kHz, 16 bits), `data`.
pub const HEADER_BYTES: usize = 44;
const FRAME_BYTES: u64 = 4;
/// The output grows by at least this much at a time, so reservations are few.
const GROWTH: u64 = 4 * 1024 * 1024;

/// What a decoder says of its output: the rate and layout of the frames it hands over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: usize,
    /// Android's channel bits, or 0.
    pub mask: u32,
}

/// What was decoded, for tests and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    /// The recording's own rate and channel count (the last the decoder reported).
    pub source_rate: u32,
    pub source_channels: usize,
    /// Frames the decoder gave, before the priming and padding were cut.
    pub source_frames: u64,
    /// Frames cut at the start and at the end, at the recording's rate.
    pub trimmed_start: u64,
    pub trimmed_end: u64,
    /// Frames of the WAV (48 kHz).
    pub frames: u64,
}

/// Builds the WAV as frames arrive.
pub struct Pipeline<'a> {
    reserve: &'a mut dyn FnMut(u64) -> Result<(), AudioError>,
    format: Option<Format>,
    downmix: Downmix,
    resampler: Resampler,
    /// Frames still to cut at the start, and how many frames are held back for the padding at the end.
    skip: u64,
    padding: usize,
    held: std::collections::VecDeque<[f32; 2]>,
    scratch: Vec<[f32; 2]>,
    wav: Vec<u8>,
    reserved: u64,
    stats: Decoded,
    full: bool,
}

impl<'a> Pipeline<'a> {
    /// `expected_frames`: how long the output is expected to be (from the recording's stated duration), reserved and
    /// allocated at once. `delay` and `padding`: the encoder's priming and padding, in frames of the recording's rate.
    pub fn new(expected_frames: u64, delay: u64, padding: u64, reserve: &'a mut dyn FnMut(u64) -> Result<(), AudioError>) -> Result<Pipeline<'a>, AudioError> {
        let mut pipeline = Pipeline {
            reserve,
            format: None,
            downmix: Downmix::new(2, 0),
            resampler: Resampler::new(RATE),
            skip: delay,
            padding: padding.min(1 << 20) as usize,
            held: std::collections::VecDeque::new(),
            scratch: Vec::with_capacity(4096),
            wav: Vec::new(),
            reserved: 0,
            stats: Decoded::default(),
            full: false,
        };
        pipeline.grow(HEADER_BYTES as u64 + expected_frames.min(MAX_FRAMES) * FRAME_BYTES)?;
        pipeline.wav.extend_from_slice(&header(0));
        pipeline.held.reserve(pipeline.padding + 1);
        Ok(pipeline)
    }

    /// Reserves and allocates room for `bytes` of WAV in all.
    fn grow(&mut self, bytes: u64) -> Result<(), AudioError> {
        let limit = HEADER_BYTES as u64 + MAX_FRAMES * FRAME_BYTES;
        let bytes = bytes.min(limit);
        if bytes <= self.reserved {
            return Ok(());
        }
        (self.reserve)(bytes)?;
        self.reserved = bytes;
        self.wav.try_reserve_exact(bytes as usize - self.wav.len()).map_err(|_| AudioError::OverBudget { needed: bytes, limit: bytes })?;
        Ok(())
    }

    /// The decoder's output format, before its first frames and whenever it changes. A change of rate or layout in the
    /// middle of a recording finishes what the old one made and continues with the new one.
    pub fn set_format(&mut self, format: Format) -> Result<(), AudioError> {
        if format.rate == 0 || format.channels == 0 || format.channels > 32 {
            return Err(AudioError::Decode(format!("the decoder gave {} channels at {} Hz", format.channels, format.rate)));
        }
        if self.format == Some(format) {
            return Ok(());
        }
        if self.format.is_some_and(|old| old.rate != format.rate) {
            self.finish_resampler()?;
            self.resampler = Resampler::new(format.rate);
        } else if self.format.is_none() {
            self.resampler = Resampler::new(format.rate);
        }
        self.downmix = Downmix::new(format.channels, format.mask);
        self.format = Some(format);
        self.stats.source_rate = format.rate;
        self.stats.source_channels = format.channels;
        Ok(())
    }

    /// Frames the decoder gave so far, before anything was cut.
    pub fn source_frames(&self) -> u64 {
        self.stats.source_frames
    }

    /// Whether the hour is full: the caller stops decoding.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Interleaved 16-bit frames in the current format.
    pub fn push_i16(&mut self, samples: &[i16]) -> Result<(), AudioError> {
        self.push(samples.len(), |i| samples[i] as f32 / 32768.0)
    }

    /// Interleaved float frames in the current format.
    pub fn push_f32(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.push(samples.len(), |i| samples[i])
    }

    /// A decoder's output buffer as it is in memory (little-endian, at any alignment): 16-bit or float samples.
    pub fn push_bytes(&mut self, bytes: &[u8], float: bool) -> Result<(), AudioError> {
        if float {
            self.push(bytes.len() / 4, |i| f32::from_le_bytes([bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]]))
        } else {
            self.push(bytes.len() / 2, |i| i16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]) as f32 / 32768.0)
        }
    }

    /// Changes how many frames are cut at the end, before [`Pipeline::finish`] (a decoder found to have dropped part of
    /// the padding itself). Frames already handed on are not taken back: it can only cut less.
    pub fn set_padding(&mut self, padding: u64) -> Result<(), AudioError> {
        let padding = (padding as usize).min(self.padding);
        let release = self.held.len().saturating_sub(padding);
        let frames: Vec<[f32; 2]> = self.held.drain(..release).collect();
        self.padding = padding;
        self.resample(&frames)
    }

    fn push(&mut self, samples: usize, at: impl Fn(usize) -> f32) -> Result<(), AudioError> {
        let format = self.format.ok_or_else(|| AudioError::Decode("the decoder gave sound before its format".into()))?;
        let channels = format.channels;
        let frames = samples / channels;
        self.stats.source_frames += frames as u64;
        let mut frame = [0.0f32; 32];
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        for f in 0..frames {
            if self.skip > 0 {
                self.skip -= 1;
                self.stats.trimmed_start += 1;
                continue;
            }
            for (c, value) in frame[..channels].iter_mut().enumerate() {
                *value = at(f * channels + c);
            }
            let stereo = self.downmix.frame(&frame[..channels]);
            // The last `padding` frames are held back: at the end they are the encoder's padding.
            if self.padding > 0 {
                self.held.push_back(stereo);
                if self.held.len() <= self.padding {
                    continue;
                }
                scratch.push(self.held.pop_front().expect("held frames"));
            } else {
                scratch.push(stereo);
            }
            if scratch.len() == scratch.capacity() {
                self.resample(&scratch)?;
                scratch.clear();
            }
        }
        let result = self.resample(&scratch);
        self.scratch = scratch;
        result
    }

    fn resample(&mut self, frames: &[[f32; 2]]) -> Result<(), AudioError> {
        if frames.is_empty() || self.full {
            return Ok(());
        }
        let mut failed = None;
        let mut resampler = std::mem::replace(&mut self.resampler, Resampler::new(RATE));
        resampler.push(frames, &mut |out| {
            if failed.is_none() {
                failed = self.write(out).err();
            }
        });
        self.resampler = resampler;
        failed.map_or(Ok(()), Err)
    }

    fn finish_resampler(&mut self) -> Result<(), AudioError> {
        let mut failed = None;
        let mut resampler = std::mem::replace(&mut self.resampler, Resampler::new(RATE));
        resampler.finish(&mut |out| {
            if failed.is_none() {
                failed = self.write(out).err();
            }
        });
        failed.map_or(Ok(()), Err)
    }

    /// 48 kHz stereo frames to the WAV, as 16-bit with FFmpeg's rounding (to nearest, ties to even, clipped).
    fn write(&mut self, frames: &[[f32; 2]]) -> Result<(), AudioError> {
        let room = MAX_FRAMES - self.stats.frames;
        let frames = &frames[..frames.len().min(room as usize)];
        if frames.len() as u64 == room {
            self.full = true;
        }
        let needed = self.wav.len() as u64 + frames.len() as u64 * FRAME_BYTES;
        if needed > self.reserved {
            self.grow(needed.max(self.reserved + GROWTH).max(self.reserved + self.reserved / 4))?;
        }
        for frame in frames {
            for sample in frame {
                let value = (sample * 32768.0).round_ties_even().clamp(-32768.0, 32767.0) as i16;
                self.wav.extend_from_slice(&value.to_le_bytes());
            }
        }
        self.stats.frames += frames.len() as u64;
        Ok(())
    }

    /// The end of the recording: the padding held back is dropped, the resampler's last frames are written, and the WAV's
    /// sizes are filled in.
    pub fn finish(mut self) -> Result<(Vec<u8>, Decoded), AudioError> {
        if self.format.is_none() || self.stats.source_frames == 0 {
            return Err(AudioError::Decode("the recording holds no sound".into()));
        }
        self.stats.trimmed_end = self.held.len() as u64;
        self.held.clear();
        if !self.full {
            self.finish_resampler()?;
        }
        if self.stats.frames == 0 {
            return Err(AudioError::Decode("the recording holds no sound".into()));
        }
        let data = (self.wav.len() - HEADER_BYTES) as u32;
        self.wav[..HEADER_BYTES].copy_from_slice(&header(data));
        Ok((self.wav, self.stats))
    }
}

/// The 44-byte header of a WAV of `data` bytes of 48 kHz stereo 16-bit PCM.
pub fn header(data: u32) -> [u8; HEADER_BYTES] {
    let mut h = [0u8; HEADER_BYTES];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&2u16.to_le_bytes());
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(RATE * 4).to_le_bytes());
    h[32..34].copy_from_slice(&4u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(wav: &[u8]) -> Vec<[i16; 2]> {
        wav[HEADER_BYTES..].chunks_exact(4).map(|c| [i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]])]).collect()
    }

    #[test]
    fn the_priming_and_the_padding_are_cut_and_the_rest_resampled() {
        // 1105 frames of priming (an MP3's LAME delay plus the decoder's), 2 s of sound, 700 frames of padding, at 44.1 kHz mono.
        let (delay, padding, body) = (1105u64, 700u64, 88_200usize);
        let mut input: Vec<i16> = vec![30_000; delay as usize];
        input.extend((0..body).map(|i| ((2.0 * std::f64::consts::PI * 441.0 * i as f64 / 44_100.0).sin() * 8000.0) as i16));
        input.extend(vec![-30_000i16; padding as usize]);
        let mut reserved = Vec::new();
        let mut reserve = |bytes: u64| -> Result<(), AudioError> {
            reserved.push(bytes);
            Ok(())
        };
        let mut pipeline = Pipeline::new(96_000, delay, padding, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 44_100, channels: 1, mask: 0 }).unwrap();
        for chunk in input.chunks(1152) {
            pipeline.push_i16(chunk).unwrap();
        }
        let (wav, decoded) = pipeline.finish().unwrap();
        assert_eq!(decoded, Decoded { source_rate: 44_100, source_channels: 1, source_frames: input.len() as u64, trimmed_start: delay, trimmed_end: padding, frames: 96_000 });
        assert_eq!(&wav[..HEADER_BYTES], &header(96_000 * 4));
        assert_eq!(wav.len(), HEADER_BYTES + 96_000 * 4);
        // Reserved once, for what was expected: the output fitted.
        assert_eq!(reserved, vec![HEADER_BYTES as u64 + 96_000 * 4]);
        let frames = samples(&wav);
        // Mono at -3 dB on both sides; none of the priming's or the padding's level is left (the tone peaks at 8000 * -3 dB).
        assert!(frames.iter().all(|f| f[0] == f[1]));
        let peak = frames.iter().map(|f| f[0].unsigned_abs()).max().unwrap();
        assert!((5600..=5700).contains(&peak), "peak {peak}");
    }

    #[test]
    fn a_recording_longer_than_expected_reserves_before_it_grows() {
        let mut reserved = Vec::new();
        let mut reserve = |bytes: u64| -> Result<(), AudioError> {
            reserved.push(bytes);
            Ok(())
        };
        let mut pipeline = Pipeline::new(48_000, 0, 0, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 48_000, channels: 2, mask: 0 }).unwrap();
        let second = vec![0.25f32; 96_000];
        for _ in 0..3 {
            pipeline.push_f32(&second).unwrap();
        }
        let (wav, decoded) = pipeline.finish().unwrap();
        assert_eq!(decoded.frames, 144_000);
        assert_eq!(wav.len(), HEADER_BYTES + 144_000 * 4);
        assert!(reserved.len() >= 2 && reserved.windows(2).all(|w| w[0] < w[1]), "{reserved:?}");
        assert!(*reserved.last().unwrap() >= wav.len() as u64);
        assert!(samples(&wav).iter().all(|f| *f == [8192, 8192]));
    }

    #[test]
    fn a_refused_reservation_ends_the_decode() {
        let mut reserve = |bytes: u64| -> Result<(), AudioError> {
            if bytes > 1_000_000 { Err(AudioError::OverBudget { needed: bytes, limit: 1_000_000 }) } else { Ok(()) }
        };
        let mut pipeline = Pipeline::new(1000, 0, 0, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 48_000, channels: 2, mask: 0 }).unwrap();
        let mut failed = None;
        for _ in 0..100 {
            if let Err(error) = pipeline.push_f32(&vec![0.0f32; 96_000]) {
                failed = Some(error);
                break;
            }
        }
        assert!(matches!(failed, Some(AudioError::OverBudget { .. })), "{failed:?}");
    }

    #[test]
    fn rounding_and_clipping_are_ffmpeg_s() {
        let mut reserve = |_: u64| Ok(());
        let mut pipeline = Pipeline::new(4, 0, 0, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 48_000, channels: 2, mask: 0 }).unwrap();
        pipeline.push_f32(&[1.0, -1.0, 2.0, -2.0, 0.5 / 32768.0, 1.5 / 32768.0, -0.5 / 32768.0, 2.5 / 32768.0]).unwrap();
        let (wav, _) = pipeline.finish().unwrap();
        assert_eq!(samples(&wav), vec![[32767, -32768], [32767, -32768], [0, 2], [0, 2]]);
    }

    #[test]
    fn a_rate_change_in_the_middle_continues_at_the_new_rate() {
        // HE-AAC can announce the doubled rate after its first frames: what came before keeps its length.
        let mut reserve = |_: u64| Ok(());
        let mut pipeline = Pipeline::new(0, 0, 0, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 24_000, channels: 2, mask: 0 }).unwrap();
        pipeline.push_f32(&vec![0.1; 2 * 24_000]).unwrap();
        pipeline.set_format(Format { rate: 48_000, channels: 2, mask: 0 }).unwrap();
        pipeline.push_f32(&vec![0.1; 2 * 48_000]).unwrap();
        let (_, decoded) = pipeline.finish().unwrap();
        assert_eq!(decoded.frames, 96_000);
        assert_eq!(decoded.source_rate, 48_000);
    }

    #[test]
    fn nothing_decoded_is_an_error_not_an_empty_recording() {
        let mut reserve = |_: u64| Ok(());
        let mut pipeline = Pipeline::new(0, 0, 0, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 44_100, channels: 2, mask: 0 }).unwrap();
        assert!(matches!(pipeline.finish(), Err(AudioError::Decode(_))));
        let mut reserve = |_: u64| Ok(());
        // Only priming: nothing is left once it is cut.
        let mut pipeline = Pipeline::new(0, 2000, 0, &mut reserve).unwrap();
        pipeline.set_format(Format { rate: 44_100, channels: 2, mask: 0 }).unwrap();
        pipeline.push_i16(&[100; 2000]).unwrap();
        assert!(matches!(pipeline.finish(), Err(AudioError::Decode(_))));
    }
}
