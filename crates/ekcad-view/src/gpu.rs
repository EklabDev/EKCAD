//! Drawing with Metal, or with Direct3D 12 on Windows. Mesh changes arrive as small writes into one big buffer.

use bytemuck::{Pod, Zeroable};
use ekcad_core::mesh::GpuVertex;
use glam::{Mat4, UVec2, Vec4};
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::*;

const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const BACKGROUND: Color = Color { r: 0.030, g: 0.034, b: 0.042, a: 1.0 };
/// Behind pictures for an AI app. Black and white bodies both stand out from it.
const PAPER: Color = Color { r: 0.30, g: 0.34, b: 0.42, a: 1.0 };

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Scene {
    pub view_proj: Mat4,
    pub eye: Vec4,
    pub right: Vec4,
    pub up: Vec4,
    /// Direction and distance of the plane that cuts the view open. Zero for none.
    pub cut: Vec4,
    pub keys: [Vec4; 8],
    pub filaments: [Vec4; 8],
}

/// Per-body drawing settings.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Style {
    pub model: Mat4,
    /// Mixed into the colour by its fourth value.
    pub tint: Vec4,
    /// Opacity, then 0 or 1 each: stripes, colours stand for filaments, and
    /// opacity of the vertices means how much they are protected.
    pub look: Vec4,
}

impl Default for Style {
    fn default() -> Self {
        Self { model: Mat4::IDENTITY, tint: Vec4::ZERO, look: Vec4::new(1.0, 0.0, 1.0, 0.0) }
    }
}

