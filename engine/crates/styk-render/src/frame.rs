//! One frame: isolation layer passes by round and depth, then the frame pass.

use styk_draw::K_COMPOSITE;
use styk_eval::drawlist::layer_effects;

use crate::effects::executor::{Executor, Frame, Run};
use crate::effects::recipe::Placement;
use crate::effects::{self, plan, recipe, Slot};
use std::sync::Arc;
use crate::isolation::{page_size, plan_rounds};
use crate::resources::{buffer, GpuGroup, GpuView};
use crate::shading::Shading;
use crate::{Renderer, Stats, ViewParams, FORMAT, UNIFORM_STRIDE};

/// Effect pipelines a frame on WebGL2 creates (each compiles on the interface thread, tens of milliseconds).
const EFFECT_COMPILES_PER_FRAME: u32 = 1;

/// One effect run of a frame: a filtered group's layer at `at` on `page` of its depth's atlas.
struct Work {
    group: usize,
    round: usize,
    depth: u32,
    page: u32,
    at: [u32; 2],
    size: [u32; 2],
    run: Run,
}

/// A single, owned rendering plan. Admission observes this plan; rendering consumes
/// it without repeating placement, isolation or effect planning. Keep renderer
/// configuration unchanged until consumption (sprite uploads may run meanwhile).
pub struct FramePlan {
    pub(crate) list: Arc<styk_draw::DrawList>,
    pub(crate) view: ViewParams,
    pub(crate) size: [u32; 2],
    pub(crate) planned: Vec<plan::Placement>,
    pub(crate) page: [u32; 2],
    pub(crate) rounds: Vec<crate::isolation::Round>,
    work: Vec<Work>,
    pub(crate) records: Vec<recipe::Uniform>,
    /// Bytes of the textures the effect runs need at once (`Placement::bytes`).
    pub(crate) effect_bytes: u64,
}

/// The runs of `range` of `list`'s primitives that can reach the part `rect` (output pixels `[x, y, width, height]`) through `matrix`: those whose
/// rectangle ([`styk_eval::drawlist::prim_bounds`]) grown by the antialiasing fringe meets it, and those whose reach is not known, in order.
fn part_runs(list: &styk_draw::DrawList, range: std::ops::Range<u32>, matrix: [f64; 6], rect: [u32; 4]) -> Vec<(u32, u32)> {
    // The fringe a shape is drawn with (`prim.wgsl`: one and a half pixels), and room for the rounding of corners.
    const FRINGE: f64 = 3.0;
    let part = [rect[0] as f64 - FRINGE, rect[1] as f64 - FRINGE, (rect[0] + rect[2]) as f64 + FRINGE, (rect[1] + rect[3]) as f64 + FRINGE];
    let reaches = |p: &styk_draw::Prim| {
        let Some(b) = styk_eval::drawlist::prim_bounds(p) else { return true };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for [x, y] in [[b[0], b[1]], [b[2], b[1]], [b[0], b[3]], [b[2], b[3]]] {
            let (px, py) = (matrix[0] * x + matrix[2] * y + matrix[4], matrix[1] * x + matrix[3] * y + matrix[5]);
            (x0, y0, x1, y1) = (x0.min(px), y0.min(py), x1.max(px), y1.max(py));
        }
        x1 >= part[0] && y1 >= part[1] && x0 <= part[2] && y0 <= part[3]
    };
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for at in range {
        if !reaches(&list.prims[at as usize]) {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.1 == at => run.1 = at + 1,
            _ => runs.push((at, at + 1)),
        }
    }
    runs
}

/// The pipelines that clear the camera rectangle (`knockout.wgsl`) for one sample count: for a frame pass without a depth buffer and
/// for one with it (index 1), each made with the first frame that needs it; the shader, the uniform and the bind group they share.
pub(crate) struct Knockouts {
    samples: u32,
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    pipelines: [Option<wgpu::RenderPipeline>; 2],
    buffer: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

/// What the frame in the output was drawn of, for a frame drawn again in a part of it ([`Renderer::redraw_within`]): the next frame is
/// drawn in a part only when all of this is the same (the view, the target and how it is painted, the list's background).
#[derive(Clone, PartialEq)]
pub(crate) struct KeptFrame {
    size: [u32; 2],
    samples: u32,
    view: [u64; 17],
    flags: [bool; 3],
    orientation: Option<[u64; 6]>,
    paint_context: crate::paint::PaintContext,
    drawing_grid: crate::DrawingGrid,
    background_prims: u32,
}

impl KeptFrame {
    fn of(renderer: &Renderer, view: &ViewParams, size: [u32; 2], list: &styk_draw::DrawList) -> KeptFrame {
        let mut bits = [0u64; 17];
        for (to, value) in bits.iter_mut().zip(view.matrix.iter().chain(&view.artboard).chain(&view.clear).chain([&view.zoom, &view.pan[0], &view.pan[1]])) {
            *to = value.to_bits();
        }
        bits[16] = view.stretch.to_bits() ^ view.camera_limit.to_bits().rotate_left(1);
        KeptFrame {
            size,
            samples: renderer.samples,
            view: bits,
            flags: [view.clip_to_artboard, view.camera_view, renderer.shading_on],
            orientation: renderer.orientation.map(|m| m.map(f64::to_bits)),
            paint_context: renderer.paint_context,
            drawing_grid: renderer.drawing_grid,
            background_prims: list.background_prims,
        }
    }
}

impl Renderer {
    /// Keeps each frame's multisampled picture after it is resolved (`true`), so that a frame that differs from the one before it in a
    /// part can be drawn in that part alone ([`Renderer::redraw_within`]). The stage keeps its frames; an export draws each frame whole.
    pub fn set_keep_frames(&mut self, keep: bool) {
        self.keep_frames = keep;
        if !keep {
            self.kept = None;
        }
    }

    /// Says that the next frame rendered differs from the frame rendered last only inside `rect` (output pixels `[x0, y0, x1, y1]`):
    /// the same view and size, and the same list but in primitives that lie inside `rect` before and after, over pictures that changed
    /// only there. The renderer then draws that part alone where it can (a frame kept, a list without isolation groups, effects, faces,
    /// light or glyphs), and the whole frame otherwise. The pixels are the same either way: the part is cleared and every primitive is
    /// drawn into it in its order, so each pixel there takes all its samples as a whole frame gives them, and every pixel outside keeps
    /// the ones it had. Forgotten after the next frame.
    pub fn redraw_within(&mut self, rect: [f64; 4]) {
        self.within = Some(rect);
    }

