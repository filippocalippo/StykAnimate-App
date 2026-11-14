//! Records laid out by [`crate::schema`]: the writer the facts are encoded with and the reader of Kotlin's messages.
//!
//! A record is written field by field in the schema's order; each call names the field, and debug builds check the name
//! and the type against the schema (the tests run them), so the Rust side cannot drift from the layout Kotlin is generated
//! from. Release builds only write the bytes.

pub mod sample;

use crate::schema::{self, Kind, Record};

/// One buffer: a root record at offset 0, then the strings and lists its records point to.
#[derive(Default)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// Empties the writer, keeping its memory, for the next encoding.
    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The root record of a section (the writer must be empty).
    pub fn root(&mut self, name: &str) -> Rec<'_> {
        debug_assert!(self.bytes.is_empty(), "a root record starts an empty buffer");
        let record = schema::record(name).unwrap_or_else(|| panic!("no record {name}"));
        let at = self.reserve(record.size());
        Rec { writer: self, record, at, field: 0 }
    }

    fn reserve(&mut self, size: usize) -> usize {
        let at = self.bytes.len();
        self.bytes.resize(at + size, 0);
        at
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

/// A record being written.
pub struct Rec<'w> {
    writer: &'w mut Writer,
    record: &'static Record,
    at: usize,
    field: usize,
}

impl Rec<'_> {
    fn next(&mut self, name: &str, kind: fn(Kind) -> bool) -> usize {
        let field = &self.record.fields[self.field];
        debug_assert!(field.name == name && kind(field.kind), "{}.{} is written where the schema has {}: {:?}", self.record.name, name, field.name, field.kind);
        let at = self.at + self.record.offset(self.field);
        self.field += 1;
        at
    }

    pub fn bool(&mut self, name: &str, value: bool) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::Bool);
        self.writer.put(at, &[u8::from(value)]);
        self
    }

    pub fn u8(&mut self, name: &str, value: u8) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::U8);
        self.writer.put(at, &[value]);
        self
    }

    pub fn u16(&mut self, name: &str, value: u16) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::U16);
        self.writer.put(at, &value.to_le_bytes());
        self
    }

    pub fn u32(&mut self, name: &str, value: u32) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::U32);
        self.writer.put(at, &value.to_le_bytes());
        self
    }

    pub fn i32(&mut self, name: &str, value: i32) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::I32);
        self.writer.put(at, &value.to_le_bytes());
        self
    }

    pub fn u64(&mut self, name: &str, value: u64) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::U64);
        self.writer.put(at, &value.to_le_bytes());
        self
    }

    pub fn f32(&mut self, name: &str, value: f32) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::F32);
        self.writer.put(at, &value.to_le_bytes());
        self
    }

    pub fn f64(&mut self, name: &str, value: f64) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::F64);
        self.writer.put(at, &value.to_le_bytes());
        self
    }

    pub fn str(&mut self, name: &str, value: &str) -> &mut Self {
        let at = self.next(name, |kind| kind == Kind::Str);
        let offset = self.writer.bytes.len();
        self.writer.bytes.extend_from_slice(value.as_bytes());
        self.writer.put(at, &(offset as u32).to_le_bytes());
        self.writer.put(at + 4, &(value.len() as u32).to_le_bytes());
        self
    }

    /// A list of `count` records, each written by `item` with its index.
    pub fn list(&mut self, name: &str, count: usize, mut item: impl FnMut(usize, &mut Rec<'_>)) -> &mut Self {
        let field = &self.record.fields[self.field];
        let Kind::List(of) = field.kind else { panic!("{}.{} is not a list", self.record.name, name) };
        let at = self.next(name, |kind| matches!(kind, Kind::List(_)));
        let record = schema::record(of).unwrap_or_else(|| panic!("no record {of}"));
        let first = self.writer.reserve(record.size() * count);
        self.writer.put(at, &(first as u32).to_le_bytes());
        self.writer.put(at + 4, &(count as u32).to_le_bytes());
        for index in 0..count {
            let mut rec = Rec { writer: self.writer, record, at: first + index * record.size(), field: 0 };
            item(index, &mut rec);
            rec.done();
        }
        self
    }

    /// The record is complete: every field was written (checked in debug builds).
    pub fn done(&mut self) {
        debug_assert_eq!(self.field, self.record.fields.len(), "{} has {} fields, {} were written", self.record.name, self.record.fields.len(), self.field);
    }
}

