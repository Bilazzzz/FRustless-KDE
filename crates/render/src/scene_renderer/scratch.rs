//! Plan transient render targets after the cache and pool release their strong references.
use super::*;
use std::sync::{OnceLock, Weak};

pub(super) fn plan(
    gpu: &GpuContext,
    nodes: &mut [SceneNode],
    white: &Arc<GpuTexture>,
    scratch: &[Weak<GpuTexture>],
    fixed: &HashSet<*const GpuTexture>,
    scene: Option<&Arc<GpuTexture>>,
) {
    let pooled = |t: &Arc<GpuTexture>| scratch.iter().any(|s| s.as_ptr() == Arc::as_ptr(t));
    for node in nodes.iter_mut() {
        if let SceneNode::Image(layer) = node {
            park(layer, gpu, white, fixed, scene, pooled);
        }
    }
    park_hidden_pairs(gpu, nodes, white, pooled);
    // Keep all references for the ownership check above before removing passes.
    let Some(scene) = scene else {
        return;
    };
    reuse_masks(gpu, nodes, white, scene, pooled);
}

/// Several optional backgrounds may share the same pool slot. Delay it only
/// if *every* owner is a hidden, complete write followed by its sole reader.
/// Preserve sharing when multiple backgrounds are subsequently shown.
fn park_hidden_pairs(
    gpu: &GpuContext,
    nodes: &mut [SceneNode],
    white: &Arc<GpuTexture>,
    pooled: impl Fn(&Arc<GpuTexture>) -> bool,
) {
    let mut groups = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let SceneNode::Image(layer) = node else {
            continue;
        };
        let [write, read] = layer.passes.as_slice() else {
            continue;
        };
        let PassTarget::Offscreen(slot) = &write.target else {
            continue;
        };
        if layer.visible.is_shown()
            || layer.is_compose
            || layer.composite_into.is_some()
            || layer.fitted.is_some()
            || layer.clear_rt_before_passes.is_some()
            || layer.capture_scene_into.is_some()
            || layer.spritesheet.is_some()
            || layer.text_source.is_some()
            || layer.puppet_rig.is_some()
            || !layer.secondary_puppets.is_empty()
            || !plain(write)
            || !plain(read)
            || write.geometry != PassGeometry::LayerQuad
            || !matches!(read.target, PassTarget::SceneOutput)
            || !matches!(read.textures.as_slice(), [t] if Arc::ptr_eq(t, slot))
            || !pooled(slot)
            || write.samples(PassInput::Own, slot)
        {
            continue;
        }
        groups
            .entry(Arc::as_ptr(slot))
            .or_insert_with(|| (Arc::strong_count(slot), Vec::new()))
            .1
            .push(index);
    }
    for (key, (owners, indices)) in groups {
        if owners != indices.len() * 2 {
            continue;
        }
        let slots = HashMap::from([(key, (owners, owners, Arc::new(OnceLock::new())))]);
        for i in indices {
            let SceneNode::Image(layer) = &mut nodes[i] else {
                unreachable!()
            };
            defer(layer, gpu, white, &slots);
        }
    }
}

