//! The Linux package links WebKitGTK here instead of loading the browser,
//! GTK, GStreamer and their dependencies into every native scene worker.
mod audio_owner;
mod own_music;
mod phase3;
#[expect(dead_code, reason = "the CLI resolves FADE_FROM before exec on Linux")]
mod transition;
mod worker;
use worker::*;

fn main() -> std::process::ExitCode {
    install_panic_hook();
    worker::linux::init_logging();
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    finish(match args.first().map(String::as_str) {
        Some("run-web") => phase3::cmd_run_web(&args[1..]),
        Some("test-web-shim") => phase3::cmd_test_web_shim(&args[1..]),
        _ => Err("use frustless-kde-tools run-web <project>".to_owned()),
    })
}
