//! This computer's daemon (`main/daemon.ts`). One that already runs for this home folder is joined and left
//! running; else the app starts `orcd serve` and stops it when it quits.
//!
//! The app makes the token and hands it over in ORC_TOKEN, so it is never on a command line. The daemon watches
//! the stdin pipe held here: when this process ends for any reason, the pipe closes and it stops too.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Interrupt, Reporter, Signal, events, healthy, wait, wait_for_signal};
use crate::api::{Api, Endpoint};
use crate::platform::{hide_console, now_iso, random_hex};
use crate::prefs::orc_home;
use crate::wire::{DaemonReady, DaemonState};

const READY_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_GRACE: Duration = Duration::from_secs(3);
const HEALTH_EVERY: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(100);

/// The `{"event":"ready",…}` line `orcd serve` prints.
fn parse_ready(line: &str) -> Option<(u32, u16, String)> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    if v["event"] != "ready" {
        return None;
    }
    let port = u16::try_from(v["port"].as_u64()?).ok().filter(|p| *p > 0)?;
    Some((u32::try_from(v["pid"].as_u64()?).ok()?, port, v["version"].as_str().unwrap_or("unknown").to_owned()))
}

/// Where `orcd` is: `ORC_BIN`, then beside the app, then in development the workspace's build, debug first so a
/// fresh `cargo build` wins.
fn find_binary(explicit: Option<&str>, app_dir: Option<&Path>, workspace: Option<&Path>, exists: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
    let name = format!("orcd{}", std::env::consts::EXE_SUFFIX);
    if let Some(bin) = explicit.map(str::trim).filter(|b| !b.is_empty()) {
        return if exists(Path::new(bin)) { Ok(bin.into()) } else { Err(format!("ORC_BIN points at {bin}, which does not exist")) };
    }
    let mut looked: Vec<PathBuf> = app_dir.map(|d| d.join(&name)).into_iter().collect();
    if let Some(w) = workspace {
        looked.extend(["debug", "release"].map(|p| w.join("target").join(p).join(&name)));
    }
    if let Some(found) = looked.iter().find(|p| exists(p)) {
        return Ok(found.clone());
    }
    let list = looked.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
    Err(if workspace.is_some() {
        format!("No orcd build found. Run `cargo build` in rust/, or set ORC_BIN. Looked in: {list}")
    } else {
        format!("The bundled daemon is missing ({list}).")
    })
}

pub fn daemon_binary() -> Result<PathBuf, String> {
    let explicit = std::env::var("ORC_BIN").ok();
    let exe = std::env::current_exe().ok();
    let workspace = if cfg!(debug_assertions) { Path::new(env!("CARGO_MANIFEST_DIR")).parent() } else { None };
    find_binary(explicit.as_deref(), exe.as_deref().and_then(Path::parent), workspace, Path::is_file)
}

/// The last lines a process wrote.
#[derive(Clone, Default)]
struct Tail(Arc<Mutex<VecDeque<String>>>);

impl Tail {
    fn push(&self, line: &str) {
        let mut lines = self.0.lock().unwrap();
        if lines.len() == 20 {
            lines.pop_front();
        }
        lines.push_back(line.to_owned());
    }

