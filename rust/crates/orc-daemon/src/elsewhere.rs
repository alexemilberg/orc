//! What was said to a chat's agent outside orc. Claude Code keeps one
//! transcript per conversation, and the user can open an orc chat's in the
//! terminal or the Claude desktop app and go on there. Those turns are read
//! from the transcript and recorded like orc's own, so the chat looks the same
//! in both.
//!
//! Only finished turns are recorded, once each (a turn's id comes from its
//! prompt's in the transcript), at the place their time gives them.

use std::path::Path;

use chrono::{DateTime, TimeDelta, Utc};
use orc_acp::SessionUpdate;
use orc_claude::history::{self, Turn};
use orc_claude::transcript;
use orc_store::conversation::{self, ActivityPatch, NewActivity, NewMessage};
use rusqlite::Connection;
use serde_json::json;

use crate::chat::{insert_tool, new_id, update_tool};

/// The names orc's own Claude Code has given itself (`CLAUDE_CODE_ENTRYPOINT`):
/// now, before the app was renamed, and the driver's own default.
const OURS: &[&str] = &["orc", "agent-orchestrator", "sdk-ts"];

/// How far a turn's start in the transcript can be from the one orc noted.
const SAME_START: TimeDelta = TimeDelta::seconds(60);

/// What a transcript says about other clients.
#[derive(Debug, Default)]
pub struct Elsewhere {
    /// Finished turns that another client asked for, oldest first.
    pub turns: Vec<Turn>,
    /// The conversation's latest turn is another client's, so an agent that
    /// was already running does not know of it.
    pub latest: bool,
}

/// Reads the transcript at `path` of a chat that works in `cwd`.
pub fn read(path: &Path, cwd: &Path) -> Elsewhere {
    let named = std::env::var("CLAUDE_CODE_ENTRYPOINT").unwrap_or_default();
    let elsewhere = |t: &Turn| {
        let by = t.entrypoint.as_str();
        !by.is_empty() && !OURS.contains(&by) && by != named
    };
    let turns = history::turns(&transcript::read(path), cwd);
    Elsewhere {
        latest: turns.last().is_some_and(elsewhere),
        turns: turns
            .into_iter()
            .filter(|t| elsewhere(t) && t.ended && !t.id.is_empty())
            // A command of the client's own (`/config`) says nothing.
            .filter(|t| !t.updates.is_empty() || t.interrupted)
            .collect(),
    }
}

/// Records the `turns` that `session` does not have yet; returns how many.
pub fn record(conn: &Connection, session: &str, turns: &[Turn]) -> anyhow::Result<usize> {
    let mut stored = conversation::list_turns(conn, session)?;
    let mut added = 0;
    for turn in turns {
        let id = format!("turn-{}", turn.id);
        let known = stored.iter().any(|s| {
            let started = s.started_at.unwrap_or(s.requested_at);
            // Orc's own after all: written while it went by another name.
            let same = turn.prompt.trim() == s.prompt.trim()
                && (started - turn.started_at).abs() < SAME_START;
            s.id == id || (same && !is_recorded(&s.id, turns))
        });
        if known {
            continue;
        }
        // Sequences move as turns are put in between, so they are read again.
        let next = stored
            .iter()
            .filter(|s| s.started_at.unwrap_or(s.requested_at) > turn.started_at)
            .map(|s| s.sequence)
            .min();
        let first = insert(conn, session, &id, turn)?;
        if let Some(next) = next {
            conversation::move_before(conn, session, first, next)?;
        }
        stored = conversation::list_turns(conn, session)?;
        added += 1;
    }
    Ok(added)
}

/// Whether a stored turn is one recorded from `turns`.
fn is_recorded(id: &str, turns: &[Turn]) -> bool {
    turns
        .iter()
        .any(|t| id.strip_prefix("turn-") == Some(t.id.as_str()))
}

/// Adds a turn at the conversation's end; returns its sequence.
fn insert(conn: &Connection, session: &str, id: &str, turn: &Turn) -> anyhow::Result<i64> {
    let started = turn.started_at;
    let first = conversation::insert_turn(conn, session, id, &turn.prompt, started)?.sequence;
    conversation::start_turn(conn, id, started)?;
    let say = |role, origin, text: &str, at| {
        let message = new_id("msg");
        conversation::insert_message(
            conn,
            NewMessage {
                id: &message,
                session_id: session,
                turn_id: Some(id),
                role,
                origin,
                text,
                client_message_id: "",
                streaming: false,
            },
            at,
        )
        .map(|_| message)
    };
    let step = |kind, summary, detail, at: DateTime<Utc>| {
        let step = new_id("act");
        conversation::insert_activity(
            conn,
            NewActivity {
                id: &step,
                session_id: session,
                turn_id: Some(id),
                activity_kind: kind,
                status: "completed",
                summary,
                detail: &detail,
                request_id: "",
                provider_item_id: "",
            },
            at,
        )
        .map(|_| step)
    };
    if !turn.prompt.is_empty() || !turn.images.is_empty() {
        let message = say("user", "human", &turn.prompt, started)?;
        let images: Vec<(&str, &str)> = turn
            .images
            .iter()
            .map(|(mime, data)| (mime.as_str(), data.as_str()))
            .collect();
        conversation::insert_attachments(conn, session, &message, &images)?;
    }
    let mut plan: Option<String> = None;
    for (at, update) in &turn.updates {
        let at = *at;
        match SessionUpdate::from_wire(update) {
            SessionUpdate::AgentMessageChunk { text } if !text.trim().is_empty() => {
                say("assistant", "provider", &text, at)?;
            }
            SessionUpdate::AgentThoughtChunk { text } if !text.trim().is_empty() => {
                step("reasoning", "Thinking", json!({ "text": text }), at)?;
            }
            SessionUpdate::ToolCall(call) => insert_tool(conn, session, Some(id), &call, at)?,
            SessionUpdate::ToolCallUpdate(change) => {
                update_tool(conn, session, Some(id), &change, at)?
            }
            SessionUpdate::Plan { entries } => {
                let entries: Vec<_> = entries
                    .iter()
                    .map(|e| json!({ "content": e.content, "status": e.status, "priority": e.priority }))
                    .collect();
                let detail = json!({ "entries": entries });
                match &plan {
                    Some(plan) => {
                        let patch = ActivityPatch {
                            detail: Some(detail),
                            ..Default::default()
                        };
                        conversation::update_activity(conn, plan, &patch, at)?;
                    }
                    None => plan = Some(step("plan", "Plan", detail, at)?),
                }
            }
            _ => {}
        }
    }
    let (state, open) = if turn.interrupted {
        ("interrupted", "cancelled")
    } else {
        ("completed", "completed")
    };
    conversation::close_open_activities(conn, id, open, turn.ended_at)?;
    conversation::finish_turn(conn, id, state, "", "", turn.ended_at)?;
    Ok(first)
}
