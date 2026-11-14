//! The text environment on Android: the display's density and the person's language, as the configuration has them.
//!
//! Both change while the app runs (a language chosen in Settings, the display size changed, split screen, a second
//! display), and Android tells the app through `onConfigurationChanged`, not through anything Rust can ask. So the
//! environment is one value per process ([`AndroidTextEnvironment::shared`]) that the binding updates: with what Kotlin
//! reads (`Configuration.densityDpi`, `locales[0].toLanguageTag()`, [`AndroidTextEnvironment::apply`]) or from the
//! activity's asset manager through the NDK's `AConfiguration` ([`AndroidTextEnvironment::apply_assets`]), at start and
//! on every change; each change counts in [`AndroidTextEnvironment::revision`], which a reader compares to know it
//! changed. Until the first one arrives, the system's properties stand in (`ro.sf.lcd_density`, `persist.sys.locale`).
//!
//! Android draws app text with grayscale antialiasing (no subpixel order on a phone that rotates), so the smoothing is
//! always [`FontSmoothing::default`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use styk_services::text_environment::{FontSmoothing, TextEnvironment};

/// Android's baseline density (`DisplayMetrics.DENSITY_DEFAULT`): a scale of 1.
pub const BASELINE_DPI: u32 = 160;

/// The interface scale of a density, 1 when the configuration does not say (`ACONFIGURATION_DENSITY_DEFAULT` 0,
/// `_ANY` 0xfffe, `_NONE` 0xffff).
pub fn scale_of(density_dpi: i32) -> f32 {
    match density_dpi {
        d if d <= 0 || d >= 0xfffe => 1.0,
        d => (d as f32 / BASELINE_DPI as f32).clamp(0.5, 8.0),
    }
}

