//! The daemon's `/api/v1/schedules`.

use serde_json::{Map, Value, json};

use super::{Schedule, ScheduleRun};
use crate::api::{Api, ApiResult, enc, parse};
use crate::wire::{qualify, split_id};

/// What a new schedule sends to.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// A project's qualified id; with a chat of it, that chat.
    Project(String, Option<String>),
    /// Plain chats on this daemon, or one of them.
    Plain(String, Option<String>),
    Bot(String),
}

impl Schedule {
    fn qualified(mut self, daemon: &str) -> Self {
        self.id = qualify(daemon, &self.id);
        // One of plain chats has no project: its empty id stays empty.
        if !self.project_id.is_empty() {
            self.project_id = qualify(daemon, &self.project_id);
        }
        self.session_id = self.session_id.filter(|s| !s.is_empty()).map(|s| qualify(daemon, &s));
        self
    }
}

impl Api {
    fn schedule(&self, id: &str, method: &str, rest: &str, body: Option<&Value>) -> ApiResult<Value> {
        let (daemon, own) = split_id(id);
        self.call(daemon, method, &format!("/api/v1/schedules/{}{rest}", enc(own)), body)
    }

    /// A daemon's schedules, each with its latest run.
    pub fn schedules(&self, daemon: &str) -> ApiResult<Vec<Schedule>> {
        let list: Vec<Schedule> = parse(self.call(daemon, "GET", "/api/v1/schedules", None)?["schedules"].take())?;
        let with_run = |s: Schedule| {
            let mut s = s.qualified(daemon);
            // Asked for every one: a skipped run does not set lastRunAt.
            let runs = self.schedule(&s.id, "GET", "/runs?limit=1", None).and_then(|mut v| parse::<Vec<ScheduleRun>>(v["runs"].take()));
            s.last_run = runs.ok().and_then(|r| r.into_iter().next()).map(|r| r.qualified(daemon));
            s
        };
        Ok(list.into_iter().map(with_run).collect())
    }

    pub fn create_schedule(&self, place: &Place, mut body: Map<String, Value>) -> ApiResult<()> {
        let own = |id: &Option<String>| id.as_deref().map(|id| split_id(id).1.to_owned());
        let (daemon, session) = match place {
            Place::Project(id, chat) => {
                let (daemon, project) = split_id(id);
                body.insert("projectId".into(), json!(project));
                (daemon, own(chat))
            }
            Place::Plain(daemon, chat) => {
                body.insert("kind".into(), json!("chat"));
                (daemon.as_str(), own(chat))
            }
            Place::Bot(id) => {
                body.insert("kind".into(), json!("bot"));
                (split_id(id).0, Some(split_id(id).1.to_owned()))
            }
        };
        if let Some(session) = session {
            body.insert("sessionId".into(), json!(session));
        }
        self.call(daemon, "POST", "/api/v1/schedules", Some(&Value::Object(body))).map(drop)
    }

    pub fn update_schedule(&self, id: &str, changes: Map<String, Value>) -> ApiResult<()> {
        self.schedule(id, "PATCH", "", Some(&Value::Object(changes))).map(drop)
    }

    pub fn delete_schedule(&self, id: &str) -> ApiResult<()> {
        self.schedule(id, "DELETE", "", None).map(drop)
    }

    /// Fires it now; when it runs next does not change.
    pub fn run_schedule(&self, id: &str) -> ApiResult<ScheduleRun> {
        let run: ScheduleRun = parse(self.schedule(id, "POST", "/run", None)?["run"].take())?;
        Ok(run.qualified(split_id(id).0))
    }
}
