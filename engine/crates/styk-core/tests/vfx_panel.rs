//! Panel events, real session history, real worker wakes. No view reads document records.
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};
use styk_core::{
    app::Core,
    commands::{Command, CommandId, Effect},
    inspector::{FieldEvent, Scrub},
    number::StepKeys,
    vfx::{
        Event, Payload, TextEvent, gizmo,
        model::{Binding, CatalogueId, Property, RowId, Scope},
    },
};
use styk_doc::{Value, json};
use styk_services::{
    Job, SpawnError, Spawner,
    clock::WallClock,
    random::{Draw, fake::Scripted},
    storage::fake::MemoryStorage,
};
const SHEET: &[u8] = include_bytes!("../../../tests/edit/startup-sheet.reference.json");
#[path = "vfx_panel/lanes.rs"]
mod lanes;
#[path = "vfx_panel/followup.rs"]
mod followup;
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
struct Wall;
impl WallClock for Wall {
    fn unix_millis(&self) -> u64 {
        1000
    }
    fn writer(&self) -> &str {
        "b2-test"
    }
}
fn uuid(n: u64) -> Draw {
    Draw::Uuid(format!("00000000-0000-4000-8000-{n:012x}"))
}
fn parse(s: &str) -> Value {
    json::parse(s.as_bytes()).unwrap()
}
struct Harness {
    notify: styk_core::frames::Wake,
    storage: Arc<MemoryStorage>,
    files: Arc<styk_services::files::fake::MemoryFiles>,
    core: Core,
    source: Arc<styk_core::screens::FixturePublication>,
    wake: mpsc::Receiver<()>,
    random: Arc<Scripted>,
    notices: Vec<String>,
}
impl Harness {
    fn new(bytes: &[u8], draws: Vec<Draw>) -> Self {
        let reference = json::parse(bytes).unwrap();
        let document = reference
            .get("steps")
            .and_then(|s| s.item(0))
            .and_then(|s| s.get("document").and_then(Value::as_str).map(str::to_owned));
        let bytes = document.as_ref().map_or(bytes, |s| s.as_bytes());
        let (send, wake) = mpsc::sync_channel(1);
        let notify: styk_core::frames::Wake = Arc::new(move || {
            let _ = send.try_send(());
        });
        let spawner = Arc::new(Threads);
        let files = Arc::new(styk_services::files::fake::MemoryFiles::default());
        let engine =
            styk_core::engine::Engine::new(|| 0., styk_core::engine::Budgets::for_device(None));
        let prepared = styk_core::documents::PreparedDocument::open_bytes(
            &engine,
            Arc::from(bytes),
            "Parity.styk",
            &|| false,
        )
        .unwrap();
        let mut documents = styk_core::documents::Documents::new();
        let id = documents.open(prepared).map_err(|(e, _)| e).unwrap();
        documents
            .attach_host(styk_core::documents::HostOptions {
                engine,
                spawner: spawner.clone(),
                files: files.clone(),
                startup: json::parse(include_bytes!("../../../tests/edit/startup.document.json"))
                    .unwrap(),
                clock: std::sync::Arc::new(|| 0.),
                notify: notify.clone(),
            })
            .unwrap();
        let mut core = Core::new(documents);
        core.set_facts(styk_core::facts::Facts::start(spawner.as_ref(), notify.clone()).unwrap());
        let source =
            Arc::new(styk_core::screens::FixturePublication::open(bytes, "Parity.styk").unwrap());
        core.set_source(id, source.clone());
        source
            .publish(
                core.documents.active().unwrap().records().unwrap().clone(),
                core.documents.active().unwrap().revision(),
            )
            .unwrap();
        core.refresh();
        core.start_vfx(spawner.as_ref(), notify.clone()).unwrap();
        let random = Arc::new(Scripted::new(draws));
        let storage = Arc::new(MemoryStorage::default());
        core.start_vfx_services(
            spawner.as_ref(),
            random.clone(),
            Some(storage.clone()),
            Arc::new(Wall),
            "en-US".into(),
            notify.clone(),
        )
        .unwrap();
        let mut h = Self {
            notify,
            storage,
            files,
            core,
            source,
            wake,
            random,
            notices: Vec::new(),
        };
        h.event(Event::Visible(true));
        h.settle();
        h.event(Event::Scope(Scope::Scene));
        h.settle();
        h
    }
    fn take(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Notice(n) = effect {
                self.notices.push(n.message.key.to_string());
            }
        }
    }
    fn dispatch(&mut self, command: Command) {
        let effects = self.core.dispatch(command);
        self.take(effects);
        self.publish();
    }
    fn event(&mut self, event: Event) {
        self.dispatch(Command::Vfx(event));
    }
    fn publish(&mut self) {
        let d = self.core.documents.active().unwrap();
        if let Ok(records) = d.records() {
            self.source.publish(records.clone(), d.revision()).unwrap();
        }
        self.core.refresh();
    }
    fn wake(&mut self) {
        self.wake
            .recv_timeout(Duration::from_secs(60))
            .expect("a real worker wake");
        while self.core.poll_document().is_some() {}
        self.dispatch(Command::Wake { now: 100 });
    }
    fn settle(&mut self) {
        for _ in 0..100 {
            self.publish();
            if !self.core.vfx().pending() && self.core.vfx_idle() {
                return;
            }
            self.wake
                .recv_timeout(Duration::from_secs(60))
                .expect("a real VFX worker wake");
            while self.core.poll_document().is_some() {}
            self.dispatch(Command::Wake { now: 100 });
        }
        panic!("VFX worker did not settle");
    }
    fn session(&mut self, method: &str, args: &str) {
        let id = self.core.documents.active().unwrap().id();
        let args = parse(args).elements().unwrap().iter().collect::<Vec<_>>();
        self.core
            .documents
            .call(id, method, &args, &Value::Null)
            .unwrap()
            .result
            .unwrap();
        self.publish();
        self.settle();
    }
    fn record(&self) -> Value {
        self.core
            .documents
            .active()
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }
    fn bytes(&self) -> String {
        json::to_string(&self.record())
    }
    fn depth(&self) -> usize {
        self.core
            .documents
            .active()
            .unwrap()
            .view()
            .unwrap()
            .history
            .undo
    }
    fn clips(&self) -> Vec<Value> {
        self.record()
            .path(&["_styk", "vfxClips", "clips"])
            .and_then(Value::elements)
            .map(|a| a.iter().collect())
            .unwrap_or_default()
    }
    fn add(&mut self, kind: &str) -> RowId {
        self.event(Event::Action {
            id: CommandId::VfxAdd,
            payload: Payload::Catalogue(CatalogueId::Effect(kind.into())),
        });
        self.settle();
        RowId::Clip(
            self.clips()
                .last()
                .unwrap()
                .get("id")
                .unwrap()
                .as_str()
                .unwrap()
                .into(),
        )
    }
    fn action(&mut self, id: CommandId, row: &RowId) {
        self.event(Event::Action {
            id,
            payload: Payload::Row(row.clone()),
        });
        self.settle();
    }
    fn field(&mut self, binding: &Binding, event: FieldEvent) {
        self.event(Event::Field {
            binding: binding.clone(),
            event,
        });
    }
    fn undo_redo(&mut self, before: &str, after: &str) {
        self.dispatch(Command::Run(CommandId::Undo));
        self.settle();
        assert_bytes(self.bytes(), before);
        self.dispatch(Command::Run(CommandId::Redo));
        self.settle();
        assert_bytes(self.bytes(), after);
    }
}
fn assert_bytes(actual: String, expected: &str) {
    if actual == expected {
        return;
    }
    let at = actual
        .bytes()
        .zip(expected.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or(actual.len().min(expected.len()));
    let sample = |s: &str| {
        String::from_utf8_lossy(&s.as_bytes()[at.saturating_sub(80)..(at + 180).min(s.len())])
            .into_owned()
    };
    panic!(
        "document bytes differ at {at}: actual={:?}, expected={:?}",
        sample(&actual),
        sample(expected)
    );
}
fn binding(row: &RowId, param: &str) -> Binding {
    Binding {
        row: row.clone(),
        property: Property::Parameter(param.into()),
    }
}

impl Harness {
    fn save(&mut self) -> Arc<[u8]> {
        use styk_core::documents::{Effect as Doc, Request};
        let id = self.core.documents.active().unwrap().id();
        let mut effect = self.request(Request::Save {
            document: id,
            save_as: true,
        });
        loop {
            if matches!(effect, Doc::SaveDialog { .. }) {
                break;
            }
            effect = self.completion();
        }
        let Doc::SaveDialog { prompt, .. } = effect else {
            unreachable!()
        };
        let target = styk_services::files::FileTarget::new("Parity.styk");
        self.core
            .dispatch_document(Request::SaveTarget {
                prompt,
                target: Some(target.clone()),
            })
            .unwrap_or_else(|(e, _)| panic!("{e:?}"));
        loop {
            if matches!(self.completion(), Doc::Saved { current: true, .. }) {
                break;
            }
        }
        self.files.get(&target).unwrap()
    }
    fn completion(&mut self) -> styk_core::documents::Effect {
        loop {
            if let Some(effect) = self.core.poll_document() {
                return effect;
            }
            self.wake
                .recv_timeout(Duration::from_secs(60))
                .expect("document service wake");
            self.dispatch(Command::Wake { now: 100 });
        }
    }
    fn request(
        &mut self,
        mut request: styk_core::documents::Request,
    ) -> styk_core::documents::Effect {
        for _ in 0..100 {
            match self.core.dispatch_document(request) {
                Ok(effect) => return effect,
                Err((
                    styk_core::documents::HostError::Documents(
                        styk_core::documents::DocumentsError::Busy,
                    ),
                    retained,
                )) => {
                    request = retained;
                    self.wake();
                }
                Err((error, _)) => panic!("{error:?}"),
            }
        }
        panic!(
            "document request did not settle; VFX pending={}, notices={:?}",
            self.core.vfx().pending(),
            self.notices
        )
    }
}

#[test]
#[ignore = "explicit pinned old-versus-old byte oracle"]
fn vfx_core_saves_equal_the_pinned_reference_after_edits_undo_redo_and_reopen() {
    let directory =
        std::path::PathBuf::from(std::env::var_os("STYK_NATIVE_SAVE_ORACLE").expect("byte oracle"));
    let mut draws = vec![
        uuid(1),
        uuid(2),
        uuid(3),
        uuid(4),
        uuid(5),
        Draw::Random(0.),
        Draw::Random(0.),
    ];
    draws.extend((6..=8).map(uuid));
    let mut h = Harness::new(SHEET, draws);
    let mut glow = None;
    let mut beam = None;
    let mut pasted = None;
    let mut compared = 0;
    for operation in 0..11 {
        match operation {
            0 => glow = Some(h.add("glow")),
            1 => {
                let field = binding(glow.as_ref().unwrap(), "radius");
                h.field(&field, FieldEvent::Focus);
                h.field(&field, FieldEvent::Input("42".into()));
                h.field(&field, FieldEvent::Enter);
                h.settle();
            }
            2 => {
                let row = glow.clone().unwrap();
                h.event(Event::Rename {
                    row: row.clone(),
                    event: TextEvent::Begin,
                });
                h.event(Event::Rename {
                    row: row.clone(),
                    event: TextEvent::Input("Authored".into()),
                });
                h.event(Event::Rename {
                    row,
                    event: TextEvent::Enter,
                });
                h.settle();
            }
            3 => {
                h.event(Event::Action {
                    id: CommandId::VfxToggleKey,
                    payload: Payload::Binding(binding(glow.as_ref().unwrap(), "radius")),
                });
                h.settle();
            }
            4 => {
                h.action(CommandId::VfxCombine, glow.as_ref().unwrap());
                h.add("tint");
            }
            5 => beam = Some(h.add("beam")),
            6 => h.action(CommandId::VfxShuffle, beam.as_ref().unwrap()),
            7 => {
                h.action(CommandId::VfxCopy, glow.as_ref().unwrap());
                h.event(Event::Action {
                    id: CommandId::VfxPaste,
                    payload: Payload::None,
                });
                h.settle();
                pasted = Some(RowId::Clip(
                    h.clips()
                        .last()
                        .unwrap()
                        .get("id")
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .into(),
                ));
            }
            8 => {
                let clip = h
                    .clips()
                    .into_iter()
                    .find(|c| {
                        Some(RowId::Clip(c.get("id").unwrap().as_str().unwrap().into())) == glow
                    })
                    .unwrap();
                let member = RowId::Member {
                    clip: clip.get("id").unwrap().as_str().unwrap().into(),
                    effect: clip
                        .get("effects")
                        .unwrap()
                        .item(0)
                        .unwrap()
                        .get("id")
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .into(),
                };
                h.action(CommandId::VfxDelete, &member);
            }
            9 => h.action(CommandId::VfxMoveUp, pasted.as_ref().unwrap()),
            _ => h.action(CommandId::VfxDelete, pasted.as_ref().unwrap()),
        }
        for phase in 0..3 {
            if phase > 0 {
                h.dispatch(Command::Run(if phase == 1 {
                    CommandId::Undo
                } else {
                    CommandId::Redo
                }));
                h.settle();
            }
            let bytes = h.save();
            let expected = std::fs::read(directory.join(format!("vfx-{compared}.styk"))).unwrap();
            if bytes.as_ref() != expected {
                std::fs::write(directory.join("vfx-actual-mismatch.styk"), &bytes).unwrap();
            }
            assert_eq!(
                bytes.len(),
                expected.len(),
                "operation {operation}, phase {phase} length"
            );
            assert!(
                bytes.as_ref() == expected,
                "operation {operation}, phase {phase} bytes"
            );
            let engine =
                styk_core::engine::Engine::new(|| 0., styk_core::engine::Budgets::for_device(None));
            let prepared = styk_core::documents::PreparedDocument::open_bytes(
                &engine,
                bytes,
                "Parity.styk",
                &|| false,
            )
            .unwrap();
            let mut reopened = styk_core::documents::Documents::new();
            let id = reopened.open(prepared).map_err(|(e, _)| e).unwrap();
            assert_eq!(
                reopened
                    .get(id)
                    .unwrap()
                    .records()
                    .unwrap()
                    .path(&["_styk", "vfxClips"]),
                h.record().path(&["_styk", "vfxClips"])
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 33);
    assert_eq!(h.random.remaining(), 0);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
    println!("VFX_SAVE_BYTES: 33 exact comparisons and reopens passed; no masked fields");
}

#[test]
fn add_rename_remove_and_two_target_add_keep_one_entry_and_exact_undo_redo() {
    let mut h = Harness::new(SHEET, (1..=8).map(uuid).collect());
    let before = h.bytes();
    let row = h.add("glow");
    let after = h.bytes();
    assert_eq!(h.depth(), 1);
    h.undo_redo(&before, &after);
    h.event(Event::Rename {
        row: row.clone(),
        event: TextEvent::Begin,
    });
    h.event(Event::Rename {
        row: row.clone(),
        event: TextEvent::Input("  Glow name  ".into()),
    });
    h.dispatch(Command::Blur);
    h.settle();
    assert_eq!(h.clips()[0].get("name"), Some(&Value::str("Glow name")));
    assert_eq!(h.depth(), 2);
    let renamed = h.bytes();
    h.undo_redo(&after, &renamed);
    h.action(CommandId::VfxDelete, &row);
    let removed = h.bytes();
    h.undo_redo(&renamed, &removed);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn failed_delete_keeps_selection_and_success_clears_it_after_the_receipt() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let before = h.bytes();
    let depth = h.depth();
    styk_core::vfx::testing::fail_call("deleteVfxClip", 1, false);
    h.action(CommandId::VfxDelete, &row);
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), depth);
    assert!(
        h.core.vfx().model().rows[0].selected,
        "refused deletion must retain the selected row"
    );
    assert_eq!(h.notices.len(), 1);
    h.notices.clear();
    h.action(CommandId::VfxDelete, &row);
    assert!(h.clips().is_empty());
    h.dispatch(Command::Run(CommandId::Undo));
    h.settle();
    assert_bytes(h.bytes(), &before);
    assert!(
        !h.core.vfx().model().rows[0].selected,
        "successful deletion clears the old selection"
    );
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn overlapping_gizmos_keep_declaration_order_and_the_chosen_core_event_identity() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("shockwave");
    let radius = binding(&row, "radius");
    h.field(&radius, FieldEvent::Focus);
    h.field(&radius, FieldEvent::Input("0".into()));
    h.field(&radius, FieldEvent::Enter);
    h.settle();
    let handles = h.core.vfx().model().gizmos.clone();
    assert_eq!(
        handles.iter().map(|h| h.kind).collect::<Vec<_>>(),
        [gizmo::Kind::Center, gizmo::Kind::Radius]
    );
    assert_eq!(
        handles[0].point, handles[1].point,
        "overlap keeps the first declaration for A1"
    );
    let before = h.bytes();
    let depth = h.depth();
    h.event(Event::Gizmo(gizmo::Event::Begin {
        row,
        kind: handles[0].kind,
        point: handles[0].point,
    }));
    h.event(Event::Gizmo(gizmo::Event::Move(gizmo::Point {
        x: handles[0].point.x + 12.,
        y: handles[0].point.y + 6.,
    })));
    h.event(Event::Gizmo(gizmo::Event::End { lock: None }));
    h.settle();
    let effect = h.clips()[0].get("effects").unwrap().item(0).unwrap();
    assert_eq!(effect.path(&["params", "radius"]), Some(&Value::Num(0.)));
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn popup_tab_order_and_initial_focus_follow_the_reference_tree() {
    use styk_core::{
        focus::FocusId,
        vfx::{
            PopupKind,
            model::{CatalogueMode, PopupBody},
        },
    };
    let mut h = Harness::new(SHEET, (1..=3).map(uuid).collect());
    let row = h.add("glow");
    h.action(CommandId::VfxCombine, &row);
    h.add("shadow");
    let clip = h.clips()[0].clone();
    let cid = clip.get("id").unwrap().as_str().unwrap();
    for effect in clip.get("effects").unwrap().elements().unwrap().iter() {
        let member = RowId::Member {
            clip: cid.into(),
            effect: effect.get("id").unwrap().as_str().unwrap().into(),
        };
        h.event(Event::Action {
            id: CommandId::VfxToggleKey,
            payload: Payload::Binding(binding(&member, "radius")),
        });
        h.settle();
    }
    let open = |kind| Event::Open {
        kind,
        anchor: Default::default(),
        invoker: FocusId(99),
        keyboard: false,
    };
    h.event(open(PopupKind::Channels(cid.into())));
    let PopupBody::Channels {
        groups, channels, ..
    } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!()
    };
    let mut expected: Vec<_> = ["all", "clear", "close"]
        .into_iter()
        .map(|tool| h.core.vfx().channel_tool_focus(cid, tool))
        .collect();
    for group in groups {
        expected.push(h.core.vfx().channel_group_focus(cid, &group.id));
        for channel in channels.iter().filter(|c| c.group_id == group.id) {
            expected.push(h.core.vfx().channel_focus(cid, &channel.property));
            expected.push(h.core.vfx().channel_only_focus(cid, &channel.property));
        }
    }
    assert_eq!(
        h.core.focus().focused(),
        Some(expected[3]),
        "popup focus follows the reference first input"
    );
    h.core.focus_mut().reconcile(None);
    let actual: Vec<_> = (0..expected.len())
        .map(|_| h.core.focus_mut().tab(true).unwrap())
        .collect();
    assert_eq!(
        actual, expected,
        "popup focus follows the reference tree order"
    );
    h.event(open(PopupKind::Catalogue { combine: None }));
    let search = h.core.vfx().catalogue_search_focus();
    assert_eq!(h.core.focus().focused(), Some(search));
    let expected = [
        h.core.vfx().catalogue_tab_focus(CatalogueMode::Effects),
        h.core.vfx().catalogue_tab_focus(CatalogueMode::Presets),
        search,
    ];
    h.core.focus_mut().reconcile(None);
    let actual: Vec<_> = (0..3)
        .map(|_| h.core.focus_mut().tab(true).unwrap())
        .collect();
    assert_eq!(actual, expected);
    h.core.focus_mut().focus(search);
    let first = match &h.core.vfx().model().popup.as_ref().unwrap().body {
        PopupBody::Catalogue { items, .. } => {
            items
                .iter()
                .flat_map(|i| &i.actions)
                .find(|a| a.command == CommandId::VfxAdd && !a.disabled)
                .unwrap()
                .focus
                .id
        }
        _ => panic!(),
    };
    h.dispatch(Command::Overlay {
        event: styk_core::overlay::host::Event::Key {
            key: "ArrowDown".into(),
            ctrl: false,
            meta: false,
            alt: false,
        },
        now: 100,
    });
    assert_eq!(
        h.core.focus().focused(),
        Some(first),
        "catalogue search ArrowDown reaches the first enabled card through core routing"
    );
    h.event(open(PopupKind::Channels(cid.into())));
    let first = h.core.focus().focused().unwrap();
    let close = h.core.vfx().channel_tool_focus(cid, "close");
    h.core.focus_mut().focus(close);
    h.dispatch(Command::Overlay {
        event: styk_core::overlay::host::Event::Key {
            key: "ArrowDown".into(),
            ctrl: false,
            meta: false,
            alt: false,
        },
        now: 100,
    });
    assert_eq!(
        h.core.focus().focused(),
        Some(first),
        "channel arrows skip tool and Only buttons"
    );
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn scrub_and_text_settlement_commit_once_and_escape_restores_exact_bytes() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let field = binding(&row, "radius");
    let before = h.bytes();
    let depth = h.depth();
    h.field(&field, FieldEvent::Scrub(Scrub::Begin));
    h.field(
        &field,
        FieldEvent::Scrub(Scrub::Delta {
            dx: 4.,
            keys: StepKeys::default(),
        }),
    );
    h.field(
        &field,
        FieldEvent::Scrub(Scrub::Delta {
            dx: 2.,
            keys: StepKeys::default(),
        }),
    );
    h.settle();
    assert_eq!(h.depth(), depth);
    h.field(&field, FieldEvent::Scrub(Scrub::End));
    h.settle();
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    h.field(&field, FieldEvent::Focus);
    h.field(&field, FieldEvent::Input("30".into()));
    h.field(&field, FieldEvent::Escape);
    h.settle();
    assert_bytes(h.bytes(), &after);
    assert_eq!(h.depth(), depth + 1);
    h.field(&field, FieldEvent::Focus);
    h.field(&field, FieldEvent::Input("40".into()));
    h.dispatch(Command::Blur);
    h.settle();
    assert_eq!(h.depth(), depth + 2);
    let valid = h.bytes();
    h.field(&field, FieldEvent::Focus);
    h.field(&field, FieldEvent::Input("80".into()));
    h.field(&field, FieldEvent::Input("invalid".into()));
    h.dispatch(Command::Blur);
    h.settle();
    assert_bytes(h.bytes(), &valid);
    assert_eq!(h.depth(), depth + 2);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn generator_draws_reach_the_nonzero_tick_session_and_shuffle_uses_authored_seed() {
    let mut h = Harness::new(
        SHEET,
        vec![uuid(1), uuid(2), Draw::Random(0.), Draw::Random(0.)],
    );
    h.session("seek", "[9,{\"allowBeyondEnd\":true}]");
    let row = h.add("particles");
    let c = &h.clips()[0];
    assert_eq!(c.get("start"), Some(&Value::Num(9.)));
    assert_eq!(
        c.path(&["effects"])
            .unwrap()
            .item(0)
            .unwrap()
            .path(&["params", "seed"]),
        Some(&Value::Num(1.))
    );
    let before = h.bytes();
    h.action(CommandId::VfxShuffle, &row);
    assert_eq!(
        h.clips()[0]
            .get("effects")
            .unwrap()
            .item(0)
            .unwrap()
            .path(&["params", "seed"]),
        Some(&Value::Num(2.))
    );
    let after = h.bytes();
    h.undo_redo(&before, &after);
    assert_eq!(h.random.remaining(), 0);
    assert_eq!(h.core.documents.active().unwrap().view().unwrap().tick, 9.);
}

#[test]
fn shuffle_uses_the_largest_fraction_and_wraps_without_rerolling() {
    let mut h = Harness::new(
        SHEET,
        vec![
            uuid(1),
            uuid(2),
            Draw::Random(0.),
            Draw::Random(0.),
            Draw::Random(f64::from_bits(1f64.to_bits() - 1)),
            Draw::Random(0.),
        ],
    );
    let row = h.add("particles");
    for expected in [2., 65535., 1.] {
        let before = h.bytes();
        let depth = h.depth();
        h.action(CommandId::VfxShuffle, &row);
        assert_eq!(
            h.clips()[0]
                .get("effects")
                .unwrap()
                .item(0)
                .unwrap()
                .path(&["params", "seed"]),
            Some(&Value::Num(expected))
        );
        assert_eq!(h.depth(), depth + 1);
        let after = h.bytes();
        h.undo_redo(&before, &after);
    }
    assert_eq!(h.random.remaining(), 0);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn animated_shuffle_reads_authored_seed_and_keeps_equal_key_behavior() {
    let mut h = Harness::new(
        SHEET,
        vec![
            uuid(1),
            uuid(2),
            Draw::Random(0.),
            Draw::Random(0.),
            Draw::Random(0.),
            Draw::Random(0.),
        ],
    );
    let row = h.add("particles");
    h.event(Event::Action {
        id: CommandId::VfxToggleKey,
        payload: Payload::Binding(binding(&row, "seed")),
    });
    h.settle();
    h.session("seek", r#"[2,{"allowBeyondEnd":true}]"#);
    h.session("setVfxClipParameter",r#"["00000000-0000-4000-8000-000000000001","00000000-0000-4000-8000-000000000002","seed",400]"#);
    let channel = "vfx1:particles:00000000-0000-4000-8000-000000000002:seed";
    let seed = |h: &Harness| {
        h.clips()[0]
            .get("keys")
            .unwrap()
            .get(channel)
            .unwrap()
            .elements()
            .unwrap()
            .iter()
            .last()
            .unwrap()
            .get("value")
            .unwrap()
            .as_f64()
            .unwrap()
    };
    assert_eq!(seed(&h), 400.);
    let before = h.bytes();
    let depth = h.depth();
    h.action(CommandId::VfxShuffle, &row);
    assert_eq!(
        seed(&h),
        2.,
        "shuffle uses authored seed 1, not sampled seed 400"
    );
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    h.action(CommandId::VfxShuffle, &row);
    assert_eq!(
        h.depth(),
        depth + 1,
        "identical existing shuffle key is a no-op"
    );
    assert_bytes(h.bytes(), &after);
    h.session("seek", r#"[4,{"allowBeyondEnd":true}]"#);
    h.action(CommandId::VfxShuffle, &row);
    assert_eq!(seed(&h), 2.);
    assert_eq!(
        h.depth(),
        depth + 2,
        "equal sampled shuffle adds a missing key"
    );
    assert_eq!(
        h.clips()[0]
            .get("keys")
            .unwrap()
            .get(channel)
            .unwrap()
            .array_len(),
        Some(3)
    );
    assert_eq!(h.random.remaining(), 0);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn key_toggle_copy_and_paste_remap_ids_and_remove_values_only_keys() {
    let mut h = Harness::new(SHEET, (1..=6).map(uuid).collect());
    let row = h.add("glow");
    let field = binding(&row, "radius");
    h.event(Event::Action {
        id: CommandId::VfxToggleKey,
        payload: Payload::Binding(field),
    });
    h.settle();
    assert_eq!(h.clips()[0].get("keys").unwrap().as_obj().unwrap().len(), 1);
    h.action(CommandId::VfxCopy, &row);
    h.event(Event::Action {
        id: CommandId::VfxPaste,
        payload: Payload::None,
    });
    h.settle();
    let clips = h.clips();
    assert_ne!(clips[0].get("id"), clips[1].get("id"));
    assert_ne!(
        clips[0]
            .get("keys")
            .unwrap()
            .as_obj()
            .unwrap()
            .keys()
            .next(),
        clips[1]
            .get("keys")
            .unwrap()
            .as_obj()
            .unwrap()
            .keys()
            .next()
    );
    h.event(Event::Action {
        id: CommandId::VfxPasteValues,
        payload: Payload::None,
    });
    h.settle();
    assert!(
        h.clips()[2]
            .get("keys")
            .unwrap()
            .as_obj()
            .unwrap()
            .is_empty()
    );
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn live_gizmo_and_number_previews_publish_handles_before_settlement() {
    fn published(h: &mut Harness) {
        h.settle();
        for _ in 0..100 {
            if h.core.documents.published().is_some() {
                break;
            }
            h.wake();
        }
        assert!(h.core.documents.published().is_some());
        h.settle();
    }
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    // The production publisher can finish after the edit receipt, with the same history
    // revision. Use its source here, not the fixture's eager publication helper.
    let id = h.core.documents.active().unwrap().id();
    h.core
        .set_source(id, h.core.documents.frame_source(id).unwrap());
    published(&mut h);
    let before = h.bytes();
    let depth = h.depth();
    let initial = h.core.vfx().model().gizmos[0].clone();
    assert_eq!(initial.kind, gizmo::Kind::Radius);
    assert!(!initial.active);
    h.event(Event::Gizmo(gizmo::Event::Begin {
        row: row.clone(),
        kind: initial.kind,
        point: initial.point,
    }));
    h.event(Event::Gizmo(gizmo::Event::Move(gizmo::Point {
        x: initial.point.x + 18.,
        y: initial.point.y,
    })));
    published(&mut h);
    assert_eq!(h.depth(), depth);
    assert_ne!(h.bytes(), before, "the worker admitted the preview");
    assert!(h.core.vfx().model().gizmos[0].active);
    assert_eq!(
        h.core.vfx().model().gizmos[0].point.x,
        initial.point.x + 18.,
        "the handle must follow the live preview before pointer up"
    );
    h.event(Event::Gizmo(gizmo::Event::Cancel));
    published(&mut h);
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.core.vfx().model().gizmos[0].point, initial.point);
    assert!(!h.core.vfx().model().gizmos[0].active);
    assert_eq!(h.depth(), depth);

    let radius = binding(&row, "radius");
    h.field(&radius, FieldEvent::Focus);
    h.field(&radius, FieldEvent::Input("45".into()));
    published(&mut h);
    let live = h.core.vfx().model().gizmos[0].point;
    assert!(!h.core.vfx().model().gizmos[0].active);
    assert_eq!(
        live.x,
        initial.origin.x + 45.,
        "the handle must follow an uncommitted numeric draft too"
    );
    assert_eq!(h.depth(), depth);
    h.field(&radius, FieldEvent::Blur);
    h.settle();
    assert_eq!(h.core.vfx().model().gizmos[0].point, live);
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);

    let RowId::Clip(clip) = &row else {
        unreachable!()
    };
    h.event(Event::Timing {
        clip: clip.clone(),
        whole_animation: false,
    });
    h.settle();
    let range = h.bytes();
    let start = Binding {
        row: row.clone(),
        property: Property::Start,
    };
    h.field(&start, FieldEvent::Focus);
    h.field(&start, FieldEvent::Input("8".into()));
    published(&mut h);
    assert!(
        h.core.vfx().model().gizmos.is_empty(),
        "published timing previews recheck handle eligibility at the unchanged history revision"
    );
    h.field(&start, FieldEvent::Escape);
    published(&mut h);
    assert!(!h.core.vfx().model().gizmos.is_empty());
    assert_bytes(h.bytes(), &range);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn gizmo_events_share_the_session_gesture_and_lock_eligibility() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let before = h.bytes();
    let depth = h.depth();
    let handle = h
        .core
        .vfx()
        .model()
        .gizmos
        .iter()
        .find(|g| g.kind == gizmo::Kind::Radius)
        .unwrap()
        .clone();
    h.event(Event::Gizmo(gizmo::Event::Begin {
        row: row.clone(),
        kind: handle.kind,
        point: handle.point,
    }));
    h.event(Event::Gizmo(gizmo::Event::Move(gizmo::Point {
        x: handle.point.x + 12.,
        y: handle.point.y,
    })));
    h.settle();
    assert_eq!(h.depth(), depth);
    h.event(Event::Gizmo(gizmo::Event::Cancel));
    h.settle();
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), depth);
    h.event(Event::Gizmo(gizmo::Event::Begin {
        row,
        kind: handle.kind,
        point: handle.point,
    }));
    h.event(Event::Gizmo(gizmo::Event::Move(gizmo::Point {
        x: handle.point.x + 15.,
        y: handle.point.y,
    })));
    h.event(Event::Gizmo(gizmo::Event::End { lock: None }));
    h.settle();
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    h.session("setLayerLocked", "[\"scene\",true]");
    assert!(h.core.vfx().model().gizmos.is_empty());
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn exhausted_randomness_never_begins_a_batch_or_adds_history() {
    let mut h = Harness::new(SHEET, vec![uuid(1)]);
    let before = h.bytes();
    h.event(Event::Action {
        id: CommandId::VfxAdd,
        payload: Payload::Catalogue(CatalogueId::Effect("glow".into())),
    });
    h.settle();
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), 0);
    assert_eq!(h.notices, ["native.vfx.randomFailed"]);
    assert!(!h.core.documents.active().unwrap().view().unwrap().editing);
}

fn two_figures() -> Vec<u8> {
    let reference = json::parse(SHEET).unwrap();
    let mut document = parse(
        reference
            .get("steps")
            .unwrap()
            .item(0)
            .unwrap()
            .get("document")
            .unwrap()
            .as_str()
            .unwrap(),
    );
    let frame = document
        .make_obj()
        .unwrap()
        .get_mut("keyframes")
        .unwrap()
        .make_arr()
        .unwrap()
        .first_mut()
        .unwrap()
        .make_obj()
        .unwrap();
    let mut second = frame.get("objects").unwrap().item(0).unwrap();
    second.make_obj().unwrap().set("unique_id", Value::Num(2.));
    second
        .make_obj()
        .unwrap()
        .set("object_slot", Value::Num(1.));
    frame
        .get_mut("objects")
        .unwrap()
        .make_arr()
        .unwrap()
        .push(second);
    frame.set("object_draw_order", parse("[0,1]"));
    frame.set("object_draw_order_unique_ids", parse("[1,2]"));
    json::to_string(&document).into_bytes()
}
#[test]
fn later_multi_target_failure_aborts_the_first_mutation_and_can_retry() {
    let mut h = Harness::new(&two_figures(), (1..=8).map(uuid).collect());
    h.session("selectMany", "[[1,2]]");
    h.event(Event::Scope(Scope::Figure));
    h.settle();
    assert_eq!(
        h.core
            .vfx()
            .model()
            .identity
            .as_ref()
            .unwrap()
            .targets
            .len(),
        2
    );
    let before = h.bytes();
    let depth = h.depth();
    let revision = h.core.documents.active().unwrap().revision();
    styk_core::vfx::testing::fail_call("addVfxClip", 2, false);
    h.event(Event::Action {
        id: CommandId::VfxAdd,
        payload: Payload::Catalogue(CatalogueId::Effect("glow".into())),
    });
    h.settle();
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), depth);
    assert!(!h.core.documents.active().unwrap().view().unwrap().editing);
    assert_eq!(h.core.documents.active().unwrap().revision(), revision);
    assert_eq!(h.notices.len(), 1);
    h.notices.clear();
    h.add("glow");
    assert_eq!(h.clips().len(), 2);
    assert_eq!(h.depth(), depth + 1);
    let after = h.bytes();
    h.undo_redo(&before, &after);
}
#[test]
fn failed_preview_and_commit_cancel_the_owned_gesture_and_escape_routes_to_it() {
    for failing in ["setVfxClipParameter", "commitVfxClipEdit"] {
        let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
        let row = h.add("glow");
        let field = binding(&row, "radius");
        let before = h.bytes();
        let depth = h.depth();
        h.field(&field, FieldEvent::Focus);
        styk_core::vfx::testing::fail_call(failing, 1, false);
        h.field(&field, FieldEvent::Input("42".into()));
        if failing == "commitVfxClipEdit" {
            h.field(&field, FieldEvent::Enter);
        }
        h.settle();
        assert_bytes(h.bytes(), &before);
        assert_eq!(h.depth(), depth);
        assert!(!h.core.documents.active().unwrap().view().unwrap().editing);
        assert_eq!(h.notices.len(), 1);
        h.field(&field, FieldEvent::Focus);
        h.field(&field, FieldEvent::Input("43".into()));
        h.dispatch(Command::Run(CommandId::Cancel));
        h.settle();
        assert_bytes(h.bytes(), &before);
    }
}
#[test]
fn draft_settles_before_save_close_and_document_activation() {
    use styk_core::documents::{Effect as Doc, PreparedDocument, Request};
    for mode in [
        "save",
        "close",
        "tab",
        "slider-save",
        "slider-close",
        "slider-tab",
    ] {
        let intent = mode.strip_prefix("slider-").unwrap_or(mode);
        let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
        let row = h.add("glow");
        let field = binding(&row, "radius");
        let depth = h.depth();
        let id = h.core.documents.active().unwrap().id();
        let other = if intent == "tab" {
            let engine =
                styk_core::engine::Engine::new(|| 0., styk_core::engine::Budgets::for_device(None));
            let prepared = PreparedDocument::open_bytes(
                &engine,
                Arc::from(include_bytes!("../../../tests/edit/startup.document.json").as_slice()),
                "Other.styk",
                &|| false,
            )
            .unwrap();
            let other = h.core.documents.open(prepared).map_err(|(e, _)| e).unwrap();
            h.core.set_source(other, h.source.clone());
            h.core.documents.activate(id).unwrap();
            Some(other)
        } else {
            None
        };
        if mode.starts_with("slider-") {
            h.event(Event::Slider {
                binding: field.clone(),
                event: styk_core::vfx::SliderEvent::Begin,
            });
            h.event(Event::Slider {
                binding: field.clone(),
                event: styk_core::vfx::SliderEvent::Move { value: 42. },
            });
        } else {
            h.field(&field, FieldEvent::Focus);
            h.field(&field, FieldEvent::Input("42".into()));
        }
        if intent == "tab" {
            h.dispatch(Command::Activate(other.unwrap()));
            h.settle();
        } else {
            let request = if intent == "save" {
                Request::Save {
                    document: id,
                    save_as: true,
                }
            } else {
                Request::Close(id)
            };
            let effect = h.request(request);
            assert!(
                matches!(effect, Doc::SaveDialog { .. } | Doc::ConfirmClose { .. }),
                "{intent}: {effect:?}"
            );
        }
        let document = h.core.documents.get(id).unwrap();
        assert_eq!(document.view().unwrap().history.undo, depth + 1);
        assert!(!document.view().unwrap().editing);
        assert_eq!(
            document
                .records()
                .unwrap()
                .path(&["_styk", "vfxClips", "clips"])
                .unwrap()
                .item(0)
                .unwrap()
                .get("effects")
                .unwrap()
                .item(0)
                .unwrap()
                .path(&["params", "radius"]),
            Some(&Value::Num(42.))
        );
    }
}

#[test]
fn combine_reorder_and_member_removal_keep_key_addresses_and_single_entries() {
    let mut h = Harness::new(SHEET, (1..=5).map(uuid).collect());
    let row = h.add("glow");
    h.event(Event::Action {
        id: CommandId::VfxToggleKey,
        payload: Payload::Binding(binding(&row, "radius")),
    });
    h.settle();
    let before = h.bytes();
    let depth = h.depth();
    h.action(CommandId::VfxCombine, &row);
    h.add("tint");
    assert_eq!(h.depth(), depth + 1);
    let combined = h.bytes();
    h.undo_redo(&before, &combined);
    let clip = h.clips()[0].clone();
    let cid = clip.get("id").unwrap().as_str().unwrap();
    let first = clip.get("effects").unwrap().item(0).unwrap();
    let second = clip.get("effects").unwrap().item(1).unwrap();
    let member = RowId::Member {
        clip: cid.into(),
        effect: first.get("id").unwrap().as_str().unwrap().into(),
    };
    h.action(CommandId::VfxMoveDown, &member);
    assert_eq!(
        h.clips()[0]
            .get("effects")
            .unwrap()
            .item(0)
            .unwrap()
            .get("id"),
        second.get("id")
    );
    let reordered = h.bytes();
    h.undo_redo(&combined, &reordered);
    h.action(CommandId::VfxDelete, &member);
    assert_eq!(h.clips()[0].get("effects").unwrap().array_len(), Some(1));
    assert!(
        h.clips()[0]
            .get("keys")
            .unwrap()
            .as_obj()
            .unwrap()
            .is_empty()
    );
    let removed = h.bytes();
    h.undo_redo(&reordered, &removed);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn clip_style_aim_clear_and_beam_drop_are_atomic() {
    use styk_core::vfx::AimTarget;
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), Draw::Random(0.)]);
    let row = h.add("beam");
    let before = h.bytes();
    let depth = h.depth();
    h.event(Event::Choose {
        binding: binding(&row, "style"),
        value: 1.,
    });
    h.settle();
    let params = h.clips()[0]
        .get("effects")
        .unwrap()
        .item(0)
        .unwrap()
        .get("params")
        .unwrap()
        .clone();
    for (key, value) in [
        ("style", 1.),
        ("color", 16724296.),
        ("width", 6.),
        ("wobble", 0.),
        ("charge", 6.),
        ("travel", 2.),
        ("arcs", 0.),
    ] {
        assert_eq!(params.get(key), Some(&Value::Num(value)), "{key}");
    }
    assert_eq!(h.depth(), depth + 1);
    let styled = h.bytes();
    h.undo_redo(&before, &styled);
    let aim = h
        .core
        .vfx()
        .model()
        .gizmos
        .iter()
        .find(|g| g.kind == gizmo::Kind::Aim)
        .unwrap()
        .clone();
    let before = h.bytes();
    let depth = h.depth();
    h.event(Event::Gizmo(gizmo::Event::Begin {
        row: row.clone(),
        kind: aim.kind,
        point: aim.point,
    }));
    h.event(Event::Gizmo(gizmo::Event::Move(gizmo::Point {
        x: aim.point.x - 21.,
        y: aim.point.y + 13.,
    })));
    h.event(Event::Gizmo(gizmo::Event::End { lock: Some((1, 0)) }));
    h.settle();
    assert_eq!(h.depth(), depth + 1);
    let locked = h.bytes();
    h.undo_redo(&before, &locked);
    h.action(CommandId::VfxAimClear, &row);
    let params = h.clips()[0]
        .get("effects")
        .unwrap()
        .item(0)
        .unwrap()
        .get("params")
        .unwrap()
        .clone();
    let frame = h.core.documents.active().unwrap().frame_records().unwrap();
    let object = frame.get("objects").unwrap().item(0).unwrap();
    let doc = h.record();
    assert_eq!(params.get("aimUid"), Some(&Value::Num(0.)));
    assert_eq!(
        params.get("aimX").unwrap().as_f64().unwrap(),
        object.get("root_x").unwrap().as_f64().unwrap()
            / doc.get("canvas_width").unwrap().as_f64().unwrap()
    );
    assert_eq!(
        params.get("aimY").unwrap().as_f64().unwrap(),
        object.get("root_y").unwrap().as_f64().unwrap()
            / doc.get("canvas_height").unwrap().as_f64().unwrap()
    );
    h.event(Event::Aim {
        row: row.clone(),
        target: AimTarget::Handle {
            uid: 99999,
            handle: 4,
        },
    });
    h.settle();
    let retained = h.clips()[0]
        .get("effects")
        .unwrap()
        .item(0)
        .unwrap()
        .get("params")
        .unwrap()
        .clone();
    h.action(CommandId::VfxAimClear, &row);
    let cleared = h.clips()[0]
        .get("effects")
        .unwrap()
        .item(0)
        .unwrap()
        .get("params")
        .unwrap()
        .clone();
    assert_eq!(cleared.get("aimX"), retained.get("aimX"));
    assert_eq!(cleared.get("aimY"), retained.get("aimY"));
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn aim_pick_toggles_feedback_and_escape_without_a_document_edit() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2), Draw::Random(0.), uuid(3)]);
    let row = h.add("beam");
    let before = h.bytes();
    let depth = h.depth();
    h.action(CommandId::VfxAimPick, &row);
    assert!(h.core.vfx().model().aim.as_ref().is_some_and(|a| a.picking));
    assert!(
        h.core.vfx().model().rows[0].aim.as_ref().unwrap().picking,
        "picking feedback must reach the row"
    );
    h.action(CommandId::VfxAimPick, &row);
    assert!(h.core.vfx().model().aim.is_none());
    assert!(!h.core.vfx().model().rows[0].aim.as_ref().unwrap().picking);
    h.action(CommandId::VfxAimPick, &row);
    h.dispatch(Command::Run(CommandId::Cancel));
    h.settle();
    assert!(h.core.vfx().model().aim.is_none());
    assert!(!h.core.vfx().model().rows[0].aim.as_ref().unwrap().picking);
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), depth);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
    h.action(CommandId::VfxCombine, &row);
    h.add("glow");
    let group = &h.core.vfx().model().rows[0];
    assert_eq!(
        group.category,
        styk_core::i18n::Label::key("vfxCatalog.category.looks")
    );
    assert!(group.aim.is_none());
    assert!(group.members[0].aim.is_some());
}

