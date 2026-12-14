//! What crosses between the application core and Kotlin, written once (docs/ANDROID.md, "The Kotlin API").
//!
//! Plain data with no dependency: `styk-android` encodes facts and decodes messages by it, and `cargo xtask android
//! generate` reads these same files (through `#[path]`) to write the Kotlin readers and writers, one file per part, into
//! `android/styk/src/main/kotlin/com/stykanimate/engine/generated/`; `cargo xtask android check` fails when one of them is
//! stale. [`hash`] covers every part and is written into the Kotlin side and compared when the library loads, so a Kotlin
//! side generated from another schema fails to load instead of misreading.
//!
//! **Parts.** Each file here is one *part*: the facts of one area of the interface (at most one *section*, the buffer the
//! core publishes for it), the records they are made of, and the *messages* a screen sends about it. Adding an area is
//! adding a file here, its encoder in `app/facts/`, its handler in `app/incoming/`, and one line in [`PARTS`] (and in the
//! two lists beside the encoders and handlers): no shared file is edited otherwise.
//!
//! **Numbers.** A part owns a *block*, given once in the table below and never reused: its section's index is the block,
//! and its messages' codes are `block × 100 + 1`, `+ 2`, … in the order the file lists them (so a message is added at the
//! end of its file, never between two). Take the next free block for a new area and add it to the table in the same
//! commit; two agents never pick the same number because a block names its area.
//!
//! | block | part         | section    | what                                                        |
//! | ----- | ------------ | ---------- | ----------------------------------------------------------- |
//! | 0     | `core`       | —          | the core itself: language, the test clock, a held turn       |
//! | 1     | `registry`   | `registry` | the commands, their labels and states; running one          |
//! | 2     | `documents`  | `documents`| open projects; opening, creating, switching                  |
//! | 3     | `playhead`   | `playhead` | the frame on show and playback                               |
//! | 4     | `selection`  | `selection`| the selection and the Properties panel                       |
//! | 5     | `timeline`   | `timeline` | the timeline's window of rows and frames                     |
//! | 6     | `notices`    | `notices`  | what the person is told                                      |
//! | 7     | `dialogs`    | `dialogs`  | file pickers the core asks for                               |
//! | 8     | `jobs`       | `jobs`     | work in progress: opening, saving, exporting                 |
//! | 9     | `stage`      | `stage`    | the stage's view; pointers, touch, pinch, the modifier dock  |
//! | 10    | `lifecycle`  | —          | the app in the background, memory pressure                   |
//! | 11–19 | reserved     |            | Draw 11, Build 12, Export 13, Import 14, Home 15, Settings 16, Text 17, Sound 18, Effects 19 |
//! | 12    | `build`      | `build`    | Build: Structure, tools, aids, the overlay, the rig, the menu, Test rig |
//! | 15    | `home`       | `home`     | Home's project list: scopes, search, cards; arranging it     |
//! | 16    | `settings`   | `settings` | the front-end preferences; setting any setting               |
//! | 18    | `sound`      | `sound`    | Audio mixer: track/clip edits and paged waveform peaks       |
//! | 19    | `effects`    | `effects`  | effect lanes on the timeline, the Effects tab, an effect's values, adding one |
//! | 20    | `editor`     | `editor`   | the editor's chrome: Undo and Redo, the gesture label, the frame box |
//! | 21    | `strip`      | `strip`    | the frames strip's cards in the timeline window's frames     |
//! | 24    | `properties` | `properties`| movieclips (the dialog, the scope path) and what Properties adds: rename, buttons, the Background dialog |
//! | 25    | `tools`      | `tools`    | All tools: the palette's groups, search and recent commands  |
//! | 40    | `share`      | `share`    | Share: an export into the app's storage, its progress, the file it made (U5) |
//! | 41    | `recovery`   | `recovery` | the unsaved work an earlier run left: the offer, its copies (U5, until S's block 33) |
//!
//! **Layout.** A record is its fields one after the other, little-endian, unaligned, with no padding; a string is its UTF-8
//! bytes elsewhere in the same buffer, a list its records one after the other there, each a `u32` offset and a `u32` count
//! in the record. A section is one buffer whose root record starts at offset 0; the core publishes each section anew only
//! when its bytes changed. A message is one record Kotlin sends, preceded by its code and length ([`MESSAGE_HEADER`]).

pub mod build;
pub mod core;
pub mod dialogs;
pub mod documents;
pub mod editor;
pub mod effects;
pub mod home;
pub mod jobs;
pub mod lifecycle;
pub mod notices;
pub mod playhead;
pub mod properties;
pub mod registry;
pub mod selection;
pub mod recovery;
pub mod settings;
pub mod share;
pub mod sound;
pub mod stage;
pub mod strip;
pub mod timeline;
pub mod tools;

