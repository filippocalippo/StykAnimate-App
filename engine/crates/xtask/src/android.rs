//! `android generate | check`: the Kotlin side of what crosses between the application core and Kotlin, generated from the
//! one schema (`engine/crates/styk-android/src/schema.rs`, included here as source, as the engine shares
//! `shared/native_gpu_policy.rs`): a reader class per record (fields read in place from a direct buffer, nothing allocated
//! but the strings a caller reads), a writer per message, the motion samples' writer, the sections' numbers and the
//! schema's hash, which the library compares when it loads.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../../styk-android/src/schema.rs"]
mod schema;

use schema::{Kind, Record};

const OUTPUT: &str = "android/styk/src/main/kotlin/com/stykanimate/engine/generated/Wire.kt";

fn output(root: &Path) -> PathBuf {
    root.join(OUTPUT)
}

pub fn generate(root: &Path) -> Result<(), String> {
    let path = output(root);
    std::fs::create_dir_all(path.parent().expect("a folder")).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(&path, kotlin()).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("wrote {OUTPUT}");
    Ok(())
}

pub fn check(root: &Path) -> Result<(), String> {
    let path = output(root);
    let found = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    if found != kotlin() {
        return Err(format!("{OUTPUT} is stale: run `cargo xtask android generate` (from engine/) and commit it"));
    }
    Ok(())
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

fn lower_first(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn kotlin_type(kind: Kind) -> &'static str {
    match kind {
        Kind::Bool => "Boolean",
        Kind::U8 | Kind::U16 | Kind::U32 | Kind::I32 => "Int",
        Kind::U64 => "Long",
        Kind::F32 => "Float",
        Kind::F64 => "Double",
        Kind::Str => "String",
        Kind::List(_) => unreachable!("a list is read through its accessors"),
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
        Kind::List(_) => unreachable!(),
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

fn doc(out: &mut String, indent: &str, text: &str) {
    if !text.is_empty() {
        let _ = writeln!(out, "{indent}/** {} */", text.replace("*/", "* /"));
    }
}

fn reader(out: &mut String, record: &Record) {
    doc(out, "", record.doc);
    let _ = writeln!(out, "class {} : Record() {{", record.name);
    for (index, field) in record.fields.iter().enumerate() {
        let offset = record.offset(index);
        let name = camel(field.name);
        match field.kind {
            Kind::List(of) => {
                doc(out, "    ", field.doc);
                let _ = writeln!(out, "    val {name}Count: Int get() = count({offset})");
                let _ = writeln!(out, "    /** Moves [into] to the record at [index] of `{name}` and returns it: nothing is allocated. */");
                let _ = writeln!(out, "    fun {name}(index: Int, into: {of}): {of} {{");
                let _ = writeln!(out, "        into.moveTo(buffer, first({offset}) + index * {of}.SIZE)");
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

fn message_writer(out: &mut String, code: u16, record: &Record) {
    doc(out, "    ", record.doc);
    let params: Vec<String> = record.fields.iter().map(|field| format!("{}: {}", camel(field.name), kotlin_type(field.kind))).collect();
    let _ = writeln!(out, "    fun {}({}) {{", lower_first(record.name), params.join(", "));
    let _ = writeln!(out, "        val start = begin({code}, {})", record.size());
    for (index, field) in record.fields.iter().enumerate() {
        let at = format!("start + {}", record.offset(index));
        let _ = writeln!(out, "        {}", putter(field.kind, &at, &camel(field.name)));
    }
    let _ = writeln!(out, "        end(start)\n    }}\n");
}

pub fn kotlin() -> String {
    let mut out = String::new();
    let _ = writeln!(out, "// Generated by `cargo xtask android generate` from engine/crates/styk-android/src/schema.rs: do not edit.");
    let _ = writeln!(out, "// `cargo xtask android check` fails when this file is stale; the library refuses to load with another schema's hash.");
    let _ = writeln!(out, "package com.stykanimate.engine.generated\n");
    let _ = writeln!(out, "import java.nio.ByteBuffer");
    let _ = writeln!(out, "import java.nio.ByteOrder\n");
    let _ = writeln!(out, "/** The schema this file was generated from. */");
    let _ = writeln!(out, "object Wire {{");
    let _ = writeln!(out, "    /** The schema's hash: `JNI_OnLoad` refuses a Kotlin side generated from another schema. */");
    let _ = writeln!(out, "    const val SCHEMA_HASH: Long = {}L", schema::hash() as i64);
    let _ = writeln!(out, "    const val MESSAGE_HEADER = {}", schema::MESSAGE_HEADER);
    let _ = writeln!(out, "    const val SECTIONS = {}", schema::SECTIONS.len());
    for section in schema::SECTIONS {
        doc(&mut out, "    ", section.doc);
        let _ = writeln!(out, "    const val {} = {}", section.name.to_uppercase(), section.index);
    }
    let _ = writeln!(out, "}}\n");
    out.push_str(RECORD_BASE);
    for record in schema::RECORDS {
        if schema::MESSAGES.iter().any(|message| message.record == record.name) || record.name == "MotionSample" {
            continue;
        }
        reader(&mut out, record);
    }
    out.push_str(MESSAGE_BASE);
    let _ = writeln!(out, "/** Every message, written into the batch. */");
    let _ = writeln!(out, "class Messages(capacity: Int = 64 * 1024) : MessageBuffer(capacity) {{");
    for message in schema::MESSAGES {
        let record = schema::RECORDS.iter().find(|record| record.name == message.record).expect("a record");
        message_writer(&mut out, message.code, record);
    }
    let _ = writeln!(out, "}}\n");
    let sample = schema::RECORDS.iter().find(|record| record.name == "MotionSample").expect("MotionSample");
    doc(&mut out, "", sample.doc);
    let _ = writeln!(out, "class MotionSamples(val capacity: Int = 512) {{");
    let _ = writeln!(out, "    val buffer: ByteBuffer = ByteBuffer.allocateDirect(capacity * SIZE).order(ByteOrder.LITTLE_ENDIAN)");
    let _ = writeln!(out, "    var count = 0\n        private set\n");
    let _ = writeln!(out, "    fun clear() {{\n        count = 0\n    }}\n");
    let params: Vec<String> = sample.fields.iter().map(|field| format!("{}: {}", camel(field.name), kotlin_type(field.kind))).collect();
    let _ = writeln!(out, "    /** Adds a sample; false when the buffer is full. */");
    let _ = writeln!(out, "    fun add({}): Boolean {{", params.join(", "));
    let _ = writeln!(out, "        if (count == capacity) return false");
    let _ = writeln!(out, "        val start = count * SIZE");
    for (index, field) in sample.fields.iter().enumerate() {
        let at = format!("start + {}", sample.offset(index));
        let _ = writeln!(out, "        {}", putter(field.kind, &at, &camel(field.name)));
    }
    let _ = writeln!(out, "        count++\n        return true\n    }}\n");
    let _ = writeln!(out, "    companion object {{\n        const val SIZE = {}\n    }}\n}}", sample.size());
    out
}

const RECORD_BASE: &str = r#"/** A record read in place: the buffer it is in and where it starts. Moved, never copied: reading a record allocates nothing. */
abstract class Record {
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
        val bytes = ByteArray(length)
        for (i in 0 until length) bytes[i] = buffer.get(start + i)
        return String(bytes, Charsets.UTF_8)
    }

    companion object {
        @JvmField
        internal val EMPTY: ByteBuffer = ByteBuffer.allocate(0).order(ByteOrder.LITTLE_ENDIAN)
    }
}

"#;

const MESSAGE_BASE: &str = r#"/**
 * A batch of messages written into one direct buffer and sent with one call (`StykCore.send`): each message its code,
 * two unused bytes and its length, then its record, then its strings.
 */
open class MessageBuffer(capacity: Int) {
    val buffer: ByteBuffer = ByteBuffer.allocateDirect(capacity).order(ByteOrder.LITTLE_ENDIAN)

    /** Bytes written so far. */
    val size: Int get() = buffer.position()

    fun clear() {
        buffer.clear()
    }

    protected fun begin(code: Int, size: Int): Int {
        val header = buffer.position()
        buffer.putShort(code.toShort()).putShort(0).putInt(0)
        val start = buffer.position()
        for (i in 0 until size) buffer.put(0)
        buffer.putInt(header + 4, 0)
        return start
    }

    protected fun end(start: Int) {
        buffer.putInt(start - 4, buffer.position() - start)
    }

    protected fun putStr(field: Int, start: Int, value: String) {
        val bytes = value.toByteArray(Charsets.UTF_8)
        buffer.putInt(field, buffer.position() - start)
        buffer.putInt(field + 4, bytes.size)
        buffer.put(bytes)
    }
}

"#;
