//! The 3D renderer: wgpu draws the voxel mesh and region overlays into an
//! offscreen texture, which is read back and handed to GPUI as an image.
//!
//! GPUI can't show an external GPU texture on every platform yet, so this
//! read-back is the portable path. It costs a copy per frame, and frames are
//! only drawn when the camera or the overlays change.

use anyhow::{Context as _, Result, anyhow};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use super::mesh::Vertex;

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

/// Per-frame values the shaders read.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Uniforms {
    pub view_proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
    /// x: Y above which blocks are cut away; y: fog start; z: fog end; w: 1 for schematic.
    pub params: [f32; 4],
    pub fog_color: [f32; 4],
    /// Clip space back to the world, for the sky's view directions.
    pub inv_view_proj: [[f32; 4]; 4],
}

const SHADER: &str = r#"
struct U {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    params: vec4<f32>,
    fog_color: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;

// The sky: one triangle over the whole view, coloured by the direction each pixel looks.
struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: SkyOut;
    o.pos = vec4<f32>(xy, 1.0, 1.0);
    o.ndc = xy;
    return o;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    if (u.params.w > 0.5) {
        return vec4<f32>(u.fog_color.rgb, 1.0);
    }
    let near = u.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let far = u.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w - near.xyz / near.w);
    // Minecraft's daytime sky: blue overhead, paler at the horizon, the void's darker blue below.
    let zenith = vec3<f32>(0.471, 0.655, 1.0);
    let horizon = u.fog_color.rgb;
    let below = vec3<f32>(0.42, 0.55, 0.82);
    var c = mix(horizon, zenith, smoothstep(0.0, 0.45, dir.y));
    if (dir.y < 0.0) {
        c = mix(horizon, below, smoothstep(0.0, 0.6, -dir.y));
    }
    return vec4<f32>(c, 1.0);
}
@group(0) @binding(1) var atlas: texture_2d_array<f32>;
@group(0) @binding(2) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>,
    @location(4) @interpolate(flat) layer: u32,
};

@vertex
fn vs(@location(0) p: vec3<f32>, @location(1) c: vec4<f32>, @location(2) uv: vec2<f32>, @location(3) tint: vec4<f32>, @location(4) layer: u32) -> VsOut {
    var o: VsOut;
    o.pos = u.view_proj * vec4<f32>(p, 1.0);
    o.color = c;
    o.world = p;
    o.uv = uv;
    o.tint = tint;
    o.layer = layer;
    return o;
}

fn shade(in: VsOut, t: vec4<f32>) -> vec4<f32> {
    var c = in.color.rgb;
    if (u.params.w > 0.5) {
        let g = dot(c, vec3<f32>(0.299, 0.587, 0.114));
        c = vec3<f32>(g * 0.55 + 0.08);
    } else if (in.uv.x >= 0.0) {
        c = t.rgb * in.tint.rgb;
    }
    let d = distance(in.world, u.eye.xyz);
    let f = clamp((d - u.params.y) / max(u.params.z - u.params.y, 1.0), 0.0, 0.85);
    return vec4<f32>(mix(c, u.fog_color.rgb, f), in.color.a);
}

@fragment
fn fs_terrain(in: VsOut) -> @location(0) vec4<f32> {
    // Sampled before any branch, as WGSL requires.
    let t = textureSample(atlas, samp, max(in.uv, vec2<f32>(0.0)), in.layer);
    if (in.world.y > u.params.x + 0.001) {
        discard;
    }
    // Cut-out textures: leaves, glass, ladders, plants.
    if (in.uv.x >= 0.0 && t.a < 0.5) {
        discard;
    }
    return shade(in, t);
}

// Stained glass, ice and water, blended over what's behind.
@fragment
fn fs_translucent(in: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(atlas, samp, max(in.uv, vec2<f32>(0.0)), in.layer);
    if (in.world.y > u.params.x + 0.001 || t.a < 0.02) {
        discard;
    }
    let c = shade(in, t);
    var a = t.a;
    if (u.params.w > 0.5) {
        a = 0.45;
    }
    return vec4<f32>(c.rgb, a);
}

