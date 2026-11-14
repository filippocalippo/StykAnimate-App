//! `src/styles/tokens.css` -> `styk-design/src/tokens.rs`.
//!
//! The CSS has three kinds of declarations, told apart by the rule they sit in:
//!
//! - **Theme-independent** (a rule whose selectors are `:root` only): the palette's primitives and the fixed colours,
//!   and the scales (type, space, radius, controls, motion). They become `primitives` and `scale` constants.
//! - **Themed** (a rule that also names `:root[data-theme="light"]`, or names `dark`): the semantic roles. Light is
//!   the `:root` cascade; dark is the same cascade with the dark rules applied last, exactly as the browser does. They
//!   become the fields of `Palette`, with `LIGHT` and `DARK` values.
//!
//! Every value is resolved through `var()` at generation time; colours become `Rgba` with the alpha CSS computes,
//! shadows become `BoxShadow` lists, and a length expression (`max()`, `min()`, `clamp()`, `calc()`) becomes a function
//! of the run-time properties it reads ([`crate::expr`]).
//!
//! The touch rules are followed as **variants** ([`VARIANTS`]): a phone is the base cascade with
//! `:root[data-input="touch"]` applied after it, a tablet the same with `[data-form="tablet"]` after that, exactly as the
//! browser computes them on the one root element (so a type role that reads `--text-13` follows the touch rule's
//! `--text-13`). Each variant becomes a module of the scale tokens whose value differs there (`touch`, `tablet`), and
//! the Kotlin form ([`kotlin`]) carries a phone's and a tablet's whole scale. A declaration the platform gives at run
//! time (`env(safe-area-inset-top, 0px)`) is listed as such, never made a constant.
//!
//! A declaration in a rule this reader follows that it cannot turn into one of those is an **error**, so `design
//! check` fails the moment the CSS gains a token the native interface would silently lack. Whole rules it does not
//! follow (the desktop window's compact chrome) are listed at the top of the generated file instead.

use crate::css::{self, Rule};
use crate::expr;
use std::collections::HashMap;
use std::fmt::Write as _;

const LIGHT_SELECTOR: &str = ":root[data-theme=\"light\"]";
const DARK_SELECTOR: &str = ":root[data-theme=\"dark\"]";
const TOUCH_SELECTOR: &str = ":root[data-input=\"touch\"]";
const TABLET_SELECTOR: &str = ":root[data-input=\"touch\"][data-form=\"tablet\"]";

/// The variants the reader follows: a name, the rules applied after the base cascade in order, and what it is.
pub const VARIANTS: &[(&str, &[&str], &str)] = &[
    ("touch", &[TOUCH_SELECTOR], "A phone: the touch interface (`docs/TOUCH.md`), where every control grows to a fingertip's target and the words step up the type scale."),
    ("tablet", &[TOUCH_SELECTOR, TABLET_SELECTOR], "A tablet: the touch interface with a tablet's targets (at least 40 instead of 44) and its wider rail."),
];

/// Custom properties the page sets at run time (the UI scale preference). Expressions that read them become functions
/// of them; their declared value in the CSS is only the default.
const RUNTIME_INPUTS: &[&str] = &["--ui-scale"];

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Color([u8; 3], f32),
    Shadows(Vec<Shadow>),
    Px(f64),
    Em(f64),
    Ms(f64),
    Number(f64),
    Bezier([f64; 4]),
    Text(String),
    Type { weight: f64, size: f64, line_height: f64, family: String },
    /// A length expression over run-time properties: the Rust expression and its parameters (CSS property names).
    Function { params: Vec<String>, body: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub inset: bool,
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: ([u8; 3], f32),
}

/// The classified tokens of the file.
#[derive(Debug, Default)]
pub struct Tokens {
    /// Theme-independent colours, in source order.
    pub primitives: Vec<(String, Value)>,
    /// Theme-independent lengths, numbers, times, easings, families and type roles, in source order.
    pub scale: Vec<(String, Value)>,
    /// The themed names, in source order, with their light and dark values.
    pub themed: Vec<(String, Value, Value)>,
    /// Rules this reader does not follow, by selector, with how many custom properties each declares.
    pub unfollowed: Vec<(String, usize)>,
    /// The touch variants, in [`VARIANTS`] order.
    pub variants: Vec<Variant>,
}

/// A touch variant of the scale.
#[derive(Debug)]
pub struct Variant {
    pub name: &'static str,
    pub selectors: &'static [&'static str],
    pub doc: &'static str,
    /// The scale tokens whose value differs from the base cascade here, and those only its rules declare, in source order.
    pub values: Vec<(String, Value)>,
    /// What the platform gives at run time instead of a constant: the property and the environment value
    /// (`--safe-top`, `safe-area-inset-top`).
    pub platform: Vec<(String, String)>,
}

impl Variant {
    /// Every scale token's value here: the base scale with this variant's values in their place, then its own tokens.
    pub fn whole_scale(&self, base: &[(String, Value)]) -> Vec<(String, Value)> {
        let mut out: Vec<(String, Value)> = base.iter().map(|(name, value)| (name.clone(), self.values.iter().find(|(own, _)| own == name).map_or_else(|| value.clone(), |(_, own)| own.clone()))).collect();
        out.extend(self.values.iter().filter(|(name, _)| !base.iter().any(|(seen, _)| seen == name)).cloned());
        out
    }
}

