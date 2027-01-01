//! The daemons' HTTP API. Every call blocks: run it with `App::spawn` or `App::load`, never on the UI thread.
//!
//! A feature adds its own calls as another `impl Api` block in its folder.
#![allow(dead_code, reason = "the client's whole surface, not all of it called yet")]

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::wire::{Conversation, DaemonDetails, Project, ProjectSummary, SessionView, qualify, split_id};

const TIMEOUT: Duration = Duration::from_secs(30);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// Where a daemon answers.
#[derive(Clone, PartialEq)]
pub struct Endpoint {
    /// `http://host:port`, with a server's path prefix; no trailing slash.
    pub base: String,
    pub token: String,
}

/// An error as the daemon words it. `status` is 0 when no daemon answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub details: Value,
}

impl ApiError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), ..Self::default() }
    }

    /// The daemon's suggested next step, when it gave one.
    pub fn fix(&self) -> Option<&str> {
        self.details["suggestedFix"].as_str()
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// A cheap handle to clone into worker threads.
#[derive(Clone)]
pub struct Api {
    http: ureq::Agent,
    endpoints: Arc<RwLock<HashMap<String, Endpoint>>>,
}

/// Percent-encodes one path segment or query value.
pub fn enc(s: &str) -> String {
    s.bytes().fold(String::with_capacity(s.len()), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

impl Api {
    pub fn new() -> Self {
        let http = ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(5))).build().into();
        Self { http, endpoints: Arc::default() }
    }

    /// Names where a daemon answers, or with None that it is gone. The platform layer keeps this.
    pub fn set_endpoint(&self, daemon: &str, endpoint: Option<Endpoint>) {
        let mut all = self.endpoints.write().unwrap();
        match endpoint {
            Some(e) => all.insert(daemon.to_owned(), e),
            None => all.remove(daemon),
        };
    }

    pub fn endpoint(&self, daemon: &str) -> Option<Endpoint> {
        self.endpoints.read().unwrap().get(daemon).cloned()
    }

    /// The agent behind every call, for streams (events, clones).
    pub fn http(&self) -> &ureq::Agent {
        &self.http
    }

    fn send(&self, daemon: &str, method: &str, path: &str, content: Option<(&str, &[u8])>, timeout: Duration) -> ApiResult<Value> {
        let Some(end) = self.endpoint(daemon) else { return Err(ApiError::new("DAEMON_UNAVAILABLE", "The daemon is not running.")) };
        let req = ureq::http::Request::builder().method(method).uri(format!("{}{path}", end.base)).header("Authorization", format!("Bearer {}", end.token));
        let fail = |e: String| ApiError::new("DAEMON_UNREACHABLE", format!("Cannot reach the daemon: {e}"));
        let res = match content {
            Some((kind, bytes)) => {
                let req = req.header("Content-Type", kind).body(bytes).map_err(|e| fail(e.to_string()))?;
                self.http.run(self.http.configure_request(req).timeout_global(Some(timeout)).build())
            }
            None => {
                let req = req.body(()).map_err(|e| fail(e.to_string()))?;
                self.http.run(self.http.configure_request(req).timeout_global(Some(timeout)).build())
            }
        };
        let mut res = res.map_err(|e| fail(e.to_string()))?;
        let status = res.status();
        let raw = res.body_mut().with_config().limit(256 << 20).read_to_vec().map_err(|e| fail(e.to_string()))?;
        let mut body: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(body);
        }
        let message = body["message"].as_str().map_or_else(|| format!("The daemon answered {} without a body.", status.as_u16()), str::to_owned);
        Err(ApiError { status: status.as_u16(), code: body["code"].as_str().unwrap_or("EMPTY_RESPONSE").into(), message, details: body["details"].take() })
    }

    /// `path` starts with `/api/v1/`; `body` goes as JSON.
    pub fn call(&self, daemon: &str, method: &str, path: &str, body: Option<&Value>) -> ApiResult<Value> {
        let text = body.map(Value::to_string);
        self.send(daemon, method, path, text.as_ref().map(|t| ("application/json", t.as_bytes())), TIMEOUT)
    }

    /// `call`, for what may take the daemon minutes.
    pub fn call_slow(&self, daemon: &str, method: &str, path: &str, body: &Value) -> ApiResult<Value> {
        self.send(daemon, method, path, Some(("application/json", body.to_string().as_bytes())), UPLOAD_TIMEOUT)
    }

    pub fn upload(&self, daemon: &str, path: &str, bytes: &[u8]) -> ApiResult<Value> {
        self.send(daemon, "POST", path, Some(("application/octet-stream", bytes)), UPLOAD_TIMEOUT)
    }

    /// `call`, read as `T`.
    pub fn read<T: DeserializeOwned>(&self, daemon: &str, method: &str, path: &str, body: Option<&Value>) -> ApiResult<T> {
        parse(self.call(daemon, method, path, body)?)
    }

    /// A call about one chat; `rest` follows the chat's own path (`/conversation`, or empty).
    pub fn session(&self, id: &str, method: &str, rest: &str, body: Option<&Value>) -> ApiResult<Value> {
        let (daemon, own) = split_id(id);
        self.call(daemon, method, &format!("/api/v1/sessions/{}{rest}", enc(own)), body)
    }

    pub fn read_session<T: DeserializeOwned>(&self, id: &str, method: &str, rest: &str, body: Option<&Value>) -> ApiResult<T> {
        parse(self.session(id, method, rest, body)?)
    }

    pub fn daemon_details(&self, daemon: &str) -> ApiResult<DaemonDetails> {
        self.read(daemon, "GET", "/api/v1/daemon", None)
    }

    pub fn projects(&self, daemon: &str) -> ApiResult<Vec<ProjectSummary>> {
        let list: Vec<ProjectSummary> = parse(self.call(daemon, "GET", "/api/v1/projects", None)?["projects"].take())?;
        Ok(list.into_iter().map(|p| ProjectSummary { id: qualify(daemon, &p.id), ..p }).collect())
    }

    pub fn project(&self, id: &str) -> ApiResult<Project> {
        let (daemon, own) = split_id(id);
        let p: Project = parse(self.call(daemon, "GET", &format!("/api/v1/projects/{}", enc(own)), None)?["project"].take())?;
        Ok(Project { id: qualify(daemon, &p.id), ..p })
    }

    pub fn sessions(&self, daemon: &str) -> ApiResult<Vec<SessionView>> {
        let list: Vec<SessionView> = parse(self.call(daemon, "GET", "/api/v1/sessions", None)?["sessions"].take())?;
        Ok(list.into_iter().map(|s| s.qualified(daemon)).collect())
    }

    pub fn conversation(&self, id: &str) -> ApiResult<Conversation> {
        let c: Conversation = self.read_session(id, "GET", "/conversation", None)?;
        Ok(Conversation { session_id: id.to_owned(), ..c })
    }

    pub fn interrupt(&self, id: &str) -> ApiResult<()> {
        self.session(id, "POST", "/conversation/interrupt", None).map(drop)
    }

    /// `answers` (question text to answer) goes with the decision on a question request.
    pub fn resolve_approval(&self, id: &str, request: &str, decision: &str, answers: Option<Value>) -> ApiResult<()> {
        let mut body = json!({ "decisionId": decision });
        if let Some(answers) = answers {
            body["answers"] = answers;
        }
        self.session(id, "POST", &format!("/conversation/approvals/{}/resolve", enc(request)), Some(&body)).map(drop)
    }
}

/// Reads a JSON value; null reads as the type's empty value (a list the daemon left out).
pub fn parse<T: DeserializeOwned>(v: Value) -> ApiResult<T> {
    let v = if v.is_null() { json!([]) } else { v };
    serde_json::from_value(v).map_err(|e| ApiError::new("BAD_RESPONSE", format!("The daemon's answer could not be read: {e}")))
}

#[cfg(test)]
mod tests {
    use super::enc;

    #[test]
    fn encodes_paths_whole() {
        assert_eq!(enc("src/å b.rs"), "src%2F%C3%A5%20b.rs");
    }
}
