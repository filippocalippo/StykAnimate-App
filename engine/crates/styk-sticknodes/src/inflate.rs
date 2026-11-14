//! `inflateBytes` of `decoder.mjs`: what Node's `zlib.inflateSync`, `gunzipSync` and `inflateRawSync` return for a
//! stream with a `maxOutputLength`, or the message of the error they throw, decoded by `styk-zlib`.

use styk_zlib::{Failure, StreamEnd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// A zlib stream (`inflateSync`, the JavaScript's `'deflate'`).
    Zlib,
    /// One or more gzip members (`gunzipSync`).
    Gzip,
    /// A raw deflate stream (`inflateRawSync`).
    Raw,
}

/// Node writes its output in chunks of this many bytes and compares the total with `maxOutputLength` after each one.
const CHUNK: usize = 16 * 1024;

/// The bytes `input` inflates to, or the message Node gives: zlib's own text (`incorrect header check`), `unexpected end
/// of file` for a stream cut short, or `Cannot create a Buffer larger than <max> bytes`. Memory stays under `max` plus one
/// chunk, as in Node, whatever the stream claims.
pub(crate) fn inflate(input: &[u8], format: Format, max: usize) -> Result<Vec<u8>, String> {
    // Node notices a stream that is too large at the end of the first chunk past `max`; until then a damaged stream
    // reports its damage. A stream that ends inside that chunk but past `max` is too large as well.
    let cap = (max / CHUNK + 1) * CHUNK;
    let mut out = Vec::with_capacity(cap.min(input.len().saturating_mul(4).max(1024)));
    let outcome = match format {
        Format::Zlib => styk_zlib::inflate_zlib_into(input, &mut out, cap),
        Format::Raw => styk_zlib::inflate_raw_into(input, &mut out, cap),
        Format::Gzip => gzip_members(input, &mut out, cap),
    };
    let too_large = || format!("Cannot create a Buffer larger than {max} bytes");
    if out.len() >= cap {
        return Err(too_large());
    }
    match outcome {
        Ok(StreamEnd::Complete { .. }) if out.len() > max => Err(too_large()),
        Ok(StreamEnd::Complete { .. }) => Ok(out),
        Ok(StreamEnd::Truncated) => Err("unexpected end of file".to_string()),
        Ok(StreamEnd::Limit) => Err(too_large()),
        Err(Failure::Data(message)) => Err(message.to_string()),
        Err(Failure::NeedDictionary) => Err("Missing dictionary".to_string()),
    }
}

/// Node's gunzip: after a member ends, input that remains and does not start with a zero byte is read as another member
/// (trailing zero bytes are padding and are ignored).
fn gzip_members(input: &[u8], out: &mut Vec<u8>, cap: usize) -> Result<StreamEnd, Failure> {
    let mut at = 0;
    loop {
        match styk_zlib::inflate_gzip_into(&input[at..], out, cap)? {
            StreamEnd::Complete { consumed } => {
                at += consumed;
                if at == input.len() || input[at] == 0 {
                    return Ok(StreamEnd::Complete { consumed: at });
                }
            }
            other => return Ok(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_doc::Value;

    /// Node's answers for damaged, cut, padded and multi-member streams with several output limits, recorded once with
    /// Node v24.11.0 (zlib 1.3.1-470d3a2) by a script kept outside the repository: `tests/fixtures/zlib-node.json` holds the
    /// streams and, per case, how a stream was changed and what `gunzipSync`, `inflateSync` or `inflateRawSync` returned
    /// (its length and CRC-32) or threw.
    #[test]
    fn streams_inflate_or_fail_as_in_node() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zlib-node.json");
        let recorded = styk_doc::json::parse(&std::fs::read(path).unwrap()).unwrap();
        let streams = recorded.get("streams").and_then(Value::as_obj).unwrap();
        let mut failures = Vec::new();
        let cases = recorded.get("cases").and_then(Value::elements).unwrap();
        for case in cases.iter() {
            let name = case.get("stream").and_then(Value::as_str).unwrap();
            let mut bytes = styk_doc::json::base64_strict(streams.get(name).and_then(Value::as_str).unwrap()).unwrap();
            if let Some(cut) = case.get("cut").and_then(Value::as_f64) {
                bytes.truncate(cut as usize);
            }
            if let Some(flip) = case.get("flip").and_then(Value::numbers) {
                bytes[flip[0] as usize] ^= flip[1] as u8;
            }
            if let Some(tail) = case.get("append").and_then(Value::numbers) {
                bytes.extend(tail.iter().map(|&b| b as u8));
            }
            if case.get("twice").is_some() {
                bytes = [bytes.clone(), bytes].concat();
            }
            let format = match case.get("format").and_then(Value::as_str).unwrap() {
                "gzip" => Format::Gzip,
                "zlib" => Format::Zlib,
                _ => Format::Raw,
            };
            let max = case.get("max").and_then(Value::as_f64).unwrap() as usize;
            let expect = case.get("expect").unwrap();
            let got = match inflate(&bytes, format, max) {
                Ok(data) => format!("{} bytes, crc {}", data.len(), styk_zlib::crc32(&data)),
                Err(message) => message,
            };
            let want = match expect.get("error").and_then(Value::as_str) {
                Some(message) => message.to_string(),
                None => format!("{} bytes, crc {}", expect.get("length").unwrap().as_f64().unwrap(), expect.get("crc").unwrap().as_f64().unwrap()),
            };
            if got != want {
                failures.push(format!("{}: {got} (Node: {want})", styk_doc::json::to_string(&case)));
            }
        }
        assert!(cases.len() > 800);
        assert!(failures.is_empty(), "{} of {} streams differ from Node:\n{}", failures.len(), cases.len(), failures.join("\n"));
    }
}
