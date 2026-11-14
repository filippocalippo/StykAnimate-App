//! The project reader's cursor (`BinaryReader` of `binary.mjs`): big-endian, strict flags and finite floats, and its
//! English messages.

use crate::color::Color;
use crate::error::{Result, fail};

pub(crate) struct BinaryReader<'a> {
    pub bytes: &'a [u8],
    pub offset: usize,
}

impl<'a> BinaryReader<'a> {
    pub fn new(bytes: &'a [u8], offset: usize) -> BinaryReader<'a> {
        BinaryReader { bytes, offset }
    }

    pub fn fail<T>(&self, code: &str, message: impl Into<String>, path: &str, at: usize) -> Result<T> {
        fail(code, message, at, path)
    }

    pub fn need(&self, n: usize, path: &str) -> Result<()> {
        if n > self.bytes.len() - self.offset {
            return self.fail(
                "TRUNCATED",
                format!("Need {n} bytes at {}; {} remain.", self.offset, self.bytes.len() - self.offset),
                path,
                self.offset,
            );
        }
        Ok(())
    }

    pub fn skip(&mut self, n: usize, path: &str) -> Result<(usize, usize)> {
        self.need(n, path)?;
        let start = self.offset;
        self.offset += n;
        Ok((start, self.offset))
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.need(N, "")?;
        let mut word = [0u8; N];
        word.copy_from_slice(&self.bytes[self.offset..self.offset + N]);
        self.offset += N;
        Ok(word)
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take()?))
    }

    pub fn i16(&mut self) -> Result<i32> {
        Ok(i16::from_be_bytes(self.take()?) as i32)
    }

    pub fn i8(&mut self) -> Result<i32> {
        Ok(self.take::<1>()?[0] as i8 as i32)
    }

    pub fn u8(&mut self) -> Result<i32> {
        Ok(self.take::<1>()?[0] as i32)
    }

    pub fn flag(&mut self) -> Result<bool> {
        let v = self.u8()?;
        if v > 1 {
            return self.fail("NON_CANONICAL_BOOL", format!("Expected 0 or 1; got {v}."), "", self.offset - 1);
        }
        Ok(v == 1)
    }

    pub fn f32(&mut self) -> Result<f64> {
        let v = f32::from_be_bytes(self.take()?);
        if !v.is_finite() {
            return self.fail("NON_FINITE", "Non-finite floating point number.", "", self.offset - 4);
        }
        Ok(v as f64)
    }

    pub fn color(&mut self) -> Result<Color> {
        self.need(4, "")?;
        let color = Color::abgr(&self.bytes[self.offset..self.offset + 4]);
        self.offset += 4;
        Ok(color)
    }

    pub fn count(&mut self, path: &str, max: i64) -> Result<usize> {
        let at = self.offset;
        let n = self.i32()?;
        if n < 0 || n as i64 > max {
            return self.fail("COUNT_LIMIT", format!("{path}: {n} outside 0..{max}."), path, at);
        }
        Ok(n as usize)
    }

    /// A length-prefixed UTF-8 string, decoded as `new TextDecoder('utf-8', {fatal: true})` decodes it (a leading byte
    /// order mark is dropped).
    pub fn string(&mut self, path: &str) -> Result<String> {
        let n = self.count(&format!("{path}.byteLength"), 1_048_576)?;
        self.need(n, path)?;
        let start = self.offset;
        self.offset += n;
        let bytes = &self.bytes[start..start + n];
        match std::str::from_utf8(bytes) {
            Ok(text) => Ok(text.strip_prefix('\u{feff}').unwrap_or(text).to_string()),
            Err(_) => self.fail("INVALID_UTF8", format!("Invalid UTF-8 in {path}"), path, start),
        }
    }

    /// `n` big-endian 32-bit integers that are read and checked, not kept.
    pub fn skip_i32s(&mut self, n: usize) -> Result<()> {
        let whole = (self.bytes.len() - self.offset) / 4;
        if n > whole {
            self.offset += whole * 4;
            return self.i32().map(|_| ());
        }
        self.offset += n * 4;
        Ok(())
    }
}
