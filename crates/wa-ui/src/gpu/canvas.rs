//! The wgpu-backed [`Canvas`](super::super::Canvas).
//!
//! `GpuCanvas` records draw calls into a [`QuadBatch`](super::QuadBatch)
//! and packs sprites into a shared [`Atlas`](super::Atlas). [`GpuCanvas::render`]
//! expands the batch into a vertex buffer, uploads the atlas (and any
//! shape mask) when dirty, and presents one frame through the surface.
//! Draw calls never touch the GPU; only `render` does.

use std::borrow::Cow;
use std::sync::Arc;

use winit::window::Window;

use crate::canvas::{Canvas, Color, Rect, Shape, Sprite};
use crate::error::UiError;
use crate::gpu::atlas::Atlas;
use crate::gpu::device::GpuContext;
use crate::gpu::quads::{Quad, QuadBatch};

/// WGSL shader for the quad pipeline. Vertex attributes: position (NDC),
/// uv (atlas-normalized), colour, textured flag, screen-space position.
/// The fragment shader samples the atlas for textured quads and applies
/// the shape mask texture (sampled at the screen position).
const SHADER: &str = r"
struct VertexInput {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) textured: f32,
    @location(4) screen_pos: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) textured: f32,
    @location(3) screen_pos: vec2<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = vec4<f32>(in.position, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    out.textured = in.textured;
    out.screen_pos = in.screen_pos;
    return out;
}

@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var mask_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var color = in.color;
    if (in.textured > 0.5) {
        color = textureSample(atlas_tex, tex_sampler, in.uv);
    }
    let mask_uv = in.screen_pos / vec2<f32>(textureDimensions(mask_tex));
    color.a *= textureSample(mask_tex, tex_sampler, mask_uv).r;
    return color;
}
";

/// Bytes per vertex: position, uv, colour, textured flag, screen position.
const VERTEX_STRIDE: u32 = 44;

/// A wgpu-backed canvas for one window.
pub struct GpuCanvas<'window> {
    surface: wgpu::Surface<'window>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    atlas: Atlas,
    batch: QuadBatch,
    clear_color: Color,
    shape: Shape,
    size: (u32, u32),
    atlas_texture: Option<wgpu::Texture>,
    atlas_view: Option<wgpu::TextureView>,
    mask_view: Option<wgpu::TextureView>,
    bind_group: Option<wgpu::BindGroup>,
    atlas_dirty: bool,
    mask_dirty: bool,
}

impl std::fmt::Debug for GpuCanvas<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCanvas")
            .field("size", &self.size)
            .field("quads", &self.batch.quads().len())
            .field("atlas", &self.atlas.size())
            .finish()
    }
}