#[test]
fn default_figure_scope_catalogue_channel_groups_and_gizmo_eligibility_are_core_state() {
    use styk_core::vfx::{
        ChannelSelection,
        model::{Easing, PopupBody},
    };
    let mut h = Harness::new(SHEET, (1..=3).map(uuid).collect());
    h.session("select", "[null,-1]");
    h.session("select", "[1,-1]");
    assert_eq!(h.core.vfx().model().scope, Scope::Connected);
    let row = h.add("glow");
    assert_eq!(
        h.clips()[0].get("includeAttached"),
        Some(&Value::Bool(true))
    );
    for field in ["radius", "enabled"] {
        h.event(Event::Action {
            id: CommandId::VfxToggleKey,
            payload: Payload::Binding(binding(&row, field)),
        });
        h.settle();
    }
    h.action(CommandId::VfxChannels, &row);
    let PopupBody::Channels {
        channels, groups, ..
    } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!("channels")
    };
    assert_eq!(channels.len(), 2);
    assert_eq!(groups.len(), 1);
    let clip = h.clips()[0].get("id").unwrap().as_str().unwrap().to_owned();
    let enabled = channels[1].property.clone();
    assert!(!groups[0].show_heading);
    assert_eq!(groups[0].icon, "glow");
    let group_focus = h.core.vfx().channel_group_focus(&clip, &groups[0].id);
    let only_focus = h.core.vfx().channel_only_focus(&clip, &enabled);
    assert_eq!(h.core.focus_mut().focus(group_focus), None);
    assert_eq!(h.core.focus_mut().focus(only_focus), Some(only_focus));
    h.event(Event::Channels {
        clip: clip.clone().into(),
        selection: ChannelSelection::Only(enabled),
    });
    h.settle();
    assert!(h.core.vfx().model().popup.is_none());
    assert_eq!(
        h.core.vfx().model().keys.as_ref().unwrap().easing,
        Some(Easing::Constant)
    );
    for environment in [
        gizmo::Environment {
            effects_enabled: false,
            ..Default::default()
        },
        gizmo::Environment {
            other_drag: true,
            ..Default::default()
        },
    ] {
        h.event(Event::GizmoEnvironment(environment));
        h.settle();
        assert!(h.core.vfx().model().gizmos.is_empty());
    }
    h.event(Event::GizmoEnvironment(Default::default()));
    h.settle();
    assert!(!h.core.vfx().model().gizmos.is_empty());
    h.action(CommandId::VfxEnable, &row);
    assert!(h.core.vfx().model().gizmos.is_empty());
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn playback_hides_selected_vfx_handles_and_stop_restores_them() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    h.add("glow");
    let progress = styk_core::stage::Progress::new();
    let clock = Arc::new(styk_services::clock::FixedClock::new());
    let spawner = Arc::new(Threads);
    let document = h.core.documents.active().unwrap();
    let id = document.id();
    let source: Arc<dyn styk_core::frames::FrameDocument> = h.source.clone();
    let frames = styk_core::frames::Frames::new(
        document.lineage(),
        document.revision(),
        0,
        &source,
        Default::default(),
        spawner.as_ref(),
        clock.clone(),
        progress.wake(),
    )
    .unwrap();
    let host = styk_core::stage::Host::new(frames, [960, 540], Default::default()).unwrap();
    h.core.set_stage(
        id,
        Arc::new(styk_core::stage::Surface::new(
            host,
            spawner,
            clock,
            progress,
            Default::default(),
        )),
    );
    h.core.start_timeline(&Threads, h.notify.clone()).unwrap();
    h.publish();
    for _ in 0..100 {
        if !h.core.timeline().model().pending {
            break;
        }
        h.wake();
    }
    assert!(!h.core.timeline().model().pending);
    h.settle();
    assert!(!h.core.vfx().model().gizmos.is_empty());
    let before = h.bytes();
    let depth = h.depth();
    h.dispatch(Command::Run(CommandId::Play));
    assert!(h.core.timeline().playing());
    h.settle();
    assert!(
        h.core.vfx().model().gizmos.is_empty(),
        "playback excludes the VFX handle model"
    );
    // The timeline answers a stop while its own frame work is still on the worker with a refusal (its area); this
    // test is about the VFX handles, so playback stops once the timeline is idle.
    for _ in 0..100 {
        if !h.core.timeline().model().pending { break; }
        h.wake();
    }
    h.dispatch(Command::Run(CommandId::Play));
    h.settle();
    assert!(!h.core.timeline().playing());
    assert!(!h.core.vfx().model().gizmos.is_empty());
    assert_eq!(h.depth(), depth);
    assert_bytes(h.bytes(), &before);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn legacy_pose_edit_copy_duplicate_reset_and_paste_stay_in_the_session() {
    let mut document = parse(include_str!("../../../tests/edit/startup.document.json"));
    let owner = document
        .make_obj()
        .unwrap()
        .get_mut("keyframes")
        .unwrap()
        .make_arr()
        .unwrap()
        .first_mut()
        .unwrap()
        .make_obj()
        .unwrap()
        .get_mut("objects")
        .unwrap()
        .make_arr()
        .unwrap()
        .first_mut()
        .unwrap()
        .make_obj()
        .unwrap();
    owner.set("_stykVfx",parse(r#"{"figure":[{"version":2,"id":"legacy","type":"shadow","enabled":true,"params":{"offsetX":12,"offsetY":5}}]}"#));
    owner.set("_stykVfxScope", Value::Num(1.));
    let mut h = Harness::new(
        json::to_string(&document).as_bytes(),
        vec![uuid(1), uuid(2)],
    );
    h.event(Event::Scope(Scope::Connected));
    h.settle();
    let row = h
        .core
        .vfx()
        .model()
        .rows
        .iter()
        .find(|r| matches!(r.id, RowId::Legacy { .. }))
        .unwrap()
        .id
        .clone();
    h.event(Event::Select(row.clone()));
    h.settle();
    let before = h.bytes();
    let depth = h.depth();
    let field = Binding {
        row: row.clone(),
        property: Property::ShadowAngle,
    };
    h.field(&field, FieldEvent::Focus);
    h.field(&field, FieldEvent::Input("37".into()));
    h.field(&field, FieldEvent::Enter);
    h.settle();
    assert_eq!(h.depth(), depth + 1);
    let edited = h.bytes();
    h.undo_redo(&before, &edited);
    h.action(CommandId::VfxCopy, &row);
    h.action(CommandId::VfxDuplicate, &row);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
    assert_eq!(
        h.core.vfx().model().rows.len(),
        2,
        "frame={:?}; animation={:?}",
        h.core
            .documents
            .active()
            .unwrap()
            .frame_records()
            .unwrap()
            .get("objects")
            .unwrap()
            .item(0)
            .unwrap()
            .get("_stykVfx"),
        h.record().path(&["_styk", "animation"])
    );
    let duplicate = h.bytes();
    h.undo_redo(&edited, &duplicate);
    h.action(CommandId::VfxReset, &row);
    let reset = h.bytes();
    h.undo_redo(&duplicate, &reset);
    h.event(Event::Action {
        id: CommandId::VfxPaste,
        payload: Payload::LegacyClipboard,
    });
    h.settle();
    let pasted = h.bytes();
    assert_ne!(pasted, reset);
    h.undo_redo(&reset, &pasted);
    h.action(CommandId::VfxDelete, &row);
    let deleted = h.bytes();
    h.undo_redo(&pasted, &deleted);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn my_presets_save_replace_rename_delete_and_key_remapping_through_core_events() {
    use styk_core::{
        focus::FocusId,
        vfx::{PopupKind, presets::store::FILE},
    };
    let mut h = Harness::new(
        SHEET,
        vec![uuid(1), uuid(2), uuid(3), uuid(4), uuid(5), uuid(6)],
    );
    let row = h.add("glow");
    h.event(Event::Action {
        id: CommandId::VfxToggleKey,
        payload: Payload::Binding(binding(&row, "radius")),
    });
    h.settle();
    let RowId::Clip(clip) = row.clone() else {
        panic!()
    };
    let bytes = h.bytes();
    let depth = h.depth();
    let open = |kind| Event::Open {
        kind,
        anchor: Default::default(),
        invoker: FocusId(40),
        keyboard: true,
    };
    h.event(open(PopupKind::SavePreset(clip.clone())));
    h.event(Event::PresetName(TextEvent::Input("  My\t  Glow  ".into())));
    h.event(Event::PresetName(TextEvent::Enter));
    h.settle();
    let file = json::parse(&h.storage.get(FILE).unwrap()).unwrap();
    let saved = file.get("presets").unwrap().item(0).unwrap();
    let id = saved.get("id").unwrap().as_str().unwrap().to_owned();
    assert_eq!(saved.get("name"), Some(&Value::str("My Glow")));
    assert_eq!(
        saved.get("effects").unwrap().item(0).unwrap().get("id"),
        Some(&Value::str("00000000-0000-4000-8000-000000000002"))
    );
    assert!(
        saved
            .path(&[
                "keys",
                "vfx1:glow:00000000-0000-4000-8000-000000000002:radius"
            ])
            .is_some()
    );
    assert_bytes(h.bytes(), &bytes);
    assert_eq!(h.depth(), depth);
    let previous = h.storage.get(FILE).unwrap();
    h.event(open(PopupKind::SavePreset(clip.clone())));
    h.event(Event::PresetName(TextEvent::Input("my glow".into())));
    h.event(Event::PresetName(TextEvent::Enter));
    h.settle();
    assert!(matches!(
        h.core.vfx().model().popup.as_ref().unwrap().body,
        styk_core::vfx::model::PopupBody::Confirm { .. }
    ));
    assert_eq!(h.storage.get(FILE).unwrap(), previous);
    h.event(Event::ClosePopup);
    assert_eq!(h.storage.get(FILE).unwrap(), previous);
    h.event(open(PopupKind::SavePreset(clip)));
    h.event(Event::PresetName(TextEvent::Input("my glow".into())));
    h.event(Event::PresetName(TextEvent::Enter));
    let styk_core::vfx::model::PopupBody::Confirm { confirm, .. } =
        &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!("replacement confirmation")
    };
    let confirm = confirm.clone();
    h.event(Event::Action {
        id: confirm.command,
        payload: confirm.payload,
    });
    h.settle();
    let file = json::parse(&h.storage.get(FILE).unwrap()).unwrap();
    assert_eq!(
        file.get("presets").unwrap().item(0).unwrap().get("name"),
        Some(&Value::str("my glow"))
    );
    assert_eq!(file.get("presets").unwrap().array_len(), Some(1));
    assert_eq!(
        file.get("presets").unwrap().item(0).unwrap().get("id"),
        Some(&Value::str(&id))
    );
    h.event(open(PopupKind::RenamePreset(id.clone().into())));
    h.event(Event::PresetName(TextEvent::Input("Renamed".into())));
    h.event(Event::PresetName(TextEvent::Enter));
    h.settle();
    assert_eq!(
        json::parse(&h.storage.get(FILE).unwrap())
            .unwrap()
            .get("presets")
            .unwrap()
            .item(0)
            .unwrap()
            .get("name"),
        Some(&Value::str("Renamed"))
    );
    h.event(Event::Action {
        id: CommandId::VfxAdd,
        payload: Payload::Catalogue(CatalogueId::User(id.clone().into())),
    });
    h.settle();
    let added = h.clips().last().unwrap().clone();
    assert!(
        added
            .path(&[
                "keys",
                "vfx1:glow:00000000-0000-4000-8000-000000000004:radius"
            ])
            .is_some()
    );
    h.dispatch(Command::Run(CommandId::Undo));
    h.settle();
    assert_bytes(h.bytes(), &bytes);
    h.event(Event::Action {
        id: CommandId::VfxDeletePreset,
        payload: Payload::Name {
            id: Some(id.into()),
            text: String::new(),
        },
    });
    h.settle();
    assert_eq!(
        json::parse(&h.storage.get(FILE).unwrap())
            .unwrap()
            .get("presets")
            .unwrap()
            .array_len(),
        Some(0)
    );
    assert_eq!(h.depth(), depth);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
#[ignore = "explicit pinned old-versus-old gizmo oracle"]
fn gizmo_models_and_each_drag_match_the_pinned_pointer_handlers() {
    let path = std::path::PathBuf::from(
        std::env::var_os("STYK_NATIVE_SAVE_ORACLE").expect("STYK_NATIVE_SAVE_ORACLE"),
    );
    let cases = json::parse(&std::fs::read(path.join("gizmos.json")).unwrap()).unwrap();
    // A1 consumes these facts; its shared router will test actual native hit arbitration.
    let policy = json::parse(&std::fs::read(path.join("gizmo-hit-policy.json")).unwrap()).unwrap();
    assert_eq!(gizmo::HIT_DISTANCE_SQUARED, 11. * 11.);
    assert_eq!(
        gizmo::HIT_BOUNDARY_IS_STRICT,
        policy.get("boundary") == Some(&Value::Null)
    );
    assert_eq!(
        gizmo::NATIVE_HANDLE_WINS_TIES,
        policy.get("nativeTie") == Some(&Value::Null)
    );
    assert_eq!(
        gizmo::FIRST_VFX_HANDLE_WINS_TIES,
        policy.get("vfxTie") == Some(&Value::Num(0.))
    );
    assert_eq!(
        gizmo::AIM_PICK_PRECEDES_HANDLES,
        policy.get("aimFirst") == Some(&Value::str("aim"))
    );
    assert_eq!(
        gizmo::LEFT_BUTTON_ONLY,
        policy.get("rightButton") == Some(&Value::Null)
    );
    let mut compared = 0;
    for case in cases.elements().unwrap().iter() {
        let kind = case.get("type").unwrap().as_str().unwrap();
        let generator = styk_eval::vfx::Kind::from_name(kind)
            .unwrap()
            .is_generator();
        let mut draws = vec![uuid(1), uuid(2)];
        if generator {
            draws.push(Draw::Random(0.));
        }
        let mut document = parse(
            json::parse(SHEET)
                .unwrap()
                .get("steps")
                .unwrap()
                .item(0)
                .unwrap()
                .get("document")
                .unwrap()
                .as_str()
                .unwrap(),
        );
        if let Some(camera) = case.get("camera") {
            for frame in document
                .make_obj()
                .unwrap()
                .get_mut("keyframes")
                .unwrap()
                .make_arr()
                .unwrap()
            {
                frame.make_obj().unwrap().set("camera", camera.clone());
            }
            if let Some(frames) = document
                .make_obj()
                .unwrap()
                .get_mut("_styk")
                .and_then(Value::make_obj)
                .and_then(|s| s.get_mut("frameSources"))
                .and_then(Value::make_obj)
            {
                let ids: Vec<_> = frames.iter().map(|(id, _)| id.clone()).collect();
                for id in ids {
                    frames
                        .get_mut(&id)
                        .unwrap()
                        .make_obj()
                        .unwrap()
                        .set("camera", camera.clone());
                }
            }
        }
        let mut h = Harness::new(json::to_string(&document).as_bytes(), draws);
        if let Some(view) = case.get("view") {
            let progress = styk_core::stage::Progress::new();
            let spawner = Arc::new(Threads);
            let clock = Arc::new(styk_services::clock::FixedClock::new());
            let d = h.core.documents.active().unwrap();
            let id = d.id();
            let source: Arc<dyn styk_core::frames::FrameDocument> = h.source.clone();
            let frames = styk_core::frames::Frames::new(
                d.lineage(),
                d.revision(),
                0,
                &source,
                Default::default(),
                spawner.as_ref(),
                clock.clone(),
                progress.wake(),
            )
            .unwrap();
            let mut host =
                styk_core::stage::Host::new(frames, [960, 540], Default::default()).unwrap();
            let number = |key| view.get(key).unwrap().as_f64().unwrap();
            host.set_view(styk_core::stage::View {
                zoom: number("scale"),
                pan: [number("x"), number("y")],
                rotation: number("rotation"),
                flip: true,
            })
            .unwrap();
            h.core.set_stage(
                id,
                Arc::new(styk_core::stage::Surface::new(
                    host,
                    spawner,
                    clock,
                    progress,
                    Default::default(),
                )),
            );
            h.publish();
            h.settle();
        }
        let row = h.add(kind);
        h.session("setVfxClipParameters",&format!(r#"["00000000-0000-4000-8000-000000000001","00000000-0000-4000-8000-000000000002",{}]"#,json::to_string(case.get("params").unwrap())));
        let handles = h.core.vfx().model().gizmos.clone();
        let expected: Vec<_> = case
            .get("handles")
            .unwrap()
            .elements()
            .unwrap()
            .iter()
            .collect();
        assert_eq!(handles.len(), expected.len(), "{kind}");
        let before = h.bytes();
        let depth = h.depth();
        for (handle, expected) in handles.iter().zip(expected) {
            assert_eq!(
                format!("{:?}", handle.kind),
                expected.get("kind").unwrap().as_str().unwrap(),
                "{kind}"
            );
            let point = |key| {
                let p = expected.get(key).unwrap();
                gizmo::Point {
                    x: p.get("x").unwrap().as_f64().unwrap(),
                    y: p.get("y").unwrap().as_f64().unwrap(),
                }
            };
            assert_eq!(handle.point, point("point"), "{kind}/{:?}", handle.kind);
            h.event(Event::Gizmo(gizmo::Event::Begin {
                row: row.clone(),
                kind: handle.kind,
                point: handle.point,
            }));
            h.event(Event::Gizmo(gizmo::Event::Move(point("moved"))));
            h.event(Event::Gizmo(gizmo::Event::End { lock: None }));
            h.settle();
            let params = h.clips()[0]
                .get("effects")
                .unwrap()
                .item(0)
                .unwrap()
                .get("params")
                .unwrap()
                .clone();
            for (key, value) in expected.get("patch").unwrap().as_obj().unwrap().iter() {
                assert_eq!(
                    params.get(key),
                    Some(value),
                    "{kind}/{:?}/{key}",
                    handle.kind
                );
            }
            if h.depth() > depth {
                let after = h.bytes();
                h.undo_redo(&before, &after);
                h.dispatch(Command::Run(CommandId::Undo));
                h.settle();
            } else {
                assert_bytes(h.bytes(), &before);
            }
            compared += 1;
        }
        assert!(h.notices.is_empty(), "{kind}: {:?}", h.notices);
    }
    assert!(compared > 30);
    println!("VFX_GIZMO_MATCH: {compared} exact core-event drag patches and undo/redo");

    let bounds = json::parse(&std::fs::read(path.join("gizmo-bounds.json")).unwrap()).unwrap();
    for case in bounds.elements().unwrap().iter() {
        let movieclip = case.get("name").and_then(Value::as_str) == Some("movieclip");
        let document = if movieclip {
            include_bytes!("../../../tests/edit/movieclip-playback-sheet.reference.json").to_vec()
        } else {
            two_figures()
        };
        let mut h = Harness::new(&document, vec![uuid(1), uuid(2)]);
        if movieclip {
            h.session("select", "[4,-1]");
        } else {
            h.session("select", "[2,-1]");
            h.session("joinTo", "[1,1]");
            h.session("select", "[1,-1]");
        }
        h.event(Event::Scope(Scope::Figure));
        h.settle();
        h.add("glow");
        if case.get("grouped") == Some(&Value::Bool(true)) {
            h.event(Event::Scope(Scope::Connected));
            h.settle();
        }
        let point = case.get("point").unwrap();
        assert_eq!(
            h.core.vfx().model().gizmos[0].point,
            gizmo::Point {
                x: point.get("x").unwrap().as_f64().unwrap(),
                y: point.get("y").unwrap().as_f64().unwrap()
            },
            "bounds oracle: {}",
            json::to_string(&case)
        );
        assert!(h.notices.is_empty(), "{:?}", h.notices);
    }
    println!("VFX_BOUNDS_MATCH: 3 exact movieclip/connected core handle positions");
}

#[test]
fn catalogue_sections_and_focus_follow_the_reference_modes() {
    use styk_core::{
        focus::FocusId,
        vfx::{
            PopupKind,
            model::{CatalogueMode, PopupBody},
        },
    };
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    h.event(Event::Open {
        kind: PopupKind::Catalogue { combine: None },
        anchor: Default::default(),
        invoker: FocusId(99),
        keyboard: true,
    });
    h.event(Event::CatalogueSearch("beam".into()));
    let PopupBody::Catalogue {
        categories, items, ..
    } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!("catalogue")
    };
    assert_eq!(items.len(), 1);
    assert_eq!(categories.len(), 1);
    assert_eq!(&*categories[0].value, "Generate");
    h.event(Event::CatalogueMode(CatalogueMode::Presets));
    let PopupBody::Catalogue {
        query,
        categories,
        items,
        ..
    } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!("presets")
    };
    assert!(query.is_empty());
    assert_eq!(categories.len(), 1);
    assert_eq!(&*categories[0].value, "Looks");
    assert!(items.len() > 1);
    h.action(CommandId::VfxCombine, &row);
    let PopupBody::Catalogue {
        mode,
        combine,
        items,
        ..
    } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!("combine")
    };
    assert_eq!(*mode, CatalogueMode::Effects);
    assert!(combine.is_some());
    assert!(!items.is_empty());
    let tab = h.core.vfx().catalogue_tab_focus(CatalogueMode::Presets);
    assert_eq!(
        h.core.focus_mut().focus(tab),
        None,
        "hidden tabs cannot take focus"
    );
    h.event(Event::CatalogueMode(CatalogueMode::Presets));
    let PopupBody::Catalogue { mode, .. } = &h.core.vfx().model().popup.as_ref().unwrap().body
    else {
        panic!("combine")
    };
    assert_eq!(*mode, CatalogueMode::Effects);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn catalogue_stills_arrive_through_real_wakes_and_use_bounded_shared_pixels() {
    use styk_core::{
        focus::FocusId,
        vfx::{PopupKind, model::PopupBody},
    };
    let mut h = Harness::new(SHEET, vec![]);
    h.event(Event::Scope(Scope::Figure));
    h.settle();
    h.event(Event::Open {
        kind: PopupKind::Catalogue { combine: None },
        anchor: Default::default(),
        invoker: FocusId(99),
        keyboard: true,
    });
    let mut finished = false;
    for _ in 0..100 {
        let Some(PopupBody::Catalogue { items, .. }) =
            h.core.vfx().model().popup.as_ref().map(|p| &p.body)
        else {
            panic!("catalogue is mounted in core")
        };
        let generators:Vec<_>=items.iter().filter(|i|matches!(&i.id,CatalogueId::Effect(name) if styk_eval::vfx::Kind::from_name(name).unwrap().is_generator())).collect();
        assert_eq!(generators.len(), 5);
        if generators.iter().all(|i| i.preview.is_some()) {
            for item in generators {
                let preview = item.preview.as_ref().unwrap();
                assert_eq!(
                    (preview.width, preview.height, preview.rgba.len()),
                    (240, 160, 240 * 160 * 4)
                );
                assert!(
                    preview
                        .rgba
                        .chunks_exact(4)
                        .any(|p| p != &preview.rgba[..4]),
                    "rendered still has artwork"
                );
                if let Some(root) = std::env::var_os("STYK_NATIVE_SAVE_ORACLE") {
                    let CatalogueId::Effect(name) = &item.id else {
                        unreachable!()
                    };
                    std::fs::write(
                        std::path::PathBuf::from(root).join(format!("preview-{name}.rgba")),
                        &preview.rgba,
                    )
                    .unwrap();
                }
            }
            finished = true;
            break;
        }
        h.wake
            .recv_timeout(Duration::from_secs(60))
            .expect("catalogue picture worker wake");
        while h.core.poll_document().is_some() {}
        h.dispatch(Command::Wake { now: 100 });
    }
    assert!(finished);
    h.event(Event::ClosePopup);
    assert!(h.core.vfx().model().popup.is_none());
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn a_large_effect_list_projects_only_the_visible_window_off_the_interface_thread() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use styk_core::frames::FrameDocument;
    struct Observed {
        source: Arc<styk_core::screens::FixturePublication>,
        interface: std::thread::ThreadId,
        snapshots: AtomicUsize,
    }
    impl FrameDocument for Observed {
        fn snapshot(&self, revision: u64, epoch: u64) -> Option<Arc<styk_engine::Generation>> {
            assert_ne!(
                std::thread::current().id(),
                self.interface,
                "VFX projection must stay on its worker"
            );
            self.snapshots.fetch_add(1, Ordering::SeqCst);
            self.source.snapshot(revision, epoch)
        }
    }
    let mut seed = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    seed.add("glow");
    let clip = seed.clips()[0].clone();
    let mut document = seed.record();
    let clips = (0..512)
        .map(|i| {
            let mut clip = clip.clone();
            let fields = clip.make_obj().unwrap();
            fields.set("id", Value::str(&format!("clip-{i}")));
            // Many rows across the take, without exceeding today's simultaneous-effect limit.
            fields.set("start", Value::Num(f64::from(i)));
            fields.set("duration", Value::Num(1.));
            clip
        })
        .collect();
    document
        .make_obj()
        .unwrap()
        .get_mut("_styk")
        .unwrap()
        .make_obj()
        .unwrap()
        .get_mut("vfxClips")
        .unwrap()
        .make_obj()
        .unwrap()
        .set("clips", Value::array(clips));
    drop(seed);
    let mut h = Harness::new(json::to_string(&document).as_bytes(), vec![]);
    h.event(Event::Filter(styk_core::vfx::model::Filter::All));
    h.settle();
    assert_eq!(h.core.vfx().model().rows_total, 512);
    assert_eq!(h.core.vfx().model().rows.len(), 128);
    h.event(Event::Select(RowId::Clip("clip-0".into())));
    h.settle();
    let observed = Arc::new(Observed {
        source: h.source.clone(),
        interface: std::thread::current().id(),
        snapshots: AtomicUsize::new(0),
    });
    h.core
        .set_source(h.core.documents.active().unwrap().id(), observed.clone());
    h.event(Event::Viewport {
        first: 400,
        count: 7,
    });
    h.settle();
    let model = h.core.vfx().model();
    assert_eq!(model.rows_total, 512);
    assert_eq!(model.rows_offset, 400);
    assert_eq!(
        model.rows.len(),
        7,
        "the interface receives only the requested visible rows"
    );
    assert_eq!(model.rows[0].id, RowId::Clip("clip-400".into()));
    assert_eq!(
        model.viewport,
        styk_core::vfx::model::Viewport {
            first: 400,
            count: 7
        }
    );
    assert_eq!(
        h.core.vfx().projected_row_models(),
        7,
        "no discarded offscreen control model"
    );
    assert!(
        observed.snapshots.load(Ordering::SeqCst) > 0,
        "the real worker produced the projection"
    );
}

#[test]
fn escape_consumes_an_admitted_single_command_receipt_and_next_edit_runs() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let before = h.bytes();
    let depth = h.depth();
    h.event(Event::Action {
        id: CommandId::VfxEnable,
        payload: Payload::Row(row.clone()),
    });
    for _ in 0..100 {
        if h.core.documents.active().unwrap().view().is_err() {
            break;
        }
        h.wake();
    }
    assert!(
        h.core.documents.active().unwrap().view().is_err(),
        "the command must own the session before Escape"
    );
    h.dispatch(Command::Run(CommandId::Cancel));
    h.settle();
    assert_eq!(h.depth(), depth + 1);
    let toggled = h.bytes();
    assert_ne!(before, toggled);
    h.undo_redo(&before, &toggled);
    h.action(CommandId::VfxEnable, &row);
    assert_bytes(h.bytes(), &before);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn busy_keeps_each_calls_draws_and_escape_aborts_partial_multi_target_work() {
    for abort in [false, true] {
        let mut h = Harness::new(&two_figures(), (1..=4).map(uuid).collect());
        h.session("selectMany", "[[1,2]]");
        h.event(Event::Scope(Scope::Figure));
        h.settle();
        let before = h.bytes();
        let depth = h.depth();
        styk_core::vfx::testing::fail_call("addVfxClip", 2, true);
        h.event(Event::Action {
            id: CommandId::VfxAdd,
            payload: Payload::Catalogue(CatalogueId::Effect("glow".into())),
        });
        loop {
            h.wake.recv_timeout(Duration::from_secs(60)).unwrap();
            while h.core.poll_document().is_some() {}
            h.dispatch(Command::Wake { now: 100 });
            if h.core.documents.active().unwrap().records().is_ok() && h.clips().len() == 1 {
                break;
            }
        }
        if abort {
            h.dispatch(Command::Run(CommandId::Cancel));
        } else {
            h.dispatch(Command::Wake { now: 100 });
        }
        h.settle();
        assert_eq!(h.random.remaining(), 0);
        assert!(!h.core.documents.active().unwrap().view().unwrap().editing);
        if abort {
            assert_bytes(h.bytes(), &before);
            assert_eq!(h.depth(), depth);
        } else {
            assert_eq!(h.clips().len(), 2);
            assert_eq!(h.depth(), depth + 1);
            let after = h.bytes();
            h.undo_redo(&before, &after);
        }
        assert!(h.notices.is_empty(), "{:?}", h.notices);
    }
}

#[test]
fn gizmos_measure_movieclip_artwork_and_connected_descendants_through_core_events() {
    let tape = include_bytes!("../../../tests/edit/movieclip-playback-sheet.reference.json");
    let mut h = Harness::new(tape, vec![uuid(1), uuid(2)]);
    h.session("select", "[4,-1]");
    h.event(Event::Scope(Scope::Figure));
    h.settle();
    h.add("glow");
    assert_eq!(h.core.vfx().model().target_icon, "movieclip");
    let params = h.clips()[0]
        .get("effects")
        .unwrap()
        .item(0)
        .unwrap()
        .get("params")
        .unwrap()
        .clone();
    let frame = h.core.documents.active().unwrap().frame_records().unwrap();
    let object = frame
        .get("objects")
        .unwrap()
        .elements()
        .unwrap()
        .iter()
        .find(|o| o.get("unique_id") == Some(&Value::Num(4.)))
        .unwrap();
    let radius = params.get("radius").unwrap().as_f64().unwrap()
        * object.get("scale").unwrap().as_f64().unwrap().abs();
    // The frozen interface fixture measures the painted instance at [146,164,209,452], not its empty handle.
    assert_eq!(
        h.core.vfx().model().gizmos[0].point,
        gizmo::Point {
            x: 146. + 209. / 2. + radius,
            y: 164. + 452. / 2.
        }
    );
    assert!(h.notices.is_empty(), "{:?}", h.notices);
    let mut h = Harness::new(&two_figures(), vec![uuid(1), uuid(2)]);
    h.session("select", "[2,-1]");
    h.session("joinTo", "[1,1]");
    h.session("select", "[1,-1]");
    h.event(Event::Scope(Scope::Figure));
    h.settle();
    h.add("glow");
    let part = h.core.vfx().model().gizmos[0].point;
    let before = h.bytes();
    h.event(Event::Scope(Scope::Connected));
    h.settle();
    let assembly = h.core.vfx().model().gizmos[0].point;
    assert_ne!(part, assembly);
    let after = h.bytes();
    h.undo_redo(&before, &after);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn escape_after_rename_admission_consumes_its_receipt() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    h.event(Event::Rename {
        row: row.clone(),
        event: TextEvent::Begin,
    });
    h.event(Event::Rename {
        row: row.clone(),
        event: TextEvent::Input("Published".into()),
    });
    h.event(Event::Rename {
        row: row.clone(),
        event: TextEvent::Enter,
    });
    h.event(Event::Rename {
        row: row.clone(),
        event: TextEvent::Escape,
    });
    h.settle();
    assert_eq!(h.clips()[0].get("name"), Some(&Value::str("Published")));
    h.action(CommandId::VfxDelete, &row);
    assert!(h.clips().is_empty());
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn focus_loss_retains_an_accepted_creation_while_its_random_source_is_pending() {
    use styk_services::random::{Error, Kind, RandomFuture, RandomSource};
    struct Gated {
        entered: mpsc::SyncSender<()>,
        release: std::sync::Mutex<mpsc::Receiver<()>>,
    }
    impl RandomSource for Gated {
        fn draw<'a>(
            &'a self,
            _: &'a [Kind],
            cancel: &'a styk_services::Cancel,
        ) -> RandomFuture<'a> {
            Box::pin(async move {
                self.entered.send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(60))
                    .unwrap();
                if cancel.is_cancelled() {
                    Err(Error::Cancelled)
                } else {
                    Ok(vec![uuid(1), uuid(2)])
                }
            })
        }
    }
    let mut h = Harness::new(SHEET, Vec::new());
    let (entered, entry) = mpsc::sync_channel(1);
    let (release, gate) = mpsc::sync_channel(1);
    h.core
        .start_vfx_services(
            &Threads,
            Arc::new(Gated {
                entered,
                release: std::sync::Mutex::new(gate),
            }),
            None,
            Arc::new(Wall),
            "en-US".into(),
            h.notify.clone(),
        )
        .unwrap();
    h.event(Event::Action {
        id: CommandId::VfxAdd,
        payload: Payload::Catalogue(CatalogueId::Effect("glow".into())),
    });
    entry.recv_timeout(Duration::from_secs(60)).unwrap();
    h.dispatch(Command::Blur);
    release.send(()).unwrap();
    h.settle();
    assert_eq!(h.clips().len(), 1, "accepted creation survives focus loss");
    assert_eq!(h.depth(), 1);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn save_barrier_displays_a_failed_commit_and_completes_its_cleanup() {
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    let row = h.add("glow");
    let before = h.bytes();
    let depth = h.depth();
    let field = binding(&row, "radius");
    h.field(&field, FieldEvent::Focus);
    h.field(&field, FieldEvent::Input("42".into()));
    h.settle();
    styk_core::vfx::testing::fail_call("commitVfxClipEdit", 1, false);
    let id = h.core.documents.active().unwrap().id();
    assert!(
        h.core
            .dispatch_document(styk_core::documents::Request::Save {
                document: id,
                save_as: true
            })
            .is_err()
    );
    let message = h
        .core
        .overlays()
        .messages()
        .current()
        .expect("the lifecycle barrier must display its refusal");
    assert_eq!(
        message.text,
        h.core.presentation().text(&styk_core::i18n::Msg::new(
            "errors.editorVfx.theEffectNoLongerExists"
        ))
    );
    h.settle();
    assert_bytes(h.bytes(), &before);
    assert_eq!(h.depth(), depth);
    assert!(!h.core.documents.active().unwrap().view().unwrap().editing);
    assert!(matches!(
        h.request(styk_core::documents::Request::Save {
            document: id,
            save_as: true
        }),
        styk_core::documents::Effect::SaveDialog { .. }
    ));
}

#[test]
fn a_lost_finger_or_a_second_finger_ends_an_effect_handle_drag() {
    use styk_core::stage::{Event as Stage, Progress, input::{Button, Pointer, PointerKind, PointerPhase}};
    /// With the stage's runtime started its wakes go to `progress`, the panel's to the harness: poll both until `ready`.
    fn until(h: &mut Harness, progress: &Progress, ready: impl Fn(&Harness) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let _ = progress.poll(std::task::Waker::noop());
            while h.wake.try_recv().is_ok() {}
            while h.core.poll_document().is_some() {}
            h.dispatch(Command::Wake { now: 100 });
            if ready(h) { return; }
            assert!(std::time::Instant::now() < deadline, "the panel never reached the state the test waits for");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let mut h = Harness::new(SHEET, vec![uuid(1), uuid(2)]);
    h.add("glow");
    let id = h.core.documents.active().unwrap().id();
    h.core.set_source(id, h.core.documents.frame_source(id).unwrap());
    // The stage the fingers press on (the panel's other tests need none).
    let progress = Progress::new();
    h.core.start_runtime(Arc::new(Threads), Arc::new(styk_services::FixedClock::new()), progress.clone()).unwrap();
    until(&mut h, &progress, |h| h.core.stage().is_some() && !h.core.vfx().model().gizmos.is_empty() && !h.core.vfx().pending() && h.core.vfx_idle());
    let (before, depth) = (h.bytes(), h.depth());
    let handle = h.core.vfx().model().gizmos[0].clone();
    // The document's bytes when the session is home (it is out on its worker while a preview is made).
    fn now(h: &Harness) -> Option<String> { h.core.documents.active()?.records().ok().map(json::to_string) }
    let finger = |id: u32, phase, at: [f64; 2], time: u64| Command::Stage(Stage::Pointer(Pointer {
        id, phase, point: at, button: Button::Left, modifiers: styk_services::input::Modifiers::NONE, kind: PointerKind::Finger, time,
    }));
    let at = [handle.point.x, handle.point.y];
    for second_finger in [false, true] {
        // A fingertip a little off the handle still takes it.
        h.dispatch(finger(1, PointerPhase::Down, [at[0] + 6.0, at[1] - 9.0], 0));
        h.dispatch(finger(1, PointerPhase::Move, [at[0] + 24.0, at[1] - 9.0], 40));
        until(&mut h, &progress, |h| h.core.vfx().model().gizmos.first().is_some_and(|g| g.active) && now(h).is_some_and(|bytes| bytes != before));
        if second_finger { h.dispatch(finger(2, PointerPhase::Down, [20.0, 20.0], 60)); }
        else { h.dispatch(finger(1, PointerPhase::Cancel, [at[0] + 24.0, at[1] - 9.0], 60)); }
        until(&mut h, &progress, |h| h.core.vfx().model().gizmos.first().is_some_and(|g| !g.active) && !h.core.vfx().pending() && h.core.vfx_idle() && now(h).is_some_and(|bytes| bytes == before));
        assert_eq!(h.depth(), depth, "a cancelled drag leaves no history entry (second finger: {second_finger})");
        if second_finger {
            h.dispatch(finger(1, PointerPhase::Up, [at[0] + 24.0, at[1] - 9.0], 100));
            h.dispatch(finger(2, PointerPhase::Up, [20.0, 20.0], 110));
        }
    }
}
