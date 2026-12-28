//! `orcd codex-acp` spoken to directly over ACP, with the scripted Codex
//! (`fake-codex`).

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

struct Agent {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: i64,
    cwd: String,
    session: String,
    updates: Vec<Value>,
}

impl Agent {
    async fn start(home: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_orcd"))
            .arg("codex-acp")
            .env("CODEX_EXECUTABLE", env!("CARGO_BIN_EXE_fake-codex"))
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut agent = Self {
            child,
            stdin,
            lines,
            next_id: 0,
            cwd: home.to_string_lossy().into_owned(),
            session: String::new(),
            updates: Vec::new(),
        };
        let init = agent
            .call("initialize", json!({ "protocolVersion": 1 }))
            .await;
        let caps = &init["result"]["agentCapabilities"];
        assert!(caps["sessionCapabilities"]["resume"].is_object());
        agent
    }

    /// Opens a new conversation; the answer.
    async fn open(home: &Path) -> (Self, Value) {
        let mut agent = Self::start(home).await;
        let params = json!({ "cwd": agent.cwd, "mcpServers": [
            { "name": "orc", "command": "orcd", "args": ["mcp"], "env": [] },
        ] });
        let opened = agent.call("session/new", params).await;
        agent.session = opened["result"]["sessionId"]
            .as_str()
            .unwrap_or("")
            .to_string();
        (agent, opened)
    }

    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(10), self.lines.next_line())
            .await
            .expect("the agent answers in time")
            .unwrap()
            .expect("the agent is still there");
        serde_json::from_str(&line).unwrap()
    }

    async fn send(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.stdin.write_all(line.as_bytes()).await.unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
        id
    }

    /// Reads on to the answer to `id`, or to a request of the agent's.
    async fn next(&mut self, id: i64) -> Value {
        loop {
            let message = self.read().await;
            let request = message.get("method").is_some() && message.get("id").is_some();
            if request || (message["id"] == id && message.get("method").is_none()) {
                return message;
            }
            self.updates.push(message["params"]["update"].clone());
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.request(method, params).await;
        self.next(id).await
    }

    async fn prompt(&mut self, text: &str) -> i64 {
        self.updates.clear();
        let params =
            json!({ "sessionId": self.session, "prompt": [{ "type": "text", "text": text }] });
        self.request("session/prompt", params).await
    }

    /// Runs a prompt that asks nothing; its answer and the reply's text.
    async fn turn(&mut self, text: &str) -> (Value, String) {
        let id = self.prompt(text).await;
        let answer = self.next(id).await;
        assert!(
            answer.get("method").is_none(),
            "asked unexpectedly: {answer}"
        );
        (answer, self.text())
    }

    async fn set(&mut self, option: &str, value: &str) -> Value {
        let params = json!({ "sessionId": self.session, "configId": option, "value": value });
        self.call("session/set_config_option", params).await
    }

    /// Answers the permission request `asked` with `option`, then reads on to
    /// the end of prompt `id`; the reply's text.
    async fn choose(&mut self, asked: &Value, option: &str, meta: Value, id: i64) -> String {
        assert_eq!(asked["method"], "session/request_permission", "{asked}");
        let outcome = json!({ "outcome": "selected", "optionId": option, "_meta": meta });
        self.send(json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "outcome": outcome } }))
            .await;
        let answer = self.next(id).await;
        assert_eq!(answer["result"]["stopReason"], "end_turn", "{answer}");
        self.text()
    }

    fn text(&self) -> String {
        self.updates
            .iter()
            .filter(|u| u["sessionUpdate"] == "agent_message_chunk")
            .filter_map(|u| u["content"]["text"].as_str())
            .collect()
    }

    fn updates_of(&self, kind: &str) -> Vec<&Value> {
        let updates = self.updates.iter();
        updates.filter(|u| u["sessionUpdate"] == kind).collect()
    }

    async fn stop(mut self) {
        drop(self.stdin);
        tokio::time::timeout(Duration::from_secs(5), self.child.wait())
            .await
            .expect("it leaves when its client does")
            .unwrap();
    }
}

fn current<'a>(options: &'a Value, id: &str) -> &'a str {
    let mut options = options.as_array().unwrap().iter();
    let option = options.find(|o| o["id"] == id).unwrap();
    option["currentValue"].as_str().unwrap()
}

