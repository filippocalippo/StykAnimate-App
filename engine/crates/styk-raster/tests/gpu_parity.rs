//! The CPU rasterizer against the GPU renderer on the same draw lists, by the app's
//! pixel-parity rule (D13, docs/engine/decisions/0013-app-parity-rule.md; never changed to
//! pass): no pixel differing by more than 32 levels together with all eight neighbours,
//! and a mean difference, not counting differences of two levels or less, of at most 0.25.
//! Repository documents with text, 3D faces, filter and generated effects and drawing cels,
//! framed as frame thumbnails are, a box of picture faces (styk-draw `F_FACE`) and a world of chunks of blocks
//! (`K_BLOCKS`) in many views. Skipped where no GPU adapter exists; `styk raster-parity` runs the whole corpus.

#[path = "../../styk-render/tests/support/face_scene.rs"]
mod face_scene;
#[path = "../../styk-render/tests/support/block_scene.rs"]
mod block_scene;

use std::path::Path;
use std::sync::Arc;

use styk_eval::drawlist::{encode_with, DrawList, Overrides};
use styk_eval::vfx::generated::{self, Evaluate};
use styk_render::{read_frame, wgpu, Edges, Renderer, ViewParams};

struct Case {
    file: &'static str,
    tick: f64,
    size: [u32; 2],
}

const CASES: [Case; 6] = [
    Case { file: "engine/crates/styk-eval/tests/fixtures/spatial/mesh-instances.json", tick: 1.0, size: [512, 288] },
    Case { file: "engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json", tick: 0.0, size: [320, 160] },
    Case { file: "engine/crates/styk-eval/tests/fixtures/generators/smoke.json", tick: 12.0, size: [512, 288] },
    Case { file: "engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json", tick: 6.0, size: [320, 192] },
    Case { file: "engine/crates/styk-eval/tests/fixtures/generators/explosions.json", tick: 6.0, size: [512, 288] },
    Case { file: "engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", tick: 0.0, size: [96, 54] },
];

/// The frame of `case` and the view a frame thumbnail card shows it with (the canvas fitted
/// and centred through the scene camera, `styk_engine::thumbnails::card`).
fn frame(case: &Case) -> (styk_eval::eval::Prepared, styk_eval::assets::Assets, DrawList, ViewParams) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(case.file);
    let prepared = styk_eval::prepare(styk_eval::open(&path).unwrap_or_else(|e| panic!("{}: {e}", case.file)));
    let assets = styk_eval::assets::Assets::build(&prepared.doc);
    let frame = prepared.evaluate(case.tick);
    let scene = styk_eval::geometry::build(&prepared.doc, &frame);
    let batch = generated::build(&prepared, &frame, &scene, Some(case.tick), Some(&Evaluate), 1.0);
    let list = encode_with(&prepared.doc, &assets, &scene, &Overrides { generators: batch.as_ref(), ..Default::default() });
    let (cw, ch) = (prepared.doc.canvas[0] as f64, prepared.doc.canvas[1] as f64);
    let [w, h] = case.size.map(|v| v as f64);
    let zoom = (w / cw).min(h / ch);
    let pan = [(w - cw * zoom) / 2.0, (h - ch * zoom) / 2.0];
    let view = ViewParams {
        matrix: styk_eval::view::camera_matrix(&prepared.doc, scene.camera.as_ref(), zoom, pan),
        artboard: [pan[0], pan[1], pan[0] + cw * zoom, pan[1] + ch * zoom],
        clip_to_artboard: true,
        clear: [245.0 / 255.0, 245.0 / 255.0, 245.0 / 255.0, 1.0],
        zoom,
        pan,
        stretch: 1.0,
        camera_view: true,
        camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
    };
    (prepared, assets, list, view)
}

/// Solid pixels and the mean difference beyond two levels (D13).
fn d13(a: &[u8], b: &[u8], width: usize) -> (usize, f64) {
    let n = a.len() / 4;
    let height = n / width;
    let d: Vec<u8> = (0..n).map(|i| (0..4).map(|k| a[i * 4 + k].abs_diff(b[i * 4 + k])).max().unwrap()).collect();
    let mut solid = 0;
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            solid += usize::from((0..9).all(|k| d[(y + k / 3 - 1) * width + x + k % 3 - 1] > 32));
        }
    }
    (solid, d.iter().filter(|&&v| v > 2).map(|&v| v as f64).sum::<f64>() / n as f64 + 0.0)
}

#[test]
fn the_cpu_draws_what_the_gpu_draws() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })).expect("device");
    let mut failures = Vec::new();
    for case in &CASES {
        let (prepared, assets, list, view) = frame(case);
        let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
        renderer.prepare_sprites(&assets);
        renderer.upload_images(&assets, &styk_render::decode_images(&prepared.doc, &assets));
        renderer.set_list(&Arc::new(list.clone()));
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&mut encoder, &view, case.size);
        queue.submit([encoder.finish()]);
        let (_, _, gpu) = read_frame(&device, &queue, renderer.frame_texture().expect("a frame"));
        let cpu = styk_raster::render(&list, &styk_raster::decode_all(&prepared.doc, &assets), &view, case.size, styk_raster::Edges::Smooth).pixels;
        let (solid, mean) = d13(&gpu, &cpu, case.size[0] as usize);
        eprintln!("{} tick {} at {}×{}: {solid} solid pixels, mean {mean:.4}", case.file, case.tick, case.size[0], case.size[1]);
        if solid > 0 || mean > 0.25 {
            failures.push(format!("{} tick {}: {solid} solid pixels, mean {mean:.4}", case.file, case.tick));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A view of `size` pixels through `matrix` (world to pixels), over nothing.
fn plain_view(matrix: [f64; 6], size: [u32; 2]) -> ViewParams {
    ViewParams {
        matrix,
        artboard: [0.0, 0.0, size[0] as f64, size[1] as f64],
        clip_to_artboard: false,
        clear: [0.0; 4],
        zoom: matrix[0].hypot(matrix[1]),
        pan: [matrix[4], matrix[5]],
        stretch: 1.0,
        camera_view: false,
        camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
    }
}

/// Every GPU adapter here (every backend but the browser's) that gives a device.
fn adapters() -> Vec<(String, wgpu::Device, wgpu::Queue)> {
    let backends = wgpu::Backends::all() - wgpu::Backends::BROWSER_WEBGPU;
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let mut out = Vec::new();
    for adapter in pollster::block_on(instance.enumerate_adapters(backends)) {
        let info = adapter.get_info();
        if let Ok((device, queue)) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())) {
            out.push((format!("{:?} {} ({:?})", info.backend, info.name, info.device_type), device, queue));
        }
    }
    out
}

