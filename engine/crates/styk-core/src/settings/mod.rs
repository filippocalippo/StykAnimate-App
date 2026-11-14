//! Settings owns preferences; documents never contain them. Controls and transport use this same owner.
//! The schema and mutation path are independent of the engine and toolkit.
pub mod frontend;
pub mod page;
pub mod persistence;
use styk_doc::{Obj, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineMode {
    Simple,
    #[default]
    Advanced,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackQuality {
    Low,
    Medium,
    Draft,
    Auto,
    #[default]
    Normal,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub timeline_mode: TimelineMode,
    pub loop_playback: bool,
    pub fit_view_on_playback: bool,
    pub replace_keyframes_on_drop: bool,
    pub playback_quality: PlaybackQuality,
}
impl Default for Animation {
    fn default() -> Self {
        Self {
            timeline_mode: TimelineMode::Advanced,
            loop_playback: true,
            fit_view_on_playback: true,
            replace_keyframes_on_drop: true,
            playback_quality: PlaybackQuality::Normal,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ViewMemory {
    pub auto_key: bool,
    /// The complete view section, including preferences whose controls arrive in later chunks.
    values: Value,
}
impl Default for ViewMemory {
    fn default() -> Self {
        Self { auto_key: false, values: Value::object(Obj::new()) }
    }
}

// One table defines the keys and their persistence section. Extend this owner when Settings controls arrive.
macro_rules! settings {
    ($($id:ident => ($key:literal, $section:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum SettingId { $($id),+ }
        impl SettingId {
            pub const ALL: &'static [Self] = &[$(Self::$id),+];
            pub fn key(self) -> &'static str { match self { $(Self::$id => $key),+ } }
            pub fn section(self) -> &'static str { match self { $(Self::$id => $section),+ } }
        }
    }
}
settings! {
    TimelineMode => ("timelineMode", "values"), LoopPlayback => ("loopPlayback", "values"),
    FitViewOnPlayback => ("fitViewOnPlayback", "values"), ReplaceKeyframesOnDrop => ("replaceKeyframesOnDrop", "values"),
    PlaybackQuality => ("playbackQuality", "values"), AutoKey => ("autoKey", "view"),
    Locale => ("locale", "values"), Theme => ("theme", "values"), UiScale => ("uiScale", "values"),
    ShowHomeOnStartup => ("showHomeOnStartup", "values"), TouchInterface => ("touchInterface", "values"), FingerDraw => ("fingerDraw", "values"),
    CanvasZoomGesture => ("canvasZoomGesture", "values"), SmoothZoom => ("smoothZoom", "values"), MarqueeSelection => ("marqueeSelection", "values"),
    PasteDepth => ("pasteDepth", "values"), AltDragDuplicate => ("altDragDuplicate", "values"),
    ShowHandles => ("showHandles", "values"), ShowUnselectedHandles => ("showUnselectedHandles", "values"), AutoSizeHandles => ("autoSizeHandles", "values"),
    OutlineHandles => ("outlineHandles", "values"), HandleSize => ("handleSize", "values"), ShowCamera => ("showCamera", "values"),
    MotionPaths => ("motionPaths", "values"), BuilderShowStaticHandles => ("builderShowStaticHandles", "values"),
    BuilderHighlightSegment => ("builderHighlightSegment", "values"), UseBuilderCanvasColor => ("useBuilderCanvasColor", "values"),
    BuilderCanvasColor => ("builderCanvasColor", "values"), AutosaveSeconds => ("autosaveSeconds", "values"),
    BuilderSmartSnapping => ("builderSmartSnapping", "values"),
    CanvasGrid => ("canvasGrid", "values"), CanvasGuideVertical => ("canvasGuideVertical", "values"), CanvasGuideHorizontal => ("canvasGuideHorizontal", "values"),
    CanvasGuidesLocked => ("canvasGuidesLocked", "values"), CanvasGridSpacing => ("canvasGridSpacing", "values"), CanvasGridOpacity => ("canvasGridOpacity", "values"),
    CanvasGuideX => ("canvasGuideX", "values"), CanvasGuideY => ("canvasGuideY", "values"),
    UiScaleMode => ("uiScaleMode", "values"), RecentCommands => ("recentCommands", "values"),
    HomeSort => ("homeSort", "view"), HomeLayout => ("homeLayout", "view"),
    // Front-end preferences (`frontend::KEYS`, in the same order).
    Hand => ("hand", "frontend"), Bar => ("bar", "frontend"), QuickFigure => ("quickFigure", "frontend"), QuickJoint => ("quickJoint", "frontend"),
    QuickSeveral => ("quickSeveral", "frontend"), GestureMultiTap => ("gestureMultiTap", "frontend"), GestureDoubleTapFit => ("gestureDoubleTapFit", "frontend"),
    GestureTapCycle => ("gestureTapCycle", "frontend"), GestureFourFingerTap => ("gestureFourFingerTap", "frontend"), GestureFlick => ("gestureFlick", "frontend"),
    Haptics => ("haptics", "frontend"), Teach => ("teach", "frontend"), HintsSeen => ("hintsSeen", "frontend"), TimelineRows => ("timelineRows", "frontend"),
    DimAtNight => ("dimAtNight", "frontend"),
    InspectorSections => ("inspectorSections", "view"),
}
impl SettingId {
    /// The setting stored under `key` (its name in `settings.json` and in what crosses to an interface).
    pub fn from_key(key: &str) -> Option<SettingId> {
        Self::ALL.iter().copied().find(|id| id.key() == key)
    }
    /// The front-end preferences (`frontend::KEYS`), in their order.
    pub fn frontend() -> impl Iterator<Item = SettingId> {
        Self::ALL.iter().copied().filter(|id| id.section() == frontend::SECTION)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Timeline,
    PlaybackQuality,
    Persist,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub id: SettingId,
    pub old: Value,
    pub new: Value,
    pub effects: Vec<Effect>,
    /// Identity of this mutation, independent of its value (including ABA changes).
    mutation: std::sync::Arc<()>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Set { id: SettingId, value: Value, now: u64 },
    Revert { change: Change, now: u64 },
    Wake { now: u64 },
    Flush { now: u64 },
    /// Final maintenance after document quit clearance: one final write, then settle even on refusal.
    Finish { now: u64 },
    /// OS session end detaches outstanding work without extending its shutdown bound.
    Abandon,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NewerSchema,
    Storage(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    animation: Animation,
    view: ViewMemory,
    /// Unknown values survive load/save and are available to future owners without a migration.
    envelope: Value,
    touched: std::collections::BTreeSet<SettingId>,
    mutations: std::collections::BTreeMap<SettingId, std::sync::Arc<()>>,
    /// The preferences no feature of the core reads yet (the Settings screen sets them; their owners read them here).
    preferences: std::collections::BTreeMap<SettingId, Value>,
    read_only: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            animation: Animation::default(),
            view: ViewMemory::default(),
            envelope: Value::Null,
            touched: Default::default(),
            mutations: Default::default(),
            read_only: false,
            preferences: Default::default(),
        }
    }
}
impl Settings {
    pub fn animation(&self) -> &Animation {
        &self.animation
    }
    pub fn view(&self) -> &ViewMemory {
        &self.view
    }
    pub fn read_only(&self) -> bool {
        self.read_only
    }
    pub(crate) fn refuse_writes(&mut self) {
        self.read_only = true;
    }
    pub fn value(&self, id: SettingId) -> Value {
        use SettingId::*;
        match id {
            TimelineMode => string(match self.animation.timeline_mode {
                self::TimelineMode::Simple => "simple",
                self::TimelineMode::Advanced => "advanced",
            }),
            LoopPlayback => Value::Bool(self.animation.loop_playback),
            FitViewOnPlayback => Value::Bool(self.animation.fit_view_on_playback),
            ReplaceKeyframesOnDrop => Value::Bool(self.animation.replace_keyframes_on_drop),
            PlaybackQuality => string(match self.animation.playback_quality {
                self::PlaybackQuality::Low => "low",
                self::PlaybackQuality::Normal => "normal",
                self::PlaybackQuality::Medium => "medium",
                self::PlaybackQuality::Draft => "draft",
                self::PlaybackQuality::Auto => "auto",
            }),
            AutoKey => Value::Bool(self.view.auto_key),
            id => self.preferences.get(&id).cloned().unwrap_or_else(|| schema(id).default_value()),
        }
    }
    /// The sole mutation path; a refused effect calls `revert` through Core, never through a control callback.
    pub fn set(&mut self, id: SettingId, value: Value) -> Result<Change, Error> {
        if self.read_only {
            return Err(Error::NewerSchema);
        }
        let old = self.value(id);
        self.assign(id, &value)?;
        self.touched.insert(id);
        let mutation = std::sync::Arc::new(());
        self.mutations.insert(id, mutation.clone());
        Ok(Change {
            id,
            old,
            new: self.value(id),
            effects: if schema(id) != Schema::Owned { vec![Effect::Persist] } else { vec![if id == SettingId::PlaybackQuality { Effect::PlaybackQuality } else { Effect::Timeline }, Effect::Persist] },
            mutation,
        })
    }
    /// A list setting with `word` added at its end (already there: unchanged; full: the oldest gives way), as `set` takes
    /// it: the teaching hints seen grow so.
    pub fn with_word(&self, id: SettingId, word: &str) -> Result<Value, Error> {
        let Schema::Words { max, .. } = schema(id) else { return Err(Error::Invalid) };
        if !frontend::word_ok(word) {
            return Err(Error::Invalid);
        }
        let current = self.value(id);
        let mut words: Vec<Value> = current.as_arr().map(<[Value]>::to_vec).unwrap_or_default();
        if !words.iter().any(|seen| seen.as_str() == Some(word)) {
            words.push(string(word));
        }
        let start = words.len().saturating_sub(max);
        Ok(Value::array(words.split_off(start)))
    }
    pub fn revert(&mut self, change: &Change) -> Result<Change, Error> {
        // A late failed apply cannot revert a more recent user choice.
        if !self.mutations.get(&change.id).is_some_and(|current| std::sync::Arc::ptr_eq(current, &change.mutation)) {
            return Err(Error::Invalid);
        }
        self.set(change.id, change.old.clone())
    }
    fn assign(&mut self, id: SettingId, value: &Value) -> Result<(), Error> {
        use SettingId::*;
        let kind = schema(id);
        if kind != Schema::Owned {
            let value = kind.normalize(value).ok_or(Error::Invalid)?;
            self.preferences.insert(id, value);
            return Ok(());
        }
        match id {
            TimelineMode => {
                self.animation.timeline_mode = match value.as_str() {
                    Some("simple") => self::TimelineMode::Simple,
                    Some("advanced") => self::TimelineMode::Advanced,
                    _ => return Err(Error::Invalid),
                }
            }
            PlaybackQuality => {
                self.animation.playback_quality = match value.as_str() {
                    Some("low") => self::PlaybackQuality::Low,
                    Some("normal") => self::PlaybackQuality::Normal,
                    Some("medium") => self::PlaybackQuality::Medium,
                    Some("draft") => self::PlaybackQuality::Draft,
                    Some("auto") => self::PlaybackQuality::Auto,
                    _ => return Err(Error::Invalid),
                }
            }
            id => {
                let Value::Bool(on) = value else {
                    return Err(Error::Invalid);
                };
                match id {
                    LoopPlayback => self.animation.loop_playback = *on,
                    FitViewOnPlayback => self.animation.fit_view_on_playback = *on,
                    ReplaceKeyframesOnDrop => self.animation.replace_keyframes_on_drop = *on,
                    AutoKey => self.view.auto_key = *on,
                    _ => return Err(Error::Invalid),
                }
            }
        }
        Ok(())
    }
    /// Apply the worker's ready load while preserving changes made before that load finished.
    pub fn loaded(&mut self, envelope: Value) -> Vec<Change> {
        self.read_only = envelope.get("schema").and_then(Value::as_f64).is_some_and(|n| n > 1.);
        self.view.values = envelope.get("view").cloned().unwrap_or_else(|| Value::object(Obj::new()));
        let mut changes = Vec::new();
        for &id in SettingId::ALL {
            if self.touched.contains(&id) {
                continue;
            }
            if let Some(value) = envelope.path(&[id.section(), id.key()]) {
                let old = self.value(id);
                if self.assign(id, value).is_ok() && old != self.value(id) {
                    let mutation = std::sync::Arc::new(());
                    self.mutations.insert(id, mutation.clone());
                    changes.push(Change {
                        id,
                        old,
                        new: self.value(id),
                        effects: vec![if id == SettingId::PlaybackQuality { Effect::PlaybackQuality } else { Effect::Timeline }],
                        mutation,
                    });
                }
            }
        }
        self.envelope = envelope;
        changes
    }
}
pub(crate) fn string(s: &str) -> Value {
    Value::Str(s.into())
}
pub(crate) fn put(value: &mut Value, key: &str, entry: Value) {
    if !value.is_object() {
        *value = Value::object(Obj::new());
    }
    if let Some(object) = value.make_obj() {
        object.set(key, entry);
    }
}

/// What a preference may hold, and what it holds until the person changes it (today's `DEFAULTS` in `src/settings.mjs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Schema {
    /// A setting with a typed owner of its own in this module (timeline mode, loop, playback quality, …).
    Owned,
    /// On or off.
    Switch(bool),
    /// One of these words; the first is not necessarily the default.
    Choice(&'static [&'static str], &'static str),
    /// A number in a range, stepped.
    Number { min: f64, max: f64, step: f64, default: f64 },
    /// A colour as `#rrggbb`.
    Color(&'static str),
    /// A language of the catalogue (`i18n::locales`).
    Language,
    /// Names to lists of names (`{figure: ["appearance"]}`): the Properties sections a person opened, per kind.
    Lists,
    /// An ordered list of short ids (`frontend::word_ok`), at most `max`, none twice.
    Words { max: usize, default: &'static [&'static str] },
}

impl Schema {
    pub fn default_value(self) -> Value {
        match self {
            Schema::Owned => Value::Null,
            Schema::Switch(on) => Value::Bool(on),
            Schema::Choice(_, default) => string(default),
            Schema::Number { default, .. } => Value::Num(default),
            Schema::Color(default) => string(default),
            Schema::Language => string("en"),
            Schema::Lists => Value::object(Obj::new()),
            Schema::Words { default, .. } => Value::array(default.iter().map(|word| string(word)).collect()),
        }
    }

    /// The value as it is kept, or `None` when it is not one this preference can hold.
    pub fn normalize(self, value: &Value) -> Option<Value> {
        match self {
            Schema::Owned => None,
            Schema::Switch(_) => value.as_bool().map(Value::Bool),
            Schema::Choice(words, _) => value.as_str().filter(|word| words.contains(word)).map(string),
            Schema::Number { min, max, step, .. } => value.as_f64().filter(|n| n.is_finite()).map(|n| Value::Num(((n.clamp(min, max) - min) / step).round() * step + min)),
            Schema::Color(_) => value.as_str().filter(|text| text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())).map(|text| string(&text.to_ascii_lowercase())),
            Schema::Language => value.as_str().filter(|id| crate::i18n::locales().iter().any(|(locale, _)| locale == id)).map(string),
            Schema::Lists => value.as_obj().map(|names| {
                let mut kept = Obj::new();
                for (name, list) in names.iter() {
                    if let Some(items) = list.elements() {
                        kept.set(name, Value::array(items.iter().filter(|item| item.as_str().is_some()).collect()));
                    }
                }
                Value::object(kept)
            }),
            Schema::Words { max, .. } => {
                let words = if value.array_len() == Some(0) { &[][..] } else { value.as_arr()? };
                let mut kept: Vec<&str> = Vec::with_capacity(words.len());
                for word in words.iter() {
                    let word = word.as_str().filter(|word| frontend::word_ok(word))?;
                    if !kept.contains(&word) {
                        kept.push(word);
                    }
                }
                (kept.len() <= max).then(|| Value::array(kept.into_iter().map(string).collect()))
            }
        }
    }

    /// A value in the text form an interface sends (`SetSetting`): `true` or `false`, a word, a number, `#rrggbb`,
    /// a language, or a list's ids joined by commas (empty for none). `None` when it is not one this setting can hold.
    pub fn parse(self, text: &str) -> Option<Value> {
        let value = match self {
            // Properties keeps it (its open sections); an interface never sets it as text.
            Schema::Owned | Schema::Lists => return None,
            Schema::Switch(_) => Value::Bool(match text { "true" => true, "false" => false, _ => return None }),
            Schema::Number { .. } => Value::Num(text.trim().parse::<f64>().ok()?),
            Schema::Words { .. } => Value::array(text.split(',').filter(|word| !word.is_empty()).map(string).collect()),
            Schema::Choice(..) | Schema::Color(_) | Schema::Language => string(text),
        };
        self.normalize(&value)
    }
}

/// A setting's value from the text form an interface sends (see [`Schema::parse`]); the settings with a typed owner take
/// `true`/`false` or their word. `None` when the setting cannot hold it.
pub fn parse(id: SettingId, text: &str) -> Option<Value> {
    use SettingId::*;
    match id {
        TimelineMode => ["simple", "advanced"].contains(&text).then(|| string(text)),
        PlaybackQuality => ["low", "medium", "draft", "auto", "normal"].contains(&text).then(|| string(text)),
        LoopPlayback | FitViewOnPlayback | ReplaceKeyframesOnDrop | AutoKey => Schema::Switch(false).parse(text),
        id => schema(id).parse(text),
    }
}

/// A setting's value in the text form [`Schema::parse`] reads: what crosses to an interface. A switch or a word is
/// borrowed; a number or a list is written out.
pub fn text(value: &Value) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    match value {
        Value::Bool(true) => Cow::Borrowed("true"),
        Value::Bool(false) => Cow::Borrowed("false"),
        Value::Num(n) => Cow::Owned(if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", *n as i64) } else { n.to_string() }),
        Value::Str(text) => Cow::Borrowed(text),
        Value::Arr(words) => Cow::Owned(words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",")),
        _ => Cow::Borrowed(""),
    }
}

/// A setting's default: what it holds until the person changes it.
pub fn default_value(id: SettingId) -> Value {
    match schema(id) {
        Schema::Owned => Settings::default().value(id),
        schema => schema.default_value(),
    }
}

/// The schema of every setting.
pub fn schema(id: SettingId) -> Schema {
    use SettingId::*;
    match id {
        TimelineMode | LoopPlayback | FitViewOnPlayback | ReplaceKeyframesOnDrop | PlaybackQuality | AutoKey => Schema::Owned,
        Locale => Schema::Language,
        Theme => Schema::Choice(&["system", "light", "dark"], "system"),
        // Today's `UI_SCALE` (src/ui-scale.mjs): 75 to 200 %, Automatic until the slider moves.
        UiScale => Schema::Number { min: 75.0, max: 200.0, step: 5.0, default: 100.0 },
        UiScaleMode => Schema::Choice(&["auto", "manual"], "auto"),
        RecentCommands => Schema::Words { max: crate::palette::MAX_RECENT, default: &[] },
        // Home's order and layout, today's `homeSort` and `homeLayout` (kept with the view's memory).
        HomeSort => Schema::Choice(&["recent", "name", "modified"], "recent"),
        HomeLayout => Schema::Choice(&["grid", "list"], "grid"),
        ShowHomeOnStartup => Schema::Switch(true),
        TouchInterface => Schema::Choice(&["auto", "on", "off"], "auto"),
        FingerDraw => Schema::Choice(&["auto", "always", "never"], "auto"),
        CanvasZoomGesture => Schema::Choice(&["ctrl-scroll", "scroll"], "ctrl-scroll"),
        SmoothZoom => Schema::Choice(&["auto", "on", "off"], "auto"),
        MarqueeSelection => Schema::Choice(&["bounds", "origins"], "origins"),
        PasteDepth => Schema::Choice(&["same", "front"], "same"),
        AltDragDuplicate => Schema::Choice(&["instance", "unique"], "instance"),
        ShowHandles | ShowUnselectedHandles | AutoSizeHandles | OutlineHandles | BuilderShowStaticHandles => Schema::Switch(true),
        BuilderSmartSnapping => Schema::Switch(true),
        ShowCamera | MotionPaths | BuilderHighlightSegment | UseBuilderCanvasColor => Schema::Switch(false),
        CanvasGrid | CanvasGuideVertical | CanvasGuideHorizontal | CanvasGuidesLocked => Schema::Switch(false),
        CanvasGridSpacing => Schema::Number { min: 4.0, max: 1000.0, step: 1.0, default: 40.0 },
        CanvasGridOpacity => Schema::Number { min: 0.05, max: 0.6, step: 0.01, default: 0.18 },
        CanvasGuideX => Schema::Number { min: 0.0, max: 1.0, step: 0.0001, default: 0.5 },
        CanvasGuideY => Schema::Number { min: 0.0, max: 1.0, step: 0.0001, default: 0.75 },
        HandleSize => Schema::Number { min: 3.0, max: 10.0, step: 1.0, default: 5.0 },
        BuilderCanvasColor => Schema::Color("#ffffff"),
        AutosaveSeconds => Schema::Number { min: 0.0, max: 300.0, step: 0.5, default: 2.5 },
        InspectorSections => Schema::Lists,
        id => match frontend::key(id.key()).map(|key| key.kind) {
            Some(frontend::Kind::Switch(on)) => Schema::Switch(on),
            Some(frontend::Kind::Choice(words, default)) => Schema::Choice(words, default),
            Some(frontend::Kind::Words { max, default }) => Schema::Words { max, default },
            None => unreachable!("{} is a front-end preference without its key in frontend::KEYS", id.key()),
        },
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn preferences_have_todays_defaults_refuse_what_they_cannot_hold_and_persist_only() {
        let mut settings = Settings::default();
        assert_eq!(settings.value(SettingId::Theme), string("system"));
        assert_eq!(settings.value(SettingId::ShowHomeOnStartup), Value::Bool(true));
        assert_eq!(settings.value(SettingId::HandleSize), Value::Num(5.0));
        assert_eq!(settings.set(SettingId::Theme, string("sepia")), Err(Error::Invalid));
        let change = settings.set(SettingId::Theme, string("dark")).unwrap();
        assert_eq!(change.effects, [Effect::Persist]);
        assert_eq!(settings.value(SettingId::Theme), string("dark"));
        settings.set(SettingId::HandleSize, Value::Num(42.0)).unwrap();
        assert_eq!(settings.value(SettingId::HandleSize), Value::Num(10.0));
        assert_eq!(settings.set(SettingId::BuilderCanvasColor, string("#ABCDEF")).unwrap().new, string("#abcdef"));
        assert!(settings.set(SettingId::Locale, string("xx")).is_err());
        let reverted = settings.revert(&change).unwrap();
        assert_eq!(reverted.new, string("system"));
    }

    #[test]
    fn front_end_preferences_are_typed_settings_with_defaults_in_their_own_section() {
        let mut settings = Settings::default();
        let keys: Vec<&str> = SettingId::frontend().map(SettingId::key).collect();
        assert_eq!(keys, frontend::KEYS.iter().map(|key| key.key).collect::<Vec<_>>(), "one variant per key, in order");
        assert!(SettingId::frontend().all(|id| id.section() == "frontend" && SettingId::from_key(id.key()) == Some(id)));
        assert_eq!(settings.value(SettingId::Hand), string("right"));
        assert_eq!(text(&settings.value(SettingId::Bar)), "undo,toggle-onion,timeline-tall,previous-frame,play,next-frame,add-frame");
        assert_eq!(settings.value(SettingId::GestureMultiTap), Value::Bool(true));
        assert_eq!(text(&settings.value(SettingId::HintsSeen)), "");
        // The text form an interface sends, refused when the key cannot hold it.
        assert_eq!(schema(SettingId::Hand).parse("left"), Some(string("left")));
        assert_eq!(schema(SettingId::Hand).parse("middle"), None);
        assert_eq!(schema(SettingId::Haptics).parse("false"), Some(Value::Bool(false)));
        assert_eq!(schema(SettingId::Haptics).parse("no"), None);
        assert_eq!(schema(SettingId::QuickFigure).parse("flip,copy,flip"), Some(Value::array(vec![string("flip"), string("copy")])), "a word once");
        assert_eq!(schema(SettingId::QuickFigure).parse("a,b,c,d,e"), None, "at most four");
        assert_eq!(schema(SettingId::QuickFigure).parse("two words"), None);
        assert_eq!(schema(SettingId::QuickFigure).parse(""), Some(Value::array(Vec::new())), "none is a value");
        assert_eq!(schema(SettingId::UiScale).parse("120"), Some(Value::Num(120.0)));
        let change = settings.set(SettingId::Bar, schema(SettingId::Bar).parse("undo,redo,play").unwrap()).unwrap();
        assert_eq!(change.effects, [Effect::Persist]);
        assert_eq!(text(&settings.value(SettingId::Bar)), "undo,redo,play");
        assert_eq!(settings.set(SettingId::Bar, string("undo")), Err(Error::Invalid));
        // The hints seen grow one at a time, never twice, the oldest giving way when full.
        for index in 0..70 {
            let value = settings.with_word(SettingId::HintsSeen, &format!("hint{index}")).unwrap();
            settings.set(SettingId::HintsSeen, value).unwrap();
        }
        let seen = text(&settings.value(SettingId::HintsSeen)).into_owned();
        assert!(seen.starts_with("hint6,hint7,") && seen.ends_with(",hint69"), "{seen}");
        assert_eq!(settings.with_word(SettingId::HintsSeen, "hint69").unwrap(), settings.value(SettingId::HintsSeen));
        assert_eq!(settings.with_word(SettingId::Hand, "x"), Err(Error::Invalid));
        assert_eq!(text(&Value::Num(2.5)), "2.5");
        assert_eq!(text(&Value::Num(100.0)), "100");
    }

    #[test]
    fn a_loaded_file_sets_the_preferences_it_holds_and_keeps_a_choice_made_before_it_landed() {
        let mut settings = Settings::default();
        settings.set(SettingId::Theme, string("light")).unwrap();
        let file = styk_doc::json::parse(br#"{"schema":1,"values":{"theme":"dark","showHomeOnStartup":false,"uiScale":120}}"#).unwrap();
        let changes = settings.loaded(file);
        assert_eq!(settings.value(SettingId::Theme), string("light"));
        assert_eq!(settings.value(SettingId::ShowHomeOnStartup), Value::Bool(false));
        assert_eq!(settings.value(SettingId::UiScale), Value::Num(120.0));
        assert!(changes.iter().all(|change| change.id != SettingId::Theme));
    }
}

/// Each language of the interface in its own words, as Settings lists them (`nativeName` in `src/locales/locale-index.mjs`).
pub const LANGUAGES: &[(&str, &str)] = &[("ar", "العربية"), ("cs", "Čeština"), ("da", "Dansk"), ("de", "Deutsch"), ("el", "Ελληνικά"), ("en", "English"), ("es-419", "Español (Latinoamérica)"), ("es", "Español"), ("fi", "Suomi"), ("fr", "Français"), ("he", "עברית"), ("hr", "Hrvatski"), ("hu", "Magyar"), ("id", "Bahasa Indonesia"), ("it", "Italiano"), ("kk", "Қазақша"), ("nb", "Norsk bokmål"), ("nl", "Nederlands"), ("pl", "Polski"), ("pt-BR", "Português (Brasil)"), ("ro", "Română"), ("ru", "Русский"), ("sl", "Slovenščina"), ("tr", "Türkçe"), ("uk", "Українська"), ("vi", "Tiếng Việt"), ("zh-Hans", "简体中文")];

/// A language's name in its own words, or its id.
pub fn language_name(id: &str) -> &str {
    LANGUAGES.iter().find(|(language, _)| *language == id).map_or(id, |(_, name)| name)
}
