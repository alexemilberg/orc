//! What the rail's Overview shows, worked out from the conversation and the chat (`lib/inspector.ts`).

use std::collections::{BTreeMap, HashMap};

use crate::chat::files::display_path;
use crate::chat::sub_agents::is_late_step;
use crate::chat::timeline::edited_paths;
use crate::wire::{Activity, Conversation, DiffFile, PlanEntry, SessionView, Turn};

use super::time::{duration, ends_in, parse_ms};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StatusTone {
    Working,
    Waiting,
    Starting,
    Idle,
    Asleep,
    Ended,
}

#[derive(Debug, PartialEq)]
pub struct Status {
    pub tone: StatusTone,
    pub label: &'static str,
    /// What that means for the reader, when it is not obvious.
    pub hint: Option<String>,
}

/// The newest turn.
#[derive(Debug, PartialEq)]
pub struct TurnSummary {
    pub state: String,
    /// When it started, or was asked for while it waits its turn.
    pub started: Option<i64>,
    pub completed: Option<i64>,
    /// Its commands, edits and other tools.
    pub tools: usize,
}

impl TurnSummary {
    pub fn is_running(&self) -> bool {
        self.state == "running"
    }

    pub fn line(&self, now: i64) -> String {
        let took = self.started.map(|at| duration(self.completed.unwrap_or(now) - at));
        let tools = format!("{} tool call{}", self.tools, if self.tools == 1 { "" } else { "s" });
        if self.is_running() {
            return format!("This turn: {}, {tools}", took.as_deref().unwrap_or("running"));
        }
        let state = if self.state == "completed" { "finished" } else { &self.state };
        format!("Last turn {state}{}, {tools}", took.map(|t| format!(" in {t}")).unwrap_or_default())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangedFile {
    /// Relative to the chat's worktree when it is inside it.
    pub path: String,
    pub edits: usize,
    /// The newest edit is still running.
    pub running: bool,
    /// `added`, `modified`, `deleted` or `renamed`, when the edits carried a diff.
    pub status: Option<String>,
    pub additions: i64,
    pub deletions: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FeedTone {
    Now,
    Good,
    Warn,
    Bad,
    Neutral,
}

#[derive(Debug, PartialEq)]
pub struct FeedEvent {
    pub key: String,
    /// The activity to scroll to in the chat; None for a turn's end, and for what a sub-agent did after its turn.
    pub activity: Option<String>,
    /// `command`, `file_change`, `mcp_tool`, `approval` or `turn`.
    pub kind: String,
    pub label: String,
    pub tone: FeedTone,
    pub at: String,
}

/// The rail shows only the newest few; the chat has the rest.
pub const FEED_LIMIT: usize = 5;

fn is_tool(a: &Activity) -> bool {
    matches!(a.activity_kind.as_str(), "command" | "file_change" | "mcp_tool")
}

pub fn status(session: &SessionView, c: Option<&Conversation>, now: i64) -> Status {
    let plain = |tone, label| Status { tone, label, hint: None };
    let hinted = |tone, label, hint: &str| Status { tone, label, hint: Some(hint.to_owned()) };
    if session.is_terminated {
        return hinted(StatusTone::Ended, "Done", "This chat is done: the agent has stopped.");
    }
    if session.provision_error.is_some() {
        return hinted(StatusTone::Ended, "Did not start", "The agent could not be started.");
    }
    if c.is_some_and(|c| c.activities.iter().any(|a| a.activity_kind == "approval" && a.status == "pending")) {
        return hinted(StatusTone::Waiting, "Waiting for you", "Claude Code asks for permission.");
    }
    if c.is_some_and(Conversation::is_busy) {
        return plain(StatusTone::Working, "Working");
    }
    if let Some(ends) = &session.ends_at {
        return Status {
            tone: StatusTone::Idle,
            label: "Done",
            hint: Some(format!("Ends {}, and its worktree is removed. A message keeps it open.", ends_in(ends, now))),
        };
    }
    if session.done_at.is_some() {
        return hinted(StatusTone::Idle, "Archived", "A message brings it back.");
    }
    match c.map_or("connecting", |c| c.controller.as_str()) {
        "connecting" => plain(StatusTone::Starting, "Starting"),
        "hibernated" | "stopped" => hinted(StatusTone::Asleep, "Not running", "A message starts the agent again and resumes the chat."),
        _ => plain(StatusTone::Idle, "Ready"),
    }
}

/// The steps of the newest plan the agent reported, if it made one.
pub fn latest_plan(activities: &[Activity]) -> Option<&[PlanEntry]> {
    let plan = activities.iter().filter(|a| a.activity_kind == "plan").max_by_key(|a| a.sequence)?;
    plan.detail.as_ref()?.entries.as_deref().filter(|e| !e.is_empty())
}

fn tool_diff(a: &Activity) -> Vec<DiffFile> {
    let files = a.detail.as_ref().and_then(|d| d.other.get("diff")).and_then(|d| d.as_array());
    let read = |f: &serde_json::Value| (f["path"].is_string() && f["additions"].is_i64() && f["deletions"].is_i64()).then(|| serde_json::from_value(f.clone()).ok())?;
    files.into_iter().flatten().filter_map(read).collect()
}

/// Files edited in this chat, the latest first. Failed and cancelled edits do not count. A file the chat
/// created stays added however often it is edited after.
pub fn changed_files(activities: &[Activity], root: Option<&str>) -> Vec<ChangedFile> {
    let mut files: HashMap<String, (i64, ChangedFile)> = HashMap::new();
    let mut ordered: Vec<&Activity> = activities.iter().filter(|a| !matches!(a.status.as_str(), "failed" | "cancelled")).collect();
    ordered.sort_by_key(|a| a.sequence);
    for a in ordered {
        let mut touched: BTreeMap<String, Option<DiffFile>> = tool_diff(a).into_iter().map(|d| (display_path(&d.path, root), Some(d))).collect();
        if a.activity_kind == "file_change" {
            for path in edited_paths(a) {
                touched.entry(display_path(&path, root)).or_default();
            }
        }
        for (path, diff) in touched {
            let (last, file) = files.entry(path.clone()).or_insert_with(|| (a.sequence, ChangedFile { path, ..Default::default() }));
            *last = a.sequence;
            file.edits += 1;
            file.running = matches!(a.status.as_str(), "running" | "pending");
            if let Some(d) = diff {
                file.additions += d.additions;
                file.deletions += d.deletions;
                if file.status.as_deref() != Some("added") || d.status != "modified" {
                    file.status = Some(d.status);
                }
            }
        }
    }
    let mut files: Vec<_> = files.into_values().collect();
    files.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.path.cmp(&y.path)));
    files.into_iter().map(|(_, file)| file).collect()
}

fn chosen(a: &Activity) -> Option<&crate::wire::ApprovalOption> {
    let detail = a.detail.as_ref()?;
    detail.options.as_ref()?.iter().find(|o| Some(&o.id) == detail.decision.as_ref())
}

fn activity_event(a: &Activity) -> FeedEvent {
    let approval = a.activity_kind == "approval";
    let tone = match a.status.as_str() {
        "pending" if approval => FeedTone::Warn,
        _ if approval => if chosen(a).is_some_and(|o| o.kind.starts_with("allow")) { FeedTone::Good } else { FeedTone::Neutral },
        "running" | "pending" => FeedTone::Now,
        "completed" => FeedTone::Good,
        "failed" => FeedTone::Bad,
        _ => FeedTone::Neutral,
    };
    let label = match (a.status.as_str(), chosen(a)) {
        _ if !approval => a.summary.clone(),
        ("pending", _) => format!("Asks to: {}", a.summary),
        ("resolved", Some(o)) => format!("{}: {}", o.name, a.summary),
        _ => format!("No decision: {}", a.summary),
    };
    FeedEvent { key: a.id.clone(), activity: (!is_late_step(a)).then(|| a.id.clone()), kind: a.activity_kind.clone(), label, tone, at: a.created_at.clone() }
}

fn turn_event(turn: &Turn) -> Option<FeedEvent> {
    let at = turn.completed_at.clone()?;
    let (label, tone) = match turn.state.as_str() {
        "completed" => {
            let took = turn.started_at.as_ref().map(|s| duration(parse_ms(&at).zip(parse_ms(s)).map_or(0, |(end, start)| end - start)));
            (format!("Turn finished{}", took.map(|t| format!(" in {t}")).unwrap_or_default()), FeedTone::Good)
        }
        "failed" => (format!("Turn failed{}", turn.error_message.as_ref().map(|m| format!(": {m}")).unwrap_or_default()), FeedTone::Bad),
        "interrupted" | "cancelled" if turn.failure_code.as_deref() == Some("DAEMON_RESTARTED") => ("Turn stopped when the daemon restarted".into(), FeedTone::Neutral),
        "interrupted" | "cancelled" => ("Turn stopped".into(), FeedTone::Neutral),
        _ => return None,
    };
    Some(FeedEvent { key: format!("turn-{}", turn.id), activity: None, kind: "turn".into(), label, tone, at })
}

/// Tool calls, permission requests and turn ends, newest first: the first [`FEED_LIMIT`], and how many there
/// are (to 200). Thinking, plans and notes stay in the chat.
pub fn feed(c: &Conversation) -> (Vec<FeedEvent>, usize) {
    // A turn's end sorts after everything in it, so it lands on top of its own work.
    let mut last: HashMap<&str, i64> = HashMap::new();
    let steps = c.activities.iter().map(|a| (&a.turn_id, a.sequence)).chain(c.messages.iter().map(|m| (&m.turn_id, m.sequence)));
    for (turn, sequence) in steps {
        if let Some(turn) = turn {
            let at = last.entry(turn).or_default();
            *at = sequence.max(*at);
        }
    }
    let mut events: Vec<((i64, bool), FeedEvent)> =
        c.activities.iter().filter(|a| is_tool(a) || a.activity_kind == "approval").map(|a| ((a.sequence, false), activity_event(a))).collect();
    events.extend(c.turns.iter().filter_map(|t| {
        let order = last.get(t.id.as_str()).copied().unwrap_or_default().max(t.anchor_sequence);
        Some(((order, true), turn_event(t)?))
    }));
    events.sort_by_key(|(order, _)| std::cmp::Reverse(*order));
    let total = events.len().min(200);
    (events.into_iter().take(FEED_LIMIT).map(|(_, e)| e).collect(), total)
}

pub fn latest_turn(c: &Conversation) -> Option<TurnSummary> {
    let turn = c.turns.iter().rev().max_by_key(|t| t.anchor_sequence)?;
    Some(TurnSummary {
        state: turn.state.clone(),
        started: parse_ms(turn.started_at.as_ref().unwrap_or(&turn.requested_at)),
        completed: turn.completed_at.as_deref().and_then(parse_ms),
        tools: c.activities.iter().filter(|a| a.turn_id.as_ref() == Some(&turn.id) && is_tool(a)).count(),
    })
}

/// How full the model's context is, in percent.
pub fn context_percent(used: u64, window: u64) -> Option<u32> {
    (window > 0).then(|| (used as f64 / window as f64 * 100.0).min(100.0).round() as u32)
}

/// A token count for a glance: 950, 12k, 1.2M.
pub fn tokens(n: u64) -> String {
    let short = |v: f64, unit: &str| if v < 10.0 { format!("{}{unit}", (v * 10.0).round() / 10.0) } else { format!("{}{unit}", v.round()) };
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => short(n as f64 / 1e3, "k"),
        _ => short(n as f64 / 1e6, "M"),
    }
}

