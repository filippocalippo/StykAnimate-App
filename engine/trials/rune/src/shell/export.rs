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
            Format::Video => "play",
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

/// The video's container, as today's Format select offers them.
const CONTAINERS: [(&str, &str); 4] = [("mp4", "MP4"), ("webm", "WebM"), ("avi", "AVI"), ("wmv", "WMV")];
/// The quality presets (`exportSheet.draft`, `great`, `max`): the request's `small`, `recommended`, `high`.
const QUALITIES: [(&str, &str); 3] = [("small", "exportSheet.draft"), ("recommended", "exportSheet.great"), ("high", "exportSheet.max")];

pub struct Local {
    pub format: Format,
    shown: Option<u32>,
    /// The video's container, quality and sound.
    pub container: &'static str,
    pub quality: &'static str,
    pub sound: bool,
}

impl Default for Local {
    fn default() -> Self {
        Local { format: Format::default(), shown: None, container: "mp4", quality: "recommended", sound: true }
    }
}

pub fn open(s: &mut State) {
    if s.session.core().documents.active().is_some() {
        s.shell.page = super::Page::Export;
    }
}

/// While an export runs the view follows its progress.
pub fn poll(s: &mut State, _tx: &mut Tx) -> bool {
    let now = s.session.host().export().map(|job| (job.progress() * 100.0) as u32);
    let changed = now != s.shell.export.shown;
    s.shell.export.shown = now;
    changed
}

pub fn key(s: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
    match event.key {
        Key::Escape => s.shell.page = super::Page::None,
        Key::Enter => start(s, _tx),
        _ => return false,
    }
    true
}

fn start(s: &mut State, tx: &mut Tx) {
    s.shell.page = super::Page::None;
    use trial_shell::core::export::jobs::Kind;
    let kind = match s.shell.export.format {
        // The project file is the document host's own staged save, to a file the person picks.
        Format::Project => return s.send(Command::Run(CommandId::SaveAs)),
        Format::Video => return start_video(s, tx),
        Format::Gif => Kind::Gif,
        Format::PngSequence => Kind::PngSequence,
        Format::Pivot => Kind::Pivot,
    };
    let name = s.session.core().documents.active().map(|document| document.project_name().to_string()).unwrap_or_default();
    let extension = kind.extension();
    let options = rune::FileDialogOptions { title: msg(s, &Msg::new("common.export")), file_name: Some(format!("{name}.{extension}")), ..Default::default() }.filter(&extension.to_ascii_uppercase(), &[extension]);
    tx.save_file(options, move |s: &mut State, result, _tx: &mut Tx| {
        if let Ok(Some(path)) = result {
            if let Err(error) = s.session.host_mut().start_export(kind, path) {
                s.session.host_mut().notify_failure(error);
            }
        }
    });
}

/// A video: where to write it, then the job (frames on its worker, the bundled encoder, the sound mixed beside them).
fn start_video(s: &mut State, tx: &mut Tx) {
    let name = s.session.core().documents.active().map(|document| document.project_name().to_string()).unwrap_or_default();
    let (container, quality, sound) = (s.shell.export.container, s.shell.export.quality, s.shell.export.sound);
    let label = CONTAINERS.iter().find(|(id, _)| *id == container).map_or("MP4", |(_, label)| label);
    let options = rune::FileDialogOptions { title: msg(s, &Msg::new("common.export")), file_name: Some(format!("{name}.{container}")), ..Default::default() }.filter(label, &[container]);
    tx.save_file(options, move |s: &mut State, result, _tx: &mut Tx| {
        if let Ok(Some(path)) = result {
            let video = trial_shell::core::export::jobs::Video { format: container.to_string(), quality: quality.to_string(), audio: sound };
            if let Err(error) = s.session.host_mut().start_video_export(video, path) {
                s.session.host_mut().notify_failure(error);
            }
        }
    });
}

