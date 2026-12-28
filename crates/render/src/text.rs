//! Clean-room Wallpaper Engine `Text` layer rasterizer and GPU quad renderer.
//!
//! Rasterizes UTF-8 text using pure-Rust `fontdue` into a pre-allocated R8 mask or RGBA8 GPU
//! texture and only re-rasterizes/uploads when the evaluated text string actually changes
//! (zero idle CPU/GPU cost for clocks and static labels). Dynamic `color`, `brightness`,
//! `alpha`, `origin`, `scale`, and `angles` updates are applied purely via the 80-byte
//! uniform buffer with zero texture re-uploads.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError, Weak};

use fontdue::layout::{
    CoordinateSystem, GlyphPosition, GlyphRasterConfig, HorizontalAlign, Layout, LayoutSettings,
    TextStyle, VerticalAlign, WrapStyle,
};
use fontdue::{Font, FontSettings};
use frame_scene::{DynamicValue, SceneObject, parse_vec2_str};
use serde_json::Value;
use wgpu::util::DeviceExt;

use crate::assets::SceneAssetSource;
use crate::context::GpuContext;
use crate::lazy_font::{FontSource, LazyFont};
use crate::texture::GpuTexture;

const TEXT_QUAD_WGSL: &str = r#"
struct TextUniforms {
    mvp: mat4x4<f32>,
    tint_alpha: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: TextUniforms;
@group(0) @binding(1)
var t_text: texture_2d<f32>;
@group(0) @binding(2)
var s_text: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.mvp * vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let sample_rgba = textureSample(t_text, s_text, in.uv);
    let out_rgb = sample_rgba.rgb * u.tint_alpha.rgb;
    let out_a = sample_rgba.a * u.tint_alpha.a;
    return vec4<f32>(out_rgb, out_a);
}

// Unadorned labels have constant white RGB, even in transparent texels. Filtering
// only their coverage gives exactly the same tint without storing three constants.
@fragment
fn fs_mask(in: VsOut) -> @location(0) vec4<f32> {
    let coverage = textureSample(t_text, s_text, in.uv).r;
    return vec4<f32>(u.tint_alpha.rgb, coverage * u.tint_alpha.a);
}
"#;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct TextVertex {
    pos: [f32; 3],
    uv: [f32; 2],
}

impl TextVertex {
    fn as_bytes(verts: &[Self]) -> &[u8] {
        // SAFETY: `TextVertex` is `#[repr(C)]` containing strictly `[f32; N]` fields
        // with no uninitialized padding bytes.
        unsafe {
            std::slice::from_raw_parts(verts.as_ptr().cast::<u8>(), std::mem::size_of_val(verts))
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct TextUniforms {
    mvp: [f32; 16],
    tint_alpha: [f32; 4],
}

impl TextUniforms {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `TextUniforms` is `#[repr(C)]` containing strictly `[f32; N]` fields
        // with no uninitialized padding bytes.
        unsafe {
            std::slice::from_raw_parts(
                (self as *const Self).cast::<u8>(),
                std::mem::size_of::<Self>(),
            )
        }
    }
}

/// Horizontal alignment mode for a Wallpaper Engine `Text` layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlignH {
    /// Left-aligned text.
    Left,
    /// Horizontally centered text.
    Center,
    /// Right-aligned text.
    Right,
}

/// Vertical alignment mode for a Wallpaper Engine `Text` layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlignV {
    /// Top-aligned text.
    Top,
    /// Vertically centered text.
    Center,
    /// Bottom-aligned text.
    Bottom,
}

/// Wallpaper Engine rasterizes `Text` layer `pointsize` at 300 DPI (`300 / 72 = 4.1667 px/pt`),
/// empirically verified against WE editor-authored `size` bounds on `8bitOperatorPlus8-Regular.ttf`
/// (`25 pt` -> `120 px`) and `RobotoMono-Regular.ttf` (`6 pt` -> `33 px`, `15 px/char`).
const WE_TEXT_PX_PER_PT: f32 = 300.0 / 72.0;

/// Glyph coverage after the gamma boost of [`rasterize_text`], one entry for each of
/// the 256 coverage values: a clock draws tens of thousands of glyph pixels every second.
static COVERAGE_GAMMA: LazyLock<[u8; 256]> =
    LazyLock::new(|| std::array::from_fn(|coverage| boosted_coverage(coverage as u8)));

fn boosted_coverage(coverage: u8) -> u8 {
    ((f32::from(coverage) / 255.0).powf(0.72) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// Configuration extracted from a `scene.json` `Text` object.
#[derive(Debug, Clone)]
pub struct TextLayerConfig {
    /// Initial UTF-8 text string.
    pub initial_text: String,
    /// Editor-authored initial text box width and height in scene pixels.
    pub box_size: [f32; 2],
    /// Optional texture bleed padding around the text quad (used by effects, never subtracted from text size).
    pub padding: f32,
    /// Font size in Wallpaper Engine points (converted to px via `pt * 300/72`).
    pub point_size: f32,
    /// Horizontal alignment.
    pub align_h: TextAlignH,
    /// Vertical alignment.
    pub align_v: TextAlignV,
    /// Whether to fill the background rectangle with `bg_color`.
    pub opaque_background: bool,
    /// Background RGB color (`0..1`).
    pub bg_color: [f32; 3],
    /// Optional wrap width (`limitwidth` + `maxwidth`).
    pub max_width: Option<f32>,
    /// Optional row clamp (`limitrows` + `maxrows`).
    pub max_rows: Option<usize>,
    /// Whether truncated rows append an ellipsis (`limituseellipsis`).
    pub use_ellipsis: bool,
}

struct TextGpuResources {
    tex_width: u32,
    tex_height: u32,
    gpu_texture: Arc<GpuTexture>,
    vertex_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// GPU text rasterizer and quad draw pipeline for one `Text` scene object.
pub struct TextQuadRenderer {
    font: RefCell<Arc<LazyFont>>,
    font_path: RefCell<Option<String>>,
    config: TextLayerConfig,
    label: String,
    fixed_size: bool,
    pipeline: Arc<TextPipeline>,
    uniform_buffer: wgpu::Buffer,
    last_uniforms: Cell<TextUniforms>,
    // Hidden labels only need metrics for scripts. The public constructors
    // materialize their texture before handing it out.
    initial_extent: (u32, u32),
    gpu_res: RefCell<Option<TextGpuResources>>,
    last_text: RefCell<Option<String>>,
    last_glyphs: Cell<Option<Box<[GlyphStamp]>>>,
    uploaded: Cell<bool>,
    last_tint: RefCell<Option<[u8; 3]>>,
    text_size: Cell<[f32; 2]>,
}

/// Lines a script can write in a text layer that does not limit them and has effects, whose
/// texture cannot grow later.
const LIVE_TEXT_ROWS: usize = 4;

/// Whether every effect of a text layer looks the same whatever the size of its texture: those that
/// only read the pixels around each one, or change its color.
fn effects_ignore_text_size(obj: &SceneObject) -> bool {
    const LOCAL_EFFECTS: [&str; 5] = ["blur", "outline", "chromatic", "color", "tint"];
    obj.effects.iter().all(|effect| {
        let name = effect.file.rsplit('/').nth(1).unwrap_or_default();
        LOCAL_EFFECTS.iter().any(|local| name.contains(local))
    })
}

struct TextPipeline {
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    mask: bool,
}

impl TextPipeline {
    fn new(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        mask: bool,
    ) -> Self {
        let sampler = gpu.device().create_sampler(&wgpu::SamplerDescriptor {
            label: Some("text-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let bgl = gpu
            .device()
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("text-bgl"),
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
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let shader = gpu
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("text-quad-shader"),
                source: wgpu::ShaderSource::Wgsl(TEXT_QUAD_WGSL.into()),
            });
        let pipeline_layout =
            gpu.device()
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("text-pipeline-layout"),
                    bind_group_layouts: &[Some(&bgl)],
                    immediate_size: 0,
                });
        let pipeline = gpu
            .device()
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("text-pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<TextVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x2,
                                offset: 12,
                                shader_location: 1,
                            },
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if mask { "fs_mask" } else { "fs_main" }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil,
                multisample: crate::scene_renderer::scene_samples(true),
                multiview_mask: None,
                cache: None,
            });

        Self {
            bgl,
            sampler,
            pipeline,
            mask,
        }
    }
}