impl<'window> GpuCanvas<'window> {
    /// Creates a GPU canvas for `window` at `size`, borrowing GPU resources
    /// from `context`.
    pub fn new(
        window: &'window Window,
        context: &GpuContext,
        size: (u32, u32),
    ) -> Result<Self, UiError> {
        if context.failed() {
            return Err(UiError::Host("the GPU has failed".to_owned()));
        }
        let surface = context
            .instance
            .create_surface(wgpu::SurfaceTarget::from_window_without_display(window))
            .map_err(|error| UiError::Host(format!("cannot create GPU surface: {error}")))?;
        let hardware = context.hardware(&surface)?;
        let capabilities = surface.get_capabilities(&hardware.adapter);
        let config = surface_configuration(&capabilities, size)
            .ok_or_else(|| UiError::Host("the GPU cannot present to this window".to_owned()))?;
        configure_surface(&hardware.device, &surface, &config)?;

        let module = hardware
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
            });
        let pipeline = build_pipeline(&hardware.device, &module, config.format);
        let bind_group_layout = pipeline.get_bind_group_layout(0);
        let sampler = hardware.device.create_sampler(&wgpu::SamplerDescriptor {
            label: None,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            lod_min_clamp: 0.0,
            lod_max_clamp: f32::MAX,
            compare: None,
            anisotropy_clamp: 1,
            border_color: None,
        });

        Ok(Self {
            surface,
            device: Arc::clone(&hardware.device),
            queue: Arc::clone(&hardware.queue),
            config,
            pipeline,
            bind_group_layout,
            sampler,
            atlas: Atlas::new(256, 256),
            batch: QuadBatch::new(),
            clear_color: Color::rgba(0, 0, 0, 255),
            shape: Shape::Rect,
            size,
            atlas_texture: None,
            atlas_view: None,
            mask_view: None,
            bind_group: None,
            atlas_dirty: true,
            mask_dirty: true,
        })
    }

    /// Presents the recorded batch: uploads dirty textures, encodes the
    /// quads into a vertex buffer, draws, and submits.
    pub fn render(&mut self) -> Result<(), UiError> {
        let current = self.surface.get_current_texture();
        let surface_texture = match current {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Timeout => {
                return Err(UiError::Host("GPU surface timed out".to_owned()));
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                return Err(UiError::Host("GPU surface occluded".to_owned()));
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                return Err(UiError::Host("GPU surface lost".to_owned()));
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(UiError::Host("GPU surface validation failed".to_owned()));
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                // Reconfigure with the current size, then report the failure
                // so the host falls back to the software backend.
                let mut config = self.config.clone();
                config.width = self.size.0.max(1);
                config.height = self.size.1.max(1);
                configure_surface(&self.device, &self.surface, &config)?;
                return Err(UiError::Host("GPU surface outdated".to_owned()));
            }
        };

        if self.atlas_dirty {
            self.upload_atlas();
        }
        if self.mask_dirty {
            self.upload_mask();
        }
        let Some(bind_group) = self.bind_group.as_ref() else {
            return Ok(());
        };

        // Atlas growth during recording re-packed every entry; refresh the
        // recorded UVs before expanding into vertices.
        self.batch.resolve_uvs(&self.atlas);
        let vertices = build_vertices(self.batch.quads(), self.size, self.atlas.size());
        let vertex_buffer = upload_vertices(&self.device, &self.queue, &vertices);

        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(self.clear_color.r) / 255.0,
                            g: f64::from(self.clear_color.g) / 255.0,
                            b: f64::from(self.clear_color.b) / 255.0,
                            a: f64::from(self.clear_color.a) / 255.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            let vertex_count = u32::try_from(vertices.len() / VERTEX_STRIDE as usize).unwrap_or(0);
            pass.draw(0..vertex_count, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        // Dropping the surface texture presents the frame.
        drop(surface_texture);
        Ok(())
    }

    /// Recreates the atlas texture from the current atlas contents.
    fn upload_atlas(&mut self) {
        let (width, height) = self.atlas.size();
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for pixel in self.atlas.pixels() {
            data.extend_from_slice(&[pixel.r, pixel.g, pixel.b, pixel.a]);
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.atlas_view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.atlas_texture = Some(texture);
        self.atlas_dirty = false;
        self.rebuild_bind_group();
    }

    /// Recreates the shape-mask texture from the current shape.
    fn upload_mask(&mut self) {
        let mask = self.shape_mask();
        let (width, height) = (mask.0, mask.1);
        let mut data = Vec::with_capacity(mask.2.len());
        for opaque in &mask.2 {
            data.push(if *opaque { 255 } else { 0 });
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.mask_view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.mask_dirty = false;
        self.rebuild_bind_group();
    }

    /// The shape as a `(width, height, opaque flags)` mask. `Rect` shapes
    /// use a 1×1 opaque mask; ellipse and explicit masks cover the canvas.
    fn shape_mask(&self) -> (u32, u32, Vec<bool>) {
        match &self.shape {
            Shape::Rect => (1, 1, vec![true]),
            Shape::Ellipse => {
                let (width, height) = self.size;
                let mut flags = Vec::with_capacity(width as usize * height as usize);
                for y in 0..height {
                    for x in 0..width {
                        let nx = (f64::from(x) + 0.5) / f64::from(width.max(1)) * 2.0 - 1.0;
                        let ny = (f64::from(y) + 0.5) / f64::from(height.max(1)) * 2.0 - 1.0;
                        flags.push(nx * nx + ny * ny <= 1.0);
                    }
                }
                (width, height, flags)
            }
            Shape::Mask(flags) => {
                // Pad or truncate to the canvas size so the mask texture
                // always matches the surface dimensions.
                let mut flags = flags.clone();
                let expected = self.size.0 as usize * self.size.1 as usize;
                flags.resize(expected, false);
                (self.size.0, self.size.1, flags)
            }
        }
    }

    /// Rebuilds the bind group from the current atlas and mask views.
    fn rebuild_bind_group(&mut self) {
        let (Some(atlas_view), Some(mask_view)) =
            (self.atlas_view.as_ref(), self.mask_view.as_ref())
        else {
            return;
        };
        self.bind_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(mask_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        }));
    }
}

