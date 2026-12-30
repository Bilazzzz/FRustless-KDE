//! Replace a private, oversized still with the *result* of its first filter.
//! The filter runs on the original pixels, with the same mesh, sampler, shader
//! and target size as an ordinary frame. The second pass stays live.
use super::*;

/// Keep this an allow-list: an unknown uniform may depend on frame state.
fn fixed_uniform(name: &str) -> bool {
    matches!(name, "g_ModelViewProjectionMatrix" | "g_TexelSize") || name.starts_with("u_")
}

fn fixed_bindings(pass: &CompiledPass) -> bool {
    pass.pre_copies.is_empty()
        && pass.switch.is_none()
        && pass.tinted.is_none()
        && !pass.only_tinted
        && pass.untouched.is_none()
        && pass.swap.is_none()
        && pass.deferred.is_none()
        && pass.page_fs_bind_groups.is_empty()
}

fn eligible(layer: &PreparedLayer, fixed: &HashSet<*const GpuTexture>) -> bool {
    let [filter, output] = layer.passes.as_slice() else {
        return false;
    };
    let PassTarget::Offscreen(rt) = &filter.target else {
        return false;
    };
    let Some(source) = filter.textures.first() else {
        return false;
    };
    let area = |(w, h)| u64::from(w) * u64::from(h);
    // After dropping the load cache there must be no other reader. A private
    // result must save memory even when the old target came from the shared pool.
    source.format == wgpu::TextureFormat::Rgba8Unorm
        && Arc::strong_count(source) == 1
        && rt.format == source.format
        && area(source.texture_size) >= 2 * area(rt.texture_size)
        && !layer.fullscreen
        && !layer.is_compose
        && !layer.is_billboard_sprite
        && layer.fitted.is_none()
        && layer.spritesheet.is_none()
        && layer.text_source.is_none()
        && layer.composite_into.is_none()
        && layer.capture_scene_into.is_none()
        && layer.clear_rt_before_passes.is_none()
        && layer.puppet_rig.is_none()
        && layer.secondary_puppets.is_empty()
        && layer.switched_effects.is_empty()
        && filter.is_effect
        && filter.region.is_none()
        && matches!(
            filter.geometry,
            PassGeometry::LayerQuad | PassGeometry::LayerQuadUnpadded
        )
        && fixed_bindings(filter)
        && fixed_bindings(output)
        && matches!(output.target, PassTarget::SceneOutput)
        && output.textures.first().is_some_and(|t| Arc::ptr_eq(t, rt))
        && filter.animated_constants.is_empty()
        && filter.scripted_constants.is_empty()
        && filter
            .textures
            .iter()
            .all(|t| fixed.contains(&Arc::as_ptr(t)))
        && filter
            .vs_uniforms
            .uniforms
            .iter()
            .chain(&filter.fs_uniforms.uniforms)
            .all(|u| fixed_uniform(&u.name))
}

pub(super) fn cache_background(
    gpu: &GpuContext,
    layer: &mut PreparedLayer,
    fixed: &HashSet<*const GpuTexture>,
    white: &Arc<GpuTexture>,
) {
    if !eligible(layer, fixed) {
        return;
    }
    layer.baked_filter = true;
    layer.reusable.len = 0;
    let filter = layer.passes.remove(0);
    let PassTarget::Offscreen(rt) = &filter.target else {
        unreachable!()
    };
    let cached = TargetSize::of(rt).allocate(gpu, "scene-static-filter");
    set_filter_uniforms(gpu, &filter, layer.local_ortho, layer.rt_size);
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene-static-filter"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &cached.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        let vertices = if filter.geometry == PassGeometry::LayerQuadUnpadded {
            layer
                .unpadded_vertex_buffer
                .as_ref()
                .unwrap_or(&layer.vertex_buffer)
        } else {
            &layer.vertex_buffer
        };
        pass.set_pipeline(&filter.pipeline);
        pass.set_bind_group(0, &filter.vs_bind_group, &[]);
        pass.set_bind_group(1, &filter.fs_bind_group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.draw(0..6, 0..1);
    }
    gpu.queue().submit([encoder.finish()]);
    layer.passes[0].replace_texture(gpu.device(), rt, &cached, white);
    tracing::debug!(
        source = ?filter.textures[0].texture_size, result = ?cached.texture_size,
        "Baked static filter at layer resolution"
    );
}

fn set_filter_uniforms(gpu: &GpuContext, filter: &CompiledPass, mvp: Mat4, rt_size: [f32; 2]) {
    for (stage, buffer) in [
        (&filter.vs_uniforms, &filter.vs_ubo),
        (&filter.fs_uniforms, &filter.fs_ubo),
    ] {
        let Some(buffer) = buffer else {
            continue;
        };
        let mut bytes = vec![0; stage.buffer_size.max(16) as usize];
        for u in &stage.uniforms {
            let offset = u.offset as usize;
            match u.name.as_str() {
                "g_ModelViewProjectionMatrix" => write_bytes(&mut bytes, offset, mvp.as_bytes()),
                "g_Texture0Resolution" => write_f32s(
                    &mut bytes,
                    offset,
                    &filter
                        .textures
                        .first()
                        .map_or([1.0; 4], |tex| tex.we_resolution_vec4()),
                ),
                "g_TexelSize" => write_f32s(
                    &mut bytes,
                    offset,
                    &[1.0 / rt_size[0].max(1.0), 1.0 / rt_size[1].max(1.0)],
                ),
                _ => {
                    if let Some(value) = material_value(u, &filter.constants) {
                        write_json_uniform(&mut bytes, offset, &u.glsl_type, value);
                    }
                }
            }
        }
        gpu.queue().write_buffer(buffer, 0, &bytes);
    }
}

/// A complete reusable prefix already proves private targets, producer order,
/// and no live source (except text, excluded here). Bake only unconditionally
/// invariant NDC filters. The final draw still sees live scene transforms and
/// all its original input bindings. Dropping the prefix frees the source and
/// every intermediate that is not also an input of that final draw.
pub(super) fn cache_chain(gpu: &GpuContext, layer: &mut PreparedLayer, quad: &wgpu::Buffer) {
    let n = layer.reusable.len;
    if n < 2
        || n + 1 != layer.passes.len()
        || layer.fullscreen
        || layer.text_source.is_some()
        || layer.is_billboard_sprite
        || !layer.switched_effects.is_empty()
        || layer.baked_filter
        || !matches!(layer.passes[n].target, PassTarget::SceneOutput)
        || !fixed_bindings(&layer.passes[n])
        || layer.passes[n].geometry != PassGeometry::LayerQuadUnpadded
        || !layer.passes[..n].iter().all(|pass| {
            pass.is_effect
                && pass.region.is_none()
                && fixed_bindings(pass)
                && pass.fixed_scratch_step(false)
        })
    {
        return;
    }
    let mut encoder = gpu.device().create_command_encoder(&Default::default());
    for filter in layer.passes.drain(..n) {
        let PassTarget::Offscreen(rt) = &filter.target else {
            unreachable!()
        };
        set_filter_uniforms(gpu, &filter, Mat4::identity(), layer.rt_size);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene-static-chain"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &rt.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&filter.pipeline);
        pass.set_bind_group(0, &filter.vs_bind_group, &[]);
        pass.set_bind_group(1, &filter.fs_bind_group, &[]);
        pass.set_vertex_buffer(0, quad.slice(..));
        pass.draw(0..6, 0..1);
    }
    gpu.queue().submit([encoder.finish()]);
    layer.baked_filter = true;
    layer.reusable.len = 0;
    tracing::debug!(passes = n, "Baked invariant NDC filter chain");
}