/// Per-load cache: all text layers in a scene use the same device, target, depth and AA.
/// Do not keep pipelines or asset paths alive across scenes or device recreation.
pub(crate) struct SceneText<'a> {
    gpu: &'a GpuContext,
    target_format: wgpu::TextureFormat,
    depth_stencil: Option<wgpu::DepthStencilState>,
    assets: &'a SceneAssetSource,
    user_props: &'a BTreeMap<String, Value>,
    fonts: BTreeMap<Option<String>, Arc<LazyFont>>,
    rgba: Option<Arc<TextPipeline>>,
    coverage: Option<Arc<TextPipeline>>,
}

impl<'a> SceneText<'a> {
    pub(crate) fn new(
        gpu: &'a GpuContext,
        target_format: wgpu::TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        assets: &'a SceneAssetSource,
        user_props: &'a BTreeMap<String, Value>,
    ) -> Self {
        Self {
            gpu,
            target_format,
            depth_stencil,
            assets,
            user_props,
            fonts: BTreeMap::new(),
            rgba: None,
            coverage: None,
        }
    }

    pub(crate) fn layer(
        &mut self,
        obj: &SceneObject,
        initial_text: String,
        fixed_size: bool,
        tint_in_shader: bool,
    ) -> Result<TextQuadRenderer, String> {
        let gpu = self.gpu;
        let user_props = self.user_props;
        let font = if let Some(font) = self.fonts.get(&obj.font) {
            Arc::clone(font)
        } else {
            let font = shared_font(load_font_bytes(self.assets, obj.font.as_deref())?)?;
            self.fonts.insert(obj.font.clone(), Arc::clone(&font));
            font
        };

        let box_size = obj
            .size
            .as_deref()
            .and_then(parse_vec2_str)
            .unwrap_or([256.0, 64.0]);
        let padding = obj.padding_px().clamp(0.0, 256.0);
        let point_size = obj
            .pointsize
            .as_ref()
            .and_then(|d| d.resolve_value(user_props))
            .and_then(|v| {
                v.as_f64()
                    .map(|f| f as f32)
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f32>().ok()))
            })
            .filter(|size| !size.is_nan())
            .unwrap_or(24.0)
            .clamp(4.0, 512.0);

        let align_h = match obj
            .horizontalalign
            .as_deref()
            .unwrap_or("center")
            .to_ascii_lowercase()
            .as_str()
        {
            "left" => TextAlignH::Left,
            "right" => TextAlignH::Right,
            _ => TextAlignH::Center,
        };
        let align_v = match obj
            .verticalalign
            .as_deref()
            .unwrap_or("center")
            .to_ascii_lowercase()
            .as_str()
        {
            "top" => TextAlignV::Top,
            "bottom" => TextAlignV::Bottom,
            _ => TextAlignV::Center,
        };
        let opaque_background = obj.opaquebackground.unwrap_or(false);
        let bg_color = obj
            .backgroundcolor
            .as_ref()
            .and_then(|d| d.resolve_value(user_props))
            .and_then(|v| v.as_str().and_then(frame_scene::parse_vec3_str))
            .unwrap_or([0.0, 0.0, 0.0]);
        let bg_bright = obj
            .backgroundbrightness
            .as_ref()
            .and_then(|d| d.resolve_value(user_props))
            .and_then(|v| v.as_f64().map(|f| f as f32))
            .unwrap_or(1.0);
        let max_width = if obj.limitwidth == Some(true) {
            obj.maxwidth.filter(|w| *w > 0.0)
        } else {
            None
        };
        let max_rows = if obj.limitrows == Some(true) {
            obj.maxrows.map(|r| r.max(1) as usize)
        } else {
            None
        };
        let use_ellipsis = obj.limituseellipsis.unwrap_or(false);

        let config = TextLayerConfig {
            initial_text,
            box_size: [box_size[0].max(8.0), box_size[1].max(8.0)],
            padding,
            point_size,
            align_h,
            align_v,
            opaque_background,
            bg_color: [
                (bg_color[0] * bg_bright).clamp(0.0, 1.0),
                (bg_color[1] * bg_bright).clamp(0.0, 1.0),
                (bg_color[2] * bg_bright).clamp(0.0, 1.0),
            ],
            max_width,
            max_rows,
            use_ellipsis,
        };

        // Size the backing texture to the maximum dynamic layout area (respecting `maxwidth` and
        // `maxrows` so live SMTC song titles & artists never clip to placeholder `size`), while
        // keeping 1:1 scene-pixel texel density.
        let px_size = (config.point_size * WE_TEXT_PX_PER_PT).clamp(6.0, 1024.0);
        let line_h = font
            .for_text("")
            .horizontal_line_metrics(px_size)
            .map_or(px_size * 1.25, |m| m.new_line_size.max(px_size));
        let (target_w, target_h) = if fixed_size {
            // For effect-bearing Text layers, honor WE's authored box + bleed padding. When
            // `limitwidth` is false (`max_width.is_none()`), also expand to fit unwrapped runtime
            // text with headroom for wider day/month strings so scripts like `| T U E S D A Y |`
            // or `22 DEC 2026` never wrap onto colliding lines (#93).
            let mut tw = (config.box_size[0] + config.padding * 2.0).max(px_size * 2.0);
            let mut th = (config.box_size[1] + config.padding * 2.0).max(line_h + 8.0);
            if config.max_width.is_none() && !config.initial_text.is_empty() {
                let (meas_w, meas_h) = measure_unwrapped_text(
                    &font.for_text(&config.initial_text),
                    &config,
                    &config.initial_text,
                );
                tw = tw.max(meas_w * 1.35 + config.padding * 2.0 + 32.0);
                th = th.max(meas_h + config.padding * 2.0 + 16.0);
            }
            // The placeholder says little about live text. When the effects do not depend on the size,
            // leave room for it: the full width of a limited one, and the lines a script may write.
            if effects_ignore_text_size(obj) {
                if let Some(max) = config.max_width {
                    tw = tw.max(max + config.padding * 2.0);
                }
                if obj.text.as_ref().is_some_and(DynamicValue::has_script) {
                    let rows = config.max_rows.unwrap_or(LIVE_TEXT_ROWS) as f32;
                    th = th.max(line_h * rows + 8.0);
                }
            }
            (tw, th)
        } else {
            let tw = if let Some(mw) = config.max_width {
                mw.max(config.box_size[0])
            } else {
                (config.box_size[0] * 1.25).max(px_size * 2.0)
            };
            let th = if let Some(mr) = config.max_rows {
                (line_h * mr as f32 + 12.0).max(config.box_size[1])
            } else {
                config.box_size[1].max(line_h + 8.0)
            };
            (tw, th)
        };
        let drop = center_drop(&font.for_text(""), &config);
        let target_h = if drop > 0.0 {
            // Only a box tight around its lines grows, evenly, which leaves the text in place.
            target_h.max(line_h * config.max_rows.unwrap_or(1) as f32 + 2.0 * drop + 8.0)
        } else {
            target_h
        };
        let tex_width = (target_w.ceil() as u32).clamp(16, 4096);
        let tex_height = (target_h.ceil() as u32).clamp(16, 2048);

        let init_uniforms = TextUniforms {
            mvp: [
                1.0, 0.0, 0.0, 0.0, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0, //
                0.0, 0.0, 0.0, 1.0, //
            ],
            tint_alpha: [1.0, 1.0, 1.0, 1.0],
        };
        let uniform_buffer = gpu
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("text-ubo-{}", obj.name)),
                contents: init_uniforms.as_bytes(),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

        // Plain labels and the opacity pre-pass can reconstruct constant RGB. Direct
        // effect inputs and opaque backgrounds must retain all four channels.
        let mask = tint_in_shader && !config.opaque_background;
        let slot = if mask {
            &mut self.coverage
        } else {
            &mut self.rgba
        };
        let pipeline = Arc::clone(slot.get_or_insert_with(|| {
            Arc::new(TextPipeline::new(
                gpu,
                self.target_format,
                self.depth_stencil.clone(),
                mask,
            ))
        }));
        let renderer = TextQuadRenderer {
            font: RefCell::new(font),
            font_path: RefCell::new(obj.font.clone()),
            config,
            label: obj.name.clone(),
            fixed_size,
            uniform_buffer,
            last_uniforms: Cell::new(init_uniforms),
            pipeline,
            initial_extent: (tex_width, tex_height),
            gpu_res: RefCell::new(None),
            last_text: RefCell::new(None),
            last_glyphs: Cell::new(None),
            uploaded: Cell::new(false),
            last_tint: RefCell::new(None),
            text_size: Cell::new(box_size),
        };

        if tint_in_shader || fixed_size {
            // Compute bounds even for invisible layers, including the original
            // growth from a placeholder wider than the authored box.
            let initial = renderer.initial_text();
            let extent = renderer.measure_extent(initial, renderer.initial_extent);
            return Ok(TextQuadRenderer {
                initial_extent: extent,
                ..renderer
            });
        }
        renderer.sync_text_if_changed(gpu, renderer.initial_text());
        Ok(renderer)
    }
}

