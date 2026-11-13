//! Why a file is not imported: the error the JavaScript importer threw, with its words.

use std::fmt;

/// A `DecodeError` of the former JavaScript `decoder/decoder.mjs` (now `src/sticknodes/adapter.mjs`): a code, its message as the JavaScript words it (the figure
/// reader and the archive reader speak Italian, the project reader English), the byte offset and the field path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError {
    pub code: String,
    pub message: String,
    pub offset: usize,
    pub path: String,
}

/// Why an import was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file does not decode.
    Decode(DecodeError),
    /// A message of the app's catalogue (`messageError`): its key, its parameters and its English text.
    Message { key: String, params: Vec<(String, String)>, text: String },
    /// Any other JavaScript error, by its name (`RangeError`, ...) and message.
    Error { name: String, message: String },
    /// The caller cancelled the import (`AbortError`).
    Cancelled,
}

impl Refusal {
    /// The `name` of the JavaScript error.
    pub fn name(&self) -> &str {
        match self {
            Refusal::Decode(_) => "DecodeError",
            Refusal::Message { .. } => "Error",
            Refusal::Error { name, .. } => name,
            Refusal::Cancelled => "AbortError",
        }
    }

    /// The JavaScript error's `message`.
    pub fn message(&self) -> &str {
        match self {
            Refusal::Decode(error) => &error.message,
            Refusal::Message { text, .. } => text,
            Refusal::Error { message, .. } => message,
            Refusal::Cancelled => "This operation was aborted",
        }
    }

    /// The `DecodeError` code, when it is one.
    pub fn code(&self) -> Option<&str> {
        match self {
            Refusal::Decode(error) => Some(&error.code),
            _ => None,
        }
    }

    pub(crate) fn message_key(key: &str, text: &str) -> Refusal {
        Refusal::Message { key: key.to_string(), params: Vec::new(), text: text.to_string() }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Decode(error) => write!(f, "{}: {}", error.code, error.message),
            other => f.write_str(other.message()),
        }
    }
}

impl std::error::Error for Refusal {}

pub(crate) type Result<T> = std::result::Result<T, Refusal>;

/// `throw new DecodeError(code, message, offset, path)`.
pub(crate) fn fail<T>(code: &str, message: impl Into<String>, offset: usize, path: impl Into<String>) -> Result<T> {
    Err(decode(code, message, offset, path))
}

pub(crate) fn decode(code: &str, message: impl Into<String>, offset: usize, path: impl Into<String>) -> Refusal {
    Refusal::Decode(DecodeError { code: code.to_string(), message: message.into(), offset, path: path.into() })
}