/// The frame of `list` through `view` on a GPU renderer holding the face scene's picture.
fn gpu_frame(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer, view: &ViewParams, size: [u32; 2]) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(&mut encoder, view, size);
    queue.submit([encoder.finish()]);
    read_frame(device, queue, renderer.frame_texture().expect("a frame")).2
}

/// A box's faces cut from one picture (styk-draw `F_FACE`) seen zoomed out and in, at fractional offsets, turned and
/// mirrored, on the CPU and on every GPU adapter here, with smooth and crisp edges: the three faces meet without a gap
/// (every pixel inside the box is opaque) and without a line of another colour (no texel from outside a face, which the
/// picture fills with green), a squeezed, a skewed and a mirrored face each show the texel under every pixel, and the
/// two renderers draw the same frames (D13). The faces' shared corners are the same `f32` points in their records.
#[test]
fn faces_meet_without_a_seam_and_the_cpu_draws_them_as_the_gpu_does() {
    const SIZE: [u32; 2] = [160, 120];
    let shape = face_scene::BOX;
    let faces = shape.faces();
    let list = Arc::new(face_scene::scene(&faces));
    let assets = face_scene::assets();
    let picture = face_scene::picture();
    let mut images = styk_raster::Images::default();
    images.add(&assets, &picture);
    let views = face_scene::views(&shape, SIZE);
    // Beyond a 32nd of a pixel of the box's outline, where vertices snapped to the GPU's 256th of a pixel may land.
    let margin = 1.0 / 32.0;
    let mut failures = Vec::new();
    let (mut inside, mut texels) = (0, 0);
    let mut check = |frame: &[u8], m: &[f64; 6], who: &str| {
        let checked = face_scene::violations(frame, SIZE[0] as usize, *m, &shape, &faces, margin);
        // Every view shows the faces whole or around their shared corner: each frame is judged on what it shows.
        assert!(checked.inside > 100 && checked.texels > 20, "{who}: {} pixels inside the box, {} texels compared", checked.inside, checked.texels);
        (inside, texels) = (inside + checked.inside, texels + checked.texels);
        failures.extend(checked.failures.into_iter().take(3).map(|v| format!("{who}: {v}")));
    };
    let mut cpu = Vec::new();
    for edges in [Edges::Smooth, Edges::Crisp] {
        for (what, m) in &views {
            let frame = styk_raster::render(&list, &images, &plain_view(*m, SIZE), SIZE, edges).pixels;
            check(&frame, m, &format!("CPU, {edges:?}, {what}"));
            cpu.push(frame);
        }
    }
    let gpus = adapters();
    let mut unlike = Vec::new();
    for (name, device, queue) in &gpus {
        for (e, edges) in [Edges::Smooth, Edges::Crisp].into_iter().enumerate() {
            let mut renderer = Renderer::with_edges(device, queue, wgpu::TextureFormat::Rgba8Unorm, edges);
            renderer.prepare_sprites(&assets);
            renderer.upload_images(&assets, [&picture]);
            renderer.set_list(&list);
            for (i, (what, m)) in views.iter().enumerate() {
                let frame = gpu_frame(device, queue, &mut renderer, &plain_view(*m, SIZE), SIZE);
                check(&frame, m, &format!("{name}, {edges:?}, {what}"));
                let (solid, mean) = d13(&frame, &cpu[e * views.len() + i], SIZE[0] as usize);
                if solid > 0 || mean > 0.25 {
                    unlike.push(format!("{name}, {edges:?}, {what}: against the CPU, {solid} solid pixels, mean {mean:.4}"));
                }
            }
        }
    }
    eprintln!("faces drawn in {} views on the CPU and on {:?}: {inside} pixels inside the box, {texels} texels compared", views.len(), gpus.iter().map(|g| &g.0).collect::<Vec<_>>());
    failures.extend(unlike);
    assert!(failures.is_empty(), "{} failures: {failures:#?}", failures.len());
}

