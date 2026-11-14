//! The grid of a block layer and every algorithm on it (`docs/engine/blocks.md`).
//!
//! A [`World`] is a sparse set of chunks of 64 by 64 cells. A chunk is an `Arc` shared copy-on-write: cloning a world
//! clones the handles, an edit copies only the chunks it changes, and a chunk that becomes empty is dropped. Two
//! worlds are compared chunk by chunk by identity first, so worlds that share most of their chunks (the keys of one
//! layer, a history entry and the state it replaced) compare in the time of what differs.
//!
//! A cell holds 0 for empty, otherwise a palette index plus one. This crate knows nothing of the palette, documents,
//! drawing or the interface: the typed view (`styk-eval`) and the commands (`styk-edit`) call it.
//!
//! Every edit is atomic: it either applies whole and returns what changed ([`Edit`]: each changed chunk before and
//! after), or fails with an [`Error`] that names the limit it would break and leaves the world as it was.

mod builder;
mod cell;
mod edit;
mod forward;
mod geometry;
mod packed;
mod stored;
mod world;

pub use builder::Builder;
pub use cell::{Cell, CellRect, ChunkKey, ChunkRange};
pub use edit::{Flip, Move, Overlay};
pub use forward::{CellChange, ChunkDiff, chunk_diff};
pub use geometry::{Grid, Rect};
pub use packed::{PACKED_MAGIC, packed_len};
pub use stored::{Stored, stored_keys};
pub use world::{Chunk, ChunkChange, Edit, World};

/// Cells along each side of a chunk.
pub const CHUNK_SIZE: i32 = 64;
/// Cells in a chunk.
pub const CHUNK_CELLS: usize = 4096;
/// Chunk coordinates lie in `-CHUNK_LIMIT .. CHUNK_LIMIT` on both axes, so cell coordinates lie in
/// `-65,536 .. 65,536` and every cell corner times the largest cell size stays within 2²³, exact in `f32`.
pub const CHUNK_LIMIT: i32 = 1024;
/// The lowest and highest cell coordinate a world can hold.
pub const CELL_MIN: i32 = -CHUNK_LIMIT * CHUNK_SIZE;
pub const CELL_MAX: i32 = CHUNK_LIMIT * CHUNK_SIZE - 1;
/// Chunks a world can hold: 4,194,304 cells.
pub const MAX_CHUNKS: usize = 1024;
/// The largest cell value: the palette holds at most 4,095 entries.
pub const MAX_VALUE: u16 = 4095;
/// Cells a flood fill may change.
pub const FILL_CAP: usize = 65_536;
/// Cells a rectangle may be read or moved as at once: as many as a full world holds.
pub const MAX_RECT_CELLS: u64 = (MAX_CHUNKS * CHUNK_CELLS) as u64;
/// Cell sizes in scene units.
pub const MIN_CELL_SIZE: i32 = 4;
pub const MAX_CELL_SIZE: i32 = 128;

/// Why an operation was refused. The world is unchanged whenever one is returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A cell outside `CELL_MIN ..= CELL_MAX`.
    CellOutOfRange { x: i64, y: i64 },
    /// A chunk coordinate outside `-CHUNK_LIMIT .. CHUNK_LIMIT`.
    ChunkOutOfRange { cx: i64, cy: i64 },
    /// The world would hold more than `MAX_CHUNKS` chunks.
    TooManyChunks { limit: usize },
    /// A cell value above the largest allowed (`MAX_VALUE`, or the palette's length when reading a stored world).
    ValueOutOfRange { value: u32, max: u16 },
    /// A flood fill would change more than its cap; nothing was filled.
    FillTooLarge { cap: usize },
    /// A rectangle larger than `MAX_RECT_CELLS`.
    RectTooLarge { cells: u64, limit: u64 },
    /// A cell size outside `MIN_CELL_SIZE ..= MAX_CELL_SIZE`.
    CellSizeOutOfRange { cell: i64 },
    /// Replacing empty cells, which would fill the whole plane.
    ReplaceEmpty,
    /// The stored form is malformed: `what` says how, `index` names the chunk (or the number in `at`).
    Stored { what: &'static str, index: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::CellOutOfRange { x, y } => {
                write!(f, "cell ({x}, {y}) is outside the world (cells {CELL_MIN} to {CELL_MAX})")
            }
            Error::ChunkOutOfRange { cx, cy } => {
                write!(f, "chunk ({cx}, {cy}) is outside the world (chunks {} to {})", -CHUNK_LIMIT, CHUNK_LIMIT - 1)
            }
            Error::TooManyChunks { limit } => write!(f, "a world holds at most {limit} chunks"),
            Error::ValueOutOfRange { value, max } => {
                write!(f, "cell value {value} is above the largest, {max}")
            }
            Error::FillTooLarge { cap } => write!(f, "the area to fill is larger than {cap} cells"),
            Error::RectTooLarge { cells, limit } => {
                write!(f, "a rectangle of {cells} cells is larger than {limit}")
            }
            Error::CellSizeOutOfRange { cell } => {
                write!(f, "cell size {cell} is outside {MIN_CELL_SIZE} to {MAX_CELL_SIZE}")
            }
            Error::ReplaceEmpty => write!(f, "empty cells cannot be replaced"),
            Error::Stored { what, index } => write!(f, "stored world: {what} (at {index})"),
        }
    }
}

impl std::error::Error for Error {}

fn check_value(value: u16) -> Result<(), Error> {
    if value > MAX_VALUE { Err(Error::ValueOutOfRange { value: value as u32, max: MAX_VALUE }) } else { Ok(()) }
}
