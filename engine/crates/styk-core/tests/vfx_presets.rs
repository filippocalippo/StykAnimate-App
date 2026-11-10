use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;
use styk_core::vfx::presets::{
    Error, Presets, data,
    store::{FILE, Store},
};
use styk_doc::{Value, json};
use styk_services::{
    Cancel, Job, SpawnError, Spawner,
    files::{FileError, FileFuture},
    storage::{Storage, Update, fake::MemoryStorage},
    worker::run_future,
};

fn parse(s: &str) -> Value {
    json::parse(s.as_bytes()).unwrap()
}
fn clip() -> Value {
    parse(
        r#"{"id":"clip","name":"","target":{"kind":"scene"},"start":0,"duration":null,"offset":0,"strength":1,"fadeIn":0,"fadeOut":0,"enabled":true,"includeAttached":false,"effects":[{"version":2,"id":"effect","type":"tint","enabled":true,"params":{"mix":0.5,"color":123},"future":{"keep":true}}],"keys":{"vfx1:tint:effect:mix":[{"tick":1,"value":0.5,"interpolation":"linear","future":7}]}}"#,
    )
}
fn preset(id: &str, name: &str, created: u64) -> Value {
    data::from_clip(&clip(), name, id, created, None).unwrap()
}
fn file(values: Vec<Value>) -> Value {
    let mut value = data::blank();
    value
        .make_obj()
        .unwrap()
        .set("presets", Value::array(values));
    value
}
fn bytes(value: &Value) -> Vec<u8> {
    json::to_string(value).into_bytes()
}

struct Migration {
    native: MemoryStorage,
    legacy: Vec<u8>,
    reads: AtomicUsize,
}
impl Storage for Migration {
    fn load<'a>(&'a self, name: &'a str, max: usize) -> FileFuture<'a, Option<Arc<[u8]>>> {
        self.native.load(name, max)
    }
    fn load_legacy<'a>(&'a self, _: &'a str, _: usize) -> FileFuture<'a, Option<Arc<[u8]>>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(Some(self.legacy.clone().into())) })
    }
    fn update<'a>(
        &'a self,
        name: &'a str,
        max: usize,
        update: Update,
        cancel: &'a Cancel,
    ) -> FileFuture<'a, ()> {
        self.native.update(name, max, update, cancel)
    }
}
struct Threads;
impl Spawner for Threads {
    fn spawn(&self, name: &str, job: Job) -> Result<(), SpawnError> {
        std::thread::Builder::new()
            .name(name.into())
            .spawn(job)
            .map(|_| ())
            .map_err(|e| SpawnError(e.to_string()))
    }
}
fn started(storage: Arc<dyn Storage>) -> (Presets, mpsc::Receiver<()>) {
    let (send, wake) = mpsc::sync_channel(1);
    (
        Presets::start(
            &Threads,
            storage,
            "en-US".into(),
            Arc::new(move || {
                let _ = send.try_send(());
            }),
        )
        .unwrap(),
        wake,
    )
}
fn receipt(presets: &mut Presets, wake: &mpsc::Receiver<()>) -> Result<u64, Error> {
    for _ in 0..16 {
        if let Some(result) = presets.poll(100) {
            return result;
        }
        wake.recv_timeout(Duration::from_secs(60))
            .expect("preset worker must deliver a real wake");
    }
    panic!("preset worker produced no receipt")
}

#[test]
fn normalization_rejects_individually_deduplicates_before_stable_sort_and_retains_unknowns() {
    let first = preset("same", "First", 10);
    let duplicate = preset("same", "Later duplicate", 99);
    let tie1 = preset("tie1", "Tie one", 20);
    let tie2 = preset("tie2", "Tie two", 20);
    let mut invalid = preset("bad", "Bad", 100);
    invalid
        .make_obj()
        .unwrap()
        .set("name", Value::str("  Bad  "));
    let mut original = file(vec![invalid, first.clone(), duplicate, tie1, tie2]);
    original
        .make_obj()
        .unwrap()
        .set("future", parse("{\"x\":[1,2,3]}"));
    let normalized = data::normalize(&original);
    let values = data::list(normalized.get("presets").unwrap());
    assert_eq!(
        values
            .iter()
            .map(|p| data::text(p, "id"))
            .collect::<Vec<_>>(),
        ["tie1", "tie2", "same"]
    );
    assert_eq!(
        values[2], first,
        "unknown effect/key fields are not reconstructed"
    );
    assert_eq!(normalized.get("future"), original.get("future"));
    assert_eq!(data::normalize(&Value::Null), data::blank());
    assert_eq!(data::name("\u{feff}  A\t\n B\u{a0}"), "A B");
    assert_eq!(data::name(&"😀".repeat(31)).encode_utf16().count(), 60);
    assert_eq!(data::name_key("İ I I\u{307}", "tr-TR"), "i ı i");
    assert_eq!(data::name_key("ΟΣ", "en-US"), "ος");
    let capped = data::normalize(&file(
        (0..61)
            .map(|i| preset(&format!("p{i}"), "Name", i))
            .collect(),
    ));
    assert_eq!(capped.get("presets").unwrap().array_len(), Some(60));
    assert_eq!(
        data::text(&capped.get("presets").unwrap().item(0).unwrap(), "id"),
        "p60"
    );
}

