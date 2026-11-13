//! zlib streams, with the reference library's exact behaviour (`styk-zlib`).
//!
//! Pivot files are zlib streams, and two contracts depend on the reference
//! implementation (zlib 1.3.1, the one CPython links):
//!
//! - **Writing**: an exported file must be the bytes Python's `zlib.compress`
//!   produced. [`compress`] is bit-identical.
//! - **Reading**: a damaged stream must fail with zlib's diagnosis, which the
//!   Python service reports verbatim as its `zlib.error` text. [`inflate`] gives it.

pub(crate) use styk_zlib::{Inflated, StreamEnd, compress, crc32};

/// `zlib.decompressobj().decompress(data, limit)`: the output, or the text of the `zlib.error` Python raises.
pub(crate) fn inflate(input: &[u8], limit: usize) -> Result<Inflated, String> {
    styk_zlib::inflate(input, limit).map_err(|failure| match failure {
        styk_zlib::Failure::Data(message) => format!("Error -3 while decompressing data: {message}"),
        styk_zlib::Failure::NeedDictionary => "Error 2 while decompressing data".to_string(),
    })
}
