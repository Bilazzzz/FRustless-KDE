//! GPU texture upload for Wallpaper Engine `.tex` files with zero-CPU-decompression
//! hardware BC1/BC2/BC3 VRAM upload when `wgpu::Features::TEXTURE_COMPRESSION_BC` is available.

use frame_pkg::{TEX_FLAG_CLAMP_UVS, TEX_FLAG_NO_INTERPOLATION, TexFile, TexFormat};

use crate::context::GpuContext;
use crate::error::{RenderError, Result};

/// GPU-resident texture + sampler pair with WE padding UV scaling metadata.
#[derive(Clone)]
pub struct GpuTexture {
    /// Underlying `wgpu::Texture` (kept alive for `view`).
    pub texture: wgpu::Texture,
    /// Default 2D texture view.
    pub view: wgpu::TextureView,
    /// Sampler configured according to `.tex` flags (nearest/linear, clamp/repeat).
    pub sampler: wgpu::Sampler,
    /// Uploaded GPU texture dimensions `(width, height)`.
    pub texture_size: (u32, u32),
    /// Visible logical image dimensions `(image_width, image_height)`.
    pub image_size: (u32, u32),
    /// Size before any reduction, for layers that take their size from the texture.
    pub natural_size: (u32, u32),
    /// Size that shaders take it to have, if it is not the uploaded one.
    pub shader_size: Option<(u32, u32)>,
    /// `.tex` header flags. Bits 20 to 23 tell which channels of a packed mask were painted.
    pub flags: u32,
    /// UV scale factor `[image_width / texture_width, image_height / texture_height]`
    /// to crop away WE's power-of-two texture padding in shaders (`g_Texture0Resolution`).
    pub uv_scale: [f32; 2],
    /// True if uploaded directly as hardware BC1/BC2/BC3 blocks (zero CPU decompression).
    pub is_bc_compressed: bool,
    /// Active `wgpu::TextureFormat`.
    pub format: wgpu::TextureFormat,
    /// Wallpaper Engine `TEXI` format ID (`0=Rgba8888`, `4=Dxt5`, `6=Dxt3`, `7=Dxt1`, `8=Rg88`, `9=R8`).
    pub we_format_id: u32,
}

impl GpuTexture {
    /// Creates a 1×1 solid RGBA8 fallback texture (e.g. white or transparent black).
    #[must_use]
    pub fn solid_rgba(gpu: &GpuContext, rgba: [u8; 4], label: &str) -> Self {
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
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
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = create_sampler(gpu.device(), 0, label);
        Self {
            texture,
            view,
            sampler,
            texture_size: (1, 1),
            image_size: (1, 1),
            natural_size: (1, 1),
            shader_size: None,
            flags: 0,
            uv_scale: [1.0, 1.0],
            is_bc_compressed: false,
            format: wgpu::TextureFormat::Rgba8Unorm,
            we_format_id: 0,
        }
    }

    /// Creates a procedural soft radial Gaussian glow RGBA8 texture (white RGB, smooth radial alpha
    /// fading cleanly to 0 at edges) used as the missing-texture fallback for particle systems so
    /// stock-WE-dependent particles never degenerate into harsh solid squares when WE `assets/`
    /// is unavailable.
    #[must_use]
    pub fn soft_radial_glow(gpu: &GpuContext, size: u32, label: &str) -> Self {
        let dim = size.clamp(16, 256);
        let mut rgba = vec![0u8; (dim as usize) * (dim as usize) * 4];
        let half = (dim as f32) * 0.5;
        let edge_exp = (-4.5_f32).exp();
        let norm = 1.0 / (1.0 - edge_exp);
        for y in 0..dim {
            let dy = (y as f32 + 0.5 - half) / half;
            for x in 0..dim {
                let dx = (x as f32 + 0.5 - half) / half;
                let r2 = dx * dx + dy * dy;
                let alpha = if r2 >= 1.0 {
                    0.0
                } else {
                    (((-4.5_f32 * r2).exp() - edge_exp) * norm).clamp(0.0, 1.0)
                };
                let idx = ((y * dim + x) as usize) * 4;
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = (alpha * 255.0).round() as u8;
            }
        }
        Self::from_rgba_pixels(gpu, dim, dim, &rgba, TEX_FLAG_CLAMP_UVS, label)
    }

