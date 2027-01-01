//! The daemon calls about projects, their folders and clones (`lib/api.ts`, `lib/clone.ts`, `main/clone-stream.ts`).

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{Api, ApiError, ApiResult, enc, parse};
use crate::wire::{Project, qualify, split_id};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub git_repo: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DirListing {
    pub path: String,
    pub parent: String,
    pub entries: Vec<FsEntry>,
    pub truncated: bool,
}

/// The git step a clone is on.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloneProgress {
    pub phase: String,
    pub attempt: u32,
    pub percent: Option<u32>,
}

/// A checkout waiting to be registered with its `preparation_id`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClonePreparation {
    pub path: String,
    pub preparation_id: String,
}

#[derive(Debug, PartialEq)]
enum CloneFrame {
    Progress(CloneProgress),
    Done(ApiResult<ClonePreparation>),
}

/// An error body as the daemon sends it, or `code` and `message` when it is not one.
fn error_of(mut body: Value, code: &str, message: String) -> ApiError {
    match (body["code"].as_str(), body["message"].as_str()) {
        (Some(c), Some(m)) if !c.is_empty() => ApiError { details: body["details"].clone(), ..ApiError::new(c, m) },
        _ => ApiError { details: body["details"].take(), ..ApiError::new(code, message) },
    }
}

/// One line of the clone's event stream; None for keep-alives, blank lines and what this app does not know.
fn clone_frame(line: &str) -> Option<CloneFrame> {
    let mut v: Value = serde_json::from_str(line.strip_prefix("data:")?.trim()).ok()?;
    let o = v.as_object_mut()?;
    if let Some(p) = o.remove("progress") {
        return Some(CloneFrame::Progress(serde_json::from_value(p).ok()?));
    }
    if let Some(r) = o.remove("result") {
        return Some(CloneFrame::Done(parse(r)));
    }
    o.remove("error").map(|e| CloneFrame::Done(Err(error_of(e, "CLONE_FAILED", "The clone failed.".into()))))
}

impl Api {
    /// Registers a folder on `daemon`'s machine. A path already registered answers with that project's qualified id in
    /// `details.existingProjectId`.
    pub fn add_project(&self, daemon: &str, path: &str, preparation: Option<&str>) -> ApiResult<Project> {
        let mut body = json!({ "path": path });
        if let Some(id) = preparation {
            body["clonePreparationId"] = id.into();
        }
        let mut answer = self.call(daemon, "POST", "/api/v1/projects", Some(&body)).map_err(|mut e| {
            if let Some(id) = e.details["existingProjectId"].as_str().map(|id| qualify(daemon, id)) {
                e.details["existingProjectId"] = id.into();
            }
            e
        })?;
        let p: Project = parse(answer["project"].take())?;
        Ok(Project { id: qualify(daemon, &p.id), ..p })
    }

    /// Makes a folder on `daemon`'s machine a Git repository with a first commit, and answers its path. `create`: the
    /// folder is made too.
    pub fn initialize_repository(&self, daemon: &str, path: &str, create: bool) -> ApiResult<String> {
        let res = self.call_slow(daemon, "POST", "/api/v1/projects/initialize", &json!({ "path": path, "create": create }));
        match res {
            Ok(answer) => Ok(answer["path"].as_str().unwrap_or(path).to_owned()),
            // Someone made the first commit meanwhile.
            Err(e) if e.code == "PROJECT_ALREADY_INITIALIZED" => Ok(path.to_owned()),
            // A daemon from before this call.
            Err(e) if e.status == 405 => Err(ApiError::new("NOT_SUPPORTED", "This server's orc cannot create repositories yet. Update it, then try again.")),
            Err(e) => Err(e),
        }
    }

    pub fn remove_project(&self, id: &str) -> ApiResult<()> {
        let (daemon, own) = split_id(id);
        self.call(daemon, "DELETE", &format!("/api/v1/projects/{}", enc(own)), None).map(drop)
    }

