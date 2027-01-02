//! Live checks of [`WebWallpaperView`] against a real Wayland compositor and Qt WebEngine.
//!
//! Ignored by default. Run `linux/scripts/web-live-test.sh`, which starts the loopback HTTPS page
//! and calls this on the current display.

use std::fs;
use std::path::Path;

use std::time::Instant;

use super::*;

const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><body style="margin:0;background:#246">
<video id="v" src="loop.mp4" autoplay loop muted playsinline style="width:50%"></video>
<audio id="a" src="tone.wav" autoplay loop></audio>
<canvas id="paint" style="position:fixed;inset:0;width:100%;height:100%"></canvas>
<script>
window.seed = null; window.downs = 0; window.moves = 0;
document.getElementById("paint").addEventListener("mousemove", e => {
  window.moves++;
  window.seed = [e.clientX === Math.floor(innerWidth/2), e.clientY === Math.floor(innerHeight/2), e.buttons];
});
for (const type of ["click", "mousedown", "pointerdown"]) addEventListener(type, () => ++window.downs);
window.lastPaused = false; window.label = ""; window.x = -1;
window.wallpaperPropertyListener = {
  applyUserProperties(p) { if (p.label) window.label = p.label.value; },
  setPaused(p) { window.lastPaused = p; }
};
window.wallpaperRegisterAudioListener(function() { window.heard = true; });
addEventListener("mousemove", e => { window.x = e.clientX; });
</script>"#;

/// Two seconds of a quiet 440 Hz square wave as 8 kHz 16-bit mono PCM.
fn tone() -> Vec<u8> {
    let samples = 16_000u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8_000u32.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(samples * 2).to_le_bytes());
    for i in 0..samples {
        let value: i16 = if (i / 9) % 2 == 0 { 200 } else { -200 };
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn wallpaper(dir: &Path, video: &Path) {
    fs::create_dir_all(dir).expect("fixture dir");
    fs::write(dir.join("index.html"), PAGE).expect("page");
    fs::write(dir.join("tone.wav"), tone()).expect("tone");
    fs::copy(video, dir.join("loop.mp4")).expect("video");
}

fn view(root: &Path, allow_web_redirects: bool) -> WebWallpaperView {
    configured_view(root, allow_web_redirects, None)
}

fn configured_view(
    root: &Path,
    allow_web_redirects: bool,
    transform: Option<&str>,
) -> WebWallpaperView {
    let target = LinuxMonitorTarget {
        connector: "Meta-0".to_string(),
        private_display: None,
        interactive: false,
        allow_web_redirects,
    };
    let config = WebWallpaperConfig {
        root_dir: root.to_path_buf(),
        preset_dir: None,
        entry_file: "index.html".to_string(),
        width: 1920,
        height: 1080,
        target_fps: 60,
        language: "en-us".to_string(),
        project: None,
        devtools: false,
        muted: false,
        render_scale_percent: 100,
        high_perf_gpu: false,
        dpi_scale: 1.0,
        css_filter: transform.map(|_| "brightness(0.8)".to_string()),
        css_transform: transform.map(str::to_owned),
    };
    WebWallpaperView::build_for_monitor(&target, config).expect("view")
}

/// Runs the event loop for `ms`, returning whether a document became ready meanwhile.
fn run(view: &mut WebWallpaperView, ms: u64) -> bool {
    let start = Instant::now();
    let mut ready = false;
    while start.elapsed() < Duration::from_millis(ms) {
        ready |= view
            .pump_ipc()
            .iter()
            .any(|m| matches!(m, WebIpcMessage::DomReady));
        pump_events_for(Duration::from_millis(10));
    }
    ready
}

/// Evaluates `expression` in the page and returns its JSON.
fn query(view: &mut WebWallpaperView, expression: &str) -> String {
    view.webview
        .send(serde_json::json!({"query":expression}))
        .expect("query");
    for _ in 0..500 {
        if let Ok(json) = view.answers.try_recv() {
            return json;
        }
        run(view, 10);
    }
    panic!("no answer for {expression}");
}

fn number(view: &mut WebWallpaperView, expression: &str) -> f64 {
    let json = query(view, expression);
    json.parse()
        .unwrap_or_else(|_| panic!("{expression} = {json}"))
}

/// Process ids below this process whose name starts with `name`.
fn descendants(name: &str) -> Vec<u32> {
    let parent = |pid: u32| -> Option<(u32, String)> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let (head, tail) = stat.rsplit_once(") ")?;
        let comm = head.split_once('(')?.1.to_string();
        Some((tail.split(' ').nth(1)?.parse().ok()?, comm))
    };
    fs::read_dir("/proc")
        .expect("/proc")
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| {
            if !parent(pid).is_some_and(|(_, comm)| comm.starts_with(name)) {
                return false;
            }
            let mut next = pid;
            while let Some((up, _)) = parent(next) {
                if up == std::process::id() {
                    return true;
                }
                next = up;
            }
            false
        })
        .collect()
}

