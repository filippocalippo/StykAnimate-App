//! Keep the audio timeline on the same origin as the first video frame.
//!
//! The framework muxer can put AAC-LC warm-up packets at presentation time zero
//! and include the encoder's tail padding in the movie duration. Dropping whole
//! packets destroys decoder state (and is wrong for non-packet-sized delay).
//! Instead put a single normal-rate edit on the sound track in our own closed,
//! still-private staging file. Unknown layouts, existing edits and ambiguous
//! timing are left alone. No media payload moves, and no user file is parsed.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;

const MAX_HEADER: usize = 8 * 1024 * 1024;
const AAC_LC: u64 = 1024;
const EDIT_BYTES: usize = 36;
const RATE: u64 = styk_services::video::AUDIO_RATE as u64;

/// Number of stereo frames to enqueue and how many of those may be read
/// from the original mix. Android 8's OMX.google AAC encoder emits just as
/// many packets as the supplied PCM, including the two priming packets.
/// Flush its last audible samples with silence, then trim the resulting track
/// against the *original* mix length. Other codecs keep their own EOS drain.
pub(super) fn pcm_window(mixed: u64, sent: u64, capacity: usize, legacy_google_aac: bool) -> (usize, usize) {
    let extra = if legacy_google_aac { 2 * AAC_LC } else { 0 };
    let count = mixed.saturating_add(extra).saturating_sub(sent).min(capacity as u64);
    (count as usize, mixed.saturating_sub(sent).min(count) as usize)
}

#[derive(Clone, Copy, Default)]
pub(super) struct Timing {
    pub android_aac: bool,
    pub reported: Option<u32>,
}

impl Timing {
    fn priming(self, decoded: u64, mixed: u64) -> Option<u32> {
        let surplus = decoded.checked_sub(mixed)?;
        // Some Android software encoders omit encoder-delay. Only infer the two
        // priming packets on that codec when the actual sample table confirms it.
        let delay = match self.reported {
            Some(n) if n > 0 => u64::from(n),
            _ if self.android_aac && surplus / AAC_LC == 2 => 2 * AAC_LC,
            _ => return None,
        };
        (delay <= 8192 && surplus.checked_sub(delay)? < AAC_LC).then_some(delay as u32)
    }
}

