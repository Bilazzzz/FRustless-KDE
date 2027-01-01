# FRustless-KDE on Linux: development and testing

The target is **KDE Plasma 6 on Wayland**. Start with [installation](../README.md#install),
[the user guide](linux/USER_GUIDE.md), [architecture](../ARCHITECTURE.md) or
[troubleshooting](linux/TROUBLESHOOTING.md). This fork does not build a Windows host,
GNOME extension or layer-shell desktop. The scene formats still come from Wallpaper Engine.

## Build and test

Use `./install.sh --dry-run` to inspect the dependency plan. `./install.sh deps` installs
system packages; skip it if the distribution dependencies are already present.

```sh
cargo build --locked --release -p frame-ui -p frame-tools --features frame-tools/split-web
linux/qt/build.sh target/release
# On an authorized Plasma session, with Python Pillow:
linux/qt/build.sh target/quick-test --live-tests
python3 linux/scripts/test-native-manager.py target/quick-test/frustless-kde-quick
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --locked --workspace -- --test-threads=1
cargo test --locked -p frame-tools --features split-web -- --test-threads=1
linux/scripts/test-install.sh
```

The build creates `frame-ui`, `frame-tools` and `frustless-kde-web` in `target/release`.
Build the adjacent `frustless-kde-quick`, `frustless-kde-qt` and `frustless-kde-text` with the command above
before launching a Cargo build. The installer and native package scripts do this automatically.
Qt 6.4+, Qt Quick Controls and Layouts, Qt WebEngine Widgets, CMake and pkg-config are required. Install KF6 KIO and
KWindowSystem development packages for Plasma file dialogs and Wayland activation tokens.
`./install.sh install --no-deps` installs the manager, tools, web helper, Qt plugin and
desktop files. Installed commands: `frustless-kde` and `frustless-kde-tools`.
The split executables keep Qt WebEngine out of the manager, native scene and video workers. Never mix
an old helper with a new worker; use `linux/packaging/check-workers.sh "$HOME/.local"`
and `linux/packaging/check-plasma.sh "$HOME/.local"` after a local install.

## Desktop wallpapers on Plasma

Select the FRustless-KDE wallpaper type for each output. Confirm `probe-desktop` and
check the reported GPU adapter, API, target size, frame count and fallback shaders.
Do not attach two workers to the same desktop to compare builds. Quit from the tray
before an independent `run-wallpaper`. Restore the selected wallpaper after the test.
See [manual checks](linux/MANUAL_TESTS.md) and [measurements](BENCHMARKS.md).

For a manager counter audit, quit the previous manager and launch
`FRAME_TRACE_RESOURCES=1 frustless-kde` from a terminal. `resource_sample_us` on stderr
precedes the aggregate JSON. Fields at the root cover wallpaper trees; `total` includes
the manager. No samples should appear while hidden or unfocused. Do not add worker and
total values. Reopen normally to stop diagnostics. DRM per-client residency may include
the same physical allocation on more than one client. DEC is a separate engine.

Run `linux/scripts/test-va-texture.sh` with the appropriate hardware and media libraries.
`linux/scripts/web-live-test.sh /path/to/test.mp4` requires Plasma, Qt WebEngine, HTTPS test
tools and a local video; it presents temporary surfaces. For live desktop checks obtain
permission, protect the original profile and never terminate the compositor. Use dedicated
test buses for mock login and battery services, never the session or system bus in use.

## Headless CLI

| Command | Purpose |
| --- | --- |
| `render-scene` | Render a scene directory or PKG at a given time to PNG |
| `render-live2d` | Render a local Live2D model to PNG |
| `pkg-extract` | Extract PKG archives |
| `tex-to-png` | Decode supported TEX images |
| `shader-audit` | Translate and audit local Wallpaper Engine shaders |
| `compare` | Compare two PNGs and optionally generate a difference image |
| `list-library` | Discover Steam Workshop and local wallpaper projects |
| `scene-dump`, `show-config` | Inspect scene and application settings |

The Linux **Graphics API** preference (`graphics_api` in the profile) defaults to `vulkan`. When no hardware Vulkan device or initial surface is available it tries hardware OpenGL via EGL. Choosing `opengl` directly skips Vulkan. Use `--backend vulkan` or `--backend opengl` for one invocation of `run-scene`, `run-music`, `run-live2d`, `render-scene` or `render-live2d`. Check the actual `GPU` line; a Vulkan request can fall back. This does not select the video decoder, Qt WebEngine or Plasma backend. Software on CPU-only CI hosts requires `--allow-software` for the two off-screen rendering commands; it is not a desktop mode.

Minimal off-screen example (no desktop session or Wallpaper Engine assets needed):

```sh
scene_dir=$(mktemp -d)
cat > "$scene_dir/scene.json" <<'JSON'
{"general":{"orthogonalprojection":{"width":64,"height":64},"clearcolor":"0.1 0.2 0.3"},"objects":[]}
JSON
cargo run --locked -p frame-tools -- render-scene "$scene_dir" \
  --out "$scene_dir/frame.png" --size 64x64
```

Open `$scene_dir/frame.png` to inspect the result. For a real scene, pass a local
scene folder or PKG. Use `--we-assets <path>` or `FRAME_WE_ASSETS` for the
Wallpaper Engine assets directory when needed.
Do not distribute proprietary Wallpaper Engine assets or Workshop content.

## Paths

| Purpose | XDG base directory | Default path |
| --- | --- | --- |
| Settings | `XDG_CONFIG_HOME` | `$HOME/.config/frustless-kde/settings.json` |
| Catalog and downloads | `XDG_DATA_HOME` | `$HOME/.local/share/frustless-kde/{catalog,downloads}` |
| Caches | `XDG_CACHE_HOME` | `$HOME/.cache/frustless-kde/{thumbs,shader-cache,ui-webview,animated-webp}` |
| Logs | `XDG_STATE_HOME` | `$HOME/.local/state/frustless-kde/logs` |
| Start at login | `XDG_CONFIG_HOME` | `$HOME/.config/autostart/io.github.Bilazzzz.frustless_kde.Manager.desktop` |

Linux uses the default when the corresponding XDG variable is unset, empty
or relative.

Steam discovery checks `STEAM_PATH`, the XDG data directory's `Steam` folder,
`~/.local/share/Steam`, `~/.steam/steam`, `~/.steam/root` and the standard
Flatpak Steam data location. It reads `steamapps/libraryfolders.vdf` and
`config/libraryfolders.vdf` for additional libraries, including a separate
Workshop library. Explicit asset and library directory overrides are retained.

## Workers and diagnostics

| Command | Purpose |
| --- | --- |
| `run-wallpaper [id-or-title-or-path]` | Resolve a wallpaper (or the saved one) and run the matching runner; this is what the manager app starts |
| `run-stream <dir>` | YouTube stream wallpaper (`stream.json`), resolved with an external `yt-dlp` and played by `libmpv.so.2` |
| `probe-libmpv` | Print the loaded libmpv path and client API version |
| `probe-desktop` | Print the outputs, the selected backend and whether the Plasma host answers |
| `probe-audio [--seconds N]` | Check capture of the computer's audio output |
| `bench-video <video>` | Play on a real wallpaper window with hardware and software decoding and print statistics |

```sh
frustless-kde-tools probe-desktop
frustless-kde-tools run-wallpaper /path/to/wallpaper --monitor eDP-1
```

`--monitor` takes a connector name (`eDP-1`, `HDMI-A-1`); an unknown name is an
error that lists the connected ones. A default monitor saved in the settings
that is not connected (an undocked laptop, or settings written on Windows) is not
an error: `run-wallpaper` warns and covers the connected monitors. Ctrl+C, `SIGTERM` and `SIGHUP` stop a
worker cleanly with exit status 0. `--ready-event <name>` is signalled once the
first frame of a scene, Live2D, video, GIF, image or stream wallpaper is up, so
the manager can retire the previous worker without showing an empty desktop. A
stream that shows no frame within 8 seconds is signalled anyway, with a warning;
so is a video or image once at least one monitor shows a picture. A video, GIF or
image file that shows no picture at all (damaged, audio only, or a format
`libmpv` cannot decode) is an error: the worker exits with status 1 without
signalling the event.

Animated WebP is shown through the web view, because `libmpv` cannot decode it.
It therefore needs Qt WebEngine and uses more memory than other media, ignores
`--speed` and `--fps`, and keeps a copy of the file under
`$XDG_CACHE_HOME/frustless-kde/animated-webp/` that is not removed automatically.

`--span` shows one copy of the wallpaper per monitor and logs a warning; one
picture stretched over all monitors is not implemented on Linux.

If the compositor exits or crashes, the worker exits with status 1 and
`lost connection to the compositor`.

Workers write warnings and errors to stderr, with the fatal error last.
`FRAME_LOG` (or `RUST_LOG`) changes the level, for example `FRAME_LOG=debug`.

`run-stream` needs `yt-dlp` on `PATH` (Ubuntu: `sudo apt install yt-dlp`) or
`FRAME_YTDLP_PATH`. YouTube changes often, so a distribution's `yt-dlp` may be
too old; `pipx install yt-dlp` gives the current release.

Known limits of stream wallpapers on Linux:

- Stream addresses, playlist entries and segments are restricted to HTTPS as
  written, but redirects are not: an HTTPS server that redirects to plain HTTP,
  including a loopback address, is followed.
- TLS certificates are verified against the system CA bundle
  (`ca-certificates`). Without a bundle a stream does not start; a refused
  certificate is reported on stderr.
- With a proxy variable set (`http_proxy` or `https_proxy`), a playlist can also
  make the player send a tunnel (`CONNECT`) request to a host it names. FFmpeg
  itself only reads `http_proxy`.
- A stream that resolves but does not play is resolved again after 5 to 60
  seconds, and the worker exits with an error after six retries.
- `SIGKILL` of a worker also stops `yt-dlp` and its helper processes. A helper
  that moves itself to another process group or session is not covered.

Web wallpapers run in Qt WebEngine with separate per-project storage. Real pointer
forwarding is opt-in. A canvas waiting for its first movement may receive a neutral
position without a click or a real desktop coordinate. Do not disable the sandbox.

## Audio

Visualizers use PulseAudio or PipeWire with the PulseAudio service. They require an
output monitor, not a microphone. Keep the no-default-source fallback and pause paths.
`frustless-kde-tools probe-audio --seconds 5` checks capture when playback is active.
Music information comes from MPRIS. Ordinary videos use libmpv. For supported embedded
H.264 textures the optional VA-API path can retry a normal map or fall back to libmpv.

## Packaging

See [package commands](../README.md#packages) for Arch, RPM and DEB and
[Arch packaging](../linux/packaging/arch/README.md) for the PKGBUILD. Use the Linux CI
matrix for cross-distribution checks. A successful local build does not validate a foreign
distribution. Never trigger the release workflow as a build test.