fn renderers() -> Vec<u32> {
    descendants("")
        .into_iter()
        .filter(|p| {
            fs::read_to_string(format!("/proc/{p}/cmdline"))
                .is_ok_and(|cmd| cmd.contains("--type=renderer"))
        })
        .collect()
}

/// CPU time of every process below this one, in percent of a core over three seconds.
fn web_cpu(view: &mut WebWallpaperView) -> f64 {
    let ticks = || -> u64 {
        descendants("")
            .iter()
            .filter_map(|pid| fs::read_to_string(format!("/proc/{pid}/stat")).ok())
            .filter_map(|stat| {
                let fields: Vec<u64> = stat
                    .rsplit_once(") ")?
                    .1
                    .split(' ')
                    .skip(11)
                    .take(2)
                    .filter_map(|f| f.parse().ok())
                    .collect();
                Some(fields.iter().sum::<u64>())
            })
            .sum()
    };
    run(view, 1000);
    let before = ticks();
    run(view, 3000);
    // `USER_HZ` is 100 on Linux.
    ticks().saturating_sub(before) as f64 / 3.0
}

fn media_plays_and_seeks(view: &mut WebWallpaperView) {
    for id in ["v", "a"] {
        let element = format!("document.getElementById('{id}')");
        let error = query(view, &format!("{element}.error && {element}.error.code"));
        assert_eq!(error, "null", "media error on {id}");
        assert!(number(view, &format!("{element}.duration")) > 1.0);
        let before = number(view, &format!("{element}.currentTime"));
        run(view, 500);
        let after = number(view, &format!("{element}.currentTime"));
        assert!(before != after, "{id} does not play: {before} {after}");
        query(
            view,
            &format!("{element}.pause(); {element}.currentTime = {element}.duration * 0.75; 0"),
        );
        // A software-decoded seek can take a while on a busy machine.
        let start = Instant::now();
        while query(view, &format!("{element}.seeking")) != "false" {
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "{id} never finished seeking"
            );
            run(view, 50);
        }
        run(view, 100);
        let duration = number(view, &format!("{element}.duration"));
        let sought = number(view, &format!("{element}.currentTime"));
        assert!(
            (sought - duration * 0.75).abs() < 0.3,
            "{id} seek {sought} of {duration}"
        );
        query(view, &format!("{element}.play(); 0"));
        run(view, 500);
        assert!(number(view, &format!("{element}.currentTime")) != sought);
        println!("{id}: plays and seeks (duration {duration:.1}s, sought {sought:.2}s)");
    }
}

fn assert_centre(view: &mut WebWallpaperView, x: i32, y: i32) {
    view.forward_mouse_move(x, y).expect("forward");
    run(view, 200);
    let (got, width) = (number(view, "window.x"), number(view, "innerWidth"));
    println!("physical x {x} -> clientX {got} of {width}");
    assert!(
        (got - width / 2.0).abs() <= 2.0,
        "{got} is not the middle of {width}"
    );
}

