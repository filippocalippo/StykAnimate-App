//! Every platform service the application core runs on, in one value: a front end hands it to the host
//! (`styk_host::Options::services`) and the host starts each part of the core on its share. `styk-platform` builds a
//! platform's own (`styk_platform::services`); a test builds one of fakes ([`fake::services`]). Nothing in the core or the
//! host makes a service of its own, so the same core starts on any platform that can fill this in.

use std::sync::Arc;

use crate::audio::{AudioDecoder, AudioOutput, HostClock};
use crate::clock::{Clock, WallClock};
use crate::files::Files;
use crate::fonts::FontService;
use crate::images::Images;
use crate::memory::MachineMemory;
use crate::random::RandomSource;
use crate::recovery::Recovery;
use crate::shell::reveal::Reveal;
use crate::spawn::Spawner;
use crate::storage::Storage;
use crate::text_environment::TextEnvironment;
use crate::video::VideoService;

/// Opens the output device. Called once, on a worker of the core's (opening can wait for a device).
pub type OpenOutput = Box<dyn FnOnce() -> Result<Box<dyn AudioOutput>, String> + Send>;

/// The sound output: how to open the device, and the clock its positions are stamped on.
pub struct AudioServices {
    pub open: OpenOutput,
    pub clock: Arc<dyn HostClock>,
}

/// The services of one platform. The first group is always there; an optional one that is `None` turns its feature off
/// in a way the core already handles (settings for the run only, no recovery copies, silent playback, no video export).
pub struct Services {
    /// Every worker of the core starts through it.
    pub spawner: Arc<dyn Spawner>,
    /// The monotonic application clock (fixed in an automation run).
    pub clock: Arc<dyn Clock>,
    /// Wall time comparable between launches, and this session's writer id.
    pub wall_clock: Arc<dyn WallClock>,
    /// Bounded cryptographic draws (identities of new effects and documents).
    pub random: Arc<dyn RandomSource>,
    /// Every file a person opens, saves, imports or exports, and My library's folder.
    pub files: Arc<dyn Files>,
    /// PNG decode and encode on a worker (the Library's previews).
    pub images: Arc<dyn Images>,
    /// Showing a folder in the system's file manager. A platform without one answers with an error.
    pub reveal: Arc<dyn Reveal>,
    /// The settings store. `None`: settings live for the run only.
    pub settings: Option<Arc<dyn Storage>>,
    /// The colour pickers' palettes (a store of their own, so their lane never contends with the settings' lock).
    /// `None`: they live for the run only.
    pub palettes: Option<Arc<dyn Storage>>,
    /// Recovery copies of open projects. `None`: no recovery.
    pub recovery: Option<Arc<dyn Recovery>>,
    /// The sound output. `None`: playback is silent.
    pub audio: Option<AudioServices>,
    /// Decodes compressed recordings (playback and the sound of a video). `None`: only WAV plays.
    pub audio_decoder: Option<Arc<dyn AudioDecoder>>,
    /// Video export. `None`: the host refuses a video export with a message.
    pub video: Option<Arc<dyn VideoService>>,
    /// The installed fonts. Not consumed by the core yet (the text tool reads bundled faces); kept for it.
    pub fonts: Option<Arc<dyn FontService>>,
    /// Text smoothing, scale and locale for the font worker. Not consumed by the core yet; kept for it.
    pub text_environment: Option<Arc<dyn TextEnvironment>>,
    /// The machine's memory, read once at start: it sizes the engine's caches. `None`: the engine's middle budget.
    pub memory: Option<MachineMemory>,
    /// The system clipboard: text and the app's own packet between apps. `None`: the core's own clipboard only. Not consumed
    /// by the core yet; kept for it (`Host::clipboard`).
    pub clipboard: Option<Arc<dyn crate::clipboard::SystemClipboard>>,
    /// Where a finished export goes besides its file: the share sheet, the gallery. `None`: an export is a file only. Not
    /// consumed by the core yet; kept for it (`Host::export_destination`).
    pub export_destination: Option<Arc<dyn crate::share::ExportDestination>>,
}

