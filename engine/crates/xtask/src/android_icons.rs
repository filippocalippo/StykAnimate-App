//! The design system's icons as Android vector drawables (part of `android generate | check`): every glyph of `styk-design`'s
//! icon table (`src/icons.mjs`'s set, Lucide with the app's changes) written to
//! `android/styk/src/main/res/drawable/styk_icon_<name>.xml`, and `generated/Icons.kt` mapping each name and alias to its
//! drawable, so the phone draws the glyphs the desktop draws. Each drawable is black on the 24-unit grid; the app tints it.
//!
//! The SVGs use few elements (`path`, `circle`, `ellipse`, `rect`, `line`) with fill, stroke, stroke width, caps, joins and
//! opacity, inherited from the root: each element becomes one `<path>` with its outline as path data. A vector drawable
//! has no dashes: the five dashed strokes (`stroke-dasharray`) are drawn solid.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../../styk-design/src/icon_table.rs"]
mod icon_table;

pub const FOLDER: &str = "android/styk/src/main/res/drawable";

/// A glyph's name as an Android resource name: lower case, digits and underscores (`externalLink`, `external-link` → `external_link`).
fn resource(name: &str) -> String {
    let mut out = String::from("styk_icon_");
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    out
}

fn file_name(name: &str) -> String {
    format!("{}.xml", resource(name))
}

/// The value of attribute `name` in a tag's attribute text.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut at = 0;
    while let Some(found) = tag[at..].find(name) {
        let start = at + found;
        let before = tag[..start].chars().last();
        let rest = &tag[start + name.len()..];
        if before.is_some_and(char::is_whitespace) && rest.starts_with("=\"") {
            let value = &rest[2..];
            return value.find('"').map(|end| &value[..end]);
        }
        at = start + name.len();
    }
    None
}

fn number(tag: &str, name: &str) -> f64 {
    attribute(tag, name).and_then(|value| value.parse().ok()).unwrap_or(0.0)
}

/// An SVG colour as Android's `#AARRGGBB`, or `None` for `none`.
fn color(value: &str) -> Option<String> {
    let value = value.trim();
    match value {
        "none" | "transparent" => None,
        "currentColor" | "black" | "#000" | "#000000" => Some("#FF000000".into()),
        "white" | "#fff" | "#ffffff" => Some("#FFFFFFFF".into()),
        hex if hex.starts_with('#') && hex.len() == 4 => {
            let digits: String = hex[1..].chars().flat_map(|c| [c, c]).collect();
            Some(format!("#FF{}", digits.to_uppercase()))
        }
        hex if hex.starts_with('#') && hex.len() == 7 => Some(format!("#FF{}", hex[1..].to_uppercase())),
        _ => Some("#FF000000".into()),
    }
}