#[tokio::test]
async fn turns_stream_and_carry_the_settings() {
    let home = tempfile::tempdir().unwrap();
    let (mut a, opened) = Agent::open(home.path()).await;
    let options = &opened["result"]["configOptions"];
    assert_eq!(current(options, "mode"), "default");
    assert_eq!(current(options, "model"), "fake-large");
    assert_eq!(current(options, "reasoning_effort"), "medium");
    assert_eq!(options[1]["options"].as_array().unwrap().len(), 2);

    let (answer, text) = a.turn("hello there").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    assert_eq!(text, "Echo: hello there");
    let usage = a.updates_of("usage_update")[0];
    assert_eq!(
        (&usage["used"], &usage["size"]),
        (&json!(1200), &json!(200_000))
    );

    assert_eq!(
        a.turn("settings").await.1,
        "settings: readOnly on-request user fake-large medium"
    );
    a.set("mode", "auto").await;
    a.set("reasoning_effort", "high").await;
    assert_eq!(
        a.turn("settings").await.1,
        "settings: workspaceWrite on-request auto_review fake-large high"
    );
    let changed = a.set("model", "fake-small").await;
    let options = &changed["result"]["configOptions"];
    assert_eq!(current(options, "reasoning_effort"), "medium");
    a.set("mode", "bypass-permissions").await;
    assert_eq!(
        a.turn("settings").await.1,
        "settings: dangerFullAccess never user fake-small medium"
    );
    for (option, value) in [
        ("mode", "yolo"),
        ("model", "fake-hidden"),
        ("speed", "fast"),
    ] {
        assert_eq!(a.set(option, value).await["error"]["code"], -32602);
    }
    a.stop().await;
}

#[tokio::test]
async fn approvals_reach_the_client_and_go_back() {
    let home = tempfile::tempdir().unwrap();
    let (mut a, _) = Agent::open(home.path()).await;

    for (option, decision, status) in [
        ("allow", "accept", "completed"),
        ("allow_always", "acceptForSession", "completed"),
        ("reject", "decline", "failed"),
    ] {
        let id = a.prompt("run").await;
        let asked = a.next(id).await;
        let call = &asked["params"]["toolCall"];
        assert_eq!(call["title"], "sh -c 'make'", "the whole command");
        assert_eq!(call["kind"], "execute");
        assert_eq!(call["content"][0]["content"]["text"], "It writes files");
        assert_eq!(asked["params"]["_meta"]["orc"]["notice"], "It writes files");
        let text = a.choose(&asked, option, Value::Null, id).await;
        assert_eq!(text, format!("decision: {decision}"));
        assert_eq!(a.updates_of("tool_call_update")[0]["status"], status);
    }

    let id = a.prompt("edit").await;
    let asked = a.next(id).await;
    let call = &asked["params"]["toolCall"];
    assert_eq!(call["kind"], "edit");
    assert_eq!(call["content"][0]["newText"], "hi\n");
    let text = a.choose(&asked, "allow", Value::Null, id).await;
    assert_eq!(text, "decision: accept");

    // Another server's tools ask; orc's own do not.
    let id = a.prompt("mcp mail").await;
    let asked = a.next(id).await;
    assert_eq!(asked["params"]["toolCall"]["title"], "mcp__mail__do_it");
    let text = a.choose(&asked, "allow_always", Value::Null, id).await;
    assert_eq!(text, "orc: accept \"session\"");
    assert_eq!(a.turn("mcp orc").await.1, "orc: accept null");
    a.stop().await;
}

