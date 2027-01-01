//! The ACP agent: JSON-RPC over our stdin and stdout, one `codex app-server`
//! per session. The ACP session id is Codex's thread id.
//!
//! When Codex dies, so do we: the daemon tells the user, and starts us again
//! on the same conversation with their next message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::Profile;
use crate::app_server::Codex;
use crate::bot;
use crate::chat;
use crate::convert::{Converter, text_content, tool_name};
use crate::files;
use crate::helpers::Helpers;
use crate::rpc::{
    AUTH_REQUIRED, Answer, INVALID_PARAMS, Incoming, METHOD_NOT_FOUND, Peer, RESOURCE_NOT_FOUND,
    RpcError, write_lines,
};
use crate::settings::{ACCEPT_EDITS, AUTO, BYPASS, DEFAULT, MODE_CONFIG_ID, Model, PLAN, Settings};

/// The ACP protocol version we speak.
const PROTOCOL_VERSION: u64 = 1;

/// How long a cancelled turn may take to wind down before we call it
/// cancelled anyway.
const FORCE_CANCEL_GRACE: Duration = Duration::from_secs(30);

/// orc's own tool server; its tools only act on the chat they run in, so
/// they are allowed without asking.
pub(crate) const ORC_SERVER: &str = "orc";

/// The options of an approval, and of a request with questions.
const ALLOW: &str = "allow";
const ALLOW_ALWAYS: &str = "allow_always";
const REJECT: &str = "reject";
const QUESTION_ANSWER: &str = "answer";
const QUESTION_SKIP: &str = "skip";

/// What Codex is told once the user approved its plan.
const IMPLEMENT_PLAN: &str = "Implement the plan.";

const NOT_SIGNED_IN: &str = "Codex is not signed in. Run `codex login`, then try again.";

/// Where Codex is.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// The `codex` executable; found on `PATH` when unset.
    pub executable: Option<PathBuf>,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            executable: std::env::var_os("CODEX_EXECUTABLE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        }
    }

    /// A bare name is looked up on `PATH` when it is started.
    fn executable(&self) -> PathBuf {
        self.executable.clone().unwrap_or_else(|| "codex".into())
    }
}

// ── Sessions ────────────────────────────────────────────────────────────────

/// How a turn starts.
enum Start {
    /// `turn/start` with this input.
    Input(Vec<Value>),
    /// `review/start` of this target.
    Review(Value),
    /// `thread/compact/start`, whose answer does not name its turn.
    Compact,
}

struct Turn {
    seq: u64,
    /// Codex's id for it, once known.
    id: Option<String>,
    /// Takes the id of the next turn Codex starts.
    claims_next: bool,
    done: oneshot::Sender<Answer>,
}

struct State {
    settings: Settings,
    converter: Converter,
    /// The sub-agents Codex started.
    helpers: Helpers,
    turn: Option<Turn>,
    turns: u64,
    /// Prompts are numbered as they arrive, before they run: a cancel is for
    /// those that came before it, also one that has not begun.
    received: u64,
    running: u64,
    cancelled_to: u64,
    /// Turns that ended before we knew they were ours.
    finished: HashMap<String, Value>,
    /// The plan the running turn proposed.
    plan: Option<Value>,
    /// Codex's questions waiting for the client, by its request id.
    asking: HashMap<String, tokio::task::AbortHandle>,
    /// The skills the user can call as `/name`, and where they are.
    skills: HashMap<String, String>,
}

impl State {
    /// The user stopped the running prompt.
    fn cancelled(&self) -> bool {
        self.running <= self.cancelled_to
    }
}

struct Session {
    id: String,
    cwd: PathBuf,
    client: Arc<Peer>,
    codex: Codex,
    /// orc's own tool server is among the session's.
    has_orc: bool,
    profile: Profile,
    /// A bot's plugin tools that run without asking (`_meta.orc.allowedTools`).
    allowed_tools: Vec<String>,
    /// The chat's attached files (`_meta.orc.filesDir`).
    files_dir: Option<PathBuf>,
    state: Mutex<State>,
    /// One prompt at a time; later ones wait their turn.
    prompting: tokio::sync::Mutex<()>,
}

/// An approval as the client is asked it.
struct Approval {
    call: Value,
    /// What the user must know beyond the title: why, and any access granted.
    notice: String,
}

/// What the user said to an approval.
#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Once,
    Always,
    Refused,
    Cancelled,
}