fn fmt(value: f64) -> String {
    let text = format!("{:.4}", value);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

/// An element's outline as path data.
fn outline(element: &str, tag: &str) -> Option<String> {
    match element {
        "path" => attribute(tag, "d").map(str::to_string),
        "circle" | "ellipse" => {
            let (cx, cy) = (number(tag, "cx"), number(tag, "cy"));
            let (rx, ry) = if element == "circle" { (number(tag, "r"), number(tag, "r")) } else { (number(tag, "rx"), number(tag, "ry")) };
            Some(format!("M{},{}a{},{} 0 1,0 {},0a{},{} 0 1,0 {},0Z", fmt(cx - rx), fmt(cy), fmt(rx), fmt(ry), fmt(2.0 * rx), fmt(rx), fmt(ry), fmt(-2.0 * rx)))
        }
        "rect" => {
            let (x, y, w, h) = (number(tag, "x"), number(tag, "y"), number(tag, "width"), number(tag, "height"));
            let rx = attribute(tag, "rx").and_then(|v| v.parse().ok()).or_else(|| attribute(tag, "ry").and_then(|v| v.parse().ok())).unwrap_or(0.0_f64).min(w / 2.0);
            let ry = attribute(tag, "ry").and_then(|v| v.parse().ok()).unwrap_or(rx).min(h / 2.0);
            if rx <= 0.0 {
                return Some(format!("M{},{}h{}v{}h{}Z", fmt(x), fmt(y), fmt(w), fmt(h), fmt(-w)));
            }
            Some(format!(
                "M{},{}h{}a{},{} 0 0,1 {},{}v{}a{},{} 0 0,1 {},{}h{}a{},{} 0 0,1 {},{}v{}a{},{} 0 0,1 {},{}Z",
                fmt(x + rx), fmt(y), fmt(w - 2.0 * rx),
                fmt(rx), fmt(ry), fmt(rx), fmt(ry), fmt(h - 2.0 * ry),
                fmt(rx), fmt(ry), fmt(-rx), fmt(ry), fmt(-(w - 2.0 * rx)),
                fmt(rx), fmt(ry), fmt(-rx), fmt(-ry), fmt(-(h - 2.0 * ry)),
                fmt(rx), fmt(ry), fmt(rx), fmt(-ry),
            ))
        }
        "line" => Some(format!("M{},{}L{},{}", fmt(number(tag, "x1")), fmt(number(tag, "y1")), fmt(number(tag, "x2")), fmt(number(tag, "y2")))),
        _ => None,
    }
}

/// One SVG as a vector drawable.
pub fn vector(name: &str, svg: &str) -> Result<String, String> {
    let root_end = svg.find('>').ok_or_else(|| format!("{name}: no <svg> tag"))?;
    let root = &svg[..root_end];
    let inherited = |attr: &str, default: &str| attribute(root, attr).unwrap_or(default).to_string();
    let (fill, stroke, width) = (inherited("fill", "#000"), inherited("stroke", "none"), inherited("stroke-width", "1"));
    let (cap, join) = (inherited("stroke-linecap", "butt"), inherited("stroke-linejoin", "miter"));
    let mut out = String::new();
    let _ = writeln!(out, "<?xml version=\"1.0\" encoding=\"utf-8\"?>");
    let _ = writeln!(out, "<!-- Generated by `cargo xtask android generate` from styk-design's icon {name}: do not edit. -->");
    let _ = writeln!(out, "<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"");
    let _ = writeln!(out, "    android:width=\"24dp\"\n    android:height=\"24dp\"\n    android:viewportWidth=\"24\"\n    android:viewportHeight=\"24\">");
    let mut rest = &svg[root_end + 1..];
    let mut count = 0;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let end = rest.find('>').ok_or_else(|| format!("{name}: a tag is not closed"))?;
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if tag.starts_with('/') {
            continue;
        }
        let element = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        let Some(data) = outline(element, tag) else {
            if !element.is_empty() {
                return Err(format!("{name}: <{element}> is not drawn by the generator"));
            }
            continue;
        };
        let own = |attr: &str, inherited: &str| attribute(tag, attr).unwrap_or(inherited).to_string();
        let opacity = attribute(tag, "opacity").and_then(|value| value.parse::<f64>().ok()).unwrap_or(1.0);
        let _ = write!(out, "    <path\n        android:pathData=\"{data}\"");
        if let Some(fill) = color(&own("fill", &fill)) {
            let _ = write!(out, "\n        android:fillColor=\"{fill}\"");
            if opacity < 1.0 {
                let _ = write!(out, "\n        android:fillAlpha=\"{}\"", fmt(opacity));
            }
        }
        if let Some(stroke) = color(&own("stroke", &stroke)) {
            let _ = write!(out, "\n        android:strokeColor=\"{stroke}\"\n        android:strokeWidth=\"{}\"", own("stroke-width", &width));
            let _ = write!(out, "\n        android:strokeLineCap=\"{}\"\n        android:strokeLineJoin=\"{}\"", own("stroke-linecap", &cap), own("stroke-linejoin", &join));
            if opacity < 1.0 {
                let _ = write!(out, "\n        android:strokeAlpha=\"{}\"", fmt(opacity));
            }
        }
        let _ = writeln!(out, " />");
        count += 1;
    }
    if count == 0 {
        return Err(format!("{name}: nothing drawn"));
    }
    let _ = writeln!(out, "</vector>");
    Ok(out)
}

/// Every drawable: its file name and text.
pub fn drawables() -> Result<Vec<(String, String)>, String> {
    let mut seen = std::collections::BTreeMap::new();
    for (name, _) in icon_table::SHAPES {
        if let Some(other) = seen.insert(resource(name), *name) {
            return Err(format!("the glyphs {other} and {name} have the same resource name {}", resource(name)));
        }
    }
    icon_table::SHAPES
        .iter()
        .map(|(name, svg)| Ok((file_name(name), vector(name, std::str::from_utf8(svg).map_err(|_| format!("{name}: not UTF-8"))?)?)))
        .collect()
}

/// `generated/Icons.kt`: each name and alias to its drawable.
pub fn kotlin() -> String {
    let mut out = String::new();
    let _ = writeln!(out, "// Generated by `cargo xtask android generate` from styk-design's icon table: do not edit.");
    let _ = writeln!(out, "package com.stykanimate.engine.generated\n");
    let _ = writeln!(out, "import com.stykanimate.engine.R\n");
    let _ = writeln!(out, "/** The design system's glyphs as drawables (`res/drawable/styk_icon_*.xml`): by name or alias, the desktop's set. */");
    let _ = writeln!(out, "object Icons {{");
    let _ = writeln!(out, "    /** Every glyph's name, sorted. */");
    let names: Vec<String> = icon_table::SHAPES.iter().map(|(name, _)| format!("\"{name}\"")).collect();
    let _ = writeln!(out, "    @JvmField\n    val NAMES: List<String> = listOf({})\n", names.join(", "));
    let _ = writeln!(out, "    /** The drawable of a name or alias; an unknown name gives the `file` glyph, as on the desktop. */");
    let _ = writeln!(out, "    @JvmStatic\n    fun drawable(name: String): Int = when (name) {{");
    for (alias, name) in icon_table::ALIASES {
        let _ = writeln!(out, "        \"{alias}\" -> R.drawable.{}", resource(name));
    }
    for (name, _) in icon_table::SHAPES {
        let _ = writeln!(out, "        \"{name}\" -> R.drawable.{}", resource(name));
    }
    let _ = writeln!(out, "        else -> R.drawable.{}\n    }}\n}}", resource("file"));
    out
}

/// Drawables in the folder that no glyph makes.
pub fn leftovers(root: &Path, made: &[(String, String)]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root.join(FOLDER)) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("styk_icon_") && !made.iter().any(|(file, _)| file == name)))
        .collect();
    out.sort();
    out
}