#[tokio::test]
async fn plan_mode_asks_questions_and_hands_over() {
    let home = tempfile::tempdir().unwrap();
    let (mut a, _) = Agent::open(home.path()).await;
    a.set("mode", "plan").await;

    let id = a.prompt("ask").await;
    let asked = a.next(id).await;
    let questions = &asked["params"]["_meta"]["orc"]["questions"];
    assert_eq!(questions[0]["options"][1]["label"], "Blue");
    assert_eq!(questions[1]["options"], json!([]));
    let answers = json!({ "orc": { "answers": { "Which colour?": "Blue", "Which name?": "Bo" } } });
    let text = a.choose(&asked, "answer", answers, id).await;
    assert_eq!(
        text,
        r#"answers: {"colour":{"answers":["Blue"]},"name":{"answers":["Bo"]}}"#
    );

    // Refused: the turn ends and the chat goes on planning.
    let id = a.prompt("build it").await;
    let asked = a.next(id).await;
    let call = &asked["params"]["toolCall"];
    assert_eq!(call["kind"], "switch_mode");
    assert_eq!(call["content"][0]["content"]["text"], "1. Do it");
    let text = a.choose(&asked, "plan", Value::Null, id).await;
    assert_eq!(text, "Here is a plan");
    assert!(a.updates_of("current_mode_update").is_empty());

    // Approved: the same prompt goes on, in the mode the user picked.
    let id = a.prompt("build it").await;
    let asked = a.next(id).await;
    let text = a.choose(&asked, "accept-edits", Value::Null, id).await;
    assert_eq!(
        text,
        "Here is a planImplementing with workspaceWrite on-request user fake-large medium"
    );
    let mode = a.updates_of("current_mode_update")[0];
    assert_eq!(mode["currentModeId"], "accept-edits");

    // The user left plan mode before the plan came: shown, with nothing to approve.
    a.set("mode", "plan").await;
    let id = a.prompt("plan slowly").await;
    let asked = a.next(id).await;
    a.set("mode", "default").await;
    let text = a.choose(&asked, "allow", Value::Null, id).await;
    assert_eq!(text, "Looking\n\n1. Do it");
    a.stop().await;
}

#[tokio::test]
async fn commands_skills_and_reviews() {
    let home = tempfile::tempdir().unwrap();
    let (mut a, _) = Agent::open(home.path()).await;
    let commands = loop {
        let message = a.read().await;
        if message["params"]["update"]["sessionUpdate"] == "available_commands_update" {
            break message["params"]["update"]["availableCommands"].clone();
        }
    };
    let names: Vec<_> = commands
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["compact", "review", "deploy"]);
    assert_eq!(
        a.turn("/deploy now").await.1,
        "Echo: /deploy now with \"/skills/deploy/SKILL.md\""
    );
    assert_eq!(a.turn("/review").await.1, "Reviewed \"uncommittedChanges\"");
    assert_eq!(a.turn("/review the tests").await.1, "Reviewed \"custom\"");
    let (answer, text) = a.turn("/compact").await;
    assert_eq!(answer["result"]["stopReason"], "end_turn");
    assert_eq!(text, "");
    let steps: Vec<_> = a
        .updates_of("session_info_update")
        .iter()
        .map(|u| u["_meta"]["orc/compaction"]["status"].clone())
        .collect();
    assert_eq!(steps, ["started", "completed"]);
    a.stop().await;
}

#[tokio::test]
async fn turns_can_be_stopped_and_can_fail() {
    let home = tempfile::tempdir().unwrap();
    let (mut a, _) = Agent::open(home.path()).await;
    let cancel = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": a.session } });

    // At once, maybe before Codex has named the turn; and while it asks.
    let id = a.prompt("wait").await;
    a.send(cancel.clone()).await;
    assert_eq!(a.next(id).await["result"]["stopReason"], "cancelled");
    // In one go, so the cancel may be read before the prompt has begun.
    for id in 1000..1030 {
        let params =
            json!({ "sessionId": a.session, "prompt": [{ "type": "text", "text": "wait" }] });
        let prompt =
            json!({ "jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": params });
        let both = format!("{prompt}\n{cancel}\n");
        a.stdin.write_all(both.as_bytes()).await.unwrap();
        assert_eq!(a.next(id).await["result"]["stopReason"], "cancelled");
    }
    let id = a.prompt("run").await;
    let asked = a.next(id).await;
    assert_eq!(asked["method"], "session/request_permission");
    a.send(cancel).await;
    assert_eq!(a.next(id).await["result"]["stopReason"], "cancelled");

    let (answer, _) = a.turn("fail").await;
    assert_eq!(answer["error"]["message"], "The model is overloaded");
    assert_eq!(a.turn("hello").await.1, "Echo: hello", "it goes on after");
    a.stop().await;
}

