//! The top band, placed item by item where the core's band layout puts it (`styk_core::shell::band`): the mark, Home,
//! the project tabs and New, the workspace switch, undo, redo, save, a session's buttons and Export. The window's caption
//! buttons are Rune's (its frameless title bar draws them over the band's trailing edge); the band leaves their room.
//!
//! Everything a press does goes to the core's shell (`Host::shell_event`): it decides what a tab click, a drag, a close
//! or a workspace change means.

use crate::State;
use crate::ui::{LABEL, TITLE, c, ic, label};
use rune::{Color, Drag, El, Phase, Tx, el, row, text};
use trial_shell::core::i18n::{Label, Msg};
use trial_shell::core::shell::band::{ButtonShape, Item, SegmentContent};
use trial_shell::core::shell::session::{Done, ExportLook};
use trial_shell::core::shell::strip::{Side, TabState};
use trial_shell::core::shell::workspace::Workspace;
use trial_shell::core::shell::{Event as ShellEvent, Hover};
use trial_shell::look::Palette;

pub const HEIGHT: f32 = 52.0;

fn word(s: &State, key: &'static str) -> String {
    label(s, &Label::key(key))
}

pub fn view(s: &State, p: &Palette) -> El {
    let host = s.session.host();
    let shell = host.shell();
    let layout = shell.layout();
    let home = shell.home();
    let history = shell.history();
    let session = shell.session();
    // Drawn from a raster of itself on the frames where nothing in it changed (`dock::group`).
    let mut band = el().key("band").absolute(0.0, 0.0).w_full().h(layout.height.max(HEIGHT)).window_drag().cache();
    band = band.child(el().absolute(0.0, layout.height.max(HEIGHT) - 1.0).w_full().h(1.0).fill(c(p.line_1)));
    // The switch's track sits under its segments.
    if layout.track.width > 0.0 && !home {
        let t = layout.track;
        band = band.child(el().key("workspace-track").absolute(t.x, t.y).size(t.width, t.height).radius(t.height / 2.0).fill(c(p.control_soft)));
    }
    let pressed = shell.pressed();
    let hover = shell.hover();
    for placed in &layout.items {
        let f = placed.frame;
        let at = |e: El| e.absolute(f.x, f.y).size(f.width, f.height);
        let item: Option<El> = match placed.item {
            Item::Mark => Some(at(
                row().key("mark").gap(2.0).center().radius(8.0).hover(c(p.surface_hover))
                    .help(word(s, "commands.menu"))
                    .on_press(|s: &mut State| s.shell_event(ShellEvent::Mark))
                    .child(ic("person", 20.0, c(p.accent)))
                    .child(ic("chevron-down", 12.0, c(p.text_3))),
            )),
            Item::Home => Some(at(
                el().key("home").radius(8.0).center()
                    .fill(if home { c(p.surface_selected) } else { Color::TRANSPARENT })
                    .hover(c(p.surface_hover))
                    .help(word(s, "home.home"))
                    .on_press(|s: &mut State| s.shell_event(ShellEvent::Home))
                    .child(ic("home", 18.0, if home { c(p.accent_text) } else { c(p.text_2) })),
            )),
            Item::Tab(id, look) => shell.tabs().iter().find(|tab| tab.id == id).map(|tab| {
                let front = tab.front && !home;
                let mut one = row().key(format!("tab-{}", id.get())).px(10.0).gap(8.0).items_center().radius(10.0)
                    .fill(if front { c(p.surface_raised) } else { Color::TRANSPARENT })
                    .hover(if front { c(p.surface_raised) } else { c(p.surface_hover) })
                    .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| match drag.phase {
                        Phase::Down => s.shell_event(ShellEvent::TabPressed(id)),
                        Phase::Move => s.shell_event(ShellEvent::PointerMoved(drag.start_x + drag.dx, drag.start_y + drag.dy)),
                        Phase::Up => s.shell_event(ShellEvent::PointerReleased),
                    })
                    .on_double_press(move |s: &mut State| s.shell_event(ShellEvent::TabRename(id)))
                    .on_secondary_press(move |s: &mut State, _press, _tx: &mut Tx| s.shell_event(ShellEvent::TabMenu(id)))
                    ;
                if front {
                    one = one.border(1.0, c(p.line_1));
                }
                if tab.dragging {
                    one = one.opacity(0.6);
                }
                one = one.child(el().size(22.0, 14.0).radius(3.0).fill(if front { c(p.text_1) } else { c(p.text_2) }).center().child(ic("timeline", 10.0, c(p.surface))));
                if look.name {
                    one = one.child(text(tab.name.clone()).font(if front { TITLE } else { LABEL }).color(if front { c(p.text_1) } else { c(p.text_2) }).truncate().grow(1.0));
                }
                let state = tab.state;
                let close_hover = hover == Some(Hover::TabClose(id));
                let end: El = match state {
                    Some(TabState::Edited | TabState::Saving) if !close_hover => el().size(16.0, 16.0).center().child(el().size(7.0, 7.0).radius(3.5).fill(c(if state == Some(TabState::Saving) { p.accent } else { p.text_3 }))),
                    Some(TabState::Saved) => el().size(16.0, 16.0).center().child(ic("check", 12.0, c(p.success_text))),
                    _ => el().size(16.0, 16.0).center().radius(5.0).hover(c(p.surface_hover)).child(ic("close", 12.0, c(p.text_3))),
                };
                if look.close || state.is_some() {
                    one = one.child(
                        end.key(format!("tab-close-{}", id.get()))
                            .on_hover_change(move |s: &mut State, over: bool, _tx: &mut Tx| s.shell_event(ShellEvent::Hover(over.then_some(Hover::TabClose(id)))))
                            .on_press(move |s: &mut State| s.shell_event(ShellEvent::TabClose(id))),
                    );
                }
                let mut wrapped = at(one);
                if let Some(side) = tab.drop {
                    let x = if side == Side::Before { -2.0 } else { f.width };
                    wrapped = el().absolute(f.x, f.y).size(f.width, f.height).child(wrapped.absolute(0.0, 0.0)).child(el().absolute(x, 6.0).size(2.0, f.height - 12.0).fill(c(p.accent)));
                }
                wrapped
            }),
            Item::AddTab => Some(at(
                el().key("new-tab").radius(8.0).center().hover(c(p.surface_hover))
                    .help(word(s, "menu.newAnimation"))
                    .on_press(|s: &mut State| s.shell_event(ShellEvent::New))
                    .child(ic("plus", 16.0, c(p.text_2))),
            )),
            Item::Workspace(workspace) if !home => {
                let on = pressed == Some(workspace);
                let (key, dot, glyph) = match workspace {
                    Workspace::Animate => ("chrome.animate", p.mode_animate, "person"),
                    Workspace::Draw => ("chrome.draw", p.mode_draw, "brush"),
                    Workspace::Build => ("chrome.build", p.mode_animate, "bone"),
                };
                let dot = if workspace == Workspace::Build { p.success_dot } else { dot };
                let ink = if on { c(p.on_control_mode_thumb) } else { c(p.text_2) };
                let mut seg = row().key(format!("workspace-{key}")).gap(7.0).center().radius(f.height / 2.0)
                    .fill(if on { c(p.control_mode_thumb) } else { Color::TRANSPARENT })
                    .on_press(move |s: &mut State| s.shell_event(ShellEvent::Workspace(workspace)));
                match layout.segments {
                    SegmentContent::DotAndName => seg = seg.child(el().size(7.0, 7.0).radius(3.5).fill(c(dot))).child(text(word(s, key)).font(LABEL).color(ink)),
                    SegmentContent::Name => seg = seg.child(text(word(s, key)).font(LABEL).color(ink)),
                    SegmentContent::Glyph => seg = seg.child(ic(glyph, 16.0, ink)).help(word(s, key)),
                }
                Some(at(seg))
            }
            Item::Workspace(_) => None,
            Item::Undo | Item::Redo | Item::Save if home => None,
            Item::Undo => Some(at(history_button("undo", "undo", history.undo, "common.undo", s, p).on_press(|s: &mut State| s.shell_event(ShellEvent::Undo)))),
            Item::Redo => Some(at(history_button("redo", "redo", history.redo, "common.redo", s, p).on_press(|s: &mut State| s.shell_event(ShellEvent::Redo)))),
            Item::Save => Some(at(history_button("save", "save", history.open, "common.save", s, p).on_press(|s: &mut State| s.shell_event(ShellEvent::Save)))),
            Item::Properties if !home => Some(at(history_button("properties-sheet", "sliders", true, "chrome.properties", s, p).on_press(|s: &mut State| s.shell_event(ShellEvent::Properties)))),
            Item::Export(look, shape) if !home => {
                let primary = look == ExportLook::Primary;
                let mut button = row().key("export").gap(8.0).center().radius(f.height / 2.0)
                    .fill(if primary { c(p.primary) } else { Color::TRANSPARENT })
                    .hover(if primary { c(p.primary_hover) } else { c(p.surface_hover) })
                    .on_press(|s: &mut State| s.shell_event(ShellEvent::Export))
                    .child(ic("export", 16.0, if primary { c(p.on_primary) } else { c(p.text_1) }));
                if shape == ButtonShape::Word {
                    button = button.child(text(word(s, "chrome.export")).font(TITLE).color(if primary { c(p.on_primary) } else { c(p.text_1) }));
                } else {
                    button = button.help(word(s, "chrome.export"));
                }
                Some(at(button))
            }
            Item::Cancel if !home => Some(at(quiet("cancel", "common.cancel", s, p).on_press(|s: &mut State| s.shell_event(ShellEvent::Cancel)))),
            Item::TestRig(_) if !home => Some(at(quiet("test-rig", "chrome.testRig", s, p).on_press(|s: &mut State| s.shell_event(ShellEvent::TestRig)))),
            Item::Done(done, _) if !home => Some(at(
                row().key("done").center().radius(f.height / 2.0).fill(c(p.primary)).hover(c(p.primary_hover))
                    .on_press(move |s: &mut State| s.shell_event(ShellEvent::Done(done)))
                    .child(text(word(s, if done == Done::Build { "common.done" } else { "common.done" })).font(TITLE).color(c(p.on_primary))),
            )),
            // Rune's frameless title bar draws the caption buttons in this room.
            Item::Minimize | Item::Maximize | Item::Close => None,
            _ => None,
        };
        if let Some(item) = item {
            band = band.child(item);
        }
    }
    let _ = session;
    band
}

