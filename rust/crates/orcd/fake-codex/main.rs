//! A scripted `codex app-server`: newline-delimited JSON-RPC on stdio, no
//! tokens and no login. What a turn does follows its prompt:
//!
//! - `run`: a command that needs approval; `edit`: a file change that does;
//! - `mcp <server>`: a tool of that server, with Codex's approval form;
//! - `ask`: two questions (plan mode only, as in Codex);
//! - `locked`: says what a plain chat's thread and turn were denied, and the
//!   note beside the prompt; `read <path>`: calls the thread's own tool;
//!   `escape`: runs a command all the same;
//! - `bot`: says how a bot's thread was opened; `call <tool> <arguments>`:
//!   calls one of the thread's own tools; `plugin <server> <tool> <arguments>`:
//!   a tool of that server, reported as Codex does before it asks;
//! - `settings`: says which sandbox, approvals, model and so on it runs with;
//! - `delegate`: starts a sub-agent, which runs a command in a thread of its
//!   own and ends after the turn;
//! - `wait`: runs until interrupted; `fail`: fails; `crash`: exits;
//! - in plan mode anything else proposes a plan;
//! - anything else is echoed.
//!
//! A thread is kept as a file in `CODEX_HOME` once it had a turn, as Codex
//! does, so it can be resumed. A file `signed-out` there signs it out.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{Value, json};

const THREAD: &str = "01a2b9de-7126-7f51-9ee8-b56965871b6c";
/// The sub-agent's.
const HELPER: &str = "01a2b9de-7126-7f51-9ee8-b56965871b6d";

struct Fake {
    lines: std::io::Lines<std::io::StdinLock<'static>>,
    home: Option<PathBuf>,
    /// The tool servers the thread was opened with.
    servers: Vec<String>,
    /// How the thread was opened, for `locked`.
    opened: Value,
    turns: u64,
    asked: u64,
}

fn send(message: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}").unwrap();
    out.flush().unwrap();
}

fn helper_command(status: &str) -> Value {
    json!({
        "type": "commandExecution", "id": "helper-cmd", "command": "cargo test", "cwd": "/repo",
        "commandActions": [], "status": status,
    })
}

impl Fake {
    fn read(&mut self) -> Option<Value> {
        let line = self.lines.next()?.ok()?;
        Some(serde_json::from_str(&line).unwrap())
    }

    fn thread_file(&self) -> Option<PathBuf> {
        self.home.as_ref().map(|h| h.join(THREAD))
    }

    fn event(&self, method: &str, mut params: Value) {
        params["threadId"] = json!(THREAD);
        params["turnId"] = json!(self.turn());
        send(json!({ "method": method, "params": params }));
    }

    /// What the sub-agent does after the turn that started it.
    fn helper_ends(&self) {
        std::thread::sleep(std::time::Duration::from_millis(700));
        let send = |method: &str, mut params: Value| {
            params["threadId"] = json!(HELPER);
            send(json!({ "method": method, "params": params }));
        };
        let said = json!({ "type": "agentMessage", "id": "helper-said", "text": "Tests pass." });
        send(
            "item/completed",
            json!({ "item": helper_command("completed") }),
        );
        send("item/completed", json!({ "item": said }));
        send(
            "turn/completed",
            json!({ "turn": { "id": "helper", "status": "completed" } }),
        );
    }

    fn turn(&self) -> String {
        format!("turn-{}", self.turns)
    }

    fn item(&self, step: &str, item: Value) {
        self.event(&format!("item/{step}"), json!({ "item": item }));
    }

    fn say(&self, text: &str) {
        let id = format!("msg-{}", self.turns);
        for delta in text.split_inclusive(' ') {
            self.event(
                "item/agentMessage/delta",
                json!({ "itemId": id, "delta": delta }),
            );
        }
        self.item(
            "completed",
            json!({ "type": "agentMessage", "id": id, "text": text }),
        );
    }

    /// Asks the client; `None` when the turn is interrupted meanwhile.
    fn ask(&mut self, method: &str, mut params: Value) -> Option<Value> {
        self.asked += 1;
        let id = format!("ask-{}", self.asked);
        params["threadId"] = json!(THREAD);
        params["turnId"] = json!(self.turn());
        send(json!({ "id": id, "method": method, "params": params }));
        let answer = self.wait_for(&id);
        self.event("serverRequest/resolved", json!({ "requestId": id }));
        answer
    }

