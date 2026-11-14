//! The system clipboard, as a service: what the app copies for other projects, other windows and other apps, and what
//! it takes back when the person pastes.
//!
//! Two kinds of payload. **Text**, which every app reads. **The app's own clipboard packet** (`docs/CLIPBOARD-WIRE.md`):
//! the `STYKCBW1` wire of what the editor copied (figures, timeline frames, camera motion, drawing pixels), framed the way
//! the desktop frames it on the operating system's clipboard (`desktop/shared-clipboard.cjs`, format
//! [`FORMAT`]): a 36-character identity, then the wire's chunks, each at most [`CHUNK_BYTES`] and preceded by its length
//! as a little-endian `u32`, at most [`MAX_BYTES`] in all. A platform keeps a packet as opaque bytes; [`Packet`] frames
//! it and refuses, with today's messages, bytes that are not one of ours (too short or too long, a malformed identity, a
//! truncated or mis-sized chunk, a wire without the `STYKCBW1` signature). A refused paste changes nothing: the caller
//! receives the error, never a payload. The chunk boundaries are kept as the encoder made them (the wire's decoder reads
//! each chunk whole).
//!
//! The trait is asynchronous like the file service (`files`): a platform's clipboard is another process, and on Android a
//! packet is read through a content address in bounded pieces. `styk-platform` and the Android binding implement it; the
//! Kotlin half is `com.stykanimate.engine.SystemClipboard`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::Cancel;

/// The operating system clipboard format of a packet (the desktop's).
pub const FORMAT: &str = "application/x-stykanimate-clipboard-v1";
/// The most bytes of a packet on the clipboard, its chunks' lengths included; also the most bytes of text taken.
pub const MAX_BYTES: usize = 256 * 1024 * 1024;
/// The most bytes of one chunk of the wire.
pub const CHUNK_BYTES: usize = 256 * 1024;
/// The length of a packet's identity: a UUID in lower-case hexadecimal with dashes.
pub const ID_BYTES: usize = 36;
/// The wire's first bytes (`src/clipboard-wire.mjs`).
pub const SIGNATURE: &[u8; 8] = b"STYKCBW1";

/// Why the clipboard did not do what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardError {
    Cancelled,
    /// The platform lets the app use no clipboard now (Android reads it only for the app in the foreground).
    Unavailable(String),
    /// What the clipboard holds, or what was given to write, is refused: today's localisation key and its English text.
    Refused { key: &'static str, message: &'static str },
    Io(String),
}

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClipboardError::Cancelled => write!(f, "The clipboard operation was cancelled."),
            ClipboardError::Unavailable(message) | ClipboardError::Io(message) => write!(f, "{message}"),
            ClipboardError::Refused { message, .. } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ClipboardError {}

fn refused(key: &'static str, message: &'static str) -> ClipboardError {
    ClipboardError::Refused { key, message }
}

fn invalid_data() -> ClipboardError {
    refused("desktop.sharedClipboard.errors.invalidStykAnimateClipboardData", "Invalid StykAnimate clipboard data.")
}

fn too_large() -> ClipboardError {
    refused("desktop.sharedClipboard.errors.theClipboardExceedsThe256MBLimit", "The clipboard exceeds the 256 MB limit.")
}

/// The app's own clipboard packet, framed as the clipboard holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    framed: Arc<[u8]>,
}

fn valid_id(id: &[u8]) -> bool {
    id.len() == ID_BYTES && id.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-'))
}