impl TextQuadRenderer {
    pub(crate) fn set_font(&self, assets: &crate::assets::FontAssets, path: &str) {
        if self.font_path.borrow().as_deref() == Some(path) {
            return;
        }
        let Some(font) = assets.read(path).and_then(|bytes| shared_font(bytes).ok()) else {
            tracing::warn!(%path, "Unable to load scripted font, retaining current face");
            return;
        };
        tracing::debug!(%path, layer=%self.label, "Using scripted font");
        self.font.replace(font);
        self.font_path.replace(Some(path.to_owned()));
        // Glyph ids are local to a face. Force a fresh layout and full upload
        // even when both the string and its tint are unchanged.
        self.last_text.take();
        self.last_glyphs.take();
    }

    /// Resolves the requested font from `.pkg` / scene dir / WE assets / Windows system fonts
    /// and prepares a pre-allocated `wgpu` text texture and render pipeline.
    pub fn new(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        assets: &SceneAssetSource,
        obj: &SceneObject,
        initial_text: String,
        user_props: &std::collections::BTreeMap<String, Value>,
    ) -> Result<Self, String> {
        SceneText::new(gpu, target_format, depth_stencil, assets, user_props).layer(
            obj,
            initial_text,
            false,
            false,
        )
    }

    /// Creates a `TextQuadRenderer` with a fixed-size `Arc<GpuTexture>` (never reallocated at
    /// runtime) so compiled multi-pass effect bind groups can sample live updated text in-place.
    #[allow(clippy::too_many_arguments)]
    pub fn new_for_effects(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        assets: &SceneAssetSource,
        obj: &SceneObject,
        initial_text: String,
        user_props: &std::collections::BTreeMap<String, Value>,
    ) -> Result<Self, String> {
        let renderer = SceneText::new(gpu, target_format, depth_stencil, assets, user_props)
            .layer(obj, initial_text, true, false)?;
        renderer.sync_text_if_changed(gpu, renderer.initial_text());
        Ok(renderer)
    }

    /// Returns the initial text string from `scene.json`.
    #[must_use]
    pub fn initial_text(&self) -> &str {
        &self.config.initial_text
    }