impl Session {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("session state lock")
    }

    fn update(&self, update: Value) {
        self.client.notify(
            "session/update",
            json!({ "sessionId": self.id, "update": update }),
        );
    }

    /// Handles what Codex sends, in order, until it ends.
    async fn pump(
        self: Arc<Self>,
        mut incoming: mpsc::UnboundedReceiver<Incoming>,
        died: Arc<Notify>,
    ) {
        while let Some(message) = incoming.recv().await {
            match message {
                Incoming::Notification { method, params } => self.notification(&method, &params),
                Incoming::Request { id, method, params } => self.asked(id, method, params),
            }
        }
        if let Some(turn) = self.state().turn.take() {
            let _ = turn.done.send(Err(RpcError::internal("Codex stopped")));
        }
        died.notify_one();
    }

    fn notification(&self, method: &str, params: &Value) {
        if method == "serverRequest/resolved" {
            // Answered, or no longer of interest (its turn was stopped).
            let id = params["requestId"].to_string();
            if let Some(task) = self.state().asking.remove(&id) {
                task.abort();
            }
            return;
        }
        // Never seen, but if a Codex brings back a tool the chat must not have,
        // it is stopped there; its helper agents too.
        if self.profile != Profile::Code
            && method == "item/started"
            && let Some(kind @ ("commandExecution" | "fileChange")) =
                params["item"]["type"].as_str()
        {
            eprintln!("codex: stopped, as it used a tool this chat does not have ({kind})");
            let codex = self.codex.clone();
            tokio::spawn(async move { codex.kill().await });
            return;
        }
        // Sub-agents have threads of their own.
        if params["threadId"] != self.id.as_str() {
            if self.profile == Profile::Code {
                for update in self.state().helpers.notification(method, params) {
                    self.update(update);
                }
            }
            return;
        }
        // Sent under the lock, so nothing overtakes the turn's last updates.
        let mut state = self.state();
        match method {
            "turn/started" => {
                if let Some(turn) = state.turn.as_mut().filter(|t| t.claims_next) {
                    turn.claims_next = false;
                    self.identify(&mut state, params["turn"]["id"].as_str());
                }
            }
            "turn/completed" => {
                let id = params["turn"]["id"].as_str().unwrap_or("").to_string();
                state.finished.insert(id, params["turn"].clone());
                self.settle(&mut state);
            }
            "item/completed" if params["item"]["type"] == "plan" => {
                state.plan = Some(params["item"].clone());
            }
            _ => {
                for update in state.converter.notification(method, params) {
                    self.update(update);
                }
                if self.profile == Profile::Code {
                    for update in state.helpers.item(method, &params["item"]) {
                        self.update(update);
                    }
                }
            }
        }
    }

    /// Notes Codex's id for the running turn.
    fn identify(&self, state: &mut State, id: Option<&str>) {
        let cancelled = state.cancelled();
        let Some(turn) = state.turn.as_mut().filter(|t| t.id.is_none()) else {
            return;
        };
        turn.id = id.map(str::to_string);
        if cancelled {
            self.interrupt(state);
        }
        self.settle(state);
    }

    /// Ends the running turn if Codex said it is over.
    fn settle(&self, state: &mut State) {
        let id = state.turn.as_ref().and_then(|t| t.id.as_ref());
        let Some(ended) = id.and_then(|id| state.finished.remove(id)) else {
            return;
        };
        for update in state.converter.end_turn() {
            self.update(update);
        }
        if let Some(turn) = state.turn.take() {
            let _ = turn.done.send(turn_outcome(&ended, state.cancelled()));
        }
    }

    fn interrupt(&self, state: &State) {
        let Some(turn) = state.turn.as_ref().and_then(|t| t.id.clone()) else {
            return;
        };
        let (codex, thread) = (self.codex.clone(), self.id.clone());
        tokio::spawn(async move {
            let params = json!({ "threadId": thread, "turnId": turn });
            if let Err(err) = codex.request("turn/interrupt", params).await {
                tracing::debug!(error = %err.message, "Codex did not take the interrupt");
            }
        });
    }

    fn cancel(self: &Arc<Self>) {
        let seq = {
            let mut state = self.state();
            state.cancelled_to = state.received;
            self.interrupt(&state);
            state.turn.as_ref().map(|t| t.seq)
        };
        // Codex normally ends the turn at once; never wait forever.
        let Some(seq) = seq else { return };
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(FORCE_CANCEL_GRACE).await;
            let mut state = me.state();
            if state.turn.as_ref().is_some_and(|t| t.seq == seq)
                && let Some(turn) = state.turn.take()
            {
                let _ = turn.done.send(stop("cancelled"));
            }
        });
    }

    // ── Prompts ─────────────────────────────────────────────────────────────

    /// Numbers a prompt that arrived, in the order the client sent it.
    fn arrived(&self) -> u64 {
        let mut state = self.state();
        state.received += 1;
        state.received
    }

    /// `number` is the prompt's ([`Self::arrived`]); `note` is what the app
    /// says beside it (when it was sent).
    async fn prompt(self: &Arc<Self>, number: u64, blocks: &Value, note: Option<&str>) -> Answer {
        let _one_at_a_time = self.prompting.lock().await;
        self.state().running = number;
        let mut start = self.start_for(blocks);
        loop {
            let answer = self.run_turn(start, note).await?;
            if answer["stopReason"] != "end_turn" {
                return Ok(answer);
            }
            let plan = {
                let mut state = self.state();
                let Some(plan) = state.plan.take() else {
                    return Ok(answer);
                };
                // The user left plan mode meanwhile: there is nothing to
                // approve, but the plan is what the turn was for.
                if state.settings.mode != PLAN {
                    if let Some(update) = state.converter.message(&plan) {
                        self.update(update);
                    }
                    return Ok(answer);
                }
                plan
            };
            match self.ask_exit_plan(&plan).await {
                Verdict::Cancelled => return stop("cancelled"),
                Verdict::Refused => return Ok(answer),
                Verdict::Once | Verdict::Always => {
                    start = Start::Input(vec![text_input(IMPLEMENT_PLAN)]);
                }
            }
        }
    }

    /// What a prompt asks for: a turn, or one of the commands we offer.
    fn start_for(&self, blocks: &Value) -> Start {
        let text = prompt_text(blocks);
        let command = text
            .trim()
            .strip_prefix('/')
            .filter(|_| !self.profile.is_bot());
        let command = command.map(|rest| {
            let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            (name.to_string(), args.trim().to_string())
        });
        let mut input = prompt_images(blocks);
        match &command {
            Some((name, args)) if name == "review" && self.profile == Profile::Code => {
                return Start::Review(if args.is_empty() {
                    json!({ "type": "uncommittedChanges" })
                } else {
                    json!({ "type": "custom", "instructions": args })
                });
            }
            Some((name, _)) if name == "compact" => return Start::Compact,
            Some((name, _)) => {
                if let Some(path) = self.state().skills.get(name) {
                    input.push(json!({ "type": "skill", "name": name, "path": path }));
                }
            }
            None => {}
        }
        if !text.is_empty() || input.is_empty() {
            input.push(text_input(&text));
        }
        Start::Input(input)
    }

    /// Runs one turn to its end.
    async fn run_turn(&self, start: Start, note: Option<&str>) -> Answer {
        let (done, ended) = oneshot::channel();
        let mut settings = {
            let mut state = self.state();
            if state.cancelled() {
                return stop("cancelled");
            }
            state.converter.begin_turn();
            state.finished.clear();
            state.plan = None;
            state.turns += 1;
            state.turn = Some(Turn {
                seq: state.turns,
                id: None,
                claims_next: matches!(start, Start::Compact),
                done,
            });
            state.settings.turn_params()
        };
        if let Some(note) = note {
            let note = json!({ "value": note, "kind": "application" });
            settings.insert("additionalContext".into(), json!({ "orc_note": note }));
        }
        let started = self.start_turn(start, settings).await;
        {
            let mut state = self.state();
            match started {
                Ok(answer) => self.identify(&mut state, answer["turn"]["id"].as_str()),
                Err(err) => {
                    state.turn = None;
                    return Err(err);
                }
            }
        }
        ended
            .await
            .unwrap_or_else(|_| Err(RpcError::internal("the turn was dropped")))
    }

    async fn start_turn(&self, start: Start, mut settings: Map<String, Value>) -> Answer {
        settings.insert("threadId".into(), json!(self.id));
        match start {
            Start::Input(input) => {
                settings.insert("input".into(), Value::Array(input));
                self.codex.request("turn/start", settings.into()).await
            }
            Start::Review(target) => {
                // A review takes no settings of its own.
                self.codex
                    .request("thread/settings/update", settings.into())
                    .await?;
                self.codex
                    .request(
                        "review/start",
                        json!({ "threadId": self.id, "target": target }),
                    )
                    .await
            }
            Start::Compact => {
                self.codex
                    .request("thread/compact/start", json!({ "threadId": self.id }))
                    .await
            }
        }
    }

    // ── Approvals and questions ─────────────────────────────────────────────

    /// Something Codex asks us; it goes on once we answer.
    fn asked(self: &Arc<Self>, id: Value, method: String, params: Value) {
        // Built now, while the item it is about is still open.
        let approval = self.approval(&method, &params);
        let me = self.clone();
        let key = id.to_string();
        let mut state = self.state();
        let task = tokio::spawn(async move {
            let answer = me.answer(&method, &params, approval).await;
            // Also waits until the task is listed below.
            me.state().asking.remove(&id.to_string());
            me.codex.peer.reply(id, answer);
        });
        state.asking.insert(key, task.abort_handle());
    }

    async fn answer(&self, method: &str, params: &Value, approval: Approval) -> Answer {
        match method {
            "item/tool/call"
                if self.profile == Profile::Chat && params["tool"] == chat::READ_TOOL =>
            {
                let (arguments, files) = (params["arguments"].clone(), self.files_dir.clone());
                tokio::task::spawn_blocking(move || chat::read(&arguments, files.as_deref()))
                    .await
                    .map_err(|e| RpcError::internal(format!("The file could not be read: {e}")))
            }
            "item/tool/call" if self.profile.is_bot() => {
                let tool = params["tool"].as_str().unwrap_or("");
                let files = self.files_dir.as_deref();
                let answer = bot::call(tool, &params["arguments"], &self.cwd, files).await;
                answer.ok_or_else(|| {
                    RpcError::new(METHOD_NOT_FOUND, format!("There is no tool called {tool}"))
                })
            }
            "mcpServer/elicitation/request"
                if self.profile.is_bot()
                    && params["_meta"]["codex_approval_kind"] == "mcp_tool_call" =>
            {
                let action = match self.ask_for_bot(params, approval).await {
                    Verdict::Once | Verdict::Always => "accept",
                    Verdict::Refused => "decline",
                    Verdict::Cancelled => "cancel",
                };
                let content = if action == "accept" {
                    json!({})
                } else {
                    Value::Null
                };
                Ok(json!({ "action": action, "content": content, "_meta": null }))
            }
            // There is nothing else to approve: a refusal, whatever it is.
            other if self.profile != Profile::Code => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("This chat does not have this: {other}"),
            )),
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let decisions = params["availableDecisions"].as_array();
                let always = decisions.is_none_or(|d| d.iter().any(|d| d == "acceptForSession"));
                let decision = match self.ask(approval, always).await {
                    Verdict::Once => "accept",
                    Verdict::Always => "acceptForSession",
                    Verdict::Refused => "decline",
                    Verdict::Cancelled => "cancel",
                };
                Ok(json!({ "decision": decision }))
            }
            "item/permissions/requestApproval" => {
                let verdict = self.ask(approval, true).await;
                let granted = match verdict {
                    // Only what was asked for; the reply leaves out the rest.
                    Verdict::Once | Verdict::Always => params["permissions"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(_, v)| !v.is_null())
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                    Verdict::Refused | Verdict::Cancelled => Map::new(),
                };
                let scope = if verdict == Verdict::Always {
                    "session"
                } else {
                    "turn"
                };
                Ok(json!({ "permissions": granted, "scope": scope }))
            }
            "mcpServer/elicitation/request" => {
                let meta = &params["_meta"];
                // A form or a page of the server's own: nothing to show it with.
                if meta["codex_approval_kind"] != "mcp_tool_call" {
                    return Ok(json!({ "action": "decline", "content": null, "_meta": null }));
                }
                let persist = &meta["persist"];
                let always = *persist == "session"
                    || persist
                        .as_array()
                        .is_some_and(|p| p.iter().any(|p| p == "session"));
                let verdict = if self.has_orc && params["serverName"] == ORC_SERVER {
                    Verdict::Once
                } else {
                    self.ask(approval, always).await
                };
                Ok(match verdict {
                    Verdict::Once => json!({ "action": "accept", "content": {}, "_meta": null }),
                    Verdict::Always => {
                        json!({ "action": "accept", "content": {}, "_meta": { "persist": "session" } })
                    }
                    Verdict::Refused => {
                        json!({ "action": "decline", "content": null, "_meta": null })
                    }
                    Verdict::Cancelled => {
                        json!({ "action": "cancel", "content": null, "_meta": null })
                    }
                })
            }
            "item/tool/requestUserInput" => self.ask_questions(params, approval.call).await,
            other => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("Method not found: {other}"),
            )),
        }
    }

    /// What an approval request shows.
    fn approval(&self, method: &str, params: &Value) -> Approval {
        let item = params["itemId"].as_str().unwrap_or("");
        let known = {
            let state = self.state();
            let call = state.converter.open_call(item);
            call.or_else(|| state.helpers.open_call(item)).cloned()
        };
        let minimal = |title: &str, kind: &str| {
            let id = if item.is_empty() { "approval" } else { item };
            json!({ "toolCallId": id, "title": title, "kind": kind, "status": "pending" })
        };
        let mut notes: Vec<String> = Vec::new();
        notes.extend(params["reason"].as_str().map(str::to_string));
        let mut call = match method {
            "item/commandExecution/requestApproval" => {
                let command = params["command"].as_str();
                let mut call = known.unwrap_or_else(|| minimal("Terminal", "execute"));
                // The command itself, not what Codex made of it.
                if let Some(command) = command {
                    call["title"] = json!(command);
                    call["rawInput"] = json!({ "command": command, "cwd": params["cwd"] });
                }
                let network = &params["networkApprovalContext"];
                if let Some(host) = network["host"].as_str() {
                    call["title"] = json!(format!("Connect to {host}"));
                    notes.extend(command.map(|c| format!("For `{c}`")));
                }
                if !params["additionalPermissions"].is_null() {
                    notes.push(access(&params["additionalPermissions"]));
                }
                call
            }
            "item/fileChange/requestApproval" => {
                if let Some(root) = params["grantRoot"].as_str() {
                    notes.push(format!("Also allows writing in {root}"));
                }
                known.unwrap_or_else(|| minimal("Edit files", "edit"))
            }
            "item/permissions/requestApproval" => {
                notes.push(access(&params["permissions"]));
                minimal("Allow more access", "other")
            }
            "mcpServer/elicitation/request" => {
                let meta = &params["_meta"];
                let server = params["serverName"].as_str().unwrap_or("");
                let tool = meta["tool_name"].as_str().unwrap_or("tool");
                notes.extend(params["message"].as_str().map(str::to_string));
                let title = tool_name(server, tool);
                let input = &meta["tool_params"];
                let known = self.state().converter.open_tool(&title, input).cloned();
                known.unwrap_or_else(|| {
                    let mut call = minimal(&title, "other");
                    call["rawInput"] = input.clone();
                    call
                })
            }
            _ => {
                let question = params["questions"][0]["question"].as_str();
                minimal(question.unwrap_or("Question"), "other")
            }
        };
        notes.retain(|n| !n.is_empty());
        let notice = notes.join("\n\n");
        if !notice.is_empty() {
            let mut content = vec![text_content(notice.as_str())];
            content.extend(call["content"].as_array().cloned().unwrap_or_default());
            call["content"] = Value::Array(content);
        }
        Approval { call, notice }
    }

    /// Asks the user about a tool call.
    async fn ask(&self, approval: Approval, always: bool) -> Verdict {
        // Switched to during the turn: Codex itself only asks less from the next.
        if self.state().settings.mode == BYPASS {
            return Verdict::Once;
        }
        let mut options =
            vec![json!({ "kind": "reject_once", "name": "Reject", "optionId": REJECT })];
        options.push(json!({ "kind": "allow_once", "name": "Allow", "optionId": ALLOW }));
        if always {
            options.push(json!({ "kind": "allow_always", "name": "Allow for this session", "optionId": ALLOW_ALWAYS }));
        }
        let meta = match approval.notice.as_str() {
            "" => Value::Null,
            notice => json!({ "orc": { "notice": notice } }),
        };
        let outcome = self.request_permission(approval.call, options, meta).await;
        match outcome["optionId"].as_str() {
            Some(ALLOW) => Verdict::Once,
            Some(ALLOW_ALWAYS) if always => Verdict::Always,
            Some(_) => Verdict::Refused,
            None => Verdict::Cancelled,
        }
    }

    /// A bot's plugin wants to run a tool. One that only reads may; for any
    /// other the client is asked, who also remembers what the user always
    /// allows and says in words what it would do.
    async fn ask_for_bot(&self, params: &Value, approval: Approval) -> Verdict {
        let server = params["serverName"].as_str().unwrap_or("");
        // One of the user's own, which are off, can have a plugin's name.
        let Some(name) = bot::own_server(server) else {
            return Verdict::Refused;
        };
        let tool = params["_meta"]["tool_name"].as_str().unwrap_or("");
        let tool = tool_name(server, tool);
        if name == ORC_SERVER || self.allowed_tools.contains(&tool) {
            return Verdict::Once;
        }
        let options = vec![
            json!({ "kind": "allow_once", "name": "Allow", "optionId": ALLOW }),
            json!({ "kind": "allow_always", "name": "Always allow", "optionId": ALLOW_ALWAYS }),
            json!({ "kind": "reject_once", "name": "Deny", "optionId": REJECT }),
        ];
        let meta = json!({ "orc": { "tool": tool } });
        let outcome = self.request_permission(approval.call, options, meta).await;
        match outcome["optionId"].as_str() {
            Some(ALLOW | ALLOW_ALWAYS) => Verdict::Once,
            Some(_) => Verdict::Refused,
            None => Verdict::Cancelled,
        }
    }

    /// `session/request_permission`: the selected outcome, else null.
    async fn request_permission(&self, call: Value, options: Vec<Value>, meta: Value) -> Value {
        let mut params = json!({ "sessionId": self.id, "toolCall": call, "options": options });
        if !meta.is_null() {
            params["_meta"] = meta;
        }
        match self
            .client
            .request("session/request_permission", params)
            .await
        {
            Ok(mut answer) if answer["outcome"]["outcome"] == "selected" => {
                answer["outcome"].take()
            }
            _ => Value::Null,
        }
    }

    /// Codex's questions go to the client in the request's
    /// `_meta.orc.questions`, and the user's words come back in the outcome's
    /// `_meta.orc.answers` by question, as for Claude Code.
    async fn ask_questions(&self, params: &Value, call: Value) -> Answer {
        // Answers are kept in the conversation: no place for a secret.
        let asked: Vec<&Value> = params["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|q| q["isSecret"] != true)
            .collect();
        if asked.is_empty() {
            return Ok(json!({ "answers": {} }));
        }
        let questions: Vec<Value> = asked
            .iter()
            .map(|q| {
                let options = q["options"].as_array().cloned().unwrap_or_default();
                json!({
                    "question": q["question"], "header": q["header"],
                    "options": options, "multiSelect": false,
                })
            })
            .collect();
        let options = vec![
            json!({ "kind": "allow_once", "name": "Submit answers", "optionId": QUESTION_ANSWER }),
            json!({ "kind": "reject_once", "name": "Skip", "optionId": QUESTION_SKIP }),
        ];
        let meta = json!({ "orc": { "questions": questions } });
        let outcome = self.request_permission(call, options, meta).await;
        let mut answers = Map::new();
        if outcome["optionId"] == QUESTION_ANSWER {
            let given = &outcome["_meta"]["orc"]["answers"];
            for q in asked {
                let text = q["question"].as_str().unwrap_or("");
                let words = match &given[text] {
                    Value::Array(several) => json!(several),
                    Value::String(one) => json!([one]),
                    _ => continue,
                };
                let id = q["id"].as_str().unwrap_or("").to_string();
                answers.insert(id, json!({ "answers": words }));
            }
        }
        Ok(json!({ "answers": answers }))
    }

    /// Codex ends its turn with the plan. The user picks the mode to carry
    /// it out in, or keeps planning.
    async fn ask_exit_plan(&self, plan: &Value) -> Verdict {
        let id = plan["id"].as_str().unwrap_or("plan");
        let call = json!({
            "toolCallId": id, "title": "Ready to code?", "kind": "switch_mode", "status": "pending",
            "content": [text_content(plan["text"].as_str().unwrap_or(""))],
        });
        let options = [
            ("allow_always", "Yes, and bypass permissions", BYPASS),
            ("allow_always", "Yes, and use \"auto\" mode", AUTO),
            ("allow_always", "Yes, and auto-accept edits", ACCEPT_EDITS),
            ("allow_once", "Yes, and manually approve edits", DEFAULT),
            ("reject_once", "No, keep planning", PLAN),
        ]
        .map(|(kind, name, mode)| json!({ "kind": kind, "name": name, "optionId": mode }));
        let mut shown = call.clone();
        shown["sessionUpdate"] = json!("tool_call");
        self.update(shown);
        let outcome = self
            .request_permission(call, options.to_vec(), Value::Null)
            .await;
        let verdict = match outcome["optionId"].as_str() {
            None => Verdict::Cancelled,
            Some(PLAN) => Verdict::Refused,
            Some(mode) => {
                let set = self.state().settings.set(MODE_CONFIG_ID, mode);
                if set.is_ok() {
                    Verdict::Once
                } else {
                    Verdict::Refused
                }
            }
        };
        let mut done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": id });
        if verdict == Verdict::Once {
            done["status"] = json!("completed");
            done["title"] = json!("Exited Plan Mode");
        } else {
            done["status"] = json!("failed");
        }
        self.update(done);
        if verdict == Verdict::Once {
            let (mode, options) = {
                let state = self.state();
                (state.settings.mode.clone(), state.settings.config_options())
            };
            self.update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": mode }));
            self.update(
                json!({ "sessionUpdate": "config_option_update", "configOptions": options }),
            );
        }
        verdict
    }

    // ── Commands ────────────────────────────────────────────────────────────

    /// Tells the client which `/` commands there are: ours, and the skills
    /// Codex finds for this folder.
    async fn send_commands(&self) {
        let mut commands = vec![
            json!({ "name": "compact", "description": "Summarize the conversation to free up context", "input": null }),
            json!({ "name": "review", "description": "Review uncommitted changes, or what you describe",
                "input": { "hint": "what to review" } }),
        ];
        if self.profile != Profile::Code {
            // Reviews and skills are for projects, and a bot is only talked to.
            commands.truncate(usize::from(self.profile == Profile::Chat));
            self.update(
                json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }),
            );
            return;
        }
        let listed = self
            .codex
            .request("skills/list", json!({ "cwds": [self.cwd] }))
            .await
            .unwrap_or_default();
        let entries = listed["data"].as_array().into_iter().flatten();
        let mut skills = HashMap::new();
        for skill in entries.flat_map(|e| e["skills"].as_array().into_iter().flatten()) {
            let (Some(name), Some(path)) = (skill["name"].as_str(), skill["path"].as_str()) else {
                continue;
            };
            let taken = matches!(name, "compact" | "review") || skills.contains_key(name);
            if taken || skill["enabled"] == false {
                continue;
            }
            let description = skill["interface"]["shortDescription"]
                .as_str()
                .or(skill["shortDescription"].as_str())
                .or(skill["description"].as_str())
                .unwrap_or("");
            commands.push(json!({ "name": name, "description": description, "input": null }));
            skills.insert(name.to_string(), path.to_string());
        }
        self.state().skills = skills;
        self.update(
            json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }),
        );
    }
}

