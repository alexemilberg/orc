//! Starts an app apart from orc (`main/launch-command.ts`).

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::apps::Os;

/// A program and its arguments as they are really started.
#[derive(Debug, PartialEq)]
pub struct Spec {
    pub command: String,
    pub args: Vec<String>,
    /// Through cmd.exe, whose arguments are already quoted its way.
    pub via_cmd: bool,
}

/// A `.cmd` or `.bat` runs through cmd.exe, with cmd's own quoting.
pub fn spec(command: &str, args: Vec<String>, os: Os, comspec: Option<String>) -> Spec {
    let lower = command.to_lowercase();
    if os == Os::Windows && lower.rsplit(['\\', '/']).next() == Some("cmd.exe") {
        return Spec { command: command.into(), args, via_cmd: true };
    }
    if os != Os::Windows || !(lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        return Spec { command: command.into(), args, via_cmd: false };
    }
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let line = std::iter::once(command).chain(args.iter().map(String::as_str)).map(quote).collect::<Vec<_>>().join(" ");
    let args = ["/d", "/s", "/v:off", "/c"].map(str::to_owned).into_iter().chain([format!("\"{line}\"")]).collect();
    Spec { command: comspec.unwrap_or_else(|| "cmd.exe".into()), args, via_cmd: true }
}

/// Having started is not enough: a shim can start and fail at once, so that is waited for briefly.
pub fn start(spec: &Spec, cwd: &Path) -> Result<(), String> {
    let mut command = Command::new(&spec.command);
    command.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    detach(&mut command, spec);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(status.code().map_or_else(|| format!("launcher exited with {status}"), |c| format!("launcher exited with code {c}"))),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // Waits for it, so no finished process is left behind on Unix.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(windows)]
fn detach(command: &mut Command, spec: &Spec) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    if spec.via_cmd {
        for a in &spec.args {
            command.raw_arg(a);
        }
        crate::platform::hide_console(command);
    } else {
        command.args(&spec.args).creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
}

#[cfg(unix)]
fn detach(command: &mut Command, spec: &Spec) {
    std::os::unix::process::CommandExt::process_group(command.args(&spec.args), 0);
}

/// Opens a folder in the system's file manager.
pub fn open_folder(dir: &Path) -> Result<(), String> {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program).arg(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    // Explorer's exit code says nothing: it is 1 also when the folder opened.
    std::thread::spawn(move || child.wait());
    Ok(())
}