    /// A fixed-size first pass can be compiled before a hidden label is painted.
    /// Keep the exact shader metadata, but bind the real pixels before first use.
    pub(crate) fn binding_stub(&self, white: &GpuTexture) -> Arc<GpuTexture> {
        debug_assert!(self.fixed_size);
        Arc::new(GpuTexture {
            texture_size: self.initial_extent,
            image_size: self.initial_extent,
            natural_size: self.initial_extent,
            format: if self.pipeline.mask {
                wgpu::TextureFormat::R8Unorm
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            sampler: self.pipeline.sampler.clone(),
            ..white.clone()
        })
    }

    /// Returns a shared handle to the backing `GpuTexture` (stable when created with `new_for_effects`).
    #[must_use]
    pub fn gpu_texture(&self) -> Arc<GpuTexture> {
        Arc::clone(
            &self
                .gpu_res
                .borrow()
                .as_ref()
                .expect("eager text texture")
                .gpu_texture,
        )
    }

    /// Returns the aligned local-space quad bounds `(x0, x1, y0, y1)` matching this layer's alignment.
    #[must_use]
    pub fn quad_bounds(&self) -> (f32, f32, f32, f32) {
        let (width, height) = self.extent();
        self.aligned_bounds(width as f32, height as f32)
    }

    fn extent(&self) -> (u32, u32) {
        self.gpu_res
            .borrow()
            .as_ref()
            .map_or(self.initial_extent, |res| (res.tex_width, res.tex_height))
    }

    /// Unbounded labels grow to avoid wrapping wide dynamic text. Never shrink
    /// or resize an effect input, whose texture is already bound to its passes.
    fn measure_extent(&self, text: &str, extent: (u32, u32)) -> (u32, u32) {
        if self.config.max_width.is_some() {
            return extent;
        }
        let (w, h) = measure_unwrapped_text(&self.font.borrow().for_text(text), &self.config, text);
        self.text_size.set([w, h]);
        if self.fixed_size || text.is_empty() {
            return extent;
        }
        (
            extent.0.max((w.ceil() as u32 + 16).clamp(16, 4096)),
            extent.1.max(
                ((h + 2.0 * center_drop(&self.font.borrow().for_text(text), &self.config)).ceil()
                    as u32
                    + 12)
                    .clamp(16, 2048),
            ),
        )
    }

    #[cfg(test)]
    pub(crate) fn allocated(&self) -> bool {
        self.gpu_res.borrow().is_some()
    }

    /// Like [`Self::quad_bounds`], without the empty room around the text.
    #[must_use]
    pub fn text_bounds(&self) -> (f32, f32, f32, f32) {
        let [width, height] = self.text_size.get();
        let (x0, x1, y0, y1) = self.aligned_bounds(width, height);
        let drop = center_drop(&self.font.borrow().for_text(""), &self.config);
        (x0, x1, y0 - drop, y1 - drop)
    }

    fn aligned_bounds(&self, qw: f32, qh: f32) -> (f32, f32, f32, f32) {
        let (x0, x1) = match self.config.align_h {
            TextAlignH::Left => (0.0, qw),
            TextAlignH::Right => (-qw, 0.0),
            TextAlignH::Center => (-qw * 0.5, qw * 0.5),
        };
        let (y0, y1) = match self.config.align_v {
            TextAlignV::Bottom => (0.0, qh),
            TextAlignV::Top => (-qh, 0.0),
            TextAlignV::Center => (-qh * 0.5, qh * 0.5),
        };
        (x0, x1, y0, y1)
    }

    /// Size of the text that it shows now, which can be smaller than its quad.
    #[must_use]
    pub const fn text_size(&self) -> [f32; 2] {
        self.text_size.get()
    }

    /// Re-rasterizes glyphs and uploads the GPU texture ONLY when `text` differs from the
    /// previously uploaded string. Returns `true` if there is visible content to draw.
    pub fn sync_text_if_changed(&self, gpu: &GpuContext, text: &str) -> bool {
        self.sync_text_tinted_if_changed(gpu, text, [1.0, 1.0, 1.0])
    }

    /// Re-rasterizes glyphs tinted by `tint_rgb` (`color * brightness`) and uploads the GPU
    /// texture ONLY when either `text` or the quantized RGB tint changed. Used by effect-bearing
    /// Text layers whose downstream effect shaders sample `g_Texture0` directly without a `g_Color`
    /// uniform (#93).
    pub fn sync_text_tinted_if_changed(
        &self,
        gpu: &GpuContext,
        text: &str,
        tint_rgb: [f32; 3],
    ) -> bool {
        let is_empty = text.is_empty() && !self.config.opaque_background;
        // A coverage-only texture does not change when just the tint animates.
        let q_tint = if self.pipeline.mask {
            [255; 3]
        } else {
            [
                (tint_rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (tint_rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (tint_rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            ]
        };
        let changed = self.last_text.borrow().as_deref() != Some(text)
            || *self.last_tint.borrow() != Some(q_tint);
        if !changed {
            return !is_empty;
        }

        let old_extent = self.extent();
        let (width, height) = if self.last_text.borrow().as_deref() != Some(text) {
            self.measure_extent(text, old_extent)
        } else {
            old_extent
        };
        {
            let mut slot = self.gpu_res.borrow_mut();
            if old_extent != (width, height) {
                *slot = None;
            }
            let res = slot.get_or_insert_with(|| {
                build_text_gpu_resources(
                    gpu,
                    &self.label,
                    &self.config,
                    width,
                    height,
                    &self.pipeline,
                    &self.uniform_buffer,
                )
            });

            let font = self.font.borrow().for_text(text);
            let run = GlyphRun::new(&font, &self.config, text, width, height);
            // Newly allocated textures and changes to the RGB of transparent
            // padding require a full upload. Never retain a full CPU bitmap.
            let previous = self.last_glyphs.take().filter(|_| {
                old_extent == (width, height) && *self.last_tint.borrow() == Some(q_tint)
            });
            let stamps = self
                .last_text
                .borrow()
                .is_some()
                .then(|| run.stamps())
                .flatten();
            let rect = match (previous, &stamps) {
                (Some(old), Some(new)) => changed_area(&old, new, width, height),
                _ => Some(TextRect::full(width, height)),
            };
            self.last_glyphs.set(stamps);
            if let Some(rect) = rect {
                let stride = rect.width * if self.pipeline.mask { 1 } else { 4 };
                let mut buf = vec![0; (stride * rect.height) as usize];
                if self.pipeline.mask {
                    run.paint::<true>(&self.config, rect, q_tint, &mut buf);
                } else {
                    run.paint::<false>(&self.config, rect, q_tint, &mut buf);
                }
                gpu.queue().write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &res.gpu_texture.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: rect.x,
                            y: rect.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &buf,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: Some(rect.height),
                    },
                    wgpu::Extent3d {
                        width: rect.width,
                        height: rect.height,
                        depth_or_array_layers: 1,
                    },
                );
                self.uploaded.set(true);
            }
        }
        *self.last_text.borrow_mut() = Some(text.to_string());
        *self.last_tint.borrow_mut() = Some(q_tint);
        !is_empty
    }

    /// For opacity and direct blend passes: reproduce the old CPU UNORM conversion, including
    /// ties (GPU round can round to even). Tint-only changes need no new glyphs.
    pub(crate) fn coverage_color(&self, color: [f32; 3], brightness: f32) -> Option<[f32; 3]> {
        self.pipeline
            .mask
            .then(|| color.map(|c| ((c * brightness).clamp(0.0, 1.0) * 255.0).round() / 255.0))
    }

    /// A text effect may reuse its private target only until the next upload.
    pub(crate) fn take_upload(&self) -> bool {
        self.uploaded.take()
    }

    /// Uploads text uniforms (`mvp`, `tint * brightness`, `alpha`) into the GPU UBO.
    pub fn upload_uniforms(
        &self,
        gpu: &GpuContext,
        mvp: [f32; 16],
        color_rgb: [f32; 3],
        brightness: f32,
        alpha: f32,
    ) {
        let uniforms = TextUniforms {
            mvp,
            tint_alpha: [
                color_rgb[0] * brightness,
                color_rgb[1] * brightness,
                color_rgb[2] * brightness,
                alpha.clamp(0.0, 1.0),
            ],
        };
        if self.last_uniforms.get().as_bytes() != uniforms.as_bytes() {
            gpu.queue()
                .write_buffer(&self.uniform_buffer, 0, uniforms.as_bytes());
            self.last_uniforms.set(uniforms);
        }
    }

    /// Records the text quad draw call into an active render pass (after [`Self::upload_uniforms`]).
    pub fn record_draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let slot = self.gpu_res.borrow();
        let res = slot.as_ref().expect("text must be synced before drawing");
        pass.set_pipeline(&self.pipeline.pipeline);
        pass.set_bind_group(0, &res.bind_group, &[]);
        pass.set_vertex_buffer(0, res.vertex_buffer.slice(..));
        pass.draw(0..6, 0..1);
    }

    /// Updates uniforms (`mvp`, `tint * brightness`, `alpha`) and records one draw call into `pass`.
    pub fn draw<'a>(
        &'a self,
        gpu: &GpuContext,
        pass: &mut wgpu::RenderPass<'a>,
        mvp: [f32; 16],
        color_rgb: [f32; 3],
        brightness: f32,
        alpha: f32,
    ) {
        self.upload_uniforms(gpu, mvp, color_rgb, brightness, alpha);
        self.record_draw(pass);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_text_gpu_resources(
    gpu: &GpuContext,
    name: &str,
    config: &TextLayerConfig,
    tex_width: u32,
    tex_height: u32,
    pipeline: &TextPipeline,
    uniform_buffer: &wgpu::Buffer,
) -> TextGpuResources {
    let format = if pipeline.mask {
        wgpu::TextureFormat::R8Unorm
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("text-tex-{name}")),
        size: wgpu::Extent3d {
            width: tex_width,
            height: tex_height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let tex_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let gpu_texture = Arc::new(GpuTexture {
        texture,
        view: tex_view,
        sampler: pipeline.sampler.clone(),
        texture_size: (tex_width, tex_height),
        image_size: (tex_width, tex_height),
        natural_size: (tex_width, tex_height),
        shader_size: None,
        flags: 0,
        uv_scale: [1.0, 1.0],
        is_bc_compressed: false,
        format,
        we_format_id: 0,
    });

    let qw = tex_width as f32;
    let qh = tex_height as f32;
    let (x0, x1) = match config.align_h {
        TextAlignH::Left => (0.0, qw),
        TextAlignH::Right => (-qw, 0.0),
        TextAlignH::Center => (-qw * 0.5, qw * 0.5),
    };
    let (y0, y1) = match config.align_v {
        TextAlignV::Bottom => (0.0, qh),
        TextAlignV::Top => (-qh, 0.0),
        TextAlignV::Center => (-qh * 0.5, qh * 0.5),
    };
    let verts = [
        TextVertex {
            pos: [x0, y0, 0.0],
            uv: [0.0, 1.0],
        },
        TextVertex {
            pos: [x1, y0, 0.0],
            uv: [1.0, 1.0],
        },
        TextVertex {
            pos: [x1, y1, 0.0],
            uv: [1.0, 0.0],
        },
        TextVertex {
            pos: [x0, y0, 0.0],
            uv: [0.0, 1.0],
        },
        TextVertex {
            pos: [x1, y1, 0.0],
            uv: [1.0, 0.0],
        },
        TextVertex {
            pos: [x0, y1, 0.0],
            uv: [0.0, 0.0],
        },
    ];
    let vertex_buffer = gpu
        .device()
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("text-vb-{name}")),
            contents: TextVertex::as_bytes(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
    let bind_group = gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(&format!("text-bg-{name}")),
        layout: &pipeline.bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&gpu_texture.view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
            },
        ],
    });
    TextGpuResources {
        tex_width,
        tex_height,
        gpu_texture,
        vertex_buffer,
        bind_group,
    }
}

/// Loads a font once however many text layers use it.
fn shared_font(bytes: Vec<u8>) -> Result<Arc<LazyFont>, String> {
    static FONTS: Mutex<Vec<(usize, u64, Weak<LazyFont>)>> = Mutex::new(Vec::new());
    let mut hasher = std::hash::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let key = (bytes.len(), hasher.finish());
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    fonts.retain(|(_, _, font)| font.strong_count() > 0);
    if let Some(font) = fonts
        .iter()
        .filter(|(len, hash, _)| (*len, *hash) == key)
        .find_map(|(_, _, font)| font.upgrade())
    {
        return Ok(font);
    }
    let font = Arc::new(LazyFont::new(
        FontSource::Bytes(bytes.into()),
        FontSettings::default(),
    )?);
    fonts.push((key.0, key.1, Arc::downgrade(&font)));
    Ok(font)
}

/// Code points that change how neighbours look but never draw anything themselves, such as the
/// variation selector in "\u{263E}\u{FE0E}". A font without them would draw an empty box.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{E0100}'..='\u{E01EF}'
    )
}

/// `text` without the code points that are never drawn.
fn drawable(text: &str) -> Cow<'_, str> {
    if text.contains(is_invisible) {
        Cow::Owned(text.chars().filter(|&c| !is_invisible(c)).collect())
    } else {
        Cow::Borrowed(text)
    }
}