    fn text(&self) -> Option<String> {
        let text = self.0.lock().unwrap().iter().map(String::as_str).collect::<Vec<_>>().join("\n").trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
}

fn failed(message: impl Into<String>, detail: Option<String>) -> DaemonState {
    DaemonState::Failed { message: message.into(), detail, reason: None }
}

pub fn run(to: &Reporter, signals: &Receiver<Signal>) {
    let cursor = events::Cursor::default();
    loop {
        to.report(DaemonState::Starting, None);
        let ended = match running(&to.api, &orc_home()) {
            Some((ready, end)) => join_running(to, ready, end, &cursor, signals),
            None => own(to, &cursor, signals),
        };
        if let Some(Interrupt(Signal::Stop)) = ended {
            return;
        }
    }
}

/// The healthy daemon that already runs for `home`, by its run file.
fn running(api: &Api, home: &Path) -> Option<(DaemonReady, Endpoint)> {
    let file: Value = serde_json::from_slice(&std::fs::read(home.join("running.json")).ok()?).ok()?;
    let (host, port, token) = (file["host"].as_str()?, file["port"].as_u64()?, file["token"].as_str()?);
    let address = format!("{host}:{port}");
    let base = format!("http://{address}");
    // The file outlives a daemon that was killed, and its port may be another program's by now.
    let pid = healthy(api, &base).filter(|pid| Some(u64::from(*pid)) == file["pid"].as_u64())?;
    let ready = DaemonReady { pid, version: file["version"].as_str().unwrap_or("unknown").into(), home: home.display().to_string(), address, version_mismatch: None };
    Some((ready, Endpoint { base, token: token.into() }))
}

/// Uses a daemon the app did not start until it goes away; None then, to look again or start one.
fn join_running(to: &Reporter, ready: DaemonReady, end: Endpoint, cursor: &events::Cursor, signals: &Receiver<Signal>) -> Option<Interrupt> {
    let _stream = events::follow(to, end.clone(), cursor.clone());
    let (pid, base) = (ready.pid, end.base.clone());
    to.report(DaemonState::Ready(ready), Some(end));
    loop {
        if let Err(i) = wait(signals, HEALTH_EVERY) {
            return Some(i);
        }
        if healthy(&to.api, &base) != Some(pid) {
            return None;
        }
    }
}

struct Own {
    child: Child,
    stdin: Option<ChildStdin>,
    log: Option<File>,
}

impl Own {
    /// Asks it to stop by closing its stdin; kills it after a grace period.
    fn stop(mut self) {
        drop(self.stdin.take());
        let until = Instant::now() + STOP_GRACE;
        while Instant::now() < until {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.note_exit(status);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.child.kill().ok();
        if let Ok(status) = self.child.wait() {
            self.note_exit(status);
        }
    }

    fn note_exit(&mut self, status: ExitStatus) {
        if let Some(log) = &mut self.log {
            writeln!(log, "--- exited {status}").ok();
        }
    }
}

fn open_log(home: &Path, binary: &Path) -> Option<File> {
    let dir = home.join("logs");
    std::fs::create_dir_all(&dir).ok()?;
    let mut log = File::options().create(true).append(true).open(dir.join("daemon.log")).ok()?;
    writeln!(log, "\n--- {} starting {}", now_iso(), binary.display()).ok();
    Some(log)
}

/// Starts the app's own daemon and watches it. None looks for a running one again.
fn own(to: &Reporter, cursor: &events::Cursor, signals: &Receiver<Signal>) -> Option<Interrupt> {
    let give_up = |state: DaemonState| {
        to.report(state, None);
        Some(wait_for_signal(signals))
    };
    // A picture or a scripted run must not start agents' daemons on its own.
    if rune::is_headless() && std::env::var_os("ORC_BIN").is_none() {
        to.report(failed("orc's daemon is not running.", None), None);
        return wait(signals, Duration::from_secs(2)).err();
    }
    let binary = match daemon_binary() {
        Ok(b) => b,
        Err(e) => return give_up(failed("The daemon could not be found.", Some(e))),
    };
    let home = orc_home();
    let token = random_hex(32);
    let log = open_log(&home, &binary);
    let mut command = Command::new(&binary);
    command.args(["serve", "--port", "0", "--exit-on-stdin-close"]).env("ORC_HOME", &home).env("ORC_TOKEN", &token);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match hide_console(&mut command).spawn() {
        Ok(c) => c,
        Err(e) => return give_up(failed("The daemon could not be started.", Some(e.to_string()))),
    };

    let tail = Tail::default();
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (found, ready) = mpsc::channel();
    if let Some(out) = stdout {
        std::thread::spawn(move || {
            // Reads on after the ready line, so the daemon never blocks on a full pipe.
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(r) = parse_ready(&line) {
                    found.send(r).ok();
                }
            }
        });
    }
    if let Some(err) = stderr {
        let (tail, mut log) = (tail.clone(), log.as_ref().and_then(|l| l.try_clone().ok()));
        std::thread::spawn(move || copy_lines(err, &tail, log.as_mut()));
    }
    let mut daemon = Own { child, stdin, log };

