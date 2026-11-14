//! The wire's round trip, for the tests on both sides (`WireTest` on the JVM, the tests below): every record filled with
//! values made by one rule from its name, its field's place and its item's place, so each side writes what the other
//! expects without a list of values to keep in step. Rust writes every section this way and Kotlin's generated values must
//! read the rule back; Kotlin's generated writers send every message this way and Rust's reader must find the rule.
//!
//! The rule (Kotlin's `WireTest` holds the same): for field `f` (its place in the record, from 0) of item `i` (its place in
//! its list, 0 for a root or a message), `v = 10 × (f + 1) + i`; a bool is `(f + i)` even; a u8 is `v`, a u16 `1000 + v`, a
//! u32 `100000 + v`, an i32 `-(100000 + v)`, a u64 `10000000000 + v`, an f32 `v + 0.25`, an f64 `v + 0.5`, a string
//! `"<Record>.<f>#<i> é✓"` (not ASCII, so UTF-8 crosses), a list two items.

use super::{Read, Rec, Writer};
use crate::schema::{self, Kind, Record};

/// Lists hold two items, two levels deep at most: deeper lists are empty.
const ITEMS: usize = 2;
const DEPTH: usize = 2;

fn value(field: usize, item: usize) -> u64 {
    10 * (field as u64 + 1) + item as u64
}

pub fn text(record: &str, field: usize, item: usize) -> String {
    format!("{record}.{field}#{item} é✓")
}

fn fill(rec: &mut Rec<'_>, record: &Record, item: usize, depth: usize) {
    for (index, field) in record.fields.iter().enumerate() {
        let v = value(index, item);
        match field.kind {
            Kind::Bool => {
                rec.bool(field.name, (index + item) % 2 == 0);
            }
            Kind::U8 => {
                rec.u8(field.name, v as u8);
            }
            Kind::U16 => {
                rec.u16(field.name, 1000 + v as u16);
            }
            Kind::U32 => {
                rec.u32(field.name, 100_000 + v as u32);
            }
            Kind::I32 => {
                rec.i32(field.name, -(100_000 + v as i32));
            }
            Kind::U64 => {
                rec.u64(field.name, 10_000_000_000 + v);
            }
            Kind::F32 => {
                rec.f32(field.name, v as f32 + 0.25);
            }
            Kind::F64 => {
                rec.f64(field.name, v as f64 + 0.5);
            }
            Kind::Str => {
                rec.str(field.name, &text(record.name, index, item));
            }
            Kind::List(of) => {
                let child = schema::record(of).expect("a record");
                let count = if depth < DEPTH { ITEMS } else { 0 };
                rec.list(field.name, count, |item, rec| fill(rec, child, item, depth + 1));
            }
        }
    }
}

/// Every section's root written by the rule, by section index (empty for an index without a section).
pub fn sections() -> Vec<Vec<u8>> {
    (0..schema::section_count())
        .map(|index| match schema::section(index) {
            Some(part) => {
                let root = schema::record(part.section.expect("a section")).expect("its record");
                let mut writer = Writer::default();
                let mut rec = writer.root(root.name);
                fill(&mut rec, root, 0, 0);
                rec.done();
                writer.bytes().to_vec()
            }
            None => Vec::new(),
        })
        .collect()
}

fn check(read: &mut Read, record: &Record) -> Result<(), String> {
    let wrong = |field: &str, found: String, wanted: String| format!("{}.{field}: {found}, the rule says {wanted}", record.name);
    for (index, field) in record.fields.iter().enumerate() {
        let v = value(index, 0);
        let (found, wanted) = match field.kind {
            Kind::Bool => (read.bool(field.name)?.to_string(), (index % 2 == 0).to_string()),
            Kind::U8 => (read.u8(field.name)?.to_string(), (v as u8).to_string()),
            Kind::U16 => (read.u16(field.name)?.to_string(), (1000 + v as u16).to_string()),
            Kind::U32 => (read.u32(field.name)?.to_string(), (100_000 + v as u32).to_string()),
            Kind::I32 => ((read.u32(field.name)? as i32).to_string(), (-(100_000 + v as i32)).to_string()),
            Kind::U64 => (read.u64(field.name)?.to_string(), (10_000_000_000 + v).to_string()),
            Kind::F32 => (read.f32(field.name)?.to_string(), (v as f32 + 0.25).to_string()),
            Kind::F64 => (read.f64(field.name)?.to_string(), (v as f64 + 0.5).to_string()),
            Kind::Str => (read.str(field.name)?.to_string(), text(record.name, index, 0)),
            Kind::List(_) => return Err(format!("{}.{} is a list: messages carry none", record.name, field.name)),
        };
        if found != wanted {
            return Err(wrong(field.name, found, wanted));
        }
    }
    Ok(())
}

/// A batch Kotlin wrote with every message by the rule: how many messages it held, or the first that does not read back.
pub fn check_messages(batch: &[u8]) -> Result<usize, String> {
    let mut count = 0;
    for message in super::messages(batch) {
        let (code, body) = message?;
        let (_, record) = schema::message(code).ok_or_else(|| format!("there is no message {code}"))?;
        check(&mut Read::new(body, record)?, record)?;
        count += 1;
    }
    Ok(count)
}

/// A batch with every message by the rule, as Kotlin's generated writers lay it out (the Rust side of the same test).
pub fn messages() -> Vec<u8> {
    let mut batch = Vec::new();
    for part in schema::PARTS {
        for name in part.messages {
            let record = schema::record(name).expect("a record");
            let mut writer = Writer::default();
            let mut rec = writer.root(name);
            fill(&mut rec, record, 0, DEPTH);
            rec.done();
            let body = writer.bytes();
            batch.extend_from_slice(&part.code(name).expect("its code").to_le_bytes());
            batch.extend_from_slice(&[0, 0]);
            batch.extend_from_slice(&(body.len() as u32).to_le_bytes());
            batch.extend_from_slice(body);
        }
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_written_by_the_rule_reads_back_and_every_section_is_written() {
        let count: usize = schema::PARTS.iter().map(|part| part.messages.len()).sum();
        assert_eq!(check_messages(&messages()), Ok(count));
        let sections = sections();
        assert_eq!(sections.len(), schema::section_count());
        for part in schema::PARTS.iter().filter(|part| part.section.is_some()) {
            assert!(sections[usize::from(part.block)].len() >= schema::record(part.section.unwrap()).unwrap().size(), "{}", part.name);
        }
    }

    #[test]
    fn a_value_off_the_rule_is_named() {
        let mut batch = messages();
        // The first message is the core's Language: its locale string's first byte.
        let at = schema::MESSAGE_HEADER + schema::record("Language").unwrap().size();
        batch[at] ^= 1;
        let error = check_messages(&batch).unwrap_err();
        assert!(error.starts_with("Language.locale"), "{error}");
    }
}
