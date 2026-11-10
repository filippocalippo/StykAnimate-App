//! The joint handles over the stage, drawn in the same render pass as the picture and from the picture on show
//! (`Surface::marks`): they are placed with the matrix that picture was painted with, so a figure and its handles can
//! never be a frame apart while the view pans or a drag moves them.
//!
//! Each mark is one instance of a quad; the fragment shader cuts the disc (or the connector's diamond) and its ring, as
//! today's `paintCanvasHandle` does: filled with the handle's colour, a 1 px ring for IK joints and selected joints.

use trial_shell::core::stage::Mark;
use trial_shell::core::stage::overlay::{Disc, Quad};

pub struct Marks {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    instances: Option<(wgpu::Buffer, u64)>,
    count: u32,
    /// What was last uploaded, and for which density and viewport: an unchanged frame writes nothing.
    uploaded: (Vec<Mark>, f32, [f32; 2]),
}

/// One mark as the shader reads it: centre and radius in device pixels of the stage's viewport, the fill, the ring.
#[repr(C)]
#[derive(Clone, Copy)]
struct Instance {
    centre: [f32; 2],
    radius: f32,
    shape: f32,
    fill: [f32; 4],
    ring: [f32; 4],
    ring_width: f32,
}

const SHADER: &str = "
struct View { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> view: View;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) radius: f32,
    @location(2) shape: f32,
    @location(3) fill: vec4<f32>,
    @location(4) ring: vec4<f32>,
    @location(5) ring_width: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32, @location(0) centre: vec2<f32>, @location(1) radius: f32,
           @location(2) shape: f32, @location(3) fill: vec4<f32>, @location(4) ring: vec4<f32>, @location(5) ring_width: f32) -> Out {
    let corner = vec2<f32>(f32(index & 1u) * 2.0 - 1.0, f32((index >> 1u) & 1u) * 2.0 - 1.0);
    let extent = radius + ring_width + 0.5;
    let at = centre + corner * extent;
    var out: Out;
    out.position = vec4<f32>(at.x / view.size.x * 2.0 - 1.0, 1.0 - at.y / view.size.y * 2.0, 0.0, 1.0);
    out.local = corner * extent;
    out.radius = radius;
    out.shape = shape;
    out.fill = fill;
    out.ring = ring;
    out.ring_width = ring_width;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    // Distance to the edge: a disc, or a diamond for a connector.
    var d = length(in.local);
    if (in.shape > 0.5) { d = abs(in.local.x) + abs(in.local.y); }
    let edge = d - in.radius;
    let inside = clamp(0.5 - edge, 0.0, 1.0);
    if (inside <= 0.0 && (in.ring.a <= 0.0 || edge > in.ring_width + 0.5)) { discard; }
    var colour = in.fill * inside;
    if (in.ring.a > 0.0) {
        let ring = clamp(in.ring_width * 0.5 + 0.5 - abs(edge), 0.0, 1.0) * in.ring.a;
        colour = vec4<f32>(mix(colour.rgb, in.ring.rgb, ring), max(colour.a, ring));
    }
    return vec4<f32>(colour.rgb * colour.a, colour.a);
}
";

const STRIDE: u64 = std::mem::size_of::<Instance>() as u64;

impl Marks {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Marks {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk.marks"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("styk.marks"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("styk.marks"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Float32, 3 => Float32x4, 4 => Float32x4, 5 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("styk.marks"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.marks.view"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("styk.marks"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        Marks { format, pipeline, layout, uniform, bind, instances: None, count: 0, uploaded: (Vec::new(), 0.0, [0.0, 0.0]) }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Uploads the marks for this frame: `marks` in logical stage pixels, `scale` the window's density, `size` the stage's
    /// viewport in device pixels. Call before the pass; the buffer only grows.
    /// `discs` (the VFX handles) are drawn after the joint handles.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, marks: &[Mark], discs: &[Disc], scale: f32, size: [f32; 2]) {
        let _ = &self.layout;
        // The handles are those of the picture on show: most frames draw the same ones again.
        if self.uploaded.0.as_slice() == marks && self.uploaded.1 == scale && self.uploaded.2 == size {
            return;
        }
        self.uploaded = (marks.to_vec(), scale, size);
        self.count = 0;
        if marks.is_empty() && discs.is_empty() {
            return;
        }
        let colour = |c: [u8; 3], a: f32| [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, a];
        let data: Vec<Instance> = marks
            .iter()
            .filter(|mark| mark.at[0] > -10.0 && mark.at[1] > -10.0 && mark.at[0] * scale < size[0] + 10.0 && mark.at[1] * scale < size[1] + 10.0)
            .map(|mark| Instance {
                centre: [mark.at[0] * scale, mark.at[1] * scale],
                radius: mark.radius * scale,
                shape: if mark.connector { 1.0 } else { 0.0 },
                fill: colour(mark.color, 1.0),
                ring: if mark.ik { colour([0x0d, 0x99, 0xff], 1.0) } else { colour([0, 0, 0], 1.0) },
                ring_width: 1.0,
            })
            .chain(discs.iter().map(|disc| Instance { centre: [disc.at[0] * scale, disc.at[1] * scale], radius: disc.radius * scale, shape: 0.0, fill: disc.fill, ring: disc.ring, ring_width: disc.ring_width * scale }))
            .collect();
        if data.is_empty() {
            return;
        }
        let bytes = data.len() as u64 * STRIDE;
        if self.instances.as_ref().is_none_or(|(_, capacity)| *capacity < bytes) {
            let capacity = bytes.next_power_of_two().max(STRIDE * 256);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.marks.instances"), size: capacity, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.instances = Some((buffer, capacity));
        }
        // SAFETY: `Instance` is plain `repr(C)` f32 data with no padding.
        let raw = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), bytes as usize) };
        if let Some((buffer, _)) = &self.instances {
            queue.write_buffer(buffer, 0, raw);
        }
        let view = [size[0], size[1], 0.0, 0.0];
        // SAFETY: four f32 values.
        queue.write_buffer(&self.uniform, 0, unsafe { std::slice::from_raw_parts(view.as_ptr().cast::<u8>(), 16) });
        self.count = data.len() as u32;
    }

    /// Draws the uploaded marks into the pass, whose viewport is the stage's.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let (Some((buffer, _)), true) = (&self.instances, self.count > 0) else { return };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..4, 0..self.count);
    }
}