/// Services made of fakes, for tests of the host and the core: nothing touches the machine, files live in memory.
#[cfg(any(test, feature = "test-fakes"))]
pub mod fake {
    use super::*;
    use crate::Cancel;
    use crate::clock::FixedClock;
    use crate::files::FileError;
    use crate::files::fake::MemoryFiles;
    use crate::random::{Draw, Error, Kind, MAX_DRAWS, RandomFuture};
    use crate::recovery::{Record, RecoveryCopy, RecoveryError, RecoveryFuture, Slot};
    use crate::spawn::{Job, SpawnError};
    use crate::storage::fake::MemoryStorage;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Each job on a thread of its own: the core's workers are loops that live as long as their owner.
    #[derive(Default)]
    pub struct Threads;
    impl Spawner for Threads {
        fn spawn(&self, name: &str, job: Job) -> Result<(), SpawnError> {
            std::thread::Builder::new().name(name.chars().take(15).collect()).spawn(job).map(drop).map_err(|error| SpawnError(error.to_string()))
        }
    }

    /// A wall clock standing at one moment, with a fixed writer.
    pub struct FixedWall(pub u64);
    impl WallClock for FixedWall {
        fn unix_millis(&self) -> u64 {
            self.0
        }
        fn writer(&self) -> &str {
            "fake-writer"
        }
    }