pub fn parse(source: &str) -> Result<Tokens, String> {
    let rules = css::token_rules(source)?;
    let mut base: HashMap<String, String> = HashMap::new();
    let mut dark: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut themed_names: Vec<String> = Vec::new();
    let mut unfollowed: Vec<(String, usize)> = Vec::new();
    let mut variant_rules: Vec<(&str, Vec<(String, String)>)> = Vec::new();
    for rule in &rules {
        if let [selector] = rule.selectors.as_slice() {
            if let Some(known) = [TOUCH_SELECTOR, TABLET_SELECTOR].into_iter().find(|known| selector == known) {
                variant_rules.push((known, rule.properties.clone()));
                continue;
            }
        }
        let Some(target) = target_of(rule) else {
            let selector = rule.selectors.join(", ");
            match unfollowed.iter_mut().find(|(seen, _)| *seen == selector) {
                Some((_, count)) => *count += rule.properties.len(),
                None => unfollowed.push((selector, rule.properties.len())),
            }
            continue;
        };
        for (name, value) in &rule.properties {
            if !order.contains(name) {
                order.push(name.clone());
            }
            if target.themed && !themed_names.contains(name) {
                themed_names.push(name.clone());
            }
            match target.layer {
                Layer::Base => base.insert(name.clone(), value.clone()),
                Layer::Dark => dark.insert(name.clone(), value.clone()),
            };
        }
    }
    let mut dark_env = base.clone();
    dark_env.extend(dark);
    let mut tokens = Tokens { unfollowed, ..Tokens::default() };
    for name in &order {
        let is_themed = themed_names.contains(name);
        let light = classify(name, &base)?;
        if is_themed {
            let dark = classify(name, &dark_env)?;
            match (light, dark) {
                (Some(light), Some(dark)) => {
                    if !matches!((&light, &dark), (Value::Color(..), Value::Color(..)) | (Value::Shadows(_), Value::Shadows(_))) {
                        return Err(format!("{name} is themed but is not a colour or a shadow in both themes"));
                    }
                    tokens.themed.push((name.clone(), light, dark));
                }
                (None, None) => {}
                _ => return Err(format!("{name} can be read in only one theme")),
            }
        } else if let Some(value) = light {
            if matches!(value, Value::Color(..)) {
                tokens.primitives.push((name.clone(), value));
            } else {
                tokens.scale.push((name.clone(), value));
            }
        }
    }
    for (variant_name, selectors, doc) in VARIANTS {
        let mut env = base.clone();
        let mut own: Vec<String> = Vec::new();
        for selector in *selectors {
            for (_, properties) in variant_rules.iter().filter(|(rule, _)| rule == selector) {
                for (name, value) in properties {
                    if themed_names.contains(name) || tokens.primitives.iter().any(|(colour, _)| colour == name) {
                        return Err(format!("{name}: {selector} changes a colour; the touch variants carry scales only (teach crates/xtask/src/tokens.rs)"));
                    }
                    env.insert(name.clone(), value.clone());
                    if !order.contains(name) && !own.contains(name) {
                        own.push(name.clone());
                    }
                }
            }
        }
        let mut variant = Variant { name: variant_name, selectors, doc, values: Vec::new(), platform: Vec::new() };
        for name in order.iter().chain(own.iter()) {
            if themed_names.contains(name) {
                continue;
            }
            if let Some(platform) = env.get(name).and_then(|raw| platform_value(raw)) {
                variant.platform.push((name.clone(), platform));
                continue;
            }
            let here = classify(name, &env)?;
            if here.as_ref().is_some_and(|value| matches!(value, Value::Color(..))) {
                continue;
            }
            if here != classify(name, &base)? {
                if let Some(value) = here {
                    variant.values.push((name.clone(), value));
                }
            }
        }
        tokens.variants.push(variant);
    }
    Ok(tokens)
}

/// The environment value a declaration reads from the platform (`env(safe-area-inset-top, 0px)` is
/// `safe-area-inset-top`); its fallback is what the platform gives when it has nothing to say.
fn platform_value(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix("env(")?.strip_suffix(')')?;
    Some(inner.split(',').next()?.trim().to_string())
}

#[derive(PartialEq)]
enum Layer {
    Base,
    Dark,
}

struct Target {
    layer: Layer,
    themed: bool,
}

/// Which cascade layer a rule feeds, or nothing for rules this reader does not follow (compact chrome). The touch
/// variants' rules never reach here: [`parse`] takes them first.
fn target_of(rule: &Rule) -> Option<Target> {
    let has = |wanted: &str| rule.selectors.iter().any(|selector| selector == wanted);
    if has(DARK_SELECTOR) {
        Some(Target { layer: Layer::Dark, themed: true })
    } else if has(":root") {
        Some(Target { layer: Layer::Base, themed: has(LIGHT_SELECTOR) })
    } else {
        None
    }
}

/// The value of `name` in `env`, or None when `env` does not declare it. A declaration the generator cannot turn into
/// a value is an error: see the module documentation.
fn classify(name: &str, env: &HashMap<String, String>) -> Result<Option<Value>, String> {
    let Some(raw) = env.get(name) else { return Ok(None) };
    let unsupported = |reason: String| format!("{name}: {reason} (declared as {raw:?}); teach crates/xtask/src/tokens.rs to generate it, or declare it in a rule the generator does not follow");
    if expr::is_expression(raw) {
        let kept = css::resolve_keeping(raw, env, RUNTIME_INPUTS).map_err(unsupported)?;
        let parsed = expr::parse(&kept).map_err(unsupported)?;
        if let Some(unknown) = parsed.params.iter().find(|param| !RUNTIME_INPUTS.contains(&param.as_str())) {
            return Err(unsupported(format!("reads {unknown}, which is neither declared nor a run-time input")));
        }
        if let Some(constant) = parsed.constant() {
            return Ok(Some(Value::Px(f64::from(constant))));
        }
        return Ok(Some(Value::Function { params: parsed.params.clone(), body: parsed.rust() }));
    }
    let resolved = css::resolve(raw, env).map_err(unsupported)?;
    value_of(name, &resolved).map(Some).map_err(|reason| unsupported(format!("{reason}: {resolved}")))
}