fn get(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn put(bytes: &mut [u8], at: usize, n: u32) {
    bytes[at..at + 4].copy_from_slice(&n.to_be_bytes());
}

/// Search ordinary 32-bit children only, staying within the parent. Return the box including its header.
fn find(bytes: &[u8], parent: &Range<usize>, tag: &[u8; 4], mut skip: usize) -> Option<Range<usize>> {
    let mut at = parent.start + 8;
    while at + 8 <= parent.end {
        let size = get(bytes, at)? as usize;
        if size < 8 || size > parent.end - at { return None; }
        if &bytes[at + 4..at + 8] == tag {
            if skip == 0 { return Some(at..at + size); }
            skip -= 1;
        }
        at += size;
    }
    None
}

/// Android 8 writes a separate first-packet run even when its delta is
/// identical to that of every other packet. Count all runs, but only if
/// every packet is exactly one AAC-LC frame and the entire table agrees.
fn decoded_frames(stts: &[u8]) -> Option<u64> {
    let count = get(stts, 12)? as usize;
    let runs = stts.get(16..)?;
    if count == 0 || count.checked_mul(8)? != runs.len() { return None; }
    runs.chunks_exact(8).try_fold(0_u64, |sum, run| {
        let packets = u64::from(get(run, 0)?);
        if packets == 0 || u64::from(get(run, 4)?) != AAC_LC { return None; }
        sum.checked_add(packets * AAC_LC)
    })
}

fn adjust(movie: &mut Vec<u8>, timing: Timing, mixed: u64) -> Option<()> {
    let root = 0..movie.len();
    let child = |parent: &Range<usize>, tag| find(movie, parent, tag, 0);
    let mvhd = child(&root, b"mvhd")?;
    if mvhd.len() < 28 || movie[mvhd.start + 8] != 0 || find(movie, &root, b"trak", 2).is_some() { return None; }
    let scale = u64::from(get(movie, mvhd.start + 20)?);
    let mut video = None;
    let mut sound = None;
    for index in 0..2 {
        let track = find(movie, &root, b"trak", index)?;
        let tkhd = child(&track, b"tkhd")?;
        if tkhd.len() < 32 || movie[tkhd.start + 8] != 0 || child(&track, b"edts").is_some() { return None; }
        let mdia = child(&track, b"mdia")?;
        let handler = child(&mdia, b"hdlr")?;
        if handler.len() < 20 { return None; }
        match &movie[handler.start + 16..handler.start + 20] {
            b"vide" => video = get(movie, tkhd.start + 28),
            b"soun" => {
                let mdhd = child(&mdia, b"mdhd")?;
                if mdhd.len() < 28 || movie[mdhd.start + 8] != 0 || u64::from(get(movie, mdhd.start + 20)?) != RATE {
                    return None;
                }
                let table = child(&child(&mdia, b"minf")?, b"stbl")?;
                let stsd = child(&table, b"stsd")?;
                if stsd.len() < 24 || &movie[stsd.start + 20..stsd.start + 24] != b"mp4a" { return None; }
                let stts = child(&table, b"stts")?;
                let decoded = decoded_frames(&movie[stts])?;
                if u64::from(get(movie, mdhd.start + 24)?) != decoded { return None; }
                sound = Some((track, tkhd, timing.priming(decoded, mixed)?));
            }
            _ => return None,
        }
    }
    let duration = video?;
    if scale == 0 || duration == 0 || (mixed.checked_mul(scale)? / RATE).abs_diff(u64::from(duration)) > 1 { return None; }
    let (track, header, skip) = sound?;
    // One edit list entry: duration in movie units, start in 48 kHz media units, rate 1.0.
    let mut edit = [0; EDIT_BYTES];
    put(&mut edit, 0, EDIT_BYTES as u32);
    edit[4..8].copy_from_slice(b"edts");
    put(&mut edit, 8, 28);
    edit[12..16].copy_from_slice(b"elst");
    put(&mut edit, 20, 1);
    put(&mut edit, 24, duration);
    put(&mut edit, 28, skip);
    put(&mut edit, 32, 1 << 16);
    put(movie, mvhd.start + 24, duration);
    put(movie, header.start + 28, duration);
    put(movie, 0, (root.len() + EDIT_BYTES) as u32);
    put(movie, track.start, (track.len() + EDIT_BYTES) as u32);
    movie.splice(header.end..header.end, edit);
    Some(())
}

pub(super) fn align(file: &mut (impl Read + Write + Seek), timing: Timing, mixed: u64) -> io::Result<bool> {
    if mixed == 0 || !timing.android_aac && timing.reported.is_none() { return Ok(false); }
    let length = file.seek(SeekFrom::End(0))?;
    let mut at = 0;
    for _ in 0..32 {
        if at + 8 > length { break; }
        file.seek(SeekFrom::Start(at))?;
        let mut header = [0; 8];
        file.read_exact(&mut header)?;
        let mut size = u64::from(u32::from_be_bytes(header[..4].try_into().unwrap()));
        if size == 1 {
            let mut large = [0; 8];
            file.read_exact(&mut large)?;
            size = u64::from_be_bytes(large);
            if size < 16 || &header[4..] == b"moov" { break; }
        }
        if size < 8 || size > length - at { break; }
        if &header[4..] != b"moov" { at += size; continue; }
        if size > MAX_HEADER as u64 { break; }
        let mut movie = vec![0; size as usize];
        movie[..8].copy_from_slice(&header);
        file.read_exact(&mut movie[8..])?;
        if adjust(&mut movie, timing, mixed).is_none() { break; }
        // MediaMuxer writes the movie either last or just before a reserved
        // free box. Only borrow space from that box if the remainder is valid.
        if at + size != length {
            if at + size + 8 > length { break; }
            file.read_exact(&mut header)?;
            let spare = u32::from_be_bytes(header[..4].try_into().unwrap());
            if &header[4..] != b"free" || u64::from(spare) > length - at - size || spare < (EDIT_BYTES + 8) as u32 { break; }
            put(&mut header, 0, spare - EDIT_BYTES as u32);
            movie.extend_from_slice(&header);
        }
        file.seek(SeekFrom::Start(at))?;
        file.write_all(&movie)?;
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn legacy_omx_flushes_two_packets_without_reading_past_the_mix() {
        for mixed in [1_u64, 1024, 1025, 96000, 96256] {
            for capacity in [128, 769, 1024, 2048] {
                for legacy in [true, false] {
                    let mut sent = 0;
                    let mut actual = 0;
                    loop {
                        let (count, from_mix) = pcm_window(mixed, sent, capacity, legacy);
                        assert!(from_mix <= count && count <= capacity);
                        if count == 0 { break; }
                        sent += count as u64;
                        actual += from_mix as u64;
                        assert!(sent <= mixed + 2048);
                        assert_eq!(actual, sent.min(mixed));
                    }
                    assert_eq!(actual, mixed);
                    assert_eq!(sent, mixed + if legacy { 2048 } else { 0 });
                    if legacy { assert_eq!(SOFTWARE.priming(sent.div_ceil(AAC_LC) * AAC_LC, mixed), Some(2048)); }
                }
            }
        }
    }

    fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let data = parts.concat();
        [((data.len() + 8) as u32).to_be_bytes().as_slice(), name, &data].concat()
    }
    fn track(audio: bool) -> Vec<u8> {
        let mut header = vec![0; 24];
        put(&mut header, 20, if audio { 20480 } else { 20000 });
        let mut timing = vec![0; 16];
        put(&mut timing, 4, 1);
        put(&mut timing, 8, 96);
        put(&mut timing, 12, 1024);
        let mut media = [0; 20];
        put(&mut media, 12, 48000);
        put(&mut media, 16, 98304);
        let table = boxed(b"stbl", &[&boxed(b"stsd", &[&[0; 12], b"mp4a"]), &boxed(b"stts", &[&timing])]);
        let kind = if audio { b"soun" } else { b"vide" };
        let details = boxed(b"mdia", &[&boxed(b"mdhd", &[&media]), &boxed(b"hdlr", &[&[0; 8], kind]), &boxed(b"minf", &[&table])]);
        boxed(b"trak", &[&boxed(b"tkhd", &[&header]), &details])
    }
    fn movie() -> Vec<u8> {
        let mut header = [0; 20];
        put(&mut header, 12, 10000);
        put(&mut header, 16, 20480);
        boxed(b"moov", &[&boxed(b"mvhd", &[&header]), &track(true), &track(false)])
    }

    const SOFTWARE: Timing = Timing { android_aac: true, reported: None };

    #[test]
    fn split_first_packet_run_is_accepted_only_at_exact_aac_cadence() {
        let mut table = vec![0; 32];
        put(&mut table, 12, 2);
        put(&mut table, 16, 1);
        put(&mut table, 20, 1024);
        put(&mut table, 24, 95);
        put(&mut table, 28, 1024);
        assert_eq!(decoded_frames(&table), Some(98_304));
        for n in 0..table.len() {
            assert_eq!(decoded_frames(&table[..n]), None);
        }
        for (off, bad) in [(12, u32::MAX), (12, 0), (12, 1), (16, 0), (20, 960), (24, 0), (28, 1023)] {
            let mut invalid = table.clone();
            put(&mut invalid, off, bad);
            assert_eq!(decoded_frames(&invalid), None);
        }
    }

    #[test]
    fn exact_origin_with_reserved_space_and_unchanged_chunks() {
        let source = [movie(), boxed(b"free", &[&[0; 51]]), boxed(b"mdat", &[b"unchanged"])].concat();
        let size = source.len();
        let mut file = Cursor::new(source);
        assert!(align(&mut file, SOFTWARE, 96000).unwrap());
        let bytes = file.get_ref();
        assert_eq!(bytes.len(), size);
        assert!(bytes.ends_with(b"mdatunchanged"));
        let root = 0..get(bytes, 0).unwrap() as usize;
        assert_eq!(get(bytes, root.end), Some(23));
        let header = find(bytes, &root, b"mvhd", 0).unwrap();
        assert_eq!(get(bytes, header.start + 24), Some(20000));
        let audio = find(bytes, &root, b"trak", 0).unwrap();
        let edit = find(bytes, &audio, b"edts", 0).unwrap();
        assert_eq!(get(bytes, edit.start + 24), Some(20000));
        assert_eq!(get(bytes, edit.start + 28), Some(2048));
        assert_eq!(get(bytes, edit.start + 32), Some(65536));
        let once = bytes.clone();
        assert!(!align(&mut file, SOFTWARE, 96000).unwrap());
        assert_eq!(file.into_inner(), once);
    }

    #[test]
    fn declared_delay_and_footer_movie() {
        let source = [boxed(b"mdat", &[b"data"]), movie()].concat();
        let size = source.len();
        let mut file = Cursor::new(source);
        let explicit = Timing { android_aac: false, reported: Some(2112) };
        assert!(align(&mut file, explicit, 96000).unwrap());
        let bytes = file.into_inner();
        assert_eq!(bytes.len(), size + EDIT_BYTES);
        let edit = bytes.windows(4).position(|w| w == b"elst").unwrap();
        assert_eq!(get(&bytes, edit + 16), Some(2112));
        assert_eq!(&bytes[4..12], b"mdatdata");
    }

    #[test]
    fn no_guess_for_unknown_codec_or_bad_layout() {
        assert_eq!(Timing::default().priming(98304, 96000), None);
        assert_eq!(SOFTWARE.priming(96000, 96000), None);
        assert_eq!(SOFTWARE.priming(96000, 100000), None);
        let valid = movie();
        for len in 0..valid.len() {
            let mut file = Cursor::new(valid[..len].to_vec());
            assert!(!align(&mut file, SOFTWARE, 96000).unwrap());
            assert_eq!(file.into_inner(), &valid[..len]);
        }
        let source = [valid, boxed(b"free", &[&[0; 2]]), boxed(b"mdat", &[b"data"])].concat();
        let mut file = Cursor::new(source.clone());
        assert!(!align(&mut file, SOFTWARE, 96000).unwrap());
        assert_eq!(file.into_inner(), source);
    }
}
