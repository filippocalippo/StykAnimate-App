//! The rest of what the sheet changes and shows: the frame clipboard, easing, a layer's copy, the sound under the sheet,
//! and the parts of the model made from them (the selection's easing, the exposure grip, the audio lane, the cards'
//! pictures, the edge scroll of a drag).
use super::*;
use crate::timeline::audio::{self as lane, Edit as AudioEdit};
use crate::timeline::easing::Easing;

/// A refusal because the document is busy (a save, a worker turn): the edit waits for it instead of being refused.
pub(crate) fn busy(message: &Msg) -> bool {
    message.key == crate::documents::DocumentsError::Busy.message_key()
}

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs {
        out.set(key, value.clone());
    }
    Value::object(out)
}
fn strings(ids: &[String]) -> Value {
    Value::array(ids.iter().map(|id| Value::str(id)).collect())
}

/// The base64 chunks of an embedded recording (`CHUNK_BYTES` of the session: 192 KiB).
const CHUNK: usize = 192 * 1024;
/// The largest recording a project embeds (`MAX_FILE_BYTES`).
const MAX_FILE: u64 = 32 * 1024 * 1024;

/// Reads a recording into the asset `importAudio` takes: its bytes in chunks, its length and its waveform's peaks
/// (`audio-timeline.mjs` `importFile`). On the import lane, never the interface thread.
pub(crate) fn read_recording(job: ImportJob) -> Result<Value, Msg> {
    let failed = || Msg::new("native.timeline.audioUnreadable");
    // Through the platform's files: a path, or a provider's document the picker gave.
    let bytes = match styk_services::worker::run_future(job.files.read(&job.path, MAX_FILE as usize, &styk_services::Cancel::new())) {
        Ok(bytes) => bytes,
        Err(styk_services::files::FileError::TooLarge) => return Err(Msg::new("native.timeline.audioTooLarge")),
        Err(_) => return Err(failed()),
    };
    let size = bytes.len() as u64;
    if size == 0 {
        return Err(Msg::new("native.timeline.audioTooLarge"));
    }
    let shared = Arc::new(crate::audio::SourceBytes::new(bytes.to_vec()));
    drop(bytes);
    // A plain WAV is read as it is; anything else through the platform's decoder (FFmpeg on the desktop, the media codec on
    // Android) for its length and waveform. The project keeps the original bytes, never the decoded ones.
    let source = match crate::audio::inspect_wave(shared.clone()) {
        Ok(source) => source,
        Err(_) => {
            let decoder = job.decoder.as_ref().ok_or_else(|| Msg::new("native.timeline.audioWavOnly"))?;
            let limit = crate::audio::CACHE_BYTES;
            let mut reserve = |bytes: u64| if bytes > limit { Err(styk_services::audio::AudioError::OverBudget { needed: bytes, limit }) } else { Ok(()) };
            let decoded = decoder.decode(shared.as_slice(), 0.0, &mut reserve, &styk_services::Cancel::new()).map_err(|error| match error {
                styk_services::audio::AudioError::OverBudget { .. } => Msg::new("errors.audioEngine.theActiveAudioMixExceedsThe768Mib"),
                _ => failed(),
            })?;
            crate::audio::inspect_wave(Arc::new(crate::audio::SourceBytes::new(decoded))).map_err(|_| failed())?
        }
    };
    let peaks = crate::audio::wave_peaks(&source);
    let name = Some(job.path.name()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Audio".into()).chars().take(240).collect::<String>();
    let chunks = shared
        .as_slice()
        .chunks(CHUNK)
        .map(|chunk| {
            let mut text = Vec::with_capacity(chunk.len() / 3 * 4 + 4);
            styk_doc::json::base64_into(chunk, &mut text);
            object(&[("data_base64", Value::str(&String::from_utf8_lossy(&text)))])
        })
        .collect();
    Ok(object(&[
        ("id", Value::str(&job.id)),
        ("name", Value::str(&name)),
        ("size", Value::Num(size as f64)),
        ("duration", Value::Num(source.duration)),
        ("chunks", Value::array(chunks)),
        ("peaks", Value::array(peaks.into_iter().map(|p| Value::Num((p * 1000.).round() / 1000.)).collect())),
    ]))
}

/// A fresh identity for the session to draw (`D18`): random version-4 text.
fn uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let state = std::collections::hash_map::RandomState::new();
    let word = |salt: u64| {
        let mut hash = state.build_hasher();
        hash.write_u64(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) ^ salt);
        hash.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        hash.finish()
    };
    let (a, b) = (word(0x9e37), word(0x7f4a));
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, 0x8000 | (b >> 48) & 0x3fff, b & 0xffff_ffff_ffff)
}