#[tokio::test]
async fn conversations_resume_and_unknown_ones_are_not_found() {
    let home = tempfile::tempdir().unwrap();
    let mut a = Agent::start(home.path()).await;
    let resume = |cwd: &str, id: &str| json!({ "sessionId": id, "cwd": cwd, "mcpServers": [] });
    let params = resume(&a.cwd, "01a2b9dc-0376-75c0-81ae-19e59c0e4c00");
    let missing = a.call("session/resume", params).await;
    assert_eq!(missing["error"]["code"], -32002);
    a.stop().await;

    let (mut a, _) = Agent::open(home.path()).await;
    a.turn("hello").await;
    let session = a.session.clone();
    // Codex dying ends the agent, and the daemon starts another.
    a.prompt("crash").await;
    tokio::time::timeout(Duration::from_secs(10), a.child.wait())
        .await
        .expect("the agent leaves with its Codex")
        .unwrap();

    let mut a = Agent::start(home.path()).await;
    let params = resume(&a.cwd, &session);
    let resumed = a.call("session/resume", params).await;
    assert_eq!(
        current(&resumed["result"]["configOptions"], "model"),
        "fake-large"
    );
    a.session = session;
    assert_eq!(a.turn("again").await.1, "Echo: again");
    a.stop().await;
}

#[tokio::test]
async fn a_signed_out_codex_says_so() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("signed-out"), "").unwrap();
    let (a, opened) = Agent::open(home.path()).await;
    assert_eq!(opened["error"]["code"], -32000);
    let message = opened["error"]["message"].as_str().unwrap();
    assert!(message.contains("codex login"), "{message}");
    a.stop().await;
}

/// A plain chat: Codex without its coding tools, new or reopened.
#[tokio::test]
async fn plain_chats_are_locked_down() {
    let home = tempfile::tempdir().unwrap();
    let files = home.path().join("files");
    std::fs::create_dir(&files).unwrap();
    std::fs::write(files.join("a.txt"), "attached").unwrap();
    std::fs::write(home.path().join("secret.txt"), "PELICAN").unwrap();
    let params = json!({
        "cwd": home.path(), "mcpServers": [],
        "_meta": { "orc": { "profile": "chat", "filesDir": files } },
    });

    let mut a = Agent::start(home.path()).await;
    let opened = a.call("session/new", params.clone()).await;
    a.session = opened["result"]["sessionId"].as_str().unwrap().to_string();
    let modes = &opened["result"]["configOptions"][0]["options"];
    assert_eq!(modes.as_array().unwrap().len(), 1, "no modes to choose");
    let refused = a.set("mode", "bypass-permissions").await;
    assert_eq!(refused["error"]["code"], -32602);
    let locked = "env [] shell false mail false";
    let text = a.turn("locked").await.1;
    assert_eq!(
        text,
        format!("{locked} tool \"read_attachment\" prompt true sandbox readOnly note false")
    );

    let read = |path: &Path| format!("read {}", path.display());
    let inside = read(&files.join("a.txt"));
    assert_eq!(a.turn(&inside).await.1, "read: attached");
    let call = a.updates_of("tool_call")[0];
    assert_eq!(
        (&call["title"], &call["kind"]),
        (&json!("Read a.txt"), &json!("read"))
    );
    let outside = read(&home.path().join("secret.txt"));
    let text = a.turn(&outside).await.1;
    assert!(
        text.starts_with("read: Only files the user attached"),
        "{text}"
    );

    // Nothing is asked of the user, and there are no reviews.
    assert_eq!(a.turn("mcp mail").await.1, "mail.enabled: refused null");
    assert_eq!(a.turn("/review").await.1, "Echo: /review");
    let session = a.session.clone();
    a.stop().await;

    let mut a = Agent::start(home.path()).await;
    let mut resume = params.clone();
    resume["sessionId"] = json!(session);
    let resumed = a.call("session/resume", resume).await;
    assert!(resumed.get("error").is_none(), "{resumed}");
    a.session = session;
    let text = a.turn("locked").await.1;
    assert_eq!(
        text,
        format!("{locked} tool null prompt true sandbox readOnly note false"),
        "Codex keeps the tool with the conversation"
    );

    // A Codex that runs a command after all is stopped.
    a.prompt("escape").await;
    tokio::time::timeout(Duration::from_secs(10), a.child.wait())
        .await
        .expect("the chat ends")
        .unwrap();

    // What we do not know is not opened as something else.
    let mut a = Agent::start(home.path()).await;
    let mut other = params;
    other["_meta"]["orc"]["profile"] = json!("pilot");
    let refused = a.call("session/new", other).await;
    assert_eq!(refused["error"]["code"], -32602);
    a.stop().await;
}

