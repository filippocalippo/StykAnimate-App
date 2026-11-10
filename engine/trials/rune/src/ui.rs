//! The small things every part of the interface is built from: colours, type, icons and controls.

use crate::State;
use rune::color::srgb_decode;
use rune::{Color, El, Icon, TextStyle, el, icon, row, text};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use trial_shell::core::i18n::{Label, Msg};
use trial_shell::look::{Palette, Rgba};

pub fn c(color: Rgba) -> Color {
    Color { r: srgb_decode(f32::from(color.r) / 255.0), g: srgb_decode(f32::from(color.g) / 255.0), b: srgb_decode(f32::from(color.b) / 255.0), a: color.a }
}

pub fn rgb([r, g, b]: [u8; 3]) -> Color {
    c(Rgba::new(r, g, b, 1.0))
}

pub const BODY: TextStyle = TextStyle::new(12.5, 450.0);
pub const SMALL: TextStyle = TextStyle::new(11.0, 450.0);
pub const LABEL: TextStyle = TextStyle::new(12.5, 600.0);
pub const TITLE: TextStyle = TextStyle::new(13.0, 650.0);
pub const HEAD: TextStyle = TextStyle::new(15.0, 700.0);

/// An icon of the design system, kept for the life of the program as Rune's catalogue icons are.
pub fn glyph(name: &str) -> &'static Icon {
    static ICONS: OnceLock<Mutex<HashMap<String, &'static Icon>>> = OnceLock::new();
    let mut icons = ICONS.get_or_init(Default::default).lock().expect("the icon table");
    if let Some(icon) = icons.get(name) {
        return icon;
    }
    let body = trial_shell::icon_body(name).or_else(|| trial_shell::icon_body("circle")).unwrap_or_default();
    let icon: &'static Icon = Box::leak(Box::new(Icon { name: Box::leak(name.to_string().into_boxed_str()), view: 24.0, body: Box::leak(body.into_boxed_str()) }));
    icons.insert(name.to_string(), icon);
    icon
}

pub fn ic(name: &str, size: f32, color: Color) -> El {
    icon(glyph(name), size).color(color)
}

/// The words of a catalogue message, with the two layer names the catalogue leaves as keys.
pub fn msg(s: &State, message: &Msg) -> String {
    tidy(s.session.core().presentation().text(message))
}

pub fn label(s: &State, label: &Label) -> String {
    tidy(s.session.core().presentation().label(label))
}

fn tidy(text: String) -> String {
    match text.as_str() {
        "{value} camera" => "Camera".to_string(),
        "app.scene" => "Scene".to_string(),
        _ => text,
    }
}

/// A square button that is an icon. No motion: it answers on the frame of the press.
pub fn icon_button(key: impl Into<String>, name: &str, side: f32, glyph_size: f32, p: &Palette) -> El {
    el().key(key).size(side, side).radius(8.0).center().hover(c(p.surface_hover)).child(ic(name, glyph_size, c(p.text_2)))
}

/// A toggle that is an icon: filled while on.
pub fn icon_toggle(key: impl Into<String>, name: &str, on: bool, side: f32, p: &Palette) -> El {
    el().key(key)
        .size(side, side)
        .radius(8.0)
        .center()
        .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
        .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
        .child(ic(name, 16.0, if on { c(p.accent_text) } else { c(p.text_2) }))
}

/// A quiet pill with an icon and words, as the stage header's switches are.
pub fn chip(key: impl Into<String>, name: &str, words: &str, on: bool, p: &Palette) -> El {
    row().key(key)
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(14.0)
        .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
        .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
        .child(ic(name, 15.0, if on { c(p.accent_text) } else { c(p.text_2) }))
        .child(text(words).font(LABEL).color(if on { c(p.text_1) } else { c(p.text_2) }))
}

/// A row of choices where one is on. The thumb moves on the frame of the press.
pub fn segmented(key: &str, labels: &[String], chosen: usize, cell: f32, height: f32, dots: Option<&[Rgba]>, p: &Palette, pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    let inner = height - 6.0;
    let thumb = el().key(format!("{key}-thumb")).absolute(3.0 + cell * chosen as f32, 3.0).size(cell, inner).radius(inner / 2.0).fill(c(p.control_mode_thumb));
    let cells = labels.iter().enumerate().map(|(index, words)| {
        let ink = if index == chosen { c(p.on_control_mode_thumb) } else { c(p.text_2) };
        let pick = pick.clone();
        let mut one = row().key(format!("{key}-{index}")).size(cell, inner).center().gap(7.0).radius(inner / 2.0).on_press(move |s: &mut State| pick(s, index));
        if let Some(dots) = dots {
            one = one.child(el().size(7.0, 7.0).radius(3.5).fill(c(dots[index])));
        }
        one.child(text(words.clone()).font(LABEL).color(ink))
    });
    el().key(key).size(cell * labels.len() as f32 + 6.0, height).radius(height / 2.0).fill(c(p.control_soft)).child(thumb).child(row().absolute(3.0, 3.0).children(cells))
}

/// What every memoized subtree's words and colours depend on besides its own data: the theme and the language. Part of
/// the version of each `memo` that draws catalogue words or palette colours.
pub fn look_key(s: &State, p: &Palette) -> (usize, usize) {
    (std::ptr::from_ref(p) as usize, s.session.core().presentation().locale().as_ptr() as usize)
}
