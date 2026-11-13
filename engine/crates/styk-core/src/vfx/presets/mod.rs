//! The sole owner of My presets: one load and an ordered, bounded stream of explicit writes.
pub mod data;
pub mod store;
use super::model::PresetStatus;
use crate::i18n::Msg;
use std::{collections::VecDeque, sync::Arc};
use styk_doc::Value;
use styk_services::{
    Cancel, SpawnError, Spawner,
    storage::Storage,
    worker::{Worker, run_future},
};

pub const PRESET_LIMIT: usize = 60;
pub const NAME_LIMIT: usize = 60;
pub const KEY_LIMIT: usize = 4000;
pub const MAX_BYTES: usize = 1024 * 1024;
const QUEUE_LIMIT: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Loading,
    Busy,
    Invalid,
    Name,
    DuplicateName(String),
    Full,
    Limit,
    Storage,
    Cancelled,
}
impl Error {
    pub fn message(&self) -> Msg {
        match self {
            Self::Loading | Self::Busy => Msg::new("app.preparing"),
            Self::Name => Msg::new("errors.vfxUserPresets.nameThePreset"),
            Self::DuplicateName(name) => {
                Msg::new("errors.vfxUserPresets.aPresetNamedAlreadyExists")
                    .with("name", name.clone())
            }
            Self::Full => Msg::new("errors.vfxUserPresets.youCanKeepUpToPresetsDeleteOne")
                .with("USER_PRESET_LIMIT", PRESET_LIMIT),
            Self::Limit => Msg::new("errors.vfxUserPresets.thisEffectHasMoreThanKeysTooMany")
                .with("USER_PRESET_KEY_LIMIT", KEY_LIMIT),
            Self::Invalid => Msg::new("errors.vfxUserPresets.invalidEffectPreset"),
            Self::Storage | Self::Cancelled => Msg::new("native.vfx.presetsFailed"),
        }
    }
}

