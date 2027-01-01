//! What the user sets for this daemon (`GET/PATCH /api/v1/settings`) and for
//! one project (`PATCH /api/v1/projects/{id}`). Rust-only.
//!
//! Not to be confused with [`crate::settings`]: a chat's model, effort and
//! permission mode.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use chrono::TimeDelta;
use orc_store::{Store, preferences as store};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::Harness;
use crate::envelope::ApiError;

/// The longest a chat marked done can wait before it ends: 30 days.
const MAX_END_AFTER_MINUTES: i64 = 30 * 24 * 60;
/// The most tasks a bot can be allowed to run at once.
const MAX_BOT_TASKS: i64 = 10;
const MAX_BRANCH: usize = 200;
const MAX_COMMAND: usize = 4_000;
const MAX_COPIED: usize = 50;

/// The daemon's settings. A field that is missing or unreadable in the store
/// has its default, so a setting can be added without a migration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DaemonSettings {
    /// How long a chat marked done waits before the daemon ends it for good:
    /// a mistaken click can still be taken back, and the worktree outlives
    /// the day. 0 ends it at the next sweep.
    pub end_after_minutes: i64,
    /// The first part of every new chat's branch: `<prefix>/<session id>`.
    pub branch_prefix: String,
    /// How many tasks one bot runs at the same time.
    pub max_bot_tasks: i64,
}

impl Default for DaemonSettings {
    fn default() -> Self {
        Self {
            end_after_minutes: 12 * 60,
            branch_prefix: crate::worktree::BRANCH_PREFIX.into(),
            max_bot_tasks: 3,
        }
    }
}

impl DaemonSettings {
    pub fn end_after(&self) -> TimeDelta {
        TimeDelta::minutes(self.end_after_minutes.clamp(0, MAX_END_AFTER_MINUTES))
    }
}

/// A project's settings. Empty means the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSettings {
    /// The branch new chats start from; empty for the repository's default.
    pub base_branch: String,
    /// The agent a new chat is offered first; empty for the app's default.
    pub agent: String,
    /// Run in each new worktree before its agent starts, in the system's shell.
    pub setup_command: String,
    /// Files git ignores that each new worktree gets a copy of, as git
    /// pathspecs from the project's folder (`.env`, `config/*.local`).
    pub copy_files: Vec<String>,
}

pub fn read_daemon(conn: &Connection) -> anyhow::Result<DaemonSettings> {
    Ok(serde_json::from_str(&store::daemon(conn)?).unwrap_or_default())
}

pub fn read_project(conn: &Connection, id: &str) -> anyhow::Result<ProjectSettings> {
    Ok(store::project(conn, id)?
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default())
}

/// A change: what is left out stays as it is.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonSettingsInput {
    pub end_after_minutes: Option<i64>,
    pub branch_prefix: Option<String>,
    pub max_bot_tasks: Option<i64>,
}

/// A change: what is left out stays as it is, and empty is the default again.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettingsInput {
    pub base_branch: Option<String>,
    pub agent: Option<String>,
    pub setup_command: Option<String>,
    pub copy_files: Option<Vec<String>>,
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::bad_request("INVALID_SETTING", message)
}

/// Whether git takes `name` as a branch's name (`git check-ref-format`, with
/// the rules that matter for what a user types). Checked here, as there may
/// be no repository to ask in.
fn is_branch_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_BRANCH
        && !name.starts_with('-')
        && name != "@"
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c))
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

impl DaemonSettingsInput {
    fn apply(self, to: &mut DaemonSettings) -> Result<(), ApiError> {
        if let Some(minutes) = self.end_after_minutes {
            if !(0..=MAX_END_AFTER_MINUTES).contains(&minutes) {
                return Err(invalid("A chat marked done can wait 30 days at most."));
            }
            to.end_after_minutes = minutes;
        }
        if let Some(prefix) = self.branch_prefix {
            let prefix = prefix.trim().trim_end_matches('/');
            to.branch_prefix = if prefix.is_empty() {
                DaemonSettings::default().branch_prefix
            } else if is_branch_name(prefix) {
                prefix.into()
            } else {
                return Err(invalid(format!(
                    "Git does not allow {prefix:?} in a branch name."
                )));
            };
        }
        if let Some(tasks) = self.max_bot_tasks {
            if !(1..=MAX_BOT_TASKS).contains(&tasks) {
                return Err(invalid(format!(
                    "A bot can run between 1 and {MAX_BOT_TASKS} tasks at once."
                )));
            }
            to.max_bot_tasks = tasks;
        }
        Ok(())
    }
}