    /// Whether the last frame rendered was drawn in a part of it ([`Renderer::redraw_within`]).
    pub fn drew_part(&self) -> bool {
        self.stats.part
    }

    /// The frame kept is not what the next frame would be drawn over any more: pictures it sampled changed.
    pub(crate) fn forget_kept(&mut self) {
        self.kept = None;
    }

    /// The pipeline that clears the camera rectangle to the view's clear colour (`knockout.wgsl`) and its bind group, written for
    /// this frame: the rectangle is the camera image's shown part mapped onto the target (`record`: the image's group record).
    /// `depth`: the frame pass it draws in has a depth buffer (it holds faces of a depth run), whose pipelines must say so; the
    /// clear neither tests nor writes depth there.
    fn knockout(&mut self, view: &ViewParams, size: [u32; 2], record: &[f32; effects::GROUP_FLOATS], depth: bool) -> (wgpu::RenderPipeline, wgpu::BindGroup) {
        if self.knockout.as_ref().is_none_or(|k| k.samples != self.samples) {
            let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk knockout"), source: wgpu::ShaderSource::Wgsl(include_str!("knockout.wgsl").into()) });
            let bind_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("styk knockout"),
                entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(48) }, count: None }],
            });
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("styk knockout"), bind_group_layouts: &[Some(&bind_layout)], immediate_size: 0 });
            let buffer = buffer(&self.device, "styk knockout", 48, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("styk knockout"), layout: &bind_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
            self.knockout = Some(Knockouts { samples: self.samples, module, layout, pipelines: [None, None], buffer, bind });
        }
        let (device, samples) = (&self.device, self.samples);
        let Knockouts { module, layout, pipelines, buffer, bind, .. } = self.knockout.as_mut().expect("made above");
        let pipeline = pipelines[usize::from(depth)].get_or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("styk knockout"),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_knockout"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth.then(|| wgpu::DepthStencilState {
                    format: crate::pipeline::DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_knockout"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let p = [record[12], record[13], record[14], record[15], record[16], record[17]].map(f64::from);
        let s = [record[20], record[21], record[22], record[23]].map(f64::from);
        let clip = |[x, y]: [f64; 2]| {
            let q = styk_eval::view::apply(p, [x, y]);
            [(q[0] / size[0] as f64 * 2.0 - 1.0) as f32, (1.0 - q[1] / size[1] as f64 * 2.0) as f32]
        };
        let corners = [clip([s[0], s[1]]), clip([s[2], s[1]]), clip([s[2], s[3]]), clip([s[0], s[3]])];
        let data: [f32; 12] = [corners[0][0], corners[0][1], corners[1][0], corners[1][1], corners[2][0], corners[2][1], corners[3][0], corners[3][1], view.clear[0] as f32, view.clear[1] as f32, view.clear[2] as f32, view.clear[3] as f32];
        self.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&data));
        (pipeline.clone(), bind.clone())
    }

    /// The pipeline that clears a part of the frame: a triangle over the target, under the part's scissor ([`Renderer::redraw_within`]).
    fn clear_part_pipeline(&mut self) -> wgpu::RenderPipeline {
        if let Some((samples, pipeline)) = &self.clear_part
            && *samples == self.samples
        {
            return pipeline.clone();
        }
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk clear part"), source: wgpu::ShaderSource::Wgsl(include_str!("clear.wgsl").into()) });
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("styk clear part"), bind_group_layouts: &[], immediate_size: 0 });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("styk clear part"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_clear"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: self.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_clear"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.clear_part = Some((self.samples, pipeline.clone()));
        pipeline
    }
}

/// Receipt of the composite operations just encoded for one owning target.
/// Uses the same published shader group record; no document/effect scan or
/// pixel readback. Opacity-zero, unplaced and clipped sources are not consumed.
fn consume_gpu_sources(prims: &[styk_draw::Prim], placed: &[GpuGroup], sources: &mut [bool], page: Option<u32>, root_clip: Option<[f32;4]>) {
    for p in prims {
        if p.kind & 255 != K_COMPOSITE || p.color >> 24 == 0 { continue; }
        let parent = p.group as usize;
        let child = p.b[0].to_bits() as usize;
        if !sources.get(child).copied().unwrap_or(false) { continue; }
        let Some(child) = placed.get(child).map(|g| g.0) else { continue };
        if child[6] < 0.0 || child[22] <= child[20] || child[23] <= child[21]
            || child[12]*child[15]-child[13]*child[14] == 0.0 { continue; }
        let clip = if parent == 0 { root_clip } else {
            let Some(group) = placed.get(parent).map(|g| g.0) else { continue };
            if page != Some(group[6] as u32) || group[6] < 0.0 { continue; }
            Some([group[8],group[9],group[10],group[11]])
        };
        let Some(clip) = clip else { continue };
        if clip[2] <= clip[0] || clip[3] <= clip[1] { continue; }
        // These are the compositor vertex owner's actual published f32 corners.
        let quad = [[child[20],child[21]],[child[22],child[21]],[child[22],child[23]],[child[20],child[23]]].map(|[x,y]| {
            let at = [child[12]*x+child[14]*y+child[16],child[13]*x+child[15]*y+child[17]];
            [(at[0] as f64-clip[0] as f64)/(clip[2] as f64-clip[0] as f64),
             (at[1] as f64-clip[1] as f64)/(clip[3] as f64-clip[1] as f64)]
        });
        if crate::paint::PaintQuad(quad).pixel_area([0.0,0.0]) > 0.0 {
            if let Some(source) = sources.get_mut(parent) { *source = true; }
        }
    }
}

/// What passes of a list with depth runs draw with: the flat and faces pipelines
/// (`DepthPipelines`) and the ranges of the list's prims that are faces.
struct DepthRuns {
    flat: wgpu::RenderPipeline,
    faces: wgpu::RenderPipeline,
    flat_generated: wgpu::RenderPipeline,
    ranges: Vec<(u32, u32)>,
}