impl Canvas for GpuCanvas<'_> {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn clear(&mut self, color: Color) {
        self.clear_color = color;
        self.batch.clear();
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.batch.record_rect(rect, color);
    }

    fn blend_rect(&mut self, rect: Rect, color: Color) {
        self.batch.record_rect(rect, color);
    }

    fn blit(&mut self, source: &Sprite, dest: Rect) {
        if self
            .batch
            .record_sprite(source, dest, &mut self.atlas)
            .is_some()
        {
            self.atlas_dirty = true;
        }
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32) {
        self.batch.record_text(text, x, y, color, scale);
    }

    fn clear_transparent(&mut self) {
        self.clear_color = Color::rgba(0, 0, 0, 0);
        self.batch.clear();
    }

    fn apply_shape(&mut self, shape: &Shape) {
        self.shape = shape.clone();
        self.mask_dirty = true;
    }
}

fn build_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let attributes = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 8,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 16,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32,
            offset: 32,
            shader_location: 3,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 36,
            shader_location: 4,
        },
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: u64::from(VERTEX_STRIDE),
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The configuration to present `size` with, or `None` when the adapter
/// cannot present to the surface at all.
///
/// The surface reports no formats when the adapter cannot present to it.
/// No configuration can make that work, so the caller has to fall back to
/// the software canvas.
fn surface_configuration(
    capabilities: &wgpu::SurfaceCapabilities,
    size: (u32, u32),
) -> Option<wgpu::SurfaceConfiguration> {
    Some(wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format: *capabilities.formats.first()?,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: size.0.max(1),
        height: size.1.max(1),
        desired_maximum_frame_latency: 2,
        present_mode: *capabilities.present_modes.first()?,
        alpha_mode: wgpu::CompositeAlphaMode::Auto,
        view_formats: Vec::new(),
    })
}

/// Configures the surface, turning a validation failure into an error.
///
/// The failure is caught in an error scope. Without one, wgpu treats it as
/// fatal and aborts the process, which would take the whole application
/// down instead of letting the host fall back to the software canvas.
fn configure_surface(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) -> Result<(), UiError> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    surface.configure(device, config);
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(UiError::Host(format!(
            "cannot configure the GPU surface: {error}"
        ))),
        None => Ok(()),
    }
}

/// Creates the vertex buffer the quads are drawn from and writes the
/// vertices into it.
///
/// The queue writes the vertices into the buffer, so the buffer carries
/// `COPY_DST` as well as `VERTEX`: writing into a buffer that is not a
/// copy destination is a validation error, and it takes the GPU down for
/// good.
fn upload_vertices(device: &wgpu::Device, queue: &wgpu::Queue, vertices: &[u8]) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: vertices.len() as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, vertices);
    buffer
}