fn stop(reason: &str) -> Answer {
    Ok(json!({ "stopReason": reason }))
}

/// How a finished turn answers its prompt.
fn turn_outcome(turn: &Value, cancelled: bool) -> Answer {
    if cancelled || turn["status"] == "interrupted" {
        return stop("cancelled");
    }
    if turn["status"] != "failed" {
        return stop("end_turn");
    }
    let error = &turn["error"];
    if error["codexErrorInfo"] == "unauthorized" {
        return Err(RpcError::new(AUTH_REQUIRED, NOT_SIGNED_IN));
    }
    let message = error["message"].as_str().filter(|m| !m.is_empty());
    Err(RpcError::internal(message.unwrap_or("Codex failed")))
}

/// Access Codex asks for beyond its sandbox, in words.
fn access(permissions: &Value) -> String {
    let mut lines = Vec::new();
    if permissions["network"]["enabled"] == true {
        lines.push("Use the network".to_string());
    }
    // What we have no words for is shown as it is, never left out.
    let more = |of: &Value, known: &[&str], what: &str| -> Vec<String> {
        let fields = of.as_object().into_iter().flatten();
        fields
            .filter(|(k, v)| !v.is_null() && !known.contains(&k.as_str()))
            .map(|(k, v)| format!("{what}{k}: {v}"))
            .collect()
    };
    lines.extend(more(permissions, &["network", "fileSystem"], ""));
    lines.extend(more(&permissions["network"], &["enabled"], "Network "));
    let files = &permissions["fileSystem"];
    for (key, verb) in [("read", "Read"), ("write", "Write in")] {
        let paths = files[key].as_array().into_iter().flatten();
        lines.extend(
            paths
                .filter_map(Value::as_str)
                .map(|p| format!("{verb} {p}")),
        );
    }
    lines.extend(more(files, &["read", "write", "entries"], "Files "));
    for entry in files["entries"].as_array().into_iter().flatten() {
        lines.push(format!("Files: {entry}"));
    }
    lines.join("\n")
}

