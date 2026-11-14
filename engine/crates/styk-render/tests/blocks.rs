//! The GPU's store of chunks of block layers (styk-draw `K_BLOCKS`, `src/blocks.rs`): a chunk is uploaded once, by the
//! first frame that draws it, and kept across frames by its cell array's identity; a frame uploads only the chunks it
//! draws; an animated block changes rows, not cells, and uploads nothing; a full store makes room from the chunks drawn
//! least recently; another document's sprite texture, or a host short of memory, lets every chunk go. Every frame is
//! checked pixel by pixel against the world it draws (`support/block_scene.rs`). Needs a GPU (`support/gpu.rs`).

#[path = "support/gpu.rs"]
mod gpu;
#[path = "support/block_scene.rs"]
mod block_scene;

use std::sync::Arc;

use block_scene::*;
use styk_draw::{Blocks, DrawList, Group, Pass, BLOCK_CELLS, BLOCK_LIST_CHUNKS, NO_LAYER};
use styk_render::{read_frame, wgpu, Renderer, ViewParams};

const SIZE: [u32; 2] = [160, 120];

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let backends = wgpu::Backends::all() - wgpu::Backends::BROWSER_WEBGPU;
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    match gpu::device(&wgpu::Instance::new(descriptor), backends) {
        Ok((_, device, queue)) => Some((device, queue)),
        Err(reason) => {
            gpu::missing(&reason);
            None
        }
    }
}

/// A view of `SIZE` through `matrix` (world to pixels), over nothing.
fn view(matrix: [f64; 6]) -> ViewParams {
    ViewParams { matrix, artboard: [0.0, 0.0, SIZE[0] as f64, SIZE[1] as f64], clip_to_artboard: false, clear: [0.0; 4], zoom: matrix[0].hypot(matrix[1]), pan: [matrix[4], matrix[5]], stretch: 1.0, camera_view: false, camera_limit: styk_render::CAMERA_PREVIEW_LIMIT }
}

/// Upright at `zoom` pixels a unit, the world point `at` in the frame's centre.
fn looking_at(zoom: f64, at: [f64; 2]) -> [f64; 6] {
    [zoom, 0.0, 0.0, zoom, SIZE[0] as f64 / 2.0 - zoom * at[0], SIZE[1] as f64 / 2.0 - zoom * at[1]]
}

fn renderer(device: &wgpu::Device, queue: &wgpu::Queue) -> Renderer {
    let assets = assets();
    let mut renderer = Renderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.prepare_sprites(&assets);
    renderer.upload_images(&assets, &pictures());
    renderer
}

fn draw(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer, list: &Arc<DrawList>, matrix: [f64; 6]) -> Vec<u8> {
    renderer.set_list(list);
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, &view(matrix), SIZE);
    queue.submit([encoder.finish()]);
    read_frame(device, queue, renderer.frame_texture().expect("a frame")).2
}

/// The frame of `list` checked against the world (the animated block at `frame`), with what it showed.
fn checked(frame_pixels: &[u8], matrix: [f64; 6], frame: u32, what: &str) -> Checked {
    let checked = violations(frame_pixels, SIZE[0] as usize, matrix, &UPRIGHT, frame, false, 1.0 / 32.0);
    assert!(checked.failures.is_empty(), "{what}: {:#?}", &checked.failures[..checked.failures.len().min(5)]);
    assert!(checked.cells > 100, "{what}: {} pixels inside cells", checked.cells);
    checked
}

#[test]
fn a_chunk_is_uploaded_once_by_the_first_frame_that_draws_it() {
    let Some((device, queue)) = device() else { return };
    let chunks = chunks();
    let mut renderer = renderer(&device, &queue);
    // Deep inside chunk (1, 1), among patterned cells: that chunk alone is drawn and uploaded.
    let list = Arc::new(scene(&chunks, &UPRIGHT, 0, 2.0));
    let inside = looking_at(4.0, [120.0, 136.0]);
    checked(&draw(&device, &queue, &mut renderer, &list, inside), inside, 0, "inside chunk (1, 1)");
    assert_eq!((renderer.stats.block_uploads, renderer.stats.block_chunks), (1, 1), "the chunk the frame draws, only");
    // The same list again, and a list of the next animation frame (other palette rows, the same cell arrays): nothing.
    checked(&draw(&device, &queue, &mut renderer, &list, inside), inside, 0, "again");
    assert_eq!(renderer.stats.block_uploads, 0, "a chunk drawn before is kept");
    let next = Arc::new(scene(&chunks, &UPRIGHT, 1, 2.0));
    let shown = checked(&draw(&device, &queue, &mut renderer, &next, inside), inside, 1, "the next animation frame");
    assert_eq!(renderer.stats.block_uploads, 0, "an animated block changes rows, not cells");
    assert!(shown.cells > 1000);
    // Panned to where the four chunks meet: the other three come in.
    let seams = looking_at(4.0, [3.3, -2.1]);
    let shown = checked(&draw(&device, &queue, &mut renderer, &next, seams), seams, 1, "the seams");
    assert!(shown.solid > 1000, "the cross along the seams is checked: {} pixels", shown.solid);
    assert_eq!((renderer.stats.block_uploads, renderer.stats.block_chunks), (3, 4));
    // A gesture's list: chunk (1, 1) edited (a new array), the others shared: that one alone is uploaded, and shows the edit.
    let mut edited = *chunks[3];
    edited[2 * 64 + 4] = 0;
    let mut after = chunks.clone();
    after[3] = Arc::new(edited);
    let list = Arc::new(scene(&after, &UPRIGHT, 1, 2.0));
    let frame = draw(&device, &queue, &mut renderer, &list, seams);
    assert_eq!(renderer.stats.block_uploads, 1, "only the edited chunk");
    // Cell (4, 2) of chunk (1, 1) is the world's cell (4, 2): a block before, empty now.
    let centre = apply(&seams, [4.5 * CELL as f64, 2.5 * CELL as f64]).map(|v| v as usize);
    assert_eq!(&frame[(centre[1] * SIZE[0] as usize + centre[0]) * 4..][..4], &[0, 0, 0, 0], "the emptied cell draws nothing");
    assert_ne!(value(4, 2), 0, "it held a block");
}

