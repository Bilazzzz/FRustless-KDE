//! Linux package dispatcher. Use the already resolved wallpaper and arguments
//! (also covers animated WebP), not the original command line. No child process,
//! extra event loop, or PATH search: exec preserves the supervisor's PID, process
//! group, environment, and telemetry pipes. Playback hasn't started yet.
use std::os::unix::process::CommandExt;
use std::process::Command;

fn replace(command: &str, args: &[String]) -> Result<(), String> {
    let runner = std::env::current_exe()
        .map_err(|err| format!("could not locate the wallpaper worker: {err}"))?
        .with_file_name("frustless-kde-web");
    let err = Command::new(&runner).arg(command).args(args).exec();
    Err(format!(
        "cannot start web wallpaper runner {}: {err}",
        runner.display()
    ))
}

pub fn cmd_run_web(args: &[String]) -> Result<(), String> {
    replace("run-web", args)
}

pub fn cmd_test_web_shim(args: &[String]) -> Result<(), String> {
    replace("test-web-shim", args)
}
