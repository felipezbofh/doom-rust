//! `gpu_renderer` — dual-mode `wgpu` GPU offloading renderer for Doom in Rust.
//!
//! - **Mode A (`RendererMode::ModeA`)**: Uploads the 8-bit `PLAYPAL`-indexed software
//!   framebuffer; GPU runs a compute palette-LUT expansion pass + aspect-preserving
//!   Nearest / Sharp Bilinear / Retro CRT presentation shader.
//! - **Mode B (`RendererMode::ModeB`)**: Full GPU hardware 3D rasterizer rendering
//!   packed texture atlases, triangulated sectors, dynamic doors/lifts, panoramic sky,
//!   and depth-tested billboard sprites with sub-tic camera interpolation.

pub mod adapter;
pub mod atlas;
pub mod geometry;

use std::sync::Arc;

use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;
use winit::window::Window;

use doom_sim::{SimSnapshot, SoftRenderer, STBAR_HEIGHT};
use wad_loader::{linedef_flags, AssetBank, ColorMap, MapData, NO_SIDEDEF};

pub use adapter::{AdapterProfile, GpuTier, PresentFilter, RendererMode};
use atlas::{AtlasRegion, BuiltAtlases};
use geometry::{doom_to_gpu, LevelGeometry, WorldVertex};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PaletteUniform {
    tint: [f32; 4],
    dims: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PresentUniform {
    params: [f32; 4],
    tint: [f32; 4],
    screen_size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    tint: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct HudVertex {
    ndc_pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

impl HudVertex {
    const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<HudVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 8,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
        ],
    };
}

/// Title screen state rendered when the game starts before entering a map.
#[derive(Clone, Debug, Default)]
pub struct TitleMenuState {
    pub active: bool,
    pub in_skill_select: bool,
    pub selected_index: usize,
    pub selected_skill: u8,
    pub anim_tic: u64,
    pub renderer_label: String,
}

/// Overlay state supplied by `doom_app` each frame.
#[derive(Clone, Debug, Default)]
pub struct OverlayOptions {
    pub show_automap: bool,
    pub show_telemetry: bool,
    pub show_subtitles: bool,
    pub show_pause_menu: bool,
    pub fps: f32,
    pub frame_ms: f32,
    pub sim_tps: f32,
    pub controller_summary: Option<String>,
    pub flash_intensity: f32,
    pub fov_deg: f32,
    pub title_menu: Option<TitleMenuState>,
}

pub struct GpuRenderer {
    _instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    surface_config: Option<wgpu::SurfaceConfiguration>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub profile: AdapterProfile,
    pub width: u32,
    pub height: u32,
    _format: wgpu::TextureFormat,

    pub mode: RendererMode,
    pub filter: PresentFilter,
    pub internal_res: (u32, u32),

    // Shared map/asset caches for Mode A & Mode B.
    map: MapData,
    assets: AssetBank,
    colormap: ColorMap,
    atlases: BuiltAtlases,
    soft: SoftRenderer,

    // Mode A GPU resources.
    indexed_tex: wgpu::Texture,
    palette_tex: wgpu::Texture,
    _expanded_tex: wgpu::Texture,
    palette_uniform_buf: wgpu::Buffer,
    palette_compute_pipeline: wgpu::ComputePipeline,
    palette_compute_bg: wgpu::BindGroup,
    present_uniform_buf: wgpu::Buffer,
    present_pipeline: wgpu::RenderPipeline,
    present_bg: wgpu::BindGroup,

    // Mode B GPU resources.
    level_geom: LevelGeometry,
    world_vbuf: wgpu::Buffer,
    sprite_vbuf: wgpu::Buffer,
    sprite_capacity: usize,
    camera_uniform_buf: wgpu::Buffer,
    world_pipeline: wgpu::RenderPipeline,
    world_bg: wgpu::BindGroup,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,

    // HUD / STBAR / Automap / Telemetry overlay.
    hud_pipeline: wgpu::RenderPipeline,
    hud_bg: wgpu::BindGroup,
    hud_vbuf: wgpu::Buffer,
    hud_capacity: usize,
    hud_verts: Vec<HudVertex>,

    // Headless render target (used when `surface` is None).
    offscreen_tex: Option<wgpu::Texture>,
    offscreen_view: Option<wgpu::TextureView>,
}

impl GpuRenderer {
    /// Create a windowed GPU renderer attached to a `winit` window.
    pub fn new_windowed(
        window: Arc<Window>,
        map: MapData,
        assets: AssetBank,
        colormap: ColorMap,
        preferred_mode: Option<RendererMode>,
        preferred_filter: Option<PresentFilter>,
        preferred_res: Option<(u32, u32)>,
        vsync: bool,
    ) -> Result<Self> {
        let size = window.inner_size();
        let width = size.width.max(320);
        let height = size.height.max(200);
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let surface = instance.create_surface(window).context("create wgpu surface")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .context("request suitable GPU adapter")?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let present_mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        let renderer = Self::build_core(
            instance,
            adapter,
            Some(surface),
            Some(surface_config),
            width,
            height,
            format,
            map,
            assets,
            colormap,
            preferred_mode,
            preferred_filter,
            preferred_res,
        )?;
        if let (Some(surf), Some(cfg)) = (renderer.surface.as_ref(), renderer.surface_config.as_ref()) {
            surf.configure(&renderer.device, cfg);
        }
        Ok(renderer)
    }

    /// Create a headless offscreen GPU renderer (for `--screenshot` and CI smoke tests).
    pub fn new_headless(
        width: u32,
        height: u32,
        map: MapData,
        assets: AssetBank,
        colormap: ColorMap,
        preferred_mode: Option<RendererMode>,
        preferred_filter: Option<PresentFilter>,
        preferred_res: Option<(u32, u32)>,
    ) -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .context("request headless GPU adapter")?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        Self::build_core(
            instance,
            adapter,
            None,
            None,
            width,
            height,
            format,
            map,
            assets,
            colormap,
            preferred_mode,
            preferred_filter,
            preferred_res,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_core(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        surface: Option<wgpu::Surface<'static>>,
        surface_config: Option<wgpu::SurfaceConfiguration>,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        map: MapData,
        assets: AssetBank,
        colormap: ColorMap,
        preferred_mode: Option<RendererMode>,
        preferred_filter: Option<PresentFilter>,
        preferred_res: Option<(u32, u32)>,
    ) -> Result<Self> {
        let profile = AdapterProfile::classify(&adapter);
        log::info!(
            "GPU Adapter: {} | Backend: {} | Type: {} | Tier: {}",
            profile.name,
            profile.backend,
            profile.device_type,
            profile.tier.label()
        );

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("doom-rs device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .context("create wgpu device")?;

        let internal_res = preferred_res.unwrap_or(profile.default_internal_res);
        let mode = preferred_mode.unwrap_or(RendererMode::ModeB);
        let filter = preferred_filter.unwrap_or(PresentFilter::RetroCrt);

        let atlases = BuiltAtlases::build(&map, &assets, profile.max_texture_dim);
        let soft = SoftRenderer::new(internal_res.0, internal_res.1);

        // --- Mode A textures & pipelines ---
        let (indexed_tex, palette_tex, expanded_tex) =
            create_mode_a_textures(&device, &queue, internal_res.0, internal_res.1, &assets);
        let palette_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("palette_uniform"),
            contents: bytemuck::bytes_of(&PaletteUniform {
                tint: [0.0; 4],
                dims: [internal_res.0, internal_res.1, 0, 0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let palette_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("palette_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let palette_compute_bg = create_palette_bg(
            &device,
            &palette_bgl,
            &indexed_tex,
            &palette_tex,
            &expanded_tex,
            &palette_uniform_buf,
        );
        let palette_cs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("palette_compute.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/palette_compute.wgsl").into()),
        });
        let palette_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("palette_pl"),
            bind_group_layouts: &[&palette_bgl],
            push_constant_ranges: &[],
        });
        let palette_compute_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("palette_compute_pipeline"),
                layout: Some(&palette_pl),
                module: &palette_cs,
                entry_point: Some("cs_expand_palette"),
                compilation_options: Default::default(),
                cache: None,
            });

        let linear_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_samp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let nearest_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest_samp"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let sky_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky_samp"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let present_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("present_uniform"),
            contents: bytemuck::bytes_of(&PresentUniform {
                params: [0.0, internal_res.0 as f32, internal_res.1 as f32, width as f32 / height as f32],
                tint: [0.0; 4],
                screen_size: [width as f32, height as f32, 4.0 / 3.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let present_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("present_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let present_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present_bg"),
            layout: &present_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&expanded_tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&linear_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: present_uniform_buf.as_entire_binding(),
                },
            ],
        });
        let present_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("palette_present.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/palette_present.wgsl").into()),
        });
        let present_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("present_pl"),
            bind_group_layouts: &[&present_bgl],
            push_constant_ranges: &[],
        });
        let present_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("present_pipeline"),
            layout: Some(&present_pl),
            vertex: wgpu::VertexState {
                module: &present_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &present_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // --- Mode B textures & pipeline ---
        let world_atlas_tex = upload_rgba_tex(
            &device,
            &queue,
            "world_atlas",
            atlases.world_size,
            atlases.world_size,
            &atlases.world_rgba,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let sky_tex = upload_rgba_tex(
            &device,
            &queue,
            "sky_tex",
            atlases.sky_width,
            atlases.sky_height,
            &atlases.sky_rgba,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let level_geom = LevelGeometry::build(&map, &atlases);
        let world_vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("world_vbuf"),
            contents: bytemuck::cast_slice(&level_geom.vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let sprite_capacity = 2048 * 6;
        let sprite_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite_vbuf"),
            size: (sprite_capacity * std::mem::size_of::<WorldVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera_uniform"),
            contents: bytemuck::bytes_of(&CameraUniform {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                cam_pos: [0.0; 4],
                tint: [0.0; 4],
                params: [0.0, 1.0, 0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let world_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let world_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world_bg"),
            layout: &world_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&world_atlas_tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&sky_tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sky_samp),
                },
            ],
        });
        let world_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("world3d.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/world3d.wgsl").into()),
        });
        let world_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world_pl"),
            bind_group_layouts: &[&world_bgl],
            push_constant_ranges: &[],
        });
        let world_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("world_pipeline"),
            layout: Some(&world_pl),
            vertex: wgpu::VertexState {
                module: &world_shader,
                entry_point: Some("vs_main"),
                buffers: &[WorldVertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &world_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let (depth_tex, depth_view) = create_depth_tex(&device, width, height);

        // --- HUD overlay pipeline ---
        let hud_atlas_tex = upload_rgba_tex(
            &device,
            &queue,
            "hud_atlas",
            atlases.hud_size,
            atlases.hud_size,
            &atlases.hud_rgba,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let hud_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hud_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let hud_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hud_bg"),
            layout: &hud_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&hud_atlas_tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&nearest_samp),
                },
            ],
        });
        let hud_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hud_overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/hud_overlay.wgsl").into()),
        });
        let hud_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud_pl"),
            bind_group_layouts: &[&hud_bgl],
            push_constant_ranges: &[],
        });
        let hud_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud_pipeline"),
            layout: Some(&hud_pl),
            vertex: wgpu::VertexState {
                module: &hud_shader,
                entry_point: Some("vs_main"),
                buffers: &[HudVertex::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &hud_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let hud_capacity = 32768 * 6;
        let hud_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hud_vbuf"),
            size: (hud_capacity * std::mem::size_of::<HudVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (offscreen_tex, offscreen_view) = if surface.is_none() {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("offscreen_rt"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            (Some(t), Some(v))
        } else {
            (None, None)
        };

        Ok(Self {
            _instance: instance,
            surface,
            surface_config,
            device,
            queue,
            profile,
            width,
            height,
            _format: format,
            mode,
            filter,
            internal_res,
            map,
            assets,
            colormap,
            atlases,
            soft,
            indexed_tex,
            palette_tex,
            _expanded_tex: expanded_tex,
            palette_uniform_buf,
            palette_compute_pipeline,
            palette_compute_bg,
            present_uniform_buf,
            present_pipeline,
            present_bg,
            level_geom,
            world_vbuf,
            sprite_vbuf,
            sprite_capacity,
            camera_uniform_buf,
            world_pipeline,
            world_bg,
            depth_tex,
            depth_view,
            hud_pipeline,
            hud_bg,
            hud_vbuf,
            hud_capacity,
            hud_verts: Vec::with_capacity(8192),
            offscreen_tex,
            offscreen_view,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.width = width;
        self.height = height;
        if let (Some(surf), Some(cfg)) = (self.surface.as_ref(), self.surface_config.as_mut()) {
            cfg.width = width;
            cfg.height = height;
            surf.configure(&self.device, cfg);
        }
        let (dt, dv) = create_depth_tex(&self.device, width, height);
        self.depth_tex = dt;
        self.depth_view = dv;
    }

    pub fn reload_map(&mut self, map: MapData) {
        self.atlases = BuiltAtlases::build(&map, &self.assets, self.profile.max_texture_dim);
        self.level_geom = LevelGeometry::build(&map, &self.atlases);
        self.world_vbuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("world_vbuf"),
            contents: bytemuck::cast_slice(&self.level_geom.vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let world_atlas_tex = upload_rgba_tex(
            &self.device,
            &self.queue,
            "world_atlas",
            self.atlases.world_size,
            self.atlases.world_size,
            &self.atlases.world_rgba,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let sky_tex = upload_rgba_tex(
            &self.device,
            &self.queue,
            "sky_tex",
            self.atlases.sky_width,
            self.atlases.sky_height,
            &self.atlases.sky_rgba,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let sky_samp = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        self.world_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world_bg"),
            layout: &self.world_pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&world_atlas_tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&sky_tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sky_samp),
                },
            ],
        });
        self.map = map;
    }

    pub fn render_window(&mut self, snap: &SimSnapshot, alpha: f32, overlay: &OverlayOptions) -> Result<()> {
        let surface = self.surface.as_ref().context("not a windowed renderer")?;
        let frame = match surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                if let Some(cfg) = self.surface_config.as_ref() {
                    surface.configure(&self.device, cfg);
                }
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        let view = frame.texture.create_view(&Default::default());
        self.encode_frame(&view, snap, alpha, overlay);
        frame.present();
        Ok(())
    }

    /// Render a frame into an offscreen RGBA8 buffer (for screenshots and CI smoke tests).
    pub fn render_to_rgba(&mut self, snap: &SimSnapshot, alpha: f32, overlay: &OverlayOptions) -> Result<Vec<u8>> {
        let view = self
            .offscreen_view
            .clone()
            .context("not a headless renderer")?;
        let tex = self
            .offscreen_tex
            .clone()
            .context("not a headless renderer")?;

        self.encode_frame(&view, snap, alpha, overlay);

        let bpp = 4u32;
        let unpadded = self.width * bpp;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback_buf"),
            size: (padded * self.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("readback_enc"),
        });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(enc.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv().context("map readback channel")??;

        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((unpadded * self.height) as usize);
        for y in 0..self.height {
            let start = (y * padded) as usize;
            rgba.extend_from_slice(&mapped[start..start + unpadded as usize]);
        }
        drop(mapped);
        readback.unmap();
        Ok(rgba)
    }

    fn compute_tint(snap: &SimSnapshot, flash_intensity: f32) -> [f32; 4] {
        let scale = flash_intensity.clamp(0.0, 1.0);
        if snap.damage_flash > 0.02 {
            [0.85, 0.06, 0.04, (snap.damage_flash * 0.55 * scale).min(0.65)]
        } else if snap.bonus_flash > 0.02 {
            [0.95, 0.82, 0.25, (snap.bonus_flash * 0.30 * scale).min(0.35)]
        } else if snap.radsuit_active {
            [0.10, 0.85, 0.18, 0.22 * scale]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    }

    fn encode_frame(&mut self, target_view: &wgpu::TextureView, snap: &SimSnapshot, alpha: f32, overlay: &OverlayOptions) {
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("doom-rs frame"),
        });

        // Title screen bypasses world rendering and presents TITLEPIC + interactive menu.
        if let Some(title) = overlay.title_menu.as_ref().filter(|t| t.active) {
            self.build_title_screen_verts(title, overlay);
            self.upload_hud_verts();
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("title_screen_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.04,
                            g: 0.015,
                            b: 0.015,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            if !self.hud_verts.is_empty() {
                rpass.set_pipeline(&self.hud_pipeline);
                rpass.set_bind_group(0, &self.hud_bg, &[]);
                rpass.set_vertex_buffer(0, self.hud_vbuf.slice(..));
                rpass.draw(0..self.hud_verts.len() as u32, 0..1);
            }
            drop(rpass);
            self.queue.submit(Some(enc.finish()));
            return;
        }

        let tint = Self::compute_tint(snap, overlay.flash_intensity.max(0.01));

        match self.mode {
            RendererMode::ModeA => {
                // Render indexed framebuffer via headless `SoftRenderer`, then GPU-offload
                // PLAYPAL expansion (compute) + aspect/CRT presentation (fragment).
                let indices = self.soft.render(&self.map, &self.assets, &self.colormap, snap, alpha);
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.indexed_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    indices,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(self.internal_res.0),
                        rows_per_image: Some(self.internal_res.1),
                    },
                    wgpu::Extent3d {
                        width: self.internal_res.0,
                        height: self.internal_res.1,
                        depth_or_array_layers: 1,
                    },
                );
                let pal_rgba = self.assets.playpal.rgba_table(0);
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.palette_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &pal_rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256 * 4),
                        rows_per_image: Some(1),
                    },
                    wgpu::Extent3d {
                        width: 256,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
                self.queue.write_buffer(
                    &self.palette_uniform_buf,
                    0,
                    bytemuck::bytes_of(&PaletteUniform {
                        tint,
                        dims: [self.internal_res.0, self.internal_res.1, 0, 0],
                    }),
                );
                let filter_id = match self.filter {
                    PresentFilter::Nearest => 0.0,
                    PresentFilter::SharpBilinear => 1.0,
                    PresentFilter::RetroCrt => 2.0,
                };
                self.queue.write_buffer(
                    &self.present_uniform_buf,
                    0,
                    bytemuck::bytes_of(&PresentUniform {
                        params: [
                            filter_id,
                            self.internal_res.0 as f32,
                            self.internal_res.1 as f32,
                            self.width as f32 / self.height.max(1) as f32,
                        ],
                        tint: [0.0; 4],
                        screen_size: [self.width as f32, self.height as f32, 4.0 / 3.0, 0.0],
                    }),
                );

                // GPU Compute pass: PLAYPAL lookup -> RGBA8 texture.
                {
                    let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("palette_expand_cs"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&self.palette_compute_pipeline);
                    cpass.set_bind_group(0, &self.palette_compute_bg, &[]);
                    cpass.dispatch_workgroups(
                        self.internal_res.0.div_ceil(8),
                        self.internal_res.1.div_ceil(8),
                        1,
                    );
                }

                // Present pass with scaling / CRT shader.
                self.build_hud_verts(snap, overlay, false);
                self.upload_hud_verts();
                {
                    let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("present_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    rpass.set_pipeline(&self.present_pipeline);
                    rpass.set_bind_group(0, &self.present_bg, &[]);
                    rpass.draw(0..3, 0..1);

                    if !self.hud_verts.is_empty() {
                        rpass.set_pipeline(&self.hud_pipeline);
                        rpass.set_bind_group(0, &self.hud_bg, &[]);
                        rpass.set_vertex_buffer(0, self.hud_vbuf.slice(..));
                        rpass.draw(0..self.hud_verts.len() as u32, 0..1);
                    }
                }
            }

            RendererMode::ModeB => {
                // Sync dynamic sectors (doors/lifts/lights) in-place.
                if self.level_geom.sync_dynamic_sectors(
                    &snap.sector_floors,
                    &snap.sector_ceilings,
                    &snap.sector_lights,
                    &snap.dirty_sectors,
                ) {
                    self.queue.write_buffer(
                        &self.world_vbuf,
                        0,
                        bytemuck::cast_slice(&self.level_geom.vertices),
                    );
                }

                let (px, py, pz, ang, pitch_deg) = snap.interpolated_pose(alpha);
                let bob = snap.bob_phase.sin() * snap.bob_amount * 0.7;
                let shake = if snap.screen_shake > 0.01 {
                    ((snap.tic as f32 * 3.1).sin()) * snap.screen_shake * 1.4
                } else {
                    0.0
                };
                let eye = Vec3::from(doom_to_gpu(px, py, pz + snap.view_height + bob + shake));
                let yaw_rad = ang.to_radians_f32();
                let pitch_rad = pitch_deg.to_radians();
                let fwd = Vec3::new(
                    yaw_rad.cos() * pitch_rad.cos(),
                    pitch_rad.sin(),
                    -yaw_rad.sin() * pitch_rad.cos(),
                )
                .normalize();
                let target = eye + fwd;

                let bar_frac = STBAR_HEIGHT as f32 / 200.0;
                let view_h_px = ((self.height as f32) * (1.0 - bar_frac)).max(1.0);
                let aspect = self.width as f32 / view_h_px;
                let fov_deg = if overlay.fov_deg > 30.0 { overlay.fov_deg } else { 70.0 };
                let proj = Mat4::perspective_rh(fov_deg.to_radians(), aspect, 4.0, 4096.0);
                let view_mat = Mat4::look_at_rh(eye, target, Vec3::Y);
                let view_proj = proj * view_mat;

                self.queue.write_buffer(
                    &self.camera_uniform_buf,
                    0,
                    bytemuck::bytes_of(&CameraUniform {
                        view_proj: view_proj.to_cols_array_2d(),
                        cam_pos: [eye.x, eye.y, eye.z, yaw_rad],
                        tint,
                        params: [pitch_rad, 1.0, if self.profile.enable_bloom { 1.0 } else { 0.0 }, 0.0],
                    }),
                );

                // Build camera-facing billboard sprites.
                let right = fwd.cross(Vec3::Y).normalize_or_zero();
                let sprite_verts = self.build_sprite_verts(snap, right);
                if !sprite_verts.is_empty() {
                    let count = sprite_verts.len().min(self.sprite_capacity);
                    self.queue.write_buffer(
                        &self.sprite_vbuf,
                        0,
                        bytemuck::cast_slice(&sprite_verts[..count]),
                    );
                }

                // Build STBAR + weapon + automap + subtitles + telemetry overlay.
                self.build_hud_verts(snap, overlay, true);
                self.upload_hud_verts();

                {
                    let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("world3d_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color {
                                    r: 0.03,
                                    g: 0.03,
                                    b: 0.045,
                                    a: 1.0,
                                }),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &self.depth_view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });

                    // Restrict 3D world render to viewport above STBAR.
                    let vp_h = (self.height as f32 * (1.0 - bar_frac)).round().max(1.0) as u32;
                    rpass.set_viewport(0.0, 0.0, self.width as f32, vp_h as f32, 0.0, 1.0);

                    rpass.set_pipeline(&self.world_pipeline);
                    rpass.set_bind_group(0, &self.world_bg, &[]);
                    rpass.set_vertex_buffer(0, self.world_vbuf.slice(..));
                    rpass.draw(0..self.level_geom.vertices.len() as u32, 0..1);

                    let sp_count = sprite_verts.len().min(self.sprite_capacity) as u32;
                    if sp_count > 0 {
                        rpass.set_vertex_buffer(0, self.sprite_vbuf.slice(..));
                        rpass.draw(0..sp_count, 0..1);
                    }
                }

                // Separate 2D overlay pass (no depth attachment) for STBAR, weapon, automap & telemetry.
                if !self.hud_verts.is_empty() {
                    let mut hpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("hud_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    });
                    hpass.set_pipeline(&self.hud_pipeline);
                    hpass.set_bind_group(0, &self.hud_bg, &[]);
                    hpass.set_vertex_buffer(0, self.hud_vbuf.slice(..));
                    hpass.draw(0..self.hud_verts.len() as u32, 0..1);
                }
            }
        }

        self.queue.submit(Some(enc.finish()));
    }

    fn build_sprite_verts(&self, snap: &SimSnapshot, right: Vec3) -> Vec<WorldVertex> {
        let mut out = Vec::with_capacity(snap.sprites.len() * 6);
        for s in &snap.sprites {
            let entry = self
                .atlases
                .sprites
                .get(&(s.sprite, s.frame, 1))
                .or_else(|| self.atlases.sprites.get(&(s.sprite, s.frame, 0)))
                .or_else(|| self.atlases.sprites.get(&(s.sprite, b'A', 1)))
                .or_else(|| self.atlases.sprites.get(&(s.sprite, b'A', 0)));
            let Some(&(reg, mirrored)) = entry else {
                continue;
            };
            let base = Vec3::from(doom_to_gpu(s.x, s.y, s.z));
            let w = reg.width as f32;
            let h = reg.height as f32;
            let off_l = reg.left_offset as f32;
            let bl = base - right * off_l;
            let br = base + right * (w - off_l);
            let tl = bl + Vec3::Y * h;
            let tr = br + Vec3::Y * h;
            let (u0, u1) = if mirrored { (1.0, 0.0) } else { (0.0, 1.0) };
            let rect = [reg.u0, reg.v0, reg.u1, reg.v1];
            let light = if s.fullbright {
                1.0
            } else {
                (s.light.clamp(0, 255) as f32) / 255.0
            };
            out.push(WorldVertex { pos: bl.to_array(), uv: [u0, 1.0], atlas_rect: rect, light, flags: 1.0, contrast: 1.0 });
            out.push(WorldVertex { pos: br.to_array(), uv: [u1, 1.0], atlas_rect: rect, light, flags: 1.0, contrast: 1.0 });
            out.push(WorldVertex { pos: tr.to_array(), uv: [u1, 0.0], atlas_rect: rect, light, flags: 1.0, contrast: 1.0 });
            out.push(WorldVertex { pos: bl.to_array(), uv: [u0, 1.0], atlas_rect: rect, light, flags: 1.0, contrast: 1.0 });
            out.push(WorldVertex { pos: tr.to_array(), uv: [u1, 0.0], atlas_rect: rect, light, flags: 1.0, contrast: 1.0 });
            out.push(WorldVertex { pos: tl.to_array(), uv: [u0, 0.0], atlas_rect: rect, light, flags: 1.0, contrast: 1.0 });
        }
        out
    }

    fn upload_hud_verts(&mut self) {
        if !self.hud_verts.is_empty() {
            let count = self.hud_verts.len().min(self.hud_capacity);
            self.queue.write_buffer(
                &self.hud_vbuf,
                0,
                bytemuck::cast_slice(&self.hud_verts[..count]),
            );
        }
    }

    fn push_quad(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, reg: AtlasRegion, color: [f32; 4]) {
        if self.hud_verts.len() + 6 > self.hud_capacity {
            return;
        }
        let w = self.width as f32;
        let h = self.height as f32;
        let nx0 = (x0 / w) * 2.0 - 1.0;
        let ny0 = 1.0 - (y0 / h) * 2.0;
        let nx1 = (x1 / w) * 2.0 - 1.0;
        let ny1 = 1.0 - (y1 / h) * 2.0;
        self.hud_verts.push(HudVertex { ndc_pos: [nx0, ny0], uv: [reg.u0, reg.v0], color });
        self.hud_verts.push(HudVertex { ndc_pos: [nx1, ny0], uv: [reg.u1, reg.v0], color });
        self.hud_verts.push(HudVertex { ndc_pos: [nx1, ny1], uv: [reg.u1, reg.v1], color });
        self.hud_verts.push(HudVertex { ndc_pos: [nx0, ny0], uv: [reg.u0, reg.v0], color });
        self.hud_verts.push(HudVertex { ndc_pos: [nx1, ny1], uv: [reg.u1, reg.v1], color });
        self.hud_verts.push(HudVertex { ndc_pos: [nx0, ny1], uv: [reg.u0, reg.v1], color });
    }

    fn push_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: [f32; 4]) {
        if self.hud_verts.len() + 6 > self.hud_capacity {
            return;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        let nx = -dy / len * thickness * 0.5;
        let ny = dx / len * thickness * 0.5;
        let w = self.width as f32;
        let h = self.height as f32;
        let to_ndc = |x: f32, y: f32| [(x / w) * 2.0 - 1.0, 1.0 - (y / h) * 2.0];
        let uv = [self.atlases.white_region.u0, self.atlases.white_region.v0];
        let p0 = to_ndc(x0 + nx, y0 + ny);
        let p1 = to_ndc(x1 + nx, y1 + ny);
        let p2 = to_ndc(x1 - nx, y1 - ny);
        let p3 = to_ndc(x0 - nx, y0 - ny);
        self.hud_verts.push(HudVertex { ndc_pos: p0, uv, color });
        self.hud_verts.push(HudVertex { ndc_pos: p1, uv, color });
        self.hud_verts.push(HudVertex { ndc_pos: p2, uv, color });
        self.hud_verts.push(HudVertex { ndc_pos: p0, uv, color });
        self.hud_verts.push(HudVertex { ndc_pos: p2, uv, color });
        self.hud_verts.push(HudVertex { ndc_pos: p3, uv, color });
    }

    fn draw_text(&mut self, text: &str, mut x: f32, y: f32, scale: f32, color: [f32; 4]) {
        let start_x = x;
        for ch in text.to_ascii_uppercase().chars() {
            if ch == '\n' {
                x = start_x;
                continue;
            }
            if ch == ' ' {
                x += 5.0 * scale;
                continue;
            }
            let code = ch as u32;
            let name = format!("STCFN{code:03}");
            if let Some(&reg) = self.atlases.hud_patches.get(&name) {
                let gw = reg.width as f32 * scale;
                let gh = reg.height as f32 * scale;
                self.push_quad(x, y, x + gw, y + gh, reg, color);
                x += gw + 0.5 * scale;
            } else {
                x += 5.0 * scale;
            }
        }
    }

    fn draw_stbar_number(&mut self, val: i32, right_x: f32, y: f32, sx: f32, sy: f32, pct: bool) {
        let mut cursor = right_x;
        if pct {
            if let Some(&reg) = self.atlases.hud_patches.get("STTPRCNT") {
                self.push_quad(
                    cursor * sx,
                    y * sy,
                    (cursor + reg.width as f32) * sx,
                    (y + reg.height as f32) * sy,
                    reg,
                    [1.0; 4],
                );
            }
        }
        let s = val.clamp(0, 999).to_string();
        for ch in s.chars().rev() {
            let name = format!("STTNUM{ch}");
            if let Some(&reg) = self.atlases.hud_patches.get(&name) {
                cursor -= reg.width as f32;
                self.push_quad(
                    cursor * sx,
                    y * sy,
                    (cursor + reg.width as f32) * sx,
                    (y + reg.height as f32) * sy,
                    reg,
                    [1.0; 4],
                );
            }
        }
    }

    fn build_hud_verts(&mut self, snap: &SimSnapshot, overlay: &OverlayOptions, draw_world_hud: bool) {
        self.hud_verts.clear();
        let w = self.width as f32;
        let h = self.height as f32;
        let white = self.atlases.white_region;

        if draw_world_hud {
            let sx = w / 320.0;
            let sy = h / 200.0;
            let bar_y = h - STBAR_HEIGHT as f32 * sy;

            // Weapon psprite anchored to bottom-center above STBAR.
            let spec = snap.weapon.spec();
            let wp_reg = self
                .atlases
                .weapons
                .get(&(spec.sprite, snap.weapon_fire_frame))
                .or_else(|| self.atlases.weapons.get(&(spec.sprite, b'A')))
                .copied();
            if let Some(reg) = wp_reg {
                let w_scale = h / 200.0;
                let virtual_left = (w - 320.0 * w_scale) * 0.5;
                let bob_x = (snap.bob_phase * 0.5).cos() * snap.bob_amount * 1.4;
                let bob_y = snap.bob_phase.sin().abs() * snap.bob_amount * 0.9 + snap.weapon_offset_y;
                let x0 = virtual_left + (-reg.left_offset as f32 + bob_x) * w_scale;
                let y0 = (-reg.top_offset as f32 + bob_y) * w_scale;
                let x1 = x0 + reg.width as f32 * w_scale;
                let y1 = (y0 + reg.height as f32 * w_scale).min(bar_y + 2.0);
                // Adjust UV bottom slightly if clipped at STBAR edge.
                let mut clipped = reg;
                let full_h = (reg.height as f32 * w_scale).max(1.0);
                if y1 < y0 + full_h {
                    let frac = ((y1 - y0) / full_h).clamp(0.0, 1.0);
                    clipped.v1 = reg.v0 + (reg.v1 - reg.v0) * frac;
                }
                self.push_quad(x0, y0, x1, y1, clipped, [1.0; 4]);
            }

            // STBAR background & numeric stats.
            if let Some(&stbar) = self.atlases.hud_patches.get("STBAR") {
                self.push_quad(0.0, bar_y, w, h, stbar, [1.0; 4]);
            }
            if snap.active_ammo >= 0 {
                self.draw_stbar_number(snap.active_ammo, 44.0, 171.0, sx, sy, false);
            }
            self.draw_stbar_number(snap.health, 90.0, 171.0, sx, sy, true);
            self.draw_stbar_number(snap.armor, 221.0, 171.0, sx, sy, true);

            // Weapon ownership LEDs (slots 2..7).
            for slot in 2..=7u8 {
                let owned = match slot {
                    2 => snap.owned_weapons[1],
                    3 => snap.owned_weapons[2] || snap.owned_weapons[8],
                    4 => snap.owned_weapons[3],
                    5 => snap.owned_weapons[4],
                    6 => snap.owned_weapons[5],
                    7 => snap.owned_weapons[6],
                    _ => false,
                };
                let patch_name = if owned {
                    format!("STYSNUM{slot}")
                } else {
                    format!("STGNUM{slot}")
                };
                if let Some(&reg) = self.atlases.hud_patches.get(&patch_name) {
                    let col = (slot - 2) % 3;
                    let row = (slot - 2) / 3;
                    let lx = 111.0 + col as f32 * 12.0;
                    let ly = 172.0 + row as f32 * 10.0;
                    self.push_quad(lx * sx, ly * sy, (lx + reg.width as f32) * sx, (ly + reg.height as f32) * sy, reg, [1.0; 4]);
                }
            }

            // Status bar Doomguy face.
            if let Some(&face) = self.atlases.hud_patches.get(&snap.face_lump) {
                self.push_quad(143.0 * sx, 168.0 * sy, (143.0 + face.width as f32) * sx, (168.0 + face.height as f32) * sy, face, [1.0; 4]);
            }

            // Key icons.
            for (k, &has) in snap.keys.iter().enumerate() {
                if !has {
                    continue;
                }
                let name = format!("STKEYS{k}");
                if let Some(&reg) = self.atlases.hud_patches.get(&name) {
                    let row = (k % 3) as f32;
                    let kx = 239.0;
                    let ky = 171.0 + row * 10.0;
                    self.push_quad(kx * sx, ky * sy, (kx + reg.width as f32) * sx, (ky + reg.height as f32) * sy, reg, [1.0; 4]);
                }
            }

            // Right-hand ammo tallies.
            let ammo_rows = [
                (snap.ammo[1], snap.max_ammo[1], 173.0),
                (snap.ammo[2], snap.max_ammo[2], 179.0),
                (snap.ammo[3], snap.max_ammo[3], 185.0),
                (snap.ammo[4], snap.max_ammo[4], 191.0),
            ];
            for (cur, max_a, ay) in ammo_rows {
                self.draw_text(&format!("{cur:3}"), 276.0 * sx, ay * sy, sy * 0.55, [1.0, 0.85, 0.25, 1.0]);
                self.draw_text(&format!("{max_a:3}"), 300.0 * sx, ay * sy, sy * 0.55, [0.9, 0.72, 0.20, 0.9]);
            }

            // Subtle crosshair dot.
            let cx = w * 0.5;
            let cy = bar_y * 0.5;
            self.push_quad(cx - 2.0, cy - 2.0, cx + 2.0, cy + 2.0, white, [1.0, 1.0, 1.0, 0.42]);
        }

        // Automap overlay.
        if overlay.show_automap {
            let map_bottom = h * 0.84;
            self.push_quad(0.0, 0.0, w, map_bottom, white, [0.02, 0.025, 0.04, 0.82]);
            let zoom = 0.28f32 * (h / 720.0).max(0.6);
            let cx = w * 0.5;
            let cy = map_bottom * 0.5;
            let px = snap.player_x;
            let py = snap.player_y;

            let mut lines_to_draw: Vec<(f32, f32, f32, f32, [f32; 4])> = Vec::new();
            for (i, ld) in self.map.linedefs.iter().enumerate() {
                if !snap.seen_linedefs.get(i).copied().unwrap_or(false) {
                    continue;
                }
                let v1 = &self.map.vertices[ld.v1 as usize];
                let v2 = &self.map.vertices[ld.v2 as usize];
                let x0 = cx + (v1.x as f32 - px) * zoom;
                let y0 = cy - (v1.y as f32 - py) * zoom;
                let x1 = cx + (v2.x as f32 - px) * zoom;
                let y1 = cy - (v2.y as f32 - py) * zoom;
                let color = if (ld.flags & linedef_flags::TWO_SIDED) == 0 || ld.back_sidedef == NO_SIDEDEF {
                    [0.98, 0.22, 0.16, 0.95] // solid wall red
                } else if ld.special != 0 {
                    [1.0, 0.85, 0.22, 0.95] // interactive gold
                } else {
                    [0.62, 0.42, 0.24, 0.72] // height change brown
                };
                lines_to_draw.push((x0, y0, x1, y1, color));
            }
            for (x0, y0, x1, y1, color) in lines_to_draw {
                self.push_line(x0, y0, x1, y1, 1.8, color);
            }

            // Player directional arrow.
            let ang = snap.player_angle.to_radians_f32();
            let tip_x = cx + ang.cos() * 14.0;
            let tip_y = cy - ang.sin() * 14.0;
            let back_l_x = cx + (ang + 2.4).cos() * 9.0;
            let back_l_y = cy - (ang + 2.4).sin() * 9.0;
            let back_r_x = cx + (ang - 2.4).cos() * 9.0;
            let back_r_y = cy - (ang - 2.4).sin() * 9.0;
            self.push_line(tip_x, tip_y, back_l_x, back_l_y, 2.5, [0.95, 1.0, 0.95, 1.0]);
            self.push_line(tip_x, tip_y, back_r_x, back_r_y, 2.5, [0.95, 1.0, 0.95, 1.0]);
            self.push_line(back_l_x, back_l_y, back_r_x, back_r_y, 2.0, [0.95, 1.0, 0.95, 1.0]);

            // Automap header & counters.
            let header = format!(
                "{}  K:{}/{}  I:{}/{}  S:{}/{}",
                snap.map_name,
                snap.kills, snap.total_monsters,
                snap.items, snap.total_items,
                snap.secrets, snap.total_secrets
            );
            self.draw_text(&header, 20.0, 18.0, 1.65, [1.0, 0.9, 0.35, 1.0]);
        }

        // Status message line (top-left).
        if let Some(msg) = &snap.message {
            let y = if overlay.show_automap { 44.0 } else { 14.0 };
            self.draw_text(msg, 18.0, y, 1.5, [1.0, 0.88, 0.35, 1.0]);
        }

        // Telemetry overlay ([F4] / --benchmark).
        if overlay.show_telemetry {
            let panel_w = 430.0f32.min(w - 20.0);
            let panel_h = 122.0;
            let px = w - panel_w - 14.0;
            let py = 14.0;
            self.push_quad(px, py, px + panel_w, py + panel_h, white, [0.02, 0.03, 0.05, 0.88]);
            self.draw_text(
                &format!("FPS: {:5.1}  ({:.2} MS)  SIM: {:.1} HZ", overlay.fps, overlay.frame_ms, overlay.sim_tps),
                px + 12.0,
                py + 10.0,
                1.35,
                [0.45, 1.0, 0.55, 1.0],
            );
            self.draw_text(
                &format!("MODE: {}  [F2]", self.mode.label()),
                px + 12.0,
                py + 30.0,
                1.35,
                [0.95, 0.95, 1.0, 1.0],
            );
            let mode_line = match self.mode {
                RendererMode::ModeB => "SHADER: GPU 3D + DEPTH".to_string(),
                RendererMode::ModeA => format!("FILTER: {}  [F3]", self.filter.label()),
            };
            self.draw_text(
                &mode_line,
                px + 12.0,
                py + 50.0,
                1.35,
                [0.95, 0.95, 1.0, 1.0],
            );
            let adapter_short: String = self.profile.name.chars().take(24).collect();
            self.draw_text(
                &format!("GPU: {} ({})", adapter_short, self.profile.backend),
                px + 12.0,
                py + 70.0,
                1.25,
                [0.75, 0.88, 1.0, 1.0],
            );
            self.draw_text(
                &format!("HASH: {:016X}  TIC: {}", snap.state_hash, snap.tic),
                px + 12.0,
                py + 90.0,
                1.2,
                [1.0, 0.82, 0.35, 1.0],
            );
        }

        // Dynamic gamepad prompt / status bar just above STBAR.
        if let Some(ctrl_text) = &overlay.controller_summary {
            let bar_y = h - (STBAR_HEIGHT as f32 / 200.0) * h - 28.0;
            self.push_quad(12.0, bar_y, w - 12.0, bar_y + 24.0, white, [0.02, 0.03, 0.05, 0.72]);
            self.draw_text(ctrl_text, 22.0, bar_y + 6.0, 1.15, [0.85, 0.93, 1.0, 1.0]);
        }

        // Accessibility audio subtitles.
        if overlay.show_subtitles && !snap.subtitles.is_empty() {
            let mut sy = h - (STBAR_HEIGHT as f32 / 200.0) * h - 56.0;
            for line in snap.subtitles.iter().rev().take(2) {
                self.push_quad(w * 0.5 - 150.0, sy - 2.0, w * 0.5 + 150.0, sy + 18.0, white, [0.0, 0.0, 0.0, 0.65]);
                self.draw_text(line, w * 0.5 - 138.0, sy + 2.0, 1.25, [1.0, 1.0, 0.9, 1.0]);
                sy -= 22.0;
            }
        }

        // Pause menu overlay.
        if overlay.show_pause_menu {
            self.push_quad(0.0, 0.0, w, h, white, [0.0, 0.0, 0.0, 0.55]);
            self.draw_text("PAUSED", w * 0.5 - 58.0, h * 0.34, 2.8, [1.0, 0.25, 0.2, 1.0]);
            self.draw_text("ESC RESUME  F2 MODE  F3 FILTER", w * 0.5 - 175.0, h * 0.44, 1.5, [1.0, 0.95, 0.9, 1.0]);
            self.draw_text("F5 SAVE  F9 LOAD  TAB AUTOMAP", w * 0.5 - 170.0, h * 0.50, 1.5, [1.0, 0.95, 0.9, 1.0]);
            self.draw_text("F4 STATS  F6 SUBTITLES  F7 LOOK", w * 0.5 - 176.0, h * 0.56, 1.5, [1.0, 0.95, 0.9, 1.0]);
        }
    }

    fn build_title_screen_verts(&mut self, title: &TitleMenuState, overlay: &OverlayOptions) {
        self.hud_verts.clear();
        let w = self.width as f32;
        let h = self.height as f32;
        let white = self.atlases.white_region;

        // Draw TITLEPIC preserving classic 4:3 aspect centered in window.
        let target_aspect = 4.0 / 3.0;
        let win_aspect = w / h.max(1.0);
        let (tx0, ty0, tw, th) = if win_aspect > target_aspect {
            let draw_w = h * target_aspect;
            ((w - draw_w) * 0.5, 0.0, draw_w, h)
        } else {
            let draw_h = w / target_aspect;
            (0.0, (h - draw_h) * 0.5, w, draw_h)
        };
        if let Some(&bg) = self.atlases.hud_patches.get("TITLEPIC") {
            // Subtle dimmed full-bleed backdrop behind pillarbox bars.
            self.push_quad(0.0, 0.0, w, h, bg, [0.22, 0.14, 0.14, 1.0]);
            self.push_quad(tx0, ty0, tx0 + tw, ty0 + th, bg, [1.0, 1.0, 1.0, 1.0]);
        } else {
            self.push_quad(0.0, 0.0, w, h, white, [0.06, 0.02, 0.02, 1.0]);
        }

        // Virtual 320x200 layout mapped cleanly onto the 4:3 title area.
        let sx = tw / 320.0;
        let sy = th / 200.0;

        // Soft dark vignette band behind menu so items pop clearly.
        self.push_quad(
            tx0 + 48.0 * sx,
            ty0 + 68.0 * sy,
            tx0 + 272.0 * sx,
            ty0 + 174.0 * sy,
            white,
            [0.02, 0.015, 0.02, 0.58],
        );

        // Top logo (`M_DOOM`).
        if let Some(&logo) = self.atlases.hud_patches.get("M_DOOM") {
            let lw = logo.width as f32 * sx;
            let lh = logo.height as f32 * sy;
            let lx = tx0 + (tw - lw) * 0.5;
            let ly = ty0 + 16.0 * sy;
            self.push_quad(lx, ly, lx + lw, ly + lh, logo, [1.0, 1.0, 1.0, 1.0]);
        } else {
            self.draw_text("DOOM-RS", tx0 + 96.0 * sx, ty0 + 22.0 * sy, sy * 3.0, [1.0, 0.25, 0.2, 1.0]);
        }

        // Animated skull cursor patch.
        let skull_name = if (title.anim_tic / 8) % 2 == 0 {
            "M_SKULL1"
        } else {
            "M_SKULL2"
        };
        let skull_opt = self.atlases.hud_patches.get(skull_name).copied();

        if !title.in_skill_select {
            let items: [(&str, &str); 4] = [
                ("M_NGAME", "NEW GAME"),
                ("M_LOADG", "LOAD GAME"),
                ("M_OPTION", "RENDERER"),
                ("M_QUITG", "QUIT GAME"),
            ];
            let base_y = 84.0;
            let step_y = 20.0;
            let menu_x = tx0 + 102.0 * sx;

            for (i, &(lump, fallback)) in items.iter().enumerate() {
                let y = ty0 + (base_y + i as f32 * step_y) * sy;
                if let Some(&reg) = self.atlases.hud_patches.get(lump) {
                    self.push_quad(
                        menu_x,
                        y,
                        menu_x + reg.width as f32 * sx,
                        y + reg.height as f32 * sy,
                        reg,
                        [1.0; 4],
                    );
                } else {
                    self.draw_text(fallback, menu_x, y + 2.0 * sy, sy * 1.4, [1.0, 0.9, 0.85, 1.0]);
                }

                // Show active GPU mode next to Options item.
                if i == 2 && !title.renderer_label.is_empty() {
                    self.draw_text(
                        &title.renderer_label,
                        menu_x + 88.0 * sx,
                        y + 4.0 * sy,
                        sy * 0.85,
                        [0.55, 0.92, 1.0, 1.0],
                    );
                }

                if i == title.selected_index {
                    if let Some(skull) = skull_opt {
                        self.push_quad(
                            menu_x - 28.0 * sx,
                            y - 2.0 * sy,
                            menu_x - (28.0 - skull.width as f32) * sx,
                            y + (skull.height as f32 - 2.0) * sy,
                            skull,
                            [1.0; 4],
                        );
                    }
                }
            }
        } else {
            // Skill select submenu.
            if let Some(&hdr) = self.atlases.hud_patches.get("M_SKILL") {
                let hx = tx0 + (tw - hdr.width as f32 * sx) * 0.5;
                let hy = ty0 + 72.0 * sy;
                self.push_quad(hx, hy, hx + hdr.width as f32 * sx, hy + hdr.height as f32 * sy, hdr, [1.0; 4]);
            }
            let skills: [(&str, &str); 5] = [
                ("M_JKILL", "I AM TOO YOUNG TO DIE"),
                ("M_ROUGH", "HEY, NOT TOO ROUGH"),
                ("M_HURT", "HURT ME PLENTY"),
                ("M_ULTRA", "ULTRA-VIOLENCE"),
                ("M_NMARE", "NIGHTMARE!"),
            ];
            let base_y = 92.0;
            let step_y = 16.0;
            let menu_x = tx0 + 78.0 * sx;
            for (i, &(lump, fallback)) in skills.iter().enumerate() {
                let y = ty0 + (base_y + i as f32 * step_y) * sy;
                if let Some(&reg) = self.atlases.hud_patches.get(lump) {
                    self.push_quad(
                        menu_x,
                        y,
                        menu_x + reg.width as f32 * sx,
                        y + reg.height as f32 * sy,
                        reg,
                        [1.0; 4],
                    );
                } else {
                    self.draw_text(fallback, menu_x, y + 2.0 * sy, sy * 1.1, [1.0, 0.9, 0.85, 1.0]);
                }
                if i == title.selected_index {
                    if let Some(skull) = skull_opt {
                        self.push_quad(
                            menu_x - 26.0 * sx,
                            y - 2.0 * sy,
                            menu_x - (26.0 - skull.width as f32) * sx,
                            y + (skull.height as f32 - 2.0) * sy,
                            skull,
                            [1.0; 4],
                        );
                    }
                }
            }
        }

        // Bottom control hint bar.
        self.push_quad(0.0, h - 28.0, w, h, white, [0.02, 0.02, 0.03, 0.82]);
        let hint = "[UP/DOWN] SELECT   [ENTER/SPACE/A/X] CONFIRM   [F2] RENDERER   [ESC] BACK";
        self.draw_text(hint, (w * 0.5 - 325.0).max(16.0), h - 20.0, 1.25, [0.92, 0.92, 0.96, 1.0]);

        if let Some(ctrl_text) = &overlay.controller_summary {
            self.draw_text(ctrl_text, 18.0, 14.0, 1.1, [0.75, 0.90, 1.0, 1.0]);
        }
    }
}

fn create_mode_a_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    assets: &AssetBank,
) -> (wgpu::Texture, wgpu::Texture, wgpu::Texture) {
    let indexed_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mode_a_indexed"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let palette_tex = upload_rgba_tex(
        device,
        queue,
        "mode_a_playpal",
        256,
        1,
        &assets.playpal.rgba_table(0),
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let expanded_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mode_a_expanded"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    (indexed_tex, palette_tex, expanded_tex)
}

fn create_palette_bg(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    indexed_tex: &wgpu::Texture,
    palette_tex: &wgpu::Texture,
    expanded_tex: &wgpu::Texture,
    uniform_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("palette_bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&indexed_tex.create_view(&Default::default())),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&palette_tex.create_view(&Default::default())),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&expanded_tex.create_view(&Default::default())),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: uniform_buf.as_entire_binding(),
            },
        ],
    })
}

fn upload_rgba_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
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
    tex
}

fn create_depth_tex(device: &wgpu::Device, width: u32, height: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("world_depth"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}