    /// Creates an uncompressed `Rgba8Unorm` GPU texture from tightly packed RGBA8 pixels
    /// (used for dynamic video-backed `.tex` frames updated via `queue.write_texture`).
    #[must_use]
    pub fn from_rgba_pixels(
        gpu: &GpuContext,
        width: u32,
        height: u32,
        rgba: &[u8],
        flags_raw: u32,
        label: &str,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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
        let expected = (w as usize) * (h as usize) * 4;
        if rgba.len() >= expected {
            gpu.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba[..expected],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = create_sampler(gpu.device(), flags_raw, label);
        Self {
            texture,
            view,
            sampler,
            texture_size: (w, h),
            image_size: (w, h),
            natural_size: (w, h),
            shader_size: None,
            flags: flags_raw,
            uv_scale: [1.0, 1.0],
            is_bc_compressed: false,
            format: wgpu::TextureFormat::Rgba8Unorm,
            we_format_id: 0,
        }
    }

    /// Imported still image from a scene property. Check dimensions before decoding;
    /// compressed length alone is not a bound on the size of an RGBA texture.
    pub(crate) fn from_property_image(
        gpu: &GpuContext,
        bytes: &[u8],
        cap: Option<u32>,
    ) -> Option<Self> {
        const MAX_BYTES: u64 = 512 * 1024 * 1024;
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(MAX_BYTES);
        reader.limits(limits);
        use image::ImageDecoder;
        let mut decoder = reader.into_decoder().ok()?;
        let (w, h) = decoder.dimensions();
        if w == 0
            || h == 0
            || u64::from(w) * u64::from(h) > MAX_BYTES / 4
            || decoder.total_bytes() > MAX_BYTES
        {
            return None;
        }
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(orientation);
        let natural_size = (image.width(), image.height());
        let limit = gpu.device().limits().max_texture_dimension_2d;
        let max = cap.unwrap_or(limit).min(limit);
        let (width, height) = reduced_size(natural_size.0, natural_size.1, Some(max));
        if natural_size != (width, height) {
            image = image.resize_exact(width, height, image::imageops::FilterType::CatmullRom);
        }
        let mut texture = Self::from_rgba_mipmapped(
            gpu,
            width,
            height,
            image.into_rgba8().into_raw(),
            TEX_FLAG_CLAMP_UVS,
            "scene-property",
        );
        texture.natural_size = natural_size;
        Some(texture)
    }

    /// Like [`Self::from_rgba_pixels`], with mipmaps, for images shown much smaller than they are.
    #[must_use]
    pub fn from_rgba_mipmapped(
        gpu: &GpuContext,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        flags_raw: u32,
        label: &str,
    ) -> Self {
        let Some(image) = image::RgbaImage::from_raw(width, height, rgba) else {
            return Self::solid_rgba(gpu, [0, 0, 0, 0], label);
        };
        let mut images = vec![image];
        while let Some(last) = images.last()
            && last.width().max(last.height()) > 1
        {
            let (w, h) = ((last.width() / 2).max(1), (last.height() / 2).max(1));
            images.push(image::imageops::thumbnail(last, w, h));
        }
        let levels: Vec<(u32, u32, &[u8], u32, u32)> = images
            .iter()
            .map(|i| {
                let (w, h) = i.dimensions();
                (w, h, i.as_raw().as_slice(), w * 4, h)
            })
            .collect();
        upload_raw_2d_mips(
            gpu,
            label,
            wgpu::TextureFormat::Rgba8Unorm,
            (width, height),
            (width, height),
            &levels,
            flags_raw,
            false,
            0,
        )
    }

    /// Creates an uncompressed `Rgba8Unorm` GPU texture usable as both a sampled texture and a
    /// render-pass target (for GPU `NV12 -> RGBA8` conversion of embedded MP4 `.tex` videos),
    /// reduced to `max_dim` on its longest side.
    #[must_use]
    pub fn video_target(
        gpu: &GpuContext,
        width: u32,
        height: u32,
        flags_raw: u32,
        label: &str,
        max_dim: Option<u32>,
    ) -> Self {
        let natural_size = (width.max(1), height.max(1));
        let (w, h) = reduced_size(natural_size.0, natural_size.1, max_dim);
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = create_sampler(gpu.device(), flags_raw, label);
        Self {
            texture,
            view,
            sampler,
            texture_size: (w, h),
            image_size: (w, h),
            natural_size,
            shader_size: None,
            flags: flags_raw,
            uv_scale: [1.0, 1.0],
            is_bc_compressed: false,
            format: wgpu::TextureFormat::Rgba8Unorm,
            we_format_id: 0,
        }
    }

    /// Uploads a parsed `.tex` file directly into GPU VRAM without downscaling.
    pub fn from_tex_file(gpu: &GpuContext, tex: &TexFile, label: &str) -> Result<Self> {
        Self::from_tex_file_capped(gpu, tex, label, None)
    }

    /// Uploads a parsed `.tex` file into GPU VRAM, optionally downscaling oversized
    /// uncompressed non-spritesheet textures to `max_uncompressed_dim` (e.g., monitor
    /// width/height) to slash VRAM and DX12 staging memory on 4K backgrounds displayed
    /// on 1080p monitors. Hardware-compressed BC1/BC2/BC3 textures are uploaded zero-copy.
    pub fn from_tex_file_capped(
        gpu: &GpuContext,
        tex: &TexFile,
        label: &str,
        max_uncompressed_dim: Option<u32>,
    ) -> Result<Self> {
        Self::from_tex_image_capped(gpu, tex, 0, label, max_uncompressed_dim)
    }

    /// Uploads a specific atlas image page (`image_index`, e.g. multi-page `TEXS` spritesheets)
    /// from a parsed `.tex` file directly into GPU VRAM with zero-copy BC1/BC2/BC3 upload.
    pub fn from_tex_image_capped(
        gpu: &GpuContext,
        tex: &TexFile,
        image_index: usize,
        label: &str,
        max_uncompressed_dim: Option<u32>,
    ) -> Result<Self> {
        if tex.is_video_mp4 {
            return Err(RenderError::TextureUpload(format!(
                "`{label}` is an embedded MP4 video texture (not yet supported as a static GPU texture)"
            )));
        }
        let img = tex
            .images
            .get(image_index)
            .or_else(|| tex.images.first())
            .ok_or_else(|| RenderError::TextureUpload(format!("`{label}` has no images")))?;
        let mip = img
            .mipmaps
            .first()
            .ok_or_else(|| RenderError::TextureUpload(format!("`{label}` has no mipmaps")))?;

        let raw_gpu = tex.free_image_format < 0;
        let no_pixels = || RenderError::TextureUpload(format!("`{label}` has no pixels"));
        if raw_gpu && (mip.width == 0 || mip.height == 0) {
            return Err(no_pixels());
        }
        let bc_ok = gpu.supports_bc_compression();
        let mip_w = mip.width.max(1);
        let mip_h = mip.height.max(1);
        let img_w = tex.header.image_width.clamp(1, mip_w);
        let img_h = tex.header.image_height.clamp(1, mip_h);
        // The GPU API ends the process when a larger texture is created.
        let limit = gpu.device().limits().max_texture_dimension_2d;
        let check_size = |w: u32, h: u32| {
            if w.max(h) > limit {
                return Err(RenderError::TextureUpload(format!(
                    "`{label}` is {w}x{h}, larger than the GPU limit of {limit}"
                )));
            }
            Ok(())
        };
        if raw_gpu {
            check_size(mip_w, mip_h)?;
        }
        // Levels down to 1x1; more than that also ends the process.
        let max_levels = (32 - mip_w.max(mip_h).leading_zeros()) as usize;

        // Attempt zero-copy direct BC1/BC2/BC3 upload first for maximum VRAM efficiency.
        if raw_gpu
            && bc_ok
            && mip_w.is_multiple_of(4)
            && mip_h.is_multiple_of(4)
            && let Some((wgpu_fmt, block_bytes)) = match tex.header.format {
                TexFormat::Dxt1 => Some((wgpu::TextureFormat::Bc1RgbaUnorm, 8u32)),
                TexFormat::Dxt3 => Some((wgpu::TextureFormat::Bc2RgbaUnorm, 16u32)),
                TexFormat::Dxt5 => Some((wgpu::TextureFormat::Bc3RgbaUnorm, 16u32)),
                _ => None,
            }
        {
            let blocks_x = mip_w / 4;
            let blocks_y = mip_h / 4;
            let bytes_per_row = blocks_x * block_bytes;
            let expected = (bytes_per_row as usize) * (blocks_y as usize);
            if mip.data.len() >= expected {
                let we_fmt_id = match tex.header.format {
                    TexFormat::Dxt1 => 7,
                    TexFormat::Dxt3 => 6,
                    TexFormat::Dxt5 => 4,
                    _ => 0,
                };
                let mut levels: Vec<(u32, u32, &[u8], u32, u32)> = Vec::new();
                for (lvl, m) in img.mipmaps.iter().take(max_levels).enumerate() {
                    let exp_w = (mip_w >> lvl).max(1);
                    let exp_h = (mip_h >> lvl).max(1);
                    let mw = m.width.max(1);
                    let mh = m.height.max(1);
                    if mw != exp_w
                        || mh != exp_h
                        || mw < 4
                        || mh < 4
                        || !mw.is_multiple_of(4)
                        || !mh.is_multiple_of(4)
                    {
                        break;
                    }
                    let bx = mw / 4;
                    let by = mh / 4;
                    let bpr = bx * block_bytes;
                    let need = (bpr as usize) * (by as usize);
                    if m.data.len() < need {
                        break;
                    }
                    levels.push((mw, mh, &m.data[..need], bpr, by));
                }
                if !levels.is_empty() {
                    return Ok(upload_raw_2d_mips(
                        gpu,
                        label,
                        wgpu_fmt,
                        (mip_w, mip_h),
                        (img_w, img_h),
                        &levels,
                        tex.header.flags_raw,
                        true,
                        we_fmt_id,
                    ));
                }
            }
        }

        // Direct uncompressed GPU formats (`Rgba8888`, `Rg88`, `R8`).
        if raw_gpu
            && let Some((wgpu_fmt, bpp, we_fmt_id)) = match tex.header.format {
                TexFormat::Rgba8888 => Some((wgpu::TextureFormat::Rgba8Unorm, 4u32, 0u32)),
                TexFormat::Rg88 => Some((wgpu::TextureFormat::Rg8Unorm, 2u32, 8u32)),
                TexFormat::R8 => Some((wgpu::TextureFormat::R8Unorm, 1u32, 9u32)),
                _ => None,
            }
        {
            let bytes_per_row = mip_w * bpp;
            let expected = (bytes_per_row as usize) * (mip_h as usize);
            if mip.data.len() >= expected {
                let mut levels: Vec<(u32, u32, &[u8], u32, u32)> = Vec::new();
                for (lvl, m) in img.mipmaps.iter().take(max_levels).enumerate() {
                    let exp_w = (mip_w >> lvl).max(1);
                    let exp_h = (mip_h >> lvl).max(1);
                    let mw = m.width.max(1);
                    let mh = m.height.max(1);
                    if mw != exp_w || mh != exp_h {
                        break;
                    }
                    let bpr = mw * bpp;
                    let need = (bpr as usize) * (mh as usize);
                    if m.data.len() < need {
                        break;
                    }
                    levels.push((mw, mh, &m.data[..need], bpr, mh));
                }
                if !levels.is_empty() {
                    return Ok(upload_raw_2d_mips(
                        gpu,
                        label,
                        wgpu_fmt,
                        (mip_w, mip_h),
                        (img_w, img_h),
                        &levels,
                        tex.header.flags_raw,
                        false,
                        we_fmt_id,
                    ));
                }
            }
        }

        // Fallback: decode embedded PNG/JPEG/GIF/WebP or CPU-decompress BC -> RGBA8.
        let actual_idx = if image_index < tex.images.len() {
            image_index
        } else {
            0
        };
        let decoded = tex
            .decode_image_to_rgba(actual_idx)
            .map_err(|e| RenderError::TextureUpload(format!("decode `{label}`: {e}")))?;
        let (orig_w, orig_h) = (decoded.width, decoded.height);
        let expected = (orig_w as usize)
            .saturating_mul(orig_h as usize)
            .saturating_mul(4);
        if expected == 0 || decoded.pixels.len() < expected {
            return Err(no_pixels());
        }
        if let Some(max_dim) = max_uncompressed_dim
            && tex.spritesheet.is_none()
            && orig_w.max(orig_h) > max_dim
        {
            let img =
                image::RgbaImage::from_raw(orig_w, orig_h, decoded.pixels).ok_or_else(no_pixels)?;
            let scale = max_dim as f32 / orig_w.max(orig_h) as f32;
            let new_w = ((orig_w as f32 * scale).round() as u32).max(1);
            let new_h = ((orig_h as f32 * scale).round() as u32).max(1);
            check_size(new_w, new_h)?;
            let resized = image::imageops::resize(
                &img,
                new_w,
                new_h,
                image::imageops::FilterType::CatmullRom,
            );
            let mut gpu_tex = upload_raw_2d(
                gpu,
                label,
                wgpu::TextureFormat::Rgba8Unorm,
                (new_w, new_h),
                (new_w, new_h),
                resized.as_raw(),
                new_w * 4,
                new_h,
                tex.header.flags_raw,
                false,
                0,
            );
            gpu_tex.natural_size = (orig_w, orig_h);
            return Ok(gpu_tex);
        }
        check_size(orig_w, orig_h)?;
        Ok(upload_raw_2d(
            gpu,
            label,
            wgpu::TextureFormat::Rgba8Unorm,
            (orig_w, orig_h),
            (orig_w, orig_h),
            &decoded.pixels,
            orig_w * 4,
            orig_h,
            tex.header.flags_raw,
            false,
            0,
        ))
    }

    /// A render target that repeats past its edges, such as the tile of the `glitter` effect.
    #[must_use]
    pub fn tile_target(
        gpu: &GpuContext,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        label: &str,
    ) -> Self {
        Self {
            sampler: create_sampler(gpu.device(), 0, label),
            ..Self::render_target(gpu, width, height, format, label)
        }
    }

    /// Allocates an off-screen 2D GPU render target usable both as a color attachment
    /// and as a sampled texture in subsequent effect passes (`ClampToEdge` + `Linear`).
    #[must_use]
    pub fn render_target(
        gpu: &GpuContext,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        label: &str,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = create_sampler(gpu.device(), TEX_FLAG_CLAMP_UVS, label);
        Self {
            texture,
            view,
            sampler,
            texture_size: (w, h),
            image_size: (w, h),
            natural_size: (w, h),
            shader_size: None,
            flags: 0,
            uv_scale: [1.0, 1.0],
            is_bc_compressed: false,
            format,
            we_format_id: 0,
        }
    }

    /// Returns WE's `g_TextureNResolution` vec4:
    /// `(texture_width, texture_height, image_width, image_height)`.
    #[must_use]
    pub const fn we_resolution_vec4(&self) -> [f32; 4] {
        let (texture, image) = match self.shader_size {
            Some(size) => (size, size),
            None => (self.texture_size, self.image_size),
        };
        [
            texture.0 as f32,
            texture.1 as f32,
            image.0 as f32,
            image.1 as f32,
        ]
    }

    /// Returns WE's `g_TextureNTexel` vec4:
    /// `(1.0 / texture_width, 1.0 / texture_height, texture_width, texture_height)`.
    #[must_use]
    pub fn we_texel_vec4(&self) -> [f32; 4] {
        let (w, h) = self.shader_size.unwrap_or(self.texture_size);
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        [1.0 / w, 1.0 / h, w, h]
    }
}

#[allow(clippy::too_many_arguments)]
fn upload_raw_2d(
    gpu: &GpuContext,
    label: &str,
    format: wgpu::TextureFormat,
    texture_size: (u32, u32),
    image_size: (u32, u32),
    data: &[u8],
    bytes_per_row: u32,
    rows_per_image: u32,
    tex_flags: u32,
    is_bc_compressed: bool,
    we_format_id: u32,
) -> GpuTexture {
    let single = [(
        texture_size.0,
        texture_size.1,
        data,
        bytes_per_row,
        rows_per_image,
    )];
    upload_raw_2d_mips(
        gpu,
        label,
        format,
        texture_size,
        image_size,
        &single,
        tex_flags,
        is_bc_compressed,
        we_format_id,
    )
}

/// Width, height, texels, bytes per row and rows per image of one upload.
type RawMip<'a> = (u32, u32, &'a [u8], u32, u32);

