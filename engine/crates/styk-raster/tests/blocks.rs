//! Chunks of block layers on the CPU (styk-draw `K_BLOCKS`; the GPU and the two against each other: `gpu_parity.rs`):
//! the pictures a list's blocks draw from are the ones the rasterizer holds for it, a block whose picture is not held
//! draws its mean colour, and what drawing visible cells costs, on the processor and on a graphics card.

#[path = "../../styk-render/tests/support/block_scene.rs"]
mod block_scene;

use std::sync::Arc;
use std::time::Instant;

use block_scene::*;
use styk_draw::{Blocks, DrawList, Group, Pass, BLOCK_CELLS, NO_LAYER};
use styk_raster::{Edges, Images, Raster, ViewParams};

fn plain_view(matrix: [f64; 6], size: [u32; 2]) -> ViewParams {
    ViewParams { matrix, artboard: [0.0, 0.0, size[0] as f64, size[1] as f64], clip_to_artboard: false, clear: [0.0; 4], zoom: matrix[0].hypot(matrix[1]), pan: [matrix[4], matrix[5]], stretch: 1.0, camera_view: false, camera_limit: 2048.0 }
}

fn held() -> Images {
    let assets = assets();
    let mut images = Images::default();
    for picture in &pictures() {
        images.add(&assets, picture);
    }
    images
}

#[test]
fn the_pictures_a_list_samples_include_the_blocks_its_chunks_hold() {
    // (Which places they are: styk-draw's `DrawList::block_pictures`, which this takes.)
    let chunks = chunks();
    assert_eq!(Images::places(&scene(&chunks, &UPRIGHT, 0, 2.0)).len(), BLOCKS, "every block of the world");
    // A world of the solid block alone names its picture, not the palette's others.
    let solid: Vec<Arc<[u16; BLOCK_CELLS]>> = (0..4).map(|_| Arc::new([SOLID as u16 + 1; BLOCK_CELLS])).collect();
    assert_eq!(Images::places(&scene(&solid, &UPRIGHT, 0, 2.0)).len(), 1);
    assert!(Images::places(&DrawList::default()).is_empty());
}

#[test]
fn a_block_whose_picture_is_not_held_draws_its_mean_colour() {
    const SIZE: [u32; 2] = [160, 120];
    let chunks = chunks();
    let list = scene(&chunks, &UPRIGHT, 0, 2.0);
    let m = [3.0, 0.0, 0.0, 3.0, 80.0 - 3.0 * 4.5, 60.0 + 3.0 * 7.25];
    let none = styk_raster::render(&list, &Images::default(), &plain_view(m, SIZE), SIZE, Edges::Smooth).pixels;
    let checked = violations(&none, SIZE[0] as usize, m, &UPRIGHT, 0, true, 1.0 / 32.0);
    assert!(checked.failures.is_empty() && checked.cells > 2000, "the means without pictures: {:#?}", &checked.failures[..checked.failures.len().min(5)]);
    let all = styk_raster::render(&list, &held(), &plain_view(m, SIZE), SIZE, Edges::Smooth).pixels;
    let checked = violations(&all, SIZE[0] as usize, m, &UPRIGHT, 0, false, 1.0 / 32.0);
    assert!(checked.failures.is_empty() && checked.cells > 2000, "the texels with them: {:#?}", &checked.failures[..checked.failures.len().min(5)]);
}

#[test]
fn a_frame_of_blocks_drawn_in_bands_is_the_frame_drawn_whole() {
    const SIZE: [u32; 2] = [301, 173];
    let chunks = chunks();
    let images = held();
    let (sin, cos) = 0.47f64.sin_cos();
    for placement in [UPRIGHT, Placement::mapped([cos * 0.8, sin * 0.8, -sin * 1.1, cos * 1.1, 7.25, -3.5])] {
        let list = scene(&chunks, &placement, 0, 2.0);
        for (what, m) in views(&placement, SIZE, &[0.45, 1.7, 6.1]).iter().step_by(5) {
            let view = plain_view(*m, SIZE);
            let mut raster = Raster::new(Edges::Smooth);
            let whole = raster.render(&list, &images, &view, SIZE).pixels;
            let bands = raster.bands(&list, &view, &|| false).expect("not cancelled");
            for rows in [64, 23] {
                let mut out = Vec::new();
                let mut y0 = 0;
                while y0 < SIZE[1] {
                    let height = rows.min(SIZE[1] - y0);
                    out.extend(bands.render(&list, &images, &view, SIZE, y0, height, &|| false).expect("not cancelled").0.pixels);
                    y0 += height;
                }
                // A band's view moved up by its first row may round a pixel centre differently in single precision, so a pixel
                // at a texel's edge may take its neighbour: as many as a few, never a line.
                let differ = whole.chunks(4).zip(out.chunks(4)).filter(|(a, b)| a != b).count();
                assert!(differ <= 8, "{what}, bands of {rows}: {differ} pixels differ");
            }
        }
    }
}

