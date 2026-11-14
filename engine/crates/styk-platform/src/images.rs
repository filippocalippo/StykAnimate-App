//! The still-picture codecs of `styk_services::images`, through the `image` crate. Worker-only.

use styk_services::files::FileError;
use styk_services::images::{Decoded, Images};

#[derive(Default)]
pub struct LocalImages;

impl Images for LocalImages {
    fn decode_png(&self, bytes: &[u8], max_pixels: u64) -> Result<Decoded, FileError> {
        let invalid = |error: image::ImageError| FileError::Io(error.to_string());
        let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
        let (width, height) = reader.into_dimensions().map_err(invalid)?;
        // The header is read first: a picture larger than asked is refused before its pixels are allocated.
        if u64::from(width) * u64::from(height) > max_pixels { return Err(FileError::TooLarge); }
        let picture = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(invalid)?.into_rgba8();
        Ok(Decoded { width: picture.width(), height: picture.height(), rgba: picture.into_raw() })
    }

    fn encode_png(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, FileError> {
        let picture = image::RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or_else(|| FileError::Io("not a picture".into()))?;
        let mut bytes = Vec::new();
        picture.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|error| FileError::Io(error.to_string()))?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 40])).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    #[test]
    fn a_png_decodes_and_a_larger_one_is_refused_from_its_header() {
        let decoded = LocalImages.decode_png(&png(3, 2), 6).unwrap();
        assert_eq!((decoded.width, decoded.height, &decoded.rgba[..4]), (3, 2, &[10, 20, 30, 40][..]));
        assert_eq!(LocalImages.decode_png(&png(3, 3), 6), Err(FileError::TooLarge));
        assert!(matches!(LocalImages.decode_png(b"not a png", 6), Err(FileError::Io(_))));
    }
}
