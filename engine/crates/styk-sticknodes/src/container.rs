//! A standalone figure's container (`unwrapContainer` and `decodeFile` of `decoder.mjs`): raw, or a zlib or gzip stream
//! found within the first 4 KiB, read big-endian and, failing that, little-endian.

use sha2::{Digest, Sha256};

use crate::error::{Refusal, Result, decode};
use crate::inflate::{self, Format};
use crate::nodes::{self, Figure};

/// `LIMITS.signatureScan`: how far into a file a compressed stream may start.
const SIGNATURE_SCAN: usize = 4096;
/// Compressed streams tried before the bytes are taken as they are.
const MAX_ATTEMPTS: usize = 32;

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn zlib_header(b: &[u8], i: usize) -> bool {
    i + 2 <= b.len() && b[i] & 15 == 8 && b[i] >> 4 <= 7 && ((b[i] as u32) << 8 | b[i + 1] as u32) % 31 == 0 && b[i + 1] & 32 == 0
}

fn signature_at(b: &[u8], i: usize) -> Option<Format> {
    if b.get(i) == Some(&0x1f) && b.get(i + 1) == Some(&0x8b) && b.get(i + 2) == Some(&8) {
        return Some(Format::Gzip);
    }
    zlib_header(b, i).then_some(Format::Zlib)
}

/// `unwrapContainer(bytes, {preferRawNodes: true})`: the payload a figure file holds.
fn unwrap(bytes: &[u8], max_output: usize) -> Vec<u8> {
    // A recognizable raw figure first: byte patterns inside a figure are not compression headers.
    if bytes.len() >= 16 {
        let version = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let root = if version >= 403 { 16 } else { 12 };
        if version >= 160 && signature_at(bytes, 0).is_none() && bytes[root] == 255 {
            return bytes.to_vec();
        }
    }
    let scan = (bytes.len() as i64 - 2).min(SIGNATURE_SCAN as i64);
    let mut tried = 0;
    let mut i = 0i64;
    while i <= scan {
        let at = i as usize;
        i += 1;
        let Some(format) = signature_at(bytes, at) else { continue };
        tried += 1;
        if tried > MAX_ATTEMPTS {
            break;
        }
        if let Ok(payload) = inflate::inflate(&bytes[at..], format, max_output) {
            return payload;
        }
    }
    bytes.to_vec()
}

pub(crate) struct FigureReport {
    pub payload: Vec<u8>,
    pub sha256: String,
    /// The figure, or why neither byte order reads (as `openDocument` rethrows it: code, message and offset).
    pub figure: Result<Figure>,
}

/// `decodeFile(bytes, '….nodes')`: the payload and the figure it holds.
pub(crate) fn decode_figure(bytes: &[u8], max_output: usize) -> Result<FigureReport> {
    let payload = unwrap(bytes, max_output);
    let sha256 = sha256_hex(bytes);
    let mut errors = Vec::new();
    for little_endian in [false, true] {
        match nodes::parse(&payload, nodes::Options { offset: 0, little_endian, embedded: false }) {
            Ok(figure) => return Ok(FigureReport { payload, sha256, figure: Ok(figure) }),
            Err(error) => errors.push(error),
        }
    }
    // The first failure that is not about the version or the byte order explains best why the figure does not read.
    let chosen = errors
        .iter()
        .find(|e| !matches!(e.code(), Some("INVALID_VERSION") | Some("LEGACY_ENDIAN")))
        .unwrap_or(&errors[0])
        .clone();
    let figure = Err(match chosen {
        Refusal::Decode(error) => decode(&error.code, error.message, error.offset, ""),
        other => other,
    });
    Ok(FigureReport { payload, sha256, figure })
}
