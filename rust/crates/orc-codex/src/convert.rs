//! Codex's notifications as ACP `session/update`s.
//!
//! Codex reports a turn as items (messages, commands, file changes, tool
//! calls) that start, stream and complete. Text becomes message and thought
//! chunks, everything that acts becomes a tool call.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::chat::READ_TOOL;
use crate::{bot, files};

pub struct Converter {
    cwd: PathBuf,
    /// Tool calls under way, by item id: an approval request names only the
    /// item, and shows what this holds.
    open: HashMap<String, Value>,
    /// Items whose text arrived as deltas.
    streamed: HashSet<String>,
    /// The kind, item and part the last chunk belonged to, until something
    /// else is shown.
    last_text: Option<(String, String, i64)>,
    /// The turn's messages, one after the other.
    said: String,
    /// A review's findings, shown at the end if no message carried them, and
    /// how much had been said when they came.
    review: Option<(String, usize)>,
    compacting: bool,
}

pub fn text_content(text: impl Into<String>) -> Value {
    json!({ "type": "content", "content": { "type": "text", "text": text.into() } })
}

fn chunk(kind: &str, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "content": { "type": "text", "text": text } })
}

const MESSAGE: &str = "agent_message_chunk";
const THOUGHT: &str = "agent_thought_chunk";