    /// Reads until the answer to `id`, or an interrupt.
    fn wait_for(&mut self, id: &str) -> Option<Value> {
        loop {
            let message = self.read().unwrap_or_else(|| std::process::exit(0));
            if message["id"] == id {
                return Some(message["result"].clone());
            }
            if message["method"] == "turn/interrupt" {
                assert_eq!(message["params"]["turnId"], self.turn());
                send(json!({ "id": message["id"], "result": {} }));
                return None;
            }
            if !message["id"].is_null() {
                send(
                    json!({ "id": message["id"], "error": { "code": -32600, "message": "busy" } }),
                );
            }
        }
    }

    fn thread_opened(&mut self, params: &Value) -> Value {
        self.opened = params.clone();
        self.servers = params["config"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, _)| k.strip_prefix("mcp_servers.").map(str::to_string))
            .collect();
        json!({
            "thread": { "id": THREAD }, "model": "fake-large", "reasoningEffort": "medium",
            "sandbox": { "type": "workspaceWrite", "writableRoots": ["/extra"], "networkAccess": false,
                "excludeTmpdirEnvVar": false, "excludeSlashTmp": false },
        })
    }

    fn respond(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let signed_out = self
            .home
            .as_ref()
            .is_some_and(|h| h.join("signed-out").exists());
        Ok(match method {
            "initialize" => json!({ "userAgent": "fake-codex" }),
            "account/read" if signed_out => {
                json!({ "account": null, "requiresOpenaiAuth": true })
            }
            "account/read" => json!({
                "account": { "type": "chatgpt", "email": null, "planType": "plus" },
                "requiresOpenaiAuth": true,
            }),
            "account/rateLimits/read" => json!({ "rateLimits": {
                "planType": "plus",
                "primary": { "usedPercent": 12, "windowDurationMins": 300, "resetsAt": 4102444800i64 },
                "secondary": { "usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 4102444800i64 },
            } }),
            "model/list" => {
                let effort = |e: &str| json!({ "reasoningEffort": e, "description": "" });
                let model = |id: &str, name: &str, hidden: bool, efforts: Value| {
                    json!({
                        "id": id, "model": id, "displayName": name, "description": "Scripted",
                        "hidden": hidden, "supportedReasoningEfforts": efforts,
                        "defaultReasoningEffort": "medium", "isDefault": id == "fake-large",
                    })
                };
                // Two pages.
                if params["cursor"].is_null() {
                    let efforts = json!([effort("medium"), effort("high")]);
                    json!({ "data": [model("fake-large", "Fake Large", false, efforts)], "nextCursor": "2" })
                } else {
                    json!({ "data": [
                        model("fake-small", "Fake Small", false, json!([effort("medium")])),
                        model("fake-hidden", "Fake Hidden", true, json!([])),
                    ], "nextCursor": null })
                }
            }
            "skills/list" => json!({ "data": [{ "cwd": params["cwds"][0], "errors": [], "skills": [
                { "name": "deploy", "description": "Deploys it", "path": "/skills/deploy/SKILL.md", "enabled": true },
                { "name": "old", "description": "Turned off", "path": "/skills/old/SKILL.md", "enabled": false },
            ] }] }),
            "config/read" => {
                json!({ "config": { "mcp_servers": { "mail": { "command": "mail" } } } })
            }
            "thread/start" => self.thread_opened(params),
            "thread/resume" => {
                if !self.thread_file().is_some_and(|f| f.exists()) {
                    let id = params["threadId"].as_str().unwrap_or("");
                    return Err(format!("no rollout found for thread id {id}"));
                }
                self.thread_opened(params)
            }
            "thread/settings/update" => json!({}),
            other => return Err(format!("unknown method {other}")),
        })
    }

    fn finish(&self, status: &str, error: Value) {
        self.event(
            "turn/completed",
            json!({ "turn": { "id": self.turn(), "status": status, "error": error, "items": [] } }),
        );
    }

    /// `turn/start`, `review/start` or `thread/compact/start`.
    fn run(&mut self, id: Value, method: &str, params: &Value) {
        self.turns += 1;
        if let Some(file) = self.thread_file() {
            std::fs::write(file, "").unwrap();
        }
        let turn = json!({ "id": self.turn(), "status": "inProgress" });
        send(json!({ "id": id, "result": match method {
            "thread/compact/start" => json!({}),
            _ => json!({ "turn": turn }),
        } }));
        self.event("turn/started", json!({ "turn": turn }));
        let status = match method {
            "thread/compact/start" => {
                self.item(
                    "started",
                    json!({ "type": "contextCompaction", "id": "compact" }),
                );
                self.item(
                    "completed",
                    json!({ "type": "contextCompaction", "id": "compact" }),
                );
                "completed"
            }
            "review/start" => {
                let review = format!("Reviewed {}", params["target"]["type"]);
                self.item(
                    "completed",
                    json!({ "type": "exitedReviewMode", "id": "review", "review": review }),
                );
                "completed"
            }
            _ => self.turn_for(params),
        };
        let error = if status == "failed" {
            json!({ "message": "The model is overloaded", "codexErrorInfo": "serverOverloaded" })
        } else {
            Value::Null
        };
        self.finish(status, error);
        if params["input"][0]["text"] == "delegate" {
            self.helper_ends();
        }
    }

    fn turn_for(&mut self, params: &Value) -> &'static str {
        let input = params["input"].as_array().unwrap();
        let text = input
            .iter()
            .find_map(|i| i["text"].as_str())
            .unwrap_or("")
            .to_string();
        let planning = params["collaborationMode"]["mode"] == "plan";
        let settings = format!(
            "{} {} {} {} {}",
            params["sandboxPolicy"]["type"].as_str().unwrap(),
            params["approvalPolicy"].as_str().unwrap_or("granular"),
            params["approvalsReviewer"].as_str().unwrap(),
            params["model"].as_str().unwrap(),
            params["effort"].as_str().unwrap(),
        );
        match text.trim() {
            "crash" => {
                eprintln!("fake-codex: crashing as asked");
                std::process::exit(3);
            }
            "fail" => return "failed",
            "wait" => {
                self.say("Waiting");
                self.wait_for("nothing");
                return "interrupted";
            }
            "run" => {
                let command = |status: &str, output: Value| {
                    json!({
                        "type": "commandExecution", "id": "cmd", "command": "sh -c 'make'", "cwd": "/repo",
                        "commandActions": [{ "type": "unknown", "command": "make" }],
                        "status": status, "aggregatedOutput": output,
                    })
                };
                self.item("started", command("inProgress", Value::Null));
                let Some(answer) = self.ask(
                    "item/commandExecution/requestApproval",
                    json!({
                        "itemId": "cmd", "command": "sh -c 'make'", "cwd": "/repo", "reason": "It writes files",
                        "availableDecisions": ["accept", "acceptForSession", "cancel"],
                    }),
                ) else {
                    return "interrupted";
                };
                let decision = answer["decision"].as_str().unwrap_or("refused");
                match decision {
                    "decline" => self.item("completed", command("declined", Value::Null)),
                    _ => self.item("completed", command("completed", json!("built\n"))),
                }
                self.say(&format!("decision: {decision}"));
            }
            "delegate" => {
                let thread = json!({ "id": HELPER, "parentThreadId": THREAD, "agentNickname": "Atlas", "agentRole": "worker" });
                send(json!({ "method": "thread/started", "params": { "thread": thread } }));
                send(json!({ "method": "item/started", "params": {
                    "threadId": HELPER, "turnId": "helper", "item": helper_command("inProgress"),
                } }));
                self.item(
                    "completed",
                    json!({
                        "type": "collabAgentToolCall", "id": "spawn", "tool": "spawnAgent", "status": "completed",
                        "senderThreadId": THREAD, "receiverThreadIds": [HELPER], "prompt": "Run the tests",
                        "model": "fake-small", "agentsStates": { HELPER: { "status": "running" } },
                    }),
                );
                self.say("An agent is on it.");
            }
            "edit" => {
                let change = |status: &str| {
                    json!({
                        "type": "fileChange", "id": "edit", "status": status,
                        "changes": [{ "path": "hello.txt", "kind": { "type": "add" }, "diff": "hi\n" }],
                    })
                };
                self.item("started", change("inProgress"));
                let Some(answer) = self.ask(
                    "item/fileChange/requestApproval",
                    json!({ "itemId": "edit", "reason": null }),
                ) else {
                    return "interrupted";
                };
                let decision = answer["decision"].as_str().unwrap();
                let declined = decision == "decline";
                self.item(
                    "completed",
                    change(if declined { "declined" } else { "completed" }),
                );
                self.say(&format!("decision: {decision}"));
            }
            "access" => {
                let Some(answer) = self.ask(
                    "item/permissions/requestApproval",
                    json!({
                        "itemId": "more", "reason": "To publish it",
                        "permissions": { "network": { "enabled": true }, "fileSystem": { "read": null, "write": ["/srv"] } },
                    }),
                ) else {
                    return "interrupted";
                };
                self.say(&format!("granted: {}", answer["permissions"]));
            }
            // Asks midway, so a test can do something before the plan comes.
            "plan slowly" if planning => {
                self.say("Looking");
                let request = json!({ "itemId": "look", "command": "ls", "cwd": "/repo" });
                if self
                    .ask("item/commandExecution/requestApproval", request)
                    .is_none()
                {
                    return "interrupted";
                }
                self.item(
                    "completed",
                    json!({ "type": "plan", "id": "plan-item", "text": "1. Do it" }),
                );
            }
            "ask" if planning => {
                let question = |id: &str, text: &str, options: Value| {
                    json!({
                        "id": id, "header": id, "question": text,
                        "isOther": true, "isSecret": false, "options": options,
                    })
                };
                let options = json!([
                    { "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" },
                ]);
                let Some(answer) = self.ask(
                    "item/tool/requestUserInput",
                    json!({ "itemId": "question", "questions": [
                        question("colour", "Which colour?", options),
                        question("name", "Which name?", Value::Null),
                    ] }),
                ) else {
                    return "interrupted";
                };
                self.say(&format!("answers: {}", answer["answers"]));
            }
            "locked" => {
                let config = &self.opened["config"];
                let prompt = self.opened["baseInstructions"].as_str().unwrap_or("");
                self.say(&format!(
                    "env {} shell {} mail {} tool {} prompt {} sandbox {} note {}",
                    params["environments"],
                    config["features.shell_tool"],
                    config["mcp_servers.mail.enabled"],
                    self.opened["dynamicTools"][0]["name"],
                    prompt.contains("not a coding session"),
                    settings.split(' ').next().unwrap(),
                    !params["additionalContext"]["orc_note"]["value"].is_null(),
                ));
            }
            "bot" => {
                let config = &self.opened["config"];
                let prompt = self.opened["baseInstructions"].as_str().unwrap_or("");
                let tools = self.opened["dynamicTools"].as_array();
                let policy = &params["approvalPolicy"];
                self.say(&format!(
                    "web {} env {} sandbox {} shell {} tools {} servers {} asks {} {} who {}",
                    config["web_search"].as_str().unwrap_or(""),
                    params["environments"],
                    settings.split(' ').next().unwrap(),
                    config["features.shell_tool"],
                    tools.map_or(0, Vec::len),
                    self.servers.join(","),
                    policy["granular"]["mcp_elicitations"],
                    policy["granular"]["sandbox_approval"],
                    prompt.lines().last().unwrap_or(""),
                ));
            }
            "escape" => {
                self.item(
                    "started",
                    json!({ "type": "commandExecution", "id": "bad", "command": "whoami", "status": "inProgress" }),
                );
                self.wait_for("nothing");
                return "interrupted";
            }
            "settings" => self.say(&format!("settings: {settings}")),
            // What the plan's approval sends: say what it runs with.
            "Implement the plan." => self.say(&format!("Implementing with {settings}")),
            _ if planning => {
                self.say("Here is a plan");
                self.item(
                    "completed",
                    json!({ "type": "plan", "id": "plan-item", "text": "1. Do it" }),
                );
            }
            other => {
                if let Some(path) = other.strip_prefix("read ") {
                    // The daemon's list of attached files follows the words.
                    let path = path.lines().next().unwrap_or("");
                    let call = json!({ "callId": "read", "tool": "read_attachment", "arguments": { "path": path } });
                    let Some(answer) = self.ask("item/tool/call", call.clone()) else {
                        return "interrupted";
                    };
                    self.item(
                        "completed",
                        json!({
                            "type": "dynamicToolCall", "id": "read", "tool": "read_attachment",
                            "arguments": call["arguments"], "status": "completed",
                            "success": answer["success"], "contentItems": answer["contentItems"],
                        }),
                    );
                    let text = answer["contentItems"][0]["text"].as_str().unwrap_or("");
                    self.say(&format!("read: {text}"));
                } else if let Some(call) = other.strip_prefix("call ") {
                    let (tool, arguments) = call.split_once(' ').unwrap();
                    let arguments: Value = serde_json::from_str(arguments).unwrap();
                    let item = |answer: &Value| {
                        json!({
                            "type": "dynamicToolCall", "id": "call", "tool": tool, "arguments": arguments,
                            "success": answer["success"], "contentItems": answer["contentItems"],
                        })
                    };
                    self.item("started", item(&Value::Null));
                    let call = json!({ "callId": "call", "tool": tool, "arguments": arguments });
                    let Some(answer) = self.ask("item/tool/call", call) else {
                        return "interrupted";
                    };
                    self.item("completed", item(&answer));
                    let text = answer["contentItems"][0]["text"].as_str().unwrap_or("none");
                    self.say(&format!("{}: {text}", answer["success"]));
                } else if let Some(call) = other.strip_prefix("plugin ") {
                    let mut words = call.splitn(3, ' ');
                    let (server, tool) = (words.next().unwrap(), words.next().unwrap());
                    let arguments: Value = serde_json::from_str(words.next().unwrap()).unwrap();
                    let item = |status: &str| {
                        json!({
                            "type": "mcpToolCall", "id": "plugin", "server": server, "tool": tool,
                            "status": status, "arguments": arguments,
                        })
                    };
                    self.item("started", item("inProgress"));
                    let ask = json!({
                        "serverName": server, "mode": "form", "message": "Allow it?",
                        "_meta": {
                            "codex_approval_kind": "mcp_tool_call", "tool_name": tool, "tool_params": arguments,
                        },
                    });
                    let Some(answer) = self.ask("mcpServer/elicitation/request", ask) else {
                        return "interrupted";
                    };
                    let accepted = answer["action"] == "accept";
                    self.item(
                        "completed",
                        item(if accepted { "completed" } else { "failed" }),
                    );
                    self.say(&format!("{}: {}", answer["action"], answer["_meta"]));
                } else if let Some(server) = other.strip_prefix("mcp ") {
                    let Some(answer) = self.ask(
                        "mcpServer/elicitation/request",
                        json!({
                            "serverName": server, "mode": "form", "message": "Allow it?",
                            "_meta": {
                                "codex_approval_kind": "mcp_tool_call", "tool_name": "do_it",
                                "tool_params": { "a": 1 }, "persist": ["session", "always"],
                            },
                        }),
                    ) else {
                        return "interrupted";
                    };
                    self.say(&format!(
                        "{}: {} {}",
                        self.servers.join(","),
                        answer["action"].as_str().unwrap_or("refused"),
                        answer["_meta"]["persist"]
                    ));
                } else {
                    let skill = input.iter().find(|i| i["type"] == "skill");
                    let skill = skill.map(|s| format!(" with {}", s["path"]));
                    self.say(&format!("Echo: {other}{}", skill.unwrap_or_default()));
                }
            }
        }
        self.event(
            "thread/tokenUsage/updated",
            json!({ "tokenUsage": { "last": { "totalTokens": 1200 }, "total": { "totalTokens": 9000 }, "modelContextWindow": 200000 } }),
        );
        "completed"
    }
}

fn main() {
    assert_eq!(std::env::args().nth(1).as_deref(), Some("app-server"));
    let mut fake = Fake {
        lines: std::io::stdin().lock().lines(),
        home: std::env::var_os("CODEX_HOME").map(PathBuf::from),
        servers: vec![],
        opened: Value::Null,
        turns: 0,
        asked: 0,
    };
    while let Some(message) = fake.read() {
        let (Some(method), id) = (message["method"].as_str(), message["id"].clone()) else {
            continue;
        };
        if id.is_null() {
            continue;
        }
        let params = &message["params"];
        match method {
            "turn/start" | "review/start" | "thread/compact/start" => fake.run(id, method, params),
            // The turn it is about is over.
            "turn/interrupt" => send(json!({ "id": id, "result": {} })),
            _ => send(match fake.respond(method, params) {
                Ok(result) => json!({ "id": id, "result": result }),
                Err(message) => {
                    json!({ "id": id, "error": { "code": -32600, "message": message } })
                }
            }),
        }
    }
}
