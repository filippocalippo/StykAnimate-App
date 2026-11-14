//! Times the operations `docs/BLOCKS.md` sets budgets for. It prints and asserts nothing about speed (a debug build on
//! a busy machine says little); see the times with
//! `cargo test --release -p styk-blocks --test suite -- timing:: --nocapture`.

use std::time::Instant;
use styk_blocks::*;

fn timed<T>(what: &str, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = run();
    println!("styk-blocks timing: {what}: {:.3} ms", start.elapsed().as_secs_f64() * 1e3);
    value
}

#[test]
fn time_a_fill_a_build_and_a_line() {
    // A million cells: 2,000 across and 500 down, in runs of 50 of changing blocks, with a hole to fill.
    let world = timed("build 1,000,000 cells in runs", || {
        let mut builder = Builder::new();
        for y in 0..500 {
            for run in 0..40 {
                builder.push_run(Cell::new(-1000 + run * 50, y - 250), 50, 1 + ((run + y) % 12) as u16).unwrap();
            }
        }
        builder.push_run(Cell::new(-1000, -251), 2000, 13).unwrap();
        builder.finish()
    });
    assert_eq!(world.filled(), 1_002_000);
    let stored = timed("to the stored form", || world.to_stored());
    let at: Vec<f64> = stored.at.iter().map(|&v| v as f64).collect();
    let cells: Vec<Vec<f64>> = stored.cells.iter().map(|c| c.cells().iter().map(|&v| v as f64).collect()).collect();
    let read = timed("from the stored form", || {
        World::from_stored(at.iter().copied(), cells.iter().map(|c| c.iter().copied()), MAX_VALUE).unwrap()
    });
    assert_eq!(read, world);

    // A 100 by 100 hole in it, walled by the blocks around it.
    let mut holed = world.clone();
    holed.clear_rect(CellRect { x0: 0, y0: 0, x1: 99, y1: 99 }).unwrap();
    let mut filled = holed.clone();
    let edit = timed("flood fill 10,000 cells", || filled.flood_fill(Cell::new(50, 50), 14, FILL_CAP).unwrap());
    assert_eq!(edit.cells_changed(), 10_000);
    timed("undo the fill", || filled.revert(&edit));
    assert_eq!(filled, holed);

    // A line of 1,000 cells dragged across the world, and carried into a later key that shares the rest.
    let grid = Grid::new(48, 0, 0).unwrap();
    let mut painted = world.clone();
    let line = timed("paint a line of 1,000 cells", || {
        painted
            .paint_path(&grid, &[(-600.0 * 48.0 + 24.0, -200.0 * 48.0 + 24.0), (-100.0 * 48.0, 300.0 * 48.0 - 1.0)], 15)
            .unwrap()
    });
    assert_eq!(
        grid.path_cells(&[(-600.0 * 48.0 + 24.0, -200.0 * 48.0 + 24.0), (-100.0 * 48.0, 300.0 * 48.0 - 1.0)])
            .unwrap()
            .len(),
        1000
    );
    let mut later = world.clone();
    later.set_cell(Cell::new(900, 0), 0).unwrap();
    timed("carry the line into a later key", || later.carry_edit(&line).unwrap());
    timed("compare a million-cell world with its edited copy", || world.changes_to(&painted).len());
}
