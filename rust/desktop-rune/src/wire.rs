//! The daemon's JSON as the app reads it (`desktop/src/shared/bridge.ts`), and qualified ids.
//!
//! Every project and chat is named `<daemon id>:<id>` in the app; `Api` strips the prefix on the way out.
#![allow(dead_code, reason = "the wire's shape, not all of it on screen yet")]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// This computer's own daemon.
pub const LOCAL_DAEMON: &str = "local";
/// The server `ORC_REMOTE_URL` names for one run.
pub const ENV_DAEMON: &str = "env";

pub fn qualify(daemon: &str, id: &str) -> String {
    format!("{daemon}:{id}")
}

/// The daemon and its own id behind a qualified id; an unqualified one is this computer's.
pub fn split_id(qualified: &str) -> (&str, &str) {
    match qualified.split_once(':') {
        Some((daemon, id)) if !daemon.is_empty() && !id.is_empty() => (daemon, id),
        _ => (LOCAL_DAEMON, qualified),
    }
}

pub fn daemon_of(qualified: &str) -> &str {
    split_id(qualified).0
}

/// Whether it lives on another machine, whose folders this one cannot open.
pub fn is_remote(qualified: &str) -> bool {
    daemon_of(qualified) != LOCAL_DAEMON
}

macro_rules! wire {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $field:ident: $ty:ty,)* })*) => {
        $($(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name { $($(#[$fm])* pub $field: $ty,)* })*
    };
}

wire! {
    ProjectSummary { id: String, name: String, path: String, kind: String, session_prefix: String, folder_missing: bool, /** The agent its chats start with; empty for the app's own default. */ default_agent: String, }
    Project { id: String, name: String, kind: String, path: String, repo: String, default_branch: String, folder_missing: bool, agent: String, /** None from a daemon too old to have them. */ settings: Option<ProjectSettings>, }
    /// What a project's new chats start from, and what their worktrees need. Empty is the default.
    ProjectSettings { base_branch: String, agent: String, setup_command: String, copy_files: Vec<String>, }
    /// What a daemon does with all its chats (`GET /api/v1/settings`).
    DaemonSettings { end_after_minutes: u32, branch_prefix: String, max_bot_tasks: u32, }
    Activity0 { state: String, last_activity_at: String, }
    BaseRef { #[serde(rename = "ref")] name: String, sha: String, }
    Workspace { kind: String, path: Option<String>, base: Option<BaseRef>, state: String, note: Option<String>, bot_id: Option<String>, }
    /// A chat's pull request in short, as the lists carry it.
    SessionPull { url: String, number: i64, state: String, ci: String, review: String, mergeability: String, updated_at: String, }
    /// A chat. `status`: `working`, `needs_input`, `done`, `idle`, `exited` or `terminated`.
    SessionView {
        id: String, project_id: String, display_name: String, mode: String, harness: String, status: String, display_status: String,
        activity: Activity0, is_terminated: bool, provision_state: Option<String>, provision_error: Option<String>,
        last_turn_error: Option<String>, hibernated_at: Option<String>, done_at: Option<String>, ends_at: Option<String>,
        branch: Option<String>, workspace_path: Option<String>, workspace: Option<Workspace>, prs: Option<Vec<SessionPull>>,
        created_at: String, updated_at: String,
    }
    DiffFile { path: String, status: String, additions: i64, deletions: i64, }
    TurnDiff { files: Vec<DiffFile>, truncated: bool, }
    /// `state`: `queued`, `running`, `completed`, `interrupted`, `failed` or `cancelled`.
    Turn {
        id: String, state: String, requested_at: String, started_at: Option<String>, completed_at: Option<String>,
        error_message: Option<String>, failure_code: Option<String>, anchor_sequence: i64, diff: Option<TurnDiff>,
    }
    MessageFile { id: String, name: String, size: u64, }
    ContentPart { #[serde(rename = "type")] kind: String, mime_type: String, }
    Message {
        id: String, sequence: i64, revision: i64, role: String, origin: String, text: String, streaming: bool, created_at: String,
        turn_id: Option<String>, client_message_id: Option<String>, content: Option<Vec<ContentPart>>, files: Option<Vec<MessageFile>>,
    }
    ApprovalOption { id: String, name: String, kind: String, }
    QuestionOption { label: String, description: Option<String>, }
    AgentQuestion { question: String, header: Option<String>, multi_select: bool, options: Vec<QuestionOption>, }
    PlanEntry { content: String, status: String, priority: String, }
    ActivityDetail {
        text: Option<String>, options: Option<Vec<ApprovalOption>>, decision: Option<String>, preview: Option<String>,
        questions: Option<Vec<AgentQuestion>>, answers: Option<BTreeMap<String, Value>>, entries: Option<Vec<PlanEntry>>, locations: Option<Vec<String>>,
        #[serde(flatten)] other: BTreeMap<String, Value>,
    }
    /// `activity_kind`: `command`, `file_change`, `reasoning`, `plan`, `approval`, `mcp_tool`, …
    /// `status`: `running`, `completed`, `failed`, `cancelled`, `pending` or `resolved`.
    Activity {
        id: String, sequence: i64, revision: i64, activity_kind: String, status: String, summary: String, created_at: String,
        turn_id: Option<String>, request_id: Option<String>, detail: Option<ActivityDetail>,
    }
    /// Absent fields are left out when sent.
    TurnSettings {
        #[serde(skip_serializing_if = "Option::is_none")] model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] reasoning_effort: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] fast_mode: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")] approval_mode: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] plan_mode: Option<bool>,
    }
    Usage { context_used: u64, context_window: u64, }
    /// What goes on after the step that started it. `kind`: `shell`, `agent` or `other`.
    BackgroundTask { id: String, kind: String, description: String, command: Option<String>, tool_call_id: Option<String>, started_at: String, }
    /// `controller`: `connecting`, `ready`, `busy`, `hibernated` or `stopped`.
    Conversation {
        conversation_id: String, session_id: String, controller: String, title: String, latest_sequence: i64,
        turns: Vec<Turn>, messages: Vec<Message>, activities: Vec<Activity>, settings: Option<TurnSettings>, usage: Option<Usage>,
        background: Vec<BackgroundTask>,
    }
    ChatModel { id: String, display_name: String, description: Option<String>, default: bool, efforts: Option<Vec<String>>, default_effort: Option<String>, fast: Option<bool>, }
    PermissionModeChoice { approval_mode: String, plan_mode: bool, name: String, description: Option<String>, }
    ModelsResponse { models: Vec<ChatModel>, selected: TurnSettings, permission_modes: Vec<PermissionModeChoice>, }
    Skill { name: String, display_name: String, description: Option<String>, input_hint: Option<String>, source: Option<String>, }
    SkillsResponse { skills: Vec<Skill>, from_other_project: bool, }
    ImageContent { mime_type: String, data: String, }
    /// `GET /api/v1/daemon`.
    DaemonDetails { service: String, version: String, pid: u32, started_at: String, home: String, data_dir: String, features: Option<Vec<String>>, }
    /// One change from a daemon's event stream; its ids are qualified.
    ChangeEvent { #[serde(skip)] daemon_id: String, seq: i64, project_id: String, session_id: Option<String>, #[serde(rename = "type")] kind: String, payload: Value, created_at: String, }
}

impl SessionView {
    /// A chat's name, or a stand-in until it has one.
    pub fn title(&self) -> String {
        match self.display_name.trim() {
            "" => format!("Chat {}", self.id.rsplit('-').next().unwrap_or_default()).trim().to_owned(),
            name => name.to_owned(),
        }
    }

    /// The daemon's label, except that an ended chat reads Done.
    pub fn status_text(&self) -> &str {
        if self.status == "terminated" { "Done" } else { &self.display_status }
    }

    /// A chat with no project, run in a folder of its own.
    pub fn is_plain(&self) -> bool {
        self.workspace.as_ref().is_some_and(|w| w.kind == "chat")
    }

    /// The folder its agent works in.
    pub fn folder(&self) -> Option<&str> {
        self.workspace_path.as_deref().or_else(|| self.workspace.as_ref()?.path.as_deref())
    }

    pub fn qualified(mut self, daemon: &str) -> Self {
        self.id = qualify(daemon, &self.id);
        if !self.project_id.is_empty() {
            self.project_id = qualify(daemon, &self.project_id);
        }
        self
    }
}

impl Conversation {
    pub fn is_busy(&self) -> bool {
        self.controller == "busy" || self.turns.iter().any(|t| t.state == "running")
    }
}

/// One daemon the app is connected to.
#[derive(Clone, Debug, PartialEq)]
pub struct DaemonInfo {
    pub id: String,
    /// "This computer", or the server's name or `host:port`.
    pub label: String,
    pub state: DaemonState,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum DaemonState {
    #[default]
    Starting,
    Ready(DaemonReady),
    Failed { message: String, detail: Option<String>, reason: Option<FailReason> },
}

/// Only for a server: it does not answer (retried by itself), or it refused the token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FailReason {
    Unreachable,
    Unauthorized,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DaemonReady {
    pub pid: u32,
    pub version: String,
    pub home: String,
    /// `127.0.0.1:port`, or the server's `host:port`.
    pub address: String,
    /// The server runs another major or minor version than this app: (app, daemon).
    pub version_mismatch: Option<(String, String)>,
}

impl DaemonState {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    /// Changes when the daemon (re)starts or reconnects; None while it is not ready.
    pub fn ready_key(&self) -> Option<String> {
        match self {
            Self::Ready(r) => Some(format!("{}:{}:{}", r.pid, r.address, r.version)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_split_at_the_first_colon() {
        assert_eq!(split_id("local:orc-1"), ("local", "orc-1"));
        assert_eq!(split_id("a:b:c"), ("a", "b:c"));
        assert_eq!(split_id("orc-1"), ("local", "orc-1"));
    }

    #[test]
    fn a_chat_reads_with_fields_missing_or_null() {
        let s: SessionView = serde_json::from_str(r#"{"id":"orc-7","projectId":"orc","displayName":" ","doneAt":null,"extra":1}"#).unwrap();
        let s = s.qualified("local");
        assert_eq!((s.id.as_str(), s.project_id.as_str(), s.title().as_str()), ("local:orc-7", "local:orc", "Chat 7"));
        let plain: SessionView = serde_json::from_str(r#"{"id":"chat-1","projectId":"","workspace":{"kind":"chat"}}"#).unwrap();
        assert!(plain.is_plain() && plain.qualified("local").project_id.is_empty());
    }
}