/// Expands quads into vertex data: six vertices (two triangles) per quad.
#[allow(clippy::cast_precision_loss)]
fn build_vertices(quads: &[Quad], canvas: (u32, u32), atlas: (u32, u32)) -> Vec<u8> {
    let mut data = Vec::with_capacity(quads.len() * 6 * VERTEX_STRIDE as usize);
    let (canvas_w, canvas_h) = (canvas.0.max(1) as f32, canvas.1.max(1) as f32);
    let (atlas_w, atlas_h) = (atlas.0.max(1) as f32, atlas.1.max(1) as f32);
    for quad in quads {
        let left = quad.x as f32;
        let top = quad.y as f32;
        let right = left + quad.w as f32;
        let bottom = top + quad.h as f32;
        let (ux, uy, uw, uh) = match quad.uv {
            Some((sx, sy, sw, sh)) => (
                sx as f32 / atlas_w,
                sy as f32 / atlas_h,
                sw as f32 / atlas_w,
                sh as f32 / atlas_h,
            ),
            None => (0.0, 0.0, 0.0, 0.0),
        };
        let textured = if quad.uv.is_some() { 1.0 } else { 0.0 };
        let color = if quad.uv.is_some() {
            (1.0, 1.0, 1.0, 1.0)
        } else {
            (
                f32::from(quad.color.r) / 255.0,
                f32::from(quad.color.g) / 255.0,
                f32::from(quad.color.b) / 255.0,
                f32::from(quad.color.a) / 255.0,
            )
        };
        let corners = [
            (left, top, ux, uy),
            (right, top, ux + uw, uy),
            (left, bottom, ux, uy + uh),
            (right, bottom, ux + uw, uy + uh),
        ];
        let order = [0, 1, 2, 1, 2, 3];
        for &index in &order {
            let (px, py, u, v) = corners[index];
            let mut vertex = [
                2.0 * px / canvas_w - 1.0,
                1.0 - 2.0 * py / canvas_h,
                u,
                v,
                color.0,
                color.1,
                color.2,
                color.3,
                textured,
                px,
                py,
            ];
            for value in &mut vertex {
                data.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::{VERTEX_STRIDE, surface_configuration, upload_vertices};
    use wgpu::{PresentMode, SurfaceCapabilities, TextureFormat};

    /// The queue must be able to write the vertices into the buffer.
    ///
    /// The vertex buffer is created for the queue to write into, so it
    /// carries `COPY_DST` as well as `VERTEX`. Writing into a buffer
    /// without `COPY_DST` is a validation error, which takes the GPU
    /// down for good.
    #[test]
    fn the_queue_can_write_the_vertices() {
        let (device, queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        let vertices = vec![0u8; VERTEX_STRIDE as usize];
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        upload_vertices(&device, &queue, &vertices);
        let error = pollster::block_on(scope.pop());
        assert!(
            error.is_none(),
            "writing the vertices must not be a validation error: {error:?}"
        );
    }

    #[test]
    fn a_surface_the_adapter_cannot_present_to_has_no_configuration() {
        let capabilities = SurfaceCapabilities::default();
        assert!(surface_configuration(&capabilities, (640, 480)).is_none());
    }

    #[test]
    fn the_configuration_follows_the_formats_the_surface_reports() {
        let capabilities = SurfaceCapabilities {
            formats: vec![TextureFormat::Bgra8Unorm],
            present_modes: vec![PresentMode::Fifo],
            ..SurfaceCapabilities::default()
        };
        let config = surface_configuration(&capabilities, (640, 480)).expect("a configuration");
        assert_eq!(config.format, TextureFormat::Bgra8Unorm);
        assert_eq!(config.present_mode, PresentMode::Fifo);
        assert_eq!(config.width, 640);
        assert_eq!(config.height, 480);
    }

    #[test]
    fn a_configuration_is_never_empty_sized() {
        let capabilities = SurfaceCapabilities {
            formats: vec![TextureFormat::Bgra8Unorm],
            present_modes: vec![PresentMode::Fifo],
            ..SurfaceCapabilities::default()
        };
        let config = surface_configuration(&capabilities, (0, 0)).expect("a configuration");
        assert_eq!(config.width, 1);
        assert_eq!(config.height, 1);
    }
}
