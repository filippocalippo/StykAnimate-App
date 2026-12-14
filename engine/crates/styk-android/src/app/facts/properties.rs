//! The `properties` section: the movieclip dialog and the scope path, the Properties header's rename and scope line, and the
//! Background dialog.

use styk_core::inspector::background::Fill;
use styk_core::inspector::model::Action;
use styk_core::movieclips::{Contents, Mode};

use super::Sources;
use crate::wire::Writer;


/// Pixels are never part of a facts payload. A snapshot borrows just the Arc of each visible worker picture.
pub(super) struct Preview {
    kind: i32,
    token: u64,
    width: u32,
    height: u32,
    rgba: Pixels,
}

enum Pixels {
    Tile(std::sync::Arc<[u8]>),
    Monitor(std::sync::Arc<Vec<u8>>),
}

impl std::ops::Deref for Pixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self { Self::Tile(rgba) => rgba, Self::Monitor(rgba) => rgba }
    }
}

impl Preview {
    pub(super) fn words(&self, kind: i32, token: i64) -> Option<Vec<i32>> {
        if token <= 0 || !(0..=2).contains(&kind) || self.token != token as u64 || self.kind != kind
            || !(1..=512).contains(&self.width) || !(1..=512).contains(&self.height)
            || self.rgba.len() != (4 * self.width * self.height) as usize { return None; }
        let mut words = Vec::with_capacity(2 + self.rgba.len() / 4);
        words.extend([self.width as i32, self.height as i32]);
        words.extend(self.rgba.chunks_exact(4).map(|p| i32::from_be_bytes([p[3], p[0], p[1], p[2]])));
        Some(words)
    }
}

pub(super) fn previews(sources: &Sources) -> Vec<Preview> {
    use styk_core::library::model::Thumbnail;
    let mut images = Vec::new();
    if let Some((token, picture)) = &sources.state.camera.picture {
        images.push(Preview { kind: 2, token: *token, width: picture.width, height: picture.height, rgba: Pixels::Monitor(picture.rgba.clone()) });
    }
    if let Some(overlay) = sources.host.core.drawing_selection()
        && let Some(picture) = overlay.picture
    {
        let image = picture.image;
        images.push(Preview { kind: 0, token: overlay.token, width: image.width, height: image.height, rgba: Pixels::Tile(image.rgba.clone()) });
    }
    let window = sources.state.library;
    if window.rows > 0 {
        let assets = sources.host.core.library().model();
        let size = window.rows.clamp(1, 48) as usize;
        let first = (window.first_row as usize).min(assets.cards.len().saturating_sub(1) / size * size);
        for card in assets.cards.iter().skip(first).take(size) {
            if let Thumbnail::Ready { picture, .. } = &card.thumbnail {
                images.push(Preview { kind: 1, token: picture.id, width: picture.width, height: picture.height, rgba: Pixels::Tile(picture.rgba.clone()) });
            }
        }
    }
    images
}

#[cfg(test)]
#[test]
fn picture_reader_checks_identity_bounds_and_length_before_converting_argb() {
    let mut picture = Preview { kind: 1, token: 9, width: 1, height: 1, rgba: Pixels::Tile(std::sync::Arc::from([1, 2, 3, 240])) };
    assert_eq!(picture.words(1, 9), Some(vec![1, 1, 0xf0010203u32 as i32]));
    for (kind, token) in [(0, 9), (1, 8), (2, 9), (1, -1), (1, 0)] { assert_eq!(picture.words(kind, token), None); }
    for width in [0, 2, 513, u32::MAX] {
        picture.width = width;
        assert_eq!(picture.words(1, 9), None);
    }
}

fn rgb(color: [u8; 3]) -> u32 { (u32::from(color[0]) << 16) | (u32::from(color[1]) << 8) | u32::from(color[2]) }

