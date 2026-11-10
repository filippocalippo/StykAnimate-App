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
    fn a_marquee_is_a_fill_and_four_one_pixel_sides() {
        let quads = marquee([10.0, 20.0, 100.0, 50.0]);
        assert_eq!(quads.len(), 5);
        assert_eq!(quads[0].rect, [10.0, 20.0, 100.0, 50.0]);
        assert!((quads[0].color[3] - 0x14 as f32 / 255.0).abs() < 1e-6);
        assert!(quads[1..].iter().all(|q| q.rect[2] == 1.0 || q.rect[3] == 1.0));
    }
}