    /// The subfolders of a folder on the daemon's machine; its home folder without `path`.
    pub fn list_dirs(&self, daemon: &str, path: Option<&str>) -> ApiResult<DirListing> {
        let query = path.map(|p| format!("?path={}", enc(p))).unwrap_or_default();
        self.read(daemon, "GET", &format!("/api/v1/fs/dirs{query}"), None)
    }

    /// Drops a prepared clone that was not registered: the daemon removes the checkout.
    pub fn cleanup_clone(&self, daemon: &str, clone: &ClonePreparation) -> ApiResult<()> {
        let body = json!({ "path": clone.path, "preparationId": clone.preparation_id });
        self.call(daemon, "POST", "/api/v1/projects/clone/cleanup", Some(&body)).map(drop)
    }

    /// Clones on the daemon's machine and follows it to the end. Setting `cancelled` hangs up at the next line of the
    /// stream (git's progress, or a keep-alive every 15 seconds); the daemon then ends git and removes what it fetched.
    pub fn clone_repository(
        &self,
        daemon: &str,
        url: &str,
        parent: Option<&str>,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(CloneProgress),
    ) -> ApiResult<ClonePreparation> {
        let Some(end) = self.endpoint(daemon) else { return Err(ApiError::new("DAEMON_UNAVAILABLE", "The daemon is not running.")) };
        let unreachable = |e: String| ApiError::new("DAEMON_UNREACHABLE", e);
        let mut body = json!({ "remoteUrl": url });
        if let Some(parent) = parent {
            body["destinationParent"] = parent.into();
        }
        let mut res = self
            .http()
            .post(format!("{}/api/v1/projects/clone/prepare/stream", end.base))
            .header("Authorization", format!("Bearer {}", end.token))
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream")
            .send(body.to_string())
            .map_err(|e| unreachable(e.to_string()))?;
        let status = res.status();
        if !status.is_success() {
            let body = res.body_mut().read_to_string().ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
            return Err(error_of(body, "CLONE_FAILED", format!("The daemon answered {}.", status.as_u16())));
        }
        for line in BufReader::new(res.into_body().into_reader()).lines() {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            match clone_frame(&line.map_err(|e| unreachable(e.to_string()))?) {
                Some(CloneFrame::Progress(p)) => progress(p),
                Some(CloneFrame::Done(outcome)) => return outcome,
                None => {}
            }
        }
        Err(ApiError::new("CLONE_INTERRUPTED", "The clone stopped before it finished; the daemon may have restarted."))
    }
}

/// One line for the step a clone is on: "Receiving objects · 45%".
pub fn clone_status(progress: Option<&CloneProgress>) -> String {
    let Some(p) = progress else { return "Starting the clone".into() };
    let step = match p.phase.as_str() {
        "enumerating_objects" => "Enumerating objects",
        "counting_objects" => "Counting objects",
        "compressing_objects" => "Compressing objects",
        "receiving_objects" => "Receiving objects",
        "resolving_deltas" => "Resolving deltas",
        "updating_files" => "Checking out files",
        "filtering_content" => "Filtering content",
        "retrying" => "Connection failed; retrying",
        _ => "Cloning",
    };
    let mut out = step.to_owned();
    if let Some(n) = p.percent {
        out += &format!(" · {n}%");
    }
    if p.attempt > 1 && p.phase != "retrying" {
        out += &format!(" · attempt {}", p.attempt);
    }
    out
}

/// The folder a clone of `url` gets, as the daemon names it (the last path segment without `.git`); None while the URL
/// is not one yet.
pub fn repository_name(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.contains(char::is_whitespace) || url.starts_with('-') {
        return None;
    }
    let path = match url.split_once("://") {
        Some((scheme, rest)) => {
            if !["file", "git", "http", "https", "ssh"].contains(&scheme.to_ascii_lowercase().as_str()) {
                return None;
            }
            let rest = rest.split(['?', '#']).next()?;
            unescape(rest.split_once('/')?.1)
        }
        // git@host:owner/repo
        None => {
            let (host, path) = url.split_once(':')?;
            let (user, host) = host.split_once('@')?;
            if user.is_empty() || host.is_empty() || host.contains('@') || url[..url.len() - path.len()].contains('/') {
                return None;
            }
            path.to_owned()
        }
    };
    let last = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    let bad = name.is_empty() || name == "." || name == ".." || name.contains(['<', '>', ':', '"', '|', '?', '*']);
    (!bad).then(|| name.to_owned())
}