impl ProjectSettingsInput {
    /// Checks everything but that the base branch exists.
    pub fn apply(self, to: &mut ProjectSettings) -> Result<(), ApiError> {
        if let Some(branch) = self.base_branch {
            let branch = branch.trim();
            if !branch.is_empty() && !is_branch_name(branch) {
                return Err(invalid(format!("{branch:?} is not a branch name.")));
            }
            to.base_branch = branch.into();
        }
        if let Some(agent) = self.agent {
            let agent = agent.trim();
            if !agent.is_empty() && Harness::parse(agent).is_none() {
                return Err(invalid(format!("Unknown agent {agent:?}.")));
            }
            to.agent = agent.into();
        }
        if let Some(command) = self.setup_command {
            let command = command.trim();
            if command.len() > MAX_COMMAND || command.contains('\0') {
                return Err(invalid("The setup command is too long."));
            }
            // `cmd` would run the first line only.
            if command.contains(['\n', '\r']) {
                return Err(invalid(
                    "The setup command is one line. Join several with &&, or run a script.",
                ));
            }
            to.setup_command = command.into();
        }
        if let Some(files) = self.copy_files {
            let files: Vec<String> = files
                .iter()
                .map(|f| f.trim().replace('\\', "/"))
                .filter(|f| !f.is_empty())
                .collect();
            if files.len() > MAX_COPIED {
                return Err(invalid(format!("List {MAX_COPIED} files at most.")));
            }
            for file in &files {
                let outside = file.starts_with('/')
                    || file.contains(':')
                    || file.contains('\0')
                    || file.split('/').any(|part| part == "..");
                if outside {
                    return Err(invalid(format!(
                        "{file:?} is not a path inside the project's folder."
                    )));
                }
            }
            to.copy_files = files;
        }
        Ok(())
    }
}

fn store_failed(e: anyhow::Error) -> ApiError {
    ApiError::internal_cause(
        "SETTINGS_STORE_FAILED",
        "Failed to read or write the settings",
        &e,
    )
}

/// `GET /api/v1/settings` → `{settings}`.
pub async fn get_handler(State(store): State<Store>) -> Result<Json<Value>, ApiError> {
    let settings = store.read(read_daemon).await.map_err(store_failed)?;
    Ok(Json(json!({ "settings": settings })))
}

/// `PATCH /api/v1/settings`: changes what the body names → `{settings}`.
pub async fn patch_handler(
    State(store): State<Store>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let input: DaemonSettingsInput =
        serde_json::from_slice(&body).map_err(|e| ApiError::invalid_json(&e))?;
    let (saved, _) = store
        .write(move |c| {
            let mut settings = read_daemon(c)?;
            if let Err(wrong) = input.apply(&mut settings) {
                return Ok((Err(wrong), Vec::new()));
            }
            orc_store::preferences::set_daemon(c, &serde_json::to_string(&settings)?)?;
            Ok((Ok(settings), Vec::new()))
        })
        .await
        .map_err(store_failed)?;
    Ok(Json(json!({ "settings": saved? })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_settings_keep_defaults_for_what_is_missing() {
        let read: DaemonSettings = serde_json::from_str(r#"{"maxBotTasks":5,"later":1}"#).unwrap();
        assert_eq!(read.max_bot_tasks, 5);
        assert_eq!(read.end_after(), TimeDelta::hours(12));
        assert_eq!(read.branch_prefix, "orchestrator");
    }

    #[test]
    fn branch_names() {
        for ok in ["main", "release/1.2", "alex", "feature-x", "ä"] {
            assert!(is_branch_name(ok), "{ok}");
        }
        for bad in [
            "", "-x", "a b", "a..b", "/a", "a/", "a//b", ".a", "a/.b", "a.lock", "a:b", "a~1",
            "@{-1}", "@", "a\\b", "a.",
        ] {
            assert!(!is_branch_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_daemon_s_settings_are_checked() {
        let apply = |input: Value| {
            let mut s = DaemonSettings::default();
            serde_json::from_value::<DaemonSettingsInput>(input)
                .unwrap()
                .apply(&mut s)
                .map(|()| s)
        };
        assert_eq!(
            apply(json!({"branchPrefix": " alex/ "}))
                .unwrap()
                .branch_prefix,
            "alex"
        );
        assert_eq!(
            apply(json!({"branchPrefix": ""})).unwrap(),
            DaemonSettings::default()
        );
        assert_eq!(
            apply(json!({"endAfterMinutes": 0})).unwrap().end_after(),
            TimeDelta::zero()
        );
        for bad in [
            json!({"branchPrefix": "a b"}),
            json!({"endAfterMinutes": -1}),
            json!({"endAfterMinutes": 999_999}),
            json!({"maxBotTasks": 0}),
            json!({"maxBotTasks": 11}),
        ] {
            assert_eq!(
                apply(bad.clone()).unwrap_err().code,
                "INVALID_SETTING",
                "{bad}"
            );
        }
    }

    #[test]
    fn a_project_s_settings_are_checked() {
        let apply = |input: Value| {
            let mut s = ProjectSettings::default();
            serde_json::from_value::<ProjectSettingsInput>(input)
                .unwrap()
                .apply(&mut s)
                .map(|()| s)
        };
        let set = apply(json!({
            "baseBranch": " develop ", "agent": "codex", "setupCommand": "npm ci",
            "copyFiles": [".env", " ", "config\\*.local"],
        }))
        .unwrap();
        assert_eq!(set.base_branch, "develop");
        assert_eq!(set.copy_files, [".env", "config/*.local"]);
        for bad in [
            json!({"baseBranch": "--upload-pack=x"}),
            json!({"agent": "nobody"}),
            json!({"setupCommand": "a\nb"}),
            json!({"copyFiles": ["../secret"]}),
            json!({"copyFiles": ["/etc/passwd"]}),
            json!({"copyFiles": ["C:/x"]}),
            json!({"copyFiles": [":(top)x"]}),
        ] {
            assert_eq!(
                apply(bad.clone()).unwrap_err().code,
                "INVALID_SETTING",
                "{bad}"
            );
        }
    }
}
