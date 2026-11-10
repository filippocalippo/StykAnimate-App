//! What the stage draws over its picture besides the joint handles: the grid, the guides and the marquee, as plain
//! rectangles in logical stage pixels. They are placed from the canvas as the picture on show has it
//! (`Surface::artboard`), so a front end drawing them in the picture's own pass can never show them a frame apart from it.
//!
//! Today's sources: `src/canvas-guides.mjs` (`render`: the grid clipped to the visible canvas, coarsened below 8 screen
//! pixels; the guides at fractions of the canvas) and `src/styles/legacy/34-canvas-guides.css` (`.canvas-aids-grid`
//! 1 px `#6d8496` lines at the opacity setting; `.canvas-guide` 1 px dashed `#147cad`), `src/app.mjs`'s marquee
//! (`#0d99ff14` fill, 1 px `#0d99ff` stroke).

/// One filled rectangle: left, top, width, height in logical stage pixels, and its colour (straight RGBA, 0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub rect: [f32; 4],
    pub color: [f32; 4],
}

/// The grid and guides as the canvas settings have them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aids {
    pub grid: bool,
    /// Cell size in canvas pixels (4..1000).
    pub spacing: f64,
    pub opacity: f64,
    pub vertical: bool,
    pub horizontal: bool,
    /// The guides' places, as fractions of the canvas.
    pub x: f64,
    pub y: f64,
}

const GRID: [f32; 3] = [0x6d as f32 / 255.0, 0x84 as f32 / 255.0, 0x96 as f32 / 255.0];
const GUIDE: [f32; 4] = [0x14 as f32 / 255.0, 0x7c as f32 / 255.0, 0xad as f32 / 255.0, 1.0];
const ACCENT: [f32; 3] = [0x0d as f32 / 255.0, 0x99 as f32 / 255.0, 0xff as f32 / 255.0];
/// No more lines than this per axis, whatever the stage's size (the 8 px floor already bounds it on any display).
const MAX_LINES: usize = 1024;

/// The grid and guides over a canvas placed at `artboard` (left, top, width, height in stage pixels) with `canvas` its
/// size in canvas pixels, in a stage of `size`. The grid is clipped to the visible canvas; its lines are one pixel.
pub fn aids(aids: &Aids, artboard: [f64; 4], canvas: [u32; 2], size: [f64; 2]) -> Vec<Quad> {
    let mut quads = Vec::new();
    let [x, y, w, h] = artboard;
    let scale = if canvas[0] > 0 { w / f64::from(canvas[0]) } else { 0.0 };
    if aids.grid && scale > 0.0 {
        let (left, top) = (x.max(0.0), y.max(0.0));
        let (right, bottom) = ((x + w).min(size[0]), (y + h).min(size[1]));
        if right > left && bottom > top {
            // Coarsen below eight screen pixels to prevent moiré and unbounded density.
            let base = aids.spacing * scale;
            let step = base * (2f64).powf((8.0 / base).log2().ceil()).max(1.0);
            let color = [GRID[0], GRID[1], GRID[2], aids.opacity as f32];
            // Lines at the canvas's origin plus whole steps, as the CSS background's position puts them.
            let first = |origin: f64, from: f64| origin + ((from - origin) / step).ceil() * step;
            let mut at = first(x, left);
            for _ in 0..MAX_LINES {
                if at >= right { break; }
                quads.push(Quad { rect: [at as f32, top as f32, 1.0, (bottom - top) as f32], color });
                at += step;
            }
            let mut at = first(y, top);
            for _ in 0..MAX_LINES {
                if at >= bottom { break; }
                quads.push(Quad { rect: [left as f32, at as f32, (right - left) as f32, 1.0], color });
                at += step;
            }
        }
    }
    // The guides run the stage's whole height or width, dashed (3 on, 3 off), hidden when off the stage.
    let dashes = |quads: &mut Vec<Quad>, vertical: bool, at: f64, length: f64| {
        let mut from = 0.0;
        for _ in 0..MAX_LINES {
            if from >= length { break; }
            let run = 3.0f64.min(length - from) as f32;
            quads.push(Quad { rect: if vertical { [at as f32, from as f32, 1.0, run] } else { [from as f32, at as f32, run, 1.0] }, color: GUIDE });
            from += 6.0;
        }
    };
    if aids.vertical && scale > 0.0 {
        let at = x + aids.x * w;
        if (0.0..=size[0]).contains(&at) { dashes(&mut quads, true, at, size[1]); }
    }
    if aids.horizontal && scale > 0.0 {
        let at = y + aids.y * h;
        if (0.0..=size[1]).contains(&at) { dashes(&mut quads, false, at, size[0]); }
    }
    quads
}