    /// Draws from a counter: distinct, well-formed and the same every run.
    #[derive(Default)]
    pub struct Counting(AtomicU64);
    impl RandomSource for Counting {
        fn draw<'a>(&'a self, kinds: &'a [Kind], cancel: &'a Cancel) -> RandomFuture<'a> {
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                if kinds.len() > MAX_DRAWS {
                    return Err(Error::Limit);
                }
                Ok(kinds
                    .iter()
                    .map(|kind| {
                        let n = self.0.fetch_add(1, Ordering::Relaxed) + 1;
                        match kind {
                            Kind::Uuid => Draw::Uuid(format!("{:08x}-0000-4000-8000-{:012x}", n >> 48, n & 0xffff_ffff_ffff)),
                            Kind::Random => Draw::Random((n % 1000) as f64 / 1000.0),
                            Kind::Seed => Draw::Seed(n as u32),
                        }
                    })
                    .collect())
            })
        }
    }

    /// Recovery copies in memory: one per slot, each with a version that changes on every write. A copy is owned by
    /// whoever created or claimed it until it is removed; a second claim is refused.
    #[derive(Default)]
    pub struct MemoryRecovery(Arc<Mutex<Slots>>);
    #[derive(Default)]
    pub struct Slots {
        copies: BTreeMap<String, (Record, Arc<[u8]>)>,
        owned: std::collections::BTreeSet<String>,
        serial: u64,
    }
    impl MemoryRecovery {
        /// The copies kept now, by name and bytes.
        pub fn copies(&self) -> Vec<(String, Arc<[u8]>)> {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).copies.values().map(|(record, bytes)| (record.name.clone(), bytes.clone())).collect()
        }
    }
    impl Recovery for MemoryRecovery {
        fn list<'a>(&'a self, _: &'a Cancel) -> RecoveryFuture<'a, Vec<Record>> {
            Box::pin(async move {
                let slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
                Ok(slots.copies.iter().filter(|(id, _)| !slots.owned.contains(*id)).map(|(_, (record, _))| record.clone()).collect())
            })
        }
        fn create<'a>(&'a self, _: &'a Cancel) -> RecoveryFuture<'a, Arc<dyn RecoveryCopy>> {
            Box::pin(async move {
                let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
                slots.serial += 1;
                let id = format!("00000000-0000-4000-8000-{:012x}", slots.serial);
                let slot = Slot::named(&id).ok_or(RecoveryError::Invalid)?;
                slots.owned.insert(id);
                Ok(Arc::new(MemoryCopy { slot, slots: self.0.clone() }) as Arc<dyn RecoveryCopy>)
            })
        }
        fn claim<'a>(&'a self, record: &'a Record, _: &'a Cancel) -> RecoveryFuture<'a, Arc<dyn RecoveryCopy>> {
            Box::pin(async move {
                let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
                let id = record.slot.id().to_string();
                if slots.owned.contains(&id) {
                    return Err(RecoveryError::Owned);
                }
                match slots.copies.get(&id) {
                    Some((kept, _)) if kept.version == record.version => {}
                    Some(_) => return Err(RecoveryError::Changed),
                    None => return Err(RecoveryError::Missing),
                }
                slots.owned.insert(id);
                Ok(Arc::new(MemoryCopy { slot: record.slot.clone(), slots: self.0.clone() }) as Arc<dyn RecoveryCopy>)
            })
        }
    }
    struct MemoryCopy {
        slot: Slot,
        slots: Arc<Mutex<Slots>>,
    }
    impl RecoveryCopy for MemoryCopy {
        fn slot(&self) -> &Slot {
            &self.slot
        }
        fn read<'a>(&'a self, record: &'a Record, maximum: usize, _: &'a Cancel) -> RecoveryFuture<'a, Arc<[u8]>> {
            Box::pin(async move {
                let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                let (kept, bytes) = slots.copies.get(self.slot.id()).ok_or(RecoveryError::Missing)?;
                if kept.version != record.version {
                    return Err(RecoveryError::Changed);
                }
                if bytes.len() > maximum {
                    return Err(RecoveryError::File(FileError::TooLarge));
                }
                Ok(bytes.clone())
            })
        }
        fn write<'a>(&'a self, previous: Option<&'a Record>, bytes: &'a [u8], name: &'a str, cancel: &'a Cancel) -> RecoveryFuture<'a, Record> {
            Box::pin(async move {
                let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                let current = slots.copies.get(self.slot.id()).map(|(record, _)| record.version);
                if current != previous.map(|record| record.version) {
                    return Err(RecoveryError::Changed);
                }
                if !cancel.begin_commit() {
                    return Err(RecoveryError::File(FileError::Cancelled));
                }
                slots.serial += 1;
                let mut version = [0u8; 32];
                version[..8].copy_from_slice(&slots.serial.to_le_bytes());
                let record = Record { slot: self.slot.clone(), name: crate::recovery::display_name(name), saved_at: format!("2026-01-01T00:00:{:02}.000Z", slots.serial % 60), size: bytes.len(), version, read_only: false, selection: None };
                slots.copies.insert(self.slot.id().to_string(), (record.clone(), Arc::from(bytes)));
                Ok(record)
            })
        }
        fn remove<'a>(&'a self, record: &'a Record, _: &'a Cancel) -> RecoveryFuture<'a, ()> {
            Box::pin(async move {
                let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                if slots.copies.get(self.slot.id()).is_some_and(|(kept, _)| kept.version == record.version) {
                    slots.copies.remove(self.slot.id());
                }
                Ok(())
            })
        }
    }

    /// The stores a test reads back after the host ran.
    #[derive(Clone)]
    pub struct Stores {
        pub files: Arc<MemoryFiles>,
        pub settings: Arc<MemoryStorage>,
        pub palettes: Arc<MemoryStorage>,
        pub recovery: Arc<MemoryRecovery>,
        pub clock: FixedClock,
    }

    /// Services of fakes only: files, settings, palettes and recovery in memory, threads for workers, clocks that move
    /// only when the test moves them, counted randomness, no sound and no video.
    pub fn services() -> (Services, Stores) {
        let stores = Stores { files: Arc::new(MemoryFiles::default()), settings: Arc::default(), palettes: Arc::default(), recovery: Arc::default(), clock: FixedClock::new() };
        (services_on(&stores), stores)
    }

    /// Services of fakes over `stores`: a second start on the same stores is the app started again on what the first
    /// run left.
    pub fn services_on(stores: &Stores) -> Services {
        let stores = stores.clone();
        Services {
            spawner: Arc::new(Threads),
            clock: Arc::new(stores.clock.clone()),
            wall_clock: Arc::new(FixedWall(1_700_000_000_000)),
            random: Arc::new(Counting::default()),
            files: stores.files.clone(),
            images: Arc::new(crate::images::fake::RawImages),
            reveal: Arc::new(crate::shell::reveal::Recorded::default()),
            settings: Some(stores.settings.clone()),
            palettes: Some(stores.palettes.clone()),
            recovery: Some(stores.recovery.clone()),
            audio: None,
            audio_decoder: None,
            video: None,
            fonts: None,
            text_environment: None,
            memory: None,
            clipboard: None,
            export_destination: None,
        }
    }
}