fn value_of(name: &str, text: &str) -> Result<Value, String> {
    if name.starts_with("--elevation") || name.starts_with("--shadow") || name == "--primary-shadow" {
        return shadows(text).map(Value::Shadows);
    }
    if name.starts_with("--type-") {
        return type_role(text);
    }
    if name.starts_with("--font-") {
        return Ok(Value::Text(text.to_string()));
    }
    if text.starts_with('#') || text.starts_with("rgb") || text == "transparent" {
        return color(text).map(|(rgb, alpha)| Value::Color(rgb, alpha));
    }
    if let Some(args) = text.strip_prefix("cubic-bezier(").and_then(|rest| rest.strip_suffix(')')) {
        let numbers: Vec<f64> = args.split(',').map(|part| part.trim().parse::<f64>().map_err(|_| "easing".to_string())).collect::<Result<_, _>>()?;
        return <[f64; 4]>::try_from(numbers).map(Value::Bezier).map_err(|_| "easing needs four numbers".to_string());
    }
    if let Some(number) = text.strip_suffix("px").and_then(|n| n.parse::<f64>().ok()) {
        return Ok(Value::Px(number));
    }
    if let Some(number) = text.strip_suffix("ms").and_then(|n| n.parse::<f64>().ok()) {
        return Ok(Value::Ms(number));
    }
    if let Some(number) = text.strip_suffix("em").and_then(|n| n.parse::<f64>().ok()) {
        return Ok(Value::Em(number));
    }
    if let Ok(number) = text.parse::<f64>() {
        return Ok(Value::Number(number));
    }
    Err("not a constant".to_string())
}

fn hex_pair(text: &str) -> Result<u8, String> {
    u8::from_str_radix(text, 16).map_err(|_| format!("bad hex {text:?}"))
}

/// A CSS colour as computed: its red, green and blue bytes and its alpha as a fraction.
pub fn color(text: &str) -> Result<([u8; 3], f32), String> {
    if text == "transparent" {
        return Ok(([0, 0, 0], 0.0));
    }
    if let Some(hex) = text.strip_prefix('#') {
        let digits: Vec<String> = match hex.len() {
            3 | 4 => hex.chars().map(|c| format!("{c}{c}")).collect(),
            6 | 8 => hex.as_bytes().chunks(2).map(|pair| String::from_utf8_lossy(pair).into_owned()).collect(),
            _ => return Err(format!("bad hex colour {text:?}")),
        };
        let channel = |index: usize| hex_pair(&digits[index]);
        let alpha = if digits.len() == 4 { f32::from(channel(3)?) / 255.0 } else { 1.0 };
        return Ok(([channel(0)?, channel(1)?, channel(2)?], alpha));
    }
    let args = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
        .ok_or_else(|| format!("unsupported colour {text:?}"))?;
    let parts: Vec<&str> = args.split([',', ' ', '/']).map(str::trim).filter(|part| !part.is_empty()).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return Err(format!("unsupported colour {text:?}"));
    }
    let byte = |part: &str| part.parse::<f64>().map(|v| v.round().clamp(0.0, 255.0) as u8).map_err(|_| format!("bad colour {text:?}"));
    let alpha = match parts.get(3) {
        Some(alpha) => match alpha.strip_suffix('%') {
            Some(percent) => percent.parse::<f32>().map(|p| p / 100.0),
            None => alpha.parse::<f32>(),
        }
        .map_err(|_| format!("bad alpha in {text:?}"))?,
        None => 1.0,
    };
    Ok(([byte(parts[0])?, byte(parts[1])?, byte(parts[2])?], alpha))
}

fn length(text: &str) -> Result<f64, String> {
    let number = text.strip_suffix("px").unwrap_or(text);
    number.parse::<f64>().map_err(|_| format!("bad length {text:?}"))
}

