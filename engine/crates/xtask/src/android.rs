//! `android generate | check`: the Kotlin side of what crosses between the application core and Kotlin, generated from the
//! one schema (`engine/crates/styk-android/src/schema/`, included here as source, as the engine shares
//! `shared/native_gpu_policy.rs`), into `android/styk/src/main/kotlin/com/stykanimate/engine/generated/`:
//!
//! - `Wire.kt`: the schema's hash (the library compares it when it loads), the base of the readers and of the message
//!   batch, and `Facts`, every section as typed values, with the `FactsDecoder` that decodes only what changed;
//! - `Preferences.kt`: the front-end preferences' typed keys, from `styk-core/src/settings/frontend.rs`
//!   ([`crate::android_preferences`]);
//! - one `<Part>Wire.kt` per part of the schema: for each record a reader that reads in place (`…View`: nothing allocated
//!   but the strings a caller reads) and an immutable value (a data class with the same fields); for each message a writer
//!   (an extension of `WireMessages`); for a record of samples a batch writer; the part's numbers.
//!
//! `check` fails when a file is stale, missing, or left over from a part that no longer exists.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../../styk-android/src/schema/mod.rs"]
mod schema;

use schema::{Kind, Part, Record};

const FOLDER: &str = "android/styk/src/main/kotlin/com/stykanimate/engine/generated";

fn folder(root: &Path) -> PathBuf {
    root.join(FOLDER)
}

pub fn generate(root: &Path) -> Result<(), String> {
    let folder = folder(root);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let files = files();
    for (name, text) in &files {
        let path = folder.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for stale in leftovers(&folder, &files) {
        std::fs::remove_file(folder.join(&stale)).map_err(|e| format!("{stale}: {e}"))?;
        println!("removed {FOLDER}/{stale}");
    }
    println!("wrote {} files into {FOLDER}", files.len());
    // The design system's icons as drawables.
    let drawables = crate::android_icons::drawables()?;
    let res = root.join(crate::android_icons::FOLDER);
    std::fs::create_dir_all(&res).map_err(|e| format!("{}: {e}", res.display()))?;
    for (name, text) in &drawables {
        std::fs::write(res.join(name), text).map_err(|e| format!("{name}: {e}"))?;
    }
    for stale in crate::android_icons::leftovers(root, &drawables) {
        std::fs::remove_file(&stale).map_err(|e| format!("{}: {e}", stale.display()))?;
    }
    println!("wrote {} icons into {}", drawables.len(), crate::android_icons::FOLDER);
    Ok(())
}

pub fn check(root: &Path) -> Result<(), String> {
    let folder = folder(root);
    let files = files();
    let mut problems = Vec::new();
    for (name, text) in &files {
        let found = std::fs::read_to_string(folder.join(name)).map(|found| found.replace("\r\n", "\n"));
        match found {
            Ok(found) if found == *text => {}
            Ok(_) => problems.push(format!("{name} is stale")),
            Err(_) => problems.push(format!("{name} is missing")),
        }
    }
    for stale in leftovers(&folder, &files) {
        problems.push(format!("{stale} belongs to no part of the schema"));
    }
    let drawables = crate::android_icons::drawables()?;
    let res = root.join(crate::android_icons::FOLDER);
    for (name, text) in &drawables {
        match std::fs::read_to_string(res.join(name)).map(|found| found.replace("\r\n", "\n")) {
            Ok(found) if found == *text => {}
            Ok(_) => problems.push(format!("the icon {name} is stale")),
            Err(_) => problems.push(format!("the icon {name} is missing")),
        }
    }
    for stale in crate::android_icons::leftovers(root, &drawables) {
        problems.push(format!("{} is no glyph's", stale.display()));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("{FOLDER}: {}: run `cargo xtask android generate` (from engine/) and commit the result", problems.join(", ")))
    }
}

/// Kotlin files in the folder that the schema no longer makes (the design tokens there are `design generate`'s).
fn leftovers(folder: &Path, files: &[(String, String)]) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".kt") && !files.iter().any(|(made, _)| made == name) && !crate::tokens::KOTLIN_FILE.ends_with(&format!("/{name}")))
        .collect();
    out.sort();
    out
}