struct Proposal {
    receipt: u64,
    previous: Value,
    value: Value,
}
enum Request {
    Load(Cancel),
    Save {
        receipt: u64,
        value: Value,
        cancel: Cancel,
    },
}
enum Answer {
    Loaded(Result<Value, Error>),
    Saved {
        receipt: u64,
        result: Result<(), Error>,
    },
}
pub struct Presets {
    worker: Option<Worker<Request, Answer>>,
    waiting: Option<Request>,
    queue: VecDeque<Proposal>,
    flight: Option<Proposal>,
    retired: Vec<Box<dyn Send>>,
    cancel: Cancel,
    current: Value,
    current_receipt: u64,
    next_receipt: u64,
    loaded: bool,
    finishing: bool,
    status: PresetStatus,
    locale: String,
}
impl Presets {
    pub fn start(
        spawner: &dyn Spawner,
        storage: Arc<dyn Storage>,
        locale: String,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, SpawnError> {
        let store = store::Store::new(storage);
        let worker = Worker::start(
            spawner,
            "styk VFX presets",
            move |request| match request {
                Request::Load(cancel) => {
                    Answer::Loaded(run_future(store.load(&cancel)).map(|raw| data::normalize(&raw)))
                }
                Request::Save {
                    receipt,
                    value,
                    cancel,
                } => Answer::Saved {
                    receipt,
                    result: run_future(store.save(value, &cancel)),
                },
            },
            wake,
        )?;
        let cancel = Cancel::new();
        let mut state = Self {
            worker: Some(worker),
            waiting: Some(Request::Load(cancel.clone())),
            queue: VecDeque::new(),
            flight: None,
            retired: Vec::new(),
            cancel,
            current: data::blank(),
            current_receipt: 0,
            next_receipt: 1,
            loaded: false,
            finishing: false,
            status: PresetStatus::Loading,
            locale,
        };
        state.pump();
        Ok(state)
    }
    pub fn status(&self) -> &PresetStatus {
        &self.status
    }
    pub fn ready(&self) -> bool {
        self.loaded && !self.finishing && self.worker.is_some()
    }
    pub fn idle(&self) -> bool {
        self.worker.is_none()
            || (self.loaded
                && self.waiting.is_none()
                && self.flight.is_none()
                && self.queue.is_empty())
    }
    pub fn values(&self) -> Vec<Value> {
        self.current
            .get("presets")
            .map(data::list)
            .unwrap_or_default()
    }
    pub fn find(&self, id: &str) -> Option<Value> {
        self.values()
            .into_iter()
            .find(|v| data::text(v, "id") == id)
    }
    pub fn named(&self, title: &str) -> Option<Value> {
        let wanted = data::name_key(&data::name(title), &self.locale);
        self.values()
            .into_iter()
            .find(|v| data::name_key(data::text(v, "name"), &self.locale) == wanted)
    }
    fn writable(&self) -> Result<(), Error> {
        if !self.loaded {
            return Err(Error::Loading);
        }
        if self.finishing
            || self.worker.is_none()
            || self.queue.len() + usize::from(self.flight.is_some()) >= QUEUE_LIMIT
        {
            return Err(Error::Busy);
        }
        Ok(())
    }
    pub fn save(
        &mut self,
        clip: &Value,
        name: &str,
        fresh_id: &str,
        created: u64,
    ) -> Result<u64, Error> {
        self.writable()?;
        let previous = self.named(name);
        let mut values = self.values();
        if previous.is_none() && values.len() >= PRESET_LIMIT {
            return Err(Error::Full);
        }
        let id = previous.as_ref().map_or(fresh_id, |p| data::text(p, "id"));
        let preset = data::from_clip(clip, name, id, created, previous.as_ref())?;
        if previous.is_some() {
            if let Some(at) = values.iter().position(|p| data::text(p, "id") == id) {
                values[at] = preset;
            }
        } else {
            values.insert(0, preset);
        }
        self.propose(values)
    }
    pub fn rename(&mut self, id: &str, name: &str) -> Result<u64, Error> {
        self.writable()?;
        let name = data::name(name);
        if name.is_empty() || self.find(id).is_none() {
            return Err(Error::Name);
        }
        if let Some(other) = self.named(&name).filter(|p| data::text(p, "id") != id) {
            return Err(Error::DuplicateName(data::text(&other, "name").into()));
        }
        let mut values = self.values();
        for preset in &mut values {
            if data::text(preset, "id") == id {
                preset
                    .make_obj()
                    .ok_or(Error::Invalid)?
                    .set("name", Value::str(&name));
            }
        }
        self.propose(values)
    }
    pub fn remove(&mut self, id: &str) -> Result<u64, Error> {
        self.writable()?;
        self.propose(
            self.values()
                .into_iter()
                .filter(|p| data::text(p, "id") != id)
                .collect(),
        )
    }
    fn propose(&mut self, values: Vec<Value>) -> Result<u64, Error> {
        self.writable()?;
        let mut value = self.current.clone();
        value
            .make_obj()
            .ok_or(Error::Invalid)?
            .set("presets", Value::array(values));
        let receipt = self.next_receipt;
        self.next_receipt = self.next_receipt.checked_add(1).ok_or(Error::Limit)?;
        let previous = std::mem::replace(&mut self.current, value.clone());
        self.current_receipt = receipt;
        self.queue.push_back(Proposal {
            receipt,
            previous,
            value,
        });
        self.status = PresetStatus::Writing;
        self.pump();
        Ok(receipt)
    }
    fn pump(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        if !self.retired.is_empty() {
            if let Err(retired) = worker.retire(std::mem::take(&mut self.retired)) {
                self.retired = retired;
                return;
            }
        }
        if self.loaded
            && self.flight.is_none()
            && self.waiting.is_none()
            && let Some(proposal) = self.queue.pop_front()
        {
            self.cancel = Cancel::new();
            self.waiting = Some(Request::Save {
                receipt: proposal.receipt,
                value: proposal.value.clone(),
                cancel: self.cancel.clone(),
            });
            self.flight = Some(proposal);
        }
        if let Some(request) = self.waiting.take() {
            self.waiting = worker.submit(request).err();
        }
    }
    /// Driven only by the real worker wake. A source failure settles load, without scheduling any write.
    pub fn poll(&mut self, now: u64) -> Option<Result<u64, Error>> {
        let answer = self.worker.as_ref().and_then(Worker::take);
        let receipt = match answer {
            Some(Answer::Loaded(result)) => {
                self.loaded = true;
                match result {
                    Ok(value) => {
                        self.current = value;
                        self.status = PresetStatus::Ready;
                        Some(Ok(0))
                    }
                    Err(error) => {
                        self.status = PresetStatus::Failed(error.message());
                        Some(Err(error))
                    }
                }
            }
            Some(Answer::Saved { receipt, result }) => {
                if self.flight.as_ref().is_some_and(|p| p.receipt == receipt)
                    && let Some(proposal) = self.flight.take()
                {
                    if receipt == self.current_receipt {
                        match &result {
                            Ok(()) => {
                                self.status = PresetStatus::Saved {
                                    until: now.saturating_add(2200),
                                }
                            }
                            Err(error) => {
                                self.retired.push(Box::new(std::mem::replace(
                                    &mut self.current,
                                    proposal.previous.clone(),
                                )));
                                self.status = PresetStatus::Failed(error.message());
                            }
                        }
                    }
                    // Old lists may own large key/extension trees. Their final drop belongs to the worker too.
                    self.retired.push(Box::new(proposal));
                }
                Some(result.map(|()| receipt))
            }
            None => None,
        };
        if matches!(self.status, PresetStatus::Saved { until } if now >= until) {
            self.status = PresetStatus::Ready;
        }
        self.pump();
        receipt
    }
    pub fn deadline(&self) -> Option<u64> {
        if let PresetStatus::Saved { until } = self.status {
            Some(until)
        } else {
            None
        }
    }
    pub fn finish(&mut self) {
        self.finishing = true;
        self.pump();
    }
    pub fn abandon(&mut self) {
        self.cancel.cancel();
        if let Some(worker) = self.worker.take() {
            let retired = (
                std::mem::replace(&mut self.current, data::blank()),
                self.waiting.take(),
                std::mem::take(&mut self.queue),
                self.flight.take(),
                std::mem::take(&mut self.retired),
            );
            worker.shutdown(Box::new(retired));
        }
        self.loaded = true;
    }
}
impl Drop for Presets {
    fn drop(&mut self) {
        self.abandon();
    }
}