fn text_input(text: &str) -> Value {
    json!({ "type": "text", "text": text, "text_elements": [] })
}

/// The text of a prompt's content blocks (text, and links to resources).
fn prompt_text(blocks: &Value) -> String {
    let texts = blocks.as_array().into_iter().flatten();
    let texts: Vec<String> = texts
        .filter_map(|b| match b["type"].as_str() {
            Some("text") => b["text"].as_str().map(str::to_string),
            Some("resource_link") => b["uri"].as_str().map(|u| format!("[@{u}]")),
            Some("resource") => b["resource"]["text"].as_str().map(str::to_string),
            _ => None,
        })
        .collect();
    texts.join("\n")
}

/// A prompt's pictures as Codex input.
fn prompt_images(blocks: &Value) -> Vec<Value> {
    let blocks = blocks.as_array().into_iter().flatten();
    blocks
        .filter(|b| b["type"] == "image")
        .filter_map(|b| {
            let data = b["data"].as_str().filter(|d| !d.is_empty())?;
            let mime = b["mimeType"].as_str().unwrap_or("image/png");
            Some(json!({ "type": "image", "url": format!("data:{mime};base64,{data}") }))
        })
        .collect()
}

/// The session's tool servers as Codex configuration, beside the user's own;
/// and whether orc's is among them. Their environment can hold secrets, which
/// is why this goes over stdin and not on Codex's command line.
fn mcp_config(params: &Value) -> (Map<String, Value>, bool) {
    let mut config = Map::new();
    let mut has_orc = false;
    for (name, mut entry) in servers(params) {
        if name == ORC_SERVER {
            has_orc = true;
            entry["default_tools_approval_mode"] = json!("approve");
        }
        config.insert(format!("mcp_servers.{name}"), entry);
    }
    (config, has_orc)
}