/// The source is a private, always-drawn copy inserted immediately before its
/// only reader. Its last pass can write to scratch if the consumer would just
/// overwrite that slot with an unused result, not read it. Feedback targets
/// and explicit copies must never participate in this substitution.
fn reuse_masks(
    gpu: &GpuContext,
    nodes: &mut [SceneNode],
    white: &Arc<GpuTexture>,
    scene: &Arc<GpuTexture>,
    pooled: impl Fn(&Arc<GpuTexture>) -> bool,
) {
    for i in 1..nodes.len() {
        let (prior, rest) = nodes.split_at_mut(i);
        let (SceneNode::Image(source), SceneNode::Image(user)) = (&mut prior[i - 1], &mut rest[0])
        else {
            continue;
        };
        let Some(output) = &mut source.composite_into else {
            continue;
        };
        if source.passes.len() < 2 {
            continue;
        }
        let Some(last) = source.passes.last_mut() else {
            continue;
        };
        if source.is_compose
            || source.text_source.is_some()
            || source.puppet_rig.is_some()
            || !source.secondary_puppets.is_empty()
            || source.spritesheet.is_some()
            || !user.is_compose
            || output.copy_from.is_some()
            || source.fitted.is_some()
            || !source.visible.is_shown()
            || !source.name.is_empty()
            || source.group_hidden
            || source.skip_when_silent
            || source.timelines.visible.is_some()
            || source.scripts.visible.is_some()
            || !plain(last)
            || !matches!(&last.target, PassTarget::Offscreen(t) if Arc::ptr_eq(t, &output.shared))
            // The output, its writer and exactly one sampler after dropping the asset cache.
            || Arc::strong_count(&output.shared) != 3
            || user.fitted.is_some()
            || user.composite_into.is_some()
            || user.capture_scene_into.is_some()
            || user.clear_rt_before_passes.is_some()
            || user.puppet_rig.is_some()
            || user.spritesheet.is_some()
            || user.text_source.is_some()
            || !user.secondary_puppets.is_empty()
        {
            continue;
        }
        let [capture, unused, draw] = user.passes.as_mut_slice() else {
            continue;
        };
        let PassTarget::Offscreen(slot) = &unused.target else {
            continue;
        };
        let PassTarget::Offscreen(background) = &capture.target else {
            continue;
        };
        if !plain(capture)
            || !plain(unused)
            || !plain(draw)
            || capture.geometry != PassGeometry::LocalComposeCapture
            || background.texture == slot.texture
            || unused.textures.iter().any(|t| {
                !Arc::ptr_eq(t, scene) && !Arc::ptr_eq(t, background) && !Arc::ptr_eq(t, white)
            })
            || !matches!(draw.target, PassTarget::SceneOutput)
            || !unused.scripted_constants.is_empty()
            || !unused.animated_constants.is_empty()
            || !pooled(slot)
            || TargetSize::of(slot) != TargetSize::of(&output.shared)
            || last.samples(PassInput::Own, slot)
            || capture.samples(PassInput::Own, slot)
            || draw.samples(PassInput::Own, slot)
            || !draw.textures.iter().any(|t| Arc::ptr_eq(t, &output.shared))
        {
            continue;
        }
        // Keep logical identity distinct from other users of the pool (visibility
        // checks use Arc::ptr_eq). Batching checks the underlying wgpu texture.
        let alias = Arc::new((**slot).clone());
        draw.replace_texture(gpu.device(), &output.shared, &alias, white);
        last.target = PassTarget::Offscreen(Arc::clone(&alias));
        output.shared = alias;
        user.passes.remove(1);
        tracing::debug!(layer=%user.name, "Reused composite scratch and removed unread pass");
    }
}

fn plain(pass: &CompiledPass) -> bool {
    pass.switch.is_none()
        && pass.pre_copies.is_empty()
        && pass.swap.is_none()
        && pass.deferred.is_none()
        && pass.untouched.is_none()
        && pass.tinted.is_none()
        && !pass.only_tinted
        && pass.page_fs_bind_groups.is_empty()
        && pass.region.is_none()
}

/// A hidden local composition can have several large private ping-pong buffers.
/// Keep their layout, not their backing storage, until a visible draw needs it.
#[derive(Default)]
pub(super) struct ColdPass {
    output: Option<Arc<OnceLock<PassTarget>>>,
    inputs: Vec<(usize, Arc<OnceLock<PassTarget>>)>,
}