/// Where the list's generated effects are and their pipeline ([`crate::pipeline::generated_pipeline`]).
struct Generated {
    pipeline: wgpu::RenderPipeline,
    ranges: Vec<(u32, u32)>,
}

impl DepthRuns {
    /// Whether prims `range` hold any face: only such passes get a depth buffer.
    fn within(&self, range: std::ops::Range<u32>) -> bool {
        let first = self.ranges.partition_point(|&(_, end)| end <= range.start);
        self.ranges.get(first).is_some_and(|&(start, _)| start < range.end)
    }
}

/// A pass's depth buffer: each run resets the depth it uses, so it is never kept.
fn depth_attachment(view: &wgpu::TextureView) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment { view, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }
}

/// What prims blended over the target draw with outside depth runs: the general pipeline, and with `runs` the pipelines
/// of the flat and vector fragment shaders and the list's runs of prims each draws (`crate::shading`).
struct Shaders {
    full: wgpu::RenderPipeline,
    runs: Option<([Option<wgpu::RenderPipeline>; Shading::SIMPLER.len()], Arc<[(u32, u32, Shading)]>)>,
}

impl Shaders {
    /// Draws prims `range`: one instanced draw a run, each with the shader of its run.
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>) {
        let Some((simpler, runs)) = &self.runs else {
            pass.set_pipeline(&self.full);
            pass.draw(0..6, range);
            return;
        };
        let first = runs.partition_point(|&(_, end, _)| end <= range.start);
        for &(start, end, shading) in &runs[first..] {
            if start >= range.end {
                break;
            }
            // Every simpler shader a run names has its pipeline (`Renderer::shading_pipelines`).
            pass.set_pipeline(shading.simpler().and_then(|i| simpler[i].as_ref()).unwrap_or(&self.full));
            pass.draw(0..6, start.max(range.start)..end.min(range.end));
        }
    }
}

/// Draws prims `range` of the list in one instanced draw, split where generated effects
/// draw (`generated`), where depth-tested faces need the depth pipeline (`depth`:
/// the flat and faces pipelines of a pass with a depth buffer, and the list's face ranges)
/// and, elsewhere, where a run of prims draws with a simpler fragment shader (`shaders`).
fn draw_prims(pass: &mut wgpu::RenderPass<'_>, base: &Shaders, generated: Option<&Generated>, depth: Option<&DepthRuns>, range: std::ops::Range<u32>) {
    let Some(add) = generated else { return draw_painted(pass, base, depth, range) };
    let mut at = range.start;
    let first = add.ranges.partition_point(|&(_, end)| end <= range.start);
    for &(start, end) in &add.ranges[first..] {
        if start >= range.end {
            break;
        }
        if start > at {
            draw_painted(pass, base, depth, at..start);
        }
        pass.set_pipeline(depth.map_or(&add.pipeline, |d| &d.flat_generated));
        pass.draw(0..6, start.max(at)..end.min(range.end));
        at = end.min(range.end);
    }
    if range.end > at {
        draw_painted(pass, base, depth, at..range.end);
    }
}

/// The camera image's composite in the root, and the pipeline and bind group clearing the camera rectangle before it.
type Knockout = (u32, wgpu::RenderPipeline, wgpu::BindGroup);

/// [`draw_prims`] of the root's prims `range`, with the camera rectangle cleared just before the camera image's composite at
/// `knockout.0` where the range holds it (the workspace view of a scene effect stack); `frame` is the root's bind group and offset.
#[allow(clippy::too_many_arguments)]
fn draw_root(pass: &mut wgpu::RenderPass<'_>, base: &Shaders, generated: Option<&Generated>, depth: Option<&DepthRuns>, range: std::ops::Range<u32>, knockout: Option<&Knockout>, frame: (&wgpu::BindGroup, u32)) {
    match knockout.filter(|k| range.contains(&k.0)) {
        Some((at, pipeline, bind)) => {
            draw_prims(pass, base, generated, depth, range.start..*at);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..6, 0..1);
            pass.set_bind_group(0, frame.0, &[frame.1]);
            draw_prims(pass, base, generated, depth, *at..range.end);
        }
        None => draw_prims(pass, base, generated, depth, range),
    }
}

/// [`draw_prims`] for prims blended over the target.
fn draw_painted(pass: &mut wgpu::RenderPass<'_>, base: &Shaders, depth: Option<&DepthRuns>, range: std::ops::Range<u32>) {
    let Some(DepthRuns { flat, faces, ranges, .. }) = depth else {
        base.draw(pass, range);
        return;
    };
    let mut at = range.start;
    let first = ranges.partition_point(|&(_, end)| end <= range.start);
    for &(start, end) in &ranges[first..] {
        if start >= range.end {
            break;
        }
        if start > at {
            pass.set_pipeline(flat);
            pass.draw(0..6, at..start);
        }
        pass.set_pipeline(faces);
        pass.draw(0..6, start.max(at)..end.min(range.end));
        at = end.min(range.end);
    }
    if range.end > at {
        pass.set_pipeline(flat);
        pass.draw(0..6, at..range.end);
    }
}