/// Every part, by block.
pub const PARTS: &[&Part] = &[
    &core::PART,
    &registry::PART,
    &documents::PART,
    &playhead::PART,
    &selection::PART,
    &timeline::PART,
    &notices::PART,
    &dialogs::PART,
    &jobs::PART,
    &stage::PART,
    &lifecycle::PART,
    &build::PART,
    &home::PART,
    &settings::PART,
    &sound::PART,
    &effects::PART,
    &editor::PART,
    &strip::PART,
    &properties::PART,
    &tools::PART,
    &share::PART,
    &recovery::PART,
];

/// A field's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    U8,
    U16,
    U32,
    I32,
    U64,
    F32,
    F64,
    /// UTF-8: an offset and a byte length.
    Str,
    /// Records of the named type: an offset and a count.
    List(&'static str),
}

impl Kind {
    /// Bytes the field takes in its record.
    pub const fn size(self) -> usize {
        match self {
            Kind::Bool | Kind::U8 => 1,
            Kind::U16 => 2,
            Kind::U32 | Kind::I32 | Kind::F32 => 4,
            Kind::U64 | Kind::F64 | Kind::Str | Kind::List(_) => 8,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Kind::Bool => "bool",
            Kind::U8 => "u8",
            Kind::U16 => "u16",
            Kind::U32 => "u32",
            Kind::I32 => "i32",
            Kind::U64 => "u64",
            Kind::F32 => "f32",
            Kind::F64 => "f64",
            Kind::Str => "str",
            Kind::List(of) => of,
        }
    }
}

pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    pub doc: &'static str,
}

pub struct Record {
    pub name: &'static str,
    pub doc: &'static str,
    pub fields: &'static [Field],
}

impl Record {
    /// Bytes one record takes.
    pub const fn size(&self) -> usize {
        let mut total = 0;
        let mut i = 0;
        while i < self.fields.len() {
            total += self.fields[i].kind.size();
            i += 1;
        }
        total
    }

    /// Where field `index` starts in the record.
    pub const fn offset(&self, index: usize) -> usize {
        let mut total = 0;
        let mut i = 0;
        while i < index {
            total += self.fields[i].kind.size();
            i += 1;
        }
        total
    }
}

/// One part: an area's section, its records and its messages.
pub struct Part {
    /// The file's name: what the Kotlin file and the encoder and handler are named after.
    pub name: &'static str,
    /// Its number in the table above: the section's index and the first hundred of its message codes.
    pub block: u16,
    pub doc: &'static str,
    /// The root record of the section the core publishes for this part, if it has one.
    pub section: Option<&'static str>,
    /// The section's records and any other the part's messages or samples use. Names are unique across parts.
    pub records: &'static [Record],
    /// The records Kotlin sends, in code order: the first is `block × 100 + 1`.
    pub messages: &'static [&'static str],
}

impl Part {
    /// The code of the message whose record is `name`.
    pub fn code(&self, name: &str) -> Option<u16> {
        self.messages.iter().position(|message| *message == name).map(|index| self.block * 100 + index as u16 + 1)
    }
}

pub const fn f(name: &'static str, kind: Kind, doc: &'static str) -> Field {
    Field { name, kind, doc }
}

/// Bytes before a message's record: its code (`u16`), two unused bytes, and the length of record and strings (`u32`).
pub const MESSAGE_HEADER: usize = 8;

/// Sections a snapshot holds: one per block up to the highest that has one (blocks without a section stay empty).
pub fn section_count() -> usize {
    PARTS.iter().filter(|part| part.section.is_some()).map(|part| usize::from(part.block) + 1).max().unwrap_or(0)
}

pub fn record(name: &str) -> Option<&'static Record> {
    PARTS.iter().flat_map(|part| part.records.iter()).find(|record| record.name == name)
}

/// The part and record a message code names.
pub fn message(code: u16) -> Option<(&'static Part, &'static Record)> {
    let part = *PARTS.iter().find(|part| part.block == code / 100)?;
    let name = part.messages.get(usize::from(code % 100).checked_sub(1)?)?;
    Some((part, record(name)?))
}

/// The part whose section has index `index`.
pub fn section(index: usize) -> Option<&'static Part> {
    PARTS.iter().find(|part| part.section.is_some() && usize::from(part.block) == index).copied()
}

/// A digest of everything that decides the bytes (names, kinds, blocks, order): FNV-1a, 64 bits.
pub fn hash() -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for part in PARTS {
        eat(part.name.as_bytes());
        eat(&part.block.to_le_bytes());
        eat(part.section.unwrap_or("").as_bytes());
        for record in part.records {
            eat(record.name.as_bytes());
            for field in record.fields {
                eat(field.name.as_bytes());
                eat(field.kind.name().as_bytes());
            }
        }
        for message in part.messages {
            eat(message.as_bytes());
        }
    }
    hash
}