impl Converter {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            open: HashMap::new(),
            streamed: HashSet::new(),
            last_text: None,
            said: String::new(),
            review: None,
            compacting: false,
        }
    }

    pub fn begin_turn(&mut self) {
        self.open.clear();
        self.streamed.clear();
        self.last_text = None;
        self.said.clear();
        self.review = None;
    }

    /// What is left to show once the turn is over.
    pub fn end_turn(&mut self) -> Vec<Value> {
        let mut updates = Vec::new();
        if std::mem::take(&mut self.compacting) {
            updates.push(compaction(json!({
                "status": "failed",
                "error": { "message": "The conversation was not compacted." },
            })));
        }
        // Codex repeats the findings as a message after them, not always.
        if let Some((review, before)) = self.review.take()
            && self.said[before..].trim().is_empty()
            && !self.said.contains(review.trim())
        {
            updates.push(self.text_chunk(MESSAGE, "review", 0, &review));
        }
        updates
    }

    /// An item's text as a message of its own.
    pub fn message(&mut self, item: &Value) -> Option<Value> {
        let text = item["text"].as_str().filter(|t| !t.trim().is_empty())?;
        Some(self.text_chunk(MESSAGE, id(item), 0, text))
    }

    /// The tool call of the item an approval is about, if it was reported.
    pub fn open_call(&self, item: &str) -> Option<&Value> {
        self.open.get(item)
    }

    /// The call under way of the tool called `title` with this input. A tool
    /// server's approval request does not name its item.
    pub fn open_tool(&self, title: &str, input: &Value) -> Option<&Value> {
        let mut open = self.open.values();
        open.find(|call| call["title"] == title && call["rawInput"] == *input)
    }

    /// The updates for one of this thread's notifications.
    pub fn notification(&mut self, method: &str, params: &Value) -> Vec<Value> {
        let delta = |part: &str| (params["delta"].as_str(), params[part].as_i64());
        match method {
            "item/agentMessage/delta" => self.text(MESSAGE, params, delta("")),
            "item/reasoning/summaryTextDelta" => self.text(THOUGHT, params, delta("summaryIndex")),
            "item/reasoning/textDelta" => self.text(THOUGHT, params, delta("contentIndex")),
            "item/started" => self.started(&params["item"]),
            "item/completed" => self.completed(&params["item"]),
            "turn/plan/updated" => vec![plan(&params["plan"])],
            "thread/tokenUsage/updated" => usage(&params["tokenUsage"]).into_iter().collect(),
            "thread/name/updated" => params["threadName"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .map(|name| json!({ "sessionUpdate": "session_info_update", "title": name }))
                .into_iter()
                .collect(),
            _ => vec![],
        }
    }

    fn text(
        &mut self,
        kind: &str,
        params: &Value,
        (delta, part): (Option<&str>, Option<i64>),
    ) -> Vec<Value> {
        let item = params["itemId"].as_str().unwrap_or("");
        let Some(delta) = delta.filter(|d| !d.is_empty()) else {
            return vec![];
        };
        self.streamed.insert(item.to_string());
        vec![self.text_chunk(kind, item, part.unwrap_or(0), delta)]
    }

    /// A chunk, set apart from another message's text right before it.
    fn text_chunk(&mut self, kind: &str, item: &str, part: i64, text: &str) -> Value {
        let source = (kind.to_string(), item.to_string(), part);
        // The client keeps thoughts and messages apart by itself.
        let last = self.last_text.replace(source.clone());
        let apart = last.is_some_and(|last| last.0 == kind && last != source);
        if kind == MESSAGE {
            self.said.push_str(text);
        }
        if apart {
            chunk(kind, &format!("\n\n{text}"))
        } else {
            chunk(kind, text)
        }
    }

    fn started(&mut self, item: &Value) -> Vec<Value> {
        if item["type"] == "contextCompaction" {
            self.compacting = true;
            return vec![compaction(json!({ "status": "started" }))];
        }
        let Some(call) = self.tool_call(item) else {
            return vec![];
        };
        self.last_text = None;
        self.open.insert(id(item).to_string(), call.clone());
        vec![with(call, "sessionUpdate", json!("tool_call"))]
    }

    fn completed(&mut self, item: &Value) -> Vec<Value> {
        match item["type"].as_str().unwrap_or("") {
            "agentMessage" => {
                let mut text = String::new();
                if !self.streamed.contains(id(item)) {
                    text.push_str(item["text"].as_str().unwrap_or(""));
                }
                text.push_str(&asked(&item["questions"]));
                if text.trim().is_empty() {
                    return vec![];
                }
                vec![self.text_chunk(MESSAGE, id(item), 0, &text)]
            }
            "reasoning" if !self.streamed.contains(id(item)) => {
                let text = lines(&item["summary"], "\n\n");
                if text.is_empty() {
                    return vec![];
                }
                vec![self.text_chunk(THOUGHT, id(item), 0, &text)]
            }
            "contextCompaction" => {
                self.compacting = false;
                vec![compaction(json!({ "status": "completed" }))]
            }
            "exitedReviewMode" => {
                self.review = item["review"]
                    .as_str()
                    .filter(|r| !r.trim().is_empty())
                    .map(|r| (r.to_string(), self.said.len()));
                vec![]
            }
            _ => {
                let Some(mut call) = self.tool_call(item) else {
                    return vec![];
                };
                self.last_text = None;
                let known = self.open.remove(id(item)).is_some();
                let failed = matches!(item["status"].as_str(), Some("failed" | "declined"))
                    || item["success"] == false
                    || !item["failure"].is_null();
                call["status"] = json!(if failed { "failed" } else { "completed" });
                let kind = if known {
                    "tool_call_update"
                } else {
                    "tool_call"
                };
                vec![with(call, "sessionUpdate", json!(kind))]
            }
        }
    }

    /// The tool call an item shows as; `None` for the others.
    fn tool_call(&self, item: &Value) -> Option<Value> {
        let text = |key: &str| item[key].as_str().unwrap_or("");
        let mut content = Vec::new();
        let mut locations = Vec::new();
        let mut input = Value::Null;
        let (title, kind) = match item["type"].as_str()? {
            "commandExecution" => {
                input = json!({ "command": item["command"], "cwd": item["cwd"] });
                let output = text("aggregatedOutput");
                if !output.trim().is_empty() {
                    content.push(text_content(fenced("console", output.trim_end())));
                }
                command_title(item)
            }
            "fileChange" => {
                let changes = item["changes"].as_array()?;
                for change in changes {
                    let path = self.absolute(change["path"].as_str().unwrap_or(""));
                    let (diffs, places) = change_diffs(&path, change);
                    content.extend(diffs);
                    locations.extend(places);
                }
                self.changes_title(changes)
            }
            "mcpToolCall" => {
                input = item["arguments"].clone();
                if let Some(error) = item["error"]["message"].as_str() {
                    content.push(text_content(fenced("", error)));
                }
                let blocks = item["result"]["content"].as_array();
                content.extend(blocks.into_iter().flatten().filter_map(tool_output));
                (tool_name(text("server"), text("tool")), "other")
            }
            // Its text is the user's own file: only that it was read is shown.
            "dynamicToolCall" if text("tool") == READ_TOOL => {
                let path = item["arguments"]["path"].as_str().unwrap_or("");
                locations.push(json!({ "path": path }));
                let name = Path::new(path).file_name();
                let name = name.map_or("a file".into(), |n| n.to_string_lossy());
                (format!("Read {name}"), "read")
            }
            "dynamicToolCall" if files::is_file_tool(text("tool")) => {
                let of = |key: &str| item["arguments"][key].as_str().unwrap_or("");
                let path = self.absolute(of("path"));
                let name = self.display(&path);
                match text("tool") {
                    files::READ => {
                        locations.push(json!({ "path": path }));
                        (format!("Read {name}"), "read")
                    }
                    files::WRITE | files::EDIT => {
                        let (verb, old, new) = if text("tool") == files::EDIT {
                            ("Edit", json!(of("old_text")), of("new_text"))
                        } else {
                            ("Write", Value::Null, of("content"))
                        };
                        content.push(
                            json!({ "type": "diff", "path": path, "oldText": old, "newText": new }),
                        );
                        locations.push(json!({ "path": path }));
                        (format!("{verb} {name}"), "edit")
                    }
                    files::SEARCH => (format!("Search files for “{}”", of("text")), "search"),
                    _ => ("List files".to_string(), "search"),
                }
            }
            "dynamicToolCall" => {
                input = item["arguments"].clone();
                let blocks = item["contentItems"].as_array();
                content.extend(blocks.into_iter().flatten().filter_map(tool_output));
                (text("tool").to_string(), "other")
            }
            "webSearch" => web_title(item),
            "imageView" => {
                let path = text("path");
                locations.push(json!({ "path": path }));
                (format!("Read {}", self.display(path)), "read")
            }
            "imageGeneration" => {
                if let Some(path) = item["savedPath"].as_str() {
                    content.push(text_content(format!("Saved to {path}")));
                }
                ("Generate an image".to_string(), "other")
            }
            "collabAgentToolCall" => {
                if !text("prompt").is_empty() {
                    content.push(text_content(text("prompt")));
                }
                let title = match text("tool") {
                    "spawnAgent" => "Start an agent",
                    "sendInput" | "sendMessage" | "followupTask" => "Message an agent",
                    "resumeAgent" => "Resume an agent",
                    "wait" => "Wait for agents",
                    "closeAgent" | "interruptAgent" => "Stop an agent",
                    _ => "Look at the agents",
                };
                (title.to_string(), "think")
            }
            "sleep" => {
                let seconds = item["durationMs"].as_u64().unwrap_or(0).div_ceil(1000);
                (format!("Wait {seconds} s"), "other")
            }
            _ => return None,
        };
        let mut call = json!({
            "toolCallId": id(item), "title": title, "kind": kind, "status": "in_progress",
        });
        if !content.is_empty() {
            call["content"] = Value::Array(content);
        }
        if !locations.is_empty() {
            call["locations"] = Value::Array(locations);
        }
        if !input.is_null() {
            call["rawInput"] = input;
        }
        Some(call)
    }

    fn absolute(&self, path: &str) -> String {
        // `join` keeps a path that is absolute already.
        self.cwd.join(path).to_string_lossy().into_owned()
    }

    /// A path as the user knows it: inside the project, from its root.
    fn display(&self, path: &str) -> String {
        Path::new(path)
            .strip_prefix(&self.cwd)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string())
    }

    fn changes_title(&self, changes: &[Value]) -> (String, &'static str) {
        let all = |kind: &str| changes.iter().all(|c| c["kind"]["type"] == kind);
        let (verb, kind) = match () {
            _ if changes.is_empty() => return ("Edit files".into(), "edit"),
            _ if all("add") => ("Write", "edit"),
            _ if all("delete") => ("Delete", "delete"),
            _ => ("Edit", "edit"),
        };
        let paths: Vec<String> = changes
            .iter()
            .map(|c| self.display(c["path"].as_str().unwrap_or("")))
            .collect();
        (format!("{verb} {}", paths.join(", ")), kind)
    }
}