/// Whether a new project's folder can have this name on any system.
pub fn is_folder_name(name: &str) -> bool {
    let bad = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    !name.is_empty() && !name.ends_with('.') && !name.contains(bad)
}

fn unescape(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Joins with the separator the daemon's own paths use: its machine may run another system.
pub fn join_path(parent: &str, name: &str) -> String {
    let sep = if parent.contains('\\') && !parent.contains('/') { '\\' } else { '/' };
    format!("{}{sep}{name}", parent.trim_end_matches(['/', '\\']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(phase: &str, attempt: u32, percent: Option<u32>) -> CloneProgress {
        CloneProgress { phase: phase.into(), attempt, percent }
    }

    #[test]
    fn a_clone_names_its_step_its_percent_and_a_retry() {
        assert_eq!(clone_status(None), "Starting the clone");
        assert_eq!(clone_status(Some(&progress("receiving_objects", 1, Some(45)))), "Receiving objects · 45%");
        assert_eq!(clone_status(Some(&progress("enumerating_objects", 1, None))), "Enumerating objects");
        assert_eq!(clone_status(Some(&progress("resolving_deltas", 2, Some(10)))), "Resolving deltas · 10% · attempt 2");
        assert_eq!(clone_status(Some(&progress("retrying", 2, None))), "Connection failed; retrying");
    }

    #[test]
    fn a_clones_folder_is_named_like_the_daemon_names_it() {
        let name = |s| repository_name(s);
        assert_eq!(name("https://github.com/acme/app.git").as_deref(), Some("app"));
        assert_eq!(name("git@forgejo.example:acme/site.git").as_deref(), Some("site"));
        assert_eq!(name("ssh://git@host:2222/acme/api/").as_deref(), Some("api"));
        assert_eq!(name("https://host/acme/my%20app").as_deref(), Some("my app"));
        for bad in ["not a url", "ftp://x/y", "", "https://github.com", "app", "-x@h:y"] {
            assert_eq!(name(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_new_projects_folder_is_one_plain_name() {
        for good in ["app", "My app", ".dotfiles", "v1.2"] {
            assert!(is_folder_name(good), "{good}");
        }
        for bad in ["", ".", "..", "a/b", "a\\b", "a:b", "what?", "end."] {
            assert!(!is_folder_name(bad), "{bad}");
        }
    }

    #[test]
    fn reads_the_streams_frames() {
        let p = r#"data: {"progress":{"phase":"receiving_objects","attempt":1,"percent":null}}"#;
        assert_eq!(clone_frame(p), Some(CloneFrame::Progress(progress("receiving_objects", 1, None))));
        let r = r#"data: {"result":{"path":"/r/u","remoteUrl":"u","preparationId":"p"}}"#;
        assert_eq!(clone_frame(r), Some(CloneFrame::Done(Ok(ClonePreparation { path: "/r/u".into(), preparation_id: "p".into() }))));
        let Some(CloneFrame::Done(Err(e))) = clone_frame(r#"data: {"error":{"error":"x","code":"X","message":"no"}}"#) else { panic!() };
        assert_eq!((e.code.as_str(), e.message.as_str()), ("X", "no"));
        assert_eq!((clone_frame(":"), clone_frame(""), clone_frame("data: {}")), (None, None, None));
    }

    #[test]
    fn joins_with_the_parents_own_separator() {
        assert_eq!(join_path("C:\\x\\", "a"), "C:\\x\\a");
        assert_eq!(join_path("/srv/repos", "a"), "/srv/repos/a");
    }
}