/// A record read from bytes Kotlin wrote, field by field in the schema's order. Out-of-range reads answer an error, never
/// a panic: the bytes come from another language.
pub struct Read<'b> {
    bytes: &'b [u8],
    record: &'static Record,
    at: usize,
    field: usize,
}

impl<'b> Read<'b> {
    pub fn new(bytes: &'b [u8], record: &'static Record) -> Result<Read<'b>, String> {
        if bytes.len() < record.size() {
            return Err(format!("a {} of {} bytes is shorter than its {}", record.name, bytes.len(), record.size()));
        }
        Ok(Read { bytes, record, at: 0, field: 0 })
    }

    fn next(&mut self, name: &str, size: usize) -> Result<&'b [u8], String> {
        let field = self.record.fields.get(self.field).ok_or_else(|| format!("{} has no field {name}", self.record.name))?;
        debug_assert_eq!(field.name, name, "{} is read where the schema has {}", name, field.name);
        let at = self.at + self.record.offset(self.field);
        self.field += 1;
        self.bytes.get(at..at + size).ok_or_else(|| format!("{}.{name} is outside its message", self.record.name))
    }

    pub fn u8(&mut self, name: &str) -> Result<u8, String> {
        Ok(self.next(name, 1)?[0])
    }

    pub fn bool(&mut self, name: &str) -> Result<bool, String> {
        Ok(self.next(name, 1)?[0] != 0)
    }

    pub fn u16(&mut self, name: &str) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.next(name, 2)?.try_into().expect("two bytes")))
    }

    pub fn u32(&mut self, name: &str) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.next(name, 4)?.try_into().expect("four bytes")))
    }

    pub fn i32(&mut self, name: &str) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.next(name, 4)?.try_into().expect("four bytes")))
    }

    pub fn u64(&mut self, name: &str) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.next(name, 8)?.try_into().expect("eight bytes")))
    }

    pub fn f32(&mut self, name: &str) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.next(name, 4)?.try_into().expect("four bytes")))
    }

    pub fn f64(&mut self, name: &str) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.next(name, 8)?.try_into().expect("eight bytes")))
    }

    pub fn str(&mut self, name: &str) -> Result<&'b str, String> {
        let pair = self.next(name, 8)?;
        let offset = u32::from_le_bytes(pair[0..4].try_into().expect("four bytes")) as usize;
        let length = u32::from_le_bytes(pair[4..8].try_into().expect("four bytes")) as usize;
        let bytes = self.bytes.get(offset..offset.saturating_add(length)).ok_or_else(|| format!("{}.{name} points outside its message", self.record.name))?;
        std::str::from_utf8(bytes).map_err(|_| format!("{}.{name} is not UTF-8", self.record.name))
    }
}

/// The messages of one batch Kotlin sent: each its code and its record's bytes.
pub fn messages(batch: &[u8]) -> impl Iterator<Item = Result<(u16, &[u8]), String>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= batch.len() {
            return None;
        }
        let Some(header) = batch.get(at..at + schema::MESSAGE_HEADER) else {
            at = batch.len();
            return Some(Err("a message's header is cut short".into()));
        };
        let code = u16::from_le_bytes([header[0], header[1]]);
        let length = u32::from_le_bytes(header[4..8].try_into().expect("four bytes")) as usize;
        let start = at + schema::MESSAGE_HEADER;
        let Some(body) = batch.get(start..start.saturating_add(length)) else {
            at = batch.len();
            return Some(Err(format!("message {code} is cut short")));
        };
        at = start + length;
        Some(Ok((code, body)))
    })
}