fn history_button(key: &str, glyph: &str, enabled: bool, words: &'static str, s: &State, p: &Palette) -> El {
    el().key(key).radius(8.0).center()
        .hover(if enabled { c(p.surface_hover) } else { Color::TRANSPARENT })
        .help(word(s, words))
        .child(ic(glyph, 17.0, if enabled { c(p.text_2) } else { c(p.text_disabled) }))
}

fn quiet(key: &str, words: &'static str, s: &State, p: &Palette) -> El {
    row().key(key).px(12.0).center().radius(18.0).hover(c(p.surface_hover)).child(text(word(s, words)).font(TITLE).color(c(p.text_1)))
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {
    /// The language the band's words were last measured in.
    measured: Option<String>,
}

/// This part's turn in the frame loop. True when the view must run again. When the language changes (and at the
/// start), the band's words are measured in it, so the band lays out around words of that language.
pub fn poll(s: &mut State, _tx: &mut rune::Tx) -> bool {
    let locale = s.session.core().settings().value(trial_shell::core::settings::SettingId::Locale).as_str().unwrap_or("en").to_string();
    if s.band.measured.as_deref() == Some(locale.as_str()) {
        return false;
    }
    s.band.measured = Some(locale);
    let width = |key: &'static str, style: rune::TextStyle| rune::text::measure(&word(s, key), &[], style, None).0;
    let labels = trial_shell::core::shell::band::Labels {
        animate: width("chrome.animate", LABEL),
        draw: width("chrome.draw", LABEL),
        build: width("chrome.build", LABEL),
        export: width("chrome.export", TITLE),
        cancel: width("common.cancel", TITLE),
        test_rig: width("chrome.testRig", TITLE),
        done: width("common.done", TITLE),
    };
    s.shell_event(ShellEvent::Labels(labels));
    true
}

/// A key nobody above took. True when this part used it.
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    false
}

/// The catalogue message of a band word, for the parts that need it as a [`Msg`].
#[allow(dead_code)]
pub fn msg(key: &'static str) -> Msg {
    Msg::new(key)
}
