//! On-demand scene ambient visibility. Read the two passes from local WE assets,
//! just like the model shaders that consume their output. No shader files are bundled.
use super::*;

pub(super) enum Filter {
    Stock(Box<Stock>),
    Legacy(wgpu::RenderPipeline, wgpu::BindGroup),
}

pub(super) struct Stock {
    pub(super) depth: Arc<GpuTexture>,
    pub(super) output: Arc<GpuTexture>,
    passes: [CompiledPass; 2],
    radius: f32,
}

pub(super) fn target(
    device: &wgpu::Device,
    label: &str,
    (w, h): (u32, u32),
    format: wgpu::TextureFormat,
) -> Arc<GpuTexture> {
    let filter = wgpu::FilterMode::Nearest;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(&format!("{label}-sampler")),
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        ..Default::default()
    });
    Arc::new(GpuTexture {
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
    })
}

pub(super) fn prepare(
    gpu: &GpuContext,
    assets: &SceneAssetSource,
    size: (u32, u32),
    full: (u32, u32),
    radius: f32,
) -> Option<Stock> {
    let (vert, frag) = assets.read_shader_pair("ssao")?;
    assets.read_shader_include("common_scene_ssao.h")?;
    let device = gpu.device();
    let depth = target(
        device,
        "scene-eye-depth",
        full,
        wgpu::TextureFormat::R32Float,
    );
    let raw = target(device, "scene-ao-raw", size, wgpu::TextureFormat::Rg16Float);
    let output = target(
        device,
        "scene-ao-filtered",
        size,
        wgpu::TextureFormat::Rg16Float,
    );
    let compile =
        |src: &Arc<GpuTexture>, dst: &Arc<GpuTexture>, blur: bool| -> Result<CompiledPass> {
            // Zero marks empty pixels. The depth prepass already stores positive
            // view distances, so the linearization transform below is the identity.
            let combos = BTreeMap::from([
                ("REVERSEDEPTH".into(), 1),
                ("SSAOQUALITY".into(), 3),
                ("SSAOBLUR".into(), i64::from(blur)),
            ]);
            let (vs, fs) = translate_we_shader_pair(&vert, &frag, &combos, |name| {
                assets.read_shader_include(name)
            })
            .map_err(|e| RenderError::ShaderCompile(e.to_string()))?;
            if !fs.uniforms.iter().any(|u| u.name == "g_Texture0Resolution")
                || (!blur && !fs.uniforms.iter().any(|u| u.name == "g_RenderVar1"))
            {
                return Err(RenderError::ShaderCompile(
                    "unsupported AO shader interface".into(),
                ));
            }
            build_compiled_pass(
                device,
                if blur { "scene AO blur" } else { "scene AO" },
                vs,
                fs,
                vec![src.clone()],
                &[],
                BTreeMap::new(),
                vec![],
                vec![],
                dst.format,
                wgpu::BlendState::REPLACE,
                wgpu::ColorWrites::ALL,
                None,
                None,
                PassGeometry::NdcQuad,
                PassTarget::Offscreen(dst.clone()),
                vec![],
                src,
            )
        };
    let passes = compile(&depth, &raw, false)
        .and_then(|a| Ok([a, compile(&raw, &output, true)?]))
        .map_err(|err| tracing::warn!(%err,"scene AO shader unavailable"))
        .ok()?;
    Some(Stock {
        depth,
        output,
        passes,
        radius,
    })
}

impl SsaoPass {
    pub(super) fn draw_visibility(
        &self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        ndc: &wgpu::Buffer,
        projection: Option<Mat4>,
        scratch: &mut Vec<u8>,
    ) {
        let draw = |encoder: &mut wgpu::CommandEncoder,
                    target: &wgpu::TextureView,
                    pass: Option<&CompiledPass>| {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene-ssao"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(pass) = pass {
                rp.set_pipeline(&pass.pipeline);
                rp.set_bind_group(0, &pass.vs_bind_group, &[]);
                rp.set_bind_group(1, &pass.fs_bind_group, &[]);
                rp.set_vertex_buffer(0, ndc.slice(..));
                rp.draw(0..6, 0..1);
            } else if let Filter::Legacy(pipeline, bg) = &self.filter {
                rp.set_pipeline(pipeline);
                rp.set_bind_group(0, bg, &[]);
                rp.draw(0..3, 0..1);
            }
        };
        let Filter::Stock(stock) = &self.filter else {
            draw(enc, &self.ao_tex.view, None);
            return;
        };
        let proj = projection.expect("AO on a perspective camera").0;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let (dw, dh) = stock.depth.texture_size;
        for pass in &stock.passes {
            let PassTarget::Offscreen(dst) = &pass.target else {
                unreachable!()
            };
            let (x, y) = pass.textures[0].texture_size;
            let (x, y) = (x as f32, y as f32);
            scratch.clear();
            scratch.resize(pass.fs_uniforms.buffer_size.max(16) as usize, 0);
            for u in &pass.fs_uniforms.uniforms {
                let values = match u.name.as_str() {
                    "g_Texture0Resolution" => [x, y, x, y],
                    "g_RenderVar0" => [proj[0], -proj[5], proj[8], proj[9]],
                    "g_RenderVar1" => [w, h, dw as f32 / w, dh as f32 / h],
                    "g_DepthLinearizeParams" => [0.0, 1.0, 1.0, 0.0],
                    "g_Radius" => {
                        write_f32s(scratch, u.offset as usize, &[stock.radius]);
                        continue;
                    }
                    _ => continue,
                };
                write_f32s(scratch, u.offset as usize, &values);
            }
            if let Some(buf) = &pass.fs_ubo {
                upload_ubo_if_changed(queue, buf, &pass.last_fs_ubo, scratch);
            }
            draw(enc, &dst.view, Some(pass));
        }
    }
}
