# Settings owner: initial native implementation

This is the minimal implementation of the approved Settings design used by timeline part 1.
Later Settings pages extend this owner; there is no adapter or temporary preference store.

`settings::Settings` owns typed animation preferences and `ViewMemory`.
The single `set(SettingId, Value) -> Change` path validates values and lists application/persistence
effects. `Core::dispatch(Command::Settings(...))` routes changes and guarded reverts; a stale revert
cannot undo a later choice. Loads preserve changes made before completion. Transport consumes mode,
loop, fit-on-playback, quality and auto-key now; drop policy is loaded for later edits.

The schema-1 envelope is `settings.json`, with separate `values`, `view`, `shortcuts`, `extra` and
import provenance. Native profile storage uses K-store's asynchronous transactional `Storage::update`
and `LocalStorage`; transaction locking and atomic replacement supersede the design's older service
signatures. Changed keys merge into the latest file, preserving unrelated process writes. No new
wall-clock ordering scheme or writer registry is needed. Unknown envelope and preference fields
survive. Load and the transaction refuse schemas newer than 1; invalid native files are preserved
read-only with a visible notice.

On first load, the platform reads only `editor-settings.json` from the legacy profile (honouring
`STYK_USER_DATA_DIR`, otherwise the roaming profile). The legacy file is never written. The native
profile stays separate. Known keys split into design sections, unknown keys go to extra, and
session-only motionPaths is omitted. Transport's six typed fields use today's defaults and
normalization; other groups and shortcut records remain available for their Settings extensions.
The imported filename is recorded; unavailable old application version/time metadata is not invented.

One worker parses and writes. Edits coalesce for 200 ms and failures use the existing layout
SaveQueue's 200/400/800/.../10000 ms retry backoff. New edits remain pending during an earlier write;
only acknowledged values retire. Refused worker admission retains its request and a retry deadline.
Each setting also owns its latest mutation identity. A Change can revert only that mutation,
including after an ABA value sequence; changing another setting does not invalidate it. These
identities are transient and never enter the settings file.
Ordinary flush waits for the transaction and retries failures while notices remain visible. Corrupt-file
backup/recovery actions and Settings controls arrive with later design chunks, using this same owner.

After the documents host grants `QuitReady`, `Event::Finish` is final maintenance: it bypasses
debounce, drains an outstanding load/import/write, and settles on a refused final transaction.
That refusal leaves the previous atomic file intact; it does not revert the in-memory preference.
Normal `Flush` retains its retry policy. `Event::Abandon` cancels/detaches this lane at OS session
end, so preference persistence cannot extend the session-end bound.

The app integration test `settings_storage` uses real LocalStorage in directories created and
removed by each test; keeping this cross-owner test at the app avoids a core-to-platform dependency. It covers
unknown fields, future schemas at load and transaction time, a separate read-only legacy root,
late edits, actual replacement failure/retry, coalescing and Core's final maintenance drain.
The real app quit regression also checks the Settings and layout receipts under the accepted-quit fence;
see [recovery.md](recovery.md). Screens and unattended runs use no personal preferences store.
Native-only notice keys in `styk-core/messages/en.json` extend the English catalogue through the
build script; other locales use the existing fallback presentation path.

## The rest of today's preferences (2026-11-10)

`SettingId` also holds the preferences of today's Settings screen (theme, language, interface scale, Home at start,
touch, canvas navigation, pasting, duplication, joint handles, overlays, Build, autosave), each with a typed `Schema`
(`settings::schema`) and today's default. They are set through the same `Settings::set` and stored in `values`; the
language follows `Locale` (the host calls `Core::set_locale`). An older file's tutorial progress and telemetry keys are
read and dropped on import: the native app has no tutorials and collects nothing.

## Front-end preferences (2026-11-14)

What a phone's or a tablet's interface adds to Settings (the hand, the bar, the quick tools per kind of selection, each
gesture's switch, haptics, teaching and the hints already seen, the timeline at start, dimming at night) is stored by this
same owner in `settings.json`'s own `frontend` section, so an interface invents no storage: the keys are typed once, with
their defaults, in `settings/frontend.rs` (`KEYS`), each a `SettingId` whose section is `frontend`, set through
`Settings::set` like any other and saved, coalesced and recovered with the rest. A list key (`Schema::Words`) holds short
ids, at most its maximum, none twice; `Settings::with_word` adds one (a hint seen). Unknown keys of the section survive a
save. The core reads the switches it acts on (`gestureMultiTap`: the two- and three-finger taps); the interface applies
the others. Kotlin reads and writes them through the binding's `settings` part (block 16) and the typed keys
`cargo xtask android generate` writes from the same table (`generated/Preferences.kt`; `docs/ANDROID.md`, "Settings and
the front-end preferences"). A setting crosses in a text form (`settings::text`, `settings::parse`): `true`/`false`, a
word, a number, `#rrggbb`, a language, or a list's ids joined by commas.

## The Settings page, the palette and Home (2026-11-14)

- **The page** is one declarative table (`settings/page.rs`, `SECTIONS`): today's Interface, Canvas and Animation tabs
  (`src/settings.mjs`, `tabHTML`), row by row with today's catalogue keys, and Gestures; each row names its setting, label,
  hint, control and the devices it shows on (the wheel's rows and the touch interface's own switch are a desktop's; the
  phone's rows and Gestures the touch interface's). `page::section` gives a section's rows in the interface's language with
  their values and options, `page::search` the rows a query finds (the palette reads it too). Left out: Shortcuts (custom
  key bindings), Feedback and Privacy, the panel-layout reset. The interface scale goes to 200 % with an Automatic mode
  (`uiScaleMode`), as today; the recovery interval stops at 300 s, as today.
- **Recent commands** (`recentCommands`, at most 8) and **Home's order and layout** (`homeSort`, `homeLayout`, kept with the
  view's memory) are settings of this owner too.
- **Languages**: `i18n::resolve_locale` takes what Android reports (`LocaleList.toLanguageTags()`) and picks the first tag a
  pack serves, as today's `supportedLocale`: the exact pack, its base name, an explicit alias (`i18n::ALIASES`, today's
  index), then only the same script's pack or the bare language's; `pt-PT`, `zh-Hant` and `nn` fall back to English. Android's
  legacy codes (`in`, `iw`, `ji`) are read as `Intl` reads them.
