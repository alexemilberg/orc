//! The sub-agents Codex starts. Each works in a thread of its own, whose
//! items become steps of the call that started it (`_meta.orc.parent`); how
//! the agent is doing goes on that call (`_meta.orc.agent`).

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::convert::Converter;

/// What is kept of threads whose start was not reported yet.
const MAX_EARLY_THREADS: usize = 32;
const MAX_EARLY: usize = 500;

struct Helper {
    /// The call that started it.
    call: String,
    converter: Converter,
    /// Its last message, the report once its turn is over.
    said: String,
    ended: bool,
}

pub struct Helpers {
    cwd: PathBuf,
    /// By thread.
    known: HashMap<String, Helper>,
    /// What a thread sent before we knew which call started it.
    early: HashMap<String, Vec<(String, Value)>>,
    /// A thread's name and role.
    about: HashMap<String, Value>,
}

fn agent_update(call: &str, agent: Value) -> Value {
    json!({
        "sessionUpdate": "tool_call_update", "toolCallId": call,
        "_meta": { "orc": { "agent": agent } },
    })
}

impl Helpers {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            known: HashMap::new(),
            early: HashMap::new(),
            about: HashMap::new(),
        }
    }

    /// The tool call of the item an approval is about, if a helper made it.
    pub fn open_call(&self, item: &str) -> Option<&Value> {
        self.known
            .values()
            .find_map(|h| h.converter.open_call(item))
    }

    /// The updates for a notification of another thread than the chat's.
    pub fn notification(&mut self, method: &str, params: &Value) -> Vec<Value> {
        if method == "thread/started" {
            return self.introduced(&params["thread"]);
        }
        if !matches!(
            method,
            "turn/started" | "turn/completed" | "item/started" | "item/completed"
        ) {
            return vec![];
        }
        let thread = params["threadId"].as_str().unwrap_or("");
        let Some(helper) = self.known.get_mut(thread) else {
            if self.early.contains_key(thread) || self.early.len() < MAX_EARLY_THREADS {
                let early = self.early.entry(thread.to_string()).or_default();
                if early.len() < MAX_EARLY {
                    early.push((method.to_string(), params.clone()));
                }
            }
            return vec![];
        };
        match method {
            "turn/started" => {
                helper.said.clear();
                self.now(thread, "running", None)
            }
            "turn/completed" => {
                let turn = &params["turn"];
                let state = match turn["status"].as_str() {
                    Some("failed") => "failed",
                    Some("interrupted") => "stopped",
                    _ => "completed",
                };
                let said = std::mem::take(&mut helper.said);
                let error = turn["error"]["message"].as_str().map(str::to_string);
                let report = error.or(Some(said)).filter(|r| !r.trim().is_empty());
                self.now(thread, state, report.as_deref())
            }
            _ => {
                let item = &params["item"];
                if item["type"] == "agentMessage"
                    && let Some(text) = item["text"].as_str().filter(|t| !t.trim().is_empty())
                {
                    helper.said = text.to_string();
                }
                let steps = helper.converter.notification(method, params);
                let mut updates: Vec<Value> = steps
                    .into_iter()
                    .filter(|u| {
                        matches!(
                            u["sessionUpdate"].as_str(),
                            Some(
                                "tool_call"
                                    | "tool_call_update"
                                    | "agent_message_chunk"
                                    | "agent_thought_chunk"
                            )
                        )
                    })
                    .map(|mut step| {
                        step["_meta"]["orc"]["parent"] = json!(helper.call);
                        step
                    })
                    .collect();
                // A helper can have helpers.
                updates.extend(self.item(method, item));
                updates
            }
        }
    }

    /// What an item, of any thread, says about helpers.
    pub fn item(&mut self, method: &str, item: &Value) -> Vec<Value> {
        let mut updates = Vec::new();
        let id = item["id"].as_str().unwrap_or("");
        match item["type"].as_str() {
            Some("collabAgentToolCall") if method == "item/completed" => {
                if item["tool"] == "spawnAgent" {
                    let started = item["receiverThreadIds"].as_array();
                    for thread in started.into_iter().flatten().filter_map(Value::as_str) {
                        updates.extend(self.started(thread, id, &item["model"], None));
                    }
                }
                for (thread, agent) in item["agentsStates"].as_object().into_iter().flatten() {
                    let state = match agent["status"].as_str() {
                        Some("completed") => "completed",
                        Some("errored") => "failed",
                        Some("interrupted" | "shutdown") => "stopped",
                        _ => continue,
                    };
                    updates.extend(self.ended(thread, state, agent["message"].as_str()));
                }
            }
            Some("subAgentActivity") => {
                let thread = item["agentThreadId"].as_str().unwrap_or("");
                match item["kind"].as_str() {
                    Some("started") if !self.known.contains_key(thread) => {
                        // No call of its own to go on: this is it.
                        updates.push(json!({
                            "sessionUpdate": "tool_call", "toolCallId": id,
                            "title": "Start an agent", "kind": "think", "status": "completed",
                        }));
                        let name = item["agentPath"]
                            .as_str()
                            .and_then(|p| p.rsplit('/').next());
                        updates.extend(self.started(thread, id, &item["model"], name));
                    }
                    Some("completed") => updates.extend(self.ended(thread, "completed", None)),
                    Some("interrupted") => updates.extend(self.ended(thread, "stopped", None)),
                    _ => {}
                }
            }
            _ => {}
        }
        updates
    }

    /// A thread's name and role, which can come before or after its start.
    fn introduced(&mut self, thread: &Value) -> Vec<Value> {
        let Some(id) = thread["id"].as_str() else {
            return vec![];
        };
        let mut about = json!({});
        for (key, field) in [("name", "agentNickname"), ("type", "agentRole")] {
            if let Some(value) = thread[field].as_str().filter(|v| !v.is_empty()) {
                about[key] = json!(value);
            }
        }
        if about == json!({}) {
            return vec![];
        }
        if let Some(helper) = self.known.get(id) {
            return vec![agent_update(&helper.call, about)];
        }
        if self.about.len() < MAX_EARLY_THREADS {
            self.about.insert(id.to_string(), about);
        }
        vec![]
    }

    fn started(
        &mut self,
        thread: &str,
        call: &str,
        model: &Value,
        name: Option<&str>,
    ) -> Vec<Value> {
        if self.known.contains_key(thread) {
            return vec![];
        }
        let mut agent = json!({ "background": true, "state": "running" });
        if model.is_string() {
            agent["model"] = model.clone();
        }
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            agent["name"] = json!(name);
        }
        if let Some(Value::Object(about)) = self.about.remove(thread) {
            for (key, value) in about {
                agent[key] = value;
            }
        }
        let helper = Helper {
            call: call.to_string(),
            converter: Converter::new(self.cwd.clone()),
            said: String::new(),
            ended: false,
        };
        self.known.insert(thread.to_string(), helper);
        let mut updates = vec![agent_update(call, agent)];
        for (method, params) in self.early.remove(thread).unwrap_or_default() {
            updates.extend(self.notification(&method, &params));
        }
        updates
    }

    /// Another agent's word on how a helper ended; its own turn may have said
    /// it already.
    fn ended(&mut self, thread: &str, state: &str, report: Option<&str>) -> Vec<Value> {
        if self.known.get(thread).is_none_or(|h| h.ended) {
            return vec![];
        }
        self.now(thread, state, report)
    }

    fn now(&mut self, thread: &str, state: &str, report: Option<&str>) -> Vec<Value> {
        let Some(helper) = self.known.get_mut(thread) else {
            return vec![];
        };
        helper.ended = state != "running";
        let mut agent = json!({ "state": state });
        if let Some(report) = report {
            agent["report"] = json!(report);
        }
        vec![agent_update(&helper.call, agent)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawned() -> Value {
        json!({
            "type": "collabAgentToolCall", "id": "spawn", "tool": "spawnAgent", "status": "completed",
            "senderThreadId": "main", "receiverThreadIds": ["child"], "agentsStates": {}, "model": "m",
        })
    }

    fn command(step: &str) -> (String, Value) {
        let item = json!({ "type": "commandExecution", "id": "c", "command": "ls", "status": "inProgress" });
        (
            format!("item/{step}"),
            json!({ "threadId": "child", "item": item }),
        )
    }

    fn agent(update: &Value) -> &Value {
        &update["_meta"]["orc"]["agent"]
    }

    #[test]
    fn what_a_helper_does_before_it_is_known_is_kept() {
        let mut h = Helpers::new(PathBuf::from("/p"));
        let thread = json!({ "id": "child", "agentNickname": "Atlas", "agentRole": "explorer" });
        assert!(
            h.notification("thread/started", &json!({ "thread": thread }))
                .is_empty()
        );
        let (method, params) = command("started");
        assert!(h.notification(&method, &params).is_empty());

        let updates = h.item("item/completed", &spawned());
        assert_eq!(updates[0]["toolCallId"], "spawn");
        assert_eq!(
            agent(&updates[0]),
            &json!({ "background": true, "state": "running", "model": "m", "name": "Atlas", "type": "explorer" })
        );
        assert_eq!(updates[1]["title"], "ls");
        assert_eq!(updates[1]["_meta"]["orc"]["parent"], "spawn");
        assert!(h.open_call("c").is_some());
    }

    #[test]
    fn a_helper_ends_once_with_its_last_words_and_can_go_on() {
        let mut h = Helpers::new(PathBuf::from("/p"));
        h.item("item/completed", &spawned());
        let said = json!({ "type": "agentMessage", "id": "m", "text": "All good" });
        let words = h.notification(
            "item/completed",
            &json!({ "threadId": "child", "item": said }),
        );
        assert_eq!(words[0]["content"]["text"], "All good");
        assert_eq!(words[0]["_meta"]["orc"]["parent"], "spawn");
        let turn = json!({ "threadId": "child", "turn": { "status": "completed" } });
        let done = h.notification("turn/completed", &turn);
        assert_eq!(
            agent(&done[0]),
            &json!({ "state": "completed", "report": "All good" })
        );

        // Closing an agent that is done does not stop it.
        let close = json!({
            "type": "collabAgentToolCall", "id": "close", "tool": "closeAgent",
            "receiverThreadIds": ["child"], "agentsStates": { "child": { "status": "shutdown" } },
        });
        assert!(h.item("item/completed", &close).is_empty());
        let again = h.notification("turn/started", &json!({ "threadId": "child" }));
        assert_eq!(agent(&again[0])["state"], "running");
        assert_eq!(
            agent(&h.item("item/completed", &close)[0])["state"],
            "stopped"
        );
    }

    #[test]
    fn an_agent_reported_as_an_activity_gets_a_call_once() {
        let mut h = Helpers::new(PathBuf::from("/p"));
        let started = json!({
            "type": "subAgentActivity", "id": "a", "kind": "started",
            "agentThreadId": "child", "agentPath": "/root/tests",
        });
        let updates = h.item("item/started", &started);
        assert_eq!(updates[0]["sessionUpdate"], "tool_call");
        assert_eq!(agent(&updates[1])["name"], "tests");
        assert!(h.item("item/completed", &started).is_empty());
        assert!(h.item("item/completed", &spawned()).is_empty());
    }
}