impl Packet {
    /// Frames the wire's chunks (as the encoder made them) under `id`. Refuses an identity that is not one, an empty or
    /// oversized chunk, a wire without the signature, and a packet over [`MAX_BYTES`], with today's messages.
    pub fn from_chunks<'a>(id: &str, chunks: impl IntoIterator<Item = &'a [u8]>) -> Result<Packet, ClipboardError> {
        if !valid_id(id.as_bytes()) {
            return Err(refused("desktop.sharedClipboard.errors.invalidClipboardIdentity", "Invalid clipboard identity."));
        }
        // Measured before anything is allocated: an oversized packet costs nothing.
        let chunks: Vec<&[u8]> = chunks.into_iter().collect();
        let mut size = 0usize;
        for chunk in &chunks {
            if chunk.is_empty() || chunk.len() > CHUNK_BYTES {
                return Err(refused("desktop.sharedClipboard.errors.invalidClipboardPacket", "Invalid clipboard packet."));
            }
            size += chunk.len() + 4;
            if size > MAX_BYTES {
                return Err(too_large());
            }
        }
        if size == 0 {
            return Err(refused("desktop.sharedClipboard.errors.theClipboardTransferIsEmptyOrExpired", "The clipboard transfer is empty or expired."));
        }
        let mut framed = Vec::with_capacity(ID_BYTES + size);
        framed.extend_from_slice(id.as_bytes());
        for chunk in chunks {
            framed.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            framed.extend_from_slice(chunk);
        }
        let packet = Packet { framed: framed.into() };
        packet.check_signature()?;
        Ok(packet)
    }

    /// Reads a packet from the bytes a clipboard held, as `beginRead` and `read` of the desktop do, then checks that the
    /// wire starts with its signature. Anything else is refused with today's message, and nothing of it is kept.
    pub fn from_bytes(bytes: &[u8]) -> Result<Packet, ClipboardError> {
        if bytes.len() < ID_BYTES + 5 || bytes.len() > MAX_BYTES + ID_BYTES {
            return Err(invalid_data());
        }
        if !valid_id(&bytes[..ID_BYTES]) {
            return Err(refused("desktop.sharedClipboard.errors.invalidClipboardIdentity", "Invalid clipboard identity."));
        }
        let mut offset = ID_BYTES;
        while offset < bytes.len() {
            if offset + 4 > bytes.len() {
                return Err(refused("desktop.sharedClipboard.errors.truncatedClipboardPacket", "Truncated clipboard packet."));
            }
            let size = u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("four bytes")) as usize;
            let end = offset + 4 + size;
            if size == 0 || size > CHUNK_BYTES || end > bytes.len() {
                return Err(refused("desktop.sharedClipboard.errors.invalidClipboardPacketSize", "Invalid clipboard packet size."));
            }
            offset = end;
        }
        let packet = Packet { framed: Arc::from(bytes) };
        packet.check_signature()?;
        Ok(packet)
    }

    fn check_signature(&self) -> Result<(), ClipboardError> {
        match self.chunks().next() {
            Some(first) if first.starts_with(SIGNATURE) => Ok(()),
            _ => Err(refused("errors.clipboardWire.details.signatureOrVersion", "Invalid clipboard wire: signature or version.")),
        }
    }

    /// The packet's identity: a paste of the packet the app itself copied last is recognised by it.
    pub fn id(&self) -> &str {
        std::str::from_utf8(&self.framed[..ID_BYTES]).expect("checked ASCII")
    }

    /// The wire's chunks, in order, as the encoder made them.
    pub fn chunks(&self) -> impl Iterator<Item = &[u8]> {
        let mut offset = ID_BYTES;
        std::iter::from_fn(move || {
            if offset >= self.framed.len() {
                return None;
            }
            let size = u32::from_le_bytes(self.framed[offset..offset + 4].try_into().expect("four bytes")) as usize;
            let chunk = &self.framed[offset + 4..offset + 4 + size];
            offset += 4 + size;
            Some(chunk)
        })
    }

    /// The bytes the clipboard holds.
    pub fn bytes(&self) -> &[u8] {
        &self.framed
    }
}

/// What the clipboard holds that the app can use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    Text(String),
    Packet(Packet),
}

/// A kind of payload a paste takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Packet,
}

impl Payload {
    pub fn kind(&self) -> Kind {
        match self {
            Payload::Text(_) => Kind::Text,
            Payload::Packet(_) => Kind::Packet,
        }
    }
}

/// Checks text before it is written or after it is read: at most [`MAX_BYTES`] of UTF-8.
pub fn check_text(text: &str) -> Result<(), ClipboardError> {
    if text.len() > MAX_BYTES { Err(too_large()) } else { Ok(()) }
}

pub type ClipboardFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ClipboardError>> + Send + 'a>>;

/// The system clipboard. Neither call blocks the caller's thread: a platform's work runs off the interface thread.
pub trait SystemClipboard: Send + Sync {
    /// Replaces what the clipboard holds with `payload`. A packet is published whole or not at all: a failed or
    /// cancelled write leaves the clipboard as it was.
    fn write<'a>(&'a self, payload: &'a Payload, cancel: &'a Cancel) -> ClipboardFuture<'a, ()>;

    /// What the clipboard holds of the kinds `accept` (the first that matches, in that order), or `None` when it holds
    /// nothing of them. A packet is read whole and checked ([`Packet::from_bytes`]) and text is checked
    /// ([`check_text`]) before either is returned: a foreign or oversize one is refused with today's message.
    fn read<'a>(&'a self, accept: &'a [Kind], cancel: &'a Cancel) -> ClipboardFuture<'a, Option<Payload>>;
}