/// A face is the image record it is to an onion skin (`F_TINT`: its coverage in the tint, at the tint's opacity), to an
/// isolation group (a translucent figure composited with its opacity) and to a group drawn on a raster of its own (as
/// artwork with effects is): both renderers draw all three as pictures.
#[test]
fn an_onion_skin_a_translucent_group_and_a_raster_layer_draw_faces_as_pictures() {
    use styk_draw::*;
    const SIZE: [u32; 2] = [176, 96];
    let shape = face_scene::BOX;
    // The box tinted orange at 60% (an onion skin), again moved right inside a group at half opacity, and again further
    // right inside a group drawn on a raster of its own.
    let moved = |dx: f32| face_scene::Box3 { o: [shape.o[0] + dx, shape.o[1]], ..shape };
    let tint = 0x9900_80ff;
    let bounds = [0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32];
    let composite = |group: u32, opacity: f64| Prim { kind: K_COMPOSITE, group: 0, color: rgba8([255, 255, 255], opacity), paint: NO_PAINT, a: bounds, b: [f32::from_bits(group), 0.0, 0.0, 0.0], c: [0.0; 4] };
    let mut prims = face_scene::records(&shape.faces(), 0, F_TINT, tint, 0);
    prims.extend([composite(1, 0.5), composite(2, 1.0)]);
    let root = prims.len() as u32;
    prims.extend(face_scene::records(&moved(50.0).faces(), 1, 0, 0xffff_ffff, 0));
    prims.extend(face_scene::records(&moved(110.0).faces(), 2, 0, 0xffff_ffff, 0));
    let end = prims.len() as u32;
    let list = Arc::new(DrawList {
        prims,
        paints: face_scene::rows(&shape.faces()),
        groups: vec![
            Group { parent: 0, depth: 0, opacity: 1.0, bounds, layer: NO_LAYER },
            Group { parent: 0, depth: 1, opacity: 0.5, bounds, layer: NO_LAYER },
            Group { parent: 0, depth: 1, opacity: 1.0, bounds: [120.0, 12.0, 166.0, 68.0], layer: 0 },
        ],
        passes: vec![Pass { depth: 1, start: root, end }, Pass { depth: 0, start: 0, end: root }],
        layers: vec![EffectLayer { effects: None, kind: LayerKind::Raster { bounds: [120.0, 12.0, 46.0, 56.0] } }],
        ..Default::default()
    });
    let assets = face_scene::assets();
    let picture = face_scene::picture();
    let mut images = styk_raster::Images::default();
    images.add(&assets, &picture);
    let view = plain_view([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], SIZE);
    // Inside the front of each (premultiplied): the tint at its opacity, as the coverage is whole; and a texel of the
    // picture (green-free, opaque) at half.
    let (x, y) = (24usize, 40usize);
    let a = 0x99 as f64 / 255.0;
    let tinted = [255.0 * a, 128.0 * a, 0.0, 255.0 * a];
    let check = |frame: &[u8], who: &str| {
        let pixel = |x: usize| -> [u8; 4] { frame[(y * SIZE[0] as usize + x) * 4..][..4].try_into().unwrap() };
        let onion = pixel(x);
        assert!(onion.iter().zip(tinted).all(|(&g, w)| (g as f64 - w).abs() <= 1.5), "{who}: the onion skin's face is its tint: {onion:?}");
        let grouped = pixel(x + 50);
        assert!(grouped[1] == 0 && grouped[3].abs_diff(128) <= 1, "{who}: the group's face at half opacity: {grouped:?}");
        let rastered = pixel(x + 110);
        assert!(rastered[1] == 0 && rastered[3] == 255, "{who}: the raster layer's face, opaque and of the face: {rastered:?}");
    };
    let cpu = styk_raster::render(&list, &images, &view, SIZE, Edges::Smooth).pixels;
    check(&cpu, "CPU");
    let gpus = adapters();
    for (name, device, queue) in &gpus {
        let mut renderer = Renderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
        renderer.prepare_sprites(&assets);
        renderer.upload_images(&assets, [&picture]);
        renderer.set_list(&list);
        let gpu = gpu_frame(device, queue, &mut renderer, &view, SIZE);
        check(&gpu, name);
        let (solid, mean) = d13(&gpu, &cpu, SIZE[0] as usize);
        assert!(solid == 0 && mean <= 0.25, "{name}: against the CPU, {solid} solid pixels, mean {mean:.4}");
    }
    eprintln!("drawn on the CPU and on {:?}", gpus.iter().map(|g| &g.0).collect::<Vec<_>>());
}