#[test]
fn a_full_store_makes_room_from_the_chunks_drawn_least_recently() {
    let Some((device, queue)) = device() else { return };
    let mut renderer = renderer(&device, &queue);
    // A world of as many chunks as a list may name, each two units a side, every cell of chunk i holding the solid block or
    // the patterned one (both opaque): 64 by 64 chunks in the frame at once.
    let side = 2.0f32;
    let cells = |i: usize| -> Arc<[u16; BLOCK_CELLS]> { Arc::new([(i % 2) as u16 + 1; BLOCK_CELLS]) };
    let world = |chunks: &[Arc<[u16; BLOCK_CELLS]>]| -> Arc<DrawList> {
        let prims = (0..chunks.len())
            .map(|i| Blocks { o: [0.0, 0.0], u: [side, 0.0], v: [0.0, side], at: [(i % 64) as f32, (i / 64) as f32], chunk: i as u32, palette: PALETTE, count: BLOCKS as u32, mean_below: 0.0 }.record(0, 0xffff_ffff, 0))
            .collect::<Vec<_>>();
        let end = prims.len() as u32;
        Arc::new(DrawList {
            prims,
            paints: paints(0),
            blocks: chunks.iter().map(|c| c.clone().into()).collect(),
            groups: vec![Group { parent: 0, depth: 0, opacity: 1.0, bounds: [0.0, 0.0, 128.0, 128.0], layer: NO_LAYER }],
            passes: vec![Pass { depth: 0, start: 0, end }],
            ..Default::default()
        })
    };
    let all = looking_at(0.9, [64.0, 64.0]);
    let first: Vec<_> = (0..BLOCK_LIST_CHUNKS).map(cells).collect();
    draw(&device, &queue, &mut renderer, &world(&first), all);
    assert_eq!((renderer.stats.block_uploads, renderer.stats.block_chunks), (4096, 4096));
    assert_eq!(renderer.block_memory().1, styk_render::BLOCK_BUDGET, "the store at its largest: {} bytes", renderer.block_memory().1);
    // The first half alone, then as many new chunks: the new take the slots of the half drawn least recently (the second
    // half, drawn one frame before the first half), not of the first half.
    let (front, back) = first.split_at(2048);
    draw(&device, &queue, &mut renderer, &world(front), all);
    assert_eq!(renderer.stats.block_uploads, 0, "kept");
    let new: Vec<_> = (0..2048).map(|i| cells(i + 1)).collect();
    let frame = draw(&device, &queue, &mut renderer, &world(&new), all);
    assert_eq!((renderer.stats.block_uploads, renderer.stats.block_chunks), (2048, 4096), "the store stays within its budget");
    // Each new chunk draws in its slot: opaque, never a texel from outside a picture.
    for i in [0usize, 777, 2047] {
        let at = apply(&all, [((i % 64) as f64 + 0.5) * side as f64, ((i / 64) as f64 + 0.5) * side as f64]).map(|v| v as usize);
        let px = &frame[(at[1] * SIZE[0] as usize + at[0]) * 4..][..4];
        assert!(px[3] == 255 && px != POISON, "chunk {i} draws: {px:?}");
    }
    draw(&device, &queue, &mut renderer, &world(front), all);
    assert_eq!(renderer.stats.block_uploads, 0, "the half drawn more recently stayed");
    draw(&device, &queue, &mut renderer, &world(back), all);
    assert_eq!(renderer.stats.block_uploads, 2048, "the half drawn least recently made room");
}

#[test]
fn another_document_or_a_host_short_of_memory_lets_the_chunks_go() {
    let Some((device, queue)) = device() else { return };
    let chunks = chunks();
    let list = Arc::new(scene(&chunks, &UPRIGHT, 0, 2.0));
    let seams = looking_at(1.0, [0.0, 0.0]);
    let held = |device: &wgpu::Device| -> u64 {
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        device.generate_allocator_report().map_or(0, |r| r.allocations.iter().filter(|a| a.name == "styk block cells").map(|a| a.size).sum())
    };
    let mut renderer = renderer(&device, &queue);
    let none = renderer.block_memory();
    assert_eq!(none, (0, 64 * 64 * 2 * 2), "the table alone until a frame draws a chunk");
    draw(&device, &queue, &mut renderer, &list, seams);
    assert_eq!(renderer.block_memory(), (4, 2 * 512 * 512 * 2), "four chunks in two layers");
    let before = held(&device);
    // Another document's sprites.
    renderer.prepare_sprites(&assets());
    assert_eq!(renderer.block_memory(), none);
    assert!(held(&device) < before || before == 0, "the texture is let go of: {} bytes held, {before} before", held(&device));
    // Drawn again: the chunks come back (the pictures were let go of too: uploaded again).
    renderer.upload_images(&assets(), &pictures());
    checked(&draw(&device, &queue, &mut renderer, &list, seams), seams, 0, "after another document");
    assert_eq!(renderer.stats.block_uploads, 4);
    // A host short of memory.
    renderer.release_blocks();
    assert_eq!(renderer.block_memory(), none);
    checked(&draw(&device, &queue, &mut renderer, &list, seams), seams, 0, "after a release");
    assert_eq!(renderer.stats.block_uploads, 4);
}