/// A bot: no terminal, files in its own folder only, and plugins that ask.
#[tokio::test]
async fn bots_keep_to_their_folder_and_ask_for_plugins() {
    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name);
    for dir in ["bot-1", "files"] {
        std::fs::create_dir(at(dir)).unwrap();
    }
    std::fs::write(at("files").join("a.txt"), "attached").unwrap();
    std::fs::write(at("secret.txt"), "PELICAN").unwrap();
    let server = |name: &str| json!({ "name": name, "command": "orcd", "args": [], "env": [] });
    let params = |servers: Vec<Value>, who: &str| {
        json!({
            "cwd": at("bot-1"), "mcpServers": servers,
            "_meta": { "orc": {
                "profile": "bot", "filesDir": at("files"), "instructions": who, "guardPages": false,
                "allowedTools": ["mcp__github__read_issue"],
            } },
        })
    };
    let mut a = Agent::start(home.path()).await;
    let first = params(vec![server("orc")], "Your name is Ada.");
    let opened = a.call("session/new", first).await;
    a.session = opened["result"]["sessionId"].as_str().unwrap().to_string();
    let refused = a.set("mode", "bypass-permissions").await;
    assert_eq!(refused["error"]["code"], -32602);
    assert_eq!(
        a.turn("bot").await.1,
        "web live env [] sandbox readOnly shell false tools 5 servers mail.enabled,orc_bot_orc \
         asks true false who Your name is Ada."
    );
    // A bot is only talked to.
    assert_eq!(a.turn("/compact").await.1, "Echo: /compact");

    let write = r#"call write_file {"path":"notes/x.md","content":"hi"}"#;
    assert_eq!(a.turn(write).await.1, "true: Wrote notes/x.md.");
    let step = a.updates_of("tool_call")[0];
    assert_eq!(
        (&step["title"], &step["kind"]),
        (&json!("Write notes/x.md"), &json!("edit"))
    );
    assert!(at("bot-1").join("notes").join("x.md").is_file());
    let read = |path: &Path| format!("call read_file {}", json!({ "path": path }));
    let attached = read(&at("files").join("a.txt"));
    assert_eq!(a.turn(&attached).await.1, "true: attached");
    let secret = a.turn(&read(&at("secret.txt"))).await.1;
    assert!(secret.starts_with("false: Files can only"), "{secret}");
    let session = a.session.clone();
    a.stop().await;

    // Given a plugin and a new name later on.
    let mut a = Agent::start(home.path()).await;
    let mut resume = params(vec![server("orc"), server("github")], "Your name is Eve.");
    resume["sessionId"] = json!(session);
    let resumed = a.call("session/resume", resume).await;
    assert!(resumed.get("error").is_none(), "{resumed}");
    a.session = session;
    assert_eq!(
        a.turn("bot").await.1,
        "web cached env [] sandbox readOnly shell false tools 0 \
         servers mail.enabled,orc_bot_github,orc_bot_orc asks true false who Your name is Eve."
    );
    // orc's tools and those that only read run at once.
    for unasked in ["orc start_task", "github read_issue"] {
        let text = a.turn(&format!("plugin orc_bot_{unasked} {{}}")).await.1;
        assert_eq!(text, "\"accept\": null", "{unasked}");
    }
    for (option, action) in [
        ("allow", "accept"),
        ("allow_always", "accept"),
        ("reject", "decline"),
    ] {
        let id = a
            .prompt(r#"plugin orc_bot_github add_comment {"n":1}"#)
            .await;
        let asked = a.next(id).await;
        let request = &asked["params"];
        assert_eq!(request["_meta"]["orc"]["tool"], "mcp__github__add_comment");
        assert_eq!(request["toolCall"]["toolCallId"], "plugin");
        assert_eq!(request["toolCall"]["rawInput"]["n"], 1);
        let text = a.choose(&asked, option, Value::Null, id).await;
        // "Always" is remembered by the daemon, never by Codex.
        assert_eq!(text, format!("\"{action}\": null"));
    }
    // A server that is not the bot's own is not taken for one that is.
    for foreign in ["orc remember", "github read_issue"] {
        let text = a.turn(&format!("plugin {foreign} {{}}")).await.1;
        assert_eq!(text, "\"decline\": null", "{foreign}");
    }

    a.prompt("escape").await;
    tokio::time::timeout(Duration::from_secs(10), a.child.wait())
        .await
        .expect("the bot's agent ends")
        .unwrap();
}
