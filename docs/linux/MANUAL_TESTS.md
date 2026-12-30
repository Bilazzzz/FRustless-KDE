# Plasma 6 / Wayland acceptance tests

Use the real Plasma session for reported desktop results. Get permission before switching
the wallpaper, preserve the settings, use short-lived processes, and restore the initial selection.
Use a temporary prefix for install/uninstall checks. Never test a release by publishing it.

1. Run [build and test commands](../linux.md). Record commit, distribution, Plasma, monitor sizes,
   fractional scale, render API/driver, FPS, AA, sound and pause policy. Watch for fallback shaders.
2. Check the Qt plugin on each output, pointer motion, click and release, fractional scaling,
   a display mode change and return. Check both hardware APIs. Do not equate SHM and DMA-BUF.
3. Measure worker and children after warm-up; compare against the manager total in the tooltip.
   Hide the window and verify sampling stops. Check fullscreen and framed maximized windows
   with a transparent top panel: rendered frames and decoder activity should stop on the covered
   output and resume when restored. Repeat for multiple monitors, lock/unlock and manual pause.
4. For web content verify sandboxing, a canvas waiting for motion, ordinary pages, no synthetic click,
   permitted drag and release. Do not assume web helper processes have zero memory cost.
5. Save measurements without private project data in [benchmarks](../BENCHMARKS.md).

## Wallpapers and library

| Check | Expected |
| --- | --- |
| Video, GIF, animated WebP, picture, web, scene, Live2D, stream | Each shows behind windows and desktop icons |
| Browse Folder: preview, tick, **Add … to library** | Only ticked items are added; nothing is copied |
| Import file, archive, folder; Link Library Folder; rescan | As in the [user guide](USER_GUIDE.md#add-wallpapers) |
| Drag and drop from the Files app | One file imports; a folder or several files open the picker |
| Each Discover source: search, page, download (Wallsflow: browse only) | Works or shows a clear error |
| Wallpaper properties, alignment, speed, volume | Change the running wallpaper |
| **Color & Tone** on a scene, video and web wallpaper | Change the running wallpaper; **Reset** restores it |
| Hide a wallpaper that plays on one display, then **Restore All** in Settings | Only that display stops; the item comes back |

## Displays (use real monitors when you can)

| Check | Expected |
| --- | --- |
| Different wallpaper on each display | Each keeps its own |
| Default display = All Displays, then **All Displays** / **Clone** | Every display shows it |
| Default display = one display, then **All Displays** / **Clone** | Every display shows it, also after quitting and reopening |
| Vertical and mixed-scale displays | Full coverage, correct size |
| Unplug and plug a display; change layout in **Arrange displays…** | Wallpapers follow, for each wallpaper type, also while paused |

## Behaviour

| Check | Expected |
| --- | --- |
| Maximize, fullscreen, minimize, Show Desktop | Pauses only for maximized or fullscreen, on that display |
| Lock and unlock; suspend and resume | Pauses and comes back |
| Power saver on battery; pause on battery | Follows the settings |
| Application rules | Pause, keep running, mute |
| Hybrid laptop, video wallpaper, VA-API driver installed | `hwdec` is `vaapi`; `nvidia-smi` does not list `frame-tools` |
| Hybrid laptop without the VA-API driver | `hwdec` is `no`, one warning names the package; NVIDIA unused |
| Hybrid laptop, scene or Live2D wallpaper, low power | `frame-tools` holds no `/dev/nvidia*` handle |
| Video, web and stream on several displays, sound on; maximize a window on the audible one | One audible display; the sound moves to a display that still plays |
| NVIDIA-only system, or high performance mode | `hwdec` is `nvdec` or `nvdec-copy` |
| Sound; same wallpaper on two displays; mute when another app plays | One sound source; no self-mute |
| Rotation with and without a playlist | Changes at the chosen interval |
| A playlist and interval of its own on each display, **Next** on one, **Off (Manual)** | Each display follows its own; **Off** never changes |
| Tray menu; close window; quit | Wallpaper keeps running after close; quit stops it |
| Start at login, reboot | App starts in the tray with the saved wallpaper |
| Upgrade the `.deb`, log out and in | Settings kept; extension still on |
| `sudo apt remove frustless-kde` | Programs and extension gone; user folders stay |

## Try on desktop

| Step | Expected |
| --- | --- |
| Put a different wallpaper on each display, try one on All Displays, press Go back | Each display shows its old wallpaper; `settings.json` unchanged |
| Try, close the window, wait 60 s | Old wallpapers back |
| Try on one display, press Keep, restart the app | Only that display changed |
| Try, kill the app, start it again | Saved wallpapers; `trial` folder in the app's cache is empty |
| Pause, try, press Go back | Old wallpaper back and still paused |
| Try a Wallhaven item, press Keep | Moved to the downloads folder without a second download |
| Try a NASA item, press Cancel while it downloads | Nothing changes; no files left |
| Unplug a display during a try | Goes back and says the displays changed |
| Plug the display back in | Each display shows its saved wallpaper |
| Save a wallpaper for the default display only, unplug that display, plug it back in | The other display shows the wallpaper while it is away; afterwards only the default display does |
| During a try: Apply another, next wallpaper, Stop, playlist due | The try ends as in the user guide; rotation waits |
| Kill the tried wallpaper's `run-wallpaper` process | Old wallpapers back with a message |
| Make the cache's `trial` folder read-only, try a Discover item | Error message; desktop unchanged |
| Fill the disk holding the cache, try a Discover item | Error message; desktop unchanged |
| Reach the button and both bar buttons with Tab, press Enter | Each works |
| Switch the language to Turkish and Chinese | Button, bar and messages are translated |

## Videos inside scenes

Build the test scenes with `ffmpeg`-cut clips packed into `.tex` (`TEXB0004`) files. Check that the video moves; that a stacked transparent video costs no decoding after 2 s (one decoder thread set in `top -H`); and that after covering the wallpaper with a fullscreen window and uncovering it, the video resumes.