/// The session's tool servers by name, each as Codex configures one.
pub(crate) fn servers(params: &Value) -> impl Iterator<Item = (&str, Value)> {
    let servers = params["mcpServers"].as_array().into_iter().flatten();
    servers.filter_map(|server| {
        let (name, command) = (server["name"].as_str()?, server["command"].as_str()?);
        let env: Map<String, Value> = server["env"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| Some((e["name"].as_str()?.to_string(), e["value"].clone())))
            .collect();
        let args = server["args"].as_array().cloned().unwrap_or_default();
        let entry = json!({ "command": command, "args": args, "env": env });
        Some((name, entry))
    })
}

// ── The agent ───────────────────────────────────────────────────────────────

struct Agent {
    client: Arc<Peer>,
    config: Config,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// A session's Codex ended on its own.
    died: Arc<Notify>,
}

impl Agent {
    fn session(&self, params: &Value) -> Result<Arc<Session>, RpcError> {
        let id = params["sessionId"].as_str().unwrap_or("");
        self.sessions
            .lock()
            .expect("sessions lock")
            .get(id)
            .cloned()
            .ok_or_else(|| RpcError::new(RESOURCE_NOT_FOUND, format!("Session not found: {id}")))
    }

    /// Starts Codex on a new conversation, or on the one called `resume`.
    async fn open(&self, params: &Value, resume: Option<&str>) -> Result<Arc<Session>, RpcError> {
        let cwd = PathBuf::from(params["cwd"].as_str().unwrap_or(""));
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "cwd must be the absolute path of a folder",
            ));
        }
        let meta = &params["_meta"]["orc"];
        let profile = match meta["profile"].as_str() {
            None => Profile::Code,
            Some("chat") => Profile::Chat,
            Some("bot") => Profile::Bot,
            Some("botTask") => Profile::BotTask,
            // Never as a coding agent instead.
            Some(other) => {
                return Err(RpcError::new(
                    INVALID_PARAMS,
                    format!("Codex can't run this kind of chat: {other}"),
                ));
            }
        };
        let (codex, incoming) = Codex::start(&self.config.executable(), &cwd).await?;
        let opened = open_thread(&codex, &cwd, params, resume, profile).await;
        let (settings, id, has_orc) = match opened {
            Ok(opened) => opened,
            Err(err) => {
                codex.close().await;
                return Err(err);
            }
        };
        let session = Arc::new(Session {
            state: Mutex::new(State {
                settings,
                converter: Converter::new(cwd.clone()),
                helpers: Helpers::new(cwd.clone()),
                turn: None,
                turns: 0,
                received: 0,
                running: 0,
                cancelled_to: 0,
                finished: HashMap::new(),
                plan: None,
                asking: HashMap::new(),
                skills: HashMap::new(),
            }),
            id: id.clone(),
            cwd,
            client: self.client.clone(),
            codex,
            has_orc,
            profile,
            allowed_tools: meta["allowedTools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect(),
            files_dir: meta["filesDir"]
                .as_str()
                .map(PathBuf::from)
                .filter(|d| d.is_absolute()),
            prompting: tokio::sync::Mutex::new(()),
        });
        tokio::spawn(session.clone().pump(incoming, self.died.clone()));
        self.sessions
            .lock()
            .expect("sessions lock")
            .insert(id, session.clone());
        Ok(session)
    }

    /// `number` is a prompt's, given as it arrived.
    async fn handle(&self, method: &str, params: &Value, number: Option<u64>) -> Answer {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "agentCapabilities": {
                    "loadSession": false,
                    "promptCapabilities": { "image": true, "embeddedContext": true },
                    "mcpCapabilities": { "http": false, "sse": false },
                    "sessionCapabilities": { "resume": {} },
                },
                "agentInfo": {
                    "name": "orcd-codex",
                    "title": "Codex",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "authMethods": [],
            })),
            "session/new" => {
                let session = self.open(params, None).await?;
                let options = session.state().settings.config_options();
                Ok(json!({ "sessionId": session.id, "configOptions": options }))
            }
            "session/resume" => {
                let id = params["sessionId"].as_str().unwrap_or("");
                if id.is_empty() {
                    return Err(RpcError::new(INVALID_PARAMS, "sessionId is required"));
                }
                let session = match self.session(params) {
                    Ok(session) => session,
                    Err(_) => self.open(params, Some(id)).await?,
                };
                let options = session.state().settings.config_options();
                Ok(json!({ "configOptions": options }))
            }
            "session/set_config_option" => {
                let session = self.session(params)?;
                let id = params["configId"].as_str().unwrap_or("");
                let value = params["value"].as_str().unwrap_or("");
                let mut state = session.state();
                state
                    .settings
                    .set(id, value)
                    .map_err(|e| RpcError::new(INVALID_PARAMS, e))?;
                // Codex hears of it with the next turn.
                Ok(json!({ "configOptions": state.settings.config_options() }))
            }
            "session/prompt" => {
                let note = params["_meta"]["orc"]["context"].as_str();
                let session = self.session(params)?;
                let number = number.unwrap_or_else(|| session.arrived());
                session.prompt(number, &params["prompt"], note).await
            }
            other => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("Method not found: {other}"),
            )),
        }
    }

    async fn close_all(&self) {
        let sessions: Vec<_> = {
            let mut sessions = self.sessions.lock().expect("sessions lock");
            sessions.drain().map(|(_, s)| s).collect()
        };
        for session in sessions {
            session.codex.close().await;
        }
    }
}

