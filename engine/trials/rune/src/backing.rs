//! The canvas's backing, drawn in the same render pass as the stage's picture and from the same reading of where the
//! canvas lies: today's `#artboard`, a checkerboard of 8 px squares (`#ddd` and `#fff`, anchored at the canvas's corner)
//! that shows where the scene is transparent (its 2 to 4% black ring and drop are not drawn: on the dark stage they do
//! not show). Drawn as an element
//! it was laid out a frame after the picture moved, and a pan showed slivers beside the picture.

/// One pipeline per device and target format.
pub struct Backing {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

const SHADER: &str = "
// origin: the canvas's corner in device pixels; cell: one square's side in device pixels.
struct Board { origin: vec2<f32>, cell: f32, pad: f32 };
@group(0) @binding(0) var<uniform> board: Board;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the viewport.
    let x = f32(i32(index & 1u) * 4 - 1);
    let y = f32(i32(index >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let cell = floor((at.xy - board.origin) / board.cell);
    let light = (i32(cell.x) + i32(cell.y)) % 2 == 0;
    let grey = select(0.866, 1.0, light);
    return vec4<f32>(grey, grey, grey, 1.0);
}
";

impl Backing {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Backing {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk.backing"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("styk.backing"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("styk.backing"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("styk.backing"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: wgpu::PipelineCompilationOptions::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.backing.board"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("styk.backing"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size: std::num::NonZeroU64::new(16) }) }],
        });
        Backing { format, pipeline, uniform, bind }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Before the pass: where the canvas's corner is (device pixels of the pass) and the window's density.
    pub fn upload(&self, queue: &wgpu::Queue, origin: [f32; 2], scale: f32) {
        let board = [origin[0], origin[1], (8.0 * scale).max(1.0), 0.0];
        // SAFETY: four f32 values.
        queue.write_buffer(&self.uniform, 0, unsafe { std::slice::from_raw_parts(board.as_ptr().cast::<u8>(), 16) });
    }

    /// Fills `rect` (left, top, width, height in the pass's device pixels, already clipped to the stage) with the
    /// checkerboard. The caller sets the viewport it wants afterwards.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, rect: [f32; 4]) {
        if rect[2] < 1.0 || rect[3] < 1.0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        let [x, y, w, h] = rect;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.draw(0..3, 0..1);
    }
}