#[test]
fn native_first_legacy_import_once_keeps_bytes_and_unreadable_native_blocks_fallback() {
    let mut legacy = file(vec![preset("legacy", "Legacy", 1)]);
    legacy.make_obj().unwrap().set("future", Value::Bool(true));
    let storage = Arc::new(Migration {
        native: MemoryStorage::default(),
        legacy: bytes(&legacy),
        reads: AtomicUsize::new(0),
    });
    let store = Store::new(storage.clone());
    assert_eq!(run_future(store.load(&Cancel::new())).unwrap(), legacy);
    assert_eq!(storage.native.get(FILE).unwrap(), bytes(&legacy));
    assert_eq!(run_future(store.load(&Cancel::new())).unwrap(), legacy);
    assert_eq!(storage.reads.load(Ordering::SeqCst), 1);
    storage.native.put(FILE, b"unreadable".to_vec());
    assert_eq!(run_future(store.load(&Cancel::new())), Err(Error::Invalid));
    assert_eq!(
        storage.reads.load(Ordering::SeqCst),
        1,
        "an unreadable native file is not absence"
    );
    let (mut owner, wake) = started(storage.clone());
    assert_eq!(receipt(&mut owner, &wake), Err(Error::Invalid));
    owner.finish();
    owner.poll(10_000);
    assert!(owner.idle());
    assert_eq!(storage.native.get(FILE).unwrap(), b"unreadable");
    drop(owner);
    let (mut owner, wake) = started(storage.clone());
    receipt(&mut owner, &wake).unwrap_err();
    owner.save(&clip(), "Explicit", "new", 2).unwrap();
    receipt(&mut owner, &wake).unwrap();
    assert_eq!(
        data::text(
            &data::list(
                json::parse(&storage.native.get(FILE).unwrap())
                    .unwrap()
                    .get("presets")
                    .unwrap()
            )[0],
            "name"
        ),
        "Explicit"
    );
    assert_eq!(storage.legacy, bytes(&legacy), "legacy is read-only");
}

struct Attempt {
    answer: mpsc::SyncSender<bool>,
    finished: mpsc::Receiver<()>,
}
struct Finished(mpsc::Sender<()>);
impl Drop for Finished {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}
struct Gated {
    memory: MemoryStorage,
    attempts: mpsc::SyncSender<Attempt>,
}
impl Storage for Gated {
    fn load<'a>(&'a self, name: &'a str, max: usize) -> FileFuture<'a, Option<Arc<[u8]>>> {
        self.memory.load(name, max)
    }
    fn load_legacy<'a>(&'a self, _: &'a str, _: usize) -> FileFuture<'a, Option<Arc<[u8]>>> {
        Box::pin(async { Ok(None) })
    }
    fn update<'a>(
        &'a self,
        name: &'a str,
        max: usize,
        update: Update,
        cancel: &'a Cancel,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            let (done, finished) = mpsc::channel();
            let _finished = Finished(done);
            let (answer, wait) = mpsc::sync_channel(1);
            let abort = answer.clone();
            cancel.on_cancel(move || {
                let _ = abort.try_send(false);
            });
            self.attempts.send(Attempt { answer, finished }).unwrap();
            let allow = wait.recv_timeout(Duration::from_secs(60)).unwrap();
            if cancel.is_cancelled() {
                return Err(FileError::Cancelled);
            }
            if !allow {
                return Err(FileError::Io("injected write failure".into()));
            }
            self.memory.update(name, max, update, cancel).await
        })
    }
}