/// Everything in one frame, in drawing order.
#[derive(Default)]
pub struct Frame<'a> {
    pub solids: Vec<(&'a Model, Style)>,
    /// Outlines along the edges of solids.
    pub edges: Vec<(&'a Model, Style)>,
    pub clear: Vec<(&'a Model, Style)>,
    pub lines: Vec<GpuVertex>,
    /// Pictures to draw over.
    pub pictures: Vec<(&'a Model, Style)>,
    /// See-through triangles, in world coordinates.
    pub sheets: Vec<GpuVertex>,
    /// Drawings, in front of the scene. Later ones cover earlier ones.
    pub marks: Vec<GpuVertex>,
    /// Handles, always in front of the scene.
    pub top: Vec<GpuVertex>,
    pub top_lines: Vec<GpuVertex>,
}

pub struct Model {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}

/// Position of the 3D area inside the window, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub window: UVec2,
    pub origin: UVec2,
    pub size: UVec2,
}

/// The size of the window as the system tells it. With a scale of 150% the page
/// can only say it to about a pixel, and the picture would be stretched. Zero if nobody told.
pub static WINDOW: std::sync::Mutex<UVec2> = std::sync::Mutex::new(UVec2::ZERO);

/// The told size, if it is the one that the page means.
pub fn exact(from_page: UVec2) -> UVec2 {
    let told = *WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if told.min_element() > 0 && told.as_ivec2().distance_squared(from_page.as_ivec2()) <= 8 { told } else { from_page }
}

pub struct Gpu {
    device: Device,
    queue: Queue,
    surface: Option<Surface<'static>>,
    format: TextureFormat,
    scene: Buffer,
    group: BindGroup,
    solid: RenderPipeline,
    lines: RenderPipeline,
    sheets: RenderPipeline,
    solid_cut: RenderPipeline,
    lines_cut: RenderPipeline,
    color: Texture,
    depth: Texture,
    /// Used in place of a window for tests and screenshots.
    offscreen: Texture,
    area: Area,
}

impl Gpu {
    pub fn instance() -> Instance {
        Instance::new(InstanceDescriptor { backends: if cfg!(windows) { Backends::DX12 } else { Backends::METAL }, ..InstanceDescriptor::new_without_display_handle() })
    }

    pub fn new(instance: &Instance, surface: Option<Surface<'static>>, area: Area) -> Result<Self, String> {
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            compatible_surface: surface.as_ref(),
            ..Default::default()
        }))
        .map_err(|e| format!("No graphics card found: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| format!("The graphics card could not be opened: {e}"))?;

        let format = match &surface {
            Some(s) => {
                let formats = s.get_capabilities(&adapter).formats;
                formats.iter().copied().find(|f| *f == TextureFormat::Bgra8UnormSrgb).unwrap_or(formats[0])
            }
            None => TextureFormat::Bgra8UnormSrgb,
        };
        let scene = device.create_buffer(&BufferDescriptor {
            label: Some("scene"),
            size: size_of::<Scene>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[BindGroupEntry { binding: 0, resource: scene.as_entire_binding() }],
        });
        let shader = device.create_shader_module(include_wgsl!("shader.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |fragment: &str, topology, write_depth| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(VertexBufferLayout {
                            array_stride: size_of::<GpuVertex>() as u64,
                            step_mode: VertexStepMode::Vertex,
                            attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4],
                        }),
                        Some(VertexBufferLayout {
                            array_stride: size_of::<Style>() as u64,
                            step_mode: VertexStepMode::Instance,
                            attributes: &vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4],
                        }),
                    ],
                },
                primitive: PrimitiveState { topology, ..Default::default() },
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write_depth),
                    depth_compare: Some(CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: Some(BlendState::ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let solid = pipeline("lit", PrimitiveTopology::TriangleList, true);
        let lines = pipeline("plain", PrimitiveTopology::LineList, false);
        let sheets = pipeline("plain", PrimitiveTopology::TriangleList, false);
        let solid_cut = pipeline("lit_cut", PrimitiveTopology::TriangleList, true);
        let lines_cut = pipeline("plain_cut", PrimitiveTopology::LineList, false);
        let [color, depth, offscreen] = targets(&device, format, area.window);
        let gpu = Self { device, queue, surface, format, scene, group, solid, lines, sheets, solid_cut, lines_cut, color, depth, offscreen, area };
        gpu.configure();
        Ok(gpu)
    }

    fn configure(&self) {
        if let Some(s) = &self.surface {
            s.configure(
                &self.device,
                &SurfaceConfiguration {
                    usage: TextureUsages::RENDER_ATTACHMENT,
                    format: self.format,
                    color_space: Default::default(),
                    width: self.area.window.x,
                    height: self.area.window.y,
                    present_mode: PresentMode::Fifo,
                    desired_maximum_frame_latency: 2,
                    alpha_mode: CompositeAlphaMode::Auto,
                    view_formats: vec![],
                },
            );
        }
    }

    pub fn area(&self) -> Area {
        self.area
    }

    pub fn set_area(&mut self, area: Area) {
        if area.window.min_element() == 0 || area.size.min_element() == 0 {
            return;
        }
        let resized = area.window != self.area.window;
        self.area = area;
        if resized {
            [self.color, self.depth, self.offscreen] = targets(&self.device, self.format, area.window);
            self.configure();
        }
    }

    pub fn model(&self, vertices: &[GpuVertex], indices: &[u32]) -> Model {
        let make = |contents, usage| self.device.create_buffer_init(&BufferInitDescriptor { label: None, contents, usage });
        Model {
            vertices: make(bytemuck::cast_slice(vertices), BufferUsages::VERTEX | BufferUsages::COPY_DST),
            indices: make(bytemuck::cast_slice(indices), BufferUsages::INDEX),
            count: indices.len() as u32,
        }
    }

    pub fn write(&self, model: &Model, first: usize, vertices: &[GpuVertex]) {
        self.queue.write_buffer(
            &model.vertices,
            (first * size_of::<GpuVertex>()) as u64,
            bytemuck::cast_slice(vertices),
        );
    }

    /// Draws one frame. Returns false if the window had nothing to draw on.
    pub fn draw(&mut self, scene: &Scene, items: &Frame) -> bool {
        let frame = match self.surface.as_ref().map(|s| s.get_current_texture()) {
            None => None,
            Some(CurrentSurfaceTexture::Success(t) | CurrentSurfaceTexture::Suboptimal(t)) => Some(t),
            Some(CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost) => {
                self.configure();
                return false;
            }
            Some(_) => return false,
        };
        let target = frame.as_ref().map_or(&self.offscreen, |f| &f.texture);
        self.paint(scene, items, self.area, [&self.color, &self.depth, target], BACKGROUND);
        if let Some(f) = frame {
            self.queue.present(f);
        }
        true
    }

    /// Draws a picture of its own as a PNG, without touching the window.
    pub fn picture(&self, scene: &Scene, items: &Frame, size: UVec2) -> Result<Vec<u8>, String> {
        let [color, depth, target] = targets(&self.device, self.format, size);
        let area = Area { window: size, origin: UVec2::ZERO, size };
        self.paint(scene, items, area, [&color, &depth, &target], PAPER);
        self.png(&target)
    }

    fn paint(&self, scene: &Scene, items: &Frame, area: Area, [color, depth, target]: [&Texture; 3], background: Color) {
        self.queue.write_buffer(&self.scene, 0, bytemuck::bytes_of(scene));
        let buffer = |contents: &[u8]| {
            self.device.create_buffer_init(&BufferInitDescriptor { label: None, contents, usage: BufferUsages::VERTEX })
        };
        let groups = [&items.solids, &items.edges, &items.pictures, &items.clear];
        let cut = scene.cut.truncate() != glam::Vec3::ZERO;
        // The first instance is the identity, for things already in world coordinates.
        let mut instances = vec![Style { look: Vec4::X, ..Default::default() }];
        instances.extend(groups.iter().flat_map(|g| g.iter().map(|i| i.1)));
        let instances = buffer(bytemuck::cast_slice(&instances));
        let loose = [&items.lines, &items.sheets, &items.top, &items.top_lines, &items.marks].map(|v| (buffer(bytemuck::cast_slice(v)), v.len() as u32));
        let [color, depth, target] = [color, depth, target].map(|t| t.create_view(&Default::default()));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &color,
                    depth_slice: None,
                    resolve_target: Some(&target),
                    ops: Operations { load: LoadOp::Clear(background), store: StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(Operations { load: LoadOp::Clear(1.0), store: StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let Area { origin, size, .. } = area;
            // Handles get the nearest sliver of the depth range, so they are never hidden.
            let depth = |pass: &mut RenderPass, from, to| {
                pass.set_viewport(origin.x as f32, origin.y as f32, size.x as f32, size.y as f32, from, to)
            };
            depth(&mut pass, 0.01, 1.0);
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_vertex_buffer(1, instances.slice(..));
            let mut at = 1;
            for (n, group) in groups.into_iter().enumerate() {
                pass.set_pipeline(match (n, cut) {
                    (1, false) => &self.lines,
                    (1, true) => &self.lines_cut,
                    (2, _) => &self.sheets,
                    (_, false) => &self.solid,
                    (_, true) => &self.solid_cut,
                });
                for (m, _) in group {
                    if m.count > 0 {
                        pass.set_vertex_buffer(0, m.vertices.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), IndexFormat::Uint32);
                        pass.draw_indexed(0..m.count, 0, at..at + 1);
                    }
                    at += 1;
                }
                if n == 1 {
                    loose_draw(&mut pass, &self.lines, &loose[0]);
                }
            }
            loose_draw(&mut pass, &self.sheets, &loose[1]);
            depth(&mut pass, 0.0, 0.01);
            loose_draw(&mut pass, &self.sheets, &loose[4]);
            loose_draw(&mut pass, &self.solid, &loose[2]);
            loose_draw(&mut pass, &self.lines, &loose[3]);
        }
        self.queue.submit([encoder.finish()]);
    }

    /// Waits until the graphics card has finished everything sent so far.
    pub fn wait(&self) {
        let _ = self.device.poll(PollType::wait_indefinitely());
    }

    /// Saves the last offscreen frame as a PNG.
    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        std::fs::write(path, self.png(&self.offscreen)?).map_err(|e| e.to_string())
    }

    fn png(&self, picture: &Texture) -> Result<Vec<u8>, String> {
        let (w, h) = (picture.width(), picture.height());
        let row = (w * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            picture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            picture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(MapMode::Read, |r| r.expect("reading back a frame"));
        self.wait();
        let data = buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
        let pixels: Vec<u8> = data
            .chunks(row as usize)
            .flat_map(|r| r[..w as usize * 4].chunks(4).flat_map(|p| [p[2], p[1], p[0]]))
            .collect();
        let mut out = Vec::new();
        let mut png = png::Encoder::new(&mut out, w, h);
        png.set_color(png::ColorType::Rgb);
        png.write_header().and_then(|mut w| w.write_image_data(&pixels)).map_err(|e| e.to_string())?;
        Ok(out)
    }
}

fn loose_draw(pass: &mut RenderPass, pipeline: &RenderPipeline, (buffer, count): &(Buffer, u32)) {
    if *count > 0 {
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..*count, 0..1);
    }
}

fn targets(device: &Device, format: TextureFormat, size: UVec2) -> [Texture; 3] {
    [(format, SAMPLES, TextureUsages::empty()), (DEPTH, SAMPLES, TextureUsages::empty()), (format, 1, TextureUsages::COPY_SRC)]
        .map(|(format, sample_count, extra)| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d { width: size.x.max(1), height: size.y.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT | extra,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        })
}