impl Panel {
    fn call_now(&mut self, documents: &mut Documents, session: &mut answers::Session, method: &str, args: &[Value]) -> Result<Value, Msg> {
        let document = documents.active().map(|d| d.id()).ok_or_else(invalid)?;
        answers::call(documents, document, method, args, session)
    }
    /// A call that makes new sound identities: the session draws them from a small pool handed with it.
    fn call_drawn(&mut self, documents: &mut Documents, session: &mut answers::Session, method: &str, args: &[Value]) -> Result<Value, Msg> {
        let document = documents.active().map(|d| d.id()).ok_or_else(invalid)?;
        let draws = (0..3).map(|_| Value::array(vec![Value::str("uuid"), Value::str(&uuid())])).collect();
        let view = object(&[("draws", Value::array(draws)), ("drawPool", Value::Bool(true))]);
        match documents.call(document, method, args, &view) {
            Ok(answer) => session.take(answer),
            Err(error) => Err(Msg::owned(error.message_key().to_owned())),
        }
    }
    /// Several session calls as one history entry (`movieclipBatch`); an error abandons all of them.
    fn batch(&mut self, label: &str, documents: &mut Documents, session: &mut answers::Session, run: impl FnOnce(&mut Self, &mut Documents, &mut answers::Session) -> Result<(), Msg>) -> Result<(), Msg> {
        self.call_now(documents, session, "beginBatch", &[Value::str(label)])?;
        match run(self, documents, session) {
            Ok(()) => self.call_now(documents, session, "endBatch", &[]).map(drop),
            Err(message) => {
                let _ = self.call_now(documents, session, "abortBatch", &[]);
                Err(message)
            }
        }
    }
    /// The chosen layers that hold frames and the frames chosen, as the menus and the commands read them.
    fn chosen_frames(&self, view: &ViewState) -> (Vec<String>, usize, usize) {
        let tick = self.model.tick.max(0.).floor() as usize;
        let ids: Vec<String> = {
            let mut ids: Vec<String> = view
                .layers()
                .iter()
                .filter(|id| self.projection.as_ref().is_some_and(|p| p.row_index.get(*id).is_some_and(|&at| !p.rows[at].folder)))
                .cloned()
                .collect();
            if ids.is_empty() && !self.model.active_layer.is_empty() {
                ids.push(self.model.active_layer.clone());
            }
            ids
        };
        (ids, view.range().first().unwrap_or(tick), view.range().last().unwrap_or(tick))
    }
    /// Simple mode's chosen cards as frame ranges: from the first card's frame to the end of the last.
    fn card_span(&self, view: &ViewState) -> Option<(u32, u32)> {
        let p = self.projection.as_ref()?;
        let tick = self.model.tick.max(0.).floor() as u32;
        let card_of = |at: usize| if p.sheet { p.cards.iter().find(|card| card.tick as usize == at) } else { p.cards.get(at) };
        let (first, last) = match (view.range().first(), view.range().last()) {
            (Some(first), Some(last)) => (card_of(first)?, card_of(last)?),
            _ => {
                let at = p.cards.partition_point(|card| card.tick <= tick).saturating_sub(1);
                (p.cards.get(at)?, p.cards.get(at)?)
            }
        };
        Some((first.tick, last.end.max(last.tick + 1)))
    }
    /// Copy, Cut and Paste of frames (`layer-timeline.mjs` `copySelection`, `cutSelection`, `pasteSelection`;
    /// `sheet-filmstrip.mjs` for the cards). The clipboard is the documents', shared by every open project.
    pub(super) fn clipboard(&mut self, edit: Edit, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        let simple = self.model.mode == TimelineMode::Simple;
        let (ids, first, last) = if simple {
            let (start, end) = self.card_span(view).ok_or_else(invalid)?;
            (Self::all_ids(documents), start as usize, end as usize - 1)
        } else {
            self.chosen_frames(view)
        };
        if ids.is_empty() {
            return Err(Msg::new("errors.layerTimeline.chooseALayer"));
        }
        match edit {
            Edit::Copy | Edit::Cut => {
                self.call_now(documents, session, "sheetCopyFrames", &[strings(&ids), Value::Num(first as f64), Value::Num(last as f64)])?;
                if edit == Edit::Cut {
                    self.call_now(documents, session, "sheetRemoveFrames", &[strings(&ids), Value::Num(first as f64), Value::Num(last as f64)])?;
                }
                Ok(())
            }
            _ => {
                let Some(clipboard) = documents.clipboard("sheet").cloned() else { return Err(Msg::new("errors.editorLayerSheet.copyTimelineFramesFirst")) };
                let foreign = documents.clipboard_foreign("sheet").unwrap_or(false);
                let at = first as f64;
                if simple {
                    self.paste_scene(&clipboard, foreign, at, documents, session)?;
                } else if !foreign {
                    self.call_now(documents, session, "sheetPasteFrames", &[strings(&ids), Value::Num(at), object(&[])])?;
                } else {
                    self.paste_foreign(&clipboard, &ids, at, documents, session)?;
                }
                self.follow(documents, stage);
                Ok(())
            }
        }
    }
    fn order(documents: &Documents) -> Vec<String> {
        documents
            .active()
            .and_then(|d| d.records().ok())
            .and_then(|r| r.path(&["_styk", "layers", "order"]))
            .and_then(Value::elements)
            .map(|order| order.iter().filter_map(|id| id.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }
    fn drawing(documents: &Documents, id: &str) -> Option<bool> {
        documents.active().and_then(|d| d.records().ok()).and_then(|r| r.path(&["_styk", "layers", "byId", id])).map(|layer| layer.get("drawing").is_some_and(Value::truthy))
    }
    /// Frames copied in another project, onto the chosen layers and the ones below, making the layers that are missing in
    /// the same history entry (`pasteSheetClipboard`).
    fn paste_foreign(&mut self, clipboard: &Value, ids: &[String], at: f64, documents: &mut Documents, session: &mut answers::Session) -> Result<(), Msg> {
        let rows: Vec<(String, bool)> = clipboard.get("rows").and_then(Value::elements).map(|rows| rows.iter().map(|row| (row.get("id").and_then(Value::as_str).unwrap_or("").to_string(), row.get("drawing").is_some_and(Value::truthy))).collect()).unwrap_or_default();
        let names = clipboard.get("layerNames");
        let fixed = |id: &str| id == "scene" || id == "camera";
        let selected: Vec<String> = ids.iter().filter(|id| !fixed(id)).cloned().collect();
        let mut order = Self::order(documents);
        order.reverse();
        let start = selected.first().and_then(|id| order.iter().position(|o| o == id)).unwrap_or(0);
        let available: Vec<String> = if selected.len() > 1 { selected } else { order.get(start..).map(<[String]>::to_vec).unwrap_or_default() };
        self.batch("Paste frames", documents, session, |panel, documents, session| {
            let mut index = 0;
            let mut destinations = Vec::new();
            for (id, drawing) in &rows {
                if fixed(id) {
                    destinations.push(id.clone());
                    continue;
                }
                if let Some(next) = available.get(index) {
                    destinations.push(next.clone());
                    index += 1;
                    continue;
                }
                let name = names.and_then(|n| n.get(id)).and_then(Value::as_str).unwrap_or("Copied layer");
                let made = panel.call_now(documents, session, "createLayer", &[Value::str(name), object(&[("drawing", Value::Bool(*drawing))])])?;
                destinations.push(made.get("id").and_then(Value::as_str).unwrap_or_default().to_string());
            }
            panel.call_now(documents, session, "sheetPasteFrames", &[strings(&destinations), Value::Num(at), object(&[])]).map(drop)
        })
    }
    /// Simple mode's paste: the whole scene inserted before the chosen card (`wholeScene`, `insert`), each copied row on
    /// its own layer when it is still there, else on a layer of its kind, else on a new one.
    fn paste_scene(&mut self, clipboard: &Value, foreign: bool, at: f64, documents: &mut Documents, session: &mut answers::Session) -> Result<(), Msg> {
        let rows: Vec<(String, bool)> = clipboard.get("rows").and_then(Value::elements).map(|rows| rows.iter().map(|row| (row.get("id").and_then(Value::as_str).unwrap_or("").to_string(), row.get("drawing").is_some_and(Value::truthy))).collect()).unwrap_or_default();
        let names = clipboard.get("layerNames").cloned();
        let mut available = Self::order(documents);
        self.batch("Paste frames", documents, session, |panel, documents, session| {
            let mut destinations = Vec::new();
            for (id, drawing) in &rows {
                if id == "scene" || id == "camera" {
                    destinations.push(id.clone());
                    continue;
                }
                if !foreign && let Some(at) = available.iter().position(|other| other == id) {
                    destinations.push(available.remove(at));
                    continue;
                }
                if let Some(at) = available.iter().position(|other| Self::drawing(documents, other) == Some(*drawing)) {
                    destinations.push(available.remove(at));
                    continue;
                }
                let name = names.as_ref().and_then(|n| n.get(id)).and_then(Value::as_str).unwrap_or("Copied layer").to_string();
                let made = panel.call_now(documents, session, "createLayer", &[Value::str(&name), object(&[("drawing", Value::Bool(*drawing))])])?;
                destinations.push(made.get("id").and_then(Value::as_str).unwrap_or_default().to_string());
            }
            panel.call_now(documents, session, "sheetPasteFrames", &[strings(&destinations), Value::Num(at), object(&[("insert", Value::Bool(true))])]).map(drop)
        })
    }
    /// The chosen keys' easing (`applyEasing`): each chosen layer over the chosen frames, one history entry; Simple mode
    /// eases every row over the chosen cards.
    pub(super) fn easing(&mut self, easing: Easing, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session) -> Result<(), Msg> {
        if !easing.valid() {
            return Err(Msg::new("errors.keyframeEasing.bezierRequiresFourControlCoordinatesBetween0And"));
        }
        let value = easing.to_value();
        if self.model.mode == TimelineMode::Simple {
            let (start, end) = self.card_span(view).ok_or_else(invalid)?;
            let ids = Self::all_ids(documents);
            return self.call_now(documents, session, "sheetSetEasing", &[strings(&ids), Value::Num(f64::from(start)), Value::Num(f64::from(end) - 1.), value]).map(drop);
        }
        let (ids, first, last) = self.chosen_frames(view);
        self.batch("Change easing", documents, session, |panel, documents, session| {
            for id in &ids {
                panel.call_now(documents, session, "sheetSetEasing", &[strings(std::slice::from_ref(id)), Value::Num(first as f64), Value::Num(last as f64), value.clone()])?;
            }
            Ok(())
        })
    }
    /// A copy of a layer and every frame of it, just above it, named "… copy" (today's Draw layer menu,
    /// `drawing-controller.mjs` `duplicate-layer`, for every kind of layer).
    pub(super) fn duplicate_layer(&mut self, id: &str, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session) -> Result<(), Msg> {
        let records = documents.active().and_then(|d| d.records().ok()).ok_or_else(invalid)?;
        let layer = records.path(&["_styk", "layers", "byId", id]).ok_or_else(invalid)?;
        let name = format!("{} copy", layer.get("name").and_then(Value::as_str).unwrap_or(id));
        let drawing = layer.get("drawing").is_some_and(Value::truthy);
        let end = records.path(&["_styk", "layerSheet", "tracks", id, "end"]).and_then(Value::as_f64).unwrap_or(0.);
        let index = Self::order(documents).iter().position(|other| other == id).map_or(Value::Null, |at| Value::Num(at as f64 + 1.));
        let source = id.to_string();
        let mut made = String::new();
        self.batch("Duplicate layer", documents, session, |panel, documents, session| {
            let answer = panel.call_now(documents, session, "createLayer", &[Value::str(&name), object(&[("drawing", Value::Bool(drawing)), ("index", index.clone())])])?;
            made = answer.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if end >= 1. {
                panel.call_now(
                    documents,
                    session,
                    "sheetTransferFrames",
                    &[strings(std::slice::from_ref(&source)), strings(std::slice::from_ref(&made)), Value::Num(0.), Value::Num(end - 1.), Value::Num(0.), object(&[("copy", Value::Bool(true))])],
                )?;
            }
            Ok(())
        })?;
        if !made.is_empty() {
            view.set_layers(vec![made.clone()]);
            self.call("selectSheetLayer", &[Value::str(&made), object(&[("contents", Value::Bool(true))])]);
        }
        Ok(())
    }
    /// Starts reading a recording for Import audio through `files`; it is added when read (`refresh_extras`, then `drain`).
    pub(super) fn import(&mut self, path: styk_services::files::FileTarget, files: Option<Arc<dyn styk_services::files::Files>>, track: Option<String>, start: Option<f64>) -> Result<(), Msg> {
        let files = files.ok_or_else(invalid)?;
        let identity = self.model.identity.ok_or_else(invalid)?;
        let owner = (identity.document, identity.lineage);
        let start = start.unwrap_or_else(|| self.model.tick.max(0.) / self.model.fps.max(1.));
        if !start.is_finite() || start < 0. { return Err(invalid()); }
        if self.importing.is_some() || self.recording.is_some() { return Err(Msg::new("native.timeline.audioReading")); }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let id = format!("sound-{stamp:x}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let worker = self.import.as_ref().ok_or_else(invalid)?;
        let decoder = self.audio.as_ref().map(|audio| audio.store().decoder().clone());
        match worker.submit(ImportJob { path, files, id, decoder }) {
            Ok(()) => {
                self.importing = Some(super::ImportTarget { owner, track, start });
                self.model.audio.importing = true;
                Ok(())
            }
            // One recording at a time: a second one while the first is read waits for nothing and says so.
            Err(_) => Err(Msg::new("native.timeline.audioReading")),
        }
    }
    /// The edits of the sound (`audio-timeline.mjs`), each one session command.
    pub(super) fn audio_edit(&mut self, edit: AudioEdit, documents: &mut Documents, session: &mut answers::Session) -> Result<(), Msg> {
        let fps = self.model.fps.max(1.);
        match edit {
            AudioEdit::AddTrack => {
                let count = self.model.audio.tracks.len() + 1;
                let id = self.call_drawn(documents, session, "addAudioTrack", &[Value::str(&format!("Audio {count}"))])?;
                self.model.audio.track = id.as_str().map(str::to_string);
                self.model.audio.clip = None;
                self.model.audio.open = true;
                Ok(())
            }
            AudioEdit::DeleteTrack { id } => {
                self.call_now(documents, session, "deleteAudioTrack", &[Value::str(&id)])?;
                if self.model.audio.track.as_deref() == Some(id.as_str()) {
                    self.model.audio.track = None;
                }
                Ok(())
            }
            AudioEdit::Track { id, name, gain, mute, solo } => {
                let mut patch = Obj::new();
                if let Some(name) = name {
                    patch.set("name", Value::str(name.trim()));
                }
                if let Some(gain) = gain {
                    patch.set("gain", Value::Num(gain.clamp(0., 4.)));
                }
                if let Some(mute) = mute {
                    patch.set("mute", Value::Bool(mute));
                }
                if let Some(solo) = solo {
                    patch.set("solo", Value::Bool(solo));
                }
                self.call_now(documents, session, "setAudioTrack", &[Value::str(&id), Value::object(patch)]).map(drop)
            }
            AudioEdit::Move { id, start, track } => {
                let target = match track.as_deref() {
                    Some("") => self.call_drawn(documents, session, "addAudioTrack", &[Value::str(&format!("Audio {}", self.model.audio.tracks.len() + 1))])?,
                    Some(track) => Value::str(track),
                    None => Value::Null,
                };
                self.call_now(documents, session, "setAudioClip", &[Value::str(&id), object(&[("start", Value::Num(start.clamp(0., crate::audio::model::MAX_SECONDS)))]), target]).map(drop)
            }
            AudioEdit::Gain { id, gain } => self.call_now(documents, session, "setAudioClip", &[Value::str(&id), object(&[("gain", Value::Num(gain.clamp(0., 4.)))]), Value::Null]).map(drop),
            AudioEdit::Split { id } => {
                let time = self.model.tick.max(0.) / fps;
                let right = self.call_drawn(documents, session, "splitAudioClip", &[Value::str(&id), Value::Num(time)])?;
                self.model.audio.clip = right.as_str().map(str::to_string);
                Ok(())
            }
            AudioEdit::Duplicate { id } => {
                let copy = self.call_drawn(documents, session, "duplicateAudioClip", &[Value::str(&id)])?;
                self.model.audio.clip = copy.as_str().map(str::to_string);
                Ok(())
            }
            AudioEdit::Delete { id } => {
                self.call_now(documents, session, "deleteAudioClip", &[Value::str(&id)])?;
                self.model.audio.clip = None;
                Ok(())
            }
            AudioEdit::Fit => {
                let count = (self.model.audio.end * fps).ceil() as i64 - i64::from(self.model.total);
                if count <= 0 {
                    return Ok(());
                }
                let ids = Self::all_ids(documents);
                self.call_now(documents, session, "sheetInsertFrames", &[strings(&ids), Value::Num(f64::from(self.model.total)), Value::Num(count as f64)]).map(drop)
            }
            AudioEdit::Open(_) | AudioEdit::Select { .. } | AudioEdit::ScrubSound(_) | AudioEdit::Import { .. } => Ok(()),
        }
    }
    /// A recording that was read is added once the session is free.
    pub(super) fn add_recording(&mut self, documents: &mut Documents, session: &mut answers::Session) -> Result<(), Msg> {
        let Some((asset, super::ImportTarget { owner, track, start })) = self.recording.take() else { return Ok(()) };
        if !documents.active().is_some_and(|doc| (doc.id(), doc.lineage()) == owner) { return Ok(()); }
        let mut options = Obj::new();
        if let Some(track) = track {
            options.set("trackId", Value::str(&track));
        }
        options.set("start", Value::Num(start));
        let clip = self.call_drawn(documents, session, "importAudio", &[asset, Value::object(options)])?;
        self.model.audio.clip = clip.as_str().map(str::to_string);
        self.model.audio.open = true;
        Ok(())
    }

    /// What the model shows beyond the rows: the chosen keys' easing, the clipboard, the exposure's grip, the sound and the
    /// cards' pictures. Cheap: it reads the projection and the view state, never the document's tree.
    pub(super) fn refresh_extras(&mut self, documents: &Documents, view: &ViewState) {
        // The import lane's answer.
        if let Some(read) = self.import.as_ref().and_then(Worker::take)
            && let Some(target) = self.importing.take()
        {
            self.model.audio.importing = false;
            match read {
                Ok(asset) => self.recording = Some((asset, target)),
                Err(message) => self.notices.push(message),
            }
        }
        let Some(p) = self.projection.as_ref() else {
            self.model.easing = None;
            self.model.grip = None;
            self.model.can_copy = false;
            self.model.audio.tracks.clear();
            return;
        };
        let (ids, first, last) = self.chosen_frames(view);
        // The easing of every key the change would touch: the one the range starts in and those inside it.
        let mut shared: Option<Option<Easing>> = None;
        for id in &ids {
            let Some(row) = p.row_index.get(id).map(|&at| &p.rows[at]) else { continue };
            for (at, e) in row.exposures.iter().enumerate() {
                let opening = (e.tick as usize) <= first && first < e.end as usize;
                let inside = (first..=last).contains(&(e.tick as usize));
                if (opening || inside) && !e.empty && row.exposures.get(at + 1).is_none_or(|next| !next.empty) {
                    shared = Some(match shared {
                        None => Some(e.easing),
                        Some(Some(other)) if other == e.easing => Some(other),
                        _ => None,
                    });
                }
            }
        }
        self.model.easing = shared.flatten();
        self.model.can_copy = ids.iter().any(|id| p.row_index.get(id).is_some_and(|&at| p.rows[at].exposures.last().is_some_and(|e| first < e.end as usize)));
        self.model.can_paste = documents.clipboard("sheet").is_some();
        self.model.grip = (self.model.mode == TimelineMode::Advanced && ids.len() == 1)
            .then(|| p.row_index.get(&ids[0]).map(|&at| &p.rows[at]))
            .flatten()
            .filter(|row| !row.folder && !row.locked && !row.drawing)
            .and_then(|row| row.exposures.iter().find(|e| (e.tick as usize) <= first && first < e.end as usize).map(|e| Grip { layer: row.id.clone(), tick: e.tick, end: e.end }));
        self.refresh_audio();
        self.refresh_thumbnails(documents);
    }
    fn refresh_audio(&mut self) {
        if let Some(lane) = self.waveforms.as_mut() {
            lane.poll();
        }
        let Some(p) = self.projection.as_ref() else { return };
        let state = &p.audio;
        let per_second = self.model.geometry.tick_width * p.fps.max(1.);
        let mut jobs = Vec::new();
        let mut tracks = Vec::with_capacity(state.tracks.len());
        let waveforms = self.waveforms.as_mut();
        let mut waveforms = waveforms;
        for track in &state.tracks {
            let mut clips = Vec::with_capacity(track.clips.len());
            for (clip, id) in track.clips.iter().zip(&track.clip_ids) {
                let asset = state.asset(&clip.asset_id);
                let effective = crate::audio::Clip { gain: clip.gain * track.gain, ..clip.clone() };
                let width = (clip.duration * per_second).round().clamp(1., 1e7) as u32;
                let bars = asset.and_then(|asset| {
                    let key = crate::audio::WaveformKey::new(asset.identity(), &effective, track.mute, per_second, width);
                    let lane = waveforms.as_mut()?;
                    let made = lane.get(&key);
                    if made.is_none() {
                        jobs.push(crate::audio::waveform::Job { key, peaks: asset.peaks.clone(), recording: asset.duration, clip: effective.clone(), muted: track.mute });
                    }
                    made
                });
                // The last bars made for this clip stay while the ones for the new zoom or edit are made.
                let bars = bars.or_else(|| self.model.audio.clip(id).and_then(|(_, old)| old.bars.clone()));
                clips.push(lane::Clip { id: id.to_string(), name: asset.map_or_else(String::new, |a| a.name.clone()), start: clip.start, duration: clip.duration, gain: clip.gain, bars });
            }
            tracks.push(lane::Track { id: track.id.to_string(), name: track.name.clone(), gain: track.gain, mute: track.mute, solo: track.solo, clips });
        }
        if let Some(lane) = waveforms {
            lane.want(jobs);
        }
        self.model.audio.tracks = tracks;
        self.model.audio.end = state.end();
        // A clip chosen by an edit whose rows have not arrived yet stays chosen; one the document no longer has goes.
        let current = !self.model.pending && self.projection.as_ref().map(|p| p.identity) == self.model.identity;
        if current && self.model.audio.clip.as_deref().is_some_and(|id| self.model.audio.clip(id).is_none()) {
            self.model.audio.clip = None;
        }
    }
    fn refresh_thumbnails(&mut self, documents: &Documents) {
        let Some(lane) = self.thumbnails.as_mut() else { return };
        lane.poll();
        if self.model.mode != TimelineMode::Simple {
            return;
        }
        let ticks: Vec<u32> = self.model.cards.iter().map(|card| card.tick).collect();
        let current = self.model.current_card.as_ref().map(|card| card.tick);
        let published = documents.published_content();
        let active = documents.active();
        let (Some(document), Some((id, revision, epoch))) = (active, published) else {
            self.model.thumbnails.cards = vec![None; ticks.len()];
            return;
        };
        let source = (document.id() == id).then(|| documents.frame_source(id)).flatten();
        let asking = !self.transport.playing() && self.scrub.is_none();
        let shown = lane.shown(document.lineage(), (revision, epoch), source.as_ref(), &ticks, current, asking);
        self.model.thumbnails.cards = shown;
    }

    /// Scrolls the sheet at its edges while a range or keys are dragged there, and grows the range to the cell under the
    /// pointer as it scrolls (`layer-timeline.mjs` `_edgeStep`).
    pub(super) fn edge_step(&mut self, now: u64, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        let Some((point, extend, at, origin)) = self.edge else { return Ok(()) };
        if !self.model.geometry.edge_active(point[0], origin) {
            self.edge = Some((point, extend, now, origin));
            return Ok(());
        }
        let moved = self.model.geometry.scrub_edge(point[0], now.saturating_sub(at), self.model.row_count, self.model.total);
        self.edge = Some((point, extend, now, origin));
        if moved && extend {
            let _ = (documents, session, stage);
            if let (Some(tick), Some((_, anchor))) = (self.model.geometry.tick(point[0]), self.anchor) {
                let tick = tick as usize;
                view.set_timeline_selection(Selection::Span { first: anchor.min(tick), last: anchor.max(tick) });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_services::audio::{AudioDecoder, AudioError};

    /// A recording that is not a WAV, as a person picks it.
    const ORIGINAL: &[u8] = b"ID3 an mp3 recording's bytes, which the platform's decoder reads";

    /// The platform's decoder: answers `wav` for the original, after reserving its size.
    struct Decoder(Result<Vec<u8>, AudioError>);
    impl AudioDecoder for Decoder {
        fn decode(&self, original: &[u8], _: f64, reserve: &mut dyn FnMut(u64) -> Result<(), AudioError>, _: &styk_services::Cancel) -> Result<Vec<u8>, AudioError> {
            assert_eq!(original, ORIGINAL, "the decoder gets the file's own bytes");
            let wav = self.0.clone()?;
            reserve(wav.len() as u64)?;
            Ok(wav)
        }
    }

    fn tone(seconds: f64) -> Vec<u8> {
        let samples: Vec<f32> = (0..(seconds * 48_000.0) as usize).flat_map(|i| {
            let v = (0.5 * (i as f64 * 0.05).sin()) as f32;
            [v, v]
        }).collect();
        crate::audio::pcm_wave(&samples, 48_000)
    }

    fn job(decoder: Option<Result<Vec<u8>, AudioError>>) -> ImportJob {
        let files = Arc::new(styk_services::files::fake::MemoryFiles::default());
        let path = styk_services::files::FileTarget::new(std::path::Path::new("/recordings").join("song.mp3"));
        files.put(path.clone(), Arc::from(ORIGINAL));
        ImportJob { path, files, id: "sound-1".into(), decoder: decoder.map(|answer| Arc::new(Decoder(answer)) as Arc<dyn AudioDecoder>) }
    }

    #[test]
    fn a_compressed_recording_is_read_through_the_platform_s_decoder_and_kept_as_its_own_bytes() {
        let asset = read_recording(job(Some(Ok(tone(1.5))))).expect("imported");
        // The length and the waveform are the decode's; the bytes the project embeds are the file's, never the decode's.
        assert_eq!(asset.get("duration").and_then(Value::as_f64), Some(1.5));
        assert_eq!(asset.get("size").and_then(Value::as_f64), Some(ORIGINAL.len() as f64));
        assert_eq!(asset.get("name").and_then(Value::as_str), Some("song.mp3"));
        let peaks: Vec<f64> = asset.get("peaks").and_then(Value::elements).unwrap().iter().filter_map(|peak| peak.as_f64()).collect();
        assert_eq!(peaks.len(), 120, "80 bins a second");
        assert!(peaks.iter().all(|p| (*p - 0.5).abs() < 0.01), "{:?}", &peaks[..4]);
        let audio = object(&[("assets", object(&[("sound-1", asset)])), ("tracks", Value::array(Vec::new()))]);
        let state = crate::audio::AudioState::from_value(&audio).expect("an asset the session accepts");
        assert_eq!(state.asset("sound-1").unwrap().original().as_deref(), Some(ORIGINAL));
    }

    #[test]
    fn without_a_decoder_only_wav_is_read_and_a_failed_decode_says_so() {
        assert_eq!(read_recording(job(None)).err().map(|m| m.key), Some("native.timeline.audioWavOnly".into()));
        assert_eq!(read_recording(job(Some(Err(AudioError::Decode("not sound".into()))))).err().map(|m| m.key), Some("native.timeline.audioUnreadable".into()));
        // A decode larger than the decoded-audio limit is refused before it is read.
        let huge = Err(AudioError::OverBudget { needed: 1 << 40, limit: crate::audio::CACHE_BYTES });
        assert_eq!(read_recording(job(Some(huge))).err().map(|m| m.key), Some("errors.audioEngine.theActiveAudioMixExceedsThe768Mib".into()));
    }
}
