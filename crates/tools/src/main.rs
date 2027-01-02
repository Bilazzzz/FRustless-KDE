//! Developer CLI utilities (desktop embedding probes, GPU swapchain
//! benchmarks, Phase 1 animated color runner, Phase 2 video runner, and future format tools).

mod audio_owner;

mod linux;
mod live2d;
mod music;
mod own_music;
#[cfg(not(feature = "split-web"))]
mod phase3;
#[cfg(feature = "split-web")]
#[path = "web_exec.rs"]
mod phase3;
mod worker;
use worker::*;
mod phase4a;
mod phase4b;
mod phase5;
mod play_limit;
mod present_stall;

mod still_picture;
mod stream;
mod transition;

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use frame_audio::OtherAudioMonitor;
use frame_desktop_host::{
    DesktopHost, DesktopHostConfig, FullscreenPauseScope, PausePolicy, WallpaperWindow,
};

use frame_render::{
    AnimatedColorPipeline, GpuContext, GpuContextConfig, GpuPowerProfile,
    GraphicsBackendPreference, MonitorSurface,
};
use frame_scene::WallpaperProject;
use frame_video::{
    MpvLibrary, MpvRenderBackend, VideoPlayer, VideoPlayerConfig, VideoScaleMode,
    VideoScalingQuality,
};

/// Bind each player to its own output, including after monitor hotplug.
fn attach_video(
    lib: &Arc<MpvLibrary>,
    win: &WallpaperWindow,
    config: VideoPlayerConfig,
) -> frame_video::Result<VideoPlayer> {
    let config = VideoPlayerConfig {
        plasma_shm: win.plasma_shm_target(),
        ..config
    };
    let bounds = win.monitor().bounds;
    VideoPlayer::attach_to_window(lib, win, bounds.width(), bounds.height(), config)
}

fn main() -> ExitCode {
    // SAFETY: before logging or any worker threads, including standalone EGL playback.
    unsafe { frame_desktop_host::prepare_egl_process() };
    install_panic_hook();

    worker::linux::init_logging();

    // Lossy, so that a file name that is not Unicode is reported as missing instead of a panic.
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");

    let result = match cmd {
        "probe-desktop" => linux::cmd_probe_desktop(),

        "run-color" => cmd_run_color(&args[1..]),
        "run-video" => cmd_run_video(&args[1..]),
        "still-frame" => still_picture::cmd_still_frame(&args[1..]),
        "video-thumb" => cmd_video_thumb(&args[1..]),
        "run-stream" => stream::cmd_run_stream(&args[1..]),
        "probe-libmpv" => stream::cmd_probe_libmpv(&args[1..]),

        "bench-video" => linux::cmd_bench_video(&args[1..]),
        "pkg-extract" => phase4a::cmd_pkg_extract(&args[1..]),
        "tex-to-png" => phase4a::cmd_tex_to_png(&args[1..]),
        "scene-dump" => phase4a::cmd_scene_dump(&args[1..]),
        "shader-audit" => phase4a::cmd_shader_audit(&args[1..]),
        "render-scene" => phase4b::cmd_render_scene(&args[1..]),
        "compare" => phase4b::cmd_compare(&args[1..]),
        "run-scene" => phase4b::cmd_run_scene(&args[1..]),
        "render-live2d" => live2d::cmd_render_live2d(&args[1..]),
        "run-live2d" => live2d::cmd_run_live2d(&args[1..]),
        "run-music" => music::cmd_run_music(&args[1..]),
        "run-web" => phase3::cmd_run_web(&args[1..]),
        "test-web-shim" => phase3::cmd_test_web_shim(&args[1..]),
        "probe-audio" => cmd_probe_audio(&args[1..]),
        "list-library" => phase5::cmd_list_library(&args[1..]),
        "show-config" => phase5::cmd_show_config(&args[1..]),

        "run-wallpaper" => phase5::cmd_run_wallpaper(&args[1..]),

        "run-app" => Err(format!(
            "{cmd} is unsupported on this platform. {}",
            linux::APP_UNSUPPORTED
        )),
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => {
            eprintln!("Unknown subcommand: {other}");
            print_help();
            Err(format!("unknown command: {other}"))
        }
    };

    finish(result)
}

unsafe fn wallpaper_target(
    instance: &frame_render::Instance,
    window: &frame_desktop_host::WallpaperWindow,
) -> frame_render::Result<frame_render::WallpaperTarget> {
    if let Some(target) = window.plasma_shm_target() {
        return Ok(frame_render::WallpaperTarget::Plasma(target));
    }
    // SAFETY: As required by this function, the host outlives the surface.
    unsafe { GpuContext::create_surface_for_window(instance, window) }
        .map(frame_render::WallpaperTarget::Native)
}

struct RenderBundle {
    gpu: GpuContext,
    pipeline: AnimatedColorPipeline,
    surfaces: HashMap<String, MonitorSurface>,
}