/// A face's colour multiplies its picture (styk-draw `F_FACE`): a piece of a broken block in its layer's shade and its block's
/// tint (docs/BLOCKS.md "Breaking, placing and drops"). Both renderers draw the faces of the box in a colour, at an opacity,
/// each texel of a face multiplied by it channel by channel, and draw the same frame (D13); white faces are drawn as before.
#[test]
fn a_faces_colour_multiplies_its_picture_on_both_renderers() {
    use styk_draw::*;
    const SIZE: [u32; 2] = [96, 80];
    let shape = face_scene::BOX;
    let faces = shape.faces();
    let colour = [200u8, 120, 60];
    let opacity = 0.8;
    let mut list = face_scene::scene(&faces);
    for p in &mut list.prims {
        p.color = rgba8(colour, opacity);
    }
    let list = Arc::new(list);
    let white = Arc::new(face_scene::scene(&faces));
    let assets = face_scene::assets();
    let picture = face_scene::picture();
    let mut images = styk_raster::Images::default();
    images.add(&assets, &picture);
    let view = plain_view([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], SIZE);
    // A pixel inside the front, away from its edges: the texel there times the colour, at the opacity (premultiplied).
    let (x, y) = (24usize, 40usize);
    let check = |coloured: &[u8], plain: &[u8], who: &str| {
        let pixel = |frame: &[u8]| -> [u8; 4] { frame[(y * SIZE[0] as usize + x) * 4..][..4].try_into().unwrap() };
        let (texel, got) = (pixel(plain), pixel(coloured));
        assert_eq!(texel[3], 255, "{who}: inside the front");
        for c in 0..3 {
            let want = texel[c] as f64 * colour[c] as f64 / 255.0 * opacity;
            assert!((got[c] as f64 - want).abs() <= 1.5, "{who}: channel {c} is {} for a texel of {} in a colour of {}: {got:?}", got[c], texel[c], colour[c]);
        }
        assert!((got[3] as f64 - 255.0 * opacity).abs() <= 1.5, "{who}: at its opacity: {got:?}");
    };
    let cpu = styk_raster::render(&list, &images, &view, SIZE, Edges::Smooth).pixels;
    let cpu_white = styk_raster::render(&white, &images, &view, SIZE, Edges::Smooth).pixels;
    check(&cpu, &cpu_white, "CPU");
    let gpus = adapters();
    for (name, device, queue) in &gpus {
        let mut renderer = Renderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
        renderer.prepare_sprites(&assets);
        renderer.upload_images(&assets, [&picture]);
        renderer.set_list(&list);
        let gpu = gpu_frame(device, queue, &mut renderer, &view, SIZE);
        renderer.set_list(&white);
        let gpu_white = gpu_frame(device, queue, &mut renderer, &view, SIZE);
        check(&gpu, &gpu_white, name);
        let (solid, mean) = d13(&gpu, &cpu, SIZE[0] as usize);
        assert!(solid == 0 && mean <= 0.25, "{name}: against the CPU, {solid} solid pixels, mean {mean:.4}");
        let (solid, mean) = d13(&gpu_white, &cpu_white, SIZE[0] as usize);
        assert!(solid == 0 && mean <= 0.25, "{name}: white faces against the CPU, {solid} solid pixels, mean {mean:.4}");
    }
    eprintln!("drawn on the CPU and on {:?}", gpus.iter().map(|g| &g.0).collect::<Vec<_>>());
}

/// The world of `block_scene`'s pictures for the CPU.
fn block_images() -> styk_raster::Images {
    let assets = block_scene::assets();
    let mut images = styk_raster::Images::default();
    for picture in &block_scene::pictures() {
        images.add(&assets, picture);
    }
    images
}

/// A GPU renderer covering edges as `edges` says, holding `block_scene`'s pictures.
fn block_renderer(device: &wgpu::Device, queue: &wgpu::Queue, edges: Edges) -> Renderer {
    let assets = block_scene::assets();
    let mut renderer = Renderer::with_edges(device, queue, wgpu::TextureFormat::Rgba8Unorm, edges);
    renderer.prepare_sprites(&assets);
    renderer.upload_images(&assets, &block_scene::pictures());
    renderer
}

/// Whether the world's cells draw their means through `matrix`, as both renderers decide it (the frame's world units a
/// pixel, `aa`, in single precision).
fn block_mean(list: &styk_draw::DrawList, matrix: &[f64; 6]) -> bool {
    let aa = 1.0 / ((matrix[0] * matrix[3] - matrix[1] * matrix[2]).abs().sqrt() as f32);
    list.prims[0].blocks().expect("a chunk").in_mean(aa)
}

/// The frame of `list` through `view` on `renderer`.
fn gpu_frame_of(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer, list: &Arc<styk_draw::DrawList>, view: &ViewParams, size: [u32; 2]) -> Vec<u8> {
    renderer.set_list(list);
    gpu_frame(device, queue, renderer, view, size)
}

/// A world of four chunks of blocks (styk-draw `K_BLOCKS`: a solid, a patterned, a translucent, an animated and a tinted
/// block, and empty cells) placed upright and in a turned and squeezed movieclip, seen zoomed out and in (from under two
/// pixels a cell, where cells draw their means, to 48), at fractional offsets, turned and mirrored, around the corner the
/// four chunks share and away from it, on the CPU and on every GPU adapter here (WebGL2's path included: the GL backend
/// reads the integer texture of cells), with smooth and crisp edges: every pixel inside a cell is the texel under its
/// centre (or its block's mean), an empty cell draws nothing, the solid cross along the seams shows no gap and no line of
/// another colour (no texel from outside a picture, which the atlas fills with green), and the two renderers draw the
/// same frames (D13).
#[test]
fn blocks_show_the_texel_under_every_pixel_meet_without_a_seam_and_the_cpu_draws_them_as_the_gpu_does() {
    const SIZE: [u32; 2] = [160, 120];
    let chunks = block_scene::chunks();
    let images = block_images();
    let (sin, cos) = 0.47f64.sin_cos();
    let placements = [("upright", block_scene::UPRIGHT), ("turned and squeezed", block_scene::Placement::mapped([cos * 0.8, sin * 0.8, -sin * 1.1, cos * 1.1, 7.25, -3.5]))];
    let margin = 1.0 / 32.0;
    let (mut cells, mut empty, mut solid, mut means) = (0, 0, 0, 0);
    let mut failures = Vec::new();
    let mut check = |frame: &[u8], m: &[f64; 6], placement: &block_scene::Placement, mean: bool, who: &str| {
        let checked = block_scene::violations(frame, SIZE[0] as usize, *m, placement, 0, mean, margin);
        assert!(checked.cells > 30, "{who}: {} pixels inside cells", checked.cells);
        (cells, empty, solid) = (cells + checked.cells, empty + checked.empty, solid + checked.solid);
        means += usize::from(mean);
        failures.extend(checked.failures.into_iter().take(3).map(|v| format!("{who}: {v}")));
    };
    let zooms = [0.45, 0.6, 1.0, 1.7, 4.3, 11.0];
    let mut cpu = Vec::new();
    for (name, placement) in &placements {
        let list = block_scene::scene(&chunks, placement, 0, styk_draw::BLOCK_MEAN_BELOW);
        for edges in [Edges::Smooth, Edges::Crisp] {
            for (what, m) in &block_scene::views(placement, SIZE, &zooms) {
                let frame = styk_raster::render(&list, &images, &plain_view(*m, SIZE), SIZE, edges).pixels;
                check(&frame, m, placement, block_mean(&list, m), &format!("CPU, {name}, {edges:?}, {what}"));
                cpu.push(frame);
            }
        }
    }
    let gpus = adapters();
    let mut unlike = Vec::new();
    let mut worst = (0usize, 0f64);
    for (gpu, device, queue) in &gpus {
        let mut at = 0;
        for (name, placement) in &placements {
            let list = Arc::new(block_scene::scene(&chunks, placement, 0, styk_draw::BLOCK_MEAN_BELOW));
            for edges in [Edges::Smooth, Edges::Crisp] {
                let mut renderer = block_renderer(device, queue, edges);
                renderer.set_list(&list);
                for (what, m) in &block_scene::views(placement, SIZE, &zooms) {
                    let frame = gpu_frame(device, queue, &mut renderer, &plain_view(*m, SIZE), SIZE);
                    check(&frame, m, placement, block_mean(&list, m), &format!("{gpu}, {name}, {edges:?}, {what}"));
                    let (solid, mean) = d13(&frame, &cpu[at], SIZE[0] as usize);
                    worst = (worst.0.max(solid), worst.1.max(mean));
                    if solid > 0 || mean > 0.25 {
                        unlike.push(format!("{gpu}, {name}, {edges:?}, {what}: against the CPU, {solid} solid pixels, mean {mean:.4}"));
                    }
                    at += 1;
                }
            }
        }
    }
    eprintln!("blocks drawn in {} frames on the CPU and on {:?}: {cells} pixels inside cells ({empty} empty), {solid} on the solid seams, {means} frames of means; against the CPU at worst {} solid pixels, mean {:.4}", cpu.len(), gpus.iter().map(|g| &g.0).collect::<Vec<_>>(), worst.0, worst.1);
    assert!(solid > 10_000 && empty > 1000 && means > 0, "the seams, empty cells and means were all seen");
    failures.extend(unlike);
    assert!(failures.is_empty(), "{} failures: {failures:#?}", failures.len());
}