impl ColdPass {
    pub(super) fn prepare(
        &self,
        pass: &CompiledPass,
        gpu: &GpuContext,
        white: &Arc<GpuTexture>,
        resident: &OnceCell<BoundTextures>,
    ) -> Option<&PassTarget> {
        if !self.inputs.is_empty() {
            resident.get_or_init(|| {
                let mut inputs = pass.textures.clone();
                for (i, slot) in &self.inputs {
                    let Some(PassTarget::Offscreen(t)) = slot.get() else {
                        unreachable!("scratch writer must precede its readers")
                    };
                    inputs[*i] = Arc::clone(t);
                }
                pass.bind_textures(gpu.device(), inputs, white)
            });
        }
        Some(self.output.as_ref()?.get_or_init(|| {
            let PassTarget::Offscreen(t) = &pass.target else {
                unreachable!()
            };
            PassTarget::Offscreen(TargetSize::of(t).allocate(gpu, "local-compose-scratch"))
        }))
    }
}

fn park(
    layer: &mut PreparedLayer,
    gpu: &GpuContext,
    white: &Arc<GpuTexture>,
    fixed: &HashSet<*const GpuTexture>,
    scene: Option<&Arc<GpuTexture>>,
    pooled: impl Fn(&Arc<GpuTexture>) -> bool,
) {
    if layer.visible.is_shown()
        || !layer.is_compose
        || layer.fullscreen
        || layer.composite_into.is_some()
        || layer.fitted.is_some()
        || layer.clear_rt_before_passes.is_some()
        || layer.capture_scene_into.is_some()
        || layer.text_source.is_some()
        || layer.spritesheet.is_some()
        || layer.puppet_rig.is_some()
        || !layer.secondary_puppets.is_empty()
        || !layer
            .passes
            .first()
            .is_some_and(|p| p.geometry == PassGeometry::LocalComposeCapture)
    {
        return;
    }
    // Every dependency must be fixed, the current scene, or a previous unconditional
    // writer. Account for every reference, including repeated reads and writes.
    let mut slots = HashMap::new();
    for pass in &layer.passes {
        if !plain(pass) {
            return;
        }
        for input in &pass.textures {
            let key = Arc::as_ptr(input);
            if fixed.contains(&key) || scene.is_some_and(|s| Arc::ptr_eq(input, s)) {
                continue;
            }
            let Some((_, count, _)) = slots.get_mut(&key) else {
                return;
            };
            *count += 1;
        }
        if let PassTarget::Offscreen(t) = &pass.target {
            if !pooled(t) || pass.samples(PassInput::Own, t) {
                return;
            }
            slots
                .entry(Arc::as_ptr(t))
                .or_insert_with(|| (Arc::strong_count(t), 0usize, Arc::new(OnceLock::new())))
                .1 += 1;
        }
    }
    if slots.is_empty() || slots.values().any(|(owners, count, _)| owners != count) {
        return;
    }
    defer(layer, gpu, white, &slots);
}

type ColdSlots = HashMap<*const GpuTexture, (usize, usize, Arc<OnceLock<PassTarget>>)>;

fn defer(layer: &mut PreparedLayer, gpu: &GpuContext, white: &Arc<GpuTexture>, slots: &ColdSlots) {
    let stub = |t: &GpuTexture| {
        Arc::new(GpuTexture {
            texture: white.texture.clone(),
            view: white.view.clone(),
            ..t.clone()
        })
    };
    for pass in &mut layer.passes {
        let mut cold = ColdPass::default();
        if let PassTarget::Offscreen(t) = &mut pass.target {
            cold.output = Some(Arc::clone(&slots[&Arc::as_ptr(t)].2));
            *t = stub(t);
        }
        for (i, t) in pass.textures.iter_mut().enumerate() {
            if let Some((_, _, slot)) = slots.get(&Arc::as_ptr(t)) {
                cold.inputs.push((i, Arc::clone(slot)));
                *t = stub(t);
            }
        }
        if !cold.inputs.is_empty() {
            let bound = pass.bind_textures(gpu.device(), pass.textures.clone(), white);
            pass.vs_bind_group = bound.vs_bind_group;
            pass.fs_bind_group = bound.fs_bind_group;
        }
        pass.deferred = Some(DeferredInput::new(DeferredSource::Scratch(cold)));
    }
    tracing::debug!(layer=%layer.name, "Parked hidden scratch");
}