impl RenderBundle {
    fn build(host: &DesktopHost, gpu_cfg: GpuContextConfig) -> Result<Self, String> {
        let windows = host.windows();
        let first_win = windows
            .first()
            .ok_or_else(|| "DesktopHost has no monitor windows".to_string())?;

        let instance = GpuContext::create_instance(gpu_cfg);
        // SAFETY: `RenderBundle` is always dropped before `DesktopHost` (and cleared on hotplug
        // before removed windows are dropped).
        let first_surface =
            unsafe { crate::wallpaper_target(&instance, first_win) }.map_err(|e| e.to_string())?;
        let gpu = GpuContext::new(instance, first_surface.compatible_surface(), gpu_cfg)
            .map_err(|e| e.to_string())?;
        let format = first_surface
            .color_format(
                &gpu,
                first_win.monitor().bounds.width(),
                first_win.monitor().bounds.height(),
            )
            .map_err(|e| e.to_string())?;
        let pipeline = AnimatedColorPipeline::new(gpu.device(), format);

        let mut surfaces = HashMap::with_capacity(windows.len());
        let first_ms = MonitorSurface::new(
            &gpu,
            &pipeline,
            first_surface,
            first_win.monitor().bounds.width(),
            first_win.monitor().bounds.height(),
            0,
        )
        .map_err(|e| e.to_string())?;
        surfaces.insert(first_win.monitor().device_name.clone(), first_ms);

        for (idx, win) in windows.iter().enumerate().skip(1) {
            // SAFETY: `surfaces` is strictly dropped before `host` drops its windows.
            let surf = unsafe { crate::wallpaper_target(gpu.instance(), win) }
                .map_err(|e| e.to_string())?;
            let ms = MonitorSurface::new(
                &gpu,
                &pipeline,
                surf,
                win.monitor().bounds.width(),
                win.monitor().bounds.height(),
                idx,
            )
            .map_err(|e| e.to_string())?;
            surfaces.insert(win.monitor().device_name.clone(), ms);
        }

        Ok(Self {
            gpu,
            pipeline,
            surfaces,
        })
    }

    fn sync_with_host(&mut self, host: &DesktopHost) -> Result<(), String> {
        let active_names: HashMap<&str, (usize, &WallpaperWindow)> = host
            .windows()
            .iter()
            .enumerate()
            .map(|(i, w)| (w.monitor().device_name.as_str(), (i, w)))
            .collect();

        self.surfaces
            .retain(|name, _| active_names.contains_key(name.as_str()));

        for (name, (idx, win)) in active_names {
            let w = win.monitor().bounds.width();
            let h = win.monitor().bounds.height();
            if let Some(ms) = self.surfaces.get_mut(name) {
                ms.resize(&self.gpu, w, h).map_err(|e| e.to_string())?;
            } else {
                // SAFETY: `self.surfaces` is cleared before `host` drops windows.
                let surf = unsafe { crate::wallpaper_target(self.gpu.instance(), win) }
                    .map_err(|e| e.to_string())?;
                let ms = MonitorSurface::new(&self.gpu, &self.pipeline, surf, w, h, idx)
                    .map_err(|e| e.to_string())?;
                self.surfaces.insert(name.to_string(), ms);
            }
        }
        Ok(())
    }
}