/// Changes when the agent may have changed the worktree: the steps and turns with their states, not its words.
pub fn work_key(c: Option<&Conversation>) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for a in c.iter().flat_map(|c| &c.activities).filter(|a| !matches!(a.activity_kind.as_str(), "reasoning" | "plan")) {
        (&a.id, &a.status).hash(&mut h);
    }
    for t in c.iter().flat_map(|c| &c.turns) {
        (&t.id, &t.state).hash(&mut h);
    }
    h.finish()
}

/// Changes when the chat's edits do.
pub fn edits_key(c: Option<&Conversation>) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for a in c.iter().flat_map(|c| &c.activities).filter(|a| a.activity_kind == "file_change") {
        (&a.id, a.revision, &a.status).hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const ROOT: Option<&str> = Some(r"C:\wt\s");

    fn act(id: &str, sequence: i64, kind: &str, status: &str, summary: &str, detail: Value) -> Activity {
        serde_json::from_value(json!({"id": id, "sequence": sequence, "activityKind": kind, "status": status, "summary": summary, "createdAt": "2026-12-07T10:00:00Z", "turnId": "t1", "detail": detail})).unwrap()
    }

    fn talk(controller: &str, activities: Vec<Activity>) -> Conversation {
        Conversation { controller: controller.into(), activities, ..Default::default() }
    }

    #[test]
    fn status_puts_a_question_above_working_and_an_end_above_all() {
        let s = SessionView::default();
        let of = |s: &SessionView, c: Option<&Conversation>| status(s, c, 0).tone;
        assert_eq!(of(&s, Some(&talk("busy", vec![act("a", 1, "approval", "pending", "Edit x", json!({}))]))), StatusTone::Waiting);
        assert_eq!(of(&s, Some(&talk("busy", vec![]))), StatusTone::Working);
        assert_eq!(of(&s, None), StatusTone::Starting);
        assert_eq!(of(&s, Some(&talk("hibernated", vec![]))), StatusTone::Asleep);
        assert_eq!(of(&s, Some(&talk("ready", vec![]))), StatusTone::Idle);
        assert_eq!(of(&SessionView { is_terminated: true, ..s }, Some(&talk("busy", vec![]))), StatusTone::Ended);
    }

    #[test]
    fn the_newest_plan_counts() {
        let entries = |word: &str| json!({"entries": [{"content": word, "status": "pending"}]});
        let all = [act("p2", 3, "plan", "completed", "Plan", entries("new")), act("p1", 1, "plan", "completed", "Plan", entries("old"))];
        assert_eq!(latest_plan(&all).unwrap()[0].content, "new");
        assert!(latest_plan(&[]).is_none());
    }

    #[test]
    fn paths_in_the_worktree_are_relative() {
    }

    #[test]
    fn edits_group_by_file_and_add_up() {
        let diff = |path: &str, status: &str, add: i64, del: i64| json!({"diff": [{"path": format!(r"C:\wt\s\{path}"), "status": status, "additions": add, "deletions": del}]});
        let files = changed_files(
            &[
                act("e1", 1, "file_change", "completed", "Write new.rs", diff("new.rs", "added", 10, 0)),
                act("e2", 2, "file_change", "completed", "Edit `src/lib.rs` twice", json!({})),
                act("e3", 3, "file_change", "failed", "Edit a.rs", diff("a.rs", "modified", 50, 50)),
                act("e4", 4, "file_change", "running", "Edit", diff("new.rs", "modified", 2, 4)),
                act("e5", 5, "file_change", "completed", "Edit", json!({"locations": [r"C:\wt\s\src\a.rs"]})),
                act("c1", 6, "command", "completed", "ls", json!({})),
            ],
            ROOT,
        );
        let plain = |path: &str| ChangedFile { path: path.into(), edits: 1, ..Default::default() };
        let new = ChangedFile { path: "new.rs".into(), edits: 2, running: true, status: Some("added".into()), additions: 12, deletions: 4 };
        assert_eq!(files, [plain("src/a.rs"), new, plain("src/lib.rs")]);
    }

    #[test]
    fn the_feed_lists_tools_answers_and_turn_ends_newest_first() {
        let mut c = talk(
            "ready",
            vec![
                act("r", 2, "reasoning", "completed", "Thinking", json!({})),
                act("c", 3, "command", "completed", "cargo test", json!({})),
                act("x", 4, "approval", "resolved", "Edit a", json!({"options": [{"id": "ok", "name": "Allow", "kind": "allow_once"}], "decision": "ok"})),
                act("e", 6, "file_change", "failed", "Edit a", json!({})),
            ],
        );
        c.turns = serde_json::from_value(json!([{"id": "t1", "state": "completed", "startedAt": "2026-12-07T10:00:00Z", "completedAt": "2026-12-07T10:01:05Z", "anchorSequence": 1}])).unwrap();
        let (events, total) = feed(&c);
        let rows: Vec<_> = events.iter().map(|e| (e.key.as_str(), e.label.as_str(), e.tone)).collect();
        assert_eq!(
            rows,
            [("turn-t1", "Turn finished in 1m 05s", FeedTone::Good), ("e", "Edit a", FeedTone::Bad), ("x", "Allow: Edit a", FeedTone::Good), ("c", "cargo test", FeedTone::Good)]
        );
        assert_eq!(total, 4);
        let many = talk("ready", (0..8).map(|i| act(&format!("c{i}"), i, "command", "completed", "ls", json!({}))).collect());
        let (events, total) = feed(&many);
        assert_eq!((events.len(), events[0].key.as_str(), total), (5, "c7", 8));
    }

    #[test]
    fn a_step_the_chat_does_not_show_has_nothing_to_jump_to() {
        let step = act("s", 1, "command", "completed", "ls", json!({"parentToolCallId": "call"}));
        let late = Activity { id: "late".into(), sequence: 2, turn_id: None, ..step.clone() };
        let (events, _) = feed(&talk("ready", vec![step, late]));
        assert_eq!(events.iter().map(|e| (e.key.as_str(), e.activity.as_deref())).collect::<Vec<_>>(), [("late", None), ("s", Some("s"))]);
    }

    #[test]
    fn the_newest_turn_reads_in_a_line() {
        let mut c = talk("busy", vec![act("c1", 4, "command", "running", "cargo build", json!({})), act("th", 5, "reasoning", "completed", "Thinking", json!({}))]);
        c.turns = serde_json::from_value(json!([{"id": "t0", "state": "completed", "anchorSequence": 1}, {"id": "t1", "state": "running", "startedAt": "1970-01-01T00:00:01Z", "anchorSequence": 3}])).unwrap();
        assert_eq!(latest_turn(&c).unwrap().line(6_000), "This turn: 5s, 1 tool call");
        c.turns.pop();
        assert_eq!(latest_turn(&c).unwrap().line(0), "Last turn finished, 0 tool calls");
    }

    #[test]
    fn token_counts_are_short() {
        assert_eq!([950, 1200, 12_400, 1_250_000].map(tokens), ["950", "1.2k", "12k", "1.3M"]);
        assert_eq!((context_percent(50, 200), context_percent(1, 0)), (Some(25), None));
    }
}
