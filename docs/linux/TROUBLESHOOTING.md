# frustless-kde on Linux: troubleshooting

Each entry gives the symptom, the likely cause and the fix. See also the
[user guide](USER_GUIDE.md).

## First things to try

1. Press **Reload** at the top of the app.
2. If you have just installed or updated, log out and log back in.
3. Apply a plain video. If that works, the problem is with one wallpaper.

If the box at the top says **Worker error**, the text under it is the reason. Point at it to read
all of it.

## No wallpaper shows

| Symptom | Cause | Fix |
|---|---|---|
| Plasma shows only its previous background | Wrong wallpaper type or no private compositor socket | Select **FRustless-KDE** in desktop settings, then check `frustless-kde-tools probe-desktop` and restart the worker. |
| Worker error that starts `Wayland error` | No Wayland session. X11 is not supported. | Log in to a Wayland session. |
| Worker error about `libmpv` | The video library is missing. | `sudo apt install libmpv2` |
| Manager window or web wallpaper closes immediately | Missing or mismatched Qt helpers, Wayland plugin, browser resources or sandbox | Run `linux/packaging/check-workers.sh "$HOME/.local"` in the checkout, check the terminal log, then rebuild with the distro dependencies via `./install.sh`. Do not disable Chromium's sandbox. |
| Worker error `Application wallpapers are not supported...` | `.exe` wallpapers cannot run on Linux. | Choose another wallpaper. |
| A wallpaper is gone from the library | Its file or folder was moved or deleted. frustless-kde usually does not copy files. | Put it back, or add it again. |
| A scene looks wrong or empty | Many Workshop scenes need the Wallpaper Engine assets. | Set **Settings**, **Library & System**, **Wallpaper Engine assets folder**. |

Web wallpapers use a separate Qt WebEngine profile. Keep Qt and Qt WebEngine up to date.
Never start the manager as root. A system browser build without a given media codec may
not play that format in HTML even when ordinary video wallpapers play via libmpv.

## Display problems

| Symptom | Cause | Fix |
|---|---|---|
| The wallpaper stops updating for a few seconds when you plug in a monitor | frustless-kde waits for the new window. It waits at most 5 seconds. | Wait. |
| Right-clicking the desktop does nothing | Known limit: the wallpaper is where the background received clicks. | Keep Ubuntu's desktop icons on; their menu still works. |
| A window called `frustless-kde-wallpaper@...` shows in Alt-Tab | The extension is off or was just restarted. | Turn the extension on. If it stays, quit and reopen frustless-kde. |

## Sound

| Symptom | Cause | Fix |
|---|---|---|
| No sound | Muted. | Check the Mute button, **Mute all wallpaper audio** and the wallpaper's **Wallpaper Audio** switch. |
| No sound on the second display | The same wallpaper on two displays plays sound once. | This is intended. |
| No sound, visualisers flat, **Mute when another app plays audio** does nothing | PipeWire is running without its PulseAudio part. | `sudo apt install pipewire-pulse libpulse0`, then log out and back in. |
| The volume slider does nothing on a web wallpaper | Known limit. | Use mute, or change the system volume. |

To test sound capture, play some music and run `frame-tools probe-audio --seconds 5`.

## Pausing

| Symptom | Cause | Fix |
|---|---|---|
| The wallpaper is paused when you do not expect it | A window is maximized or fullscreen on that display, or a power or application rule applies. | Check **Settings**, **Playback & Rules**, and the Pause button. |
| Keeps playing under a window | Other monitors may still be visible | Check the pause rule, affected monitor and KWin script. Compare a normal maximized window below the panel and a fullscreen one. |
| Clicking the wallpaper does nothing | Clicks are not passed to wallpapers on Linux. | None. |

## High processor, memory or battery use

- A video needs the graphics driver's VA-API part to be decoded on the graphics processor.
  Without it frustless-kde decodes on the processor and logs one warning. On Intel:

  ```bash
  sudo apt install intel-media-va-driver-non-free
  ```

  `intel-media-va-driver` is the free variant and cannot decode AV1. Processors older than
  Broadwell need `i965-va-driver`. AMD and NVIDIA drivers come with the graphics driver.
- Choose a lower preset, or lower **Target framerate**, in **Settings**, **Quality &
  Performance**.
- Videos ignore the frame rate limit. Use a 30 frames per second file no larger than your screen.
- Animated WebP and web pages cost more than a video. Convert an animated WebP to a video if you
  can.
- Turn on **Pause on battery power**.
- Each display with its own wallpaper runs its own program. Fewer wallpapers cost less.

## Shortcuts, tray and window

| Symptom | Cause | Fix |
|---|---|---|
| Global shortcuts do nothing | Portal permission or shortcut conflict | Enable global shortcuts and review the Plasma Shortcuts settings. |
| No tray icon | The AppIndicator extension is off. | Turn it on in the **Extensions** app. |
| The window closed but the wallpaper keeps running | This is **Minimize to system tray on close**. | Use the tray icon, or open frustless-kde again. To quit: **Settings**, **Library & System**, **Quit frustless-kde**. |

## YouTube and downloads

| Symptom | Cause | Fix |
|---|---|---|
| YouTube download or stream fails | `yt-dlp` is missing or too old. | `sudo apt install yt-dlp`, or get the current version with `pipx install yt-dlp`. |
| A Wallsflow wallpaper has no download button | Wallsflow is browse only. | Download it on the site, then **Import** the file. |
| A `.rar` file does not import | Not supported. | Unpack it yourself, then add the folder. |

## Logs and settings

| What | Where |
|---|---|
| App log | `~/.local/state/frustless-kde/logs/frustless-kde.log` (older: `frustless-kde.prev.log`) |
| Last wallpaper error | `~/.local/state/frustless-kde/logs/worker-last.log` |
| Settings | `~/.config/frustless-kde/settings.json` |
| Downloads | `~/.local/share/frustless-kde/downloads` |

In the app: **Settings**, **Library & System**, **Open Logs Folder**, or **Open Config Folder** at
the top of the Settings page. In the Files app, press **Ctrl + H** to see folders that start with
a dot.

`worker-last.log` is emptied each time a wallpaper starts, so copy it right after a failure.

If the settings file is damaged, frustless-kde renames it to `settings.json.bad` and uses the
defaults.

## Reset

This forgets your settings, playlists, favorites, imported wallpapers and linked folders. Downloaded
wallpapers stay.

1. Quit frustless-kde.
2. In the Files app, rename `~/.config/frustless-kde` to `frustless-kde.old`.
3. Open frustless-kde. The setup starts again.

## Report a bug

Report at <https://github.com/Bilazzzz/FRustless-KDE/issues>. Include:

- Distribution, Plasma version (`plasmashell --version`), Wayland session and GPU driver.
- The frustless-kde version (`dpkg -s frustless-kde | grep Version`).
- Your graphics card, and the number and layout of your displays.
- The wallpaper type, what you did, what you expected and what happened.
- The relevant lines of the logs.

**Remove private information first.** Logs and the settings file contain folder paths with your
user name, and the names of your wallpapers. Replace them. Do not attach the whole settings file,
and do not attach wallpaper files you may not share.