fn cmd_run_color(args: &[String]) -> Result<(), String> {
    let fps = parse_u64_flag(args, "--fps", 30).clamp(1, 240);
    let max_seconds = parse_opt_u64_flag(args, "--seconds");
    let synthetic = has_flag(args, "--synthetic");

    let fullscreen_scope = match parse_str_flag(args, "--pause-mode").unwrap_or("per-monitor") {
        "per-monitor" => FullscreenPauseScope::PerMonitor,
        "all" => FullscreenPauseScope::AllMonitors,
        other => {
            return Err(format!(
                "invalid --pause-mode `{other}` (use per-monitor|all)"
            ));
        }
    };

    let pause_policy = if has_flag(args, "--no-pause") || synthetic {
        PausePolicy::disabled()
    } else {
        PausePolicy {
            fullscreen_scope,
            ..PausePolicy::default()
        }
    };

    let stop = install_ctrlc_flag()?;

    let host_cfg = DesktopHostConfig {
        pause_policy,
        enable_raw_mouse_input: false,
        target_monitor: parse_str_flag(args, "--monitor").map(str::to_string),
        ..DesktopHostConfig::default()
    };
    let mut host =
        DesktopHost::new(host_cfg).map_err(|e| host_error(e, parse_str_flag(args, "--monitor")))?;

    let gpu_cfg = GpuContextConfig {
        backend: GraphicsBackendPreference::Vulkan,
        power_profile: GpuPowerProfile::LowPower,
        allow_software_fallback: true,
    };
    let mut bundle = RenderBundle::build(&host, gpu_cfg)?;

    println!(
        "FRustless-KDE Phase 1 animated wallpaper running ({} monitor(s), mode={:?}, adapter={} [{:?}], target={} FPS, initial_pause={:?}). Press Ctrl-C to stop.",
        host.windows().len(),
        host.embed_target().mode,
        bundle.gpu.summary().name,
        bundle.gpu.summary().device_type,
        fps,
        host.pause_states(),
    );

    let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);
    let pause_poll_interval = Duration::from_millis(500);
    let start = Instant::now();
    let mut last_pause_check = Instant::now();
    let mut rendered_frames: u64 = 0;
    let mut unpainted = unpainted_monitors(&host);
    let mut stalls = present_stall::PresentStalls::default();

    while !stop.load(Ordering::Acquire) {
        if let Some(secs) = max_seconds
            && start.elapsed() >= Duration::from_secs(secs)
        {
            break;
        }

        let frame_start = Instant::now();
        let check_pause = last_pause_check.elapsed() >= pause_poll_interval;
        if check_pause {
            last_pause_check = frame_start;
        }

        let events = host.poll_events(check_pause).map_err(|e| e.to_string())?;
        if events.quit_requested {
            break;
        }

        if !events.topology_diff.is_empty() {
            for lost in &events.topology_diff.removed {
                bundle.surfaces.remove(lost);
            }
            bundle.sync_with_host(&host)?;
            unpainted = unpainted_monitors(&host);
            owe_new_windows_a_frame(&mut unpainted, &events.topology_diff);
        }

        if bundle.gpu.is_device_lost() {
            println!("GPU device lost detected; recreating GPU context and swapchains...");
            drop(bundle);
            bundle = RenderBundle::build(&host, gpu_cfg)?;
        }

        if events.all_monitors_paused() && unpainted.is_empty() {
            // Zero GPU submission and kernel-level sleep when every monitor is paused.
            host.wait_for_events(250);
            continue;
        }

        let elapsed_sec = start.elapsed().as_secs_f32();
        let cursor = host.sample_cursor_now().cloned();

        for win in host.windows() {
            let name = &win.monitor().device_name;
            let paused = events.pause_states.get(name).is_some_and(|r| r.is_paused());
            if paused && !unpainted.contains(name) {
                continue;
            }
            let cursor_norm = cursor.as_ref().and_then(|c| {
                if c.monitor_device == *name {
                    Some(c.normalized_xy)
                } else {
                    None
                }
            });
            if let Some(surface) = bundle.surfaces.get(name) {
                let outcome = surface.render_animated_frame(
                    &bundle.gpu,
                    &bundle.pipeline,
                    elapsed_sec,
                    cursor_norm,
                );
                stalls.observe(name, &outcome);
                match outcome {
                    Ok(()) => {
                        unpainted.remove(name);
                    }
                    Err(err) => eprintln!("Render warning on {name}: {err}"),
                }
            }
        }
        if stalls.recover(&mut host, |name| {
            bundle.surfaces.remove(name);
        })? {
            bundle.sync_with_host(&host)?;
            unpainted = unpainted_monitors(&host);
        }
        rendered_frames += 1;

        let spent = frame_start.elapsed();
        if let Some(remaining) = frame_interval.checked_sub(spent) {
            let wait_ms = remaining.as_millis().min(u128::from(u32::MAX)) as u32;
            if wait_ms > 0 {
                host.wait_for_events(wait_ms);
            }
        }
    }

    // Strict drop ordering: GPU surfaces MUST drop before DesktopHost destroys Wayland windows!
    drop(bundle);
    drop(host);
    println!(
        "Stopped cleanly after {:.2}s ({rendered_frames} frame ticks). Desktop surface restored.",
        start.elapsed().as_secs_f32()
    );
    Ok(())
}

/// Monitors owed one frame even while paused: all of them at the start and after every monitor
/// change, because a new or resized Wayland surface shows nothing (or a stale picture) until it
/// is painted. Always empty on Windows, where the runners behave as before.
pub(crate) fn unpainted_monitors(host: &DesktopHost) -> std::collections::HashSet<String> {
    if !cfg!(target_os = "linux") {
        return std::collections::HashSet::new();
    }
    host.windows()
        .iter()
        .map(|w| w.monitor().device_name.clone())
        .collect()
}

/// How long a changed display is given to be drawn again before its memory is given back.
const DISPLAY_SETTLES: Duration = Duration::from_secs(4);

/// Called on every turn of a wallpaper's loop with whether the displays just changed, as they do
/// when a game takes the screen over. Drawing the wallpaper again pages back in what a pause had
/// given back, so a little later it is given back once more (#199).
pub(crate) fn trim_after_display_change(changed: bool) {
    thread_local!(static CHANGED_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) });
    let mut changed_at = CHANGED_AT.get();
    if trim_is_due(changed, Instant::now(), &mut changed_at) {
        frame_desktop_host::trim_process_working_set();
    }
    CHANGED_AT.set(changed_at);
}

/// Whether it is time for that, keeping in `changed_at` when the last change still to be
/// answered was. A further change starts the wait again.
fn trim_is_due(changed: bool, now: Instant, changed_at: &mut Option<Instant>) -> bool {
    if changed {
        *changed_at = Some(now);
    }
    let due = changed_at.is_some_and(|at| now.duration_since(at) >= DISPLAY_SETTLES);
    if due {
        *changed_at = None;
    }
    due
}

/// A window made while the wallpaper runs shows nothing until it is painted, paused or not.
pub(crate) fn owe_new_windows_a_frame(
    unpainted: &mut std::collections::HashSet<String>,
    diff: &frame_desktop_host::MonitorTopologyDiff,
) {
    unpainted.extend(diff.added.iter().map(|m| m.device_name.clone()));
}