/// A row of choices (`.ui-segmented`): the one chosen filled, each pressable.
fn choices(key: &str, items: Vec<(String, bool, Box<dyn Fn(&mut State)>)>, p: &Palette) -> El {
    let mut line = row().key(key.to_string()).h(34.0).padding(3.0).gap(2.0).radius(17.0).fill(c(p.surface_sunken));
    for (index, (words, on, press)) in items.into_iter().enumerate() {
        line = line.child(
            row().key(format!("{key}-{index}")).h(28.0).grow(1.0).center().radius(14.0)
                .fill(if on { c(p.surface_raised) } else { Color::TRANSPARENT })
                .hover(if on { c(p.surface_raised) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| press(s))
                .child(text(words).font(LABEL).color(if on { c(p.text_1) } else { c(p.text_2) })),
        );
    }
    line
}

/// The video's options under its choice: Format, Quality and Sound, as today's sheet names them.
fn video_options(s: &State, p: &Palette) -> El {
    let local = &s.shell.export;
    let formats = CONTAINERS.iter().map(|(id, words)| {
        let id: &'static str = id;
        (words.to_string(), local.container == id, Box::new(move |s: &mut State| s.shell.export.container = id) as Box<dyn Fn(&mut State)>)
    }).collect();
    let qualities = QUALITIES.iter().map(|(id, key)| {
        let id: &'static str = id;
        (msg(s, &Msg::new(key)), local.quality == id, Box::new(move |s: &mut State| s.shell.export.quality = id) as Box<dyn Fn(&mut State)>)
    }).collect();
    let line = |words: String, control: El| row().gap(12.0).items_center().child(text(words).font(LABEL).color(c(p.text_2)).w(72.0)).child(control.grow(1.0));
    let sound = local.sound;
    let switch = row().key("export-sound").gap(10.0).items_center().on_press(|s: &mut State| s.shell.export.sound = !s.shell.export.sound)
        .child(crate::properties::switch_view(sound, p));
    col().gap(10.0).px(4.0)
        .child(line(msg(s, &Msg::new("exportSheet.format")), choices("export-container", formats, p)))
        .child(line(msg(s, &Msg::new("exportSheet.quality")), choices("export-quality", qualities, p)))
        .child(line(msg(s, &Msg::new("exportSheet.sound")), switch))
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
    if chosen == Format::Video {
        grid = grid.child(video_options(s, p));
    }
    let buttons = row().gap(8.0).items_center().child(el().grow(1.0))
        .child(row().key("export-cancel").h(36.0).px(16.0).center().radius(18.0).hover(c(p.surface_hover)).on_press(|s: &mut State| s.shell.page = super::Page::None).child(text(msg(s, &Msg::new("common.cancel"))).font(TITLE).color(c(p.text_1))))
        .child(row().key("export-start").h(36.0).px(16.0).gap(8.0).center().radius(18.0).fill(c(p.primary)).hover(c(p.primary_hover)).on_press_tx(start)
            .child(ic("export", 15.0, c(p.on_primary)))
            .child(text(msg(s, &Msg::new("chrome.export"))).font(TITLE).color(c(p.on_primary))));
    let body = col().gap(16.0)
        .child(row().items_center().child(col().gap(2.0).grow(1.0).child(text(msg(s, &Msg::new("common.export"))).font(HEAD).color(c(p.text_1))).child(text(name).font(BODY).color(c(p.text_2)))).child(super::palette::close_x(p)))
        .child(grid)
        .child(buttons);
    super::modal("export-dialog", 460.0, body, p, |s: &mut State| s.shell.page = super::Page::None)
}

/// The export running: how far it is, and Cancel. It sits over the stage's bottom, out of the way of the work.
pub fn progress(s: &State, p: &Palette) -> Option<El> {
    let job = s.session.host().export()?;
    if job.outcome().is_some() {
        return None;
    }
    let done = job.progress().clamp(0.0, 1.0);
    let words = msg(s, &Msg::new("native.export.running").with("name", job.name.clone()));
    let bar = el().w(160.0).h(4.0).radius(2.0).fill(c(p.slider_track)).child(el().absolute(0.0, 0.0).w(160.0 * done).h(4.0).radius(2.0).fill(c(p.accent)));
    let pill = row().key("export-progress").h(40.0).px(14.0).gap(12.0).items_center().radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(6.0, 18.0, Color::BLACK.alpha(0.3))
        .child(text(words).font(BODY).color(c(p.text_1)).max_w(320.0).truncate())
        .child(bar)
        .child(text(format!("{:.0}%", done * 100.0)).font(SMALL).color(c(p.text_2)))
        .child(row().key("export-progress-cancel").h(28.0).px(10.0).center().radius(14.0).hover(c(p.surface_hover)).on_press(|s: &mut State| {
            if let Some(job) = s.session.host().export() {
                job.cancel();
            }
        }).child(text(msg(s, &Msg::new("common.cancel"))).font(TITLE).color(c(p.text_link))));
    Some(el().key("export-progress-row").absolute(0.0, s.window[1] - 120.0).w_full().center().child(pill))
}
