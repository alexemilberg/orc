//! A transcript as turns: what the user asked and what Claude Code did, each
//! turn with the client it was asked in. A conversation can be opened in more
//! than one (orc, the terminal, the Claude desktop app); they all append to
//! the same transcript, and orc uses this to show what was said elsewhere.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::convert::Converter;
use crate::transcript;

/// One prompt and what followed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// The prompt entry's uuid.
    pub id: String,
    /// The client that wrote it (`CLAUDE_CODE_ENTRYPOINT`: `cli`,
    /// `claude-desktop`, `orc`, ...); empty when the entry does not say.
    pub entrypoint: String,
    /// What the user wrote; empty for a turn Claude Code began on its own
    /// (a background task finished).
    pub prompt: String,
    /// The prompt's images: MIME type and base64 data.
    pub images: Vec<(String, String)>,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    /// Nothing more will be added to it.
    pub ended: bool,
    /// The user stopped it.
    pub interrupted: bool,
    /// ACP `session/update`s that show what Claude Code did, and when.
    pub updates: Vec<(DateTime<Utc>, Value)>,
}

/// Every turn of the conversation, oldest first, including those from before
/// it was compacted.
pub fn turns(entries: &[Value], cwd: &Path) -> Vec<Turn> {
    let mut converter = Converter::new(cwd.to_path_buf());
    let mut turns: Vec<Turn> = Vec::new();
    for entry in transcript::whole_chain(entries) {
        let at = entry["timestamp"]
            .as_str()
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.to_utc())
            .or_else(|| turns.last().map(|t| t.ended_at))
            .unwrap_or_default();
        if let Some((prompt, images)) = prompt_of(entry) {
            if let Some(before) = turns.last_mut() {
                before.ended = true;
            }
            turns.push(Turn {
                id: entry["uuid"].as_str().unwrap_or("").to_string(),
                entrypoint: entry["entrypoint"].as_str().unwrap_or("").to_string(),
                prompt,
                images,
                started_at: at,
                ended_at: at,
                ended: false,
                interrupted: false,
                updates: vec![],
            });
            continue;
        }
        let Some(turn) = turns.last_mut() else {
            continue;
        };
        if is_interruption(entry) {
            (turn.ended, turn.interrupted, turn.ended_at) = (true, true, at);
            continue;
        }
        if entry["type"] == "assistant" {
            // Filler Claude Code writes when it reopens a conversation.
            if entry["message"]["model"] == "<synthetic>"
                && entry["isApiErrorMessage"].as_bool() != Some(true)
            {
                continue;
            }
            turn.ended = entry["message"]["stop_reason"]
                .as_str()
                .is_some_and(|r| r != "tool_use" && r != "pause_turn");
        } else if entry["type"] != "user" {
            continue;
        }
        turn.ended_at = turn.ended_at.max(at);
        let updates = converter.replay(entry);
        turn.updates.extend(updates.into_iter().map(|u| (at, u)));
    }
    turns
}

/// The user's words and images when `entry` begins a turn.
fn prompt_of(entry: &Value) -> Option<(String, Vec<(String, String)>)> {
    let content = match entry["type"].as_str() {
        Some("user") => &entry["message"]["content"],
        // Sent while a turn ran: Claude Code keeps it as an attachment.
        Some("attachment")
            if entry["attachment"]["type"] == "queued_command"
                && entry["attachment"]["commandMode"] == "prompt"
                && entry["attachment"]["isMeta"].as_bool() != Some(true) =>
        {
            &entry["attachment"]["prompt"]
        }
        _ => return None,
    };
    let (text, images) = match content {
        Value::String(text) => (visible(text), vec![]),
        Value::Array(blocks) => {
            if blocks.iter().any(|b| b["type"] == "tool_result") {
                return None;
            }
            let texts: Vec<String> = blocks
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .map(visible)
                .filter(|t| !t.is_empty())
                .collect();
            let images = blocks
                .iter()
                .filter(|b| b["type"] == "image" && b["source"]["type"] == "base64")
                .filter_map(|b| {
                    let source = &b["source"];
                    Some((
                        source["media_type"].as_str()?.to_string(),
                        source["data"].as_str()?.to_string(),
                    ))
                })
                .collect();
            (texts.join("\n"), images)
        }
        _ => return None,
    };
    if text.starts_with(NOTIFICATION) {
        return Some((String::new(), vec![]));
    }
    if text.starts_with(INTERRUPTED) || (text.is_empty() && images.is_empty()) {
        return None;
    }
    Some((text, images))
}

const NOTIFICATION: &str = "<task-notification>";
const INTERRUPTED: &str = "[Request interrupted by user";

fn is_interruption(entry: &Value) -> bool {
    let content = &entry["message"]["content"];
    let starts = |v: &Value| v.as_str().is_some_and(|t| t.starts_with(INTERRUPTED));
    entry["type"] == "user"
        && (starts(content)
            || content
                .as_array()
                .is_some_and(|blocks| blocks.iter().any(|b| starts(&b["text"]))))
}

/// Notes that clients put around what the user wrote.
const NOTES: &[&str] = &[
    "system-reminder",
    "ide_opened_file",
    "ide_selection",
    "bash-input",
    "bash-stdout",
    "bash-stderr",
];

