//! The CPU rasterizer against the GPU renderer on the same draw lists, by the app's
//! pixel-parity rule (D13, docs/engine/decisions/0013-app-parity-rule.md; never changed to
//! pass): no pixel differing by more than 32 levels together with all eight neighbours,
//! and a mean difference, not counting differences of two levels or less, of at most 0.25.
//! Repository documents with text, 3D faces, filter and generated effects and drawing cels,
//! framed as frame thumbnails are, and a box of picture faces (styk-draw `F_FACE`) in many views.
//! Skipped where no GPU adapter exists; `styk raster-parity` runs the whole corpus.

#[path = "../../styk-render/tests/support/face_scene.rs"]
mod face_scene;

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
