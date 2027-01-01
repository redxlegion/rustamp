//! The wgpu-backed [`Canvas`](super::super::Canvas).
//!
//! `GpuCanvas` records draw calls into a [`QuadBatch`](super::QuadBatch)
//! and packs sprites into a shared [`Atlas`](super::Atlas). [`GpuCanvas::render`]
//! expands the batch into a vertex buffer, uploads the atlas (and any
//! shape mask) when dirty, and presents one frame through the surface.
//! Draw calls never touch the GPU; only `render` does.
//!
//! The canvas owns everything it needs for as long as the window lives.
//! The surface is created once, when the canvas is created, and a resize
//! reconfigures that same surface instead of making a new one. The atlas
//! texture, the shape-mask texture and the vertex buffer are reused
//! between frames and are only rewritten when their contents actually
//! changed. Rebuilding them per frame makes the driver churn through
//! swapchains, pipelines and buffers, which is what wedged the
//! presentation path on the NVIDIA Wayland driver.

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

/// The smallest vertex buffer the canvas allocates. A frame without any
/// quad still needs a buffer to bind, and a zero-sized buffer is a
/// validation error.
const MIN_VERTEX_BUFFER_SIZE: u64 = 256;

/// A wgpu-backed canvas for one window.
///
/// The canvas keeps the window alive for as long as it presents to it,
/// and it presents through a single surface for its whole life.
pub struct GpuCanvas {
    /// The window the surface presents to. Held so that the window
    /// outlives the surface.
    window: Arc<Window>,
    /// The surface of the window. Created once, reconfigured on resize.
    surface: wgpu::Surface<'static>,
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
    /// The atlas texture, reused while the atlas keeps its size.
    atlas_texture: Option<wgpu::Texture>,
    atlas_view: Option<wgpu::TextureView>,
    atlas_texture_size: (u32, u32),
    /// The shape-mask texture, reused while the mask keeps its size.
    mask_texture: Option<wgpu::Texture>,
    mask_view: Option<wgpu::TextureView>,
    mask_texture_size: (u32, u32),
    bind_group: Option<wgpu::BindGroup>,
    mask_dirty: bool,
    /// The vertex buffer, reused while the vertices fit into it.
    vertex_buffer: Option<wgpu::Buffer>,
    /// The number of frames the driver had no image for.
    ///
    /// A window that is never painted because the driver has no image ready
    /// looks like a window that is not there, so the count is worth a line
    /// of the log.
    skipped: u32,
}

impl std::fmt::Debug for GpuCanvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCanvas")
            .field("window", &self.window.id())
            .field("size", &self.size)
            .field("quads", &self.batch.quads().len())
            .field("atlas", &self.atlas.size())
            .finish_non_exhaustive()
    }
}