/// `none`, or comma-separated `[inset] x y [blur [spread]] colour` shadows.
fn shadows(text: &str) -> Result<Vec<Shadow>, String> {
    if text == "none" {
        return Ok(Vec::new());
    }
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (index, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
        .into_iter()
        .map(|part| {
            let part = part.trim();
            let (inset, part) = match part.strip_prefix("inset") {
                Some(rest) => (true, rest.trim()),
                None => (false, part),
            };
            let color_start = part.find("rgb").or_else(|| part.find('#')).ok_or_else(|| format!("no colour in shadow {part:?}"))?;
            let numbers: Vec<f64> = part[..color_start].split_whitespace().map(length).collect::<Result<_, _>>()?;
            if !(2..=4).contains(&numbers.len()) {
                return Err(format!("a shadow needs two to four lengths: {part:?}"));
            }
            Ok(Shadow {
                inset,
                x: numbers[0],
                y: numbers[1],
                blur: numbers.get(2).copied().unwrap_or(0.0),
                spread: numbers.get(3).copied().unwrap_or(0.0),
                color: color(part[color_start..].trim())?,
            })
        })
        .collect()
}

/// `weight size/line-height family`, with the line height in pixels or as a multiple of the size.
fn type_role(text: &str) -> Result<Value, String> {
    let mut words = text.splitn(3, ' ');
    let (weight, size_leading, family) = (words.next(), words.next(), words.next());
    let (Some(weight), Some(size_leading), Some(family)) = (weight, size_leading, family) else { return Err("not a type role".into()) };
    let (size, leading) = size_leading.split_once('/').ok_or("not a type role")?;
    let size = length(size)?;
    let line_height = if leading.ends_with("px") { length(leading)? } else { leading.parse::<f64>().map_err(|_| "bad line height".to_string())? * size };
    Ok(Value::Type { weight: weight.parse::<f64>().map_err(|_| "bad weight".to_string())?, size, line_height, family: family.to_string() })
}

// ---- Rust output ----

fn float(value: f64) -> String {
    format!("{:?}", value as f32)
}

fn rgba((rgb, alpha): ([u8; 3], f32)) -> String {
    format!("Rgba::new({}, {}, {}, {:?})", rgb[0], rgb[1], rgb[2], alpha)
}

fn shadow_list(shadows: &[Shadow]) -> String {
    if shadows.is_empty() {
        return "&[]".to_string();
    }
    let items: Vec<String> = shadows
        .iter()
        .map(|s| format!("BoxShadow {{ inset: {}, x: {}, y: {}, blur: {}, spread: {}, color: {} }}", s.inset, float(s.x), float(s.y), float(s.blur), float(s.spread), rgba(s.color)))
        .collect();
    format!("&[{}]", items.join(", "))
}

fn constant_name(css_name: &str) -> String {
    css_name.trim_start_matches("--").replace('-', "_").to_uppercase()
}

fn field_name(css_name: &str) -> String {
    css_name.trim_start_matches("--").replace('-', "_")
}

/// The scale constant for a value: its Rust type and expression.
fn scale_constant(name: &str, value: &Value) -> Option<(String, String, String)> {
    let base = constant_name(name);
    Some(match value {
        Value::Px(v) => (base, "f32".into(), float(*v)),
        Value::Em(v) => (format!("{base}_EM"), "f32".into(), float(*v)),
        Value::Ms(v) => (format!("{base}_MS"), "f32".into(), float(*v)),
        Value::Number(v) => (base, "f32".into(), float(*v)),
        Value::Bezier(b) => (base, "[f32; 4]".into(), format!("[{}, {}, {}, {}]", float(b[0]), float(b[1]), float(b[2]), float(b[3]))),
        Value::Text(t) => (base, "&str".into(), format!("r#\"{t}\"#")),
        Value::Type { weight, size, line_height, family } => (base, "TypeRole".into(), format!("TypeRole {{ weight: {}, size: {}, line_height: {}, family: r#\"{family}\"# }}", float(*weight), float(*size), float(*line_height))),
        Value::Function { .. } | Value::Color(..) | Value::Shadows(_) => return None,
    })
}

/// The constants and functions of a scale module, four spaces in.
fn scale_items(out: &mut String, values: &[(String, Value)]) {
    for (name, value) in values {
        if let Value::Function { params, body } = value {
            let arguments: Vec<String> = params.iter().map(|param| format!("{}: f32", expr::parameter(param))).collect();
            let reads: Vec<String> = params.iter().map(|param| format!("`{param}` as `{}`", expr::parameter(param))).collect();
            let _ = writeln!(
                out,
                "    /// `{name}`, a length that depends on {} (set at run time; the CSS declares only a default).\n    #[allow(unused_parens)]\n    pub fn {}({}) -> f32 {{\n        {body}\n    }}",
                reads.join(" and "),
                field_name(name),
                arguments.join(", ")
            );
        } else if let Some((constant, ty, expression)) = scale_constant(name, value) {
            let _ = writeln!(out, "    /// `{name}`\n    pub const {constant}: {ty} = {expression};");
        }
    }
}

pub fn generate(source: &str) -> Result<String, String> {
    let tokens = parse(source)?;
    let mut out = String::new();
    out.push_str("// @generated by `cargo xtask design generate` from src/styles/tokens.css. Do not edit: change the CSS and regenerate.\n");
    out.push_str("// `cargo xtask design check` fails when this file is stale.\n//\n");
    out.push_str("// Rules this file does not follow, with how many custom properties each declares (the desktop window's own chrome):\n");
    for (selector, count) in &tokens.unfollowed {
        let _ = writeln!(out, "//   {selector}: {count}");
    }
    out.push_str("\nuse crate::{BoxShadow, Rgba, TypeRole};\n");

    out.push_str("\n/// The brand palette and the fixed colours: the same in both themes.\n#[allow(missing_docs)]\npub mod primitives {\n    use super::Rgba;\n");
    for (name, value) in &tokens.primitives {
        if let Value::Color(rgb, alpha) = value {
            let _ = writeln!(out, "    /// `{name}`\n    pub const {}: Rgba = {};", constant_name(name), rgba((*rgb, *alpha)));
        }
    }
    out.push_str("}\n");

    out.push_str("\n/// The scales: type, space, radius, controls, motion. The same in both themes.\n#[allow(missing_docs)]\npub mod scale {\n    #[allow(unused_imports)]\n    use super::TypeRole;\n");
    scale_items(&mut out, &tokens.scale);
    out.push_str("}\n");
    for variant in &tokens.variants {
        let selector = variant.selectors.last().copied().unwrap_or_default();
        let _ = writeln!(
            out,
            "\n/// {}\n///\n/// The tokens whose value differs from [`scale`] under `{selector}`, and those only it declares; every other token is\n/// [`scale`]'s.\n#[allow(missing_docs)]\npub mod {} {{\n    #[allow(unused_imports)]\n    use super::TypeRole;",
            variant.doc, variant.name
        );
        scale_items(&mut out, &variant.values);
        out.push_str("    /// What the platform gives at run time instead of a constant: the custom property and the environment value it reads\n    /// (`env()`; on Android the window's insets).\n    pub const FROM_PLATFORM: &[(&str, &str)] = &[");
        let platform: Vec<String> = variant.platform.iter().map(|(name, value)| format!("({name:?}, {value:?})")).collect();
        out.push_str(&platform.join(", "));
        out.push_str("];\n}\n");
    }

    out.push_str("\n/// The semantic roles of one theme. Field names are the CSS custom properties without `--` and with `_` for `-`.\n#[derive(Clone, Copy, Debug, PartialEq)]\n#[allow(missing_docs)]\npub struct Palette {\n");
    for (name, light, _) in &tokens.themed {
        let ty = if matches!(light, Value::Color(..)) { "Rgba" } else { "&'static [BoxShadow]" };
        let _ = writeln!(out, "    /// `{name}`\n    pub {}: {ty},", field_name(name));
    }
    out.push_str("}\n");
    for (constant, doc, pick_dark) in [("LIGHT", "The light theme: the brand default.", false), ("DARK", "The dark theme.", true)] {
        let _ = writeln!(out, "\n/// {doc}\npub const {constant}: Palette = Palette {{");
        for (name, light, dark) in &tokens.themed {
            let value = if pick_dark { dark } else { light };
            let expression = match value {
                Value::Color(rgb, alpha) => rgba((*rgb, *alpha)),
                Value::Shadows(list) => shadow_list(list),
                _ => unreachable!("themed tokens are colours or shadows"),
            };
            let _ = writeln!(out, "    {}: {expression},", field_name(name));
        }
        out.push_str("};\n");
    }
    Ok(out)
}

// ---- Kotlin output ----

/// The Kotlin file's path from the repository root (the Android library's generated sources).
pub const KOTLIN_FILE: &str = "android/styk/src/main/kotlin/com/stykanimate/engine/generated/DesignTokens.kt";

/// A CSS name as a Kotlin property: `--surface-field` is `surfaceField`, `--control-2xl` is `control2xl`.
fn kotlin_name(css_name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in css_name.trim_start_matches("--").chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    if ["in", "is", "as", "do", "if", "fun", "val", "var", "for", "try", "when", "null", "true", "false", "this", "super", "class", "object", "package", "return", "throw", "while", "break", "continue", "typealias", "interface", "typeof"].contains(&out.as_str()) {
        format!("`{out}`")
    } else {
        out
    }
}

/// `0xAARRGGBBL`: the alpha rounded to a byte, as CSS serializes it.
fn argb((rgb, alpha): ([u8; 3], f32)) -> String {
    format!("0x{:02X}{:02X}{:02X}{:02X}L", (alpha * 255.0).round().clamp(0.0, 255.0) as u8, rgb[0], rgb[1], rgb[2])
}

fn kotlin_float(value: f64) -> String {
    format!("{}f", float(value))
}

fn kotlin_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$"))
}

