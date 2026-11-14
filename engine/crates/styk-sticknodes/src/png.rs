//! `encodePNGPortable` of `png-browser.mjs`: raw RGB or RGBA pixels as a lossless PNG (no filtering, one IDAT), compressed
//! as `CompressionStream('deflate')` compresses them in Node, Chrome and Electron, so the bytes are the JavaScript's.

use crate::error::{Refusal, Result};

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = styk_zlib::crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

pub(crate) fn encode(width: usize, height: usize, channels: usize, pixels: &[u8]) -> Result<Vec<u8>> {
    if width < 1 || height < 1 || !(channels == 3 || channels == 4) || pixels.len() != width * height * channels {
        return Err(Refusal::Error { name: "RangeError".into(), message: "Invalid RGB/RGBA image dimensions.".into() });
    }
    let stride = width * channels;
    let mut scan = vec![0u8; (stride + 1) * height];
    for (row, line) in pixels.chunks_exact(stride).enumerate() {
        scan[row * (stride + 1) + 1..(row + 1) * (stride + 1)].copy_from_slice(line);
    }
    let compressed = styk_zlib::compress_chromium(&scan);
    drop(scan);
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&(width as u32).to_be_bytes());
    header[4..8].copy_from_slice(&(height as u32).to_be_bytes());
    header[8] = 8;
    header[9] = if channels == 4 { 6 } else { 2 };
    let mut out = Vec::with_capacity(compressed.len() + 57);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &compressed);
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}