/// A BCP 47 tag from `AConfiguration`'s two-byte language and region: two letters each, or the packed form a three-letter
/// language (`fil`) or a three-digit region (`419`) takes (`ResTable_config::packLanguage`). Empty when there is none.
pub fn locale_tag(language: [u8; 2], country: [u8; 2]) -> String {
    fn unpack(code: [u8; 2], base: u8) -> Option<String> {
        if code == [0, 0] {
            return None;
        }
        let text = if code[0] & 0x80 != 0 {
            let first = code[1] & 0x1f;
            let second = ((code[1] & 0xe0) >> 5) | ((code[0] & 0x03) << 3);
            let third = (code[0] & 0x7c) >> 2;
            [first, second, third].iter().map(|v| (base + v) as char).collect()
        } else {
            code.iter().map(|&b| b as char).collect::<String>()
        };
        text.chars().all(|c| c.is_ascii_alphanumeric()).then_some(text)
    }
    match (unpack(language, b'a'), unpack(country, b'0')) {
        (Some(language), Some(region)) => format!("{}-{}", language.to_ascii_lowercase(), region.to_ascii_uppercase()),
        (Some(language), None) => language.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// A tag as Kotlin's `Locale.toLanguageTag()` gives it, kept when it is a plausible BCP 47 tag (`und` is no language).
pub fn clean_tag(tag: &str) -> String {
    let tag = tag.trim();
    let plausible = !tag.is_empty() && tag.len() <= 84 && tag.split('-').all(|part| !part.is_empty() && part.len() <= 8 && part.chars().all(|c| c.is_ascii_alphanumeric()));
    if plausible && tag != "und" { tag.to_string() } else { String::new() }
}

#[derive(Clone, Debug, PartialEq)]
struct Values {
    scale: f32,
    locale: String,
}

/// The text environment of this process, updated by the binding.
pub struct AndroidTextEnvironment {
    values: Mutex<Values>,
    revision: AtomicU64,
}

impl AndroidTextEnvironment {
    /// A value of its own (tests); the app uses [`AndroidTextEnvironment::shared`].
    pub fn new(density_dpi: i32, locale: &str) -> AndroidTextEnvironment {
        AndroidTextEnvironment { values: Mutex::new(Values { scale: scale_of(density_dpi), locale: clean_tag(locale) }), revision: AtomicU64::new(0) }
    }

    /// The process's environment: the one the services hold and the binding updates.
    pub fn shared() -> Arc<AndroidTextEnvironment> {
        static SHARED: OnceLock<Arc<AndroidTextEnvironment>> = OnceLock::new();
        SHARED.get_or_init(|| Arc::new(AndroidTextEnvironment::from_system())).clone()
    }

    /// The system's properties, until the configuration arrives.
    fn from_system() -> AndroidTextEnvironment {
        #[cfg(target_os = "android")]
        {
            let density = property("ro.sf.lcd_density").or_else(|| property("qemu.sf.lcd_density")).and_then(|d| d.parse().ok()).unwrap_or(0);
            let locale = property("persist.sys.locale").or_else(|| property("ro.product.locale")).unwrap_or_default();
            AndroidTextEnvironment::new(density, &locale)
        }
        #[cfg(not(target_os = "android"))]
        AndroidTextEnvironment::new(0, "")
    }

    /// The configuration Kotlin read (`densityDpi`, `locales[0].toLanguageTag()`), at start and on every change.
    pub fn apply(&self, density_dpi: i32, locale: &str) {
        let next = Values { scale: scale_of(density_dpi), locale: clean_tag(locale) };
        let mut values = self.values.lock().unwrap_or_else(|e| e.into_inner());
        if *values != next {
            *values = next;
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    /// The configuration of the activity whose asset manager this is (`AAssetManager_fromJava` of its `getAssets()`).
    ///
    /// # Safety
    /// `assets` is a live asset manager for the duration of the call.
    #[cfg(target_os = "android")]
    pub unsafe fn apply_assets(&self, assets: *mut ndk_sys::AAssetManager) {
        let (density, language, country) = unsafe { configuration(assets) };
        let locale = locale_tag(language, country);
        self.apply(density, &locale);
    }

    /// Changes so far: a reader that kept the last revision it saw knows when to ask again.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

impl TextEnvironment for AndroidTextEnvironment {
    fn smoothing(&self) -> FontSmoothing {
        FontSmoothing::default()
    }
    fn scale(&self) -> f32 {
        self.values.lock().unwrap_or_else(|e| e.into_inner()).scale
    }
    fn locale(&self) -> String {
        self.values.lock().unwrap_or_else(|e| e.into_inner()).locale.clone()
    }
}

/// Density, language and region of an `AConfiguration` filled from `assets` (or the empty configuration when `assets` is
/// null, which is what `AConfiguration_new` gives: no density, no language).
///
/// # Safety
/// `assets` is null or a live asset manager.
#[cfg(target_os = "android")]
pub unsafe fn configuration(assets: *mut ndk_sys::AAssetManager) -> (i32, [u8; 2], [u8; 2]) {
    use ndk_sys as sys;
    // SAFETY: a configuration made, read and deleted here.
    unsafe {
        let config = sys::AConfiguration_new();
        if config.is_null() {
            return (0, [0; 2], [0; 2]);
        }
        if !assets.is_null() {
            sys::AConfiguration_fromAssetManager(config, assets);
        }
        let read = read_configuration(config);
        sys::AConfiguration_delete(config);
        read
    }
}

/// Density, language and region of a configuration.
///
/// # Safety
/// `config` is a live configuration.
#[cfg(target_os = "android")]
pub unsafe fn read_configuration(config: *mut ndk_sys::AConfiguration) -> (i32, [u8; 2], [u8; 2]) {
    use ndk_sys as sys;
    let (mut language, mut country) = ([0 as std::ffi::c_char; 2], [0 as std::ffi::c_char; 2]);
    // SAFETY: each getter writes two bytes into its buffer.
    unsafe {
        sys::AConfiguration_getLanguage(config, language.as_mut_ptr());
        sys::AConfiguration_getCountry(config, country.as_mut_ptr());
        (sys::AConfiguration_getDensity(config), language.map(|b| b as u8), country.map(|b| b as u8))
    }
}

/// A system property, when it is set.
#[cfg(target_os = "android")]
pub fn property(name: &str) -> Option<String> {
    unsafe extern "C" {
        fn __system_property_get(name: *const std::ffi::c_char, value: *mut std::ffi::c_char) -> std::ffi::c_int;
    }
    // PROP_VALUE_MAX.
    let mut value = [0 as std::ffi::c_char; 92];
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: the buffer is PROP_VALUE_MAX bytes, which the call never exceeds.
    let length = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr()) };
    if length <= 0 {
        return None;
    }
    let bytes: Vec<u8> = value[..length as usize].iter().map(|&c| c as u8).collect();
    String::from_utf8(bytes).ok().filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn densities_become_the_interface_scale() {
        assert_eq!(scale_of(160), 1.0);
        assert_eq!(scale_of(420), 2.625);
        assert_eq!(scale_of(480), 3.0);
        for unknown in [0, -1, 0xfffe, 0xffff] {
            assert_eq!(scale_of(unknown), 1.0, "{unknown}");
        }
    }

    #[test]
    fn configuration_languages_become_tags() {
        assert_eq!(locale_tag(*b"it", *b"IT"), "it-IT");
        assert_eq!(locale_tag(*b"en", [0, 0]), "en");
        assert_eq!(locale_tag([0, 0], *b"US"), "");
        // The packed forms: "fil" (Filipino) and the region "419" (Latin America), as packLanguage and packRegion store them.
        let pack = |text: &[u8; 3], base: u8| -> [u8; 2] {
            let (a, b, c) = (text[0] - base, text[1] - base, text[2] - base);
            [0x80 | (c << 2) | (b >> 3), ((b & 0x07) << 5) | a]
        };
        assert_eq!(locale_tag(pack(b"fil", b'a'), *b"PH"), "fil-PH");
        assert_eq!(locale_tag(*b"es", pack(b"419", b'0')), "es-419");
        assert_eq!(locale_tag([0xff, 0xff], [0, 0]), "", "garbage is no language");
    }

    #[test]
    fn a_change_is_counted_once_and_read_back() {
        let environment = AndroidTextEnvironment::new(420, "it-IT");
        assert_eq!((environment.scale(), environment.locale(), environment.revision()), (2.625, "it-IT".to_string(), 0));
        environment.apply(420, "it-IT");
        assert_eq!(environment.revision(), 0, "the same configuration is no change");
        environment.apply(480, "sr-Latn-RS");
        assert_eq!((environment.scale(), environment.locale(), environment.revision()), (3.0, "sr-Latn-RS".to_string(), 1));
        environment.apply(480, "und");
        assert_eq!((environment.locale(), environment.revision()), (String::new(), 2));
        assert_eq!(environment.smoothing(), FontSmoothing::default());
    }
}