impl Renderer {
    /// A depth buffer of `size` with `samples` per pixel for passes with depth runs.
    fn depth_buffer(device: &wgpu::Device, slot: &mut Option<(wgpu::Texture, [u32; 2])>, size: [u32; 2], samples: u32, exact: bool) -> wgpu::TextureView {
        if slot.as_ref().is_none_or(|s| s.1 != size) {
            Self::let_go(slot, exact);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("styk depth"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: crate::pipeline::DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            *slot = Some((texture, size));
        }
        slot.as_ref().unwrap().0.create_view(&Default::default())
    }

    /// A target a new size replaces. A browser frees a texture that was only dropped when it collects it, not when the last use
    /// ends, so a renderer that changes sizes often (an export that sizes its targets by each frame) would hold every one it
    /// made: its textures are destroyed instead. The stage's are not: one encoder may still hold the old texture when the next
    /// size is asked for, and the stage's sizes only grow.
    fn let_go(slot: &mut Option<(wgpu::Texture, [u32; 2])>, exact: bool) {
        if exact && let Some((old, _)) = slot.take() {
            old.destroy();
        }
    }

    pub(crate) fn ensure_output(&mut self, size: [u32; 2]) {
        if self.output.as_ref().is_some_and(|o| o.3 == size) {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("styk frame"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("styk blit"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.nearest) },
            ],
        });
        self.output = Some((texture, view, bind, size));
    }

    /// The multisampled target of passes with `samples` per pixel (more than one).
    pub(crate) fn msaa(device: &wgpu::Device, slot: &mut Option<(wgpu::Texture, [u32; 2])>, size: [u32; 2], samples: u32, exact: bool) -> wgpu::TextureView {
        if slot.as_ref().is_none_or(|s| s.1 != size) {
            Self::let_go(slot, exact);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("styk msaa"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            *slot = Some((texture, size));
        }
        slot.as_ref().unwrap().0.create_view(&Default::default())
    }

    /// GPU memory of the frame's output and multisampled targets.
    pub fn target_bytes(&self) -> u64 {
        let output = self.output.as_ref().map_or(0, |o| o.3[0] as u64 * o.3[1] as u64 * 4);
        let msaa: u64 = [&self.msaa_main, &self.msaa_layer].iter().filter_map(|m| m.as_ref()).map(|m| m.1[0] as u64 * m.1[1] as u64 * 4 * self.samples as u64).sum();
        output + msaa
    }

    /// Plans world-space input for one presentation without allocating GPU resources.
    pub fn plan_frame(&self, list: &Arc<styk_draw::DrawList>, view: &ViewParams, size: [u32; 2]) -> FramePlan {
        let size = size.map(|n| n.max(1));
        // Where every group is drawn for this view (effects::plan), then where it lands in the atlas.
        let planned = plan::plan_with_grid(list, &plan::View {
            matrix: view.matrix,
            size,
            zoom: view.zoom,
            pan: view.pan,
            orient: self.orientation.unwrap_or(plan::IDENTITY),
            stretch: view.stretch,
            camera_view: view.camera_view,
            camera_limit: view.camera_limit,
            max_texture: self.device.limits().max_texture_dimension_2d,
        }, self.drawing_grid);
        let sizes: Vec<[u32; 2]> = planned.iter().map(plan::Placement::size).collect();
        let largest = sizes.iter().skip(1).fold([0u32, 0u32], |a, s| [a[0].max(s[0]), a[1].max(s[1])]);
        // Keep stage capacity until the view size changes or the document closes.
        // Frame counts are not an injected-clock idle deadline.
        let wanted = page_size(size, largest);
        let mut page = self.page;
        if self.page_frame != size {
            page = size;
        }
        // An export sizes its pages by the frame alone (a frame must not depend on the frames drawn before it); the stage grows them.
        page = if self.exact_sizes { wanted } else { [page[0].max(wanted[0]), page[1].max(wanted[1])] };
        let rounds = plan_rounds(list, &sizes, page);
        let mut records = Vec::new();
        let mut work = Vec::new();
            for (r, round) in rounds.iter().enumerate() {
                for &(g, slot) in &round.placed {
                    let Some(filter) = planned[g].filter else { continue };
                    let stack = list.layers.get(list.groups[g].layer as usize).map_or(&[][..], layer_effects);
                    if stack.is_empty() {
                        continue;
                    }
                    let s = sizes[g];
                    let at = [(s[0] as f64 * slot.scale).ceil().max(1.0) as u32, (s[1] as f64 * slot.scale).ceil().max(1.0) as u32];
                    let f = effects::scaled(filter, slot.scale);
                    let run = recipe::record(&mut records, stack, Frame { scale: f.scale, origin: f.origin, output_size: f.output_size }, at);
                    work.push(Work { group: g, round: r, depth: list.groups[g].depth, page: slot.page, at: [slot.offset[0] as u32, slot.offset[1] as u32], size: at, run });
                }
            }
        let effect_bytes = Placement::of(&work.iter().map(|w| &w.run).collect::<Vec<_>>()).bytes(crate::effects::executor::work_bytes(self.float_effects));
        FramePlan { list: list.clone(), view: *view, size, planned, page, rounds, work, records, effect_bytes }
    }

    /// Renders the current draw list into the offscreen frame.
    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, view: &ViewParams, size: [u32; 2]) {
        let Some(list) = self.list.clone() else {
            self.root_gpu_source = false;
            self.kept = None;
            self.ensure_output(size.map(|n| n.max(1)));
            self.clear_only(encoder, view);
            return;
        };
        let plan = self.plan_frame(&list, view, size);
        self.render_planned(encoder, plan);
    }

    /// Consumes precisely the plan admitted by the caller. The same Arc reaches
    /// set_list, preserving pointer-based geometry upload reuse during navigation.
    pub fn render_planned(&mut self, encoder: &mut wgpu::CommandEncoder, plan: FramePlan) {
        let FramePlan { list, view, size, planned, page, rounds, work, records, .. } = plan;
        let view = &view;
        self.set_list(&list);
        self.page = page;
        self.page_frame = size;
        self.root_gpu_source = false;
        let foreground = matches!(self.paint_context, crate::paint::PaintContext::CanvasForeground { .. });
        // A part is drawn only over the frame drawn last, in the targets it was drawn in.
        let targets_kept = self.output.as_ref().is_some_and(|o| o.3 == size) && (self.samples == 1 || self.msaa_main.as_ref().is_some_and(|m| m.1 == size));
        let within = self.within.take();
        self.ensure_output(size);
        if self.bind0.is_none() {
            self.rebind();
        }
        // Lone glyphs: the masks this view calls for (filled now when no frame has yet).
        self.prepare_glyphs(encoder, &list, plan::raster_resolution(view.matrix[0].hypot(view.matrix[1])));
        let n = list.groups.len();
        // Local execution receipt, never a second retained scene or cache.
        let mut gpu_sources = foreground.then(|| vec![false; n]);
        let max_depth = list.groups.iter().map(|g| g.depth).max().unwrap_or(0);
        let mut slots: Vec<Option<Slot>> = vec![None; n];
        for round in &rounds {
            for &(g, slot) in &round.placed {
                slots[g] = Some(slot);
            }
        }
        let mut placed = vec![GpuGroup::default(); n];
        let mut matrices: Vec<plan::Affine> = vec![view.matrix; n];
        for g in 1..n {
            let (record, matrix) = effects::record(&planned[g], matrices[list.groups[g].parent as usize], slots[g]);
            placed[g] = GpuGroup(record);
            matrices[g] = matrix;
        }
        let downscaled = rounds.iter().any(|round| round.downscaled);
        if self.groups.write(&self.device, &self.queue, bytemuck::cast_slice(&placed)) {
            self.rebind();
        }
        // Chunks of block layers: those this frame draws, where each group is drawn (the frame, or a layer's place in its atlas).
        let targets: Vec<Option<(plan::Affine, [f64; 4])>> = if self.block_records.is_empty() {
            Vec::new()
        } else {
            (0..n)
                .map(|g| match g {
                    0 => Some((view.matrix, [0.0, 0.0, size[0] as f64, size[1] as f64])),
                    _ if placed[g].0[6] < 0.0 => None,
                    _ => Some((matrices[g], [8, 9, 10, 11].map(|k| placed[g].0[k] as f64))),
                })
                .collect()
        };
        self.prepare_blocks(&list, &targets);
        // The frame's effect runs placed in the executor's textures (a frame without any releases them).
        if !work.is_empty() || self.executor.is_some() {
            let float = self.float_effects;
            let executor = self.executor.get_or_insert_with(|| Executor::new(&self.device, float));
            // On WebGL2 a pipeline compiles on the interface thread: the stage creates one a frame, drawing the layers still
            // without theirs unfiltered and asking for the next frame (`Renderer::effects_pending`). An export has them all.
            let limit = (executor.slow_compiles() && !self.exact_sizes).then_some(EFFECT_COMPILES_PER_FRAME);
            executor.set_compile_limit(limit);
            executor.prepare(&self.device, &self.queue, records, &work.iter().map(|w| &w.run).collect::<Vec<_>>());
        }
        // Each group's prims are one run inside its depth's pass (the encoder emits them by group).
        // (Worked out when the list was set: `Renderer::set_list`.)
        let runs = self.group_runs.clone();
        debug_assert_eq!(runs.len(), n);
        // One uniform slot per layer pass (round, depth, page) and one for the frame.
        let mut passes: Vec<(usize, u32, u32, u32, u32)> = Vec::new(); // round, depth, page, start, end
        for (r, round) in rounds.iter().enumerate() {
            for depth in (1..=max_depth).rev() {
                let (mut start, mut end) = (u32::MAX, 0u32);
                for g in round.first..round.end {
                    if list.groups[g].depth == depth && runs[g].0 < runs[g].1 {
                        start = start.min(runs[g].0);
                        end = end.max(runs[g].1);
                    }
                }
                if start >= end {
                    continue;
                }
                for page in 0..round.pages_per_depth[depth as usize] {
                    passes.push((r, depth, page, start, end));
                }
            }
        }
        let root = list.passes.iter().find(|p| p.depth == 0).map(|p| (p.start, p.end)).unwrap_or((0, 0));
        let root = if foreground { (root.0 + list.background_prims.min(root.1-root.0), root.1) } else { root };
        let slots_needed = passes.len() as u64 + 1;
        if slots_needed > self.uniform_slots {
            self.uniform_slots = slots_needed.next_power_of_two();
            self.uniforms = buffer(&self.device, "styk views", UNIFORM_STRIDE * self.uniform_slots, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
            self.rebind();
        }
        let mut uniform_data = vec![0u8; (UNIFORM_STRIDE * slots_needed) as usize];
        for (i, &(_, depth, page_index, _, _)) in passes.iter().enumerate() {
            let v = view.gpu([page[0] as f32, page[1] as f32, page_index as f32, depth as f32], self.crisp);
            let o = i * UNIFORM_STRIDE as usize;
            uniform_data[o..o + std::mem::size_of::<GpuView>()].copy_from_slice(bytemuck::bytes_of(&v));
        }
        let mut v = view.gpu([size[0] as f32, size[1] as f32, 0.0, 0.0], self.crisp);
        if let crate::paint::PaintContext::CanvasDirect { background_bounds } | crate::paint::PaintContext::CanvasForeground { background_bounds } = self.paint_context {
            let paint = crate::paint::PaintQuad::rectangle(view.matrix, background_bounds);
            let q = paint.0.map(|p|p.map(|v|v as f32));
            v.inv_t[2] = 1.0;
            v.inv_t[3] = if paint.canvas_alpha(view.matrix,[0,0]).is_some() { 1.0 } else { 0.0 };
            v.canvas_clip = crate::paint::CanvasClip::new(view.artboard).rect();
            v.background_bounds = background_bounds.map(|v|v as f32);
            v.paint_quad0 = [q[0][0],q[0][1],q[1][0],q[1][1]];
            v.paint_quad1 = [q[2][0],q[2][1],q[3][0],q[3][1]];
        }
        // A rotated or mirrored workspace view: the artboard is a quad on screen, and the scene
        // outside it is clipped by the fragments (a scissor rectangle cannot follow it).
        let artboard = match self.orientation {
            Some(orientation) => {
                let a = view.artboard;
                let corners = [[a[0], a[1]], [a[2], a[1]], [a[2], a[3]], [a[0], a[3]]].map(|p| styk_eval::view::apply(orientation, p).map(|v| v as f32));
                v.orient_quad0 = [corners[0][0], corners[0][1], corners[1][0], corners[1][1]];
                v.orient_quad1 = [corners[2][0], corners[2][1], corners[3][0], corners[3][1]];
                v.orient_flags = [1.0, if view.clip_to_artboard { 1.0 } else { 0.0 }, 0.0, 0.0];
                let xs = corners.map(|p| p[0] as f64);
                let ys = corners.map(|p| p[1] as f64);
                [xs.into_iter().fold(f64::INFINITY, f64::min), ys.into_iter().fold(f64::INFINITY, f64::min), xs.into_iter().fold(f64::NEG_INFINITY, f64::max), ys.into_iter().fold(f64::NEG_INFINITY, f64::max)]
            }
            None => view.artboard,
        };
        let o = passes.len() * UNIFORM_STRIDE as usize;
        uniform_data[o..o + std::mem::size_of::<GpuView>()].copy_from_slice(bytemuck::bytes_of(&v));
        self.queue.write_buffer(&self.uniforms, 0, &uniform_data);

        // An atlas is shared by every depth of its parity. Size it once for
        // this frame, not once per depth (which would discard earlier capacity).
        let mut layer_pages = [0; 2];
        for depth in 1..=max_depth {
            let parity = depth as usize % 2;
            layer_pages[parity] = layer_pages[parity].max(rounds.iter().map(|round| round.pages_per_depth[depth as usize]).max().unwrap_or(0));
        }
        for (parity, pages) in layer_pages.into_iter().enumerate() {
            if pages > 0 {
                self.ensure_layers(parity, page, pages);
            }
        }
        // An unused frame is not the end of the document/export. Keep its
        // isolation arrays and MSAA for the next frame; the owner releases them.
        // Where the frame stops for the next round: before the first composite of a group the next round draws.
        let mut round_of = vec![usize::MAX; n];
        for (r, round) in rounds.iter().enumerate() {
            round_of[round.first..round.end].fill(r);
        }
        let bg = if foreground { 0 } else { list.background_prims.min(root.1 - root.0) };
        // A scene effect stack (`effects::plan::camera_group`): a camera view starts the frame at the camera image's composite (the
        // unfiltered scene before it is covered and was not planned); the workspace clears the camera rectangle just before it.
        let camera = effects::plan::camera_group(&list).filter(|&g| planned[g].drawn() && slots[g].is_some());
        let camera_prim = camera.and_then(|g| effects::plan::composite_of(&list, g)).map(|i| i as u32).filter(|&i| i >= root.0 + bg && i < root.1);
        let scene_skip = camera_prim.filter(|_| view.camera_view);
        let mut stops = vec![root.1; rounds.len()];
        let mut next = 1;
        let first = self.composites.partition_point(|&i| i < root.0 + bg);
        for &i in self.composites[first..].iter().take_while(|&&i| i < root.1) {
            let p = &list.prims[i as usize];
            let r = round_of.get(p.b[0].to_bits() as usize).copied().unwrap_or(usize::MAX);
            while next < rounds.len() && r != usize::MAX && r >= next {
                stops[next - 1] = i;
                next += 1;
            }
        }
        let bind0 = self.bind0.clone().unwrap();
        // Depth runs: depth-buffered passes, created only for lists that have faces.
        let depth_runs = (!self.depth_faces.is_empty()).then(|| {
            let ranges = self.depth_faces.clone();
            let pipelines = self.depth_pipelines();
            DepthRuns { flat: pipelines.flat.clone(), faces: pipelines.faces.clone(), flat_generated: pipelines.flat_generated.clone(), ranges }
        });
        // The camera rectangle is cleared in the frame pass, which has a depth buffer when the root holds faces of a depth run.
        let frame_faces = depth_runs.as_ref().is_some_and(|r| r.within(root.0..root.1));
        let knockout = match (camera, camera_prim) {
            (Some(g), Some(at)) if !view.camera_view => {
                let (pipeline, bind) = self.knockout(view, size, &placed[g].0, frame_faces);
                Some((at, pipeline, bind))
            }
            _ => None,
        };
        let generated = (!self.generated_ranges.is_empty()).then(|| Generated { pipeline: self.effects_pipeline(), ranges: self.generated_ranges.clone() });
        // An upright view with the native painter draws with the simpler shaders' plain forms (`prim.wgsl`).
        let plain = self.orientation.is_none() && self.paint_context == crate::paint::PaintContext::Native;
        let shaders = Shaders { full: self.pipeline.clone(), runs: self.shading_on.then(|| (self.shading_pipelines(plain), self.shading_runs.clone())) };
        // A frame that differs from the kept one in a part is drawn in that part alone ([`Renderer::redraw_within`]): `Some(None)` for a part
        // that lies outside the target (nothing is drawn).
        let key = KeptFrame::of(self, view, size, &list);
        let plain_list = passes.is_empty() && rounds.len() == 1 && depth_runs.is_none() && generated.is_none() && list.groups.len() <= 1 && list.layers.is_empty() && list.glyphs.is_empty() && list.materials == 0;
        let part = within.filter(|_| self.keep_frames && targets_kept && plain_list && !foreground && view.clear == [0.0; 4] && self.kept.as_ref() == Some(&key)).map(|rect| {
            let mut r = [rect[0].floor().max(0.0), rect[1].floor().max(0.0), rect[2].ceil().min(size[0] as f64), rect[3].ceil().min(size[1] as f64)];
            if view.clip_to_artboard {
                r = [r[0].max(artboard[0].floor()), r[1].max(artboard[1].floor()), r[2].min(artboard[2].ceil()), r[3].min(artboard[3].ceil())];
            }
            (r[2] > r[0] && r[3] > r[1]).then(|| [r[0] as u32, r[1] as u32, (r[2] - r[0]) as u32, (r[3] - r[1]) as u32])
        });
        let clear_part = part.flatten().map(|_| self.clear_part_pipeline());
        // A software rasterizer sets up every triangle it is given, wherever the scissor lets it draw: in a part it is given the primitives
        // that can reach the part alone, in their order (one whose rectangle the part does not meet draws nothing there). A graphics card
        // is given them all: it sets them up for nothing, and a pass over a dense frame's primitives here would cost more than it saves.
        let part_runs = part.flatten().filter(|_| self.shading_on).map(|rect| part_runs(&list, root.0 + bg..root.1, view.matrix, rect));
        let keep = self.keep_frames;
        let (mut layer_depth, mut frame_depth) = (false, false);
        let mut from = scene_skip.unwrap_or(root.0 + bg);
        let frame_offset = (passes.len() as u64 * UNIFORM_STRIDE) as u32;
        for (r, _) in rounds.iter().enumerate() {
            for depth in (1..=max_depth).rev() {
                for (i, &(round, pass_depth, page_index, start, end)) in passes.iter().enumerate() {
                    if round != r || pass_depth != depth {
                        continue;
                    }
                    let parity = depth as usize % 2;
                    let target = self.layers[parity].texture.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: page_index,
                        array_layer_count: Some(1),
                        ..Default::default()
                    });
                    // With one sample a pixel the pass draws straight into its atlas page.
                    let msaa = (self.samples > 1).then(|| Self::msaa(&self.device, &mut self.msaa_layer, page, self.samples, self.exact_sizes));
                    let face_runs = depth_runs.as_ref().filter(|r| r.within(start..end));
                    let depth_view = face_runs.map(|_| Self::depth_buffer(&self.device, &mut self.depth_layer, page, self.samples, self.exact_sizes));
                    layer_depth |= depth_view.is_some();
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("styk layer pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: msaa.as_ref().unwrap_or(&target),
                            depth_slice: None,
                            resolve_target: msaa.as_ref().map(|_| &target),
                            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: if msaa.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                        })],
                        depth_stencil_attachment: depth_view.as_ref().map(depth_attachment),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_bind_group(0, &bind0, &[(i as u64 * UNIFORM_STRIDE) as u32]);
                    pass.set_bind_group(1, &self.sprite_bind, &[]);
                    pass.set_bind_group(2, &self.layer_binds[(depth as usize + 1) % 2], &[]);
                    pass.set_vertex_buffer(0, self.prims.slice(..));
                    draw_prims(&mut pass, &shaders, generated.as_ref(), face_runs, start..end);
                    if let Some(sources) = &mut gpu_sources {
                        consume_gpu_sources(&list.prims[start as usize..end as usize], &placed, sources, Some(page_index), None);
                    }
                }
                // The filtered groups of this depth, before the next depth composites them.
                if let Some(executor) = &mut self.executor {
                    let atlas = &self.layers[depth as usize % 2].texture;
                    for (index, w) in work.iter().enumerate().filter(|(_, w)| w.round == r && w.depth == depth) {
                        debug_assert_eq!(w.size, w.run.size);
                        let place = wgpu::TexelCopyTextureInfo { texture: atlas, mip_level: 0, origin: wgpu::Origin3d { x: w.at[0], y: w.at[1], z: w.page }, aspect: wgpu::TextureAspect::All };
                        let filtered = executor.encode(&self.device, encoder, index, &w.run, place);
                        if let Some(sources) = &mut gpu_sources {
                            sources[w.group] |= filtered;
                        }
                    }
                }
            }
            // The frame, up to the next round's first composite. The multisampled frame is kept between rounds.
            let last = r + 1 == rounds.len();
            let until = if last { root.1 } else { stops[r] };
            // With one sample a pixel the frame is drawn straight into the output, kept between rounds.
            let msaa = (self.samples > 1).then(|| Self::msaa(&self.device, &mut self.msaa_main, size, self.samples, self.exact_sizes));
            // Faces sit in raster entries, so a frame pass seldom holds any.
            let face_runs = depth_runs.as_ref().filter(|r| r.within(root.0..root.1));
            let depth_view = face_runs.map(|_| Self::depth_buffer(&self.device, &mut self.depth_main, size, self.samples, self.exact_sizes));
            frame_depth |= depth_view.is_some();
            let output = &self.output.as_ref().unwrap().1;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("styk frame pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa.as_ref().unwrap_or(output),
                    depth_slice: None,
                    resolve_target: if last && msaa.is_some() { Some(output) } else { None },
                    ops: wgpu::Operations {
                        load: if r == 0 && part.is_none() {
                            wgpu::LoadOp::Clear(wgpu::Color { r: view.clear[0], g: view.clear[1], b: view.clear[2], a: view.clear[3] })
                        } else {
                            wgpu::LoadOp::Load
                        },
                        // A frame kept for a redraw in a part keeps its samples.
                        store: if last && msaa.is_some() && !keep { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                depth_stencil_attachment: depth_view.as_ref().map(depth_attachment),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let (Some(Some([x, y, w, h])), Some(clear)) = (part, &clear_part) {
                // The part is cleared as the whole frame is, then drawn under the same scissor.
                pass.set_scissor_rect(x, y, w, h);
                pass.set_pipeline(clear);
                pass.draw(0..3, 0..1);
            }
            pass.set_bind_group(0, &bind0, &[(passes.len() as u64 * UNIFORM_STRIDE) as u32]);
            pass.set_bind_group(1, &self.sprite_bind, &[]);
            pass.set_bind_group(2, &self.layer_binds[1], &[]);
            pass.set_vertex_buffer(0, self.prims.slice(..));
            if let Some(part) = part {
                if part.is_some() {
                    if bg > 0 {
                        draw_prims(&mut pass, &shaders, generated.as_ref(), face_runs, root.0..root.0 + bg);
                    }
                    match &part_runs {
                        Some(runs) => {
                            for &(start, end) in runs {
                                draw_prims(&mut pass, &shaders, generated.as_ref(), face_runs, start..end);
                            }
                        }
                        None if until > from => draw_prims(&mut pass, &shaders, generated.as_ref(), face_runs, from..until),
                        None => {}
                    }
                }
            } else if r == 0 && bg > 0 && scene_skip.is_none() {
                draw_prims(&mut pass, &shaders, generated.as_ref(), face_runs, root.0..root.0 + bg);
            }
            if part.is_none() && until > from {
                if view.clip_to_artboard {
                    let a = artboard;
                    let x0 = a[0].clamp(0.0, size[0] as f64).floor() as u32;
                    let y0 = a[1].clamp(0.0, size[1] as f64).floor() as u32;
                    let x1 = a[2].clamp(0.0, size[0] as f64).ceil() as u32;
                    let y1 = a[3].clamp(0.0, size[1] as f64).ceil() as u32;
                    if x1 > x0 && y1 > y0 {
                        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                        draw_root(&mut pass, &shaders, generated.as_ref(), face_runs, from..until, knockout.as_ref(), (&bind0, frame_offset));
                        if let Some(sources) = &mut gpu_sources {
                            consume_gpu_sources(&list.prims[from as usize..until as usize], &placed, sources, None, Some([
                                crate::paint::CanvasClip::new(view.artboard).rect()[0].max(x0 as f32),
                                crate::paint::CanvasClip::new(view.artboard).rect()[1].max(y0 as f32),
                                crate::paint::CanvasClip::new(view.artboard).rect()[2].min(x1 as f32),
                                crate::paint::CanvasClip::new(view.artboard).rect()[3].min(y1 as f32)]));
                        }
                    }
                } else {
                    draw_root(&mut pass, &shaders, generated.as_ref(), face_runs, from..until, knockout.as_ref(), (&bind0, frame_offset));
                    if let Some(sources) = &mut gpu_sources {
                        consume_gpu_sources(&list.prims[from as usize..until as usize], &placed, sources, None, Some([0.0,0.0,size[0] as f32,size[1] as f32]));
                    }
                }
            }
            // WebGL resolves a multisampled attachment with gl.blit_framebuffer,
            // which respects the current scissor. Resolve the cleared card margins
            // too, after the artboard has clipped every drawn scene primitive.
            pass.set_scissor_rect(0, 0, size[0], size[1]);
            from = from.max(until);
            self.root_gpu_source = gpu_sources.as_ref().is_some_and(|sources| sources.first() == Some(&true));
        }
        // Depth buffers live while frames use them (a document with 3D faces).
        if !layer_depth {
            self.depth_layer = None;
        }
        if !frame_depth {
            self.depth_main = None;
        }
        self.kept = keep.then_some(key);
        let fx = self.executor.as_ref().map(|e| e.stats).unwrap_or_default();
        // An atlas always has two layers at least (resources::array_texture).
        let layer_bytes = self.layers.iter().map(|a| a.size[0] as u64 * a.size[1] as u64 * 4 * a.pages.max(2) as u64).sum();
        // Four samples of four bytes (depth24plus) per pixel, frame and layer pages.
        let depth_bytes = [&self.depth_main, &self.depth_layer].iter().filter_map(|d| d.as_ref()).map(|d| d.1[0] as u64 * d.1[1] as u64 * 4 * self.samples as u64).sum();
        self.stats = Stats {
            prims: list.prims.len() as u32,
            groups: n as u32 - 1,
            passes: passes.len() as u32 + rounds.len() as u32,
            downscaled,
            rounds: rounds.len() as u32,
            effect_layers: fx.layers,
            effect_passes: fx.passes,
            effect_bytes: fx.slot_bytes,
            layer_bytes,
            depth_bytes,
            material_bytes: self.materials.bytes(),
            glyph_masks: self.glyphs.count() as u32,
            glyph_masks_filled: self.glyphs.filled,
            glyph_bytes: self.glyphs.bytes(),
            block_chunks: self.blocks.count() as u32,
            block_uploads: self.blocks.uploaded,
            block_bytes: self.blocks.bytes(),
            part: part.is_some(),
        };
    }

    fn clear_only(&mut self, encoder: &mut wgpu::CommandEncoder, view: &ViewParams) {
        let output = &self.output.as_ref().unwrap().1;
        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("styk clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: view.clear[0], g: view.clear[1], b: view.clear[2], a: view.clear[3] }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

}


#[cfg(test)]
mod source_receipt_tests {
    use super::*;
    fn groups() -> Vec<GpuGroup> {
        let mut record = [0.0;effects::GROUP_FLOATS];
        record[6]=0.0;record[8..12].copy_from_slice(&[0.0,0.0,10.0,10.0]);
        record[12]=1.0;record[15]=1.0;record[20..24].copy_from_slice(&[0.0,0.0,10.0,10.0]);
        vec![GpuGroup::default(),GpuGroup(record),GpuGroup(record)]
    }
    fn composite(parent:u32,child:u32,alpha:u8)->styk_draw::Prim {
        styk_draw::Prim {kind:K_COMPOSITE,group:parent,color:(alpha as u32)<<24,paint:styk_draw::NO_PAINT,
            a:[0.0;4],b:[f32::from_bits(child),0.0,0.0,0.0],c:[0.0;4]}
    }
    #[test]
    fn only_completed_consumed_sources_reach_root() {
        let g=groups();let p=composite(0,1,255);let mut sources=[false;3];
        consume_gpu_sources(&[p],&g,&mut sources,None,Some([0.0,0.0,20.0,20.0]));
        assert!(!sources[0],"a composite is not evidence of GPU effect execution");
        sources[1]=true;
        consume_gpu_sources(&[p],&g,&mut sources,None,Some([0.0,0.0,20.0,20.0]));
        assert!(sources[0]);
    }
    #[test]
    fn skipped_composites_never_consume_a_source() {
        let g=groups();
        for (p,clip) in [(composite(0,1,0),[0.0,0.0,20.0,20.0]),(composite(0,1,255),[20.0,20.0,30.0,30.0])] {
            let mut sources=[false,true,false];consume_gpu_sources(&[p],&g,&mut sources,None,Some(clip));assert!(!sources[0]);
        }
        for at in [6usize,12] {
            let mut g=g.clone();g[1].0[at]=-1.0;
            if at==12 {g[1].0[12]=0.0;}
            let mut sources=[false,true,false];consume_gpu_sources(&[composite(0,1,255)],&g,&mut sources,None,Some([0.0,0.0,20.0,20.0]));assert!(!sources[0]);
        }
    }
    #[test]
    fn a_rotated_bbox_corner_does_not_consume_a_clipped_source() {
        let mut g=groups();
        // Diamond (0,5),(5,0),(10,5),(5,10): its bounds intersect
        // the clip at0..1,0..1, but its actual composite misses it.
        g[1].0[12]=0.5;g[1].0[13]=-0.5;g[1].0[14]=0.5;g[1].0[15]=0.5;g[1].0[16]=0.0;g[1].0[17]=5.0;
        let mut sources=[false,true,false];
        consume_gpu_sources(&[composite(0,1,255)],&g,&mut sources,None,Some([0.0,0.0,1.0,1.0]));assert!(!sources[0]);
        consume_gpu_sources(&[composite(0,1,255)],&g,&mut sources,None,Some([4.0,4.0,6.0,6.0]));assert!(sources[0]);
    }
    #[test]
    fn nested_consumption_uses_actual_parent_page_and_opacity() {
        let g=groups();let mut sources=[false,false,true];
        consume_gpu_sources(&[composite(1,2,255)],&g,&mut sources,Some(1),None);assert!(!sources[1]);
        consume_gpu_sources(&[composite(1,2,0)],&g,&mut sources,Some(0),None);assert!(!sources[1]);
        consume_gpu_sources(&[composite(1,2,255)],&g,&mut sources,Some(0),None);assert!(sources[1]);assert!(!sources[0]);
        consume_gpu_sources(&[composite(0,1,255)],&g,&mut sources,None,Some([0.0,0.0,20.0,20.0]));assert!(sources[0]);
    }
}