/// A tool server's tool as the client knows it, as in Claude Code.
pub fn tool_name(server: &str, tool: &str) -> String {
    let server = bot::own_server(server).unwrap_or(server);
    format!("mcp__{server}__{tool}")
}

fn id(item: &Value) -> &str {
    item["id"].as_str().unwrap_or("")
}

fn with(mut value: Value, key: &str, field: Value) -> Value {
    value[key] = field;
    value
}

fn lines(texts: &Value, between: &str) -> String {
    let texts = texts.as_array().into_iter().flatten();
    let texts: Vec<&str> = texts.filter_map(Value::as_str).collect();
    texts.join(between)
}

/// Questions a message asks without waiting for the answer: the user
/// answers in their next message.
fn asked(questions: &Value) -> String {
    let mut text = String::new();
    for question in questions.as_array().into_iter().flatten() {
        let title = question["title"].as_str().unwrap_or("");
        text.push_str(&format!("\n\n**{title}**\n"));
        for option in question["options"].as_array().into_iter().flatten() {
            text.push_str(&format!("\n- {}", option.as_str().unwrap_or("")));
        }
    }
    text
}

/// A compaction step, as `session_info_update` metadata (`orc/compaction`).
fn compaction(status: Value) -> Value {
    json!({ "sessionUpdate": "session_info_update", "_meta": { "orc/compaction": status } })
}