/// The marquee: a translucent fill and a one-pixel stroke (`rect` is left, top, width, height in stage pixels).
pub fn marquee(rect: [f64; 4]) -> Vec<Quad> {
    let [x, y, w, h] = rect.map(|v| v as f32);
    let fill = [ACCENT[0], ACCENT[1], ACCENT[2], 0x14 as f32 / 255.0];
    let line = [ACCENT[0], ACCENT[1], ACCENT[2], 1.0];
    vec![
        Quad { rect: [x, y, w, h], color: fill },
        Quad { rect: [x, y, w, 1.0], color: line },
        Quad { rect: [x, y + h - 1.0, w, 1.0], color: line },
        Quad { rect: [x, y, 1.0, h], color: line },
        Quad { rect: [x + w - 1.0, y, 1.0, h], color: line },
    ]
}

/// The camera's outline (today's `drawCameraOutline`): round dots every 6 px, white 3 px under red `#dc4545` 1.5 px, along
/// the camera's view of the picture on show (`corners` in stage pixels). Only the part on the stage is drawn, the dots keeping
/// their places along each edge as the view pans.
pub fn camera_outline(corners: [[f32; 2]; 4], size: [f64; 2]) -> Vec<Quad> {
    const SPACING: f64 = 6.0;
    let mut quads = Vec::new();
    let (white, red) = ([1.0, 1.0, 1.0, 0.8], [0xdc as f32 / 255.0, 0x45 as f32 / 255.0, 0x45 as f32 / 255.0, 1.0]);
    for edge in 0..4 {
        let (a, b) = (corners[edge].map(f64::from), corners[(edge + 1) % 4].map(f64::from));
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        if !length.is_finite() || length < 1.0 { continue; }
        let Some((t0, t1)) = clip(a, b, [-3.0, -3.0, size[0] + 3.0, size[1] + 3.0]) else { continue };
        let mut at = (t0 * length / SPACING).ceil() * SPACING;
        for _ in 0..4096 {
            // Each corner once: an edge's end is where the next one starts.
            if at > t1 * length || (t1 >= 1.0 && at >= length - 1e-9) { break; }
            let p = [a[0] + (b[0] - a[0]) * at / length, a[1] + (b[1] - a[1]) * at / length].map(|v| v as f32);
            quads.push(Quad { rect: [p[0] - 1.5, p[1] - 1.5, 3.0, 3.0], color: white });
            quads.push(Quad { rect: [p[0] - 0.75, p[1] - 0.75, 1.5, 1.5], color: red });
            at += SPACING;
        }
    }
    quads
}