/// What the user typed: a slash command as `/name args`, without the notes
/// clients put before it.
fn visible(text: &str) -> String {
    if let Some(name) = transcript::between(text, "<command-name>", "</command-name>") {
        let args = transcript::between(text, "<command-args>", "</command-args>").unwrap_or("");
        return format!("{} {}", name.trim(), args.trim())
            .trim()
            .to_string();
    }
    let stripped = transcript::strip_markers(text);
    let mut rest = stripped.trim();
    'notes: loop {
        for tag in NOTES {
            let close = format!("</{tag}>");
            if rest.starts_with(&format!("<{tag}>"))
                && let Some(end) = rest.find(&close)
            {
                rest = rest[end + close.len()..].trim_start();
                continue 'notes;
            }
        }
        return rest.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(kind: &str, uuid: &str, parent: Option<&str>, content: Value) -> Value {
        json!({ "type": kind, "uuid": uuid, "parentUuid": parent, "entrypoint": "cli",
                "timestamp": "2026-12-27T15:16:08.000Z", "message": { "content": content } })
    }

    fn reply(uuid: &str, parent: &str, stop: &str, content: Value) -> Value {
        let mut e = entry("assistant", uuid, Some(parent), content);
        e["message"]["stop_reason"] = json!(stop);
        e
    }

    #[test]
    fn a_transcript_reads_as_turns() {
        let tool = |id: &str| json!([{ "type": "tool_use", "id": id, "name": "Read", "input": { "file_path": "/w/a" } }]);
        let result =
            |id: &str| json!([{ "type": "tool_result", "tool_use_id": id, "content": "x" }]);
        let mut queued = json!({ "type": "attachment", "uuid": "q", "parentUuid": "r2", "entrypoint": "cli",
            "attachment": { "type": "queued_command", "commandMode": "prompt", "prompt": "and this" } });
        queued["timestamp"] = json!("2026-12-27T15:17:00.000Z");
        let entries = vec![
            entry(
                "user",
                "p",
                None,
                json!([
                    { "type": "text", "text": "<system-reminder>\nhidden\n</system-reminder>" },
                    { "type": "text", "text": "hello?" },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "aa==" } },
                ]),
            ),
            // Two calls at once: the first one's result is beside the chain.
            reply("t1", "p", "tool_use", tool("one")),
            reply("t2", "t1", "tool_use", tool("two")),
            entry("user", "r1", Some("t1"), result("one")),
            entry("user", "r2", Some("t2"), result("two")),
            queued,
            reply(
                "a",
                "q",
                "end_turn",
                json!([{ "type": "text", "text": "Hi" }]),
            ),
            entry(
                "user",
                "c",
                Some("a"),
                json!("<command-name>/review</command-name><command-args>all</command-args>"),
            ),
            reply("b", "c", "tool_use", tool("three")),
            entry(
                "user",
                "i",
                Some("b"),
                json!([{ "type": "text", "text": "[Request interrupted by user for tool use]" }]),
            ),
            entry(
                "user",
                "n",
                Some("i"),
                json!("<task-notification>done</task-notification>"),
            ),
            reply("d", "n", "tool_use", tool("four")),
        ];
        let turns = turns(&entries, Path::new("/w"));
        let prompts: Vec<&str> = turns.iter().map(|t| t.prompt.as_str()).collect();
        assert_eq!(prompts, ["hello?", "and this", "/review all", ""]);
        assert_eq!(turns[0].images, [("image/png".into(), "aa==".into())]);
        assert_eq!(turns[0].entrypoint, "cli");
        let finished = turns[0]
            .updates
            .iter()
            .filter(|(_, u)| u["status"] == "completed")
            .count();
        assert_eq!(finished, 2, "{:#?}", turns[0].updates);
        let ended: Vec<bool> = turns.iter().map(|t| t.ended).collect();
        assert_eq!(ended, [true, true, true, false]);
        assert!(turns[2].interrupted && !turns[1].interrupted);
    }

    #[test]
    fn turns_from_before_a_compaction_are_kept() {
        let entries = vec![
            entry("user", "p", None, json!("first")),
            reply(
                "a",
                "p",
                "end_turn",
                json!([{ "type": "text", "text": "One" }]),
            ),
            json!({ "type": "system", "subtype": "compact_boundary", "uuid": "s", "parentUuid": null, "logicalParentUuid": "a" }),
            json!({ "type": "user", "uuid": "m", "parentUuid": "s", "isCompactSummary": true, "message": { "content": "summary" } }),
            entry("user", "q", Some("m"), json!("second")),
        ];
        let prompts: Vec<String> = turns(&entries, Path::new("/w"))
            .into_iter()
            .map(|t| t.prompt)
            .collect();
        assert_eq!(prompts, ["first", "second"]);
    }

    #[test]
    fn what_the_user_pasted_is_kept() {
        assert_eq!(visible("<div>mine</div>"), "<div>mine</div>");
        assert_eq!(visible("<bash-input>ls</bash-input>"), "");
        assert_eq!(visible("<system-reminder>x</system-reminder>\nhi"), "hi");
    }
}