    let until = Instant::now() + READY_TIMEOUT;
    let mut up = None;
    loop {
        if up.is_none()
            && let Ok((pid, port, version)) = ready.try_recv()
        {
            let address = format!("127.0.0.1:{port}");
            let end = Endpoint { base: format!("http://{address}"), token: token.clone() };
            up = Some(events::follow(to, end.clone(), cursor.clone()));
            to.report(DaemonState::Ready(DaemonReady { pid, version, home: home.display().to_string(), address, version_mismatch: None }), Some(end));
        }
        if let Err(i) = wait(signals, TICK) {
            daemon.stop();
            return Some(i);
        }
        if let Ok(Some(status)) = daemon.child.try_wait() {
            daemon.note_exit(status);
            // Another start of orc may have won the race for this home folder.
            if up.is_none() && running(&to.api, &home).is_some() {
                return None;
            }
            let how = status.code().map_or_else(|| status.to_string(), |c| format!("code {c}"));
            let message = if up.is_some() { format!("The daemon stopped unexpectedly ({how}).") } else { format!("The daemon exited before it was ready ({how}).") };
            drop(up);
            // Its last words may still be on their way through the pipe.
            std::thread::sleep(TICK);
            return give_up(failed(message, tail.text()));
        }
        if up.is_none() && Instant::now() > until {
            to.report(failed("The daemon did not report ready within 15 seconds.", tail.text()), None);
            daemon.child.kill().ok();
            daemon.child.wait().ok();
            return Some(wait_for_signal(signals));
        }
    }
}

fn copy_lines(from: impl Read, tail: &Tail, mut log: Option<&mut File>) {
    let mut from = BufReader::new(from);
    let mut line = vec![];
    while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        if let Some(log) = &mut log {
            log.write_all(&line).ok();
        }
        tail.push(String::from_utf8_lossy(&line).trim_end());
        line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_ready_line_only() {
        assert_eq!(parse_ready(r#"{"event":"ready","pid":7,"port":4000,"version":"1.2.3"}"#), Some((7, 4000, "1.2.3".into())));
        assert_eq!(parse_ready(r#"{"event":"ready","pid":7,"port":4000}"#).unwrap().2, "unknown");
        for line in ["", "listening", "42", r#"{"event":"log"}"#, r#"{"event":"ready","pid":7,"port":0}"#, r#"{"event":"ready","pid":7,"port":70000}"#, r#"{"event":"ready","port":1}"#] {
            assert_eq!(parse_ready(line), None, "{line}");
        }
    }

    #[test]
    fn finds_the_binary_most_explicit_first() {
        let (app, work) = (Path::new("app"), Path::new("rust"));
        let name = format!("orcd{}", std::env::consts::EXE_SUFFIX);
        assert_eq!(find_binary(Some(" x "), Some(app), Some(work), |_| true), Ok("x".into()));
        assert_eq!(find_binary(Some("x"), Some(app), Some(work), |_| false), Err("ORC_BIN points at x, which does not exist".into()));
        assert_eq!(find_binary(Some(""), Some(app), Some(work), |_| true), Ok(app.join(&name)));
        assert_eq!(find_binary(None, Some(app), Some(work), |p| p.starts_with(work)), Ok(work.join("target").join("debug").join(&name)));
        assert!(find_binary(None, Some(app), Some(work), |_| false).unwrap_err().starts_with("No orcd build found. Run `cargo build` in rust/"));
        assert!(find_binary(None, Some(app), None, |_| false).unwrap_err().starts_with("The bundled daemon is missing ("));
    }

    #[test]
    fn keeps_the_last_lines() {
        let tail = Tail::default();
        copy_lines((0..30).map(|n| format!("line {n}\n")).collect::<String>().as_bytes(), &tail, None);
        let text = tail.text().unwrap();
        assert!(text.starts_with("line 10\n") && text.ends_with("line 29"));
        assert_eq!(Tail::default().text(), None);
    }
}