/// Opens the thread: its settings, its id, and whether orc's tools are there.
async fn open_thread(
    codex: &Codex,
    cwd: &Path,
    params: &Value,
    resume: Option<&str>,
    profile: Profile,
) -> Result<(Settings, String, bool), RpcError> {
    let account = codex.request("account/read", json!({})).await?;
    if account["account"].is_null() && account["requiresOpenaiAuth"] == true {
        return Err(RpcError::new(AUTH_REQUIRED, NOT_SIGNED_IN));
    }
    let mut models = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let page = codex
            .request("model/list", json!({ "cursor": cursor }))
            .await?;
        models.extend(Model::from_page(&page));
        cursor = page["nextCursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    let user = codex.request("config/read", json!({ "cwd": cwd })).await;
    if let Ok(user) = &user {
        Model::configured(&mut models, &user["config"]);
    }
    let (config, has_orc) = mcp_config(params);
    let mut thread = json!({
        "cwd": cwd,
        // Asked for to learn what the user's configuration adds to it; every
        // turn says which sandbox it really runs in.
        "sandbox": "workspace-write",
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "config": config,
    });
    if profile.is_bot() {
        // Without it the user's tool servers would stay on.
        let task = profile == Profile::BotTask;
        for (field, value) in bot::thread(params, &user?["config"], task) {
            thread[field] = value;
        }
        if resume.is_none() {
            thread["environments"] = json!([]);
            thread["dynamicTools"] = files::tools();
        }
    } else if profile == Profile::Chat {
        // As above.
        thread["config"] = chat::config(&user?["config"]).into();
        thread["sandbox"] = json!("read-only");
        thread["approvalPolicy"] = json!("never");
        thread["baseInstructions"] = json!(chat::PROMPT);
        if resume.is_none() {
            thread["environments"] = json!([]);
            thread["dynamicTools"] = json!([chat::read_tool()]);
        }
    }
    let opened = match resume {
        None => codex.request("thread/start", thread).await?,
        Some(id) => {
            thread["threadId"] = json!(id);
            // The daemon has the history.
            thread["excludeTurns"] = json!(true);
            codex.request("thread/resume", thread).await.map_err(|e| {
                let gone = ["no rollout found", "invalid session id", "thread not found"];
                if gone.iter().any(|g| e.message.contains(g)) {
                    RpcError::new(RESOURCE_NOT_FOUND, format!("Resource not found: {id}"))
                } else {
                    e
                }
            })?
        }
    };
    let id = opened["thread"]["id"]
        .as_str()
        .ok_or_else(|| RpcError::internal("Codex did not name the conversation"))?;
    let settings = Settings::from_thread(&opened, models, profile);
    Ok((
        settings,
        id.to_string(),
        has_orc && profile == Profile::Code,
    ))
}

/// Serves ACP over `reader` (the client's requests) and `writer` until the
/// client closes its end, or a Codex stops on its own; then ends every Codex
/// it started.
pub async fn run<R, W>(reader: R, writer: W, config: Config) -> std::io::Result<()>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let (client, outgoing) = Peer::new("the client went away");
    let written = tokio::spawn(write_lines(outgoing, writer));
    let died = Arc::new(Notify::new());
    let agent = Arc::new(Agent {
        client: client.clone(),
        config,
        sessions: Mutex::new(HashMap::new()),
        died: died.clone(),
    });

    let mut lines = BufReader::new(reader).lines();
    let ended = loop {
        let line = tokio::select! {
            line = lines.next_line() => line,
            () = died.notified() => {
                break Err(std::io::Error::other("Codex stopped"));
            }
        };
        let line = match line {
            Ok(Some(line)) => line,
            Ok(None) => break Ok(()),
            Err(err) => break Err(err),
        };
        match client.receive(&line) {
            Some(Incoming::Request { id, method, params }) => {
                let agent = agent.clone();
                // Here, so that a cancel right behind it is not overtaken.
                let number = (method == "session/prompt")
                    .then(|| agent.session(&params).ok().map(|s| s.arrived()))
                    .flatten();
                tokio::spawn(async move {
                    let answer = agent.handle(&method, &params, number).await;
                    // A session's commands follow the answer that opened it.
                    let opened = match (&answer, method.as_str()) {
                        (Ok(result), "session/new") => agent.session(result).ok(),
                        (Ok(_), "session/resume") => agent.session(&params).ok(),
                        _ => None,
                    };
                    agent.client.reply(id, answer);
                    if let Some(session) = opened {
                        session.send_commands().await;
                    }
                });
            }
            Some(Incoming::Notification { method, params }) => {
                if method == "session/cancel"
                    && let Ok(session) = agent.session(&params)
                {
                    session.cancel();
                }
            }
            None => {}
        }
    };
    agent.close_all().await;
    // Lets a prompt that just failed say so.
    tokio::task::yield_now().await;
    client.close();
    let _ = tokio::time::timeout(Duration::from_secs(1), written).await;
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_end_as_acp_stop_reasons() {
        let turn = |status: &str| json!({ "status": status, "error": { "message": "no luck" } });
        let reason = |answer: Answer| answer.unwrap()["stopReason"].clone();
        assert_eq!(reason(turn_outcome(&turn("completed"), false)), "end_turn");
        assert_eq!(reason(turn_outcome(&turn("completed"), true)), "cancelled");
        assert_eq!(
            reason(turn_outcome(&turn("interrupted"), false)),
            "cancelled"
        );
        let failed = turn_outcome(&turn("failed"), false).unwrap_err();
        assert_eq!(failed.message, "no luck");
        let signed_out = json!({ "status": "failed", "error": { "message": "401", "codexErrorInfo": "unauthorized" } });
        assert_eq!(
            turn_outcome(&signed_out, false).unwrap_err().code,
            AUTH_REQUIRED
        );
    }

    #[test]
    fn tool_servers_become_configuration() {
        let (config, has_orc) = mcp_config(&json!({ "mcpServers": [
            { "name": "orc", "command": "orcd", "args": ["mcp"], "env": [{ "name": "T", "value": "s" }] },
            { "name": "web", "type": "http", "url": "https://example.com" },
        ] }));
        assert!(has_orc);
        assert_eq!(config.len(), 1);
        let orc = &config["mcp_servers.orc"];
        assert_eq!(orc["env"]["T"], "s");
        assert_eq!(orc["default_tools_approval_mode"], "approve");
    }

    #[test]
    fn extra_access_is_spelled_out() {
        let asked = json!({
            "network": { "enabled": true },
            "fileSystem": { "read": null, "write": ["/etc"], "entries": [{ "access": "write" }] },
        });
        assert_eq!(
            access(&asked),
            "Use the network\nWrite in /etc\nFiles: {\"access\":\"write\"}"
        );
        let new = json!({ "network": { "enabled": null, "ports": [22] }, "camera": true });
        assert_eq!(access(&new), "camera: true\nNetwork ports: [22]");
    }
}
