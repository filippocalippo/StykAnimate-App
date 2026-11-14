//! Today's My presets normalization. Preserve surviving records verbatim; validate via the session's clip rules.
use super::{Error, KEY_LIMIT, NAME_LIMIT, PRESET_LIMIT};
use styk_doc::{Obj, Value};

pub(crate) fn object(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut value = Obj::new();
    for (key, field) in entries {
        value.set(key, field);
    }
    Value::object(value)
}
pub fn blank() -> Value {
    object([
        ("version", Value::Num(1.0)),
        ("presets", Value::array(Vec::new())),
    ])
}
pub fn list(value: &Value) -> Vec<Value> {
    value
        .elements()
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}
pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}
pub(crate) fn whitespace(c: char) -> bool {
    matches!(c, '\u{0009}'..='\u{000d}' | '\u{0020}' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}
pub fn name(input: &str) -> String {
    let collapsed = input
        .split(whitespace)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    String::from_utf16_lossy(
        &collapsed
            .encode_utf16()
            .take(NAME_LIMIT)
            .collect::<Vec<_>>(),
    )
}

/// `toLocaleLowerCase()` uses the runtime's default locale, not the selected UI language.
pub fn name_key(input: &str, locale: &str) -> String {
    use unicode_normalization::char::canonical_combining_class as class;
    let language = locale.split(['-', '_']).next().unwrap_or("");
    if !matches!(language, "tr" | "az" | "lt") {
        return input.to_lowercase();
    }
    let chars: Vec<_> = input.chars().collect();
    let mut transformed = String::new();
    let mut remove_dot = None;
    for (at, c) in chars.iter().copied().enumerate() {
        if remove_dot == Some(at) {
            continue;
        }
        if language == "lt" {
            match c {
                '\u{00cc}' => {
                    transformed.push_str("i\u{0307}\u{0300}");
                    continue;
                }
                '\u{00cd}' => {
                    transformed.push_str("i\u{0307}\u{0301}");
                    continue;
                }
                '\u{0128}' => {
                    transformed.push_str("i\u{0307}\u{0303}");
                    continue;
                }
                'I' | 'J' | '\u{012e}' => {
                    transformed.push(c);
                    if chars[at + 1..]
                        .iter()
                        .take_while(|c| class(**c) != 0)
                        .any(|c| class(*c) == 230)
                    {
                        transformed.push('\u{0307}');
                    }
                    continue;
                }
                _ => {}
            }
        } else if c == '\u{0130}' {
            transformed.push('i');
            continue;
        } else if c == 'I' {
            let dot = chars[at + 1..]
                .iter()
                .position(|c| *c == '\u{0307}' || matches!(class(*c), 0 | 230))
                .map(|i| at + 1 + i)
                .filter(|i| chars[*i] == '\u{0307}');
            if let Some(dot) = dot {
                transformed.push('i');
                remove_dot = Some(dot);
            } else {
                transformed.push('\u{0131}');
            }
            continue;
        }
        transformed.push(c);
    }
    transformed.to_lowercase()
}

fn word_id(value: &str) -> bool {
    (1..=80).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn keys_count(keys: &Value) -> Option<usize> {
    keys.as_obj()?
        .iter()
        .try_fold(0usize, |n, (_, keys)| n.checked_add(keys.array_len()?))
}

pub fn valid(preset: &Value) -> Result<(), Error> {
    let title = preset
        .get("name")
        .and_then(Value::as_str)
        .ok_or(Error::Invalid)?;
    if !word_id(text(preset, "id"))
        || title.is_empty()
        || name(title) != title
        || !preset
            .get("created")
            .and_then(Value::as_f64)
            .is_some_and(f64::is_finite)
    {
        return Err(Error::Invalid);
    }
    let effects = preset
        .get("effects")
        .filter(|a| a.is_array())
        .map(list)
        .ok_or(Error::Invalid)?;
    if effects.is_empty() || effects.len() > styk_eval::vfx::parse::STACK_LIMIT {
        return Err(Error::Invalid);
    }
    let keys = preset.get("keys").ok_or(Error::Invalid)?;
    if keys_count(keys).ok_or(Error::Invalid)? > KEY_LIMIT {
        return Err(Error::Limit);
    }
    // clipFromPreset remaps identities before validating. Do not reject an old source id that it replaces.
    let ids: Vec<_> = effects
        .iter()
        .enumerate()
        .map(|(i, e)| (e.get("id").cloned(), format!("p{i}")))
        .collect();
    let remap = |old: Option<&Value>| {
        ids.iter()
            .rev()
            .find(|(id, _)| id.as_ref() == old)
            .map(|(_, id)| id.as_str())
            .unwrap_or("")
    };
    let effects = effects
        .iter()
        .map(|effect| {
            let mut effect = effect.clone();
            let id = remap(effect.get("id")).to_owned();
            effect
                .make_obj()
                .ok_or(Error::Invalid)?
                .set("id", Value::str(&id));
            Ok(effect)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let mut remapped = Obj::new();
    for (property, keys) in keys.as_obj().ok_or(Error::Invalid)?.iter() {
        let mut parts: Vec<_> = property.split(':').collect();
        if parts.len() < 3 {
            return Err(Error::Invalid);
        }
        let id = Value::str(parts[2]);
        parts[2] = remap(Some(&id));
        remapped.set(&parts.join(":"), keys.clone());
    }
    let mut clip = object([
        ("id", Value::str("preset")),
        ("target", object([("kind", Value::str("scene"))])),
        ("start", Value::Num(0.0)),
        ("enabled", Value::Bool(true)),
        ("includeAttached", Value::Bool(false)),
        ("effects", Value::array(effects)),
        ("keys", Value::object(remapped)),
    ]);
    for key in [
        "name", "strength", "fadeIn", "fadeOut", "duration", "offset",
    ] {
        clip.make_obj()
            .ok_or(Error::Invalid)?
            .set(key, preset.get(key).cloned().ok_or(Error::Invalid)?);
    }
    styk_edit::vfx::validate_clips(&[clip]).map_err(|_| Error::Invalid)
}

pub fn normalize(envelope: &Value) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut presets: Vec<_> = envelope
        .get("presets")
        .map(list)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| valid(p).is_ok() && seen.insert(text(p, "id").to_owned()))
        .collect();
    presets.sort_by(|a, b| {
        b.get("created")
            .and_then(Value::as_f64)
            .unwrap_or_default()
            .partial_cmp(&a.get("created").and_then(Value::as_f64).unwrap_or_default())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    presets.truncate(PRESET_LIMIT);
    let mut result = if envelope.is_object() {
        envelope.clone()
    } else {
        blank()
    };
    if let Some(fields) = result.make_obj() {
        fields.set("version", Value::Num(1.0));
        fields.set("presets", Value::array(presets));
    }
    result
}

pub fn from_clip(
    clip: &Value,
    title: &str,
    id: &str,
    created: u64,
    previous: Option<&Value>,
) -> Result<Value, Error> {
    let title = name(title);
    if title.is_empty() {
        return Err(Error::Name);
    }
    let mut preset = previous.cloned().unwrap_or_else(|| object([]));
    let fields = preset.make_obj().ok_or(Error::Invalid)?;
    fields.set("id", Value::str(id));
    fields.set("name", Value::str(&title));
    fields.set("created", Value::Num(created as f64));
    for key in [
        "effects", "strength", "fadeIn", "fadeOut", "duration", "offset", "keys",
    ] {
        fields.set(
            key,
            if key == "offset" && clip.get("duration") == Some(&Value::Null) {
                Value::Num(0.0)
            } else {
                clip.get(key).cloned().ok_or(Error::Invalid)?
            },
        );
    }
    valid(&preset)?;
    Ok(preset)
}