impl GpuCanvas {
    /// Creates a GPU canvas for `window` at `size`, borrowing GPU resources
    /// from `context`.
    ///
    /// The surface is created by the caller, on the main thread, and is
    /// used here. Every later frame presents through it, and
    /// [`GpuCanvas::resize`] reconfigures it.
    pub fn new(
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        context: &GpuContext,
        size: (u32, u32),
    ) -> Result<Self, UiError> {
        if context.failed() {
            return Err(UiError::Host("the GPU has failed".to_owned()));
        }
        // The surface keeps the handle it was made from alive, so the
        // window outlives the surface; the canvas keeps a handle of its
        // own as well.
        let hardware = context.hardware(&surface)?;
        let capabilities = surface.get_capabilities(&hardware.adapter);
        tracing::info!(
            formats = capabilities.formats.len(),
            "the GPU surface is ready"
        );
        let config = surface_configuration(&capabilities, size)
            .ok_or_else(|| UiError::Host("the GPU cannot present to this window".to_owned()))?;
        tracing::info!(
            width = config.width,
            height = config.height,
            "configuring the GPU surface"
        );
        configure_surface(&hardware.device, &surface, &config)?;
        tracing::info!("the GPU surface is configured");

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
            window,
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
            atlas_texture_size: (0, 0),
            mask_texture: None,
            mask_view: None,
            mask_texture_size: (0, 0),
            bind_group: None,
            mask_dirty: true,
            vertex_buffer: None,
            skipped: 0,
        })
    }

    /// Prepares the canvas for a surface of `size`; reconfigures the
    /// existing surface when the size changed. Never creates a new
    /// surface.
    ///
    /// A resize that does not change the size does nothing at all: this
    /// runs for every frame, and a needless reconfigure makes the driver
    /// rebuild the swapchain.
    pub fn resize(&mut self, size: (u32, u32)) -> Result<(), UiError> {
        if size == self.size {
            return Ok(());
        }
        self.config.width = size.0.max(1);
        self.config.height = size.1.max(1);
        tracing::info!(width = size.0, height = size.1, "resizing the GPU surface");
        configure_surface(&self.device, &self.surface, &self.config)?;
        self.size = size;
        // The mask is generated at the canvas size, so it has to be
        // rebuilt.
        self.mask_dirty = true;
        Ok(())
    }

    /// Presents the recorded batch: uploads dirty textures, encodes the
    /// quads into the vertex buffer, draws, and submits.
    ///
    /// The result says whether the frame reached the screen: `false` means
    /// the driver had no image ready, so the window was not painted, but
    /// the GPU is still usable.
    pub fn render(&mut self) -> Result<bool, UiError> {
        let Some(surface_texture) = self.acquire_surface_texture()? else {
            // The window is hidden or the driver had no image ready: the
            // frame is skipped, but the GPU is not given up on.
            self.skipped = self.skipped.saturating_add(1);
            if self.skipped == 1 || self.skipped % 120 == 0 {
                tracing::info!(
                    skipped = self.skipped,
                    "the driver had no image ready; the window is not painted"
                );
            }
            return Ok(false);
        };
        tracing::debug!("the GPU frame is acquired");

        let mut views_changed = false;
        if self.atlas.take_dirty() {
            views_changed |= self.upload_atlas();
        }
        if self.mask_dirty {
            self.mask_dirty = false;
            views_changed |= self.upload_mask();
        }
        if views_changed {
            self.rebuild_bind_group();
        }
        let Some(bind_group) = self.bind_group.clone() else {
            return Ok(false);
        };

        // Atlas growth during recording re-packed every entry; refresh the
        // recorded UVs before expanding into vertices.
        self.batch.resolve_uvs(&self.atlas);
        let vertices = build_vertices(self.batch.quads(), self.size, self.atlas.size());
        let vertex_buffer = self.upload_vertices(&vertices);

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
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            let vertex_count = u32::try_from(vertices.len() / VERTEX_STRIDE as usize).unwrap_or(0);
            pass.draw(0..vertex_count, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        tracing::debug!("the GPU frame is submitted");
        // Dropping the surface texture presents the frame.
        drop(surface_texture);
        tracing::debug!("the GPU frame is presented");
        Ok(true)
    }

    /// The texture to draw this frame into.
    ///
    /// `None` means the frame is skipped: the window is hidden or the
    /// driver had no image ready. Neither is a reason to give up on the
    /// GPU, so neither is an error.
    fn acquire_surface_texture(&mut self) -> Result<Option<wgpu::SurfaceTexture>, UiError> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(Some(texture)),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Lost => Err(UiError::Host("GPU surface lost".to_owned())),
            wgpu::CurrentSurfaceTexture::Validation => {
                Err(UiError::Host("GPU surface validation failed".to_owned()))
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                // The surface was resized behind our back: reconfigure it
                // and take the texture once more.
                self.reconfigure()?;
                match self.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(texture)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(Some(texture)),
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => Ok(None),
                    wgpu::CurrentSurfaceTexture::Lost => {
                        Err(UiError::Host("GPU surface lost".to_owned()))
                    }
                    wgpu::CurrentSurfaceTexture::Validation => {
                        Err(UiError::Host("GPU surface validation failed".to_owned()))
                    }
                    wgpu::CurrentSurfaceTexture::Outdated => {
                        Err(UiError::Host("GPU surface outdated".to_owned()))
                    }
                }
            }
        }
    }

    /// Reconfigures the surface for the current size.
    fn reconfigure(&mut self) -> Result<(), UiError> {
        self.config.width = self.size.0.max(1);
        self.config.height = self.size.1.max(1);
        configure_surface(&self.device, &self.surface, &self.config)
    }

    /// Uploads the atlas contents into the atlas texture.
    ///
    /// The texture is reused while the atlas keeps its size; only a grown
    /// atlas needs a new one. Returns whether the texture view changed,
    /// which is what the bind group is rebuilt for.
    fn upload_atlas(&mut self) -> bool {
        let (width, height) = self.atlas.size();
        let data = atlas_bytes(self.atlas.pixels());
        let queue = Arc::clone(&self.queue);
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        };
        if self.atlas_texture_size == (width, height)
            && let Some(texture) = self.atlas_texture.as_ref()
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &data,
                layout,
                extent,
            );
            return false;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            layout,
            extent,
        );
        self.atlas_view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.atlas_texture = Some(texture);
        self.atlas_texture_size = (width, height);
        true
    }

    /// Uploads the shape mask into the mask texture.
    ///
    /// The texture is reused while the mask keeps its dimensions; only a
    /// mask of a different size needs a new one. Returns whether the
    /// texture view changed.
    fn upload_mask(&mut self) -> bool {
        let mask = self.shape_mask();
        let (width, height) = (mask.0, mask.1);
        let data = mask_bytes(&mask.2);
        let queue = Arc::clone(&self.queue);
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width),
            rows_per_image: Some(height),
        };
        if self.mask_texture_size == (width, height)
            && let Some(texture) = self.mask_texture.as_ref()
        {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &data,
                layout,
                extent,
            );
            return false;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            layout,
            extent,
        );
        self.mask_view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.mask_texture = Some(texture);
        self.mask_texture_size = (width, height);
        true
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

    /// Writes `vertices` into the vertex buffer, growing the buffer when
    /// the vertices no longer fit.
    ///
    /// The buffer is reused between frames: it is only replaced when the
    /// vertex data outgrows it.
    fn upload_vertices(&mut self, vertices: &[u8]) -> wgpu::Buffer {
        let needed = u64::try_from(vertices.len()).unwrap_or(0);
        let buffer = vertex_buffer_for(&self.device, self.vertex_buffer.as_ref(), needed);
        if !vertices.is_empty() {
            self.queue.write_buffer(&buffer, 0, vertices);
        }
        self.vertex_buffer = Some(buffer.clone());
        buffer
    }
}