@fragment
fn fs_overlay(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

/// A texture array of 16 px layers with the given mip levels (each level's
/// layers one after another). Separate layers can't bleed into each other.
fn atlas_view(device: &wgpu::Device, queue: &wgpu::Queue, size: u32, layers: u32, levels: &[Vec<u8>]) -> wgpu::TextureView {
    let layers = layers.max(1);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("block textures"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (i, data) in levels.iter().enumerate() {
        let s = (size >> i).max(1);
        let bytes = (4 * s * s * layers) as usize;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: i as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &data[..bytes.min(data.len())],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * s), rows_per_image: Some(s) },
            wgpu::Extent3d { width: s, height: s, depth_or_array_layers: layers },
        );
    }
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

fn bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniforms: &wgpu::Buffer, view: &wgpu::TextureView, sampler: &wgpu::Sampler) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

struct Target {
    size: (u32, u32),
    msaa: wgpu::TextureView,
    resolve: wgpu::Texture,
    resolve_view: wgpu::TextureView,
    depth: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded_row: u32,
}

struct Terrain {
    vertices: wgpu::Buffer,
    indices: Option<wgpu::Buffer>,
    count: u32,
    translucent: Option<wgpu::Buffer>,
    translucent_count: u32,
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    sky_pipeline: wgpu::RenderPipeline,
    terrain_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    max_layers: u32,
    overlay_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    terrain: Option<Terrain>,
    target: Option<Target>,
    pub adapter_name: String,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| anyhow!("no GPU adapter: {e}"))?;
        let adapter_name = adapter.get_info().name;
        let max_layers = adapter.limits().max_texture_array_layers;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("pgm-pilot 3D"),
            // As many texture layers as the GPU allows: one per block texture.
            required_limits: wgpu::Limits { max_texture_array_layers: adapter.limits().max_texture_array_layers, ..wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()) },
            ..Default::default()
        }))
        .context("creating the GPU device")?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("voxels"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        // Pixel-crisp up close, smoothly averaged in the distance.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let white = atlas_view(&device, &queue, 1, 1, &[vec![255; 4]]);
        let bind_group = bind(&device, &bgl, &uniforms, &white, &sampler);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4, 2 => Float32x2, 3 => Unorm8x4, 4 => Uint32],
        };
        let pipeline = |label: &str, fs: &str, topology: wgpu::PrimitiveTopology, blend: bool, depth_write: bool, cull: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[Some(vertex_layout.clone())] },
                primitive: wgpu::PrimitiveState { topology, cull_mode: cull.then_some(wgpu::Face::Back), ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_sky"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let terrain_pipeline = pipeline("terrain", "fs_terrain", wgpu::PrimitiveTopology::TriangleList, false, true, true);
        let translucent_pipeline = pipeline("translucent", "fs_translucent", wgpu::PrimitiveTopology::TriangleList, true, false, true);
        let overlay_pipeline = pipeline("overlay", "fs_overlay", wgpu::PrimitiveTopology::TriangleList, true, false, false);
        let line_pipeline = pipeline("lines", "fs_overlay", wgpu::PrimitiveTopology::LineList, true, false, false);
        Ok(Gpu { device, queue, sky_pipeline, terrain_pipeline, translucent_pipeline, max_layers, overlay_pipeline, line_pipeline, uniforms, bind_group, bind_layout: bgl, sampler, terrain: None, target: None, adapter_name })
    }

    /// Uses `atlas` for textured faces from now on.
    pub fn set_atlas(&mut self, atlas: &crate::block_textures::BlockTextures) {
        // Past the GPU's limit, later textures show the first layer.
        let view = atlas_view(&self.device, &self.queue, crate::block_textures::TILE, atlas.layers.min(self.max_layers), &atlas.levels);
        self.bind_group = bind(&self.device, &self.bind_layout, &self.uniforms, &view, &self.sampler);
    }

    pub fn upload_terrain(&mut self, vertices: &[Vertex], indices: &[u32], translucent: &[u32]) {
        if indices.is_empty() && translucent.is_empty() {
            self.terrain = None;
            return;
        }
        let vb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("terrain vertices"), contents: bytemuck::cast_slice(vertices), usage: wgpu::BufferUsages::VERTEX });
        let index = |label: &str, list: &[u32]| {
            (!list.is_empty()).then(|| self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(list), usage: wgpu::BufferUsages::INDEX }))
        };
        self.terrain = Some(Terrain {
            vertices: vb,
            indices: index("terrain indices", indices),
            count: indices.len() as u32,
            translucent: index("translucent indices", translucent),
            translucent_count: translucent.len() as u32,
        });
    }

    fn target(&mut self, w: u32, h: u32) -> &Target {
        if self.target.as_ref().is_none_or(|t| t.size != (w, h)) {
            let tex = |label: &str, format: wgpu::TextureFormat, samples: u32, usage: wgpu::TextureUsages| {
                self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
            };
            let msaa = tex("msaa", COLOR_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
            let resolve = tex("resolve", COLOR_FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let resolve_view = resolve.create_view(&Default::default());
            let depth = tex("depth", DEPTH_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
            let padded_row = (w * 4).div_ceil(256) * 256;
            let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: padded_row as u64 * h as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.target = Some(Target { size: (w, h), msaa, resolve, resolve_view, depth, readback, padded_row });
        }
        self.target.as_ref().expect("set above")
    }

    /// Draws a frame and returns its pixels, BGRA, tightly packed.
    pub fn render(&mut self, w: u32, h: u32, uniforms: &Uniforms, clear: [f64; 3], overlay: &[Vertex], lines: &[Vertex]) -> Result<Vec<u8>> {
        let (w, h) = (w.clamp(1, 8192), h.clamp(1, 8192));
        self.queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(uniforms));
        let overlay_buf = (!overlay.is_empty()).then(|| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("overlay"), contents: bytemuck::cast_slice(overlay), usage: wgpu::BufferUsages::VERTEX })
        });
        let line_buf = (!lines.is_empty()).then(|| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("lines"), contents: bytemuck::cast_slice(lines), usage: wgpu::BufferUsages::VERTEX })
        });
        self.target(w, h);
        let t = self.target.as_ref().expect("created");
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(&t.resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: clear[0], g: clear[1], b: clear[2], a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.sky_pipeline);
            pass.draw(0..3, 0..1);
            if let Some(terrain) = &self.terrain {
                if let Some(ib) = &terrain.indices {
                    pass.set_pipeline(&self.terrain_pipeline);
                    pass.set_vertex_buffer(0, terrain.vertices.slice(..));
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..terrain.count, 0, 0..1);
                }
            }
            if let Some(buf) = &line_buf {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..lines.len() as u32, 0..1);
            }
            // Blended terrain after everything solid, so what's behind shows through.
            if let Some(terrain) = &self.terrain {
                if let Some(ib) = &terrain.translucent {
                    pass.set_pipeline(&self.translucent_pipeline);
                    pass.set_vertex_buffer(0, terrain.vertices.slice(..));
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..terrain.translucent_count, 0, 0..1);
                }
            }
            if let Some(buf) = &overlay_buf {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..overlay.len() as u32, 0..1);
            }
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &t.resolve, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &t.readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(t.padded_row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);

        let slice = t.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| anyhow!("GPU poll failed: {e}"))?;
        rx.recv().context("GPU read-back was dropped")?.map_err(|e| anyhow!("GPU read-back failed: {e}"))?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().map_err(|e| anyhow!("GPU read-back failed: {e:?}"))?;
            for row in 0..h as usize {
                let start = row * t.padded_row as usize;
                out.extend_from_slice(&data[start..start + w as usize * 4]);
            }
        }
        t.readback.unmap();
        Ok(out)
    }
}