fn resolve_video_input(raw_path: &str) -> Result<(PathBuf, Option<String>), String> {
    let path = Path::new(raw_path);
    if path.is_dir() {
        let project = WallpaperProject::load_or_infer_from_dir(path).ok_or_else(|| {
            format!(
                "no video or image file found in `{}` (and project.json is missing/unreadable)",
                path.display()
            )
        })?;
        let media_path = project
            .resolve_entry_path(path)
            .ok()
            .filter(|p| p.is_file())
            .or_else(|| {
                std::fs::read_dir(path)
                    .ok()?
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| {
                        p.is_file()
                            && !p
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.to_ascii_lowercase().starts_with("preview."))
                            && p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                                matches!(
                                    ext.to_ascii_lowercase().as_str(),
                                    "mp4"
                                        | "webm"
                                        | "mkv"
                                        | "mov"
                                        | "avi"
                                        | "m4v"
                                        | "wmv"
                                        | "gif"
                                        | "png"
                                        | "jpg"
                                        | "jpeg"
                                        | "webp"
                                )
                            })
                    })
            })
            .ok_or_else(|| {
                format!(
                    "video entry `{}` not found inside `{}`",
                    project.file,
                    path.display()
                )
            })?;
        Ok((media_path, Some(project.title)))
    } else {
        Ok((path.to_path_buf(), None))
    }
}

// Linux always uses the libmpv render API on EGL; only the decoder preference varies.
fn linux_video_backend_label(backend: MpvRenderBackend) -> &'static str {
    match backend {
        MpvRenderBackend::SoftwareFallback => "libmpv/EGL (hwdec=no)",
        _ => "libmpv/EGL (hardware decoding)",
    }
}

/// Called only for local MP4 on verified single-GPU Mesa performance profiles.
/// One thread saves a UHD surface queue, but raised GPU time on cropped UHD.
/// Limit that path to full 4K; preserve mpv's performance policy for unknown
/// or larger formats. HD needs a second thread to avoid startup drops.
fn mesa_video_preference(dimensions: Option<(u32, u32)>) -> frame_video::DecoderPreference {
    use frame_video::DecoderPreference::{MesaPerformance, Performance, Renderer};
    match dimensions {
        Some((3840, 2160) | (2160, 3840)) => Renderer,
        Some((w, h)) if w > 0 && h > 0 && w.max(h) <= 2560 && w.min(h) <= 1440 => MesaPerformance,
        _ => Performance,
    }
}

#[test]
fn compact_video_queue_is_for_full_uhd_in_either_orientation_only() {
    use frame_video::DecoderPreference::{MesaPerformance, Performance, Renderer};
    for dimensions in [(3840, 2160), (2160, 3840)] {
        assert_eq!(mesa_video_preference(Some(dimensions)), Renderer);
    }
    for dimensions in [(1920, 1080), (2560, 1440), (1440, 2560)] {
        assert_eq!(mesa_video_preference(Some(dimensions)), MesaPerformance);
    }
    for dimensions in [
        None,
        Some((0, 0)),
        Some((3840, 2158)),
        Some((3840, 1080)),
        Some((7680, 4320)),
    ] {
        assert_eq!(mesa_video_preference(dimensions), Performance);
    }
}