/// The record a message code carries.
pub fn message_record(code: u16) -> Option<&'static Record> {
    schema::message(code).map(|(_, record)| record)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_u32(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn the_schema_is_whole_every_list_names_a_record_and_every_number_is_its_parts() {
        let records: Vec<&schema::Record> = schema::PARTS.iter().flat_map(|part| part.records.iter()).collect();
        for record in &records {
            for field in record.fields {
                if let Kind::List(of) = field.kind {
                    assert!(schema::record(of).is_some(), "{}.{} lists {of}, which is not a record", record.name, field.name);
                }
            }
            assert_eq!(records.iter().filter(|other| other.name == record.name).count(), 1, "{} is named once across the parts", record.name);
        }
        for (index, part) in schema::PARTS.iter().enumerate() {
            assert_eq!(schema::PARTS.iter().filter(|other| other.block == part.block || other.name == part.name).count(), 1, "block {} ({}) is one part's", part.block, part.name);
            assert!(index == 0 || schema::PARTS[index - 1].block < part.block, "the parts are listed by block");
            assert!(part.messages.len() < 100, "{} has room for 99 messages", part.name);
            if let Some(root) = part.section {
                assert!(part.records.iter().any(|record| record.name == root), "{}'s section {root} is one of its own records", part.name);
                assert_eq!(schema::section(usize::from(part.block)).map(|found| found.name), Some(part.name));
            }
            for (position, message) in part.messages.iter().enumerate() {
                assert!(part.records.iter().any(|record| record.name == *message), "{}'s message {message} is one of its own records", part.name);
                let code = part.code(message).unwrap();
                assert_eq!(code, part.block * 100 + position as u16 + 1);
                assert_eq!(schema::message(code).map(|(owner, record)| (owner.name, record.name)), Some((part.name, *message)));
            }
        }
        assert!(schema::section_count() > 0);
        assert_ne!(schema::hash(), 0);
    }

    #[test]
    fn a_record_with_strings_and_a_list_lays_out_as_the_schema_says() {
        let mut writer = Writer::default();
        writer.root("Documents").u64("active", 7).bool("opening", false).list("projects", 2, |i, project| {
            project.u64("id", i as u64 + 1).str("name", if i == 0 { "Bubble" } else { "" }).str("title", "Bubble •").bool("unsaved", i == 0).bool("saving", false).str("file", "");
        });
        let bytes = writer.bytes();
        let documents = schema::record("Documents").unwrap();
        let project = schema::record("Project").unwrap();
        assert_eq!(u64::from_le_bytes(bytes[0..8].try_into().unwrap()), 7);
        let (first, count) = (read_u32(bytes, documents.offset(2)) as usize, read_u32(bytes, documents.offset(2) + 4));
        assert_eq!((first, count), (documents.size(), 2), "the list follows the root");
        let second = first + project.size();
        assert_eq!(u64::from_le_bytes(bytes[second..second + 8].try_into().unwrap()), 2);
        let name_at = first + project.offset(1);
        let (offset, length) = (read_u32(bytes, name_at) as usize, read_u32(bytes, name_at + 4) as usize);
        assert_eq!(&bytes[offset..offset + length], b"Bubble");
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "is written where the schema has")]
    fn a_field_written_out_of_the_schemas_order_is_caught() {
        let mut writer = Writer::default();
        writer.root("Seek").f64("tock", 1.0);
    }

    #[test]
    fn messages_are_read_by_the_schema_and_a_cut_message_is_an_error() {
        // What Kotlin's generated writer makes of `run("undo")` then `seek(12.5)`.
        let mut batch = Vec::new();
        let run = schema::record("Run").unwrap();
        batch.extend_from_slice(&schema::registry::PART.code("Run").unwrap().to_le_bytes());
        batch.extend_from_slice(&[0, 0]);
        batch.extend_from_slice(&((run.size() + 4) as u32).to_le_bytes());
        batch.extend_from_slice(&(run.size() as u32).to_le_bytes());
        batch.extend_from_slice(&4u32.to_le_bytes());
        batch.extend_from_slice(&f64::NAN.to_le_bytes());
        batch.extend_from_slice(&(run.size() as u32).to_le_bytes());
        batch.extend_from_slice(&0u32.to_le_bytes());
        batch.extend_from_slice(b"undo");
        batch.extend_from_slice(&schema::playhead::PART.code("Seek").unwrap().to_le_bytes());
        batch.extend_from_slice(&[0, 0]);
        batch.extend_from_slice(&8u32.to_le_bytes());
        batch.extend_from_slice(&12.5f64.to_le_bytes());
        let read: Vec<_> = messages(&batch).collect::<Result<_, _>>().unwrap();
        assert_eq!(read.len(), 2);
        let (code, body) = read[0];
        let mut message = Read::new(body, message_record(code).unwrap()).unwrap();
        assert_eq!(message.str("command").unwrap(), "undo");
        assert!(message.f64("number").unwrap().is_nan());
        assert_eq!(message.str("text").unwrap(), "");
        let (code, body) = read[1];
        assert_eq!(Read::new(body, message_record(code).unwrap()).unwrap().f64("tick").unwrap(), 12.5);
        assert!(messages(&batch[..batch.len() - 3]).any(|m| m.is_err()), "a message cut short is refused");
        assert!(Read::new(&[1, 2], run).is_err());
    }
}
