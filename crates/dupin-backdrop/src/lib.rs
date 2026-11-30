//! Draws the backdrop shader behind a view's content. The view places an effect slot tagged
//! [`MARK`] there; this compositor paints the module its app hands it into that slot, and
//! animates only while the app says the backdrop is live.

use std::sync::Arc;

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::EffectSite;
use rune::runtime::Runtime;

pub const MARK: u32 = 1;
const UNIFORM_FLOATS: usize = 28;
/// What `Backdrop::keystroke` reads before the first keystroke and under Reduce Motion: long ago.
pub const NO_KEYSTROKE: f32 = 1.0e4;

/// What the shader sees besides the slot. The slot's effect data carries the accent and whether
/// the theme is dark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    pub time: f32,
    pub keystroke: f32,
    pub query: f32,
    pub searching: f32,
    pub mode: f32,
    /// The query field's height in points.
    pub field: f32,
}

/// What an app's state gives the backdrop for one frame.
pub struct Scene {
    pub module: Arc<str>,
    pub inputs: Inputs,
    /// Whether the shader should keep animating: the app shows the backdrop and motion is allowed.
    pub live: bool,
}

/// Reads the frame's [`Scene`] from the runtime, given whether motion is reduced; `None` draws
/// nothing.
pub type Read<S> = fn(&Runtime<S>, bool) -> Option<Scene>;

pub struct Backdrop<S: 'static> {
    read: Read<S>,
    gpu: Option<Gpu>,
    live: bool,
    drew: bool,
}

impl<S: 'static> Backdrop<S> {
    pub fn new(read: Read<S>) -> Backdrop<S> {
        Backdrop {
            read,
            gpu: None,
            live: false,
            drew: false,
        }
    }
}

struct Gpu {
    key: DeviceKey,
    layout: wgpu::PipelineLayout,
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
    program: Option<Program>,
}

/// One module and its pipelines, one per target format: isolated layers draw into other formats
/// than the window's.
struct Program {
    source: Arc<str>,
    /// Always set until the program drops.
    module: Option<wgpu::ShaderModule>,
    pipes: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Drop for Program {
    /// The module holds Rune's parse of the user's shader, which drops recursively: a long
    /// `else if` chain is deep, so drop it on the deep stack too, with the pipelines, which can
    /// hold the last reference to it.
    fn drop(&mut self) {
        let module = self.module.take();
        let pipes = std::mem::take(&mut self.pipes);
        dupin_shader::deep(move || drop((pipes, module)));
    }
}

impl Gpu {
    fn new(device: &wgpu::Device, key: DeviceKey) -> Gpu {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop"),
            size: (UNIFORM_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        Gpu {
            key,
            layout,
            uniforms,
            group,
            program: None,
        }
    }

    fn use_source(&mut self, device: &wgpu::Device, source: &Arc<str>) {
        if self
            .program
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(&p.source, source))
        {
            return;
        }
        // Rune parses the module here and translates it when the pipeline is made: on the main
        // thread, naga's recursion overflows on deep expressions `dupin_shader::compile` passes.
        let module = dupin_shader::deep(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("backdrop"),
                source: wgpu::ShaderSource::Wgsl(source.as_ref().into()),
            })
        });
        self.program = Some(Program {
            source: source.clone(),
            module: Some(module),
            pipes: Vec::new(),
        });
    }

    fn pipe(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> Option<&wgpu::RenderPipeline> {
        let program = self.program.as_mut()?;
        let at = match program.pipes.iter().position(|(f, _)| *f == format) {
            Some(at) => at,
            None => {
                let module = program.module.as_ref()?;
                let layout = &self.layout;
                let pipe = dupin_shader::deep(|| {
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("backdrop"),
                        layout: Some(layout),
                        vertex: wgpu::VertexState {
                            module,
                            entry_point: Some("dupin_vs"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        primitive: wgpu::PrimitiveState {
                            topology: wgpu::PrimitiveTopology::TriangleStrip,
                            ..Default::default()
                        },
                        depth_stencil: None,
                        multisample: Default::default(),
                        fragment: Some(wgpu::FragmentState {
                            module,
                            entry_point: Some("dupin_fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format,
                                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        multiview_mask: None,
                        cache: None,
                    })
                });
                program.pipes.push((format, pipe));
                program.pipes.len() - 1
            }
        };
        Some(&program.pipes[at].1)
    }

    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        site: &EffectSite<'_>,
        inputs: Inputs,
    ) -> bool {
        if self.pipe(device, site.format).is_none() {
            return false;
        }
        let bytes: Vec<u8> = uniforms(site, inputs)
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        queue.write_buffer(&self.uniforms, 0, &bytes);
        let pipe = self.pipe(device, site.format).expect("made above");
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..4, 0..1);
        true
    }
}

/// The uniform buffer `DupinUniforms` in the entry point reads, in its field order.
fn uniforms(site: &EffectSite<'_>, inputs: Inputs) -> [f32; UNIFORM_FLOATS] {
    let i = site.instance;
    let mut u = [0f32; UNIFORM_FLOATS];
    u[0..4].copy_from_slice(&i.rect);
    u[4..8].copy_from_slice(&i.clip);
    for (k, bits) in i.fade.iter().enumerate() {
        u[8 + k] = f32::from_bits(*bits);
    }
    u[12..14].copy_from_slice(&site.origin);
    u[14] = site.size[0] as f32;
    u[15] = site.size[1] as f32;
    u[16..20].copy_from_slice(&site.data);
    u[20] = inputs.time;
    u[21] = site.scale;
    u[22] = if site.srgb_blend { 1.0 } else { 0.0 };
    u[23] = inputs.keystroke;
    u[24] = inputs.query;
    u[25] = inputs.searching;
    u[26] = inputs.mode;
    u[27] = inputs.field;
    u
}

impl<S: 'static> Compositor<S> for Backdrop<S> {
    fn render(&mut self, f: &mut Frame<'_, S>) {
        let key = f.device_key();
        if self.gpu.as_ref().is_none_or(|g| g.key != key) {
            self.gpu = Some(Gpu::new(f.device, key));
        }
        let gpu = self.gpu.as_mut().expect("made above");
        let still = f.rt.reduced_motion || f.rt.system_reduced_motion();
        let scene = (self.read)(f.rt, still);
        if let Some(scene) = &scene {
            gpu.use_source(f.device, &scene.module);
        }
        self.live = scene.as_ref().is_some_and(|s| s.live) && !still;
        let (device, queue, size) = (f.device, f.queue, f.size);
        let clear = f.rt.clear_color();
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        let mut drew = false;
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            if site.mark == MARK
                && let Some(scene) = &scene
            {
                drew |= gpu.draw(device, queue, pass, site, scene.inputs);
            }
        });
        self.drew = drew;
    }

    fn animating(&self) -> bool {
        self.live
    }

    fn draws_own(&self) -> bool {
        self.drew
    }
}
