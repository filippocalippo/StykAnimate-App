//! Per-call ordered draws and their cancellable, single-flight service lane.
use std::sync::Arc;
use styk_doc::{Obj, Value};
use styk_services::{
    Cancel, SpawnError, Spawner,
    random::{Draw, Error, Kind, RandomSource},
    worker::{Worker, run_future},
};

pub fn view(draws: &[Draw]) -> Value {
    let pairs = draws
        .iter()
        .map(|draw| {
            let (kind, value) = match draw {
                Draw::Uuid(id) => ("uuid", Value::str(id)),
                Draw::Random(n) => ("random", Value::Num(*n)),
                Draw::Seed(n) => ("seed", Value::Num(f64::from(*n))),
            };
            Value::array(vec![Value::str(kind), value])
        })
        .collect();
    let mut value = Obj::new();
    value.set("draws", Value::array(pairs));
    value.set("drawPool", Value::Bool(false));
    Value::object(value)
}

pub fn shuffle(authored: f64, random: f64) -> f64 {
    1.0 + (authored + (random * 65533.0).floor()) % 65535.0
}

pub fn seeded(effect: &Value) -> bool {
    effect
        .get("type")
        .and_then(Value::as_str)
        .and_then(styk_eval::vfx::Kind::from_name)
        .is_some_and(styk_eval::vfx::Kind::is_generator)
        && effect
            .path(&["params", "seed"])
            .and_then(Value::as_f64)
            .unwrap_or(1.0)
            == 1.0
}

/// Effects are in source order, before identity remapping. The session alone transforms their values.
pub fn required(method: &str, effects: &[Value]) -> Vec<Kind> {
    let seeds = || {
        effects
            .iter()
            .filter(|effect| seeded(effect))
            .map(|_| Kind::Random)
    };
    match method {
        "addVfxClip" => [Kind::Uuid, Kind::Uuid]
            .into_iter()
            .chain(seeds())
            .collect(),
        "addVfxGroup" => effects
            .iter()
            .map(|_| Kind::Uuid)
            .chain(seeds())
            .chain([Kind::Uuid, Kind::Uuid])
            .collect(),
        "addVfxUserPreset" => effects
            .iter()
            .map(|_| Kind::Uuid)
            .chain([Kind::Uuid, Kind::Uuid])
            .chain(seeds())
            .collect(),
        "addVfxGroupEffect" => [Kind::Uuid].into_iter().chain(seeds()).collect(),
        "pasteVfxClip" | "duplicateVfxClip" => effects
            .iter()
            .map(|_| Kind::Uuid)
            .chain([Kind::Uuid])
            .collect(),
        "addVfx" | "duplicateVfx" | "applyVfxPreset" => {
            effects.iter().map(|_| Kind::Uuid).collect()
        }
        // Legacy paste collisions depend on the destination. Its recipe explicitly counts different-type matches.
        _ => Vec::new(),
    }
}

pub struct Request {
    pub ticket: u64,
    pub kinds: Vec<Kind>,
    pub cancel: Cancel,
}
pub struct Reply {
    pub ticket: u64,
    pub draws: Result<Vec<Draw>, Error>,
}
pub struct Lane {
    worker: Worker<Request, Reply>,
    waiting: Option<Request>,
    cancel: Option<Cancel>,
}
impl Lane {
    pub fn start(
        spawner: &dyn Spawner,
        source: Arc<dyn RandomSource>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, SpawnError> {
        let worker = Worker::start(
            spawner,
            "styk VFX randomness",
            move |request: Request| {
                let draws =
                    run_future(source.draw(&request.kinds, &request.cancel)).and_then(|draws| {
                        styk_services::random::validate(&request.kinds, &draws)?;
                        Ok(draws)
                    });
                Reply {
                    ticket: request.ticket,
                    draws,
                }
            },
            wake,
        )?;
        Ok(Self {
            worker,
            waiting: None,
            cancel: None,
        })
    }
    pub fn request(&mut self, ticket: u64, kinds: Vec<Kind>) -> Result<(), Error> {
        if self.waiting.is_some()
            || self
                .cancel
                .as_ref()
                .is_some_and(|cancel| !cancel.is_cancelled())
        {
            return Err(Error::Unavailable);
        }
        if kinds.len() > styk_services::random::MAX_DRAWS {
            return Err(Error::Limit);
        }
        let cancel = Cancel::new();
        self.waiting = Some(Request {
            ticket,
            kinds,
            cancel,
        });
        self.submit();
        Ok(())
    }
    fn submit(&mut self) {
        if self.cancel.is_none() {
            if let Some(request) = self.waiting.take() {
                let cancel = request.cancel.clone();
                match self.worker.submit(request) {
                    Ok(()) => self.cancel = Some(cancel),
                    Err(request) => self.waiting = Some(request),
                }
            }
        }
    }
    pub fn poll(&mut self) -> Option<Reply> {
        let reply = self.worker.take();
        if reply.is_some() {
            self.cancel = None;
        }
        self.submit();
        reply
    }
    pub fn cancel(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(waiting) = self.waiting.take() {
            waiting.cancel.cancel();
        }
        // An already admitted request retains the slot until its (discarded by ticket) reply lands.
    }
}
impl Drop for Lane {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::Duration;
    struct Threads;
    impl Spawner for Threads {
        fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), SpawnError> {
            std::thread::Builder::new()
                .name(name.into())
                .spawn(job)
                .map(|_| ())
                .map_err(|e| SpawnError(e.to_string()))
        }
    }
    struct Gated {
        calls: AtomicUsize,
        entered: mpsc::SyncSender<()>,
        gate: Mutex<mpsc::Receiver<()>>,
    }
    impl RandomSource for Gated {
        fn draw<'a>(
            &'a self,
            _: &'a [Kind],
            cancel: &'a styk_services::Cancel,
        ) -> styk_services::random::RandomFuture<'a> {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    self.entered.send(()).unwrap();
                    self.gate
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(60))
                        .unwrap();
                }
                if cancel.is_cancelled() {
                    Err(Error::Cancelled)
                } else {
                    Ok(vec![Draw::Random(0.25)])
                }
            })
        }
    }
    #[test]
    fn cancelled_random_request_retires_before_its_successor_and_keeps_receipt_identity() {
        let (entered, entry) = mpsc::sync_channel(1);
        let (release, gate) = mpsc::sync_channel(1);
        let (notify, wakes) = mpsc::sync_channel(4);
        let source = Arc::new(Gated {
            calls: AtomicUsize::new(0),
            entered,
            gate: Mutex::new(gate),
        });
        let mut lane = Lane::start(
            &Threads,
            source.clone(),
            Arc::new(move || {
                notify.send(()).unwrap();
            }),
        )
        .unwrap();
        lane.request(1, vec![Kind::Random]).unwrap();
        entry.recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(lane.request(2, vec![Kind::Random]), Err(Error::Unavailable));
        lane.cancel();
        lane.request(3, vec![Kind::Random]).unwrap();
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
        release.send(()).unwrap();
        wakes.recv_timeout(Duration::from_secs(60)).unwrap();
        let reply = lane.poll().unwrap();
        assert_eq!(reply.ticket, 1);
        assert_eq!(reply.draws, Err(Error::Cancelled));
        wakes.recv_timeout(Duration::from_secs(60)).unwrap();
        let reply = lane.poll().unwrap();
        assert_eq!(reply.ticket, 3);
        assert_eq!(reply.draws, Ok(vec![Draw::Random(0.25)]));
        assert_eq!(source.calls.load(Ordering::SeqCst), 2);
    }
}
