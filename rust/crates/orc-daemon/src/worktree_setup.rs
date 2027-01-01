//! Makes a new worktree ready to work in, as the project's settings say:
//! copies files git ignores (a worktree only has what is committed), then
//! runs the project's setup command.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use process_wrap::tokio::{CommandWrap, KillOnDrop};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::git;
use crate::preferences::ProjectSettings;

/// An install from a cold cache can take many minutes; a command that waits
/// for something that never comes must not hold the chat for ever.
const SETUP_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const LIST_TIMEOUT: Duration = Duration::from_secs(120);
/// How much of the command's output is kept: its end says what went wrong.
const MAX_OUTPUT: usize = 2_000;

/// Whether there is anything to do.
pub fn needed(settings: &ProjectSettings) -> bool {
    !settings.setup_command.is_empty() || !settings.copy_files.is_empty()
}

/// Copies the files, then runs the command. The error is for the user: the
/// chat goes on without what failed.
pub async fn run(repo: &Path, worktree: &Path, settings: &ProjectSettings) -> Result<(), String> {
    let copied = copy_ignored(repo, worktree, &settings.copy_files)
        .await
        .map_err(|e| format!("Could not copy the ignored files: {e}"));
    let ran = if settings.setup_command.is_empty() {
        Ok(())
    } else {
        run_command(worktree, &settings.setup_command, SETUP_TIMEOUT).await
    };
    match (copied, ran) {
        (Err(a), Err(b)) => Err(format!("{a}\n{b}")),
        (a, b) => a.and(b),
    }
}

/// Copies what `patterns` match among the files git ignores. Git does the
/// matching, so nothing outside the repository can match. A file the worktree
/// already has stays, and links are left out.
async fn copy_ignored(repo: &Path, worktree: &Path, patterns: &[String]) -> Result<(), String> {
    if patterns.is_empty() {
        return Ok(());
    }
    let mut args = vec![
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "-z",
        "--",
    ];
    args.extend(patterns.iter().map(String::as_str));
    let listed = git::run_raw(repo, &args, LIST_TIMEOUT).await?;
    let files: Vec<PathBuf> = listed
        .split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| PathBuf::from(String::from_utf8_lossy(name).into_owned()))
        .collect();
    let (repo, worktree) = (repo.to_path_buf(), worktree.to_path_buf());
    tokio::task::spawn_blocking(move || {
        for file in files {
            let (from, to) = (repo.join(&file), worktree.join(&file));
            let is_file = std::fs::symlink_metadata(&from).is_ok_and(|m| m.is_file());
            if !is_file || to.symlink_metadata().is_ok() {
                continue;
            }
            let copy = || {
                if let Some(parent) = to.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&from, &to).map(|_| ())
            };
            copy().map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs `command` in the system's shell, and everything it starts ends with it.
async fn run_command(dir: &Path, command: &str, timeout: Duration) -> Result<(), String> {
    #[cfg(windows)]
    let mut cmd = CommandWrap::with_new("cmd", |cmd| {
        // Passed as written: `cmd` has its own rules for quotes, and with /S
        // takes off just the outer pair.
        cmd.raw_arg(format!("/D /S /C \"{command}\""));
    });
    #[cfg(not(windows))]
    let mut cmd = CommandWrap::with_new("sh", |cmd| {
        cmd.arg("-c").arg(command);
    });
    cmd.command_mut()
        .current_dir(dir)
        .env_remove(orc_acp::TOKEN_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use process_wrap::tokio::{CreationFlags, JobObject};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.wrap(CreationFlags(CREATE_NO_WINDOW)).wrap(JobObject);
    }
    #[cfg(unix)]
    cmd.wrap(process_wrap::tokio::ProcessGroup::leader());
    cmd.wrap(KillOnDrop);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start the setup command: {e}"))?;
    let stdout = child.stdout().take().expect("piped stdout");
    let stderr = child.stderr().take().expect("piped stderr");
    let work = async {
        let (out, err, status) = tokio::join!(tail(stdout), tail(stderr), child.wait());
        (out, err, status)
    };
    let done = tokio::time::timeout(timeout, work).await;
    match done {
        Ok((_, _, Ok(status))) if status.success() => Ok(()),
        Ok((out, err, Ok(status))) => {
            let said = if err.trim().is_empty() { out } else { err };
            Err(
                format!("The setup command failed ({status}).\n{}", said.trim())
                    .trim_end()
                    .to_string(),
            )
        }
        Ok((_, _, Err(e))) => Err(format!("The setup command failed: {e}")),
        Err(_) => {
            let _ = Box::into_pin(child.kill()).await;
            Err(format!(
                "The setup command was stopped after {} minutes.",
                timeout.as_secs() / 60
            ))
        }
    }
}

/// The last [`MAX_OUTPUT`] bytes of a stream, read to its end.
async fn tail(mut stream: impl AsyncRead + Unpin) -> String {
    let mut kept = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = stream.read(&mut buf).await {
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&buf[..n]);
        if kept.len() > MAX_OUTPUT {
            kept.drain(..kept.len() - MAX_OUTPUT);
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn git_in(dir: &Path, args: &[&str]) {
        let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        all.extend(args);
        git::run(dir, &all, LIST_TIMEOUT).await.unwrap();
    }

    #[tokio::test]
    async fn copies_only_ignored_files_that_match() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, tree) = (tmp.path().join("repo"), tmp.path().join("tree"));
        std::fs::create_dir_all(repo.join("config")).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        git_in(&repo, &["init", "-q"]).await;
        for (file, text) in [
            (".gitignore", ".env*\n*.local\n"),
            (".env", "A=1"),
            (".env.test", "B=1"),
            ("config/db.local", "C=1"),
            ("other.local", "no"),
            ("untracked.txt", "no"),
        ] {
            std::fs::write(repo.join(file), text).unwrap();
        }
        std::fs::write(tree.join(".env.test"), "mine").unwrap();
        let wanted = [".env*", "config", "untracked.txt", "missing"].map(String::from);
        copy_ignored(&repo, &tree, &wanted).await.unwrap();
        let read = |f: &str| std::fs::read_to_string(tree.join(f)).ok();
        assert_eq!(read(".env").as_deref(), Some("A=1"));
        assert_eq!(read(".env.test").as_deref(), Some("mine"));
        assert_eq!(read("config/db.local").as_deref(), Some("C=1"));
        assert_eq!(read("other.local"), None);
        assert_eq!(read("untracked.txt"), None);
    }

    #[tokio::test]
    async fn the_command_runs_in_the_worktree_s_shell() {
        let tmp = tempfile::tempdir().unwrap();
        let minute = Duration::from_secs(60);
        run_command(
            tmp.path(),
            "echo one> \"a b.txt\" && echo two> c.txt",
            minute,
        )
        .await
        .unwrap();
        assert!(tmp.path().join("a b.txt").exists());
        assert!(tmp.path().join("c.txt").exists());
        let err = run_command(tmp.path(), "echo broken 1>&2 && exit 3", minute)
            .await
            .unwrap_err();
        assert!(err.contains("broken") && err.contains('3'), "{err}");
    }

    #[tokio::test]
    async fn a_command_that_hangs_is_stopped() {
        let tmp = tempfile::tempdir().unwrap();
        let hang = if cfg!(windows) {
            "ping -n 60 127.0.0.1"
        } else {
            "sleep 60"
        };
        let started = std::time::Instant::now();
        let err = run_command(tmp.path(), hang, Duration::from_millis(300))
            .await
            .unwrap_err();
        assert!(err.contains("stopped"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