fn cmd_run_video(args: &[String]) -> Result<(), String> {
    let input = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| "missing <video-or-project-dir> argument for `run-video`".to_string())?;
    let input_path = Path::new(input);
    if frame_scene::is_stream_wallpaper_dir(input_path)
        || input_path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(frame_scene::STREAM_MANIFEST_FILE))
    {
        return stream::cmd_run_stream(args);
    }
    let flag_args = &args[1..];

    let (media_path, project_title) = resolve_video_input(input)?;
    if !media_path.is_file() {
        return Err(format!(
            "video media file not found: `{}`",
            media_path.display()
        ));
    }

    let scale_str = parse_str_flag(flag_args, "--scale").unwrap_or("fill");
    let scale_mode = VideoScaleMode::parse(scale_str)
        .ok_or_else(|| format!("invalid --scale `{scale_str}` (use fill|fit|stretch|center)"))?;

    if linux::is_animated_webp(&media_path) {
        let page = linux::animated_webp_page(&media_path, scale_str)?;
        let mut web_args = vec![page.to_string_lossy().into_owned()];
        web_args.extend_from_slice(flag_args);
        return phase3::cmd_run_web(&web_args);
    }

    if has_flag(flag_args, "--high-perf")
        && media_path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
        && frame_desktop_host::only_mesa_video_device()
    {
        frame_video::set_decoder_preference(mesa_video_preference(frame_scene::video_dimensions(
            &media_path,
        )));
    }

    let backend_str = parse_str_flag(flag_args, "--backend").unwrap_or("auto");
    let backend = MpvRenderBackend::parse(backend_str)
        .ok_or_else(|| format!("invalid --backend `{backend_str}` (use auto|hardware|software)"))?;

    let volume = parse_str_flag(flag_args, "--volume")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(50.0);
    let speed = parse_str_flag(flag_args, "--speed")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(1.0);
    let muted = !has_flag(flag_args, "--unmute");
    let mpv_dll = parse_str_flag(flag_args, "--mpv-dll").map(Path::new);
    let d3d11_adapter = parse_str_flag(flag_args, "--adapter").map(str::to_string);
    let max_seconds = parse_opt_u64_flag(flag_args, "--seconds");
    let synthetic = has_flag(flag_args, "--synthetic");

    let fullscreen_scope = match parse_str_flag(flag_args, "--pause-mode").unwrap_or("per-monitor")
    {
        "per-monitor" => FullscreenPauseScope::PerMonitor,
        "all" => FullscreenPauseScope::AllMonitors,
        other => {
            return Err(format!(
                "invalid --pause-mode `{other}` (use per-monitor|all)"
            ));
        }
    };
    let saved_settings =
        frame_scene::AppSettings::load_or_default(&frame_scene::AppSettings::default_path())
            .unwrap_or_default();
    let display_ov = saved_settings.display_override_for_path(Path::new(input));
    // Without a pin libmpv takes the default adapter, often the discrete GPU (#114).

    // Only Qt WebEngine takes a CSS filter / transform. libmpv gets the same settings as its own properties.

    let pause_policy = if has_flag(flag_args, "--no-pause") || synthetic {
        PausePolicy::disabled()
    } else {
        build_pause_policy(&saved_settings, fullscreen_scope)
    };
    let watch_other_audio = !muted && !synthetic && saved_settings.mute_on_other_audio;

    let ready_event = parse_str_flag(flag_args, "--ready-event").map(str::to_string);
    let span_all = has_flag(flag_args, "--span");

    let stop = install_ctrlc_flag()?;

    // Keep `libmpv` windows visible from creation (`start_hidden: false`): `vo=gpu-next` +
    // `d3d11-flip=yes` can stall/freeze on NVIDIA drivers when attached to an initially hidden
    // embedded Wayland surface and revealed later (#91). The UI supervisor terminates any displaced worker
    // before spawning a new `libmpv` worker so there is no overlap flash.
    let mut host = DesktopHost::new(DesktopHostConfig {
        pause_policy,
        enable_raw_mouse_input: false,
        target_monitor: parse_str_flag(flag_args, "--monitor").map(str::to_string),
        start_hidden: false,
        span_all_monitors: span_all,
    })
    .map_err(|e| host_error(e, parse_str_flag(flag_args, "--monitor")))?;
    let mut transition = crate::transition::Transition::show(flag_args, &host);

    let scaling_quality = if has_flag(flag_args, "--fast-scaling") {
        VideoScalingQuality::Fast
    } else if has_flag(flag_args, "--hq-scaling")
        || saved_settings.quality_preset.eq_ignore_ascii_case("ultra")
    {
        VideoScalingQuality::High
    } else {
        VideoScalingQuality::Fast
    };

    // Every player starts muted; the loop unmutes the one that carries the sound.
    let player_cfg = VideoPlayerConfig {
        backend,
        scale_mode,
        scaling_quality,
        muted: true,
        volume,
        speed,
        brightness: ((display_ov.brightness - 1.0) * 100.0) as f64,
        contrast: ((display_ov.contrast - 1.0) * 100.0) as f64,
        saturation: ((display_ov.saturation - 1.0) * 100.0) as f64,
        hue: (display_ov.hue / 1.8) as f64,
        gamma: ((display_ov.gamma - 1.0) * 100.0) as f64,
        flip_x: display_ov.flip_x,
        flip_y: display_ov.flip_y,
        position: (display_ov.position_x, display_ov.position_y),
        zoom: display_ov.zoom,
        // A video that is to play once must be able to reach its end.
        loop_file: display_ov.stop_after != Some(0),
        d3d11_adapter,
        ..VideoPlayerConfig::default()
    };

    // A picture that never changes needs no player in memory.
    if mpv_dll.is_none()
        && still_picture::suits(&media_path, &player_cfg)
        && let Some(pictures) = still_picture::Pictures::draw(&host, &media_path, scale_str)
    {
        let music = own_music::OwnMusic::start(flag_args, muted || synthetic);
        let session = still_picture::Session {
            stop: &stop,
            max_seconds,
            ready_event: ready_event.as_deref(),
            other_audio: (watch_other_audio && music.is_some()).then(start_other_audio_monitor),
            music,
            muted,
        };
        return pictures.run(&mut host, session);
    }
    // On Plasma libmpv plays videos, GIFs and all other pictures.
    let mpv_lib = MpvLibrary::load(mpv_dll).map_err(|e| e.to_string())?;

    let mut players: HashMap<String, VideoPlayer> = HashMap::new();
    // Plasma surfaces own independent players and can pause separately.
    for win in host.windows() {
        let player =
            crate::attach_video(&mpv_lib, win, player_cfg.clone()).map_err(|e| e.to_string())?;

        player.load_file(&media_path).map_err(|e| e.to_string())?;
        players.insert(win.monitor().device_name.clone(), player);
    }

    let (api_maj, api_min) = mpv_lib.api_version();

    let backend_label = linux_video_backend_label(backend);
    println!(
        "FRustless-KDE Phase 2 video wallpaper running ({} monitor(s), title={:?}, media=`{}`, libmpv {}.{} from `{}`, backend={}, scale={:?}). Press Ctrl-C to stop.",
        players.len(),
        project_title.as_deref().unwrap_or("<direct file>"),
        media_path.display(),
        api_maj,
        api_min,
        mpv_lib.loaded_path().display(),
        backend_label,
        scale_mode,
    );

    // Linux windows map with their first frame (see below), so they are revealed right away.
    if ready_event.is_some() {
        host.reveal_windows();
    }

    // Linux windows map with their first frame, so the ready event waits for it.
    let mut first_frame = linux::FirstFrameGate::new(ready_event.clone(), &media_path);
    frame_desktop_host::lower_process_priority_below_normal();

    let mut other_audio_mon = watch_other_audio.then(start_other_audio_monitor);
    let start = Instant::now();
    let pause_poll_interval = Duration::from_millis(500);
    let mut last_pause_check = Instant::now();
    let mut logged_stats = false;
    let mut was_all_paused = false;
    let mut trimmed_after_load = false;
    let mut audio_owner = audio_owner::AudioOwner::default();
    let mut own_music = own_music::OwnMusic::start(flag_args, muted || synthetic);

    let mut limits: HashMap<String, play_limit::PlayLimit> = HashMap::new();
    let mut finished: std::collections::HashSet<String> = std::collections::HashSet::new();
    // The manager's replay shortcut rewinds these players; a new process would blink.

    while !stop.load(Ordering::Acquire) {
        transition.tick();
        if let Some(secs) = max_seconds
            && start.elapsed() >= Duration::from_secs(secs)
        {
            break;
        }

        let check_pause = last_pause_check.elapsed() >= pause_poll_interval;
        if check_pause {
            last_pause_check = Instant::now();
        }

        let events = host.poll_events(check_pause).map_err(|e| e.to_string())?;
        crate::trim_after_display_change(!events.topology_diff.is_empty());
        if events.quit_requested {
            break;
        }

        if !events.topology_diff.is_empty() {
            for removed in &events.topology_diff.removed {
                players.remove(removed);
            }
            for updated in &events.topology_diff.updated {
                if let (Some(player), Some(win)) = (
                    players.get(&updated.device_name),
                    host.windows()
                        .iter()
                        .find(|w| w.monitor().device_name == updated.device_name),
                ) {
                    player.resize(win.monitor().bounds.width(), win.monitor().bounds.height());
                }
            }
            for added in &events.topology_diff.added {
                if let Some(win) = host
                    .windows()
                    .iter()
                    .find(|w| w.monitor().device_name == added.device_name)
                {
                    let player = crate::attach_video(&mpv_lib, win, player_cfg.clone())
                        .map_err(|e| e.to_string())?;

                    player.load_file(&media_path).map_err(|e| e.to_string())?;
                    players.insert(added.device_name.clone(), player);
                }
            }
        }

        let other_audio_active = other_audio_mon
            .as_ref()
            .is_some_and(OtherAudioMonitor::is_other_app_playing);
        let eff_muted = muted || events.app_rule_mute || other_audio_active;
        first_frame.poll(&players)?;
        let is_paused = |name: &str| events.pause_states.get(name).is_some_and(|r| r.is_paused());
        let audible = audio_owner.update(
            host.windows(),
            |name| players.contains_key(name),
            |name| is_paused(name),
        );

        for (name, player) in &mut players {
            let _ = player.drain_events();
            let mut should_pause = is_paused(name);
            if let Some(seconds) = display_ov.stop_after {
                let position = play_limit::Position {
                    at_end: player.eof_reached(),
                    secs: player.position_secs(),
                    length: player.duration_secs(),
                };
                match limits.entry(name.clone()).or_default().update(
                    seconds,
                    Instant::now(),
                    should_pause,
                    position,
                ) {
                    play_limit::Step::Play => {}
                    play_limit::Step::PlayToEnd => {
                        let _ = player.set_looping(false);
                    }
                    play_limit::Step::Stop => {
                        finished.insert(name.clone());
                        should_pause = true;
                    }
                }
            }
            if let Err(err) = player.set_paused(should_pause) {
                eprintln!("Pause update warning on {name}: {err}");
            }
            // Added music plays instead of the video's own sound.
            let _ = player
                .set_muted(own_music.is_some() || eff_muted || audible != Some(name.as_str()));
        }
        if let Some(music) = own_music.as_mut() {
            music.update(events.all_monitors_paused(), eff_muted);
        }

        // A video that stops moving is built again, which pause and play did by hand (#91).

        if !logged_stats && start.elapsed() >= Duration::from_millis(1200) {
            logged_stats = true;
            for (name, player) in &players {
                let st = player.query_stats();
                println!(
                    "  [{name}] vo={:?} hwdec={:?} size={:?}x{:?} fps={:?} dropped={:?}",
                    st.active_vo,
                    st.active_hwdec,
                    st.video_width,
                    st.video_height,
                    st.estimated_fps,
                    st.dropped_frames,
                );
            }
        }

        // Once the player is up, pages only loading used are given back, as the other workers
        // do (#126).
        if !trimmed_after_load && start.elapsed() >= Duration::from_secs(4) {
            trimmed_after_load = true;
            frame_desktop_host::trim_process_working_set();
        }
        if events.all_monitors_paused() {
            if !was_all_paused {
                was_all_paused = true;
                frame_desktop_host::trim_process_working_set();
            }
        } else {
            was_all_paused = false;
        }

        // Video decoding/presentation runs on mpv's own GPU thread; host thread sleeps
        // cleanly in the OS kernel with ~0.0% CPU usage!

        host.wait_for_events(if first_frame.pending() { 20 } else { 500 });
    }

    if let Some(ref mut mon) = other_audio_mon {
        mon.stop();
    }
    // Bounded benchmark runs only. Keep normal playback free of stats polling.
    if max_seconds.is_some() {
        for (name, player) in &players {
            let stats = player.query_stats();
            let [decode, delayed, mistimed] = player.late_frames();
            println!(
                "  [{name}] final hwdec={:?} dropped={:?} decoder_dropped={decode:?} delayed={delayed:?} mistimed={mistimed:?}",
                stats.active_hwdec, stats.dropped_frames
            );
        }
    }
    // The EGL surfaces on the render threads must not outlive their Wayland windows.
    drop(players);
    drop(host);
    println!(
        "Stopped video wallpaper cleanly after {:.2}s. Desktop surface restored.",
        start.elapsed().as_secs_f32()
    );
    Ok(())
}