#[test]
fn ordered_receipts_match_identity_during_a_b_a_and_a_failure_restores_only_its_predecessor() {
    let (send, attempts) = mpsc::sync_channel(1);
    let storage = Arc::new(Gated {
        memory: MemoryStorage::default(),
        attempts: send,
    });
    let (mut owner, wake) = started(storage.clone());
    receipt(&mut owner, &wake).unwrap();
    let a1 = owner.save(&clip(), "A", "id", 1).unwrap();
    let first = attempts.recv_timeout(Duration::from_secs(60)).unwrap();
    let b = owner.rename("id", "B").unwrap();
    let a2 = owner.rename("id", "A").unwrap();
    assert!(a1 < b && b < a2);
    first.answer.send(false).unwrap();
    assert_eq!(receipt(&mut owner, &wake), Err(Error::Storage));
    assert_eq!(
        data::text(&owner.find("id").unwrap(), "name"),
        "A",
        "equal values do not make the first receipt current"
    );
    attempts
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .answer
        .send(true)
        .unwrap();
    assert_eq!(receipt(&mut owner, &wake), Ok(b));
    attempts
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .answer
        .send(false)
        .unwrap();
    assert_eq!(receipt(&mut owner, &wake), Err(Error::Storage));
    assert_eq!(data::text(&owner.find("id").unwrap(), "name"), "B");
    assert!(owner.idle());
    let saved = json::parse(&storage.memory.get(FILE).unwrap()).unwrap();
    assert_eq!(
        data::text(&saved.get("presets").unwrap().item(0).unwrap(), "name"),
        "B"
    );
}

#[test]
fn loading_refuses_writes_and_abandon_cancels_an_admitted_write_through_its_wake() {
    let spawner = styk_services::ManualSpawner::default();
    let mut pending = Presets::start(
        &spawner,
        Arc::new(MemoryStorage::default()),
        "en".into(),
        Arc::new(|| {}),
    )
    .unwrap();
    assert_eq!(pending.save(&clip(), "A", "id", 0), Err(Error::Loading));
    pending.abandon();
    let (send, attempts) = mpsc::sync_channel(1);
    let storage = Arc::new(Gated {
        memory: MemoryStorage::default(),
        attempts: send,
    });
    let (mut owner, wake) = started(storage.clone());
    receipt(&mut owner, &wake).unwrap();
    owner.save(&clip(), "A", "id", 1).unwrap();
    let attempt = attempts.recv_timeout(Duration::from_secs(60)).unwrap();
    owner.abandon();
    assert!(owner.idle());
    // The cancellation callback already released the blocked worker; no fabricated owner poll is needed.
    attempt
        .finished
        .recv_timeout(Duration::from_secs(60))
        .expect("abandon must wake the waiting write without an external release");
    assert!(storage.memory.get(FILE).is_none());
}

#[test]
fn malformed_legacy_is_left_untouched_and_a_competing_native_file_wins_import() {
    let invalid = Arc::new(Migration {
        native: MemoryStorage::default(),
        legacy: b"broken JSON".to_vec(),
        reads: AtomicUsize::new(0),
    });
    assert_eq!(
        run_future(Store::new(invalid.clone()).load(&Cancel::new())),
        Err(Error::Invalid)
    );
    assert!(invalid.native.get(FILE).is_none());
    assert_eq!(invalid.legacy, b"broken JSON");
    struct Race {
        inner: Migration,
        winner: Vec<u8>,
    }
    impl Storage for Race {
        fn load<'a>(&'a self, n: &'a str, max: usize) -> FileFuture<'a, Option<Arc<[u8]>>> {
            self.inner.load(n, max)
        }
        fn load_legacy<'a>(&'a self, n: &'a str, max: usize) -> FileFuture<'a, Option<Arc<[u8]>>> {
            self.inner.load_legacy(n, max)
        }
        fn update<'a>(
            &'a self,
            n: &'a str,
            max: usize,
            update: Update,
            cancel: &'a Cancel,
        ) -> FileFuture<'a, ()> {
            self.inner.native.put(FILE, self.winner.clone());
            self.inner.update(n, max, update, cancel)
        }
    }
    let winner = file(vec![preset("winner", "Native", 3)]);
    let race = Arc::new(Race {
        inner: Migration {
            native: MemoryStorage::default(),
            legacy: bytes(&file(vec![preset("old", "Legacy", 1)])),
            reads: AtomicUsize::new(0),
        },
        winner: bytes(&winner),
    });
    assert_eq!(
        run_future(Store::new(race.clone()).load(&Cancel::new())).unwrap(),
        winner
    );
    assert_eq!(race.inner.native.get(FILE).unwrap(), bytes(&winner));
}