fn plan(steps: &Value) -> Value {
    let entries: Vec<Value> = steps
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            let status = match s["status"].as_str() {
                Some("inProgress") => "in_progress",
                Some("completed") => "completed",
                _ => "pending",
            };
            json!({ "content": s["step"], "status": status, "priority": "medium" })
        })
        .collect();
    json!({ "sessionUpdate": "plan", "entries": entries })
}

/// How full the context is: what the last request took, of the window.
fn usage(tokens: &Value) -> Option<Value> {
    let used = tokens["last"]["totalTokens"].as_u64()?;
    let size = tokens["modelContextWindow"].as_u64()?;
    Some(json!({ "sessionUpdate": "usage_update", "used": used, "size": size }))
}

/// A command by what Codex made of it: reading and searching are shown as
/// such, and a single command without the shell around it.
fn command_title(item: &Value) -> (String, &'static str) {
    let actions = item["commandActions"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let all = |kinds: &[&str]| {
        !actions.is_empty()
            && actions
                .iter()
                .all(|a| a["type"].as_str().is_some_and(|t| kinds.contains(&t)))
    };
    let kind = if all(&["read"]) {
        "read"
    } else if all(&["read", "listFiles", "search"]) {
        "search"
    } else {
        "execute"
    };
    let title = match actions {
        [only] => only["command"].as_str(),
        _ => None,
    };
    let title = title
        .or(item["command"].as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or("Terminal");
    (title.to_string(), kind)
}

fn web_title(item: &Value) -> (String, &'static str) {
    let action = &item["action"];
    let url = action["url"].as_str().unwrap_or("a page");
    match action["type"].as_str() {
        Some("openPage") => (format!("Fetch {url}"), "fetch"),
        Some("findInPage") => {
            let pattern = action["pattern"].as_str().unwrap_or("");
            (format!("Find \"{pattern}\" in {url}"), "fetch")
        }
        _ => match item["query"].as_str().filter(|q| !q.is_empty()) {
            Some(query) => (format!("\"{query}\""), "search"),
            None => ("Search the web".to_string(), "search"),
        },
    }
}

/// One block of a tool's result; pictures and sound are only mentioned.
fn tool_output(block: &Value) -> Option<Value> {
    let text = match block["type"].as_str()? {
        "text" | "inputText" => block["text"].as_str()?.to_string(),
        "image" | "inputImage" => "[image]".to_string(),
        "audio" | "inputAudio" => "[audio]".to_string(),
        "resource" => block["resource"]["text"].as_str()?.to_string(),
        "resource_link" => block["uri"].as_str()?.to_string(),
        _ => return None,
    };
    Some(text_content(text))
}

/// `text` in a code fence longer than any inside it.
pub fn fenced(language: &str, text: &str) -> String {
    let longest = text
        .lines()
        .map(|l| l.chars().take_while(|c| *c == '`').count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{text}\n{fence}")
}

/// ACP `diff` blocks and locations for one changed file. A new or deleted
/// file comes whole; an update is a unified diff, shown a hunk each.
fn change_diffs(path: &str, change: &Value) -> (Vec<Value>, Vec<Value>) {
    let text = change["diff"].as_str().unwrap_or("");
    let diff = |old: Value, new: &str| json!({ "type": "diff", "path": path, "oldText": old, "newText": new });
    let whole = |block: Value| (vec![block], vec![json!({ "path": path })]);
    match change["kind"]["type"].as_str() {
        Some("add") => return whole(diff(Value::Null, text)),
        Some("delete") => return whole(diff(json!(text), "")),
        _ => {}
    }
    let mut diffs = Vec::new();
    let mut locations = Vec::new();
    for (line, old, new) in hunks(text) {
        locations.push(json!({ "path": path, "line": line }));
        let old = if old.is_empty() {
            Value::Null
        } else {
            json!(old.join("\n"))
        };
        diffs.push(diff(old, &new.join("\n")));
    }
    if locations.is_empty() {
        locations.push(json!({ "path": path }));
    }
    if let Some(moved) = change["kind"]["move_path"].as_str() {
        diffs.push(text_content(format!("Moved to {moved}")));
    }
    (diffs, locations)
}

type Hunk<'a> = (u64, Vec<&'a str>, Vec<&'a str>);

/// The hunks of a unified diff: the first new line, the old and the new text.
/// The line counts in the header say where a hunk ends, so a removed line
/// that itself starts with `-- ` is not taken for a file header.
fn hunks(diff: &str) -> Vec<Hunk<'_>> {
    let mut out: Vec<Hunk<'_>> = Vec::new();
    let (mut old_left, mut new_left) = (0, 0);
    for line in diff.lines() {
        if old_left == 0 && new_left == 0 {
            if let Some((old, new)) = hunk_header(line) {
                (old_left, new_left) = (old.1, new.1);
                out.push((new.0, vec![], vec![]));
            }
            continue;
        }
        let Some((_, old, new)) = out.last_mut() else {
            continue;
        };
        match line.as_bytes().first() {
            Some(b'\\') => {}
            Some(b'-') => {
                old.push(&line[1..]);
                old_left = old_left.saturating_sub(1);
            }
            Some(b'+') => {
                new.push(&line[1..]);
                new_left = new_left.saturating_sub(1);
            }
            _ => {
                let text = line.strip_prefix(' ').unwrap_or(line);
                old.push(text);
                new.push(text);
                old_left = old_left.saturating_sub(1);
                new_left = new_left.saturating_sub(1);
            }
        }
    }
    out
}

/// `@@ -1,3 +1,4 @@`: each side's first line and line count.
fn hunk_header(line: &str) -> Option<((u64, u64), (u64, u64))> {
    let mut parts = line.strip_prefix("@@ ")?.split(' ');
    let mut side = |sign: char| {
        let range = parts.next()?.strip_prefix(sign)?;
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some((side('-')?, side('+')?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn converter() -> Converter {
        Converter::new(PathBuf::from(if cfg!(windows) { "C:\\p" } else { "/p" }))
    }

    fn item(method: &str, item: Value) -> (String, Value) {
        (method.to_string(), json!({ "item": item }))
    }

    fn run(c: &mut Converter, events: Vec<(String, Value)>) -> Vec<Value> {
        events
            .iter()
            .flat_map(|(method, params)| c.notification(method, params))
            .collect()
    }

    fn delta(item: &str, text: &str) -> (String, Value) {
        (
            "item/agentMessage/delta".into(),
            json!({ "itemId": item, "delta": text }),
        )
    }

    #[test]
    fn text_streams_once_and_messages_stay_apart() {
        let mut c = converter();
        let updates = run(
            &mut c,
            vec![
                delta("m1", "Hel"),
                delta("m1", "lo"),
                item(
                    "item/completed",
                    json!({ "type": "agentMessage", "id": "m1", "text": "Hello" }),
                ),
                item(
                    "item/completed",
                    json!({ "type": "agentMessage", "id": "m2", "text": "Bye" }),
                ),
            ],
        );
        let texts: Vec<_> = updates.iter().map(|u| &u["content"]["text"]).collect();
        assert_eq!(texts, ["Hel", "lo", "\n\nBye"]);
    }

    #[test]
    fn an_answer_after_a_thought_starts_clean() {
        let mut c = converter();
        let thought = |part: i64, text: &str| {
            (
                "item/reasoning/summaryTextDelta".to_string(),
                json!({ "itemId": "r1", "summaryIndex": part, "delta": text }),
            )
        };
        let events = vec![thought(0, "Hm"), thought(1, "So"), delta("m1", "Hello")];
        let updates = run(&mut c, events);
        let texts: Vec<_> = updates.iter().map(|u| &u["content"]["text"]).collect();
        assert_eq!(texts, ["Hm", "\n\nSo", "Hello"]);
    }

    #[test]
    fn a_review_survives_other_text_and_compaction() {
        let mut c = converter();
        let review = json!({ "type": "exitedReviewMode", "id": "r", "review": "One bug" });
        let compaction = json!({ "type": "contextCompaction", "id": "c" });
        run(
            &mut c,
            vec![
                delta("m", "I'll look"),
                item("item/started", compaction.clone()),
                item("item/completed", compaction),
                item("item/completed", review),
            ],
        );
        let shown = c.end_turn();
        assert_eq!(shown[0]["content"]["text"], "\n\nOne bug");
    }

    #[test]
    fn commands_show_what_they_do() {
        let mut c = converter();
        let command = |status: &str, output: Value| {
            json!({
                "type": "commandExecution", "id": "c1", "command": "pwsh -Command 'cargo test'", "cwd": "/p",
                "commandActions": [{ "type": "unknown", "command": "cargo test" }],
                "status": status, "aggregatedOutput": output, "exitCode": null,
            })
        };
        let updates = run(
            &mut c,
            vec![
                item("item/started", command("inProgress", Value::Null)),
                item("item/completed", command("failed", json!("boom\n"))),
            ],
        );
        assert_eq!(updates[0]["sessionUpdate"], "tool_call");
        assert_eq!(updates[0]["title"], "cargo test");
        assert_eq!(updates[0]["kind"], "execute");
        assert_eq!(
            updates[0]["rawInput"]["command"],
            "pwsh -Command 'cargo test'"
        );
        assert_eq!(updates[1]["sessionUpdate"], "tool_call_update");
        assert_eq!(updates[1]["status"], "failed");
        assert_eq!(
            updates[1]["content"][0]["content"]["text"],
            "```console\nboom\n```"
        );
    }

    #[test]
    fn a_changed_file_is_a_diff_per_hunk() {
        let mut c = converter();
        let diff =
            "@@ -1,2 +1,2 @@\n a\n--- b\n+c\n@@ -9 +9,2 @@\n x\n+y\n\\ No newline at end of file\n";
        let updates = run(
            &mut c,
            vec![item(
                "item/completed",
                json!({
                    "type": "fileChange", "id": "f", "status": "completed",
                    "changes": [{ "path": "src/a.sql", "kind": { "type": "update", "move_path": null }, "diff": diff }],
                }),
            )],
        );
        let call = &updates[0];
        assert_eq!(call["sessionUpdate"], "tool_call", "it was never started");
        assert_eq!(call["title"], "Edit src/a.sql");
        assert_eq!(call["content"][0]["oldText"], "a\n-- b");
        assert_eq!(call["content"][0]["newText"], "a\nc");
        assert_eq!(call["content"][1]["newText"], "x\ny");
        assert_eq!(call["locations"][1]["line"], 9);
    }

    #[test]
    fn a_new_file_comes_whole() {
        let mut c = converter();
        let updates = run(
            &mut c,
            vec![item(
                "item/started",
                json!({
                    "type": "fileChange", "id": "f", "status": "inProgress",
                    "changes": [{ "path": "a.txt", "kind": { "type": "add" }, "diff": "hi\n" }],
                }),
            )],
        );
        assert_eq!(updates[0]["title"], "Write a.txt");
        assert!(updates[0]["content"][0]["oldText"].is_null());
        assert_eq!(updates[0]["content"][0]["newText"], "hi\n");
        assert!(c.open_call("f").is_some());
    }

    #[test]
    fn a_review_is_shown_when_no_message_carried_it() {
        let mut c = converter();
        let review = || {
            item(
                "item/completed",
                json!({ "type": "exitedReviewMode", "id": "r", "review": "Looks good" }),
            )
        };
        run(&mut c, vec![review()]);
        assert_eq!(c.end_turn()[0]["content"]["text"], "Looks good");
        c.begin_turn();
        run(&mut c, vec![review(), delta("m", "Looks good")]);
        assert!(c.end_turn().is_empty());
    }

    #[test]
    fn fences_grow_past_fences_inside() {
        assert_eq!(fenced("", "a"), "```\na\n```");
        assert_eq!(fenced("", "```\nx"), "````\n```\nx\n````");
    }
}