/// The grid, the guides and the marquee over the stage (`Core::stage_overlay`): filled rectangles, drawn in the same pass
/// as the picture, the grid and guides under the handles and the marquee over them.
pub struct Quads {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    instances: Option<(wgpu::Buffer, u64)>,
    /// How many of the uploaded rectangles go under the handles; the rest go over them.
    under: u32,
    count: u32,
    /// What was uploaded last (the rectangles, the density and the viewport): an unchanged overlay, the common case on
    /// every frame of a pan, a scrub or playback, is not uploaded again.
    uploaded: Option<(Vec<Quad>, usize, f32, [f32; 2])>,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct QuadInstance {
    rect: [f32; 4],
    color: [f32; 4],
}

const QUAD_SHADER: &str = "
struct View { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> view: View;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32, @location(0) rect: vec4<f32>, @location(1) color: vec4<f32>) -> Out {
    let corner = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    let at = rect.xy + corner * rect.zw;
    var out: Out;
    out.position = vec4<f32>(at.x / view.size.x * 2.0 - 1.0, 1.0 - at.y / view.size.y * 2.0, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
}
";

const QUAD_STRIDE: u64 = std::mem::size_of::<QuadInstance>() as u64;

impl Quads {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Quads {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk.quads"), source: wgpu::ShaderSource::Wgsl(QUAD_SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("styk.quads"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("styk.quads"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("styk.quads"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: QUAD_STRIDE, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.quads.view"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("styk.quads"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        Quads { pipeline, uniform, bind, instances: None, under: 0, count: 0, uploaded: None }
    }

    /// Uploads this frame's rectangles (logical stage pixels): `under` before the handles, `over` after them. Rectangles
    /// snap to whole device pixels so a one-pixel line stays sharp.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, under: &[Quad], over: &[Quad], scale: f32, size: [f32; 2]) {
        if let Some((quads, split, at, viewport)) = &self.uploaded
            && *split == under.len()
            && *at == scale
            && *viewport == size
            && quads.len() == under.len() + over.len()
            && quads.iter().eq(under.iter().chain(over))
        {
            return;
        }
        self.uploaded = Some((under.iter().chain(over).copied().collect(), under.len(), scale, size));
        self.count = 0;
        self.under = 0;
        if under.is_empty() && over.is_empty() {
            return;
        }
        let device_rect = |quad: &Quad| {
            let [x, y, w, h] = quad.rect;
            let (l, t) = ((x * scale).round(), (y * scale).round());
            let (r, b) = (((x + w) * scale).round().max(l + 1.0), ((y + h) * scale).round().max(t + 1.0));
            QuadInstance { rect: [l, t, r - l, b - t], color: quad.color }
        };
        let data: Vec<QuadInstance> = under.iter().chain(over).map(device_rect).collect();
        let bytes = data.len() as u64 * QUAD_STRIDE;
        if self.instances.as_ref().is_none_or(|(_, capacity)| *capacity < bytes) {
            let capacity = bytes.next_power_of_two().max(QUAD_STRIDE * 256);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.quads.instances"), size: capacity, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.instances = Some((buffer, capacity));
        }
        // SAFETY: `QuadInstance` is plain `repr(C)` f32 data with no padding.
        let raw = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), bytes as usize) };
        if let Some((buffer, _)) = &self.instances {
            queue.write_buffer(buffer, 0, raw);
        }
        let view = [size[0], size[1], 0.0, 0.0];
        // SAFETY: four f32 values.
        queue.write_buffer(&self.uniform, 0, unsafe { std::slice::from_raw_parts(view.as_ptr().cast::<u8>(), 16) });
        self.under = under.len() as u32;
        self.count = data.len() as u32;
    }

    /// The rectangles that go under the handles.
    pub fn draw_under(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw(pass, 0..self.under);
    }

    /// The rectangles that go over the handles.
    pub fn draw_over(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw(pass, self.under..self.count);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>) {
        let Some((buffer, _)) = &self.instances else { return };
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..4, range);
    }
}