pub fn encode(writer: &mut Writer, sources: &Sources) {
    use styk_core::drawing::{brush::PRESETS, studio::Tool};
    use styk_core::i18n::Msg;
    use styk_core::library::{model::Dialog, Filter, Kind};
    let host = sources.host;
    let draw = host.core.dock().workspace() == styk_core::layout::Workspace::Draw;
    let window = sources.state.library;
    let assets = host.core.library().model();
    let p = host.core.presentation();
    let ink = if draw { wet_paths(sources) } else { Vec::new() };
    let path: Vec<String> = host.core.movieclip_path().iter().map(|name| p.label(name)).collect();
    let dialog = host.core.movieclips().dialog();
    let inspector = host.core.inspector().model();
    let rename = inspector.and_then(|model| model.target.rename.as_ref());
    let scope = inspector.and_then(|model| model.scope.as_ref());
    let background = host.core.inspector().background();
    writer
        .root("Properties")
        .list("path", path.len(), |i, rec| {
            rec.str("name", &path[i]);
        })
        .list("dialog", usize::from(dialog.is_some()), |_, rec| {
            let Some(dialog) = dialog else { return };
            rec.u8("mode", match dialog.mode { Mode::Empty => 0, Mode::Selection => 1, Mode::Range => 2 })
                .str("title", &p.text(&dialog.title))
                .str("name", &dialog.name)
                .u32("start", dialog.start)
                .u32("end", dialog.end)
                .u32("frames", dialog.frames)
                .u8("contents", u8::from(dialog.contents == Contents::All))
                .bool("selected_available", dialog.selected_available)
                .bool("replace", dialog.replace)
                .str("error", &dialog.error.as_ref().map(|error| p.text(error)).unwrap_or_default())
                .bool("can_create", dialog.can_create);
        })
        .bool("rename", rename.is_some())
        .u32("rename_limit", rename.and_then(|rename| rename.max_chars).map_or(0, |limit| limit.min(u32::MAX as usize) as u32))
        .str("scope", &scope.map(|scope| p.text(&scope.label)).unwrap_or_default())
        .str("scope_stop", scope.map_or("", |scope| match scope.stop.action { Action::Command(id) => id.id(), Action::Panel(_) => "" }))
        .list("background", usize::from(background.is_some()), |_, rec| {
            let Some(dialog) = background else { return };
            rec.str("query", &dialog.query)
                .list("choices", dialog.choices.len(), |j, choice| {
                    let item = &dialog.choices[j];
                    choice.u32("id", item.id).str("name", &p.label(&item.name)).bool("chosen", item.selected);
                })
                .u32("chosen", dialog.selected)
                .str("name", &dialog.name)
                .bool("can_rename", dialog.can_rename)
                .u8("fill", match dialog.fill { Fill::Image => 1, Fill::Solid => 2, Fill::Linear => 3, Fill::Radial => 4 })
                .bool("can_apply", dialog.can_apply)
                .f64("angle", dialog.paint.angle)
                .list("stops", dialog.paint.stops.len(), |j, stop| {
                    let at = &dialog.paint.stops[j];
                    stop.f64("offset", at.offset).u32("color", rgb(at.rgb())).f64("opacity", at.opacity);
                })
                .str("error", &dialog.error.as_ref().map(|error| p.text(error)).unwrap_or_default());
        })
        .list("draw_bar", usize::from(draw), |_, rec| {
            let studio = host.core.draw().studio();
            let bar = studio.quick_bar();
            let selection = host.core.drawing_selection();
            let selected = studio.preset().map(|brush| brush.id);
            let (x, y) = studio.mirror();
            rec.u8("tool", Tool::RAIL.iter().position(|tool| *tool == bar.tool).unwrap_or_default() as u8)
                .list("tools", Tool::RAIL.len(), |i, item| {
                    let tool = Tool::RAIL[i];
                    item.str("label", &p.text(&tool.name())).str("icon", tool.icon()).bool("selected", tool == bar.tool);
                })
                .str("preset", &bar.preset.as_ref().map(|preset| p.text(preset)).unwrap_or_default())
                .list("presets", if bar.tool == Tool::Brush { PRESETS.len() } else { 0 }, |i, item| {
                    let preset = &PRESETS[i];
                    let label = Msg::owned(format!("drawingPresets.{}", preset.id));
                    item.str("label", &p.text(&label)).str("icon", "").bool("selected", selected == Some(preset.id));
                })
                .list("sliders", bar.sliders.len(), |i, item| {
                    let slider = &bar.sliders[i];
                    item.str("label", &p.text(&slider.label)).str("display", &slider.text).f64("fraction", slider.fraction);
                })
                .list("choices", bar.choices.len(), |i, item| {
                    let choice = &bar.choices[i];
                    item.str("label", &p.text(&choice.label)).str("icon", "").bool("selected", choice.pressed);
                })
                .bool("mirror_x", x).bool("mirror_y", y)
                .u32("color", rgb(studio.color())).u32("second", rgb(studio.second()))
                .list("swatches", bar.swatches.len(), |i, item| { item.u32("rgb", rgb(bar.swatches[i])); })
                .bool("fill", studio.fill_shape()).bool("sample_all", studio.sample_all())
                .list("selection", usize::from(selection.is_some()), |_, item| {
                    use styk_core::drawing::pixels::Combine;
                    let overlay = selection.as_ref().expect("a present selection");
                    let pose = overlay.pose;
                    item.str("token", &overlay.token.to_string()).bool("ready", overlay.ready).bool("pending", overlay.pending)
                        .f64("x", pose.x).f64("y", pose.y).f64("angle", pose.angle).f64("scale", 100. + pose.scale_delta)
                        .bool("flip_x", pose.flip_x).bool("flip_y", pose.flip_y).bool("nearest", overlay.nearest)
                        .u8("combine", match overlay.combine {
                            Combine::Replace => 0, Combine::Add => 1, Combine::Subtract => 2, Combine::Intersect => 3,
                        })
                        .list("lines", overlay.lines.len(), |i, line| {
                            let [x1, y1, x2, y2] = overlay.lines[i];
                            line.f64("x1", x1).f64("y1", y1).f64("x2", x2).f64("y2", y2);
                        })
                        .bool("pasting", overlay.pasting)
                        .list("preview", usize::from(overlay.picture.is_some()), |_, image| {
                            let [ox, oy, ux, uy, vx, vy] = overlay.picture.as_ref().expect("a present preview").axes;
                            image.u64("id", overlay.token).f64("ox", ox).f64("oy", oy)
                                .f64("ux", ux).f64("uy", uy).f64("vx", vx).f64("vy", vy);
                        });
                })
                .str("clip_token", &host.core.draw().clipboard_token().map(|token| token.to_string()).unwrap_or_default())
                .list("ink", ink.len(), |i, item| {
                    let path = &ink[i];
                    item.u32("color", path.color).bool("erase", path.erase)
                        .list("points", path.points.len(), |j, line| {
                            let [x, y, radius, opacity] = path.points[j];
                            line.f32("x", x).f32("y", y).f32("radius", radius).f32("opacity", opacity);
                        });
                });
        })
        .list("library", usize::from(window.rows > 0), |_, rec| {
            let total = assets.cards.len();
            let size = window.rows.clamp(1, 48) as usize;
            let first = (window.first_row as usize).min(total.saturating_sub(1) / size * size);
            let page = &assets.cards[first..(first + size).min(total)];
            rec.bool("available", assets.available).bool("busy", assets.busy)
                .str("search", &assets.search)
                .u8("filter", match assets.filter { Filter::All => 0, Filter::Figures => 1, Filter::Movieclips => 2 })
                .list("crumbs", assets.crumbs.len(), |i, item| {
                    let crumb = &assets.crumbs[i];
                    item.str("label", &p.label(&crumb.label)).bool("current", crumb.current)
                        .bool("is_bin", crumb.folder.as_ref() == styk_core::library::store::MOBILE_BIN);
                })
                .u32("total", total as u32).u32("first", first as u32)
                .list("cards", page.len(), |i, item| {
                    let card = &page[i];
                    let rename = assets.rename.as_ref().filter(|rename| rename.item == card.id);
                    let (picture, matte) = match &card.thumbnail {
                        styk_core::library::model::Thumbnail::Ready { picture, matte } => (picture.id, rgb(matte.rgb())),
                        _ => (0, 0),
                    };
                    item.str("id", &card.id.0.to_string())
                        .str("label", &p.label(&card.name))
                        .u8("kind", match card.kind { Kind::Figure => 0, Kind::Set => 1, Kind::Movieclip => 2, Kind::Folder => 3 })
                        .str("detail", &p.label(&card.kind.label()))
                        .bool("selected", card.selected).bool("renaming", card.renaming)
                        .str("name", rename.map_or("", |edit| edit.text.as_str()))
                        .u64("picture", picture)
                        .u32("matte", matte)
                        .bool("is_bin", host.core.library().is_mobile_bin(card.id));
                })
                .str("empty", &assets.empty.as_ref().map(|empty| p.label(&empty.title)).unwrap_or_default())
                .str("detail", &assets.empty.as_ref().and_then(|empty| empty.text.as_ref()).map(|text| p.label(text)).unwrap_or_default())
                .str("status", &assets.status.as_ref().map(|status| p.label(&status.text)).unwrap_or_default())
                .bool("error", assets.status.as_ref().is_some_and(|s| s.error))
                .str("add", &p.text(&assets.add.label)).bool("can_add", assets.add.enabled);
        })
        .list("library_dialog", usize::from(assets.dialog.is_some()), |_, rec| {
            let Some(dialog) = &assets.dialog else { return };
            let (kind, title, detail, name, folders, busy, error, button) = match dialog {
                Dialog::NewFolder { place, name, busy, error, .. } => (
                    0, p.text(&Msg::new("userLibrary.newFolder")), p.text(place), name.as_str(), &[][..], busy, error, p.text(&Msg::new("userLibrary.createFolder"))
                ),
                Dialog::Move { title, location, rows, busy, error, .. } => (
                    1, p.text(title), p.text(location), "", rows.as_slice(), busy, error, p.text(&Msg::new("userLibrary.moveHere"))
                ),
                Dialog::Remove { title, text, button, busy, error, .. } => (
                    2, p.text(title), p.text(text), "", &[][..], busy, error, p.label(button)
                ),
            };
            rec.u8("kind", kind).str("title", &title).str("detail", &detail).str("name", name)
                .list("rows", folders.len().min(1024), |i, item| {
                    let folder = &folders[i];
                    item.str("label", &p.label(&folder.label)).bool("current", folder.parent);
                })
                .bool("busy", *busy).str("error", &error.as_ref().map(|msg| p.label(msg)).unwrap_or_default())
                .str("button", &button);
        })
        .done();
}