/// The system fallback fonts `text` needs, only for printable characters `primary` lacks: CJK
/// first, then Korean, which the Chinese and Japanese fonts do not have, then symbols such as the
/// moon signs.
pub(crate) fn fallbacks_for(primary: &Font, text: &str) -> Vec<Arc<Font>> {
    // The wide space of Japanese titles is one of the characters a Latin font lacks.
    let mut missing: Vec<char> = text
        .chars()
        .filter(|&c| !c.is_control() && primary.lookup_glyph_index(c) == 0)
        .collect();
    let mut fonts = Vec::new();
    for (index, fallback) in [
        cjk_fallback_font,
        korean_fallback_font,
        general_fallback_font,
        symbol_fallback_font,
    ]
    .into_iter()
    .enumerate()
    {
        if missing.is_empty() {
            break;
        }
        if cfg!(target_os = "linux") && index < 2 && !missing.iter().any(|&c| matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x323AF))
        {
            continue;
        }
        let Some(font) = fallback().map(|fallback| fallback.for_text(text)) else {
            continue;
        };
        let before = missing.len();
        missing.retain(|&c| font.lookup_glyph_index(c) == 0);
        if missing.len() < before {
            fonts.push(font);
        }
    }
    fonts
}

fn korean_fallback_font() -> Option<&'static LazyFont> {
    static FALLBACK: OnceLock<Option<LazyFont>> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            #[cfg(not(target_os = "linux"))]
            let path = system_font_path(&[r"C:\Windows\Fonts\malgun.ttf"])?;
            #[cfg(target_os = "linux")]
            let path = system_font_path(&["NotoSansKR-Regular.otf"])?;
            let settings = FontSettings {
                collection_index: 0,
                scale: 96.0,
                ..FontSettings::default()
            };
            LazyFont::new(FontSource::File(path), settings).ok()
        })
        .as_ref()
}

// A symbols-only font is not a fallback for missing Cyrillic, Greek or Latin.
fn general_fallback_font() -> Option<&'static LazyFont> {
    static FALLBACK: OnceLock<Option<LazyFont>> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            let path = system_font_path(&[
                "DejaVuSans.ttf",
                "NotoSans-Regular.ttf",
                "LiberationSans-Regular.ttf",
                r"C:\Windows\Fonts\segoeui.ttf",
            ])?;
            LazyFont::new(FontSource::File(path), FontSettings::default()).ok()
        })
        .as_ref()
}

fn symbol_fallback_font() -> Option<&'static LazyFont> {
    static FALLBACK: OnceLock<Option<LazyFont>> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            #[cfg(not(target_os = "linux"))]
            let path = system_font_path(&[r"C:\Windows\Fonts\seguisym.ttf"])?;
            #[cfg(target_os = "linux")]
            let path = system_font_path(&["NotoSansSymbols2-Regular.ttf", "DejaVuSans.ttf"])?;
            let settings = FontSettings {
                collection_index: 0,
                scale: 96.0,
                ..FontSettings::default()
            };
            LazyFont::new(FontSource::File(path), settings).ok()
        })
        .as_ref()
}

fn cjk_fallback_font() -> Option<&'static LazyFont> {
    static FALLBACK: OnceLock<Option<LazyFont>> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            #[cfg(not(target_os = "linux"))]
            let path = system_font_path(&[
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\msyh.ttf",
                r"C:\Windows\Fonts\simhei.ttf",
                r"C:\Windows\Fonts\meiryo.ttc",
                r"C:\Windows\Fonts\malgun.ttf",
                r"C:\Windows\Fonts\YuGothR.ttc",
                r"C:\Windows\Fonts\segoeui.ttf",
            ])?;
            #[cfg(target_os = "linux")]
            let path = system_font_path(&[
                "NotoSansCJK-Regular.ttc",
                "NotoSansSC-Regular.otf",
                "wqy-zenhei.ttc",
                "DejaVuSans.ttf",
            ])?;
            let settings = FontSettings {
                collection_index: 0,
                scale: 96.0,
                ..FontSettings::default()
            };
            LazyFont::new(FontSource::File(path), settings).ok()
        })
        .as_ref()
}

/// Appends `text` to `layout`, taking each printable character from the first font that has it:
/// the primary font `fonts[0]`, then the system fallbacks (#93).
pub(crate) fn append_text_with_fallback(
    layout: &mut Layout,
    fonts: &[&Font],
    text: &str,
    px_size: f32,
) {
    if fonts.len() < 2 {
        layout.append(fonts, &TextStyle::new(text, px_size, 0));
        return;
    }
    let mut run_start = 0usize;
    let mut run_font_idx = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        let plain = ch.is_control() || (ch.is_whitespace() && fonts[0].lookup_glyph_index(ch) != 0);
        let want_idx = if plain {
            0
        } else {
            fonts
                .iter()
                .position(|font| font.lookup_glyph_index(ch) != 0)
                .unwrap_or(0)
        };
        if byte_idx > run_start && want_idx != run_font_idx {
            layout.append(
                fonts,
                &TextStyle::new(&text[run_start..byte_idx], px_size, run_font_idx),
            );
            run_start = byte_idx;
        }
        run_font_idx = want_idx;
    }
    if run_start < text.len() {
        layout.append(
            fonts,
            &TextStyle::new(&text[run_start..], px_size, run_font_idx),
        );
    }
}

/// How far below the middle of its line box vertically centered text stands. Wallpaper Engine
/// centres what is above the baseline, putting the baseline half an ascender under the middle,
/// where a line box would also count the descender and the line gap. Top and bottom aligned text
/// is placed by the line box in both.
fn center_drop(font: &Font, cfg: &TextLayerConfig) -> f32 {
    if !matches!(cfg.align_v, TextAlignV::Center) {
        return 0.0;
    }
    let px_size = (cfg.point_size * WE_TEXT_PX_PER_PT).clamp(6.0, 1024.0);
    font.horizontal_line_metrics(px_size).map_or(0.0, |line| {
        ((line.new_line_size - line.ascent) * 0.5).max(0.0)
    })
}

fn measure_unwrapped_text(font: &Font, cfg: &TextLayerConfig, text: &str) -> (f32, f32) {
    let px_size = (cfg.point_size * WE_TEXT_PX_PER_PT).clamp(6.0, 1024.0);
    let settings = LayoutSettings {
        x: 0.0,
        y: 0.0,
        max_width: None,
        max_height: None,
        horizontal_align: HorizontalAlign::Left,
        vertical_align: VerticalAlign::Top,
        line_height: 1.0,
        wrap_style: WrapStyle::Word,
        wrap_hard_breaks: true,
    };
    let text = &*drawable(text);
    let fallbacks = fallbacks_for(font, text);
    let fonts_storage: Vec<&Font> = std::iter::once(font)
        .chain(fallbacks.iter().map(|fallback| &**fallback))
        .collect();
    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    layout.reset(&settings);
    append_text_with_fallback(&mut layout, &fonts_storage, text, px_size);
    let mut max_x = 0.0f32;
    let mut max_y = layout.height();
    for g in layout.glyphs() {
        // Wrapping counts a glyph's whole advance, which ends right of what it draws. In large text
        // that space is wider than any fixed margin, and the last word moved to a second line.
        let metrics = fonts_storage[g.font_index].metrics_indexed(g.key.glyph_index, g.key.px);
        let advance_end = g.x - metrics.xmin as f32 + metrics.advance_width;
        max_x = max_x.max(g.x + g.width as f32).max(advance_end);
        max_y = max_y.max(g.y + g.height as f32);
    }
    (max_x, max_y)
}

/// Rasterizes UTF-8 `text` into a pre-sized `Rgba8Unorm` buffer (`width * height * 4`).
pub fn rasterize_text_rgba(
    font: &Font,
    cfg: &TextLayerConfig,
    text: &str,
    width: u32,
    height: u32,
    out_rgba: &mut [u8],
) {
    rasterize_text::<false>(font, cfg, text, width, height, [255, 255, 255], out_rgba);
}

