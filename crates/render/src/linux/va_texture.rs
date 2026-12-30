//! Optional 2:1 VA-API + AVX2 path. All FFmpeg objects stay on the decoder thread.
//! Use the same RGBA storage, stride and render-thread upload as the mpv path.
use super::{
    Geometry, IDLE_DECODER, InitResult, PoisonError, Settings, Shared, SoftwareFrame, reduced_size,
    wrap_loop_time,
};
use std::ffi::{CString, c_char, c_int, c_void};
use std::os::fd::AsRawFd;
use std::ptr::NonNull;
use std::sync::mpsc::SyncSender;

unsafe extern "C" {
    fn fr_va_open(
        fd: c_int,
        node: *const c_char,
        width: c_int,
        height: c_int,
        duration: *mut f64,
        direct: c_int,
    ) -> *mut c_void;
    fn fr_va_at(decoder: *mut c_void, time: f64) -> c_int;
    fn fr_va_read(decoder: *mut c_void, pixels: *mut u8, len: usize) -> c_int;
    fn fr_va_close(decoder: *mut c_void);
}
struct Decoder(NonNull<c_void>, f64);
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: exclusive ownership of the handle returned by fr_va_open.
        unsafe { fr_va_close(self.0.as_ptr()) };
    }
}
impl Decoder {
    fn open(settings: &Settings, size: (u32, u32), node: &CString) -> Option<Self> {
        let mut duration = 0.;
        // SAFETY: node and memfd remain valid for the call, sizes validated by C.
        let raw = unsafe {
            fr_va_open(
                settings.source.as_raw_fd(),
                node.as_ptr(),
                size.0 as i32,
                size.1 as i32,
                &mut duration,
                // Only the AMD VA driver has been profiled for CPU reads. Direct
                // mappings on other hardware can be uncached or very slow.
                c_int::from(
                    settings.vendor == 0x1002 && std::env::var_os("FRAME_NO_VA_DIRECT").is_none(),
                ),
            )
        };
        Some(Self(NonNull::new(raw)?, duration))
    }
    fn at(&mut self, time: f64, len: usize, shared: &Shared) -> Result<Option<SoftwareFrame>, ()> {
        // SAFETY: exclusive decoder; a successful map is consumed below before
        // any other operation on this handle. Decoder drop also releases it.
        match unsafe { fr_va_at(self.0.as_ptr(), wrap_loop_time(time, self.1)) } {
            1 => (),
            0 => return Ok(None),
            _ => return Err(()),
        }
        // The render thread uploads the last frame while VA decodes the next.
        // Wait until the surface is ready before looking for the returned RGBA
        // buffer, but never block on the upload or take an unpublished frame.
        let mut frame = shared.lock().recycle_frame.take().unwrap_or_default();
        let pixels = frame.prepare(len);
        // SAFETY: AVX2 checked before opening. The C side checks the exact
        // length and neither retains the output pointer nor writes past it.
        if unsafe { fr_va_read(self.0.as_ptr(), pixels.as_mut_ptr(), pixels.len()) } != 0 {
            return Err(());
        }
        Ok(Some(frame))
    }
}

fn eligible(settings: &Settings) -> Option<((u32, u32), CString)> {
    let (w, h) = settings.source_size?;
    if !(32..=4096).contains(&w)
        || !(2..=4096).contains(&h)
        || !w.is_multiple_of(32)
        || !h.is_multiple_of(2)
        || w * h <= 1920 * 1088
        || reduced_size(w, h, settings.max_dim) != (w / 2, h / 2)
        || !std::is_x86_feature_detected!("avx2")
        || std::env::var_os("FRAME_NO_VA_TEXTURE").is_some()
    {
        return None;
    }
    let path = frame_video::texture_vaapi_node(settings.vendor)?;
    Some((
        (w, h),
        CString::new(path.as_os_str().as_encoded_bytes()).ok()?,
    ))
}

pub(super) enum Outcome {
    Skip,
    Done,
    Failed,
}

pub(super) fn run(settings: &Settings, shared: &Shared, init: &SyncSender<InitResult>) -> Outcome {
    let Some((size @ (width, height), node)) = eligible(settings) else {
        return Outcome::Skip;
    };
    let Some(mut first) = Decoder::open(settings, size, &node) else {
        return Outcome::Skip;
    };
    let len = (width * height) as usize; // width/2 * height/2 * RGBA
    let Ok(Some(frame)) = first.at(0., len, shared) else {
        return Outcome::Skip;
    };
    tracing::info!(width, height, "embedded video: VA-API NV12, AVX2 Lanczos-3");
    #[cfg(test)]
    {
        shared.lock().va_active = true;
    }
    let geometry = Geometry {
        width,
        height,
        output: (width / 2, height / 2),
        stride: width * 2,
    };
    if init.send(Ok((geometry, frame))).is_err() {
        return Outcome::Done;
    }
    let mut decoder = Some(first);
    loop {
        let mut slot = shared.lock();
        while !slot.stop && !slot.requested {
            if decoder.is_some() {
                let (guard, res) = shared
                    .wake
                    .wait_timeout(slot, IDLE_DECODER)
                    .unwrap_or_else(PoisonError::into_inner);
                slot = guard;
                if res.timed_out() && !slot.requested {
                    slot.recycle_frame = None;
                    slot.upload = None;
                    drop(slot);
                    decoder = None;
                    slot = shared.lock();
                    #[cfg(test)]
                    {
                        slot.closed = true;
                    }
                }
            } else {
                slot = shared
                    .wake
                    .wait(slot)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
        if slot.stop {
            return Outcome::Done;
        }
        let (target, sync) = (slot.target_time_sec, slot.sync_request_seq);
        slot.requested = false;
        drop(slot);
        if decoder.is_none() {
            decoder = Decoder::open(settings, size, &node);
        }
        let Some(video) = decoder.as_mut() else {
            return Outcome::Failed;
        };
        let Ok(frame) = video.at(target, len, shared) else {
            return Outcome::Failed;
        };
        let mut slot = shared.lock();
        #[cfg(test)]
        {
            slot.closed = false;
        }
        if let Some(frame) = frame
            && let Some(stale) = slot.latest_frame.replace(frame)
        {
            slot.recycle_frame = Some(stale);
        }
        if slot.completed_sync_seq != sync {
            slot.completed_sync_seq = sync;
            shared.wake.notify_all();
        }
    }
}