/// A world of `w` by `h` visible cells filling a frame of 1,920 by 1,080 pixels.
fn visible(w: u32, h: u32) -> (DrawList, [f64; 6]) {
    let (cx, cy) = (w.div_ceil(64) as usize, h.div_ceil(64) as usize);
    let chunks: Vec<Arc<[u16; BLOCK_CELLS]>> = (0..cx * cy)
        .map(|i| {
            let (ox, oy) = ((i % cx) as i32 * 64, (i / cx) as i32 * 64);
            let mut cells = [0u16; BLOCK_CELLS];
            for (k, cell) in cells.iter_mut().enumerate() {
                *cell = value(ox + (k % 64) as i32 + 3, oy + (k / 64) as i32 + 3);
            }
            Arc::new(cells)
        })
        .collect();
    let prims: Vec<_> = (0..chunks.len())
        .map(|i| Blocks { o: [0.0, 0.0], u: [CHUNK, 0.0], v: [0.0, CHUNK], at: [(i % cx) as f32, (i / cx) as f32], chunk: i as u32, palette: PALETTE, count: BLOCKS as u32, mean_below: 2.0 }.record(0, 0xffff_ffff, 0))
        .collect();
    let end = prims.len() as u32;
    let list = DrawList {
        prims,
        paints: paints(0),
        blocks: chunks.into_iter().map(Into::into).collect(),
        groups: vec![Group { parent: 0, depth: 0, opacity: 1.0, bounds: [0.0, 0.0, 1e5, 1e5], layer: NO_LAYER }],
        passes: vec![Pass { depth: 0, start: 0, end }],
        ..Default::default()
    };
    let zoom = 1920.0 / (w as f64 * CELL as f64);
    (list, [zoom, 0.0, 0.0, zoom, 0.0, 0.0])
}

/// The median of `runs` timings of `f`, in milliseconds.
fn median(runs: usize, mut f: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[runs / 2]
}

/// Prints, and asserts nothing about speed: the time to draw 1,000, 20,000 and 200,000 visible cells in a frame of 1,920
/// by 1,080 pixels (45, 10 and 3.2 pixels a cell), on the processor whole and in bands of 64 rows on four threads (as the
/// stage draws without a graphics card), and on the first graphics card here (the time from encoding the frame to the
/// device being idle), beside the frame with nothing in it and with one picture over all of it, for scale. The targets the
/// feature was planned with: about 1, 5 and at most 25 ms on four workers on the processor; on a graphics card negligible,
/// at most 0.5 and at most 1 ms. Faster in a release build: `cargo test --release -p styk-raster --test blocks -- timing
/// --nocapture`.
#[test]
fn timing_of_visible_cells() {
    const SIZE: [u32; 2] = [1920, 1080];
    let images = held();
    let gpu = {
        use styk_render::wgpu;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }))
            .ok()
            .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
            .and_then(|adapter| {
                let name = format!("{:?} {}", adapter.get_info().backend, adapter.get_info().name);
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok().map(|(d, q)| (name, d, q))
            })
    };
    let measure = |list: &DrawList, view: &ViewParams| {
        let mut raster = Raster::new(Edges::Smooth);
        let whole = median(3, || {
            raster.render(list, &images, view, SIZE);
        });
        let bands = raster.bands(list, view, &|| false).expect("not cancelled");
        let threaded = median(3, || {
            let next = std::sync::atomic::AtomicU32::new(0);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| loop {
                        let y0 = next.fetch_add(64, std::sync::atomic::Ordering::Relaxed);
                        if y0 >= SIZE[1] {
                            break;
                        }
                        let _ = bands.render(list, &images, view, SIZE, y0, 64.min(SIZE[1] - y0), &|| false);
                    });
                }
            });
        });
        let card = gpu.as_ref().map(|(_, device, queue)| {
            use styk_render::{wgpu, Renderer};
            let assets = assets();
            let mut renderer = Renderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
            renderer.prepare_sprites(&assets);
            renderer.upload_images(&assets, &pictures());
            let frame = |renderer: &mut Renderer| {
                let mut encoder = device.create_command_encoder(&Default::default());
                renderer.render(&mut encoder, view, SIZE);
                queue.submit([encoder.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            };
            // The first frame uploads the chunks; the frames measured find them kept.
            renderer.set_list(&Arc::new(list.clone()));
            frame(&mut renderer);
            median(7, || frame(&mut renderer))
        });
        (whole, threaded, card)
    };
    let row = |what: &str, (whole, threaded, card): (f64, f64, Option<f64>)| {
        eprintln!("{what:>30} | {whole:>13.1} ms | {threaded:>17.1} ms | {}", card.map_or("not measured".to_string(), |ms| format!("{ms:.2} ms")));
    };
    eprintln!("{:>30} | processor, whole | processor, 4 threads | graphics card ({})", "visible cells", gpu.as_ref().map_or("none", |g| g.0.as_str()));
    for (w, h) in [(42, 24), (189, 106), (596, 336)] {
        let (list, m) = visible(w, h);
        row(&format!("{}", w * h), measure(&list, &plain_view(m, SIZE)));
    }
    // For scale: what the frame costs with nothing in it, and with one picture over all of it (nearest texels, opaque).
    let (cells, m) = visible(42, 24);
    let empty = DrawList { prims: Vec::new(), passes: vec![Pass { depth: 0, start: 0, end: 0 }], ..cells.clone() };
    row("nothing", measure(&empty, &plain_view(m, SIZE)));
    let e = &assets().atlas[PATTERN];
    let picture = styk_draw::Prim { kind: styk_draw::K_IMAGE, group: 0, color: 0xffff_ffff, paint: styk_draw::NO_PAINT, a: [0.0, 0.0, SIZE[0] as f32, 0.0], b: [0.0, SIZE[1] as f32, e.layer as f32, 0.0], c: e.uv() };
    let one = DrawList { prims: vec![picture], passes: vec![Pass { depth: 0, start: 0, end: 1 }], ..empty.clone() };
    row("one picture over the frame", measure(&one, &plain_view([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], SIZE)));
}