/// Every generated file: its name in the folder and its text.
pub fn files() -> Vec<(String, String)> {
    let mut out = vec![("Wire.kt".to_string(), wire()), ("Icons.kt".to_string(), crate::android_icons::kotlin()), ("Preferences.kt".to_string(), crate::android_preferences::kotlin())];
    for part in schema::PARTS {
        out.push((format!("{}Wire.kt", pascal(part.name)), part_file(part)));
    }
    out
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn pascal(name: &str) -> String {
    let camel = camel(name);
    let mut chars = camel.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn lower_first(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn screaming(name: &str) -> String {
    let mut out = String::new();
    for (index, c) in name.chars().enumerate() {
        if c.is_uppercase() && index > 0 {
            out.push('_');
        }
        out.extend(c.to_uppercase());
    }
    out
}

/// Kotlin keywords a field could be named after.
fn ident(name: &str) -> String {
    let name = camel(name);
    match name.as_str() {
        "in" | "is" | "as" | "fun" | "val" | "var" | "when" | "object" | "class" | "interface" | "package" | "return" | "this" | "super" | "typeof" | "typealias" => format!("`{name}`"),
        _ => name,
    }
}

fn kotlin_type(kind: Kind) -> String {
    match kind {
        Kind::Bool => "Boolean".into(),
        Kind::U8 | Kind::U16 | Kind::U32 | Kind::I32 => "Int".into(),
        Kind::U64 => "Long".into(),
        Kind::F32 => "Float".into(),
        Kind::F64 => "Double".into(),
        Kind::Str => "String".into(),
        Kind::List(of) => format!("List<{of}>"),
    }
}

fn empty_value(kind: Kind) -> &'static str {
    match kind {
        Kind::Bool => "false",
        Kind::U8 | Kind::U16 | Kind::U32 | Kind::I32 => "0",
        Kind::U64 => "0L",
        Kind::F32 => "0f",
        Kind::F64 => "0.0",
        Kind::Str => "\"\"",
        Kind::List(_) => "emptyList()",
    }
}

fn getter(kind: Kind, offset: usize) -> String {
    match kind {
        Kind::Bool => format!("bool({offset})"),
        Kind::U8 => format!("u8({offset})"),
        Kind::U16 => format!("u16({offset})"),
        Kind::U32 | Kind::I32 => format!("i32({offset})"),
        Kind::U64 => format!("i64({offset})"),
        Kind::F32 => format!("f32({offset})"),
        Kind::F64 => format!("f64({offset})"),
        Kind::Str => format!("str({offset})"),
        Kind::List(_) => unreachable!("a list is read through its accessors"),
    }
}

fn putter(kind: Kind, at: &str, value: &str) -> String {
    match kind {
        Kind::Bool => format!("buffer.put({at}, if ({value}) 1 else 0)"),
        Kind::U8 => format!("buffer.put({at}, {value}.toByte())"),
        Kind::U16 => format!("buffer.putShort({at}, {value}.toShort())"),
        Kind::U32 | Kind::I32 => format!("buffer.putInt({at}, {value})"),
        Kind::U64 => format!("buffer.putLong({at}, {value})"),
        Kind::F32 => format!("buffer.putFloat({at}, {value})"),
        Kind::F64 => format!("buffer.putDouble({at}, {value})"),
        Kind::Str => format!("putStr({at}, start, {value})"),
        Kind::List(_) => unreachable!("messages carry no lists"),
    }
}

/// A record's field kinds, comma-separated ("str,f64,list").
fn kinds(record: &Record) -> String {
    record.fields.iter().map(|field| if matches!(field.kind, Kind::List(_)) { "list" } else { field.kind.name() }).collect::<Vec<_>>().join(",")
}

fn doc(out: &mut String, indent: &str, text: &str) {
    if !text.is_empty() {
        let _ = writeln!(out, "{indent}/** {} */", text.replace("*/", "* /"));
    }
}

/// The records reachable from a section's root, in any part: those are read.
fn read_records() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = schema::PARTS.iter().filter_map(|part| part.section).collect();
    let mut index = 0;
    while index < out.len() {
        let record = schema::record(out[index]).expect("a record");
        for field in record.fields {
            if let Kind::List(of) = field.kind
                && !out.contains(&of)
            {
                out.push(of);
            }
        }
        index += 1;
    }
    out
}

fn is_message(name: &str) -> bool {
    schema::PARTS.iter().any(|part| part.messages.contains(&name))
}

/// The in-place reader of a record.
fn view(out: &mut String, record: &Record) {
    doc(out, "", &format!("{} Read in place: [moveTo] points it at a record, nothing is allocated but the strings read.", record.doc));
    let _ = writeln!(out, "class {}View : WireView() {{", record.name);
    for (index, field) in record.fields.iter().enumerate() {
        let offset = record.offset(index);
        let name = ident(field.name);
        match field.kind {
            Kind::List(of) => {
                doc(out, "    ", field.doc);
                let _ = writeln!(out, "    val {}Count: Int get() = count({offset})", camel(field.name));
                let _ = writeln!(out, "    /** Moves [into] to the record at [index] of `{}` and returns it: nothing is allocated. */", camel(field.name));
                let _ = writeln!(out, "    fun {name}(index: Int, into: {of}View): {of}View {{");
                let _ = writeln!(out, "        into.moveTo(buffer, first({offset}) + index * {of}View.SIZE)");
                let _ = writeln!(out, "        return into");
                let _ = writeln!(out, "    }}");
            }
            kind => {
                doc(out, "    ", field.doc);
                let _ = writeln!(out, "    val {name}: {} get() = {}", kotlin_type(kind), getter(kind, offset));
            }
        }
    }
    let _ = writeln!(out, "\n    companion object {{\n        const val SIZE = {}\n    }}\n}}\n", record.size());
}

/// The immutable value of a record, made from its reader.
fn value(out: &mut String, record: &Record, root: bool) {
    doc(out, "", record.doc);
    let _ = writeln!(out, "data class {}(", record.name);
    for field in record.fields {
        doc(out, "    ", field.doc);
        let _ = writeln!(out, "    val {}: {},", ident(field.name), kotlin_type(field.kind));
    }
    let _ = writeln!(out, ") {{");
    let _ = writeln!(out, "    companion object {{");
    let _ = writeln!(out, "        /** The schema's kinds of the fields, in order (the round-trip test reads them). */");
    let _ = writeln!(out, "        const val KINDS = \"{}\"", kinds(record));
    let empties: Vec<String> = record.fields.iter().map(|field| empty_value(field.kind).to_string()).collect();
    let _ = writeln!(out, "        /** What the core published before it had anything to say. */");
    let _ = writeln!(out, "        @JvmField\n        val EMPTY = {}({})\n", record.name, empties.join(", "));
    let _ = writeln!(out, "        /** The value of the record [view] points at. */");
    let _ = writeln!(out, "        fun of(view: {}View): {} {{", record.name, record.name);
    for field in record.fields {
        if let Kind::List(of) = field.kind {
            let name = camel(field.name);
            let _ = writeln!(out, "            val {name}Item = {of}View()");
            let _ = writeln!(out, "            val {name} = List(view.{name}Count) {{ index -> {of}.of(view.{}(index, {name}Item)) }}", ident(field.name));
        }
    }
    let args: Vec<String> = record
        .fields
        .iter()
        .map(|field| match field.kind {
            Kind::List(_) => camel(field.name),
            _ => format!("view.{}", ident(field.name)),
        })
        .collect();
    let _ = writeln!(out, "            return {}({})", record.name, args.join(", "));
    let _ = writeln!(out, "        }}");
    if root {
        let _ = writeln!(out, "\n        /** A section's buffer as a value: [EMPTY] for an empty buffer (nothing published yet). */");
        let _ = writeln!(out, "        fun decode(buffer: ByteBuffer): {} {{", record.name);
        let _ = writeln!(out, "            if (buffer.limit() < {}View.SIZE) return EMPTY", record.name);
        let _ = writeln!(out, "            val view = {}View()", record.name);
        let _ = writeln!(out, "            view.moveTo(buffer, 0)");
        let _ = writeln!(out, "            return of(view)");
        let _ = writeln!(out, "        }}");
    }
    let _ = writeln!(out, "    }}\n}}\n");
}

// Never shadow a user's field (e.g. TimelinePlaybackRange.start) with the offset
// into the direct buffer. That would silently send the offset instead of the value.
fn record_base(record: &Record) -> String {
    let mut name = "start".to_string();
    while record.fields.iter().any(|field| ident(field.name) == name) {
        name.insert(0, '_');
    }
    name
}

fn message_writer(out: &mut String, part: &Part, record: &Record) {
    let code = part.code(record.name).expect("a message of its part");
    let base = record_base(record);
    doc(out, "", record.doc);
    let params: Vec<String> = record.fields.iter().map(|field| format!("{}: {}", ident(field.name), kotlin_type(field.kind))).collect();
    let _ = writeln!(out, "fun WireMessages.{}({}) {{", lower_first(record.name), params.join(", "));
    let _ = writeln!(out, "    val {base} = begin({code}, {})", record.size());
    for (index, field) in record.fields.iter().enumerate() {
        let at = format!("{base} + {}", record.offset(index));
        let _ = writeln!(out, "    {}", putter(field.kind, &at, &ident(field.name)));
    }
    let _ = writeln!(out, "    end({base})\n}}\n");
}

fn batch_writer(out: &mut String, record: &Record) {
    let base = record_base(record);
    doc(out, "", &format!("{} Written into one direct buffer, sent with one call.", record.doc));
    let _ = writeln!(out, "class {}Batch(val capacity: Int = 512) {{", record.name);
    let _ = writeln!(out, "    val buffer: ByteBuffer = ByteBuffer.allocateDirect(capacity * SIZE).order(ByteOrder.LITTLE_ENDIAN)");
    let _ = writeln!(out, "    var count = 0\n        private set\n");
    let _ = writeln!(out, "    fun clear() {{\n        count = 0\n    }}\n");
    let params: Vec<String> = record.fields.iter().map(|field| format!("{}: {}", ident(field.name), kotlin_type(field.kind))).collect();
    let _ = writeln!(out, "    /** Adds one; false when the batch is full. */");
    let _ = writeln!(out, "    fun add({}): Boolean {{", params.join(", "));
    let _ = writeln!(out, "        if (count == capacity) return false");
    let _ = writeln!(out, "        val {base} = count * SIZE");
    for (index, field) in record.fields.iter().enumerate() {
        let at = format!("{base} + {}", record.offset(index));
        let _ = writeln!(out, "        {}", putter(field.kind, &at, &ident(field.name)));
    }
    let _ = writeln!(out, "        count++\n        return true\n    }}\n");
    let _ = writeln!(out, "    companion object {{\n        const val SIZE = {}\n    }}\n}}\n", record.size());
}

const HEADER: &str = "// Generated by `cargo xtask android generate` from engine/crates/styk-android/src/schema/: do not edit.\n// `cargo xtask android check` fails when this file is stale; the library refuses to load with another schema's hash.\n";

fn part_file(part: &Part) -> String {
    let read = read_records();
    let mut out = String::new();
    let _ = writeln!(out, "{HEADER}// The part `{}` (block {}).\npackage com.stykanimate.engine.generated\n", part.name, part.block);
    let _ = writeln!(out, "import java.nio.ByteBuffer");
    let _ = writeln!(out, "import java.nio.ByteOrder\n");
    doc(&mut out, "", part.doc);
    let _ = writeln!(out, "object {}Part {{", pascal(part.name));
    let _ = writeln!(out, "    const val BLOCK = {}", part.block);
    if part.section.is_some() {
        let _ = writeln!(out, "    /** Its section's index in a snapshot. */");
        let _ = writeln!(out, "    const val SECTION = {}", part.block);
    }
    for message in part.messages {
        let record = schema::record(message).expect("a record");
        let _ = writeln!(out, "    const val {} = {}", screaming(message), part.code(message).expect("its message"));
        let _ = writeln!(out, "    const val {}_KINDS = \"{}\"", screaming(message), kinds(record));
    }
    let _ = writeln!(out, "}}\n");
    for record in part.records {
        if read.contains(&record.name) {
            view(&mut out, record);
            value(&mut out, record, part.section == Some(record.name));
        } else if is_message(record.name) {
            message_writer(&mut out, part, record);
        } else {
            batch_writer(&mut out, record);
        }
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

fn wire() -> String {
    let sections: Vec<(&Part, &str)> = schema::PARTS.iter().filter_map(|part| part.section.map(|root| (*part, root))).collect();
    let mut out = String::new();
    let _ = writeln!(out, "{HEADER}package com.stykanimate.engine.generated\n");
    let _ = writeln!(out, "import java.nio.ByteBuffer");
    let _ = writeln!(out, "import java.nio.ByteOrder\n");
    let _ = writeln!(out, "/** The schema this folder was generated from. */");
    let _ = writeln!(out, "object Wire {{");
    let _ = writeln!(out, "    /** The schema's hash: the library refuses to load with a Kotlin side generated from another schema. */");
    let _ = writeln!(out, "    const val SCHEMA_HASH: Long = {}L", schema::hash() as i64);
    let _ = writeln!(out, "    const val MESSAGE_HEADER = {}", schema::MESSAGE_HEADER);
    let _ = writeln!(out, "    /** Sections in a snapshot (one per block up to the highest with one; blocks without a section stay empty). */");
    let _ = writeln!(out, "    const val SECTION_COUNT = {}", schema::section_count());
    let messages = schema::PARTS.iter().map(|part| part.messages.len()).sum::<usize>();
    let writers: Vec<_> = schema::PARTS.iter().filter(|part| !part.messages.is_empty()).map(|part| pascal(part.name)).collect();
    let _ = writeln!(out, "    internal const val MESSAGE_COUNT = {messages}");
    let _ = writeln!(out, "    internal const val WRITER_PARTS = \"{}\"", writers.join(","));
    let _ = writeln!(out, "}}\n");
    out.push_str(VIEW_BASE);
    out.push_str(MESSAGE_BASE);
    // Facts: every section as a value.
    let _ = writeln!(out, "/**");
    let _ = writeln!(out, " * The core's facts at one moment, every section as an immutable value. A section that did not change since the previous");
    let _ = writeln!(out, " * `Facts` is the very same object, so a screen compares by reference (`===`) and skips what did not change.");
    let _ = writeln!(out, " */");
    let _ = writeln!(out, "class Facts internal constructor(");
    let _ = writeln!(out, "    /** Grows by one with every snapshot the core publishes. */");
    let _ = writeln!(out, "    val serial: Long,");
    let _ = writeln!(out, "    private val revisions: LongArray,");
    let _ = writeln!(out, "    internal val buffers: Array<ByteBuffer>,");
    for (part, root) in &sections {
        doc(&mut out, "    ", part.doc);
        let _ = writeln!(out, "    val {}: {root},", camel(part.name));
    }
    let _ = writeln!(out, ") {{");
    let _ = writeln!(out, "    /** The revision of section [index] (`<Part>Part.SECTION`): it changes when the section's bytes do. */");
    let _ = writeln!(out, "    fun revision(index: Int): Long = revisions[index]\n");
    let _ = writeln!(out, "    /** Section [index]'s bytes, for the in-place readers (`…View.moveTo(buffer, 0)`): read-only, little-endian. */");
    let _ = writeln!(out, "    fun buffer(index: Int): ByteBuffer = buffers[index].duplicate().order(ByteOrder.LITTLE_ENDIAN)\n");
    let _ = writeln!(out, "    companion object {{");
    let _ = writeln!(out, "        /** Before the core published anything. */");
    let empties: Vec<String> = sections.iter().map(|(_, root)| format!("{root}.EMPTY")).collect();
    let _ = writeln!(out, "        @JvmField\n        val EMPTY = Facts(0, LongArray(Wire.SECTION_COUNT), Array(Wire.SECTION_COUNT) {{ WireView.EMPTY }}, {})", empties.join(", "));
    let _ = writeln!(out, "    }}\n}}\n");
    let _ = writeln!(out, "/** Turns snapshots into [Facts], decoding only the sections whose revision changed. Not thread-safe: one owner. */");
    let _ = writeln!(out, "class FactsDecoder {{");
    let _ = writeln!(out, "    var facts: Facts = Facts.EMPTY\n        private set\n");
    let _ = writeln!(out, "    /**");
    let _ = writeln!(out, "     * A new snapshot: [revisions] holds every section's revision, [changed] the bytes of each section that changed since");
    let _ = writeln!(out, "     * the last call and null for the others. The returned facts keep the previous values of the sections that did not change.");
    let _ = writeln!(out, "     */");
    let _ = writeln!(out, "    fun update(serial: Long, revisions: LongArray, changed: Array<ByteArray?>): Facts {{");
    let _ = writeln!(out, "        val old = facts");
    let _ = writeln!(out, "        val buffers = Array(Wire.SECTION_COUNT) {{ index -> changed.getOrNull(index)?.let {{ ByteBuffer.wrap(it).order(ByteOrder.LITTLE_ENDIAN) }} ?: old.buffers[index] }}");
    let args: Vec<String> = sections
        .iter()
        .map(|(part, root)| format!("            if (changed.getOrNull({}) != null) {root}.decode(buffers[{}]) else old.{},", part.block, part.block, camel(part.name)))
        .collect();
    let _ = writeln!(out, "        facts = Facts(");
    let _ = writeln!(out, "            serial,");
    let _ = writeln!(out, "            revisions.copyOf(),");
    let _ = writeln!(out, "            buffers,");
    for arg in args {
        let _ = writeln!(out, "{arg}");
    }
    let _ = writeln!(out, "        )");
    let _ = writeln!(out, "        return facts");
    let _ = writeln!(out, "    }}\n}}");
    out
}

const VIEW_BASE: &str = r#"/** A record read in place: the buffer it is in and where it starts. Moved, never copied: reading a record allocates nothing. */
abstract class WireView {
    @JvmField
    internal var buffer: ByteBuffer = EMPTY

    @JvmField
    internal var at: Int = 0

    /** Points the reader at the record starting at [at] in [buffer] (little-endian). */
    fun moveTo(buffer: ByteBuffer, at: Int) {
        this.buffer = buffer
        this.at = at
    }

    protected fun bool(offset: Int): Boolean = buffer.get(at + offset).toInt() != 0
    protected fun u8(offset: Int): Int = buffer.get(at + offset).toInt() and 0xff
    protected fun u16(offset: Int): Int = buffer.getShort(at + offset).toInt() and 0xffff
    protected fun i32(offset: Int): Int = buffer.getInt(at + offset)
    protected fun i64(offset: Int): Long = buffer.getLong(at + offset)
    protected fun f32(offset: Int): Float = buffer.getFloat(at + offset)
    protected fun f64(offset: Int): Double = buffer.getDouble(at + offset)
    protected fun first(offset: Int): Int = buffer.getInt(at + offset)
    protected fun count(offset: Int): Int = buffer.getInt(at + offset + 4)

    /** A string field: decoded when read (the one allocation reading does). */
    protected fun str(offset: Int): String {
        val start = buffer.getInt(at + offset)
        val length = buffer.getInt(at + offset + 4)
        if (length == 0) return ""
        // The facts are heap buffers over the bytes that crossed: the string is made from them in place.
        if (buffer.hasArray()) return String(buffer.array(), buffer.arrayOffset() + start, length, Charsets.UTF_8)
        val bytes = ByteArray(length)
        for (i in 0 until length) bytes[i] = buffer.get(start + i)
        return String(bytes, Charsets.UTF_8)
    }

    companion object {
        @JvmField
        val EMPTY: ByteBuffer = ByteBuffer.allocate(0).order(ByteOrder.LITTLE_ENDIAN)
    }
}

"#;

const MESSAGE_BASE: &str = r#"/**
 * A batch of messages written into one direct buffer and sent with one call (`StykCore.send`): each message its code, two
 * unused bytes and its length, then its record, then its strings. The writers are extension functions, one file per part.
 * Not thread-safe: `StykCore.send` holds its batch under a lock.
 */
open class WireMessages(capacity: Int = 16 * 1024) {
    var buffer: ByteBuffer = ByteBuffer.allocateDirect(capacity).order(ByteOrder.LITTLE_ENDIAN)
        private set

    /** Bytes written so far. */
    val size: Int get() = buffer.position()

    /** Messages written so far. */
    var count: Int = 0
        private set

    fun clear() {
        buffer.clear()
        count = 0
    }

    private fun ensure(bytes: Int) {
        if (buffer.remaining() >= bytes) return
        val grown = ByteBuffer.allocateDirect(maxOf(buffer.capacity() * 2, buffer.position() + bytes)).order(ByteOrder.LITTLE_ENDIAN)
        buffer.flip()
        grown.put(buffer)
        buffer = grown
    }

    /** Starts a message (the generated writers' call): its header, then [size] zero bytes for its record. */
    fun begin(code: Int, size: Int): Int {
        ensure(Wire.MESSAGE_HEADER + size)
        buffer.putShort(code.toShort()).putShort(0).putInt(0)
        val start = buffer.position()
        for (i in 0 until size) buffer.put(0)
        return start
    }

    /** Ends the message started at [start]: its length. */
    fun end(start: Int) {
        buffer.putInt(start - 4, buffer.position() - start)
        count++
    }

    /** A string field of the message started at [start]: its bytes after the record, its offset and length in the field. */
    fun putStr(field: Int, start: Int, value: String) {
        val bytes = value.toByteArray(Charsets.UTF_8)
        ensure(bytes.size)
        buffer.putInt(field, buffer.position() - start)
        buffer.putInt(field + 4, bytes.size)
        buffer.put(bytes)
    }
}

"#;