/// The first family of a CSS stack, unquoted: the bundled face a phone uses (`"Inter Tight", "Inter", …` is `Inter Tight`).
fn first_family(stack: &str) -> String {
    stack.split(',').next().unwrap_or(stack).trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// One line of a Kotlin array: the value and the custom property it holds.
fn entry(value: &str, css_name: &str) -> String {
    format!("            {value}, // {css_name}\n")
}

fn kotlin_shadows(shadows: &[Shadow]) -> String {
    let items: Vec<String> = shadows
        .iter()
        .map(|s| format!("Shadow({}, {}, {}, {}, {}, {})", s.inset, kotlin_float(s.x), kotlin_float(s.y), kotlin_float(s.blur), kotlin_float(s.spread), argb(s.color)))
        .collect();
    format!("listOf({})", items.join(", "))
}

/// `generated/DesignTokens.kt`: the tokens as plain Kotlin values for the Android library (no toolkit: colours are ARGB
/// `Long`s, lengths `Float`s in logical pixels), with a phone's and a tablet's whole scale.
pub fn kotlin(source: &str) -> Result<String, String> {
    let tokens = parse(source)?;
    let mut out = String::new();
    out.push_str("// Generated by `cargo xtask design generate` from src/styles/tokens.css: do not edit. `cargo xtask design check` fails when it is stale.\n");
    out.push_str("package com.stykanimate.engine.generated\n\n");
    out.push_str("/**\n * The desktop app's design tokens (`src/styles/tokens.css`, `styk-design`'s), for the Android interface: the palette, both\n");
    out.push_str(" * themes' semantic roles and the scales a phone ([PHONE], the CSS's `:root[data-input=\"touch\"]`) and a tablet ([TABLET],\n");
    out.push_str(" * `[data-form=\"tablet\"]` after it) use. Each value's comment names its CSS custom property; a property's Kotlin name is\n");
    out.push_str(" * its CSS name in camel case (`--surface-field` is `surfaceField`).\n *\n");
    out.push_str(" * A colour is `0xAARRGGBB` as a `Long` (Compose: `Color(value)`; a view: `value.toInt()`), its alpha rounded to a byte\n");
    out.push_str(" * as CSS serializes it. A length is a `Float` in logical pixels (dp; type sizes in sp if the interface follows the\n");
    out.push_str(" * system's font scale); a name ending in `Ms` is milliseconds, in `Em` a fraction of the font size. What the platform\n");
    out.push_str(" * gives at run time (the safe areas: the window's insets) is listed in [FROM_PLATFORM], never a constant.\n */\n");
    out.push_str("object DesignTokens {\n");

    out.push_str("    /** The brand palette and the fixed colours: the same in both themes. */\n    object Primitives {\n");
    for (name, value) in &tokens.primitives {
        if let Value::Color(rgb, alpha) = value {
            let _ = writeln!(out, "        /** `{name}` */\n        const val {}: Long = {}", constant_name(name), argb((*rgb, *alpha)));
        }
    }
    out.push_str("    }\n\n");

    out.push_str("    /** One entry of a CSS `box-shadow` list: offsets, blur and spread in logical pixels. */\n");
    out.push_str("    class Shadow(@JvmField val inset: Boolean, @JvmField val x: Float, @JvmField val y: Float, @JvmField val blur: Float, @JvmField val spread: Float, @JvmField val color: Long)\n\n");
    out.push_str("    /** A type role (`--type-*`): weight, size and line height in logical pixels, and the bundled family (`Inter` or `Inter Tight`). */\n");
    out.push_str("    class TypeRole(@JvmField val weight: Int, @JvmField val size: Float, @JvmField val lineHeight: Float, @JvmField val family: String)\n\n");
    out.push_str("    /** A `cubic-bezier(x1, y1, x2, y2)` easing. */\n");
    out.push_str("    class Easing(@JvmField val x1: Float, @JvmField val y1: Float, @JvmField val x2: Float, @JvmField val y2: Float)\n\n");

    out.push_str("    /** The semantic roles of one theme ([LIGHT], [DARK]). */\n");
    out.push_str("    class Palette internal constructor(private val colors: LongArray, private val shadows: Array<List<Shadow>>) {\n");
    let (mut colour_index, mut shadow_index) = (0usize, 0usize);
    for (name, light, _) in &tokens.themed {
        if matches!(light, Value::Color(..)) {
            let _ = writeln!(out, "        /** `{name}` */\n        val {}: Long get() = colors[{colour_index}]", kotlin_name(name));
            colour_index += 1;
        } else {
            let _ = writeln!(out, "        /** `{name}` */\n        val {}: List<Shadow> get() = shadows[{shadow_index}]", kotlin_name(name));
            shadow_index += 1;
        }
    }
    out.push_str("    }\n");
    for (constant, doc, pick_dark) in [("LIGHT", "The light theme: the brand default.", false), ("DARK", "The dark theme.", true)] {
        let (mut colours, mut shadows) = (Vec::new(), Vec::new());
        for (name, light, dark) in &tokens.themed {
            match if pick_dark { dark } else { light } {
                Value::Color(rgb, alpha) => colours.push(entry(&argb((*rgb, *alpha)), name)),
                Value::Shadows(list) => shadows.push(entry(&kotlin_shadows(list), name)),
                _ => unreachable!("themed tokens are colours or shadows"),
            }
        }
        let _ = writeln!(out, "\n    /** {doc} */\n    @JvmField\n    val {constant}: Palette = Palette(\n        longArrayOf(\n{}        ),\n        arrayOf(\n{}        ),\n    )", colours.concat(), shadows.concat());
    }

    // The scale: one class whose fields read four arrays by kind, so it never meets the JVM's limit on parameters.
    let phone = tokens.variants.iter().find(|variant| variant.name == "touch").ok_or("no touch variant")?;
    let shape = phone.whole_scale(&tokens.scale);
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    let mut counts = [0usize; 4];
    out.push_str("\n    /** A form factor's scale ([PHONE], [TABLET]): type, space, radius, controls, motion and the shell's geometry. */\n");
    out.push_str("    class Scale internal constructor(private val numbers: FloatArray, private val roles: Array<TypeRole>, private val easings: Array<Easing>, private val texts: Array<String>) {\n");
    for (name, value) in &shape {
        let (kind, ty, suffix) = match value {
            Value::Px(_) | Value::Number(_) => (0, "Float", ""),
            Value::Ms(_) => (0, "Float", "Ms"),
            Value::Em(_) => (0, "Float", "Em"),
            Value::Type { .. } => (1, "TypeRole", ""),
            Value::Bezier(_) => (2, "Easing", ""),
            Value::Text(_) => (3, "String", ""),
            Value::Function { .. } => return Err(format!("{name}: a phone's value depends on a run-time input; give the touch rule a constant for it")),
            Value::Color(..) | Value::Shadows(_) => unreachable!("the scale holds no colours"),
        };
        let array = ["numbers", "roles", "easings", "texts"][kind];
        let property = kotlin_name(name);
        let property = if suffix.is_empty() { property } else { format!("{}{suffix}", property.trim_matches('`')) };
        let _ = writeln!(out, "        /** `{name}` */\n        val {property}: {ty} get() = {array}[{}]", counts[kind]);
        kinds.push((name, kind));
        counts[kind] += 1;
    }
    out.push_str("    }\n");
    for variant in &tokens.variants {
        let whole = variant.whole_scale(&tokens.scale);
        let (mut numbers, mut roles, mut easings, mut texts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for ((name, value), (shape_name, _)) in whole.iter().zip(&kinds) {
            if name != shape_name {
                return Err(format!("{name}: the variants do not declare the same tokens (teach crates/xtask/src/tokens.rs)"));
            }
            match value {
                Value::Px(v) | Value::Number(v) | Value::Ms(v) | Value::Em(v) => numbers.push(entry(&kotlin_float(*v), name)),
                Value::Type { weight, size, line_height, family } => {
                    if weight.fract() != 0.0 {
                        return Err(format!("{name}: weight {weight} is not a whole number"));
                    }
                    roles.push(entry(&format!("TypeRole({}, {}, {}, {})", *weight as i64, kotlin_float(*size), kotlin_float(*line_height), kotlin_string(&first_family(family))), name));
                }
                Value::Bezier(b) => easings.push(entry(&format!("Easing({}, {}, {}, {})", kotlin_float(b[0]), kotlin_float(b[1]), kotlin_float(b[2]), kotlin_float(b[3])), name)),
                Value::Text(t) => texts.push(entry(&kotlin_string(t), name)),
                Value::Function { .. } => return Err(format!("{name}: a {} value depends on a run-time input; give the rule a constant for it", variant.name)),
                Value::Color(..) | Value::Shadows(_) => unreachable!("the scale holds no colours"),
            }
        }
        if whole.len() != kinds.len() {
            return Err("the variants do not declare the same tokens (teach crates/xtask/src/tokens.rs)".into());
        }
        let constant = if variant.name == "touch" { "PHONE" } else { "TABLET" };
        let _ = writeln!(
            out,
            "\n    /** {} */\n    @JvmField\n    val {constant}: Scale = Scale(\n        floatArrayOf(\n{}        ),\n        arrayOf(\n{}        ),\n        arrayOf(\n{}        ),\n        arrayOf(\n{}        ),\n    )",
            variant.doc,
            numbers.concat(),
            roles.concat(),
            easings.concat(),
            texts.concat()
        );
    }
    let platform: Vec<String> = phone.platform.iter().map(|(name, value)| format!("{} to {}", kotlin_string(name), kotlin_string(value))).collect();
    let _ = writeln!(
        out,
        "\n    /** What the platform gives at run time instead of a constant, on a phone and a tablet: the custom property and the\n     * environment value it reads (`env()`), which on Android are the window's insets (`WindowInsets`). */\n    @JvmField\n    val FROM_PLATFORM: Map<String, String> = mapOf({})\n}}",
        platform.join(", ")
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSS: &str = r#"
@layer tokens {
  :root { --paper: #ffffff; --ink: #0c0d12; --space-2: 8px; --text-13: 13px; --leading-13: 20px; --weight-medium: 500;
          --font-ui: "Inter", sans-serif; --tracking-caps: 0.04em; --dur-fast: 100ms; --ease-out: cubic-bezier(0.16, 1, 0.3, 1);
          --type-ui: var(--weight-medium) var(--text-13)/var(--leading-13) var(--font-ui);
          --topbar-h: max(52px, calc(44px / var(--ui-scale))); --fixed: #0a0b0f; }
  :root, :root[data-theme="light"] { --surface: var(--paper); --text-1: var(--ink); --ring: rgba(12, 13, 18, 0.36);
          --elevation-1: 0 0 0 1px rgba(12, 13, 18, 0.06), 0 1px 2px rgba(12, 13, 18, 0.04); --keep: var(--paper); }
  :root[data-theme="dark"] { --surface: #15161c; --ring: rgba(255, 255, 255, 0.5);
          --elevation-1: 0 0 0 1px rgba(255, 255, 255, 0.06), inset 0 1px 0 rgba(255, 255, 255, 0.025); }
  :root[data-chrome="compact"] { --topbar-h: 44px; }
  :root[data-input="touch"] { --space-2: 12px; --text-13: 14px; --topbar-h: 52px; --touch-target: 44px;
          --wing-w: calc(var(--space-2) * 2 + 4px); --safe-top: env(safe-area-inset-top, 0px); }
  :root[data-input="touch"][data-form="tablet"] { --touch-target: 40px; }
}"#;

    #[test]
    fn colours_are_computed_the_way_css_computes_them() {
        assert_eq!(color("#0c0d12").unwrap(), ([12, 13, 18], 1.0));
        assert_eq!(color("#fff").unwrap(), ([255, 255, 255], 1.0));
        assert_eq!(color("#00000080").unwrap().1, 128.0 / 255.0);
        assert_eq!(color("rgba(13, 153, 255, 0.22)").unwrap(), ([13, 153, 255], 0.22));
        assert_eq!(color("rgb(1 2 3 / 50%)").unwrap(), ([1, 2, 3], 0.5));
        assert_eq!(color("transparent").unwrap(), ([0, 0, 0], 0.0));
        assert!(color("Canvas").is_err());
    }

    #[test]
    fn the_cascade_gives_each_theme_its_values() {
        let tokens = parse(CSS).unwrap();
        let surface = tokens.themed.iter().find(|(name, ..)| name == "--surface").unwrap();
        assert_eq!(surface.1, Value::Color([255, 255, 255], 1.0));
        assert_eq!(surface.2, Value::Color([0x15, 0x16, 0x1c], 1.0));
        // Not overridden in dark: dark keeps the light rule's value.
        let keep = tokens.themed.iter().find(|(name, ..)| name == "--keep").unwrap();
        assert_eq!(keep.1, keep.2);
        // Overridden shadows are read, and `inset` is kept.
        let Value::Shadows(dark) = &tokens.themed.iter().find(|(name, ..)| name == "--elevation-1").unwrap().2 else { panic!() };
        assert_eq!(dark.len(), 2);
        assert!(dark[1].inset);
        assert_eq!(dark[0].spread, 1.0);
    }

    #[test]
    fn primitives_and_scales_are_theme_independent_and_compact_chrome_is_not_followed() {
        let tokens = parse(CSS).unwrap();
        assert!(tokens.primitives.iter().any(|(name, _)| name == "--paper"));
        assert!(tokens.primitives.iter().any(|(name, _)| name == "--fixed"));
        let space = tokens.scale.iter().find(|(name, _)| name == "--space-2").unwrap();
        assert_eq!(space.1, Value::Px(8.0));
        let role = tokens.scale.iter().find(|(name, _)| name == "--type-ui").unwrap();
        assert_eq!(role.1, Value::Type { weight: 500.0, size: 13.0, line_height: 20.0, family: "\"Inter\", sans-serif".into() });
        assert_eq!(tokens.unfollowed, [(":root[data-chrome=\"compact\"]".to_string(), 1)]);
    }

    #[test]
    fn a_length_expression_becomes_a_function_of_the_runtime_input() {
        let tokens = parse(CSS).unwrap();
        let topbar = tokens.scale.iter().find(|(name, _)| name == "--topbar-h").unwrap();
        assert_eq!(topbar.1, Value::Function { params: vec!["--ui-scale".into()], body: "(52.0_f32).max((44.0_f32 / ui_scale))".into() });
        let rust = generate(CSS).unwrap();
        assert!(rust.contains("#[allow(unused_parens)]\n    pub fn topbar_h(ui_scale: f32) -> f32 {\n        (52.0_f32).max((44.0_f32 / ui_scale))\n    }"), "{rust}");
    }

    #[test]
    fn a_declaration_the_generator_cannot_read_is_an_error_not_a_skip() {
        for (declaration, wanted) in [
            ("--inset: env(safe-area-inset-top, 0px)", "--inset"),
            ("--wide: calc(100% - 4px)", "--wide"),
            ("--reads: max(1px, var(--nowhere))", "is not defined"),
            ("--odd: some-new-function(1)", "--odd"),
        ] {
            let css = format!("@layer tokens {{ :root {{ {declaration}; }} }}");
            let error = parse(&css).unwrap_err();
            assert!(error.contains(wanted), "{declaration}: {error}");
        }
    }

    #[test]
    fn generated_rust_names_every_token_and_compiles_to_the_same_text_twice() {
        let first = generate(CSS).unwrap();
        assert_eq!(first, generate(CSS).unwrap());
        assert!(first.contains("pub const PAPER: Rgba = Rgba::new(255, 255, 255, 1.0);"));
        assert!(first.contains("pub const SPACE_2: f32 = 8.0;"));
        assert!(first.contains("pub const DUR_FAST_MS: f32 = 100.0;"));
        assert!(first.contains("pub const TRACKING_CAPS_EM: f32 = 0.04;"));
        assert!(first.contains("pub surface: Rgba,"));
        assert!(first.contains("pub elevation_1: &'static [BoxShadow],"));
        assert!(first.contains("surface: Rgba::new(21, 22, 28, 1.0),"));
    }

    #[test]
    fn a_themed_token_that_is_not_a_colour_or_shadow_is_an_error() {
        let css = "@layer tokens { :root, :root[data-theme=\"light\"] { --size: 4px; } :root[data-theme=\"dark\"] { --size: 5px; } }";
        assert!(parse(css).unwrap_err().contains("--size"));
    }

    fn value<'a>(values: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
        values.iter().find(|(own, _)| own == name).map(|(_, value)| value)
    }

    #[test]
    fn the_touch_rules_are_variants_computed_on_the_same_root_as_the_browser_does() {
        let tokens = parse(CSS).unwrap();
        let [touch, tablet] = tokens.variants.as_slice() else { panic!("two variants") };
        assert_eq!((touch.name, tablet.name), ("touch", "tablet"));
        assert_eq!(value(&touch.values, "--space-2"), Some(&Value::Px(12.0)));
        // The type role reads the touch rule's --text-13: a step up, as in the browser.
        let Some(Value::Type { size, line_height, .. }) = value(&touch.values, "--type-ui") else { panic!("--type-ui follows --text-13") };
        assert_eq!((*size, *line_height), (14.0, 20.0));
        // An expression of the run-time scale becomes the touch rule's constant; a constant expression is folded.
        assert_eq!(value(&touch.values, "--topbar-h"), Some(&Value::Px(52.0)));
        assert_eq!(value(&touch.values, "--wing-w"), Some(&Value::Px(28.0)));
        // Tokens the variant does not change are the base scale's, not repeated.
        assert_eq!(value(&touch.values, "--leading-13"), None);
        // The safe area is the platform's, never a constant.
        assert_eq!(touch.platform, [("--safe-top".to_string(), "safe-area-inset-top".to_string())]);
        // The tablet is the touch rule and its own after it.
        assert_eq!(value(&touch.values, "--touch-target"), Some(&Value::Px(44.0)));
        assert_eq!(value(&tablet.values, "--touch-target"), Some(&Value::Px(40.0)));
        assert_eq!(value(&tablet.values, "--space-2"), Some(&Value::Px(12.0)));
        let rust = generate(CSS).unwrap();
        assert!(rust.contains("pub mod touch {"), "{rust}");
        assert!(rust.contains("    /// `--touch-target`\n    pub const TOUCH_TARGET: f32 = 40.0;"), "{rust}");
        assert!(rust.contains("pub const FROM_PLATFORM: &[(&str, &str)] = &[(\"--safe-top\", \"safe-area-inset-top\")];"), "{rust}");
    }

    #[test]
    fn the_kotlin_form_carries_both_themes_and_a_phone_and_a_tablet_scale() {
        let kotlin = kotlin(CSS).unwrap();
        assert_eq!(kotlin, super::kotlin(CSS).unwrap());
        assert!(kotlin.starts_with("// Generated by `cargo xtask design generate`"));
        assert!(kotlin.contains("        /** `--paper` */\n        const val PAPER: Long = 0xFFFFFFFFL"), "{kotlin}");
        // Colours are ARGB with the alpha rounded to a byte: 0.36 × 255 = 91.8, 0x5C.
        assert!(kotlin.contains("        /** `--ring` */\n        val ring: Long get() = colors[2]"), "{kotlin}");
        assert!(kotlin.contains("0x5C0C0D12L"), "{kotlin}");
        assert!(kotlin.contains("0x80FFFFFFL"), "the dark ring, 0.5: {kotlin}");
        assert!(kotlin.contains("        val elevation1: List<Shadow> get() = shadows[0]"), "{kotlin}");
        assert!(kotlin.contains("Shadow(true, 0.0f, 1.0f, 0.0f, 0.0f, 0x06FFFFFFL)"), "{kotlin}");
        // The scale reads its arrays by kind; units stay in the name.
        assert!(kotlin.contains("        /** `--space-2` */\n        val space2: Float get() = numbers[0]"), "{kotlin}");
        assert!(kotlin.contains("val durFastMs: Float"), "{kotlin}");
        assert!(kotlin.contains("val trackingCapsEm: Float"), "{kotlin}");
        assert!(kotlin.contains("val typeUi: TypeRole get() = roles[0]"), "{kotlin}");
        assert!(kotlin.contains("TypeRole(500, 14.0f, 20.0f, \"Inter\")"), "the phone's role, its first family: {kotlin}");
        assert!(kotlin.contains("val easeOut: Easing get() = easings[0]"), "{kotlin}");
        assert!(kotlin.contains("val fontUi: String get() = texts[0]"), "{kotlin}");
        assert!(kotlin.contains("\"\\\"Inter\\\", sans-serif\""), "a family stack is escaped: {kotlin}");
        assert!(kotlin.contains("    val PHONE: Scale = Scale(\n        floatArrayOf(\n            12.0f, // --space-2\n"), "{kotlin}");
        assert!(kotlin.contains("            0x5C0C0D12L, // --ring\n"), "{kotlin}");
        assert!(kotlin.contains("    val TABLET: Scale = Scale("), "{kotlin}");
        assert!(kotlin.contains("val FROM_PLATFORM: Map<String, String> = mapOf(\"--safe-top\" to \"safe-area-inset-top\")"), "{kotlin}");
    }

    #[test]
    fn a_phone_value_that_needs_a_runtime_input_or_a_touch_colour_is_an_error() {
        let css = "@layer tokens { :root { --topbar-h: max(52px, calc(44px / var(--ui-scale))); } :root[data-input=\"touch\"] { --gap: 4px; } }";
        assert!(kotlin(css).unwrap_err().contains("--topbar-h"));
        let css = "@layer tokens { :root { --paper: #fff; } :root[data-input=\"touch\"] { --paper: #000; } }";
        assert!(parse(css).unwrap_err().contains("--paper"));
    }
}
