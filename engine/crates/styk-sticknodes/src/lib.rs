//! Stick Nodes import: `.nodes` figures, `.nodemc` movie clips, `.stknds` projects and ZIP archives of them, decoded into
//! the StykAnimate document the app opens (docs/sticknodes-import.md).
//!
//! This is the app's importer: the JavaScript one (`src/sticknodes/adapter.mjs` and `src/sticknodes/decoder/`) in Rust, which
//! replaced it after giving the same result for every file: the same document JSON byte for byte (geometry through `styk-math`, pictures compressed as
//! Chromium's zlib compresses them, numbers and key order through `styk_doc`), the same warnings, and the same refusals
//! with the same messages. Bytes in, a result out: no files, threads or clocks, and every count, size and nesting a file
//! claims is checked against the JavaScript's limits before memory is spent on it.
//!
//! Text in a project becomes text figures with outlines from a font; this crate holds no font and no outline compiler.
//! A caller supplies them through [`TextFigures`] (the app's text compiler, which `styk-core` ports from
//! `src/text-authoring.mjs`). [`PlaceholderText`] stands in where no compiler is at hand, for tools.
//!
//! Format research based on sticknodes-rs (MIT), copyright 2025 vinceTheProgrammer; no Stick Nodes application code is
//! included. The notices are in THIRD_PARTY_NOTICES.md.

mod adapter;
mod archive;
mod binary;
mod color;
mod container;
mod error;
mod geometry;
mod inflate;
mod layout;
mod nodes;
mod out;
mod png;
mod project;

pub use archive::is_zip;
pub use error::{DecodeError, Refusal};
use styk_doc::Value;

/// The file extensions this importer opens (`STICKNODES_EXTENSIONS`).
pub const EXTENSIONS: [&str; 4] = ["nodes", "nodemc", "stknds", "zip"];

/// Whether a file name is one this importer opens (`/\.(nodes|nodemc|stknds|zip)$/i`).
pub fn handles(filename: &str) -> bool {
    EXTENSIONS.iter().any(|extension| project::ends_with_ignore_case(filename, &format!(".{extension}")))
}

/// Text figures for the texts of a project (`createTextFigure` with the app's bundled Noto Sans).
pub trait TextFigures {
    /// Whether the font has a glyph for `c` (opentype.js `charToGlyphIndex(c)` is not 0). Asked only for characters of the
    /// Basic Multilingual Plane other than line breaks; the importer shows the others as `?`.
    fn has_glyph(&mut self, c: char) -> Result<bool, Refusal>;

    /// The figure definition `createTextFigure({text, fontSize: 48, color: [0, 0, 0], name, figureTypeId})` returns:
    /// `text` is what remains of the source text once missing glyphs are `?`, `name` its first fifty UTF-16 units.
    fn figure(&mut self, text: &str, name: &str, figure_type_id: u32) -> Result<Value, Refusal>;
}

/// A stand-in text source for tools with no font: every glyph exists, and each text becomes an empty figure whose
/// `_styk.placeholderText` holds its text. Documents made with it are not the app's.
pub struct PlaceholderText;

impl TextFigures for PlaceholderText {
    fn has_glyph(&mut self, _: char) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn figure(&mut self, text: &str, name: &str, figure_type_id: u32) -> Result<Value, Refusal> {
        let segment = out::obj(&[
            ("segment_id", out::num(1.0)),
            ("parent_id", out::num(0.0)),
            ("length", out::num(0.0)),
            ("angle_rad", out::num(0.0)),
            ("primitive_code", out::num(5.0)),
            ("segment_type", out::text("text")),
            ("segment_kind", out::text("text")),
        ]);
        Ok(out::obj(&[
            ("figure_type_id", out::num(figure_type_id as f64)),
            ("name", out::text(name)),
            ("segment_count", out::num(1.0)),
            ("segments", out::arr(vec![segment])),
            ("polyfills", out::arr(Vec::new())),
            ("image_assets", out::arr(Vec::new())),
            ("text_assets", out::arr(Vec::new())),
            ("_styk", out::obj(&[("placeholderText", out::text(text))])),
        ]))
    }
}

/// How an import runs.
pub struct Options<'a> {
    /// For an archive: the entry to import, by its index among [`Imported::Archive`]'s entries. `None` lists them.
    pub entry: Option<usize>,
    pub text: &'a mut dyn TextFigures,
    /// Asked between steps; `true` ends the import with [`Refusal::Cancelled`].
    pub cancelled: &'a dyn Fn() -> bool,
    /// The phase and the fraction done, now and then.
    pub progress: &'a mut dyn FnMut(&str, f64),
}

/// An entry of an archive, as the app's chooser lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub index: usize,
    pub name: String,
    /// Its size once inflated.
    pub bytes: usize,
}

/// What a file imports as.
#[derive(Clone, Debug)]
pub enum Imported {
    /// A document to insert or open: `kind` is `stkz` (a figure to insert), `stykmov` (a movie clip to insert) or
    /// `styk` (a project to open). `warnings` is the list of `{code, message}` the document also carries in
    /// `_styk.sticknodes.warnings`; `document_bytes` the transport estimate the app reports.
    Document { kind: &'static str, filename: String, document: Value, warnings: Value, document_bytes: usize },
    /// An archive: the Stick Nodes files in it, to choose from.
    Archive { filename: String, entries: Vec<ArchiveEntry> },
}

/// `importStickNodes(bytes, {filename, entryIndex})`: decodes a Stick Nodes file (chosen by its name, or recognised as
/// a ZIP by its first bytes) into the document the app opens, or lists the files of an archive.
pub fn import(bytes: &[u8], filename: &str, options: Options) -> Result<Imported, Refusal> {
    let Options { entry, text, cancelled, progress } = options;
    let mut run = project::Run { cancelled, progress };
    run.check()?;
    if project::ends_with_ignore_case(filename, ".zip") || is_zip(bytes) {
        let entries: Vec<archive::Entry> = archive::unpack(bytes, &run)?.into_iter().filter(|e| is_sticknodes_entry(&e.name)).collect();
        if entries.is_empty() {
            return Err(Refusal::message_key("errors.adapter.theZipContainsNoStickNodesFiguresMovie", "The ZIP contains no Stick Nodes figures, movie clips or projects."));
        }
        let Some(index) = entry else {
            let entries = entries.iter().enumerate().map(|(index, e)| ArchiveEntry { index, name: e.name.clone(), bytes: e.bytes.len() }).collect();
            return Ok(Imported::Archive { filename: filename.to_string(), entries });
        };
        let Some(chosen) = entries.get(index) else {
            return Err(Refusal::message_key("errors.adapter.chooseAValidZipAsset", "Choose a valid ZIP asset."));
        };
        return import(&chosen.bytes, &chosen.name, Options { entry: None, text, cancelled, progress: run.progress });
    }
    let document = project::open_document(bytes, filename, &mut run)?;
    let converted = adapter::convert(&document, filename, text, &mut run)?;
    Ok(Imported::Document {
        kind: converted.kind,
        filename: filename.to_string(),
        document: converted.document,
        warnings: converted.warnings,
        document_bytes: converted.document_bytes,
    })
}

fn is_sticknodes_entry(name: &str) -> bool {
    [".nodes", ".nodemc", ".stknds"].iter().any(|suffix| project::ends_with_ignore_case(name, suffix))
}
