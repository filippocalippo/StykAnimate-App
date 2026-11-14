//! zlib streams, with the reference library's exact behaviour (zlib 1.3.1).
//!
//! Two kinds of contract depend on the reference implementation:
//!
//! - **Writing**: bytes another program wrote with zlib must be written again
//!   identically (a Pivot file is the bytes Python's `zlib.compress` produced, a
//!   picture inside an imported Stick Nodes file the PNG Node's `CompressionStream`
//!   produced). [`compress`] ports zlib's level-6 `deflate_slow` and its block and
//!   Huffman-tree decisions, so the output is bit-identical.
//! - **Reading**: a damaged stream must fail with zlib's diagnosis (`invalid
//!   distance too far back`, `incorrect data check`, ...), which the app reports.
//!   [`inflate`] and its relatives detect the same conditions in the same order and
//!   return zlib's message; each caller words it as its platform does.
//!
//! Plain Rust with no dependencies: it builds for every target the engine does.

mod checksum;
mod deflate;
mod inflate;

pub use checksum::{adler32, crc32};
pub use deflate::{compress, compress_chromium};
pub use inflate::{Failure, Inflated, StreamEnd, inflate, inflate_gzip_into, inflate_raw_into, inflate_zlib_into};