struct WetPath {
    color: u32,
    erase: bool,
    points: Vec<[f32; 4]>,
}

/// Compress wet ink by path, not by time: both endpoints survive even a long continuous pen gesture.
/// The worker's exact tiles remain authoritative. No pressure history or full-resolution image reaches Compose.
fn wet_paths(sources: &Sources) -> Vec<WetPath> {
    use styk_core::drawing::mapping::apply;
    let core = &sources.host.core;
    let Some(ink) = core.draw().ink().filter(|ink| !ink.strokes.is_empty()) else { return vec![] };
    let Some(stage) = core.stage() else { return vec![] };
    let (Some(view), Some(canvas)) = (stage.view(), stage.canvas()) else { return vec![] };
    let matrix = view.matrix(canvas, None);
    let scale = matrix[0].hypot(matrix[1]);
    let paths = ink.strokes.iter().rev()
        .flat_map(|ink| ink.paths.iter().filter(|p| !p.is_empty()).map(move |path| (ink, path)))
        .take(16).collect::<Vec<_>>();
    let limit = 512 / paths.len().max(1);
    paths.into_iter().rev().map(|(stroke, path)| {
        let count = path.len().min(limit);
        let points = (0..count).filter_map(|index| {
            let at = index * (path.len() - 1) / count.saturating_sub(1).max(1);
            let point = &path[at];
            let (x, y) = apply(&matrix, point.x, point.y);
            let radius = point.radius * scale;
            (x.is_finite() && y.is_finite() && x.abs() < 1e8 && y.abs() < 1e8 && radius.is_finite()).then_some([
                x as f32, y as f32, radius.clamp(0.35, 2048.) as f32, point.alpha.clamp(0., 1.),
            ])
        }).collect();
        WetPath { color: rgb(stroke.color), erase: stroke.erase, points }
    }).collect()
}
