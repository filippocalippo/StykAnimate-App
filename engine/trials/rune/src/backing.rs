//! The canvas's white backing, drawn in the same render pass as the stage's picture and from the same reading of
//! where the canvas lies. Drawn as an element it was laid out a frame after the picture moved, and a pan showed white
//! slivers beside the picture.

/// One pipeline per device and target format: a rectangle filled with opaque white, sized by the pass's viewport.
pub struct Backing {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
}

const SHADER: &str = "
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the viewport.
    let x = f32(i32(index & 1u) * 4 - 1);
    let y = f32(i32(index >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 1.0, 1.0, 1.0);
}
";

impl Backing {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Backing {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk.backing"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("styk.backing"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: wgpu::PipelineCompilationOptions::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Backing { format, pipeline }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Fills `rect` (left, top, width, height in the pass's device pixels) with white. The caller sets the viewport
    /// it wants afterwards.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, rect: [f32; 4]) {
        if rect[2] < 1.0 || rect[3] < 1.0 {
            return;
        }
        pass.set_viewport(rect[0], rect[1], rect[2], rect[3], 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.draw(0..3, 0..1);
    }
}