/// The mean colours take over where a cell is smaller than the record's cutoff (two pixels): at 2.05 pixels a cell every
/// pixel inside a cell is a texel of its block (the patterned block has no texel of its mean's colour), at 1.95 every one
/// is its block's mean, on the CPU and on every adapter.
#[test]
fn cells_draw_their_blocks_mean_colours_below_two_pixels_and_their_texels_above() {
    const SIZE: [u32; 2] = [160, 120];
    let chunks = block_scene::chunks();
    let images = block_images();
    let list = Arc::new(block_scene::scene(&chunks, &block_scene::UPRIGHT, 0, 2.0));
    let gpus = adapters();
    let patterned = block_scene::shown_mean(block_scene::PATTERN, 0).map(|v| v.round() as u8);
    for (pixels, mean) in [(2.05, false), (1.95, true)] {
        let zoom = pixels / block_scene::CELL as f64;
        for (what, m) in block_scene::views(&block_scene::UPRIGHT, SIZE, &[zoom]).iter().filter(|(what, _)| what.contains("turn 0,")) {
            assert_eq!(block_mean(&list, m), mean, "{pixels} pixels a cell");
            let check = |frame: &[u8], who: &str| {
                let checked = block_scene::violations(frame, SIZE[0] as usize, *m, &block_scene::UPRIGHT, 0, mean, 1.0 / 32.0);
                assert!(checked.failures.is_empty(), "{who}, {pixels} pixels a cell, {what}: {:#?}", &checked.failures[..checked.failures.len().min(5)]);
                assert!(checked.cells > 200, "{who}: {} pixels inside cells", checked.cells);
                // The patterned block's mean colour shows at 1.95 pixels a cell, never at 2.05.
                let of_mean = frame.chunks(4).filter(|px| *px == patterned).count();
                assert_eq!(of_mean > 0, mean, "{who}, {pixels} pixels a cell: {of_mean} pixels of the patterned block's mean");
            };
            check(&styk_raster::render(&list, &images, &plain_view(*m, SIZE), SIZE, Edges::Smooth).pixels, "CPU");
            for (gpu, device, queue) in &gpus {
                let mut renderer = block_renderer(device, queue, Edges::Smooth);
                check(&gpu_frame_of(device, queue, &mut renderer, &list, &plain_view(*m, SIZE), SIZE), gpu);
            }
        }
    }
}

/// The mixed scene of [`blocks_figures_faces_and_a_translucent_group_draw_in_painter_order`]: its draw list and the pictures
/// both renderers hold (the blocks' and the faces' on one page).
mod mixed {
    use super::*;
    use styk_draw::*;
    use styk_eval::assets::AtlasEntry;

    /// Units along a cell; a chunk is 64 cells.
    pub const CELL: f32 = 4.0;
    /// Where the faces' picture lies in the atlas, below the blocks' (`block_scene::assets`).
    const FACE_AT: [u32; 2] = [1, 40];
    pub const BLACK: [u8; 3] = [0, 0, 0];
    pub const BLUE: [u8; 3] = [20, 40, 230];
    pub const RED: [u8; 3] = [220, 20, 20];

    /// The atlas: the blocks' pictures, then the faces' picture as entry `block_scene::BLOCKS`.
    pub fn assets() -> styk_eval::assets::Assets {
        let mut assets = block_scene::assets();
        assets.atlas.push(AtlasEntry { layer: 0, x: FACE_AT[0], y: FACE_AT[1], w: face_scene::W, h: face_scene::H, source_w: face_scene::W, source_h: face_scene::H, valid: true });
        assets
    }

