//! Preset file transactions, executed only on the preset worker.
use super::{Error, MAX_BYTES};
use std::sync::Arc;
use styk_doc::Value;
use styk_services::{Cancel, storage::Storage};

pub const FILE: &str = "vfx-presets.json";
pub struct Store {
    storage: Arc<dyn Storage>,
}
impl Store {
    pub fn new(storage: Arc<dyn Storage>) -> Self {
        Self { storage }
    }
    pub async fn load(&self, cancel: &Cancel) -> Result<Value, Error> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let native = self
            .storage
            .load(FILE, MAX_BYTES)
            .await
            .map_err(|_| Error::Storage)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if let Some(bytes) = native {
            return decode(&bytes);
        }
        let legacy = self
            .storage
            .load_legacy(FILE, MAX_BYTES)
            .await
            .map_err(|_| Error::Storage)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let Some(bytes) = legacy else {
            return Ok(super::data::blank());
        };
        let value = decode(&bytes)?;
        // Migrate the readable bytes verbatim, including unknown fields and order. A later explicit write normalizes.
        let import = bytes.clone();
        let saved = self
            .storage
            .update(
                FILE,
                MAX_BYTES,
                Box::new(move |old| {
                    if old.is_some() {
                        return Err("native preset file appeared".into());
                    }
                    Ok(import.to_vec())
                }),
                cancel,
            )
            .await;
        if saved.is_ok() {
            return Ok(value);
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        // Another process may have won. Read its native file; never overwrite it with the legacy snapshot.
        match self.storage.load(FILE, MAX_BYTES).await {
            Ok(Some(bytes)) => decode(&bytes),
            _ => Err(Error::Storage),
        }
    }

    /// Explicit writes may replace an unusable native file. They never modify the legacy profile.
    pub async fn save(&self, proposal: Value, cancel: &Cancel) -> Result<(), Error> {
        let result = self
            .storage
            .update(
                FILE,
                MAX_BYTES,
                Box::new(move |old| {
                    let mut envelope = old
                        .and_then(|bytes| decode(bytes).ok())
                        .filter(Value::is_object)
                        .unwrap_or_else(|| proposal.clone());
                    if !envelope.is_object() {
                        envelope = super::data::blank();
                    }
                    let object = envelope.make_obj().ok_or("invalid preset envelope")?;
                    object.set("version", Value::Num(1.0));
                    object.set(
                        "presets",
                        proposal
                            .get("presets")
                            .cloned()
                            .ok_or("missing preset list")?,
                    );
                    let bytes = styk_doc::json::to_string(&envelope).into_bytes();
                    if bytes.len() > MAX_BYTES {
                        return Err("preset file exceeds limit".into());
                    }
                    Ok(bytes)
                }),
                cancel,
            )
            .await;
        result.map_err(|_| {
            if cancel.is_cancelled() {
                Error::Cancelled
            } else {
                Error::Storage
            }
        })
    }
}

pub(super) fn decode(bytes: &[u8]) -> Result<Value, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    styk_doc::json::parse(bytes).map_err(|_| Error::Invalid)
}
