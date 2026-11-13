//! Still-picture codecs for the core's lanes (the Library's PNG previews). Called on a worker, never in the interface
//! event loop; `styk-platform` implements them.

use crate::files::FileError;

/// Decoded pixels: straight-alpha RGBA8, row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded { pub width: u32, pub height: u32, pub rgba: Vec<u8> }

pub trait Images: Send + Sync {
    /// A PNG's pixels. Refuses with `TooLarge` before allocating when its header names more than `max_pixels`, and
    /// with `Io` when the bytes are not a PNG it can read.
    fn decode_png(&self, bytes: &[u8], max_pixels: u64) -> Result<Decoded, FileError>;
    /// A PNG of straight-alpha RGBA pixels (`width × height`).
    fn encode_png(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, FileError>;
}

/// A codec for tests: its "PNG" is the PNG signature, the width and height as little-endian `u32`s, then the RGBA bytes.
pub mod fake {
    use super::*;

    pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

    #[derive(Default)]
    pub struct RawImages;

    /// The test codec's bytes for a picture of `width × height` filled with `rgba`.
    pub fn encode(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        for _ in 0..u64::from(width) * u64::from(height) { bytes.extend_from_slice(&rgba); }
        bytes
    }

    impl Images for RawImages {
        fn decode_png(&self, bytes: &[u8], max_pixels: u64) -> Result<Decoded, FileError> {
            let invalid = || FileError::Io("not a picture".into());
            if bytes.len() < 16 || bytes[..8] != SIGNATURE { return Err(invalid()); }
            let side = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            let (width, height) = (side(8), side(12));
            if u64::from(width) * u64::from(height) > max_pixels { return Err(FileError::TooLarge); }
            let rgba = bytes[16..].to_vec();
            if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 { return Err(invalid()); }
            Ok(Decoded { width, height, rgba })
        }
        fn encode_png(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, FileError> {
            if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 { return Err(FileError::Io("not a picture".into())); }
            let mut bytes = SIGNATURE.to_vec();
            bytes.extend_from_slice(&width.to_le_bytes());
            bytes.extend_from_slice(&height.to_le_bytes());
            bytes.extend_from_slice(rgba);
            Ok(bytes)
        }
    }
}
