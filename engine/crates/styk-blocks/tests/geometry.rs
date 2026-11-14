//! Scene units and cells: the mapping every caller shares.

use crate::cell;
use styk_blocks::*;

/// The next float below `v`.
fn below(v: f64) -> f64 {
    if v > 0.0 {
        f64::from_bits(v.to_bits() - 1)
    } else if v == 0.0 {
        -f64::from_bits(1)
    } else {
        f64::from_bits(v.to_bits() + 1)
    }
}

#[test]
fn a_cell_size_outside_4_to_128_is_refused() {
    assert_eq!(Grid::new(3, 0, 0), Err(Error::CellSizeOutOfRange { cell: 3 }));
    assert_eq!(Grid::new(129, 0, 0), Err(Error::CellSizeOutOfRange { cell: 129 }));
    assert!(Grid::new(4, 0, 0).is_ok() && Grid::new(128, 0, 0).is_ok());
}

#[test]
fn a_point_maps_to_its_cell_exactly_on_both_sides_of_every_border() {
    let grid = Grid::new(16, 5, -3).unwrap();
    assert_eq!(grid.cell_at(5.0, -3.0), Some(cell(0, 0)));
    assert_eq!(grid.cell_at(below(5.0), below(-3.0)), Some(cell(-1, -1)));
    assert_eq!(grid.cell_at(20.999, 12.999), Some(cell(0, 0)));
    assert_eq!(grid.cell_at(21.0, 13.0), Some(cell(1, 1)));
    assert_eq!(grid.cell_at(-11.0, -19.0), Some(cell(-1, -1)));
    assert_eq!(grid.cell_at(below(-11.0), below(-19.0)), Some(cell(-2, -2)));
    // Every border, near zero and near the edges of the world, for every cell size: the border itself is in the cell
    // after it and the float just below it in the cell before, whatever the division rounds to.
    for size in [4, 7, 16, 48, 100, 128] {
        let grid = Grid::new(size, -37, 11).unwrap();
        let ks = (-300..300).chain(CELL_MIN..CELL_MIN + 300).chain(CELL_MAX - 300..=CELL_MAX);
        for k in ks {
            let x = -37.0 + k as f64 * size as f64;
            let y = 11.0 + k as f64 * size as f64;
            assert_eq!(grid.cell_at(x, y), Some(cell(k, k)), "size {size}, border {k}");
            assert_eq!(grid.cell_at(below(x), below(y)), Some(cell(k - 1, k - 1)), "size {size}, below border {k}");
            let rect = grid.cell_rect(cell(k, k));
            assert_eq!((rect.x, rect.y, rect.w), (x, y, size as f64));
        }
    }
    assert_eq!(grid.cell_at(f64::NAN, 0.0), None);
    assert_eq!(grid.cell_at(0.0, f64::INFINITY), None);
    assert_eq!(grid.cell_at(1e300, 0.0), None);
}

#[test]
fn a_chunk_covers_64_cells_in_scene_units() {
    let grid = Grid::new(48, 10, 20).unwrap();
    let rect = grid.chunk_rect(ChunkKey::new(-1, 2));
    assert_eq!(rect, Rect { x: 10.0 - 64.0 * 48.0, y: 20.0 + 128.0 * 48.0, w: 3072.0, h: 3072.0 });
    assert_eq!(grid.cell_at(rect.x, rect.y), Some(cell(-64, 128)));
}

#[test]
fn a_scene_rectangle_touches_the_cells_and_chunks_it_meets() {
    let grid = Grid::new(10, 0, 0).unwrap();
    let rect = Rect { x: -15.0, y: 5.0, w: 30.0, h: 10.0 };
    assert_eq!(grid.cells_in(rect), Some(CellRect { x0: -2, y0: 0, x1: 1, y1: 1 }));
    let flipped = Rect { x: 15.0, y: 15.0, w: -30.0, h: -10.0 };
    assert_eq!(grid.cells_in(flipped), grid.cells_in(rect));
    let view = Rect { x: -1.0, y: -1.0, w: 641.0, h: 1.0 };
    assert_eq!(grid.chunks_in(view), Some(ChunkRange { cx0: -1, cy0: -1, cx1: 1, cy1: 0 }));
    // Clamped to the world, or nothing when it misses the world.
    let everything = Rect { x: -1e300, y: -1e12, w: 2e300, h: 2e12 };
    assert_eq!(grid.cells_in(everything), Some(CellRect { x0: CELL_MIN, y0: CELL_MIN, x1: CELL_MAX, y1: CELL_MAX }));
    let beyond = Rect { x: 10.0 * (CELL_MAX as f64 + 2.0), y: 0.0, w: 50.0, h: 50.0 };
    assert_eq!(grid.cells_in(beyond), None);
    assert_eq!(grid.cells_in(Rect { x: f64::NAN, y: 0.0, w: 1.0, h: 1.0 }), None);
}

/// Whether the segment a–b meets the closed square `rect` (Liang–Barsky).
fn meets(a: (f64, f64), b: (f64, f64), rect: Rect) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = (b.0 - a.0, b.1 - a.1);
    for (p, q) in
        [(-d.0, a.0 - rect.x), (d.0, rect.x + rect.w - a.0), (-d.1, a.1 - rect.y), (d.1, rect.y + rect.h - a.1)]
    {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 { t0 = t0.max(t) } else { t1 = t1.min(t) }
        }
    }
    t0 <= t1 + 1e-12
}

#[test]
fn a_segment_walks_every_cell_it_crosses_without_holes() {
    let grid = Grid::new(16, 8, -8).unwrap();
    let segments = [
        ((0.0, 0.0), (300.0, 0.0)),
        ((0.0, 0.0), (0.0, -300.0)),
        ((-37.5, -30.25), (401.0, 133.0)),
        ((401.0, 133.0), (-37.5, -30.25)),
        ((8.0, -8.0), (8.0 + 160.0, -8.0 + 160.0)), // exactly through cell corners
        ((-1000.0, 5.0), (-999.0, 2000.0)),
        ((3.0, 3.0), (3.5, 3.5)), // within one cell
    ];
    for (a, b) in segments {
        let cells = grid.segment_cells(a, b).unwrap();
        assert_eq!(cells.first(), grid.cell_at(a.0, a.1).as_ref());
        assert_eq!(cells.last(), grid.cell_at(b.0, b.1).as_ref());
        for pair in cells.windows(2) {
            let step = (pair[1].x - pair[0].x).abs() + (pair[1].y - pair[0].y).abs();
            assert_eq!(step, 1, "{a:?} to {b:?}: {:?} then {:?}", pair[0], pair[1]);
        }
        for c in &cells {
            assert!(meets(a, b, grid.cell_rect(*c)), "{a:?} to {b:?} does not cross {c:?}");
        }
    }
}

#[test]
fn a_path_joins_its_segments_without_repeating_a_cell() {
    let grid = Grid::new(10, 0, 0).unwrap();
    let cells = grid.path_cells(&[(5.0, 5.0), (25.0, 5.0), (25.0, -15.0)]).unwrap();
    assert_eq!(cells, [cell(0, 0), cell(1, 0), cell(2, 0), cell(2, -1), cell(2, -2)]);
    assert_eq!(grid.path_cells(&[(-5.0, -5.0)]).unwrap(), [cell(-1, -1)]);
    assert!(grid.path_cells(&[]).unwrap().is_empty());
    let off = 10.0 * (CELL_MAX as f64 + 1.0);
    assert!(matches!(grid.path_cells(&[(0.0, 0.0), (off, 0.0)]), Err(Error::CellOutOfRange { .. })));
}