    /// Every picture, decoded as the atlas holds it.
    pub fn pictures() -> Vec<styk_eval::assets::DecodedImage> {
        let mut pictures = block_scene::pictures();
        pictures.push(styk_eval::assets::DecodedImage { index: block_scene::BLOCKS as u32, ..face_scene::picture() });
        pictures
    }

    /// A chunk whose cells `x0..x1` by `y0..y1` (each pair a rectangle) hold `block` (a palette index): empty elsewhere.
    fn chunk(rects: &[([usize; 4], usize)]) -> BlockCells {
        let mut cells = [0u16; BLOCK_CELLS];
        for &([x0, y0, x1, y1], block) in rects {
            for y in y0..y1 {
                for x in x0..x1 {
                    cells[y * 64 + x] = block as u16 + 1;
                }
            }
        }
        Arc::new(cells).into()
    }

    /// The record of chunk `chunk` of the list, its world's corner at `corner`, upright, cells of [`CELL`] units.
    fn chunk_record(corner: [f32; 2], chunk: u32, group: u32, color: u32) -> Prim {
        let edge = CELL * 64.0;
        Blocks { o: corner, u: [edge, 0.0], v: [0.0, edge], at: [0.0, 0.0], chunk, palette: block_scene::PALETTE, count: block_scene::BLOCKS as u32, mean_below: BLOCK_MEAN_BELOW }.record(group, color, 0)
    }

    fn capsule(a: [f32; 4], half: f32, rgb: [u8; 3], group: u32) -> Prim {
        Prim { kind: K_CAPSULE, group, color: rgba8(rgb, 1.0), paint: NO_PAINT, a, b: [half, 0.0, 0.0, 0.0], c: [0.0; 4] }
    }

    /// In painter order, back to front: block layer A (a solid bar, x 56 to 88), a black figure across everything (y 34 to 46),
    /// a box of picture faces, block layer B (a solid bar over the figure, x 116 to 148; a bar over the faces, x 156 to 164; a
    /// patch of the block with transparent and translucent texels over the figure, x 180 to 196, y 32 to 48), a blue figure over
    /// B's bar (x 124 to 136), and a group at half opacity holding a red figure (y 95 to 105, x 0 to 64) under block layer D (a
    /// solid bar, x 16 to 32). Each layer is one chunk (cells of four units, so a cell is four pixels at zoom 1).
    pub fn list() -> DrawList {
        let white = 0xffff_ffff;
        let a = chunk(&[([4, 0, 12, 64], block_scene::SOLID)]);
        let b = chunk(&[([4, 0, 12, 64], block_scene::SOLID), ([14, 0, 16, 64], block_scene::SOLID), ([20, 8, 24, 12], block_scene::HOLES)]);
        let d = chunk(&[([0, 0, 4, 64], block_scene::SOLID)]);
        let mut paints = block_scene::paints(0);
        let face_rows = paints.len() as u32;
        let faces = face_scene::Box3 { o: [150.0, 120.0], ..face_scene::BOX }.faces();
        paints.extend(face_scene::rows(&faces));
        let picture = assets().atlas[block_scene::BLOCKS].uv();
        let mut prims = vec![chunk_record([40.0, 0.0], 0, 0, white), capsule([0.0, 40.0, 256.0, 40.0], 6.0, BLACK, 0)];
        prims.extend(face_scene::records(&faces, 0, 0, white, face_rows).into_iter().map(|p| Prim { c: picture, ..p }));
        prims.extend([chunk_record([100.0, 0.0], 1, 0, white), capsule([130.0, 0.0, 130.0, 192.0], 6.0, BLUE, 0)]);
        let bounds = [-1e4, -1e4, 1e4, 1e4];
        prims.push(Prim { kind: K_COMPOSITE, group: 0, color: rgba8([255, 255, 255], 0.5), paint: NO_PAINT, a: bounds, b: [f32::from_bits(1), 0.0, 0.0, 0.0], c: [0.0; 4] });
        let root = prims.len() as u32;
        prims.extend([capsule([0.0, 100.0, 64.0, 100.0], 5.0, RED, 1), chunk_record([16.0, 0.0], 2, 1, white)]);
        let end = prims.len() as u32;
        DrawList {
            prims,
            paints,
            blocks: vec![a, b, d],
            groups: vec![
                Group { parent: 0, depth: 0, opacity: 1.0, bounds, layer: NO_LAYER },
                Group { parent: 0, depth: 1, opacity: 0.5, bounds, layer: NO_LAYER },
            ],
            passes: vec![Pass { depth: 1, start: root, end }, Pass { depth: 0, start: 0, end: root }],
            ..Default::default()
        }
    }

    /// What painter order shows at points of the frame at zoom 1 (pixel, premultiplied RGBA, why).
    pub fn expected() -> Vec<([usize; 2], [f64; 4], &'static str)> {
        let solid = block_scene::texel(block_scene::SOLID, 0, 0, 0).map(f64::from);
        let opaque = |rgb: [u8; 3]| [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64, 255.0];
        let half = |c: [f64; 4]| c.map(|v| v / 2.0);
        let over = |top: [f64; 4], under: [f64; 4]| [0, 1, 2, 3].map(|k| top[k] + under[k] * (1.0 - top[3] / 255.0));
        vec![
            ([72, 40], opaque(BLACK), "a figure above a block layer hides its blocks"),
            ([72, 100], solid, "block layer A on its own"),
            ([120, 40], solid, "a block layer above a figure hides it"),
            ([130, 100], opaque(BLUE), "a figure above block layer B"),
            ([182, 38], opaque(BLACK), "a transparent texel of a block shows the figure behind it"),
            ([180, 38], block_scene::texel(block_scene::HOLES, 0, 2, 10).map(f64::from), "an opaque texel of the same block hides it"),
            ([160, 140], solid, "a block layer above a face hides it"),
            ([24, 40], over(half(solid), opaque(BLACK)), "a translucent group's blocks over the figure"),
            ([24, 100], half(solid), "inside the group, its blocks over its figure, at half opacity"),
            ([8, 100], half(opaque(RED)), "the group's figure at half opacity"),
        ]
    }
}