fn cmd_probe_audio(args: &[String]) -> Result<(), String> {
    let seconds = parse_u64_flag(args, "--seconds", 2).clamp(1, 30);
    let mut cap = frame_audio::WasapiLoopbackCapture::start();
    let start = Instant::now();
    let mut max_peak = 0.0f32;
    let mut ticks = 0u32;

    println!("Probing PulseAudio/PipeWire loopback audio for {seconds}s...");
    while start.elapsed() < Duration::from_secs(seconds) {
        thread::sleep(Duration::from_millis(200));
        let snap = cap.snapshot();
        max_peak = max_peak.max(snap.peak);
        let (l16, r16) = snap.downsample_16();
        let l_avg: f32 = l16.iter().sum::<f32>() / 16.0;
        let r_avg: f32 = r16.iter().sum::<f32>() / 16.0;
        ticks += 1;
        println!(
            "  [{:2}] peak={:.4}  L_avg={:.4}  R_avg={:.4}  silent={}",
            ticks,
            snap.peak,
            l_avg,
            r_avg,
            snap.is_silent()
        );
    }
    cap.stop();
    println!("Loopback probe complete: ticks={ticks}, max_peak={max_peak:.4}");

    Ok(())
}

fn cmd_video_thumb(args: &[String]) -> Result<(), String> {
    let input = args
        .first()
        .map(PathBuf::from)
        .ok_or_else(|| "usage: frame-tools video-thumb <video-path> <output-jpg>".to_string())?;
    let output = args.get(1).map(PathBuf::from).ok_or_else(|| {
        "usage: frame-tools video-thumb <video-path> <output-jpg> [--max-width N]".to_string()
    })?;
    let max_width = parse_u64_flag(&args[2..], "--max-width", 480) as u32;
    let is_png = output
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !input.is_file() {
        return Err(format!("video input not found: {}", input.display()));
    }

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = TempDirGuard(
        std::env::temp_dir().join(format!("frame_vthumb_{}_{nanos}", std::process::id())),
    );
    std::fs::create_dir_all(&tmp_dir.0).map_err(|e| format!("failed to create temp dir: {e}"))?;

    let lib = MpvLibrary::load(None).map_err(|e| format!("failed to load libmpv: {e}"))?;
    let handle = lib
        .create_handle()
        .map_err(|e| format!("failed to create mpv handle: {e}"))?;

    for (opt, val) in [
        ("config", "no"),
        ("terminal", "no"),
        ("msg-level", "all=no"),
        ("audio", "no"),
        ("sub", "no"),
        ("ytdl", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("hwdec", "no"),
        ("vo", "image"),
        ("vo-image-format", if is_png { "png" } else { "jpg" }),
        (
            "vo-image-jpeg-quality",
            if max_width == 0 || max_width >= 1080 {
                "95"
            } else {
                "84"
            },
        ),
        ("frames", "1"),
        ("start", "0"),
    ] {
        handle
            .set_option_string(opt, val)
            .map_err(|e| format!("mpv option {opt}={val} failed: {e}"))?;
    }
    let outdir_str = tmp_dir.0.to_string_lossy().into_owned();
    handle
        .set_option_string("vo-image-outdir", &outdir_str)
        .map_err(|e| format!("mpv option vo-image-outdir failed: {e}"))?;
    // Best-effort downscale inside FFmpeg swscale so library covers write a compact JPEG,
    // while `--max-width 0` preserves native full resolution for static desktop/lockscreen stills.
    if max_width > 0 {
        let vf = format!("scale={max_width}:-2");
        let _ = handle.set_option_string("vf", &vf);
    }

    handle
        .initialize()
        .map_err(|e| format!("mpv_initialize failed: {e}"))?;
    let input_str = input.to_string_lossy().into_owned();
    handle
        .command(&["loadfile", &input_str, "replace"])
        .map_err(|e| format!("mpv loadfile failed: {e}"))?;

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut finished = false;
    while Instant::now() < deadline {
        for ev in handle.drain_events_detailed() {
            match ev {
                frame_video::MpvEventKind::EndFile { .. } | frame_video::MpvEventKind::Shutdown => {
                    finished = true;
                }
                _ => {}
            }
        }
        if finished {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    drop(handle);

    let generated = std::fs::read_dir(&tmp_dir.0)
        .map_err(|e| format!("failed to read temp dir: {e}"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("jpg")
                    || e.eq_ignore_ascii_case("jpeg")
                    || e.eq_ignore_ascii_case("png")
            })
        })
        .ok_or_else(|| "libmpv produced no cover image frame".to_string())?;

    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let bytes = std::fs::read(&generated)
        .map_err(|e| format!("failed to read generated cover frame: {e}"))?;
    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err("generated cover frame is not a valid JPEG".to_string());
    }
    std::fs::write(&output, &bytes)
        .map_err(|e| format!("failed to write output thumbnail {}: {e}", output.display()))?;
    Ok(())
}

