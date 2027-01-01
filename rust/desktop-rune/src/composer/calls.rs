//! The daemon calls for writing to agents and starting chats (`lib/api.ts`).

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::Choice;
use super::choices::harness_id;
use crate::api::{Api, ApiError, ApiResult, enc, parse};
use crate::platform;
use crate::wire::{ImageContent, ModelsResponse, SessionView, SkillsResponse, TurnSettings, split_id};

/// What a message carries beside its text: images inside it, files by the ids their upload gave.
#[derive(Clone, Default)]
pub struct Attached {
    pub images: Vec<Arc<ImageContent>>,
    pub files: Vec<String>,
}

impl Attached {
    fn fields(&self) -> Map<String, Value> {
        let mut out = Map::new();
        if !self.images.is_empty() {
            out.insert("attachments".into(), self.images.iter().map(|i| json!(**i)).collect());
        }
        if !self.files.is_empty() {
            out.insert("files".into(), json!(self.files));
        }
        out
    }
}

/// Whose clock and region a message is from: the daemon may be in another country.
fn sender() -> Map<String, Value> {
    let mut out = Map::from_iter([("timeZone".to_owned(), json!(platform::time_zone()))]);
    if let Some(locale) = platform::locale() {
        out.insert("locale".into(), json!(locale));
    }
    out
}

fn body(base: Value, parts: impl IntoIterator<Item = Map<String, Value>>) -> Value {
    let mut out = base.as_object().cloned().unwrap_or_default();
    parts.into_iter().for_each(|p| out.extend(p));
    Value::Object(out)
}

fn ignores_images(features: Option<&[String]>) -> bool {
    !features.is_some_and(|f| f.iter().any(|x| x == "firstMessageAttachments"))
}

impl Api {
    pub fn chat_models(&self, chat: &str) -> ApiResult<ModelsResponse> {
        self.read_session(chat, "GET", "/conversation/models", None)
    }

    /// What `agent` last offered on this computer.
    pub fn agent_models(&self, daemon: &str, agent: &str) -> ApiResult<ModelsResponse> {
        self.read(daemon, "GET", &format!("/api/v1/agents/{}/models", enc(agent)), None)
    }

    pub fn chat_skills(&self, chat: &str) -> ApiResult<SkillsResponse> {
        self.read_session(chat, "GET", "/conversation/skills", None)
    }

    /// The commands a new chat with `agent` in the project will likely have.
    pub fn agent_skills(&self, agent: &str, project: &str) -> ApiResult<SkillsResponse> {
        let (daemon, own) = split_id(project);
        self.read(daemon, "GET", &format!("/api/v1/agents/{}/skills?projectId={}", enc(agent), enc(own)), None)
    }

    pub fn set_chat_settings(&self, chat: &str, change: &TurnSettings) -> ApiResult<()> {
        self.session(chat, "PATCH", "/conversation/settings", Some(&json!(change))).map(drop)
    }

    pub fn send_message(&self, chat: &str, text: &str, client_id: &str, attached: &Attached) -> ApiResult<()> {
        let body = body(json!({"text": text, "clientMessageId": client_id}), [attached.fields(), sender()]);
        self.session(chat, "POST", "/conversation/messages", Some(&body)).map(drop)
    }

    pub fn upload_file(&self, daemon: &str, name: &str, bytes: &[u8]) -> ApiResult<String> {
        let mut res = self.upload(daemon, &format!("/api/v1/attachments?name={}", enc(name)), bytes).map_err(|e| match e.status {
            404 => ApiError { message: "This server's orc is too old to take files. Update it first.".into(), ..e },
            _ => e,
        })?;
        parse(res["file"]["id"].take())
    }

    /// Uploads a message's files to the daemon it goes to; their ids, or why not.
    pub fn upload_files(&self, daemon: &str, files: &[(String, PathBuf)]) -> Result<Vec<String>, String> {
        let one = |(name, path): &(String, PathBuf)| {
            let bytes = std::fs::read(path).map_err(|_| format!("{name} can no longer be read. Remove it, or attach it again."))?;
            self.upload_file(daemon, name, &bytes).map_err(|e| format!("Could not attach {name}: {e}"))
        };
        files.iter().map(one).collect()
    }

    /// An older daemon ignores a first message's images without a word, so ask before starting the chat.
    /// Files need no asking: their upload fails there.
    fn refuse_ignored_images(&self, daemon: &str, attached: &Attached) -> ApiResult<()> {
        if attached.images.is_empty() || !ignores_images(self.daemon_details(daemon)?.features.as_deref()) {
            return Ok(());
        }
        let message = "This server's orc is too old to start a chat with images. Update it, or send them in the chat once it has started.";
        Err(ApiError { status: 501, ..ApiError::new("NOT_SUPPORTED", message) })
    }

    fn start(&self, daemon: &str, body: &Value) -> ApiResult<SessionView> {
        let s: SessionView = parse(self.call(daemon, "POST", "/api/v1/sessions", Some(body))?["session"].take())?;
        Ok(s.qualified(daemon))
    }

    /// Starts a chat in the project, on the project's daemon.
    pub fn start_chat(&self, project: &str, prompt: &str, with: &Choice, attached: &Attached) -> ApiResult<SessionView> {
        let (daemon, own) = split_id(project);
        self.refuse_ignored_images(daemon, attached)?;
        let base = json!({"projectId": own, "prompt": prompt, "harness": harness_id(&with.harness), "mode": "chat"});
        self.start(daemon, &body(base, [with.start_fields(), attached.fields()]))
    }

    /// Starts a plain chat on `daemon`'s computer, where it is kept.
    pub fn start_plain_chat(&self, daemon: &str, prompt: &str, with: &Choice, attached: &Attached) -> ApiResult<SessionView> {
        self.refuse_ignored_images(daemon, attached)?;
        let base = json!({"kind": "chat", "prompt": prompt, "harness": harness_id(&with.harness)});
        self.start(daemon, &body(base, [with.start_fields(), attached.fields(), sender()]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_names_only_what_it_carries() {
        assert_eq!(body(json!({"text": "hi"}), [Attached::default().fields()]), json!({"text": "hi"}));
        let image = Arc::new(ImageContent { mime_type: "image/png".into(), data: "AA==".into() });
        let attached = Attached { images: vec![image], files: vec!["f1".into()] };
        assert_eq!(Value::Object(attached.fields()), json!({"attachments": [{"mimeType": "image/png", "data": "AA=="}], "files": ["f1"]}));
    }

    #[test]
    fn a_daemon_that_does_not_say_so_ignores_first_images() {
        assert!(ignores_images(None));
        assert!(ignores_images(Some(&["other".into()])));
        assert!(!ignores_images(Some(&["firstMessageAttachments".into()])));
    }
}