fn rasterize_text<const MASK: bool>(
    font: &Font,
    cfg: &TextLayerConfig,
    text: &str,
    width: u32,
    height: u32,
    glyph_rgb: [u8; 3],
    out_rgba: &mut [u8],
) {
    GlyphRun::new(font, cfg, text, width, height).paint::<MASK>(
        cfg,
        TextRect::full(width, height),
        glyph_rgb,
        out_rgba,
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl TextRect {
    fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
}

/// Compare what was actually laid out, not the byte range edited in the
/// string. Even a single digit can move the whole line or change wrapping.
#[derive(PartialEq, Eq)]
struct GlyphStamp {
    key: GlyphRasterConfig,
    bounds: [i32; 4],
}

impl From<&GlyphPosition> for GlyphStamp {
    fn from(glyph: &GlyphPosition) -> Self {
        let x = glyph.x.round() as i32;
        let y = glyph.y.round() as i32;
        Self {
            key: glyph.key,
            bounds: [
                x,
                y,
                x.saturating_add(glyph.width as i32),
                y.saturating_add(glyph.height as i32),
            ],
        }
    }
}

fn changed_area(
    old: &[GlyphStamp],
    new: &[GlyphStamp],
    width: u32,
    height: u32,
) -> Option<TextRect> {
    let (mut left, mut top, mut right, mut bottom) = (width as i32, height as i32, 0, 0);
    for i in 0..old.len().max(new.len()) {
        if old.get(i) == new.get(i) {
            continue;
        }
        for glyph in old.get(i).into_iter().chain(new.get(i)) {
            let [x, y, r, b] = glyph.bounds;
            left = left.min(x.max(0));
            top = top.min(y.max(0));
            right = right.max(r.min(width as i32));
            bottom = bottom.max(b.min(height as i32));
        }
    }
    (left < right && top < bottom).then(|| TextRect {
        x: left as u32,
        y: top as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}

struct GlyphRun<'a> {
    primary: &'a Font,
    fallbacks: Vec<Arc<Font>>,
    layout: Layout,
}

impl<'a> GlyphRun<'a> {
    fn new(font: &'a Font, cfg: &TextLayerConfig, text: &str, width: u32, height: u32) -> Self {
        // Wallpaper Engine rasterizes `pointsize` at 300 DPI (`pt * 300/72`).
        let px_size = (cfg.point_size * WE_TEXT_PX_PER_PT).clamp(6.0, 1024.0);
        let layout_w = cfg.max_width.unwrap_or(width as f32).min(width as f32);
        let layout_x = match cfg.align_h {
            TextAlignH::Left => 0.0,
            TextAlignH::Right => (width as f32 - layout_w).max(0.0),
            TextAlignH::Center => ((width as f32 - layout_w) * 0.5).max(0.0),
        };

        let horizontal_align = match cfg.align_h {
            TextAlignH::Left => HorizontalAlign::Left,
            TextAlignH::Center => HorizontalAlign::Center,
            TextAlignH::Right => HorizontalAlign::Right,
        };
        let vertical_align = match cfg.align_v {
            TextAlignV::Top => VerticalAlign::Top,
            TextAlignV::Center => VerticalAlign::Middle,
            TextAlignV::Bottom => VerticalAlign::Bottom,
        };

        let settings = LayoutSettings {
            x: layout_x,
            y: center_drop(font, cfg),
            max_width: Some(layout_w.max(8.0)),
            max_height: Some(height as f32),
            horizontal_align,
            vertical_align,
            line_height: 1.0,
            wrap_style: WrapStyle::Word,
            wrap_hard_breaks: true,
        };

        let text = &*drawable(text);
        let fallbacks = fallbacks_for(font, text);
        let fonts: Vec<&Font> = std::iter::once(font)
            .chain(fallbacks.iter().map(|fallback| &**fallback))
            .collect();
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&settings);
        append_text_with_fallback(&mut layout, &fonts, text, px_size);

        // Enforce `limitrows` / `maxrows` and optional ellipsis on wrapped visual lines.
        if let Some(max_r) = cfg.max_rows
            && let Some(lines) = layout.lines()
            && lines.len() > max_r
        {
            // fontdue's glyph_end is inclusive. For an ellipsized final line WE
            // fits individual letters, including part of the next word, after
            // reserving the actual advance of the dots in the selected face.
            let line = &lines[max_r - 1];
            let glyphs = layout.glyphs();
            let mut end = (line.glyph_end + 1).min(glyphs.len());
            let mut suffix = "";
            if cfg.use_ellipsis {
                let mut room = layout_w;
                if let Some(face) = fonts.iter().find(|f| f.lookup_glyph_index('…') != 0) {
                    let width = face.metrics('…', px_size).advance_width.ceil();
                    if width <= room {
                        suffix = "…";
                        room -= width;
                    }
                } else if let Some(face) = fonts.iter().find(|f| f.lookup_glyph_index('.') != 0) {
                    let advance = face.metrics('.', px_size).advance_width.ceil().max(1.0);
                    let dots = (room / advance).min(3.0) as usize;
                    suffix = &"..."[..dots];
                    room -= advance * dots as f32;
                }
                end = line.glyph_start;
                for glyph in &glyphs[end..] {
                    if matches!(glyph.parent, '\n' | '\r') {
                        break;
                    }
                    room -= fonts[glyph.font_index]
                        .metrics(glyph.parent, px_size)
                        .advance_width
                        .ceil();
                    if room < 0.0 {
                        break;
                    }
                    end += 1;
                }
            }
            let mut trimmed: String = glyphs[..end].iter().map(|g| g.parent).collect();
            trimmed.truncate(trimmed.trim_end().len());
            trimmed.push_str(suffix);
            layout.reset(&settings);
            append_text_with_fallback(&mut layout, &fonts, &trimmed, px_size);
        }

        Self {
            primary: font,
            fallbacks,
            layout,
        }
    }

    fn stamps(&self) -> Option<Box<[GlyphStamp]>> {
        // Only short, changing labels. Don't keep arbitrarily large script output.
        let glyphs = self.layout.glyphs();
        (glyphs.len() <= 256).then(|| {
            glyphs
                .iter()
                .filter(|g| g.width > 0 && g.height > 0)
                .map(GlyphStamp::from)
                .collect()
        })
    }

    fn paint<const MASK: bool>(
        &self,
        cfg: &TextLayerConfig,
        rect: TextRect,
        glyph_rgb: [u8; 3],
        out_rgba: &mut [u8],
    ) {
        let TextRect { width, height, .. } = rect;
        let w = width as usize;
        let h = height as usize;
        debug_assert_eq!(out_rgba.len(), w * h * if MASK { 1 } else { 4 });

        if MASK {
            debug_assert!(!cfg.opaque_background);
            debug_assert_eq!(glyph_rgb, [255; 3]);
            out_rgba.fill(0);
        } else if cfg.opaque_background {
            let r = (cfg.bg_color[0] * 255.0).round().clamp(0.0, 255.0) as u8;
            let g = (cfg.bg_color[1] * 255.0).round().clamp(0.0, 255.0) as u8;
            let b = (cfg.bg_color[2] * 255.0).round().clamp(0.0, 255.0) as u8;
            for px in out_rgba.as_chunks_mut::<4>().0 {
                px[0] = r;
                px[1] = g;
                px[2] = b;
                px[3] = 255;
            }
        } else {
            // Clear, but already in the colour of the glyphs: an effect that blurs the text mixes
            // neighbouring pixels, and black ones would give the letters a dark edge.
            for px in out_rgba.as_chunks_mut::<4>().0 {
                *px = [glyph_rgb[0], glyph_rgb[1], glyph_rgb[2], 0];
            }
        }

        let coverage_gamma = &*COVERAGE_GAMMA;
        for glyph in self.layout.glyphs() {
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }
            // Redraw all intersecting glyphs, including unchanged ones which
            // overlap a changed glyph (kerning, combining marks, italic text).
            let gx = (glyph.x.round() as i32).saturating_sub(rect.x as i32);
            let gy = (glyph.y.round() as i32).saturating_sub(rect.y as i32);
            if gx >= w as i32
                || gy >= h as i32
                || gx <= -(glyph.width as i32)
                || gy <= -(glyph.height as i32)
            {
                continue;
            }
            let raster_font = if glyph.font_index == 0 {
                self.primary
            } else {
                &self.fallbacks[glyph.font_index - 1]
            };
            let (metrics, bitmap) =
                raster_font.rasterize_indexed(glyph.key.glyph_index, glyph.key.px);

            for row in 0..metrics.height {
                let py = gy + row as i32;
                if py < 0 || py >= h as i32 {
                    continue;
                }
                for col in 0..metrics.width {
                    let px = gx + col as i32;
                    if px < 0 || px >= w as i32 {
                        continue;
                    }
                    let cov = bitmap[row * metrics.width + col];
                    if cov == 0 {
                        continue;
                    }
                    // Apply DirectWrite-style gamma boost so thin light-on-dark glyphs (`RobotoMono`)
                    // retain full stroke weight through post-processing / ACES tonemapping.
                    let cov_gamma = coverage_gamma[usize::from(cov)];
                    let pixel = py as usize * w + px as usize;
                    if MASK {
                        out_rgba[pixel] = out_rgba[pixel].max(cov_gamma);
                        continue;
                    }
                    let dst_idx = pixel * 4;
                    if cfg.opaque_background {
                        let a = f32::from(cov_gamma) / 255.0;
                        let inv = 1.0 - a;
                        out_rgba[dst_idx] = (f32::from(glyph_rgb[0]) * a
                            + f32::from(out_rgba[dst_idx]) * inv)
                            as u8;
                        out_rgba[dst_idx + 1] = (f32::from(glyph_rgb[1]) * a
                            + f32::from(out_rgba[dst_idx + 1]) * inv)
                            as u8;
                        out_rgba[dst_idx + 2] = (f32::from(glyph_rgb[2]) * a
                            + f32::from(out_rgba[dst_idx + 2]) * inv)
                            as u8;
                        out_rgba[dst_idx + 3] = 255;
                    } else {
                        out_rgba[dst_idx] = glyph_rgb[0];
                        out_rgba[dst_idx + 1] = glyph_rgb[1];
                        out_rgba[dst_idx + 2] = glyph_rgb[2];
                        out_rgba[dst_idx + 3] = out_rgba[dst_idx + 3].max(cov_gamma);
                    }
                }
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn load_system_font_candidates(candidates: &[&str]) -> Option<Vec<u8>> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(bytes);
        }
    }
    None
}

/// The file in the Windows font folder for `name`. Scenes name an installed font as
/// `systemfont_consolas`, after the family and not after its file; other names are file names.
#[cfg(not(target_os = "linux"))]
fn windows_font_file(name: &str) -> String {
    let Some(family) = name.strip_prefix("systemfont_") else {
        return name.to_string();
    };
    let file = match family {
        "comicsansms" => "comic.ttf",
        "consolas" => "consola.ttf",
        "couriernew" => "cour.ttf",
        "cambria" => "cambria.ttc",
        "sansserif" => "micross.ttf",
        "timesnewroman" => "times.ttf",
        "trebuchetms" => "trebuc.ttf",
        other => return format!("{other}.ttf"),
    };
    file.to_string()
}

#[cfg(not(target_os = "linux"))]
fn load_font_bytes(assets: &SceneAssetSource, font_path: Option<&str>) -> Result<Vec<u8>, String> {
    if let Some(rel) = font_path {
        if let Some(bytes) = assets.read_bytes(rel) {
            return Ok(bytes);
        }
        if let Some(file_name) = Path::new(rel).file_name().and_then(|name| name.to_str()) {
            let file_name = windows_font_file(file_name);
            let win_candidate = Path::new(r"C:\Windows\Fonts").join(file_name);
            if let Ok(bytes) = std::fs::read(&win_candidate) {
                return Ok(bytes);
            }
        }
    }
    if let Some(bytes) = load_system_font_candidates(&[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ]) {
        return Ok(bytes);
    }
    Err(format!(
        "could not locate requested font `{}` or Windows system fallback font",
        font_path.unwrap_or("<default>")
    ))
}

#[cfg(not(target_os = "linux"))]
fn system_font_path(candidates: &[&str]) -> Option<PathBuf> {
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

/// Where Arch, Debian/Ubuntu and Fedora keep the fallback fonts; avoids a fontconfig dependency.
#[cfg(target_os = "linux")]
const LINUX_FONT_DIRS: [&str; 14] = [
    "/usr/share/fonts/TTF",
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/truetype/liberation2",
    "/usr/share/fonts/Adwaita",
    "/usr/share/fonts/noto",
    "/usr/share/fonts/dejavu-sans-fonts",
    "/usr/share/fonts/liberation-sans-fonts",
    "/usr/share/fonts/google-noto",
    "/usr/share/fonts/noto-cjk",
    "/usr/share/fonts/opentype/noto",
    "/usr/share/fonts/google-noto-cjk",
    "/usr/share/fonts/google-noto-sans-cjk-fonts",
    "/usr/share/fonts/wenquanyi/wqy-zenhei",
    "/usr/share/fonts/truetype/wqy",
];

#[cfg(target_os = "linux")]
fn system_font_path(candidates: &[&str]) -> Option<PathBuf> {
    candidates.iter().find_map(|name| {
        LINUX_FONT_DIRS
            .iter()
            .map(|dir| Path::new(dir).join(name))
            .find(|path| path.is_file())
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn load_system_font_candidates(candidates: &[&str]) -> Option<Vec<u8>> {
    let font_dirs = LINUX_FONT_DIRS.map(Path::new);
    candidates
        .iter()
        .find_map(|name| read_system_font(&font_dirs, name))
}

#[cfg(target_os = "linux")]
fn load_font_bytes(assets: &SceneAssetSource, font_path: Option<&str>) -> Result<Vec<u8>, String> {
    if let Some(rel) = font_path
        && let Some(bytes) = assets.read_bytes(rel)
    {
        return Ok(bytes);
    }

    let font_dirs = LINUX_FONT_DIRS.map(Path::new);
    if let Some(bytes) = font_path.and_then(|p| read_system_font(&font_dirs, p)) {
        return Ok(bytes);
    }
    if let Some(bytes) = load_system_font_candidates(&[
        "DejaVuSans.ttf",
        "LiberationSans-Regular.ttf",
        "AdwaitaSans-Regular.ttf",
        "NotoSans-Regular.ttf",
    ]) {
        return Ok(bytes);
    }
    Err(format!(
        "could not locate requested font `{}` or Linux system fallback font (install ttf-dejavu)",
        font_path.unwrap_or("<default>")
    ))
}

#[cfg(target_os = "linux")]
fn read_system_font(dirs: &[&Path], font_ref: &str) -> Option<Vec<u8>> {
    // Font references in scene files may contain Windows path separators.
    let file_name = font_ref.rsplit(['/', '\\']).next()?;
    dirs.iter()
        .find_map(|dir| std::fs::read(dir.join(file_name)).ok())
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn cjk_collection_loads_real_glyphs_on_demand() {
    let Some(path) = system_font_path(&["NotoSansCJK-Regular.ttc"]) else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let face = ttf_parser::Face::parse(&bytes, 0).unwrap();
    let font = cjk_fallback_font().unwrap();
    let initial = font.for_text("生");
    let both = font.for_text("死");
    for (face_font, c) in [(&initial, '生'), (&both, '生'), (&both, '死')] {
        assert_eq!(
            face_font.lookup_glyph_index(c),
            face.glyph_index(c).unwrap().0
        );
        assert!(face_font.rasterize(c, 32.0).1.iter().any(|v| *v != 0));
    }
    assert_ne!(both.rasterize('生', 32.0), both.rasterize('死', 32.0));
    assert!(Arc::ptr_eq(&both, &font.for_text("生死")));
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn system_font_lookup_accepts_windows_style_virtual_path() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("frustless_kde_fonts_{unique}"));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("Custom Font.ttf"), b"requested").unwrap();
    let bytes = read_system_font(&[&dir], r"fonts\Custom Font.ttf");
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(bytes, Some(b"requested".to_vec()));
}

#[cfg(all(test, windows))]
#[test]
fn cjk_date_text_rasterizes_glyphs_via_system_fallback_even_with_latin_primary_font() {
    let Some(latin_bytes) = load_system_font_candidates(&[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ]) else {
        return;
    };
    let font = Font::from_bytes(latin_bytes, FontSettings::default()).expect("latin font");
    // Only assert CJK fallback pixels when a CJK system font is installed on the host.
    if cjk_fallback_font().is_none() {
        return;
    }
    let cfg = TextLayerConfig {
        initial_text: String::new(),
        box_size: [512.0, 128.0],
        padding: 0.0,
        point_size: 16.0,
        align_h: TextAlignH::Left,
        align_v: TextAlignV::Top,
        max_width: None,
        max_rows: None,
        use_ellipsis: false,
        opaque_background: false,
        bg_color: [0.0; 3],
    };
    let mut rgba = vec![0u8; 512 * 128 * 4];
    rasterize_text_rgba(&font, &cfg, "2026年12月22日 星期二", 512, 128, &mut rgba);
    let non_zero_alpha = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 20)
        .count();
    assert!(
        non_zero_alpha > 200,
        "expected CJK fallback glyphs to paint visible pixels, got {non_zero_alpha}"
    );
}

#[cfg(all(test, windows))]
#[test]
fn a_moon_sign_with_a_variation_selector_draws_one_glyph() {
    assert_eq!(drawable("\u{263E}\u{FE0E}"), "\u{263E}");
    let Some(bytes) = load_system_font_candidates(&[r"C:\Windows\Fonts\arial.ttf"]) else {
        return;
    };
    let font = Font::from_bytes(bytes, FontSettings::default()).expect("latin font");
    if symbol_fallback_font().is_none() {
        return;
    }
    let fallbacks = fallbacks_for(&font, "\u{263E}");
    assert!(
        fallbacks
            .iter()
            .any(|f| f.lookup_glyph_index('\u{263E}') != 0)
    );
}

#[cfg(all(test, any(windows, target_os = "linux")))]
#[test]
fn ellipsis_reserves_the_selected_glyph_and_fits_part_of_a_word() {
    let Some(bytes) =
        load_system_font_candidates(&[r"C:\Windows\Fonts\arial.ttf", "DejaVuSans.ttf"])
    else {
        return;
    };
    let font = Font::from_bytes(bytes, FontSettings::default()).unwrap();
    let size = 8.0 * WE_TEXT_PX_PER_PT;
    let width: f32 = "Title mi…"
        .chars()
        .map(|ch| font.metrics(ch, size).advance_width.ceil())
        .sum();
    let mut cfg = TextLayerConfig {
        initial_text: String::new(),
        box_size: [width, 88.0],
        padding: 0.0,
        point_size: 8.0,
        align_h: TextAlignH::Left,
        align_v: TextAlignV::Top,
        max_width: Some(width),
        max_rows: Some(1),
        use_ellipsis: true,
        opaque_background: false,
        bg_color: [0.0; 3],
    };
    let show = |cfg: &TextLayerConfig, text| {
        GlyphRun::new(&font, cfg, text, 512, 88)
            .layout
            .glyphs()
            .iter()
            .map(|g| g.parent)
            .collect::<String>()
    };
    assert_eq!(show(&cfg, "Title midnight"), "Title mi…");
    assert_eq!(show(&cfg, "Title"), "Title");
    cfg.use_ellipsis = false;
    assert_eq!(show(&cfg, "Title midnight"), "Title");
}

#[cfg(all(test, any(windows, target_os = "linux")))]
#[test]
fn partial_label_uploads_match_full_rasterization() {
    let Some(bytes) =
        load_system_font_candidates(&[r"C:\Windows\Fonts\arial.ttf", "DejaVuSans.ttf"])
    else {
        return;
    };
    let font = Font::from_bytes(bytes, FontSettings::default()).expect("latin font");
    const W: u32 = 320;
    const H: u32 = 88;
    for (mask, opaque) in [(true, false), (false, true), (false, false)] {
        let mut cfg = TextLayerConfig {
            initial_text: String::new(),
            box_size: [W as f32, H as f32],
            padding: 0.0,
            point_size: 8.0,
            align_h: TextAlignH::Left,
            align_v: TextAlignV::Top,
            max_width: Some(255.0),
            max_rows: Some(2),
            use_ellipsis: true,
            opaque_background: opaque,
            bg_color: [0.1, 0.55, 0.2],
        };
        let stride = if mask { 1 } else { 4 };
        let color = if mask { [255; 3] } else { [120, 250, 0] };
        let mut canvas = vec![0xff; W as usize * H as usize * stride];
        let mut reference = canvas.clone();
        let mut previous = None;
        for align in [TextAlignH::Left, TextAlignH::Center, TextAlignH::Right] {
            cfg.align_h = align;
            for text in [
                "12:34:51",
                "12:34:52",
                "12:34:52",
                "12:34",
                "12:34\n00:03",
                "fif\u{301}",
                "fil\u{301}",
                "a long caption with words that wrap onto the next line",
                "",
                "  ",
                "A",
            ] {
                let run = GlyphRun::new(&font, &cfg, text, W, H);
                let next = run.stamps().unwrap();
                let rect = match previous.replace(next) {
                    Some(old) => changed_area(&old, previous.as_ref().unwrap(), W, H),
                    None => Some(TextRect::full(W, H)),
                };
                if text == "12:34:52" {
                    assert!(rect.is_none_or(|r| r.width * r.height < W * H / 2));
                }
                let render = if mask {
                    GlyphRun::paint::<true>
                } else {
                    GlyphRun::paint::<false>
                };
                render(&run, &cfg, TextRect::full(W, H), color, &mut reference);
                if let Some(rect) = rect {
                    let row_len = rect.width as usize * stride;
                    let mut buf = vec![0; row_len * rect.height as usize];
                    render(&run, &cfg, rect, color, &mut buf);
                    for (dy, row) in buf.chunks_exact(row_len).enumerate() {
                        let start =
                            ((rect.y as usize + dy) * W as usize + rect.x as usize) * stride;
                        canvas[start..start + row_len].copy_from_slice(row);
                    }
                }
                assert!(
                    canvas == reference,
                    "{text:?} mask={mask} opaque={opaque} {rect:?}"
                );
            }
        }
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
#[test]
fn transparent_mask_matches_rgba_coverage() {
    let Some(bytes) =
        load_system_font_candidates(&[r"C:\Windows\Fonts\arial.ttf", "DejaVuSans.ttf"])
    else {
        return;
    };
    let font = Font::from_bytes(bytes, FontSettings::default()).expect("latin font");
    let cfg = TextLayerConfig {
        initial_text: String::new(),
        box_size: [128.0, 64.0],
        padding: 0.0,
        point_size: 8.0,
        align_h: TextAlignH::Left,
        align_v: TextAlignV::Top,
        max_width: None,
        max_rows: None,
        use_ellipsis: false,
        opaque_background: false,
        bg_color: [0.0; 3],
    };
    let mut rgba = vec![0u8; 128 * 64 * 4];
    rasterize_text_rgba(&font, &cfg, "A", 128, 64, &mut rgba);
    let pixels = rgba.as_chunks::<4>().0;
    assert!(pixels.iter().any(|px| px[3] > 200), "the letter is drawn");
    assert!(pixels.iter().all(|px| px[..3] == [255, 255, 255]));
    let mut mask = vec![0xff; 128 * 64];
    for label in ["A", "Text 20:45", "", "fij ZA"] {
        rasterize_text_rgba(&font, &cfg, label, 128, 64, &mut rgba);
        rasterize_text::<true>(&font, &cfg, label, 128, 64, [255; 3], &mut mask);
        assert!(
            mask.iter()
                .copied()
                .eq(rgba.as_chunks::<4>().0.iter().map(|px| px[3]))
        );
    }
}

#[cfg(all(test, windows))]
#[test]
fn large_text_as_wide_as_it_measures_stays_on_one_line() {
    let Some(bytes) = load_system_font_candidates(&[r"C:\Windows\Fonts\arial.ttf"]) else {
        return;
    };
    let font = Font::from_bytes(bytes, FontSettings::default()).expect("latin font");
    let cfg = TextLayerConfig {
        initial_text: String::new(),
        box_size: [64.0, 64.0],
        padding: 0.0,
        point_size: 136.0,
        align_h: TextAlignH::Center,
        align_v: TextAlignV::Center,
        max_width: None,
        max_rows: None,
        use_ellipsis: false,
        opaque_background: false,
        bg_color: [0.0; 3],
    };
    let (width, height) = measure_unwrapped_text(&font, &cfg, "26 DEC 2026");
    // As wide as the measure says: a second line would not fit and would leave the middle empty.
    let (width, height) = (width.ceil() as u32 + 1, height.ceil() as u32 + 1);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    rasterize_text_rgba(&font, &cfg, "26 DEC 2026", width, height, &mut rgba);
    let drawn_in_columns = |from: u32, to: u32| {
        (0..height).any(|y| (from..to).any(|x| rgba[((y * width + x) * 4 + 3) as usize] > 200))
    };
    // On one line the text reaches both sides; wrapped, its lines are centred and shorter.
    assert!(
        drawn_in_columns(0, width / 16),
        "the first digit is at the left"
    );
    assert!(
        drawn_in_columns(width - width / 16, width),
        "the last digit is at the right"
    );
}