impl Canvas for GpuCanvas {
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
        // The atlas knows whether it changed: a sprite that is already in
        // the atlas leaves it untouched.
        self.batch.record_sprite(source, dest, &mut self.atlas);
    }

    fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32) {
        self.batch.record_text(text, x, y, color, scale);
    }

    fn clear_transparent(&mut self) {
        self.clear_color = Color::rgba(0, 0, 0, 0);
        self.batch.clear();
    }

    fn apply_shape(&mut self, shape: &Shape) {
        if self.shape == *shape {
            // The same shape would produce the same mask; rebuilding it
            // would upload the same bytes again.
            return;
        }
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

/// The atlas pixels as RGBA bytes, row-major.
fn atlas_bytes(pixels: &[Color]) -> Vec<u8> {
    let mut data = Vec::with_capacity(pixels.len() * 4);
    for pixel in pixels {
        data.extend_from_slice(&[pixel.r, pixel.g, pixel.b, pixel.a]);
    }
    data
}

/// The mask flags as single bytes, row-major.
fn mask_bytes(flags: &[bool]) -> Vec<u8> {
    flags
        .iter()
        .map(|opaque| if *opaque { 255 } else { 0 })
        .collect()
}

/// The buffer to draw `needed` bytes from: the existing one when it
/// still fits, a bigger one otherwise.
///
/// The buffer carries `COPY_DST` as well as `VERTEX`: the queue writes the
/// vertices into it, and writing into a buffer that is not a copy
/// destination is a validation error that takes the GPU down for good.
fn vertex_buffer_for(
    device: &wgpu::Device,
    existing: Option<&wgpu::Buffer>,
    needed: u64,
) -> wgpu::Buffer {
    match existing {
        Some(buffer) if buffer.size() >= needed => buffer.clone(),
        _ => device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: needed.next_power_of_two().max(MIN_VERTEX_BUFFER_SIZE),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
    }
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
    use super::{MIN_VERTEX_BUFFER_SIZE, VERTEX_STRIDE, surface_configuration, vertex_buffer_for};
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
        let needed = u64::try_from(vertices.len()).unwrap_or(0);
        let buffer = vertex_buffer_for(&device, None, needed);
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        queue.write_buffer(&buffer, 0, &vertices);
        let error = pollster::block_on(scope.pop());
        assert!(
            error.is_none(),
            "writing the vertices must not be a validation error: {error:?}"
        );
    }

    /// The vertex buffer must be a copy destination, or the queue cannot
    /// write the vertices into it.
    #[test]
    fn the_vertex_buffer_is_a_copy_destination() {
        let (device, _queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        let buffer = vertex_buffer_for(&device, None, u64::from(VERTEX_STRIDE));
        assert!(buffer.usage().contains(wgpu::BufferUsages::VERTEX));
        assert!(buffer.usage().contains(wgpu::BufferUsages::COPY_DST));
    }

    /// The buffer is reused while the vertices fit into it.
    #[test]
    fn the_vertex_buffer_is_reused_while_the_vertices_fit() {
        let (device, _queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        let buffer = vertex_buffer_for(&device, None, u64::from(VERTEX_STRIDE));
        let reused = vertex_buffer_for(&device, Some(&buffer), u64::from(VERTEX_STRIDE));
        assert_eq!(reused.size(), buffer.size());
    }

    /// The buffer grows when the vertices no longer fit into it.
    #[test]
    fn the_vertex_buffer_grows_when_the_vertices_do_not_fit() {
        let (device, _queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        let buffer = vertex_buffer_for(&device, None, u64::from(VERTEX_STRIDE));
        let needed = buffer.size() * 4;
        let grown = vertex_buffer_for(&device, Some(&buffer), needed);
        assert!(grown.size() >= needed);
    }

    /// A frame without any quad still needs a buffer to bind.
    #[test]
    fn the_vertex_buffer_is_never_empty() {
        let (device, _queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        let buffer = vertex_buffer_for(&device, None, 0);
        assert!(buffer.size() >= MIN_VERTEX_BUFFER_SIZE);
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
