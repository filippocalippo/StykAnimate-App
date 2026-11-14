//! Settings owns preferences; documents never contain them. Controls and transport use this same owner.
//! The schema and mutation path are independent of the engine and toolkit.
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
    CanvasGrid => ("canvasGrid", "values"), CanvasGuideVertical => ("canvasGuideVertical", "values"), CanvasGuideHorizontal => ("canvasGuideHorizontal", "values"),
    CanvasGuidesLocked => ("canvasGuidesLocked", "values"), CanvasGridSpacing => ("canvasGridSpacing", "values"), CanvasGridOpacity => ("canvasGridOpacity", "values"),
    CanvasGuideX => ("canvasGuideX", "values"), CanvasGuideY => ("canvasGuideY", "values"),
    InspectorSections => ("inspectorSections", "view"),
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
        }
    }
}

/// The schema of every setting.
pub fn schema(id: SettingId) -> Schema {
    use SettingId::*;
    match id {
        TimelineMode | LoopPlayback | FitViewOnPlayback | ReplaceKeyframesOnDrop | PlaybackQuality | AutoKey => Schema::Owned,
        Locale => Schema::Language,
        Theme => Schema::Choice(&["system", "light", "dark"], "system"),
        UiScale => Schema::Number { min: 75.0, max: 150.0, step: 5.0, default: 100.0 },
        ShowHomeOnStartup => Schema::Switch(true),
        TouchInterface => Schema::Choice(&["auto", "on", "off"], "auto"),
        FingerDraw => Schema::Choice(&["auto", "always", "never"], "auto"),
        CanvasZoomGesture => Schema::Choice(&["ctrl-scroll", "scroll"], "ctrl-scroll"),
        SmoothZoom => Schema::Choice(&["auto", "on", "off"], "auto"),
        MarqueeSelection => Schema::Choice(&["bounds", "origins"], "origins"),
        PasteDepth => Schema::Choice(&["same", "front"], "same"),
        AltDragDuplicate => Schema::Choice(&["instance", "unique"], "instance"),
        ShowHandles | ShowUnselectedHandles | AutoSizeHandles | OutlineHandles | BuilderShowStaticHandles => Schema::Switch(true),
        ShowCamera | MotionPaths | BuilderHighlightSegment | UseBuilderCanvasColor => Schema::Switch(false),
        CanvasGrid | CanvasGuideVertical | CanvasGuideHorizontal | CanvasGuidesLocked => Schema::Switch(false),
        CanvasGridSpacing => Schema::Number { min: 4.0, max: 1000.0, step: 1.0, default: 40.0 },
        CanvasGridOpacity => Schema::Number { min: 0.05, max: 0.6, step: 0.01, default: 0.18 },
        CanvasGuideX => Schema::Number { min: 0.0, max: 1.0, step: 0.0001, default: 0.5 },
        CanvasGuideY => Schema::Number { min: 0.0, max: 1.0, step: 0.0001, default: 0.75 },
        HandleSize => Schema::Number { min: 3.0, max: 10.0, step: 1.0, default: 5.0 },
        BuilderCanvasColor => Schema::Color("#ffffff"),
        AutosaveSeconds => Schema::Number { min: 0.0, max: 600.0, step: 0.5, default: 2.5 },
        InspectorSections => Schema::Lists,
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