fn assert_restored(view: &mut WebWallpaperView, what: &str) {
    run(view, 2500);
    assert_eq!(
        query(view, "window.lastPaused"),
        "true",
        "{what}: pause lost"
    );
    assert_eq!(
        query(view, "window.label"),
        "\"changed\"",
        "{what}: property lost"
    );
    assert_eq!(
        query(
            view,
            "document.getElementById('v').paused && document.getElementById('a').paused"
        ),
        "true",
        "{what}: media running"
    );
    println!("{what}: pause and properties restored");
}

/// The host's `localStorage` behaves like the native one.
fn storage_behaves(view: &mut WebWallpaperView) {
    let checks = "(() => { const s = localStorage; s.clear(); s.a = 1; s.setItem('b', 2); \
        const keys = Object.keys(s).join(); const out = [window.__frameStorage, s instanceof Storage, \
        s.a, s.getItem('b'), s.length, keys, 'a' in s, s.key(0), s.getItem('none')]; delete s.a; \
        s.removeItem('b'); out.push(s.length); s.setItem('secret', 'from-a'); \
        try { s.setItem('big', 'x'.repeat(6e6)); } catch (e) { out.push(e.name); } return out; })()";
    assert_eq!(
        query(view, checks),
        r#"[true,true,"1","2",2,"a,b",true,"a",null,0,"QuotaExceededError"]"#
    );
    println!("localStorage: the host's store behaves like Storage");
}

/// A cross-origin frame writes to the console; nothing it says may count.
fn hostile_frame_is_refused(view: &mut WebWallpaperView, remote: &str) {
    let dpr = view.page.dpr_milli.load(Ordering::Acquire);
    query(
        view,
        &format!(
            "window.answer = 'none'; addEventListener('message', e => window.answer = e.data); \
             const f = document.createElement('iframe'); f.src = '{remote}?hostile'; \
             document.body.appendChild(f); localStorage.setItem('own', 'write'); 0"
        ),
    );
    run(view, 2000);
    assert_eq!(
        query(view, "window.answer"),
        "\"posted\"",
        "the frame did not run"
    );
    let store = view._assets.store().expect("store").json();
    assert!(store.contains("\"own\":\"write\""), "{store}");
    assert!(!store.contains("hostile"), "a frame wrote storage: {store}");
    assert!(!view.wants_media(), "a frame used the wallpaper IPC");
    assert_eq!(
        view.page.dpr_milli.load(Ordering::Acquire),
        dpr,
        "a frame set the dpr"
    );
    println!("hostile frame: refused, the page's own write kept");
}

