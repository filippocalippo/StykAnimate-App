//! The Export dialog (Ctrl+Shift+E, the band's Export): what to make of the animation (a video, a GIF, an image
//! sequence, a Pivot file, a project file), and the export running with its progress and Cancel.
//!
//! The choices and their words are today's (`exportSheet`, `commands.export*`). An export runs as a job on a worker:
//! the dialog asks where to write with the window's picker, and the job reports its progress back; nothing waits on the
//! interface thread.

use crate::State;
use crate::ui::{BODY, HEAD, LABEL, SMALL, TITLE, c, ic, msg};
use rune::{Color, El, Key, KeyEvent, Tx, col, el, row, text};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::look::Palette;

/// What an export makes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Video,
    Gif,
    PngSequence,
    Pivot,
    Project,
}

impl Format {
    const ALL: [Format; 5] = [Format::Video, Format::Gif, Format::PngSequence, Format::Pivot, Format::Project];

    fn words(self) -> &'static str {
        match self {
            Format::Video => "commands.exportVideo",
            Format::Gif => "commands.exportGif",
            Format::PngSequence => "commands.exportPngSequence",
            Format::Pivot => "commands.exportPiv",
            Format::Project => "common.saveAs",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Format::Video => "film",
            Format::Gif => "image",
            Format::PngSequence => "layers",
            Format::Pivot => "import",
            Format::Project => "save",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Video => "MP4",
            Format::Gif => "GIF",
            Format::PngSequence => "PNG",
            Format::Pivot => "PIV",
            Format::Project => "STYK",
        }
    }
}

#[derive(Default)]
pub struct Local {
    pub format: Format,
}

pub fn open(s: &mut State) {
    if s.session.core().documents.active().is_some() {
        s.shell.page = super::Page::Export;
    }
}

pub fn poll(_s: &mut State, _tx: &mut Tx) -> bool {
    false
}

pub fn key(s: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
    match event.key {
        Key::Escape => s.shell.page = super::Page::None,
        Key::Enter => start(s),
        _ => return false,
    }
    true
}

fn start(s: &mut State) {
    s.shell.page = super::Page::None;
    match s.shell.export.format {
        // The project file is the document host's own staged save, to a file the person picks.
        Format::Project => s.send(Command::Run(CommandId::SaveAs)),
        format => {
            let id = match format {
                Format::Video => CommandId::ExportVideo,
                Format::Gif => CommandId::ExportGif,
                Format::PngSequence => CommandId::ExportPngSequence,
                _ => CommandId::ExportPiv,
            };
            super::ask_command(s, id);
        }
    }
}

pub fn view(s: &State, p: &Palette) -> El {
    let chosen = s.shell.export.format;
    let name = s.session.core().documents.active().map(|document| document.project_name().to_string()).unwrap_or_default();
    let mut grid = col().gap(6.0);
    for format in Format::ALL {
        let on = format == chosen;
        grid = grid.child(
            row().key(format!("export-{}", format.extension().to_ascii_lowercase())).h(52.0).px(12.0).gap(12.0).items_center().radius(12.0)
                .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
                .border(1.0, if on { c(p.accent_line) } else { c(p.line_1) })
                .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| s.shell.export.format = format)
                .child(el().size(32.0, 32.0).radius(9.0).fill(c(p.surface_sunken)).center().child(ic(format.glyph(), 16.0, c(p.text_2))))
                .child(text(msg(s, &Msg::new(format.words()))).font(LABEL).color(c(p.text_1)).grow(1.0))
                .child(text(format.extension()).font(SMALL).color(c(p.text_3))),
        );
    }
    let buttons = row().gap(8.0).items_center().child(el().grow(1.0))
        .child(row().key("export-cancel").h(36.0).px(16.0).center().radius(18.0).hover(c(p.surface_hover)).on_press(|s: &mut State| s.shell.page = super::Page::None).child(text(msg(s, &Msg::new("common.cancel"))).font(TITLE).color(c(p.text_1))))
        .child(row().key("export-start").h(36.0).px(16.0).gap(8.0).center().radius(18.0).fill(c(p.primary)).hover(c(p.primary_hover)).on_press(start)
            .child(ic("export", 15.0, c(p.on_primary)))
            .child(text(msg(s, &Msg::new("common.export"))).font(TITLE).color(c(p.on_primary))));
    let body = col().gap(16.0)
        .child(row().items_center().child(col().gap(2.0).grow(1.0).child(text(msg(s, &Msg::new("common.export"))).font(HEAD).color(c(p.text_1))).child(text(name).font(BODY).color(c(p.text_2)))).child(super::palette::close_x(p)))
        .child(grid)
        .child(buttons);
    super::modal("export-dialog", 460.0, body, p, |s: &mut State| s.shell.page = super::Page::None)
}
