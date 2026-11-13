//! The restricted ZIP reader (the former JavaScript `decoder/archive.mjs`): no files are written; names, sizes and CRCs are
//! checked, and the whole archive's expanded size is budgeted from its directory before anything is inflated.

use crate::error::{Result, decode, fail};
use crate::inflate::{self, Format};
use crate::project::Run;

/// `LIMITS.inputBytes`: the largest archive.
pub(crate) const MAX_INPUT: usize = 32 * 1024 * 1024;
/// The expanded size of all entries together.
const MAX_OUTPUT: u64 = 64 * 1024 * 1024;
/// `LIMITS.archiveEntries`.
const MAX_ENTRIES: u16 = 256;

/// `isZip(bytes)`: a local header or an empty archive's directory end.
pub fn is_zip(b: &[u8]) -> bool {
    b.len() >= 4 && b[0] == 80 && b[1] == 75 && ((b[2] == 3 && b[3] == 4) || (b[2] == 5 && b[3] == 6))
}

pub(crate) struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
}

struct Record {
    name: String,
    method: u16,
    crc: u32,
    compressed: usize,
    uncompressed: usize,
    data_start: usize,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// `new TextDecoder('utf-8', {fatal: false}).decode(bytes)`: invalid sequences become U+FFFD and a leading byte order
/// mark is dropped.
pub(crate) fn decode_lossy(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
}

fn unsafe_path(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.contains('\0')
        || name.starts_with('/')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || name.contains('\\')
        || name.split('/').any(|part| part == "..")
}

/// `unpackZip(bytes)`: every file entry, inflated and checked, in directory order (directories left out).
pub(crate) fn unpack(b: &[u8], run: &Run) -> Result<Vec<Entry>> {
    run.check()?;
    if b.len() > MAX_INPUT {
        return fail("ZIP_SIZE", "Archivio oltre 32 MiB.", 0, "");
    }
    let need = |o: u64, n: u64| -> Result<()> {
        if o + n > b.len() as u64 {
            return fail("ZIP_TRUNCATED", "Archivio ZIP troncato.", o as usize, "");
        }
        Ok(())
    };
    let mut eocd = None;
    if b.len() >= 22 {
        let lowest = b.len().saturating_sub(65557);
        let mut o = b.len() - 22;
        loop {
            if u32_at(b, o) == 0x0605_4b50 && o + 22 + u16_at(b, o + 20) as usize == b.len() {
                eocd = Some(o);
                break;
            }
            if o == lowest {
                break;
            }
            o -= 1;
        }
    }
    let Some(eocd) = eocd else {
        return fail("ZIP_DIRECTORY", "Directory ZIP non trovata.", 0, "");
    };
    if u16_at(b, eocd + 4) != 0 || u16_at(b, eocd + 6) != 0 {
        return fail("ZIP_MULTIDISK", "ZIP multidisco non supportato.", 0, "");
    }
    let count = u16_at(b, eocd + 10);
    let size = u32_at(b, eocd + 12);
    let offset = u32_at(b, eocd + 16);
    if count == 65535 || offset == u32::MAX || size == u32::MAX {
        return fail("ZIP64", "ZIP64 non supportato.", 0, "");
    }
    if count > MAX_ENTRIES {
        return fail("ZIP_COUNT", "Troppi elementi nell\u{2019}archivio.", 0, "");
    }
    let (offset, size) = (offset as u64, size as u64);
    need(offset, size)?;
    if offset + size > eocd as u64 {
        return fail("ZIP_DIRECTORY", "Directory ZIP fuori intervallo.", 0, "");
    }
    let mut o = offset as usize;
    let mut total = 0u64;
    let mut records: Vec<Record> = Vec::new();
    let mut names = std::collections::HashSet::new();
    for _ in 0..count {
        need(o as u64, 46)?;
        if u32_at(b, o) != 0x0201_4b50 {
            return fail("ZIP_ENTRY", "Voce ZIP non valida.", o, "");
        }
        let flags = u16_at(b, o + 8);
        let method = u16_at(b, o + 10);
        let crc = u32_at(b, o + 16);
        let compressed = u32_at(b, o + 20) as usize;
        let uncompressed = u32_at(b, o + 24) as usize;
        let name_len = u16_at(b, o + 28) as usize;
        let extra_len = u16_at(b, o + 30) as usize;
        let comment_len = u16_at(b, o + 32) as usize;
        let local = u32_at(b, o + 42) as usize;
        need(o as u64 + 46, (name_len + extra_len + comment_len) as u64)?;
        let central_name = &b[o + 46..o + 46 + name_len];
        let name = decode_lossy(central_name);
        if unsafe_path(&name) {
            return fail("ZIP_UNSAFE_PATH", "Percorso ZIP non sicuro.", o, "");
        }
        if !names.insert(name.clone()) {
            return fail("ZIP_DUPLICATE", "Nome duplicato nello ZIP.", o, "");
        }
        if flags & 1 != 0 {
            return fail("ZIP_ENCRYPTED", "Archivio cifrato non supportato.", o, "");
        }
        if method != 0 && method != 8 {
            return fail("ZIP_METHOD", format!("Metodo ZIP {method} non supportato."), o, "");
        }
        total += uncompressed as u64;
        if total > MAX_OUTPUT {
            return fail("ZIP_OUTPUT_LIMIT", "Archive exceeds its expanded byte budget.", o, "");
        }
        need(local as u64, 30)?;
        if u32_at(b, local) != 0x0403_4b50 {
            return fail("ZIP_LOCAL_HEADER", "Header ZIP locale non valido.", local, "");
        }
        if u16_at(b, local + 8) != method || u16_at(b, local + 6) & 1 != 0 {
            return fail("ZIP_MISMATCH", "Header ZIP incoerenti.", local, "");
        }
        let local_name_len = u16_at(b, local + 26) as usize;
        let local_extra_len = u16_at(b, local + 28) as usize;
        let data_start = local + 30 + local_name_len + local_extra_len;
        need(data_start as u64, compressed as u64)?;
        if (data_start + compressed) as u64 > offset {
            return fail("ZIP_OVERLAP", "Dati ZIP sovrapposti alla directory.", data_start, "");
        }
        if b[local + 30..local + 30 + local_name_len] != *central_name {
            return fail("ZIP_NAME_MISMATCH", "Nomi ZIP incoerenti.", local, "");
        }
        records.push(Record { name, method, crc, compressed, uncompressed, data_start });
        o += 46 + name_len + extra_len + comment_len;
    }
    if o as u64 != offset + size {
        return fail("ZIP_DIRECTORY_SIZE", "Lunghezza directory ZIP incoerente.", o, "");
    }
    let mut files = Vec::new();
    for record in records {
        run.check()?;
        if record.name.ends_with('/') {
            continue;
        }
        let raw = &b[record.data_start..record.data_start + record.compressed];
        let data = if record.method == 0 {
            raw.to_vec()
        } else {
            inflate::inflate(raw, Format::Raw, record.uncompressed.max(1)).map_err(|message| decode("DECOMPRESSION_FAILED", message, 0, ""))?
        };
        if data.len() != record.uncompressed || styk_zlib::crc32(&data) != record.crc {
            return fail("ZIP_INTEGRITY", format!("Controllo CRC/dimensione fallito: {}", record.name), record.data_start, "");
        }
        files.push(Entry { name: record.name, bytes: data });
    }
    Ok(files)
}