/// Uses a real background surface and Qt WebEngine document. No pointer motion is generated.
#[test]
#[ignore = "needs linux/scripts/web-live-test.sh (Plasma surface and HTTPS page)"]
fn web_view_against_a_live_compositor() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let video = std::path::PathBuf::from(env("FRAME_WEB_TEST_VIDEO"));
    let remote = env("FRAME_WEB_TEST_HTTPS");
    let base = std::path::PathBuf::from(env("FRAME_WEB_TEST_DIR"));
    let (root_a, root_b) = (base.join("a"), base.join("b"));
    wallpaper(&root_a, &video);
    wallpaper(&root_b, &video);
    // A single canvas between two viewport-size fixed image backdrops,
    // as used by animated overlay wallpapers. Neither sibling may move.
    let layered = PAGE.replace(
        r#"<canvas id="paint" style="position:fixed;inset:0;width:100%;height:100%"></canvas>"#,
        r#"<style>.wall,#paint{position:absolute;inset:0;width:100%;height:100%}
        .wall{background:linear-gradient(transparent,transparent) fixed;pointer-events:none}</style>
        <div class="wall"></div><canvas id="paint"></canvas><div class="wall"></div>"#,
    );
    fs::write(root_b.join("index.html"), layered).expect("layered page");

    let started = Instant::now();
    let mut a = view(&root_a, false);
    while !a.is_presented() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "never presented"
        );
        run(&mut a, 10);
    }
    println!("presented after {} ms", started.elapsed().as_millis());
    let sandboxed = renderers().iter().any(|pid| {
        fs::read_to_string(format!("/proc/{pid}/status"))
            .is_ok_and(|s| s.contains("Seccomp:\t2") && s.contains("NoNewPrivs:\t1"))
    });
    println!("web process renderer in seccomp sandbox: {sandboxed}");
    assert!(sandboxed);
    run(&mut a, 1500);
    assert_eq!(
        query(&mut a, "[window.seed,window.moves,window.downs]"),
        "[[true,true,0],1,0]",
        "canvas must receive one neutral position and no clicks before real input"
    );
    assert_eq!(
        query(&mut a, "document.getElementById('paint').style.willChange"),
        "\"\"",
        "ordinary canvases must keep their existing style"
    );
    media_plays_and_seeks(&mut a);

    assert_centre(&mut a, 960, 540);
    a.resize(3840, 2160).expect("resize");
    run(&mut a, 500);
    assert_centre(&mut a, 1920, 1080);

    let mut props = BTreeMap::new();
    props.insert("label".to_string(), Value::from("changed"));
    a.apply_user_properties(&props).expect("apply");
    a.run_script(&pause_js(true)).expect("script pause");
    a.paused = true;
    run(&mut a, 300);
    query(&mut a, "location.reload(); 0");
    assert_restored(&mut a, "location.reload()");
    let web = renderers();
    assert!(!web.is_empty(), "no web process found");
    for pid in web {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status();
    }
    assert_restored(&mut a, "web process crash");
    a.set_paused(false).expect("resume");
    run(&mut a, 800);
    assert_eq!(query(&mut a, "window.lastPaused"), "false");
    assert_eq!(
        query(&mut a, "document.getElementById('v').paused"),
        "false"
    );

    // Storage is per folder, shared by that folder's views, and persists.
    let origin_a = a._assets.origin();
    query(&mut a, "localStorage.setItem('secret', 'from-a'); 0");
    run(&mut a, 200);
    storage_behaves(&mut a);
    let mut a2 = configured_view(&root_a, false, Some("scale(-1, -1)"));
    run(&mut a2, 1500);
    assert_eq!(
        query(&mut a2, "localStorage.getItem('secret')"),
        "\"from-a\""
    );
    query(
        &mut a2,
        "document.body.insertAdjacentHTML('beforeend', '<div id=marker style=\"position:absolute;left:20px;top:10px;width:30px;height:15px;z-index:10\"></div>');0",
    );
    for (w, h) in [(1920, 1080), (760, 520)] {
        a2.resize(w, h).expect("mirrored resize");
        run(&mut a2, 350);
        assert_eq!(
            query(
                &mut a2,
                r#"(() => {
            const box = document.getElementById('marker').getBoundingClientRect();
            return [innerWidth-box.right, innerHeight-box.bottom,
                document.elementFromPoint(innerWidth-25,innerHeight-15)?.id,
                getComputedStyle(document.documentElement).filter];
        })()"#
            ),
            r#"[20,10,"marker","brightness(0.8)"]"#
        );
    }
    println!("web mirror: both axes, colour and hit testing across resize OK");
    drop(a2);
    let mut b = view(&root_b, false);
    run(&mut b, 1500);
    assert_ne!(b._assets.origin(), origin_a);
    assert_eq!(
        query(
            &mut b,
            "Array.from(document.querySelectorAll('.wall,#paint'), n => [getComputedStyle(n).willChange, getComputedStyle(n).transform, getComputedStyle(n).zIndex])"
        ),
        r#"[["auto","none","auto"],["transform","none","auto"],["auto","none","auto"]]"#,
        "give only the middle canvas a compositing hint, not a transform or z-index"
    );
    println!("origins: {origin_a} {}", b._assets.origin());
    assert_eq!(query(&mut b, "localStorage.getItem('secret')"), "null");
    query(
        &mut b,
        &format!(
            "window.r = 'pending'; fetch('{origin_a}index.html', {{credentials: 'include'}})\
             .then(r => window.r = r.status, () => window.r = 'refused'); 0"
        ),
    );
    run(&mut b, 700);
    assert_eq!(query(&mut b, "window.r"), "\"refused\"");
    drop(b);

    hostile_frame_is_refused(&mut a, &remote);

    // Redirects off: the page stays.
    query(&mut a, &format!("location.href = '{remote}'; 0"));
    run(&mut a, 1500);
    let href = query(&mut a, "location.href");
    assert!(
        href.contains(origin_a.as_str()),
        "left the wallpaper: {href}"
    );
    println!("redirects off: stayed at {href}");
    drop(a);
    let mut a = view(&root_a, false);
    run(&mut a, 1500);
    assert_eq!(
        query(&mut a, "localStorage.getItem('secret')"),
        "\"from-a\""
    );
    println!("storage persists across views");
    drop(a);

    // Redirects on: https only, and the remote page gets nothing.
    let mut c = view(&root_a, true);

    run(&mut c, 1500);
    query(&mut c, "location.href = 'http://example.invalid/'; 0");
    run(&mut c, 700);
    assert!(query(&mut c, "location.href").contains(origin_a.as_str()));
    let url = format!("{remote}?asset={origin_a}index.html");
    query(&mut c, &format!("location.href = '{url}'; 0"));
    run(&mut c, 2500);
    assert!(query(&mut c, "location.href").contains(remote.as_str()));
    assert!(c.is_presented());
    let samples = [0.5f32; 128];
    c.push_audio_spectrum(&samples).expect("push");
    c.apply_user_properties(&props).expect("apply");
    run(&mut c, 500);
    assert_eq!(
        query(&mut c, "window.leaked"),
        "false",
        "host data reached the page"
    );
    assert_eq!(
        query(&mut c, "typeof window.wallpaperRegisterAudioListener"),
        "\"undefined\""
    );
    assert_eq!(query(&mut c, "window.assetResult"), "\"refused\"");
    assert!(!c.wants_media(), "the remote page used the wallpaper IPC");
    assert_eq!(query(&mut c, "window.storageResult"), "\"refused\"");
    let store = c._assets.store().expect("store").json();
    assert!(
        !store.contains("remote"),
        "a website wrote storage: {store}"
    );
    println!("redirects on: {url}: no bridge data, no IPC, assets and storage refused");

    // A remote page has no shim: pausing hides its view and shows a still.
    let frames = |c: &mut WebWallpaperView| {
        run(c, 500);
        let before = number(c, "window.frameCount");
        run(c, 1000);
        number(c, "window.frameCount") - before
    };
    assert!(frames(&mut c) > 10.0);
    let visible = web_cpu(&mut c);
    // What pausing did before: a script the remote page has no shim for.
    c.run_script(&pause_js(true)).expect("script");
    let script_only = web_cpu(&mut c);
    c.run_script(&pause_js(false)).expect("script");
    c.set_paused(true).expect("pause");
    let frozen = web_cpu(&mut c);
    println!(
        "remote page CPU: {visible:.0}% visible, {script_only:.0}% script pause, {frozen:.0}% frozen"
    );
    assert_eq!(query(&mut c, "__frozen"), "true");
    c.set_paused(false).expect("resume");
    assert!(frames(&mut c) > 10.0, "did not resume");
    assert_eq!(query(&mut c, "__frozen"), "false");
    println!("redirected page: frozen while paused, animating again after");
}