/// Block layers between figures, faces and a translucent group ([`mixed::list`]) draw in painter order, on the CPU and on
/// every GPU adapter here: a block layer above a figure hides the figure where a block is, a figure between two block
/// layers is between them, a transparent texel of a block shows what is behind it, and a group at half opacity holding a
/// figure under its blocks composites them at its place. Seen at zoom 1 (where each of those is checked at a pixel) and
/// zoomed out to mean colours, zoomed in, at fractional offsets and turned, with smooth and crisp edges, the GPU's frames
/// match the CPU's (D13). `STYK_BLOCK_ORDER_PICTURES=<folder>` writes the frames at zoom 1.
#[test]
fn blocks_figures_faces_and_a_translucent_group_draw_in_painter_order() {
    const SIZE: [u32; 2] = [256, 192];
    let list = Arc::new(mixed::list());
    let assets = mixed::assets();
    let mut images = styk_raster::Images::default();
    for picture in &mixed::pictures() {
        images.add(&assets, picture);
    }
    let (sin, cos) = 0.4f64.sin_cos();
    let views: [(&str, [f64; 6]); 5] = [
        ("zoom 1", [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        ("zoom 0.45 (mean colours)", [0.45, 0.0, 0.0, 0.45, 70.25, 52.5]),
        // No edge of a figure on a pixel's centre: with crisp edges that is a tie the renderers may take either way (WARP does).
        ("zoom 1.7", [1.7, 0.0, 0.0, 1.7, -89.37, -67.83]),
        ("zoom 3.3", [3.3, 0.0, 0.0, 3.3, -294.5, -221.25]),
        ("turned, zoom 1.3", [cos * 1.3, sin * 1.3, -sin * 1.3, cos * 1.3, 60.4, -40.6]),
    ];
    let pictures = std::env::var_os("STYK_BLOCK_ORDER_PICTURES").map(std::path::PathBuf::from);
    let save = |frame: &[u8], name: &str| {
        if let Some(folder) = &pictures {
            std::fs::create_dir_all(folder).expect("the pictures' folder");
            let file = folder.join(format!("{}.png", name.replace(|c: char| !c.is_ascii_alphanumeric(), "-")));
            image::save_buffer(&file, frame, SIZE[0], SIZE[1], image::ExtendedColorType::Rgba8).expect("a picture");
        }
    };
    let mut failures = Vec::new();
    let probe = |frame: &[u8], who: &str| -> Vec<String> {
        let mut wrong = Vec::new();
        for ([x, y], want, why) in mixed::expected() {
            let got = &frame[(y * SIZE[0] as usize + x) * 4..][..4];
            if got.iter().zip(want).any(|(&g, w)| (g as f64 - w).abs() > 1.5) {
                wrong.push(format!("{who} at ({x}, {y}): {why}: {got:?}, painter order gives {want:?}"));
            }
        }
        wrong
    };
    let mut cpu = Vec::new();
    for edges in [Edges::Smooth, Edges::Crisp] {
        for (what, m) in &views {
            let frame = styk_raster::render(&list, &images, &plain_view(*m, SIZE), SIZE, edges).pixels;
            if *what == "zoom 1" {
                failures.extend(probe(&frame, &format!("CPU, {edges:?}")));
                save(&frame, &format!("cpu {edges:?}"));
            }
            cpu.push(frame);
        }
    }
    let gpus = adapters();
    let mut worst = (0usize, 0f64);
    for (gpu, device, queue) in &gpus {
        let mut at = 0;
        for edges in [Edges::Smooth, Edges::Crisp] {
            let mut renderer = Renderer::with_edges(device, queue, wgpu::TextureFormat::Rgba8Unorm, edges);
            renderer.prepare_sprites(&assets);
            renderer.upload_images(&assets, &mixed::pictures());
            renderer.set_list(&list);
            for (what, m) in &views {
                let frame = gpu_frame(device, queue, &mut renderer, &plain_view(*m, SIZE), SIZE);
                if *what == "zoom 1" {
                    failures.extend(probe(&frame, &format!("{gpu}, {edges:?}")));
                    save(&frame, &format!("gpu {gpu} {edges:?}"));
                }
                let (solid, mean) = d13(&frame, &cpu[at], SIZE[0] as usize);
                worst = (worst.0.max(solid), worst.1.max(mean));
                if solid > 0 || mean > 0.25 {
                    failures.push(format!("{gpu}, {edges:?}, {what}: against the CPU, {solid} solid pixels, mean {mean:.4}"));
                }
                at += 1;
            }
        }
    }
    eprintln!("drawn on the CPU and on {:?}; worst against the CPU: {} solid pixels, mean {:.4}", gpus.iter().map(|g| &g.0).collect::<Vec<_>>(), worst.0, worst.1);
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A chunk of blocks is the record it is to an onion skin (`F_TINT`: each cell's coverage in the tint, at the tint's
/// opacity), to an isolation group (a translucent figure composited with its opacity) and to a group drawn on a raster of
/// its own (as artwork with effects is): both renderers draw all three as they draw a chunk.
#[test]
fn an_onion_skin_a_translucent_group_and_a_raster_layer_draw_chunks_of_blocks() {
    use styk_draw::*;
    const SIZE: [u32; 2] = [620, 220];
    // Chunk (1, 1) of the world at half its size (cells of two units), three times side by side.
    let at = |k: usize| [10.0 + k as f64 * 135.0, 10.0];
    let placement = |k: usize| block_scene::Placement::mapped([0.5, 0.0, 0.0, 0.5, at(k)[0], at(k)[1]]);
    let tint = 0x9900_80ff;
    let chunk = |k: usize, group: u32, color: u32, flags: u32| placement(k).records(group, color, flags, 2.0)[3];
    let bounds = [0.0, 0.0, SIZE[0] as f32, SIZE[1] as f32];
    let composite = |group: u32, opacity: f64| Prim { kind: K_COMPOSITE, group: 0, color: rgba8([255, 255, 255], opacity), paint: NO_PAINT, a: bounds, b: [f32::from_bits(group), 0.0, 0.0, 0.0], c: [0.0; 4] };
    let mut prims = vec![chunk(0, 0, tint, F_TINT), composite(1, 0.5), composite(2, 1.0)];
    let root = prims.len() as u32;
    prims.extend([chunk(1, 1, 0xffff_ffff, 0), chunk(2, 2, 0xffff_ffff, 0)]);
    let end = prims.len() as u32;
    let raster = [at(2)[0] - 2.0, at(2)[1] - 2.0, 132.0, 132.0];
    let chunks = block_scene::chunks();
    let list = Arc::new(DrawList {
        prims,
        paints: block_scene::paints(0),
        blocks: block_scene::blocks(&chunks),
        groups: vec![
            Group { parent: 0, depth: 0, opacity: 1.0, bounds, layer: NO_LAYER },
            Group { parent: 0, depth: 1, opacity: 0.5, bounds, layer: NO_LAYER },
            Group { parent: 0, depth: 1, opacity: 1.0, bounds: [raster[0] as f32, raster[1] as f32, (raster[0] + raster[2]) as f32, (raster[1] + raster[3]) as f32], layer: 0 },
        ],
        passes: vec![Pass { depth: 1, start: root, end }, Pass { depth: 0, start: 0, end: root }],
        layers: vec![EffectLayer { effects: None, kind: LayerKind::Raster { bounds: raster } }],
        ..Default::default()
    });
    let view = plain_view([1.5, 0.0, 0.0, 1.5, 0.0, 0.0], SIZE);
    // Chunk (1, 1) starts at the world's cell (0, 0), which `placement(k)` puts at `at(k)`, two units a cell. In each copy
    // the middle of cell (3, 2) (the solid block); in the onion skin also cell (7, 7) (empty).
    let pixel_of = |k: usize, cell: [f64; 2], frac: [f64; 2]| [((at(k)[0] + (cell[0] + frac[0]) * 2.0) * 1.5) as usize, ((at(k)[1] + (cell[1] + frac[1]) * 2.0) * 1.5) as usize];
    assert_eq!(block_scene::value(3, 2), block_scene::SOLID as u16 + 1);
    assert_eq!(block_scene::value(7, 7), 0);
    let a = 0x99 as f64 / 255.0;
    let tinted = [255.0 * a, 128.0 * a, 0.0, 255.0 * a];
    let solid = block_scene::texel(block_scene::SOLID, 0, 0, 0);
    let check = |frame: &[u8], who: &str| {
        let pixel = |p: [usize; 2]| -> [u8; 4] { frame[(p[1] * SIZE[0] as usize + p[0]) * 4..][..4].try_into().unwrap() };
        let onion = pixel(pixel_of(0, [3.0, 2.0], [0.5, 0.5]));
        assert!(onion.iter().zip(tinted).all(|(&g, w)| (g as f64 - w).abs() <= 1.5), "{who}: the onion skin's solid cell is its tint: {onion:?}");
        assert_eq!(pixel(pixel_of(0, [7.0, 7.0], [0.5, 0.5])), [0; 4], "{who}: an empty cell of the onion skin");
        let grouped = pixel(pixel_of(1, [3.0, 2.0], [0.5, 0.5]));
        assert!(grouped.iter().zip(solid).all(|(&g, w)| (g as f64 - w as f64 / 2.0).abs() <= 1.0), "{who}: the group's solid cell at half opacity: {grouped:?}");
        let rastered = pixel(pixel_of(2, [3.0, 2.0], [0.5, 0.5]));
        assert!(rastered.iter().zip(solid).all(|(&g, w)| g.abs_diff(w) <= 1), "{who}: the raster layer's solid cell: {rastered:?}");
    };
    let images = block_images();
    let cpu = styk_raster::render(&list, &images, &view, SIZE, Edges::Smooth).pixels;
    check(&cpu, "CPU");
    let gpus = adapters();
    for (name, device, queue) in &gpus {
        let mut renderer = block_renderer(device, queue, Edges::Smooth);
        let gpu = gpu_frame_of(device, queue, &mut renderer, &list, &view, SIZE);
        check(&gpu, name);
        let (solid, mean) = d13(&gpu, &cpu, SIZE[0] as usize);
        assert!(solid == 0 && mean <= 0.25, "{name}: against the CPU, {solid} solid pixels, mean {mean:.4}");
    }
    eprintln!("drawn on the CPU and on {:?}", gpus.iter().map(|g| &g.0).collect::<Vec<_>>());
}