/// The part of the segment from `a` to `b` inside `rect` (left, top, right, bottom), as parameters along it (Liang-Barsky).
fn clip(a: [f64; 2], b: [f64; 2], rect: [f64; 4]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = [b[0] - a[0], b[1] - a[1]];
    for (p, q) in [(-d[0], a[0] - rect[0]), (d[0], rect[2] - a[0]), (-d[1], a[1] - rect[1]), (d[1], rect[3] - a[1])] {
        if p == 0.0 {
            if q < 0.0 { return None; }
        } else {
            let r = q / p;
            if p < 0.0 { t0 = t0.max(r) } else { t1 = t1.min(r) }
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// A disc with a ring (a VFX handle): centre and radius in stage pixels, colours straight RGBA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub at: [f32; 2],
    pub radius: f32,
    pub fill: [f32; 4],
    pub ring: [f32; 4],
    pub ring_width: f32,
}

/// Everything the stage draws over its picture besides the joint handles: rectangles under the handles (the grid, the
/// guides, the camera's outline, the VFX handles' lines), discs (the VFX handles), rectangles over everything (the marquee).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub under: Vec<Quad>,
    pub discs: Vec<Disc>,
    pub over: Vec<Quad>,
}

/// The VFX panel's handles (today's `vfx-gizmos.mjs` `draw`): a dashed `#4eb8ff` line from the effect's centre to each
/// handle, then the handle, white with a 2 px `#087fcc` ring (radius 5.5), or `#109fff` and radius 7 while dragged.
/// `handles` are (centre, handle, dragged) in stage pixels.
pub fn vfx(handles: &[([f64; 2], [f64; 2], bool)], overlay: &mut Overlay) {
    let line = [0x4e as f32 / 255.0, 0xb8 as f32 / 255.0, 1.0, 1.0];
    for &(origin, point, _) in handles {
        let length = (point[0] - origin[0]).hypot(point[1] - origin[1]);
        if !length.is_finite() { continue; }
        // A one-pixel dashed line, 4 on and 4 off, as one-pixel squares along it.
        let steps = (length.ceil() as usize).min(4096);
        for step in 0..steps {
            if (step / 4) % 2 == 1 { continue; }
            let t = step as f64 / length.max(1.0);
            let at = [origin[0] + (point[0] - origin[0]) * t, origin[1] + (point[1] - origin[1]) * t];
            overlay.under.push(Quad { rect: [at[0] as f32 - 0.5, at[1] as f32 - 0.5, 1.0, 1.0], color: line });
        }
    }
    let ring = [0x08 as f32 / 255.0, 0x7f as f32 / 255.0, 0xcc as f32 / 255.0, 1.0];
    for &(_, point, dragged) in handles {
        let fill = if dragged { [0x10 as f32 / 255.0, 0x9f as f32 / 255.0, 1.0, 1.0] } else { [1.0, 1.0, 1.0, 1.0] };
        overlay.discs.push(Disc { at: point.map(|v| v as f32), radius: if dragged { 7.0 } else { 5.5 }, fill, ring, ring_width: 2.0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn off() -> Aids { Aids { grid: false, spacing: 40.0, opacity: 0.18, vertical: false, horizontal: false, x: 0.5, y: 0.75 } }

    #[test]
    fn the_grid_is_clipped_to_the_visible_canvas_and_coarsened_below_eight_pixels() {
        // A 960×540 canvas at scale 0.5 from (10, 20): 20 px cells, 48 + 1 columns, the last at the canvas's right edge excluded.
        let quads = aids(&Aids { grid: true, ..off() }, [10.0, 20.0, 480.0, 270.0], [960, 540], [1000.0, 600.0]);
        let columns: Vec<f32> = quads.iter().filter(|q| q.rect[2] == 1.0).map(|q| q.rect[0]).collect();
        assert_eq!(columns.first(), Some(&10.0));
        assert_eq!(columns[1] - columns[0], 20.0);
        assert!(columns.iter().all(|x| *x < 490.0));
        assert!(quads.iter().all(|q| q.color[3] == 0.18f32));
        // At scale 0.05 a 40 px cell is 2 px: coarsened to 8 px.
        let quads = aids(&Aids { grid: true, ..off() }, [0.0, 0.0, 48.0, 27.0], [960, 540], [1000.0, 600.0]);
        let columns: Vec<f32> = quads.iter().filter(|q| q.rect[3] > 1.0).map(|q| q.rect[0]).collect();
        assert_eq!(columns[1] - columns[0], 8.0);
        // A canvas off the stage draws no grid.
        assert!(aids(&Aids { grid: true, ..off() }, [2000.0, 0.0, 480.0, 270.0], [960, 540], [1000.0, 600.0]).is_empty());
    }

    #[test]
    fn guides_sit_at_their_fraction_of_the_canvas_and_hide_off_the_stage() {
        let quads = aids(&Aids { vertical: true, horizontal: true, ..off() }, [100.0, 50.0, 480.0, 270.0], [960, 540], [800.0, 400.0]);
        assert!(quads.iter().any(|q| q.rect[0] == 340.0 && q.rect[2] == 1.0));
        assert!(quads.iter().any(|q| q.rect[1] == 252.5 && q.rect[3] == 1.0));
        assert!(aids(&Aids { vertical: true, ..off() }, [900.0, 0.0, 480.0, 270.0], [960, 540], [800.0, 400.0]).is_empty());
    }

    #[test]
    fn the_camera_outline_is_dots_every_six_pixels_on_the_stage_only() {
        let corners = [[10.0, 10.0], [70.0, 10.0], [70.0, 40.0], [10.0, 40.0]];
        let quads = camera_outline(corners, [200.0, 200.0]);
        // Each dot is a white square under a red one; the top edge from x = 10 to 70 has 11 dots.
        let top: Vec<f32> = quads.iter().filter(|q| q.rect[2] == 3.0 && q.rect[1] == 8.5).map(|q| q.rect[0] + 1.5).collect();
        assert_eq!(top.first(), Some(&10.0));
        assert_eq!(top[1] - top[0], 6.0);
        assert_eq!(top.len(), 11);
        // An edge far off the stage draws nothing; a huge one only what is on the stage.
        assert!(camera_outline([[-900.0, -900.0], [-800.0, -900.0], [-800.0, -800.0], [-900.0, -800.0]], [200.0, 200.0]).is_empty());
        let huge = camera_outline([[-1e7, 50.0], [1e7, 50.0], [1e7, 1e7], [-1e7, 1e7]], [200.0, 200.0]);
        assert!(huge.len() < 200, "{}", huge.len());
    }

    #[test]
    fn a_marquee_is_a_fill_and_four_one_pixel_sides() {
        let quads = marquee([10.0, 20.0, 100.0, 50.0]);
        assert_eq!(quads.len(), 5);
        assert_eq!(quads[0].rect, [10.0, 20.0, 100.0, 50.0]);
        assert!((quads[0].color[3] - 0x14 as f32 / 255.0).abs() < 1e-6);
        assert!(quads[1..].iter().all(|q| q.rect[2] == 1.0 || q.rect[3] == 1.0));
    }
}
