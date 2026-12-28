//! One `codex app-server` process.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::rpc::{Answer, Incoming, Peer, RpcError, write_lines};

/// How long Codex may take to leave once its stdin closes.
const EXIT_GRACE: Duration = Duration::from_secs(2);

/// A running Codex. Cheap to clone.
#[derive(Clone)]
pub struct Codex {
    pub peer: Arc<Peer>,
    child: Arc<tokio::sync::Mutex<Child>>,
}

impl Codex {
    /// Starts Codex and shakes hands. What it sends arrives on the channel,
    /// in order; the channel ends when Codex does.
    pub async fn start(
        executable: &Path,
        cwd: &Path,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Incoming>), RpcError> {
        let failed = |e: String| {
            RpcError::internal(format!(
                "Could not start Codex ({}): {e}",
                executable.display()
            ))
        };
        let (codex, incoming) = Self::spawn(executable, cwd).map_err(|e| failed(e.to_string()))?;
        let hello = codex.request(
            "initialize",
            json!({
                "clientInfo": { "name": "orc", "title": "orc", "version": env!("CARGO_PKG_VERSION") },
                // Plan mode and choosing a turn's collaboration mode need it.
                "capabilities": { "experimentalApi": true },
            }),
        );
        if let Err(err) = hello.await {
            codex.close().await;
            return Err(failed(err.message));
        }
        codex.peer.notify("initialized", json!({}));
        Ok((codex, incoming))
    }

    fn spawn(
        executable: &Path,
        cwd: &Path,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<Incoming>)> {
        let mut cmd = Command::new(executable);
        cmd.arg("app-server")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            // We run without a console; without this Codex would open one.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");

        let (peer, outgoing) = Peer::new("Codex stopped");
        tokio::spawn(write_lines(outgoing, stdin));
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                // Passed on, so whoever runs us sees why Codex failed.
                eprintln!("codex: {line}");
            }
        });
        let (tx, rx) = mpsc::unbounded_channel();
        let reader = peer.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(incoming) = reader.receive(&line) {
                    let _ = tx.send(incoming);
                }
            }
            reader.close();
        });
        let child = Arc::new(tokio::sync::Mutex::new(child));
        Ok((Self { peer, child }, rx))
    }

    pub async fn request(&self, method: &str, params: Value) -> Answer {
        self.peer.request(method, params).await
    }

    /// Ends Codex at once.
    pub async fn kill(&self) {
        self.peer.close();
        let _ = self.child.lock().await.kill().await;
    }

    /// Ends Codex: it leaves when its stdin closes, and is killed if not.
    pub async fn close(&self) {
        self.peer.close();
        let mut child = self.child.lock().await;
        if tokio::time::timeout(EXIT_GRACE, child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
    }
}
