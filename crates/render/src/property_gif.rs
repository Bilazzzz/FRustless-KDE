//! Loop imported GIFs on the scene clock. Keep compressed data and a decoder, not
//! a texture per frame. `image` composites partial frames and applies disposal.
use std::io::Cursor;
use std::sync::Arc;

use frame_pkg::TEX_FLAG_CLAMP_UVS;
use image::{AnimationDecoder, Frame, Frames, ImageDecoder, codecs::gif::GifDecoder};

use crate::{GpuContext, GpuTexture};

pub(crate) struct GifPlayer {
    bytes: Arc<[u8]>,
    frames: Frames<'static>,
    due: f64,
    last_time: f64,
    index: usize,
}

fn frames(bytes: Arc<[u8]>) -> Option<Frames<'static>> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_777_216 {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    decoder.set_limits(limits).ok()?;
    Some(decoder.into_frames())
}

fn delay(frame: &Frame) -> f64 {
    let (ms, divisor) = frame.delay().numer_denom_ms();
    let seconds = f64::from(ms) / f64::from(divisor) / 1000.0;
    if seconds < 0.01 { 0.1 } else { seconds }
}

impl GifPlayer {
    pub(crate) fn open(
        gpu: &GpuContext,
        data: Vec<u8>,
        cap: Option<u32>,
    ) -> Option<(Self, GpuTexture)> {
        let bytes: Arc<[u8]> = data.into();
        let mut frames = frames(bytes.clone())?;
        let first = frames.next()?.ok()?;
        let limit = gpu.device().limits().max_texture_dimension_2d;
        let (w, h) = first.buffer().dimensions();
        let target = GpuTexture::video_target(
            gpu,
            w,
            h,
            TEX_FLAG_CLAMP_UVS,
            "scene-gif",
            Some(cap.unwrap_or(limit).min(limit)),
        );
        let player = Self {
            bytes,
            frames,
            due: delay(&first),
            last_time: 0.0,
            index: 1,
        };
        upload(gpu, &target, first);
        Some((player, target))
    }

    pub(crate) fn advance(&mut self, gpu: &GpuContext, target: &GpuTexture, time: f32) {
        if let Some(frame) = self.frame_at(f64::from(time)) {
            upload(gpu, target, frame);
        }
    }

    fn frame_at(&mut self, time: f64) -> Option<Frame> {
        if !time.is_finite() || time < 0.0 || !self.due.is_finite() {
            return None;
        }
        if time < self.last_time {
            self.frames = frames(self.bytes.clone())?;
            self.due = 0.0;
            self.index = 0;
        }
        self.last_time = time;
        let mut newest = None;
        // Bound the work after a long pause or jump, even for a very short loop.
        for _ in 0..4 {
            if time + 1e-6 < self.due {
                break;
            }
            let next = match self.frames.next() {
                Some(Ok(frame)) => frame,
                None if self.index > 1 => {
                    self.frames = frames(self.bytes.clone())?;
                    self.index = 0;
                    self.frames.next()?.ok()?
                }
                _ => {
                    // A single-frame GIF, or a damaged stream. Keep the last good frame.
                    self.due = f64::INFINITY;
                    break;
                }
            };
            self.due += delay(&next);
            self.index += 1;
            newest = Some(next);
        }
        if self.due <= time {
            self.due = time + newest.as_ref().map_or(0.1, delay);
        }
        newest
    }
}

fn upload(gpu: &GpuContext, target: &GpuTexture, frame: Frame) {
    let (width, height) = target.texture_size;
    let mut rgba = frame.into_buffer();
    if rgba.dimensions() != target.texture_size {
        rgba = image::imageops::resize(&rgba, width, height, image::imageops::FilterType::Triangle);
    }
    gpu.queue().write_texture(
        target.texture.as_image_copy(),
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        target.texture.size(),
    );
}
