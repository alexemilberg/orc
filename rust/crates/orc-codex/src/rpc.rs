//! JSON-RPC, one message per line, as both ACP and `codex app-server` speak it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const AUTH_REQUIRED: i64 = -32000;
/// ACP "resource not found": we do not have that session.
pub const RESOURCE_NOT_FOUND: i64 = -32002;

/// A JSON-RPC error.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(INTERNAL_ERROR, message)
    }
}

pub type Answer = Result<Value, RpcError>;

/// What the other side sent that is not an answer to us.
#[derive(Debug)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
}

/// The other end of a connection.
pub struct Peer {
    out: Mutex<Option<mpsc::UnboundedSender<Value>>>,
    /// `None` once closed: later requests fail at once.
    pending: Mutex<Option<HashMap<i64, oneshot::Sender<Answer>>>>,
    next_id: AtomicI64,
    /// What an unanswered request fails with.
    gone: &'static str,
}

impl Peer {
    /// A peer, and the messages to write to it ([`write_lines`]).
    pub fn new(gone: &'static str) -> (Arc<Self>, mpsc::UnboundedReceiver<Value>) {
        let (out, outgoing) = mpsc::unbounded_channel();
        let peer = Self {
            out: Mutex::new(Some(out)),
            pending: Mutex::new(Some(HashMap::new())),
            next_id: AtomicI64::new(0),
            gone,
        };
        (Arc::new(peer), outgoing)
    }

    fn send(&self, message: Value) {
        if let Some(out) = self.out.lock().expect("out lock").as_ref() {
            let _ = out.send(message);
        }
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub fn reply(&self, id: Value, answer: Answer) {
        self.send(match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(err) => json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": err.code, "message": err.message },
            }),
        });
    }

    pub async fn request(&self, method: &str, params: Value) -> Answer {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        match self.pending.lock().expect("pending lock").as_mut() {
            Some(pending) => pending.insert(id, tx),
            None => return Err(RpcError::internal(self.gone)),
        };
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        rx.await
            .unwrap_or_else(|_| Err(RpcError::internal(self.gone)))
    }

    /// Takes a line the peer wrote; answers go to whoever asked.
    pub fn receive(&self, line: &str) -> Option<Incoming> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let Ok(mut message) = serde_json::from_str::<Value>(line) else {
            tracing::debug!(line, "ignoring a line that is not JSON");
            return None;
        };
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        if let Some(method) = message["method"].as_str().map(str::to_string) {
            let params = message["params"].take();
            return Some(match id {
                Some(id) => Incoming::Request { id, method, params },
                None => Incoming::Notification { method, params },
            });
        }
        let answer = match message.get("error").filter(|e| !e.is_null()) {
            Some(e) => Err(RpcError::new(
                e["code"].as_i64().unwrap_or(INTERNAL_ERROR),
                e["message"].as_str().unwrap_or("error"),
            )),
            None => Ok(message["result"].take()),
        };
        let asked = id.and_then(|id| id.as_i64()).and_then(|id| {
            let mut pending = self.pending.lock().expect("pending lock");
            pending.as_mut()?.remove(&id)
        });
        if let Some(asked) = asked {
            let _ = asked.send(answer);
        }
        None
    }

    /// Ends the connection: open requests fail, and the writer stops once it
    /// has written what was sent.
    pub fn close(&self) {
        self.pending.lock().expect("pending lock").take();
        self.out.lock().expect("out lock").take();
    }
}

/// Writes `outgoing` to `writer`, a line each, until the peer is closed.
pub async fn write_lines<W>(mut outgoing: mpsc::UnboundedReceiver<Value>, mut writer: W)
where
    W: AsyncWrite + Unpin,
{
    while let Some(message) = outgoing.recv().await {
        let line = format!("{message}\n");
        if writer.write_all(line.as_bytes()).await.is_err() || writer.flush().await.is_err() {
            break;
        }
    }
}