fn print_help() {
    eprintln!(
        "Usage: frame-tools <command> [options] (experimental Linux support)
        Headless commands:
          render-scene <in> --out <png> [--allow-software] [--backend vulkan|opengl] [--aa off|fxaa|msaa2x|msaa4x|msaa8x] [--size WxH] [--time SEC] [--we-assets <path>]
          render-live2d <model3-or-dir> --out <png> [--backend vulkan|opengl] [--allow-software] [--width N] [--height N] [--time SEC]
          pkg-extract <pkg> <out-dir>
          tex-to-png <in> <out-dir>
          scene-dump <in>
          shader-audit [we-assets]
          compare <ref> <cand> [--diff-out <png>]
          list-library [--extra-dir <path>] [--type <kind>] [--we-assets <path>]
          show-config [--config <path>]
          video-thumb <video> <out.jpg>
          probe-libmpv [--mpv-dll <path>]
        Desktop commands (Wayland, see docs/linux.md):
          run-wallpaper [id-or-title-or-path] [--monitor NAME] [--fps N] [--volume 0..100] [--mute|--unmute] [--high-perf] [--we-assets <path>] [--config <path>] [--save] [--seconds N] [--interactive|--no-interactive]
          run-color [--fps N] [--seconds N] [--monitor NAME] [--no-pause]
          run-scene <scene-dir-or-pkg> [--backend vulkan|opengl] [--fps N] [--seconds N] [--monitor NAME] [--we-assets <path>] [--no-pause] [--high-perf] [--mute] [--volume 0..100]
          run-live2d <model3-or-dir> [--backend vulkan|opengl] [--fps N] [--seconds N] [--monitor NAME] [--high-perf] [--no-pause] [--no-tray]
          run-music [--backend vulkan|opengl] [--source all|spotify|apple_music] [--fps N] [--seconds N] [--monitor NAME] [--no-visualizer] [--viz-style bars|mirror|wave] [--backdrop blur|gradient|minimal] [--exclude-browsers]
          run-video <video-gif-image-or-project-dir> [--seconds N] [--monitor NAME] [--scale fill|fit|stretch|center] [--backend software] [--unmute] [--volume 0..100] [--no-pause]
          run-stream <stream-project-dir> [--monitor NAME] [--unmute] [--seconds N] (needs yt-dlp)
          run-web <web-dir-or-html> [--fps N] [--seconds N] [--monitor NAME] [--no-pause] [--interactive|--no-interactive]
          test-web-shim [--seconds N]
          probe-desktop
          bench-video <video> [--seconds N] [--monitor NAME]
        Diagnostics:
          probe-audio [--seconds N]
        Unsupported commands:
          run-app"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_given_back_once_a_changed_display_has_settled() {
        let start = Instant::now();
        let mut changed_at = None;
        assert!(!trim_is_due(false, start, &mut changed_at));
        assert!(!trim_is_due(true, start, &mut changed_at));
        assert!(!trim_is_due(
            false,
            start + DISPLAY_SETTLES / 2,
            &mut changed_at
        ));
        // Another change starts the wait again.
        assert!(!trim_is_due(true, start + DISPLAY_SETTLES, &mut changed_at));
        assert!(trim_is_due(
            false,
            start + DISPLAY_SETTLES * 2,
            &mut changed_at
        ));
        assert!(!trim_is_due(
            false,
            start + DISPLAY_SETTLES * 4,
            &mut changed_at
        ));
    }

    #[test]
    fn linux_video_diagnostics_describe_egl_and_decoder_preference() {
        assert_eq!(
            linux_video_backend_label(MpvRenderBackend::default()),
            "libmpv/EGL (hardware decoding)"
        );
        assert_eq!(
            linux_video_backend_label(MpvRenderBackend::SoftwareFallback),
            "libmpv/EGL (hwdec=no)"
        );
    }

    #[test]
    fn cli_flag_parsing_works() {
        let args = vec![
            "--seconds".to_string(),
            "5".to_string(),
            "--backend".to_string(),
            "vulkan".to_string(),
            "--synthetic".to_string(),
        ];
        assert_eq!(parse_u64_flag(&args, "--seconds", 2), 5);
        assert_eq!(parse_opt_u64_flag(&args, "--seconds"), Some(5));
        assert_eq!(parse_opt_u64_flag(&args, "--fps"), None);
        assert_eq!(parse_str_flag(&args, "--backend"), Some("vulkan"));
        assert!(has_flag(&args, "--synthetic"));
        assert!(!has_flag(&args, "--missing"));
    }
}