/// An immutable RGBA asset may contain only one or two independent channels.
/// A sampled view can reproduce equal channels and exact 0/1 constants.
struct PackedChannels {
    first: usize,
    second: Option<usize>,
    swizzle: wgpu::TextureComponentSwizzle,
}

impl PackedChannels {
    fn detect(levels: &[RawMip<'_>]) -> Option<Self> {
        use wgpu::ComponentSwizzle::{G, One, R, Zero};
        // Matching bytes alone aren't a guarantee of identical mip filtering:
        // the seven-level Clouds texture diverged in temporal feedback on RADV.
        // Preserve the original format of every multi-level asset.
        let [level] = levels else { return None };
        let pixels = || level.2.as_chunks::<4>().0.iter();
        let mut kept = [0; 2];
        let mut count = 0;
        let mut channel = |i: usize| {
            if pixels().all(|p| p[i] == 0) {
                return Some(Zero);
            }
            if pixels().all(|p| p[i] == 255) {
                return Some(One);
            }
            for (slot, &source) in kept[..count].iter().enumerate() {
                if pixels().all(|p| p[i] == p[source]) {
                    return Some([R, G][slot]);
                }
            }
            // Bail out early for ordinary colour photographs.
            *kept.get_mut(count)? = i;
            count += 1;
            Some([R, G][count - 1])
        };
        let swizzle = wgpu::TextureComponentSwizzle {
            r: channel(0)?,
            g: channel(1)?,
            b: channel(2)?,
            a: channel(3)?,
        };
        Some(Self {
            first: kept[0],
            second: (count == 2).then_some(kept[1]),
            swizzle,
        })
    }

    fn pack(&self, data: &[u8]) -> Vec<u8> {
        let pixels = data.as_chunks::<4>().0;
        if let Some(second) = self.second {
            pixels
                .iter()
                .flat_map(|p| [p[self.first], p[second]])
                .collect()
        } else {
            pixels.iter().map(|p| p[self.first]).collect()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn upload_raw_2d_mips(
    gpu: &GpuContext,
    label: &str,
    format: wgpu::TextureFormat,
    texture_size: (u32, u32),
    image_size: (u32, u32),
    levels: &[RawMip<'_>],
    tex_flags: u32,
    is_bc_compressed: bool,
    we_format_id: u32,
) -> GpuTexture {
    // Below 64 KiB allocation granularity can eat the saving. Never touch BC
    // blocks or dynamic uploads such as GIFs, text and render targets here.
    let packed = if format == wgpu::TextureFormat::Rgba8Unorm
        && levels.first().is_some_and(|m| m.2.len() >= 64 * 1024)
        && gpu
            .device()
            .features()
            .contains(wgpu::Features::TEXTURE_COMPONENT_SWIZZLE)
    {
        PackedChannels::detect(levels)
    } else {
        None
    };
    let format = match &packed {
        Some(layout) if layout.second.is_some() => wgpu::TextureFormat::Rg8Unorm,
        Some(_) => wgpu::TextureFormat::R8Unorm,
        None => format,
    };
    let mip_level_count = (levels.len() as u32).max(1);
    let extent = wgpu::Extent3d {
        width: texture_size.0,
        height: texture_size.1,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent,
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let mut staged_bytes: usize = 0;
    for (lvl, &(mw, mh, data, bytes_per_row, rows_per_image)) in levels.iter().enumerate() {
        let storage;
        let (data, bytes_per_row) = if let Some(layout) = &packed {
            storage = layout.pack(data);
            (
                storage.as_slice(),
                mw * if layout.second.is_some() { 2 } else { 1 },
            )
        } else {
            (data, bytes_per_row)
        };
        staged_bytes = staged_bytes.saturating_add(data.len());
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: lvl as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(rows_per_image),
            },
            wgpu::Extent3d {
                width: mw,
                height: mh,
                depth_or_array_layers: 1,
            },
        );
    }
    gpu.record_texture_upload_bytes(staged_bytes);
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        swizzle: packed.map(|layout| layout.swizzle).unwrap_or_default(),
        ..Default::default()
    });
    let sampler = create_sampler(gpu.device(), tex_flags, label);
    let uv_scale = [
        image_size.0 as f32 / texture_size.0 as f32,
        image_size.1 as f32 / texture_size.1 as f32,
    ];
    GpuTexture {
        texture,
        view,
        sampler,
        texture_size,
        image_size,
        natural_size: image_size,
        shader_size: None,
        flags: tex_flags,
        uv_scale,
        is_bc_compressed,
        format,
        we_format_id,
    }
}

/// `width`x`height` reduced to `max_dim` on its longest side.
pub(crate) fn reduced_size(width: u32, height: u32, max_dim: Option<u32>) -> (u32, u32) {
    let (w, h) = (width.max(1), height.max(1));
    let scale = max_dim.map_or(1.0, |max| (max.max(1) as f32 / w.max(h) as f32).min(1.0));
    (
        ((w as f32 * scale).round() as u32).max(1),
        ((h as f32 * scale).round() as u32).max(1),
    )
}

/// Normalizes a texture reference or resolved asset path into a canonical cache key
/// so references differing only by slash direction, leading `/`, or ASCII case share one GPU texture.
#[must_use]
pub(crate) fn normalize_texture_cache_key(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn create_sampler(device: &wgpu::Device, tex_flags: u32, label: &str) -> wgpu::Sampler {
    let (filter, mipmap_filter) = if (tex_flags & TEX_FLAG_NO_INTERPOLATION) != 0 {
        (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest)
    } else {
        (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear)
    };
    let address = if (tex_flags & TEX_FLAG_CLAMP_UVS) != 0 {
        wgpu::AddressMode::ClampToEdge
    } else {
        wgpu::AddressMode::Repeat
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: address,
        address_mode_v: address,
        address_mode_w: address,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::GpuContextConfig;
    use frame_pkg::{TEX_FLAG_CLAMP_UVS, TexFile, build_synthetic_tex_v3};

    #[test]
    fn uploads_dxt5_tex_directly_as_bc3_or_fallback_rgba() {
        let cfg = GpuContextConfig::default();
        let instance = GpuContext::create_instance(cfg);
        let gpu = GpuContext::new(instance, None, cfg).expect("headless GPU context");

        // 8x8 DXT5 (4 blocks = 64 bytes) with 6x6 visible image size.
        let dxt5_bytes = [255, 0, 0, 0, 0, 0, 0, 0, 0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0].repeat(4);
        let raw_tex =
            build_synthetic_tex_v3(4, TEX_FLAG_CLAMP_UVS, 8, 8, 6, 6, -1, true, &dxt5_bytes);
        let parsed = TexFile::from_bytes(&raw_tex).expect("parse synthetic DXT5 .tex");
        let uploaded =
            GpuTexture::from_tex_file(&gpu, &parsed, "test-dxt5").expect("upload DXT5 .tex to GPU");

        if gpu.supports_bc_compression() {
            assert!(uploaded.is_bc_compressed);
            assert_eq!(uploaded.format, wgpu::TextureFormat::Bc3RgbaUnorm);
            assert_eq!(uploaded.texture_size, (8, 8));
            assert_eq!(uploaded.image_size, (6, 6));
            assert!((uploaded.uv_scale[0] - 0.75).abs() < 1e-6);
        } else {
            assert!(!uploaded.is_bc_compressed);
            assert_eq!(uploaded.format, wgpu::TextureFormat::Rgba8Unorm);
        }
        gpu.flush_uploads();
    }

    #[test]
    fn texture_cache_key_normalizes_slashes_case_and_leading_slash() {
        assert_eq!(
            normalize_texture_cache_key(" /Materials\\Effects\\Noise.TEX "),
            "materials/effects/noise.tex"
        );
        assert_eq!(
            normalize_texture_cache_key("materials/effects/noise.tex"),
            "materials/effects/noise.tex"
        );
    }

    #[test]
    fn reduced_size_keeps_the_aspect_ratio_and_never_enlarges() {
        assert_eq!(reduced_size(3786, 2718, Some(1440)), (1440, 1034));
        assert_eq!(reduced_size(2160, 3840, Some(1920)), (1080, 1920));
        assert_eq!(reduced_size(1280, 720, Some(1920)), (1280, 720));
        assert_eq!(reduced_size(1280, 720, None), (1280, 720));
    }

    #[test]
    fn a_texture_larger_than_the_gpu_limit_is_an_error() {
        let cfg = crate::GpuContextConfig::default();
        let instance = GpuContext::create_instance(cfg);
        let gpu = GpuContext::new(instance, None, cfg).expect("headless GPU context");
        let limit = gpu.device().limits().max_texture_dimension_2d;
        for (w, h) in [(limit + 1, 1), (1, limit + 1)] {
            let pixels = vec![200u8; (limit + 1) as usize];
            let bytes = frame_pkg::build_synthetic_tex_v3(9, 0, w, h, w, h, -1, false, &pixels);
            let tex = TexFile::from_bytes(&bytes).unwrap();
            let result = GpuTexture::from_tex_file_capped(&gpu, &tex, "huge", Some(1920));
            assert!(matches!(result, Err(RenderError::TextureUpload(_))));
        }
        // A width that wraps to a short row in 32 bits.
        let bytes = frame_pkg::build_synthetic_tex_v3(0, 0, 1 << 30, 1, 1, 1, -1, false, &[0; 16]);
        let tex = TexFile::from_bytes(&bytes).unwrap();
        assert!(GpuTexture::from_tex_file(&gpu, &tex, "wrap").is_err());
    }

    /// A one-image `.tex` of `format_id` with these mipmaps: width, height, bytes.
    fn tex_with_mips(
        format_id: u32,
        free_image_format: i32,
        mips: &[(u32, u32, &[u8])],
    ) -> TexFile {
        let (w, h, data) = mips[0];
        let mut bytes = frame_pkg::build_synthetic_tex_v3(
            format_id,
            0,
            w,
            h,
            w,
            h,
            free_image_format,
            false,
            data,
        );
        let count_at = 9 + 9 + 28 + 9 + 8;
        bytes[count_at..count_at + 4].copy_from_slice(&(mips.len() as u32).to_le_bytes());
        for (w, h, data) in &mips[1..] {
            for n in [*w, *h, 0, 0, data.len() as u32] {
                bytes.extend_from_slice(&n.to_le_bytes());
            }
            bytes.extend_from_slice(data);
        }
        TexFile::from_bytes(&bytes).unwrap()
    }

    #[test]
    fn channel_packing_preserves_alpha_and_never_changes_mip_chains() {
        use wgpu::ComponentSwizzle::{G, One, R, Zero};
        let test = |top: &[u8]| PackedChannels::detect(&[(2, 2, top, 8, 2)]);
        let gray = [90, 90, 90, 255].repeat(4);
        let chain = [(2, 2, gray.as_slice(), 8, 2), (1, 1, &gray[..4], 4, 1)];
        assert!(PackedChannels::detect(&chain).is_none());
        let mask = test(&gray).unwrap();
        assert_eq!(
            mask.swizzle,
            wgpu::TextureComponentSwizzle {
                r: R,
                g: R,
                b: R,
                a: One
            }
        );
        assert_eq!(mask.pack(&gray), [90; 4]);
        let mask = test(&[8, 8, 8, 42].repeat(4)).unwrap();
        assert_eq!(mask.swizzle.a, G);
        assert_eq!(mask.pack(&[8, 8, 8, 42]), [8, 42]);
        assert!(test(&[8, 8, 9, 42].repeat(4)).is_none());
        let data = [255, 10, 0, 240].repeat(4);
        let mask = test(&data).unwrap();
        assert_eq!(
            mask.swizzle,
            wgpu::TextureComponentSwizzle {
                r: One,
                g: R,
                b: Zero,
                a: G
            }
        );
        assert_eq!(mask.pack(&data), [10, 240].repeat(4));
        assert!(test(&[254, 10, 0, 240].repeat(4)).is_none());
        let solid = test(&[255; 16]).unwrap();
        assert_eq!(solid.pack(&[255; 16]).len(), 4);
    }

    #[test]
    fn packing_preserves_tex_dimensions_flags_and_logical_format() {
        let cfg = crate::GpuContextConfig::default();
        let gpu = GpuContext::new(GpuContext::create_instance(cfg), None, cfg).unwrap();
        let hw = gpu
            .device()
            .features()
            .contains(wgpu::Features::TEXTURE_COMPONENT_SWIZZLE);
        for (color, compact) in [
            ([55, 55, 55, 255], wgpu::TextureFormat::R8Unorm),
            ([55, 77, 55, 255], wgpu::TextureFormat::Rg8Unorm),
            ([55, 77, 88, 255], wgpu::TextureFormat::Rgba8Unorm),
        ] {
            let pixels = color.repeat(128 * 128);
            let data = frame_pkg::build_synthetic_tex_v3(
                0,
                TEX_FLAG_CLAMP_UVS,
                128,
                128,
                96,
                112,
                -1,
                false,
                &pixels,
            );
            let tex = TexFile::from_bytes(&data).unwrap();
            let image = GpuTexture::from_tex_file(&gpu, &tex, "packed").unwrap();
            assert_eq!(
                image.format,
                if hw {
                    compact
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                }
            );
            assert_eq!(image.texture_size, (128, 128));
            assert_eq!(image.image_size, (96, 112));
            assert_eq!(image.uv_scale, [0.75, 0.875]);
            assert_eq!(image.flags, TEX_FLAG_CLAMP_UVS);
            assert_eq!(image.we_format_id, 0);
        }
        gpu.flush_uploads();
    }

    #[test]
    fn mipmaps_beyond_the_smallest_level_are_ignored() {
        let cfg = crate::GpuContextConfig::default();
        let instance = GpuContext::create_instance(cfg);
        let gpu = GpuContext::new(instance, None, cfg).expect("headless GPU context");
        let pixels = [200u8; 16];
        // The format allows 32 mipmaps; from the third on they are all 1x1.
        let mut mips = vec![(2, 2, &pixels[..])];
        mips.resize(32, (1, 1, &pixels[..4]));
        let texture =
            GpuTexture::from_tex_file(&gpu, &tex_with_mips(0, -1, &mips), "deep").unwrap();
        assert_eq!(texture.texture.mip_level_count(), 2);
        // A 4x4 block cannot shrink further.
        mips = vec![(4, 4, &pixels[..8]); 32];
        let texture = GpuTexture::from_tex_file(&gpu, &tex_with_mips(7, -1, &mips), "bc1").unwrap();
        assert_eq!(texture.texture.mip_level_count(), 1);
    }

    #[test]
    fn a_texture_without_pixels_is_an_error() {
        let cfg = crate::GpuContextConfig::default();
        let instance = GpuContext::create_instance(cfg);
        let gpu = GpuContext::new(instance, None, cfg).expect("headless GPU context");
        for (format, w, h, data) in [
            (0, 0, 0, &[][..]),
            (0, 0, 4, &[]),
            (9, 4, 0, &[]),
            (7, 0, 0, &[]),
            (0, 0, 1, &[1, 2, 3, 4]),
        ] {
            let tex = tex_with_mips(format, -1, &[(w, h, data)]);
            for max in [None, Some(64)] {
                let result = GpuTexture::from_tex_file_capped(&gpu, &tex, "empty", max);
                assert!(
                    matches!(result, Err(RenderError::TextureUpload(_))),
                    "{w}x{h}"
                );
            }
        }
    }
}
