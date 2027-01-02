<p align="center">
  <img src="docs/assets/frustless-kde.svg" width="100%" alt="FRustless-KDE · Live wallpapers for Plasma 6 · Wayland" />
</p>
<p align="center">
  <a href="#install"><img src="https://img.shields.io/badge/Install-Linux-2088FF?style=for-the-badge&amp;logo=linux&amp;logoColor=white" alt="Install" /></a>
  <a href="COMPATIBILITY.md"><img src="https://img.shields.io/badge/Plasma_6-compatibility-1D99F3?style=for-the-badge&amp;logo=kde&amp;logoColor=white" alt="Compatibility" /></a>
  <a href="docs/BENCHMARKS.md"><img src="https://img.shields.io/badge/Vulkan-benchmarks-6F5CE7?style=for-the-badge&amp;logo=vulkan&amp;logoColor=white" alt="Benchmarks" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/GPL-3.0_only-118579?style=for-the-badge" alt="GPL-3.0-only" /></a>
</p>

<p align="center"><strong>English</strong> · <a href="README.ru.md">Русский</a></p>

# FRustless-KDE — live wallpapers for KDE Plasma 6

**FRustless-KDE** is a Linux fork of [frame-rust](https://github.com/aliumutidiz/frame-rust) for KDE Plasma 6 on Wayland. Play Wallpaper Engine scenes, local videos and web wallpapers directly on your Plasma desktop. You don't need to keep the Wallpaper Engine interface running to use an existing library.

We aim to preserve sharpness, animation, shaders and mouse interaction while reducing CPU, GPU and memory use. We compare builds at the same resolution and frame rate.

> **v1.0.0 release candidate.** No fork release has been published yet. Build from `main`. The inherited `v1.0.0` tag belongs to frame-rust, **not** this fork. [Test results](COMPATIBILITY.md) · [Known limitations](#known-limitations) · [Report an issue](https://github.com/Bilazzzz/FRustless-KDE/issues/new/choose)

### What's different from frame-rust?

| | FRustless-KDE |
|---|---|
| **Plasma integration** | A dedicated wallpaper type. A Qt module observes motion and left-button events without grabbing the keyboard or intercepting Plasma clicks. Web wallpaper clicks require separate permission. |
| **KDE manager** | Seven Qt Quick tabs, KIO file dialogs and KWindowSystem activation. No browser in the manager. Closing to the tray ends the window process without interrupting wallpapers. |
| **Camera and audio** | Separate controls for camera parallax and sound reaction. Visualizers analyze speaker output, not microphone input. |
| **Compatibility** | Steam folder IDs, conditional PNGs inside TEXB0004, legacy effects with `null` values, Fluid Simulation buffer swaps and image, MP4 and GIF imports from presets. |
| **Auto-pause** | KWin reports windows covering the desktop. Fullscreen apps and maximized windows with borders have separate pause controls. |
| **Lighting and text** | Point, directional and spot lights, distance fog and bloom in 3D scenes. System CJK font fallback and text blending against the background. |
| **Scene anti-aliasing** | Off · FXAA · MSAA 2× · 4× · 8×. Falls back to FXAA when necessary to keep effects active. |
| **Efficiency** | Native workers without Qt WebEngine, shared cover textures, partial text updates, compact masks and reused video, effect and particle refraction buffers. [Per-scene measurements](docs/BENCHMARKS.md) at matched resolution and FPS. |
| **Acceleration** | Vulkan by default, automatic fallback to OpenGL via EGL, or select OpenGL manually. Hardware video decoding via libmpv, Qt Wayland buffer import in Plasma. |
| **Monitoring** | Wallpaper CPU, GPU, RAM and VRAM in the bottom status bar, sampled only while the manager window is active. |
| **Installation** | Separate manager, workers, settings, caches, sockets, plugin and autostart. Update checks use [this repository](https://github.com/Bilazzzz/FRustless-KDE/releases) only. |

Selected [frame-rust 3.5.0](https://github.com/aliumutidiz/frame-rust/releases/tag/v3.5.0) features include Wallpaper Engine folder and playlist imports, per-wallpaper scaling, custom shortcuts and rendering changes. Plasma global shortcuts use the desktop portal. [See where visuals match and where they still differ →](COMPATIBILITY.md)

From [frame-rust 3.6.0](https://github.com/aliumutidiz/frame-rust/releases/tag/v3.6.0) we adapted multi-clip MDLA0007 animation parsing, 3D material ordering, display format negotiation and the Music disc animation. The fork keeps its Plasma host and input handling. The renderer can share depth storage with SSAO and defer private history buffers for hidden effects. [Measured impact and limits →](docs/BENCHMARKS.md)

**Monitor resolution.** The scene renderer follows Plasma’s physical output size at 100% render scale. On a resolution change it rebuilds the internal targets. For eligible still layers, the original filter runs once at load time and only its result stays in memory. This is not a 1080p cap: 4K output, animated filters and video keep their normal rendering paths. [Measurements and limits](docs/BENCHMARKS.md).

**Plasma pause and compatibility.** A maximized window with borders can leave a narrow gap below a panel. The KWin observer checks the usable area of that screen, not just fullscreen mode. Enable pause on maximized windows as well as fullscreen windows. The regular pause keeps GPU resources for a fast return.

**Native window.** The library uses a virtualized Qt Quick grid. Press Ctrl+V to import a clipboard image. Other selected changes from [frame-rust 3.9.0](https://github.com/aliumutidiz/frame-rust/releases/tag/v3.9.0) cover water effect coordinates, particles following individual parents, web preset files and Workshop folders created after startup. The former HTML interface is no longer installed. Some styling and control behavior differ.

**Quick controls.** Select a wallpaper and press **Ctrl+C**, use the ID button in the inspector or choose **Copy ID** in its menu. Text fields keep their normal copy shortcut. The Plasma tray includes **Previous Wallpaper** and **Recent Wallpapers** when history exists. Shuffle rounds survive restarts and media-only archives can import several items. These changes adapt selected parts of [frame-rust 3.9.1](https://github.com/aliumutidiz/frame-rust/releases/tag/v3.9.1).

**Library shortcuts.** Paste a Steam Workshop link into search to find the exact installed item, without a network request. **Shift+click** selects a range in the current sort order, **Ctrl+click** toggles individual cards. Right-clicking a selected card keeps the group. Add the selection to a folder or playlist; click again to remove it once **all** selected items belong to that list. Filed items hidden from All are still available in search and Favorites.

**Web and pause.** The unmodified digital clock template can use Qt OpenGL without a Chromium renderer. Edited pages, presets and custom flips or filters use WebEngine. To compare, start the manager with `FRUSTLESS_FORCE_WEBENGINE=1` after quitting the tray. The worker now verifies actual KWin reports and can replace an unresponsive observer. A reported failure after 3–4 hours is **not yet verified** over that duration.

Selected changes from [frame-rust 3.8.0](https://github.com/aliumutidiz/frame-rust/releases/tag/v3.8.0): zero-width downward fades, releasing paused scene audio output after about five seconds, and a Settings switch to hide Wallpaper Engine’s built-in collection from the library and playlists. It does not delete projects or cancel the current wallpaper. [Measurements on Plasma](docs/BENCHMARKS.md).

From [frame-rust 3.7.0](https://github.com/aliumutidiz/frame-rust/releases/tag/v3.7.0) we adapted camera parallax control, SceneScript colors for newly emitted particles, and single-pass light rays that extend beyond the original rectangle. We kept the existing rain physics. On Plasma, the worker can now re-register its KWin observer if the script is unloaded. [Tests and limits](COMPATIBILITY.md).

> **Why might KDE show a recording icon?** The visualizer reads a PipeWire/PulseAudio output monitor. KDE may represent this as a microphone. The stream closes when playback is idle. To disable spectrum capture, turn off **Settings → Audio → Wallpapers react to sound** and save. Playback and the separate other-app sound detector for auto-mute are unaffected.

<a id="install"></a>
## Install

**Requires Linux, KDE Plasma 6 on Wayland, Git and hardware Vulkan or OpenGL/EGL.** Tested locally on CachyOS (Arch Linux), Radeon RX 6650 XT. Use a clean checkout and run the installer as your **regular user**, not with `sudo`.

```bash
git clone https://github.com/Bilazzzz/FRustless-KDE.git
cd FRustless-KDE
./install.sh --dry-run      # inspect the plan without changes
./install.sh                # dependencies, Rust build and installation in ~/.local
```

The installer reads `/etc/os-release`: Arch/CachyOS/Manjaro (`pacman`), Fedora (`dnf`), Ubuntu, Linux Mint and Debian (`apt-get`). Only system dependencies require `sudo`. You'll need current stable Rust and Cargo. If neither `cargo` nor `rustup` is installed, the installer requests `rustup` from your distribution. Update an existing distro Rust toolchain yourself. The installer doesn't choose your GPU driver (e.g. `vulkan-radeon`/`mesa` on Arch), install Steam or download Wallpaper Engine. For video, check VA-API or the equivalent decoder for your driver.

**KDE dependencies.** The installer builds helpers using system Qt 6 (6.4 or later), Qt Quick Controls, Qt WebEngine and CMake. Arch packages include `qt6-declarative`, `qt6-webengine`, `kio` and `kwindowsystem`. If the distribution lacks KF6 development headers, Qt provides platform dialogs and window activation. The desktop still requires Plasma 6. GTK and WebKitGTK are no longer direct dependencies. System Qt libraries may still load GLib, GIO, Pango or GdkPixbuf; do not remove them manually. Upgrading from an older build? Use `./install.sh update` **with dependency installation**.

| From the checkout | Command |
|---|---|
| Install dependencies only | `./install.sh deps` |
| Build without system package changes, including on other distros with prerequisites installed | `./install.sh install --no-deps` |
| Fast-forward clean `main` from this fork and rebuild | `./install.sh update` or `./install.sh update --no-deps` |
| Remove only the local program files | `./install.sh uninstall` |

Quit the manager **from the tray** before updating. Before removal, also disable autostart and select another Plasma wallpaper type. The installer doesn't switch your desktop, delete your profile or library, change autostart or remove dependencies. To roll back, save your profile and previous commit, check it out separately and repeat the local install. All commands support `--dry-run`. Use your package manager to update or remove [native packages](#packages).

### First launch

1. Right-click the desktop → **Configure Desktop and Wallpaper** → wallpaper type **FRustless-KDE** → **Apply**. If the plugin is missing or was updated while Plasma was running, log out and back in.
2. Open **FRustless-KDE** from the application launcher or run `~/.local/bin/frustless-kde`. Select a wallpaper in the library and click **Apply**. Scenes using shared assets need your own Wallpaper Engine installation in Steam.
3. Check that render scale is **100%**. Under **Pause & Power**, enable fullscreen pause for games and maximized-window pause for regular apps. For CJK text we recommend Noto Sans CJK (`noto-fonts-cjk` on Arch, `fonts-noto-cjk` on Debian/Ubuntu). Don't start two wallpaper managers at login.

### Wallpaper resource usage

The bottom bar sums wallpaper workers and accessible child processes, excluding the manager and Plasma. **CPU**: 100% is the combined capacity of all logical CPUs (one fully busy thread on a 12-thread CPU is about 8.3%). **GPU**: DRM graphics engine time, not total card usage or video decoding. **RAM**: PSS with RSS fallback. **VRAM**: DRM resident memory. A dash means a second sample is pending or a counter is unavailable. Sampling runs at most once every two seconds while the window is active. Losing focus, minimizing or closing to tray stops sampling. No workers? The panel stays hidden.

Hover over the counters to compare **wallpapers** with **the entire app** (including the manager and its reachable helpers), process counts and **DEC** video decoding. Neither includes KWin, Plasma or unrelated processes. Shared buffers may be reported by more than one DRM client; this is not a physical card total. These figures are not directly comparable with Task Manager on Windows.

[Plasma library benchmark](docs/BENCHMARKS.md) · With the same wallpaper and library open, resident VRAM for the entire app fell from **805 to 383 MiB** on an RX 6650 XT. Only the manager’s decorative background uses a smaller blur surface. The desktop renderer and library cards retain their original resolution.

[Earlier measurements on 15 projects](docs/BENCHMARKS.md) · `3305612141` used 129.6 instead of 157.4 MiB resident VRAM with the same tested frames. Immutable filter chains run once; hidden private images can be restored from compressed source bytes when revealed. A canvas waiting for its first motion may receive a neutral position at its center, not a click or the real desktop cursor.

**Moving from a 3.4.0 test build to 1.0.0?** The fork has independent versioning. Upgrade manually using the same installation method; the old client won't offer a lower version number. Your settings are preserved. Arch, DEB and RPM use `epoch=1`: the package manager's `1:` prefix gives this series priority and isn't part of the app version.

<a id="packages"></a>
### Native packages (x86_64)

Until a release is approved, build on the target distribution. [Package CI](https://github.com/Bilazzzz/FRustless-KDE/actions/workflows/packages.yml) is designed to check builds, dependencies, installation and removal in containers **without publishing binaries**. This doesn't test a real desktop. Use current stable Rust and a Vulkan or OpenGL/EGL driver for your GPU.

| System | From the checkout | Install the local build |
|---|---|---|
| Fedora 44/45 | `sudo ./linux/scripts/fedora-build-deps.sh` → `./linux/packaging/build-rpm.sh` | `sudo dnf install ./dist/frustless-kde-*.rpm` |
| Ubuntu / Kubuntu 24.04, 26.04 · Debian 13 | `./linux/scripts/ci-build-deps.sh` → `./linux/packaging/build-deb.sh` | `sudo apt install ./dist/frustless-kde_*.deb` |
| Linux Mint 22.x | Same DEB steps on the Ubuntu 24.04 base; not separately tested on Mint | `sudo apt install ./dist/frustless-kde_*.deb` |
| Arch / CachyOS | `cd linux/packaging/arch` → `makepkg -si` (VCS build from GitHub) | Installed by `makepkg` |

Dependency scripts install system packages. **Do not build as root.** Build for the target OS version and use its Qt. Select only the intended file in `dist/`. Don't mix system packages and a `~/.local` install: a local plugin may override the system one. Use `/usr/bin` instead of `~/.local/bin`. Remove with `sudo apt remove frustless-kde` or `sudo dnf remove frustless-kde`.

> Desktop integration requires a **Plasma 6 Wayland** session. The Plasma 6 plugin won't run in stock Cinnamon, MATE, Xfce or Plasma 5 (including default Kubuntu 24.04). A DEB doesn't change your desktop environment. Other distros can build from source with equivalent dependencies.

### Vulkan or OpenGL?

**Settings → Quality & Performance → Graphics API → Save**. The manager restarts the wallpaper without changing scale, FPS, anti-aliasing or effects.

| Mode | Behavior |
|---|---|
| **Vulkan** · default | Tries Vulkan first, then OpenGL if it can't create a hardware device or initial Wayland surface. Retries Vulkan next launch. |
| **OpenGL** | Opens EGL on the wallpaper's Wayland connection without initializing Vulkan in the engine. OpenGL 4.6 Core (`radeonsi`) on the test Radeon. |

These are native backends of the shared **wgpu** renderer, not an OpenGL-to-Vulkan translation layer. The setting affects scenes, Music and Live2D, not KWin, Qt WebEngine or the video decoder. Without either hardware path the engine reports an error instead of running on the CPU. [Older GPUs have partial coverage](COMPATIBILITY.md). Compare [resource use](docs/BENCHMARKS.md) on your own wallpapers.

### Choosing anti-aliasing

**Settings → Quality & Performance → Scene anti-aliasing → Save**. Defaults to **Off**. This setting doesn't affect scale, standalone video or web pages.

| Mode | When to use it |
|---|---|
| Off | Sharp source textures without extra AA work. |
| FXAA | Inexpensive edge smoothing on the finished frame. May soften small text. |
| MSAA 2× / 4× / 8× | Geometry, particle and text edges. Try 4× first. Needs extra VRAM and can't restore missing source detail. |

If the format or driver doesn't support the sample count, or a scene needs planar reflections, FXAA keeps the effects enabled. SSAO now has a separate depth pass and can run with MSAA. Check the actual mode in the `Scene AA` line from `run-scene` or `AA` in the `render-scene --aa msaa4x` report. [RX 6650 XT results](docs/BENCHMARKS.md).

### Verify hardware acceleration

```bash
~/.local/bin/frustless-kde-tools probe-desktop
~/.local/bin/frustless-kde-tools show-config
```

The renderer creates temporary filter textures on demand. A clock can reuse its blur until the digits change, while video, rain and pointer effects keep updating. Translucent final filters now blend over the actual scene, including the built-in Clouds and Motion Blur previews. See [measurements and limitations](docs/BENCHMARKS.md).

**GPU memory.** A local effect can reuse a temporary texture for a mask when only one layer reads it. Private blur buffers for eligible hidden layers are released until first use. These optimizations preserve the render size, effects and input textures. [Measurements by scene](docs/BENCHMARKS.md) distinguish driver memory from renderer allocations.

**Filters and sorting.** Select a resolution, filter by **With sound**, or sort by **Size on disk**. Metadata is read on demand. The sound filter looks for tracks and audio assets, not music reactivity. Detection is approximate: an audio file may be present but unused. Resolution describes the source canvas or media file, not the render target.

**Local video.** On an unambiguous single AMD or Intel GPU, high-performance mode can use mpv’s VA-API path without first probing NVIDIA. Hybrid systems and explicit decoder overrides keep the previous policy. For local MP4 on that path, the decoder uses two hardware threads for sources up to 2560×1440 and one for exactly 3840×2160 (including portrait orientations). Cropped UHD and unrecognized sizes keep the original policy. The video keeps its original resolution, frame rate and color settings. [Plasma measurements, including frame drops](docs/BENCHMARKS.md).

**Embedded 4K video.** For eligible H.264 backgrounds displayed at half size on each axis, the Linux worker can decode with VA-API and scale with AVX2 Lanczos-3. Both Vulkan and OpenGL use the same frames. This optional path needs one recognized AMD or Intel GPU, AVX2 and matching FFmpeg libraries. The installer requests the build headers. Other configurations keep libmpv. Set `FRAME_NO_VA_TEXTURE=1` before launching to compare. [Measured CPU, GPU and memory trade-offs](docs/BENCHMARKS.md) · [Compatibility](COMPATIBILITY.md).

Look for `Backend: Plasma` and your monitor's physical size. For `run-scene`, check the `GPU` line (e.g. `RADV … Vulkan` or `radeonsi … Gl`, not `llvmpipe`). For video check `hwdec`, not just GPU activity. [DMA-BUF and reproducible benchmarks](docs/BENCHMARKS.md).

### Files and data

The installer places `frustless-kde-web` beside `frustless-kde-tools`. It runs **instead of** the regular worker for web wallpapers only. Don't launch it manually. Move the complete `lib/frustless-kde` directory, not just the CLI. `frustless-kde-quick` is the manager window. Only `frustless-kde-qt` uses Qt WebEngine for web wallpapers. WebGL on the tested AMD system uses hardware ANGLE, not direct OpenGL. `frustless-kde-text` renders Music track labels.

| Purpose | Default location |
|---|---|
| Manager and CLI | `~/.local/bin/frustless-kde`, `~/.local/bin/frustless-kde-tools` → `~/.local/lib/frustless-kde/` |
| Settings | `~/.config/frustless-kde/settings.json` |
| Cache and data | `~/.cache/frustless-kde/`, `~/.local/share/frustless-kde/` |
| Logs | `~/.local/state/frustless-kde/logs/` |
| Plugin | `~/.local/share/plasma/wallpapers/io.github.Bilazzzz.frustless_kde.wallpaper/` |
| Autostart | `~/.config/autostart/io.github.Bilazzzz.frustless_kde.Manager.desktop` |

XDG overrides take precedence. The Steam library is shared, not copied. To switch back, disable fork autostart, choose the previous wallpaper type and quit FRustless-KDE. Keep your original `frame-rust` data.

<a id="known-limitations"></a>
## What has been verified?

**Scene fidelity:** Pointer ribbons interpolate between input samples. Scripted fonts, Cyrillic fallback and width-aware ellipses work on media labels and their shadows. Lit perspective scenes can use local Wallpaper Engine SSAO shaders. This improves contact shading at additional GPU and VRAM cost; see [measurements](docs/BENCHMARKS.md). GE-Proton is a reference for testing, not a runtime dependency.

**Desktop coverage:** 73 projects started on the intermediate build (52 scenes, 7 presets, 11 VA-API videos, 3 web projects). The 512-card fixture exercises the tabs and four settings sections. The native manager saves RAM and VRAM. Complex WebEngine pages still have a higher RAM cost than WebKitGTK. Startup does not establish visual parity. [Compatibility](COMPATIBILITY.md) · [Measurements](docs/BENCHMARKS.md).

**Earlier AA check:** 35 projects × 2 APIs × 2 AA modes produced 140 nonblank frames. Compared with `29ad570`, 117 frames matched exactly in the first run and 120 in the repeated package check. All 140 preserved alpha in both runs. All 47 effect previews matched the previous fork on both APIs; disabling each effect in a test copy changed the image. That doesn't guarantee complete effect accuracy. A separate test covers first-frame refraction for a hidden layer and child emitter. The [compatibility matrix](COMPATIBILITY.md) distinguishes Wallpaper Engine comparisons from known discrepancies.

In a previous isolated KWin run, 51/51 projects produced output: **34 scenes, 11 videos, 5 presets and 1 web page**. Upstream started 49/51 by the same IDs. A rendered frame is not proof of visual parity. Two scenes still raise a script exception when their music player is disabled. The owner confirmed rendering and mouse interaction on one local scene on the desktop.

- Web wallpapers may see clicks on desktop **icons**. Only allow interaction for trusted pages. This module doesn't forward the keyboard.
- HDR, all multi-monitor setups, NVIDIA, Intel and visual parity for every scene remain unverified. Windows applications from Workshop can't run as Plasma wallpapers.
- [Compatibility](COMPATIBILITY.md) · [CPU, GPU, RAM and VRAM](docs/BENCHMARKS.md) · [Architecture](ARCHITECTURE.md) · [Developer guide](AGENTS.md) · [Handoff](HANDOFF.md) — technical reports in Russian.

---

**Based on** [aliumutidiz/frame-rust](https://github.com/aliumutidiz/frame-rust) and its contributors. **Fork:** [Bilazzzz](https://github.com/Bilazzzz). **AI contribution:** GPT 6.3 Astra (designation requested by the fork owner). [GPL-3.0-only](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.txt). Independent of KDE, Valve and Wallpaper Engine. No user wallpapers included.