/// A clipboard in memory, for tests of the code above it.
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    /// What the fake clipboard holds: text, our packet's bytes, or another app's bytes under a format of its own.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Held {
        Text(String),
        Bytes { format: String, bytes: Arc<[u8]> },
    }

    #[derive(Default)]
    pub struct MemoryClipboard {
        held: Mutex<Option<Held>>,
        /// Every write, in order.
        pub writes: Mutex<Vec<Payload>>,
        /// The next write fails with this error and changes nothing.
        pub fail_write: Mutex<Option<ClipboardError>>,
    }

    impl MemoryClipboard {
        /// What another app (or a test) put on the clipboard.
        pub fn put(&self, held: Held) {
            *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(held);
        }

        pub fn held(&self) -> Option<Held> {
            self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }
    }

    impl SystemClipboard for MemoryClipboard {
        fn write<'a>(&'a self, payload: &'a Payload, cancel: &'a Cancel) -> ClipboardFuture<'a, ()> {
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(ClipboardError::Cancelled);
                }
                if let Some(error) = self.fail_write.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    return Err(error);
                }
                let held = match payload {
                    Payload::Text(text) => {
                        check_text(text)?;
                        Held::Text(text.clone())
                    }
                    Payload::Packet(packet) => Held::Bytes { format: FORMAT.into(), bytes: Arc::from(packet.bytes()) },
                };
                self.put(held);
                self.writes.lock().unwrap_or_else(|e| e.into_inner()).push(payload.clone());
                Ok(())
            })
        }

        fn read<'a>(&'a self, accept: &'a [Kind], cancel: &'a Cancel) -> ClipboardFuture<'a, Option<Payload>> {
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(ClipboardError::Cancelled);
                }
                let Some(held) = self.held() else { return Ok(None) };
                for kind in accept {
                    match (kind, &held) {
                        (Kind::Text, Held::Text(text)) => {
                            check_text(text)?;
                            return Ok(Some(Payload::Text(text.clone())));
                        }
                        (Kind::Packet, Held::Bytes { format, bytes }) if format == FORMAT => return Packet::from_bytes(bytes).map(|p| Some(Payload::Packet(p))),
                        _ => {}
                    }
                }
                Ok(None)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Held, MemoryClipboard};
    use super::*;

    const ID: &str = "0f8e2c4a-1b2d-4e5f-8a9b-0c1d2e3f4a5b";

    fn block<T>(future: impl Future<Output = T>) -> T {
        use std::task::{Context, Poll, Waker};
        let mut future = std::pin::pin!(future);
        match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the fake clipboard never waits"),
        }
    }

    fn wire() -> Vec<Vec<u8>> {
        let mut first = SIGNATURE.to_vec();
        first.extend_from_slice(&[1, 2, 3]);
        vec![first, vec![7; CHUNK_BYTES], vec![9; 10]]
    }

    fn packet() -> Packet {
        Packet::from_chunks(ID, wire().iter().map(Vec::as_slice)).unwrap()
    }

    fn key(error: ClipboardError) -> &'static str {
        match error {
            ClipboardError::Refused { key, .. } => key,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_packet_is_framed_as_the_desktop_frames_it_and_reads_back_whole() {
        let packet = packet();
        let bytes = packet.bytes();
        assert_eq!(&bytes[..ID_BYTES], ID.as_bytes());
        assert_eq!(u32::from_le_bytes(bytes[36..40].try_into().unwrap()), 11);
        assert_eq!(bytes.len(), ID_BYTES + (4 + 11) + (4 + CHUNK_BYTES) + (4 + 10));
        let read = Packet::from_bytes(bytes).unwrap();
        assert_eq!(read, packet);
        assert_eq!(read.id(), ID);
        assert_eq!(read.chunks().map(<[u8]>::to_vec).collect::<Vec<_>>(), wire(), "the chunk boundaries are the encoder's");
    }

    #[test]
    fn bytes_that_are_not_our_packet_are_refused_with_todays_messages() {
        let good = packet().bytes().to_vec();
        assert_eq!(key(Packet::from_bytes(&good[..40]).unwrap_err()), "desktop.sharedClipboard.errors.invalidStykAnimateClipboardData");
        let mut upper = good.clone();
        upper[0] = b'F';
        assert_eq!(key(Packet::from_bytes(&upper).unwrap_err()), "desktop.sharedClipboard.errors.invalidClipboardIdentity");
        let mut truncated = good.clone();
        truncated.extend_from_slice(&[1, 0]);
        assert_eq!(key(Packet::from_bytes(&truncated).unwrap_err()), "desktop.sharedClipboard.errors.truncatedClipboardPacket");
        let mut oversized = good.clone();
        oversized[36..40].copy_from_slice(&(CHUNK_BYTES as u32 + 1).to_le_bytes());
        assert_eq!(key(Packet::from_bytes(&oversized).unwrap_err()), "desktop.sharedClipboard.errors.invalidClipboardPacketSize");
        let mut empty_chunk = good.clone();
        empty_chunk.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(key(Packet::from_bytes(&empty_chunk).unwrap_err()), "desktop.sharedClipboard.errors.invalidClipboardPacketSize");
        let mut foreign = good.clone();
        foreign[40..48].copy_from_slice(b"OTHERAPP");
        assert_eq!(key(Packet::from_bytes(&foreign).unwrap_err()), "errors.clipboardWire.details.signatureOrVersion");
    }

    #[test]
    fn a_packet_over_the_limit_is_refused_before_it_is_published() {
        let chunk = vec![0u8; CHUNK_BYTES];
        let mut first = chunk.clone();
        first[..8].copy_from_slice(SIGNATURE);
        let count = MAX_BYTES / (CHUNK_BYTES + 4) + 1;
        let chunks = std::iter::once(first.as_slice()).chain(std::iter::repeat_n(chunk.as_slice(), count));
        assert_eq!(key(Packet::from_chunks(ID, chunks).unwrap_err()), "desktop.sharedClipboard.errors.theClipboardExceedsThe256MBLimit");
        assert_eq!(key(Packet::from_chunks(ID, std::iter::empty()).unwrap_err()), "desktop.sharedClipboard.errors.theClipboardTransferIsEmptyOrExpired");
        assert_eq!(key(Packet::from_chunks("not an id", wire().iter().map(Vec::as_slice)).unwrap_err()), "desktop.sharedClipboard.errors.invalidClipboardIdentity");
    }

    #[test]
    fn a_copy_publishes_the_packet_and_a_paste_takes_it_back() {
        let clipboard = MemoryClipboard::default();
        let cancel = Cancel::new();
        block(clipboard.write(&Payload::Packet(packet()), &cancel)).unwrap();
        assert_eq!(clipboard.held(), Some(Held::Bytes { format: FORMAT.into(), bytes: Arc::from(packet().bytes()) }));
        assert_eq!(block(clipboard.read(&[Kind::Packet, Kind::Text], &cancel)).unwrap(), Some(Payload::Packet(packet())));
        assert_eq!(block(clipboard.read(&[Kind::Text], &cancel)).unwrap(), None, "a packet is not text");
        block(clipboard.write(&Payload::Text("Kick combo".into()), &cancel)).unwrap();
        assert_eq!(block(clipboard.read(&[Kind::Packet, Kind::Text], &cancel)).unwrap(), Some(Payload::Text("Kick combo".into())), "another copy replaces it");
    }

    #[test]
    fn a_foreign_packet_pasted_in_is_refused_and_changes_nothing() {
        let clipboard = MemoryClipboard::default();
        let mut foreign = packet().bytes().to_vec();
        foreign[40..48].copy_from_slice(b"OTHERAPP");
        let held = Held::Bytes { format: FORMAT.into(), bytes: foreign.into() };
        clipboard.put(held.clone());
        let mut taken: Option<Payload> = None;
        match block(clipboard.read(&[Kind::Packet], &Cancel::new())) {
            Ok(payload) => taken = payload,
            Err(error) => assert_eq!(error.to_string(), "Invalid clipboard wire: signature or version."),
        }
        assert!(taken.is_none(), "the caller received nothing to paste");
        assert_eq!(clipboard.held(), Some(held), "the clipboard keeps what it held");
        assert!(clipboard.writes.lock().unwrap().is_empty());
        clipboard.put(Held::Bytes { format: "application/x-other".into(), bytes: Arc::from(packet().bytes()) });
        assert_eq!(block(clipboard.read(&[Kind::Packet], &Cancel::new())).unwrap(), None, "another format is not ours");
    }

    #[test]
    fn a_failed_or_cancelled_write_leaves_the_clipboard_as_it_was() {
        let clipboard = MemoryClipboard::default();
        clipboard.put(Held::Text("before".into()));
        *clipboard.fail_write.lock().unwrap() = Some(ClipboardError::Io("the clipboard service is gone".into()));
        assert!(block(clipboard.write(&Payload::Packet(packet()), &Cancel::new())).is_err());
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(block(clipboard.write(&Payload::Packet(packet()), &cancel)), Err(ClipboardError::Cancelled));
        assert_eq!(clipboard.held(), Some(Held::Text("before".into())));
    }
}
