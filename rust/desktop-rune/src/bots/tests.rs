use std::collections::BTreeMap;

use serde_json::json;

use super::model::*;
use super::rows::{Entry, Kind, result_of, rows, starts_run, step};
use crate::wire::{Activity, Message};

const HOUR: i64 = 3_600_000;

fn time(minute: i64) -> String {
    format!("2026-12-25T{:02}:{:02}:00.000Z", 12 + minute / 60, minute % 60)
}

fn bot(id: &str) -> Bot {
    let mut b = Bot { id: id.into(), name: id.into(), color: "blue".into(), shape: "circle".into(), created_at: time(0), ..Bot::default() };
    b.session.status = "idle".into();
    b
}

fn said(minute: i64, role: &str, text: &str) -> Option<Said> {
    Some(Said { role: role.into(), text: text.into(), created_at: time(minute) })
}

fn message(id: &str, minute: i64, role: &str, origin: &str, text: &str) -> Message {
    serde_json::from_value(json!({ "kind": "message", "id": id, "sequence": minute, "revision": 1, "role": role, "origin": origin, "text": text, "streaming": false, "createdAt": time(minute) })).unwrap()
}

fn activity(summary: &str, status: &str, kind: &str) -> Activity {
    serde_json::from_value(json!({ "id": summary, "turnId": "t", "activityKind": kind, "status": status, "summary": summary, "createdAt": time(1) })).unwrap()
}

fn task(id: &str, minute: i64) -> BotTask {
    BotTask { id: id.into(), title: id.into(), state: "running".into(), created_at: time(minute), ..BotTask::default() }
}

fn chat(messages: &[Message]) -> Vec<(String, Entry<'_>)> {
    messages.iter().map(|m| (m.id.clone(), Entry::Message(m))).collect()
}

fn keys(entries: &[(String, Entry)], tasks: &[BotTask]) -> Vec<String> {
    rows(entries, tasks).into_iter().map(|r| r.key).collect()
}

#[test]
fn list_is_sorted_and_searched() {
    let old = Bot { last_message: said(1, "assistant", "hi"), ..bot("old") };
    let top = Bot { pinned: true, role: "Monitoring".into(), ..bot("top") };
    let late = Bot { last_message: said(5, "assistant", "hi"), ..bot("late") };
    let new = Bot { created_at: time(3), ..bot("new") };
    let bots = [old, top, late, new];
    let names = |query: &str| sections(&bots, query).into_iter().map(|(title, b)| (title, b.iter().map(|b| b.id.clone()).collect::<Vec<_>>().join(" "))).collect::<Vec<_>>();
    assert_eq!(names(""), [("Pinned", "top".to_owned()), ("Bots", "late new old".to_owned())]);
    assert_eq!(names(" monitor "), [("Pinned", "top".to_owned())]);
    assert!(names("nothing like it").is_empty());

    let pick = |bots, selected| shown(bots, &selected).map(|b| b.id.clone());
    assert_eq!(pick(&bots, Selected::First).as_deref(), Some("top"));
    assert_eq!(pick(&bots, Selected::Bot("late".into())).as_deref(), Some("late"));
    assert_eq!(pick(&bots, Selected::New), None);
    assert_eq!(pick(&bots, Selected::Bot("removed".into())), None);
    assert_eq!(pick(&[], Selected::First), None);
}

#[test]
fn preview_is_plain_text_or_what_the_bot_does() {
    let mut b = Bot { last_message: said(1, "assistant", "Found **one**:\n\n- `atlas`: [full](https://x.y)\n- rest: fine"), ..bot("a") };
    assert_eq!(b.preview(), "Found one: atlas: full rest: fine");
    b.last_message = said(1, "user", "go");
    assert_eq!(b.preview(), "You: go");
    b.session.status = "working".into();
    assert_eq!(b.preview(), "Working…");
    b.waiting_tasks = 1;
    assert_eq!(b.preview(), "Needs your OK");
    assert_eq!(bot("a").preview(), "No messages yet");
}

#[test]
fn unknown_look_is_plain() {
    let look = |color: &str, shape: &str| Bot { color: color.into(), shape: shape.into(), ..bot("a") }.look();
    assert_eq!(look("plaid", "blob"), Look { color: "gray", shape: "circle" });
    assert_eq!(look("teal", "drop"), Look { color: "teal", shape: "drop" });
}

#[test]
fn bot_sessions_are_told_from_chats() {
    assert!(is_bot_session("", "local:bot-3"));
    assert!(!is_bot_session("", "local:chat-3"));
    assert!(!is_bot_session("local:bot", "local:bot-3"));
}

const RESULT: &str = "<task_result task=\"task-2\" title=\"Look\" status=\"completed\">\nFound it.\n</task_result>";

#[test]
fn tasks_and_results_take_their_places() {
    let said = [message("ask", 1, "user", "human", ""), message("started", 4, "assistant", "provider", ""), message("result", 9, "user", "task", RESULT), message("told", 10, "assistant", "provider", "")];
    let rows = rows(&chat(&said), &[task("later", 30), task("task-2", 3)]);
    assert_eq!(rows.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["ask", "task-2", "started", "result", "told", "later"]);
    assert_eq!(rows[1].kind, Kind::Task(1));
    assert_eq!(rows[3].kind, Kind::Result { task: "task-2".into(), failed: false });
    assert_eq!(result_of(&message("m", 1, "user", "human", RESULT)), None);
}

#[test]
fn time_never_runs_backwards() {
    let said = [message("answer", 8, "assistant", "provider", ""), message("sent-earlier", 6, "user", "human", ""), message("next", 9, "assistant", "provider", "")];
    let rows = rows(&chat(&said), &[task("t", 7)]);
    assert_eq!(rows.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["t", "answer", "sent-earlier", "next"]);
    assert_eq!(rows[2].at, epoch_ms(&time(8)));
}

#[test]
fn a_routines_run_shows_only_by_its_result() {
    let run = BotTask { routine_id: Some("r".into()), ..task("run", 1) };
    assert_eq!(keys(&chat(&[message("m", 2, "assistant", "provider", "")]), &[run]), ["m"]);
}

#[test]
fn own_steps_are_left_out_or_said_once() {
    let [start, search, keep, set, failed] = [
        activity("mcp__orc__start_task", "completed", "mcp_tool"),
        activity("Search the web", "completed", "mcp_tool"),
        activity("mcp__orc__remember", "completed", "mcp_tool"),
        activity("mcp__orc__create_routine", "completed", "mcp_tool"),
        activity("mcp__orc__create_routine", "failed", "mcp_tool"),
    ];
    let one = |a| Entry::Activity(a);
    let only = vec![("a".to_owned(), one(&start)), ("only-tasks".to_owned(), Entry::Work(vec![one(&start)])), ("mixed".to_owned(), Entry::Work(vec![one(&start), one(&search)]))];
    assert_eq!(keys(&only, &[]), ["mixed"]);

    let own = vec![
        ("own".to_owned(), Entry::Work(vec![one(&keep), one(&keep)])),
        ("keep".to_owned(), one(&keep)),
        ("no".to_owned(), one(&failed)),
        ("mixed".to_owned(), Entry::Work(vec![one(&search), one(&set)])),
    ];
    let shown: Vec<String> = rows(&own, &[]).into_iter().map(|r| if let Kind::Note(n) = r.kind { n.text.into() } else { r.key }).collect();
    assert_eq!(shown, ["Remembered something", "mixed", "Set up a routine"]);
}

#[test]
fn runs_start_first_and_after_an_hour() {
    let said = [0, 10, 70, 129].map(|m| message(&m.to_string(), m, "assistant", "provider", ""));
    let rows = rows(&chat(&said), &[]);
    assert_eq!((0..4).map(|i| starts_run(&rows, i)).collect::<Vec<_>>(), [true, false, true, false]);
}

#[test]
fn tools_and_steps_are_put_in_words() {
    assert_eq!(tool_label("mcp__github__create_issue"), "GitHub: create issue");
    assert_eq!(tool_label("mcp__notes__add"), "Notes: add");
    assert_eq!(tool_label("WebFetch(domain:svt.se)"), "Web pages: svt.se");
    assert_eq!(tool_label("Bash"), "Bash");

    let now = |summary: &str| step("t", &[activity(summary, "running", "mcp_tool")]);
    assert_eq!(step("t", &[]), "Thinking");
    assert_eq!(now("Search the web"), "Search the web");
    assert_eq!(now("mcp__orc__start_task"), "Starting a task");
    assert_eq!(now("mcp__orc__remember"), "Remembering");
    assert_eq!(step("t", &[activity("Search the web", "completed", "mcp_tool"), activity("Thinking", "running", "reasoning")]), "Thinking");
}

#[test]
fn row_times_go_from_yesterday_to_the_date() {
    // Noon here, whatever the time zone is.
    let day = epoch_ms("2026-12-25T00:00:00Z");
    let noon = day + 12 * HOUR - i64::from(rune::LocalTime::at(day).offset) * 1000;
    let clock = Clock { now: noon, twelve: false, month_first: false };
    assert_eq!(clock.row(noon - 13 * HOUR), "Yesterday");
    assert_eq!(clock.row(noon - 83 * HOUR), "Tue");
    assert_eq!(clock.row(noon - 24 * 24 * HOUR), "1 Dec");
    assert_eq!(Clock { month_first: true, ..clock }.row(noon - 24 * 24 * HOUR), "Dec 1");
    assert_eq!(clock.stamp(noon), "Today 12:00");
    assert_eq!(Clock { twelve: true, ..clock }.row(noon), "12:00 PM");
}

#[test]
fn task_time_is_in_words() {
    let done = |minute| BotTask { finished_at: Some(time(minute)), ..task("t", 0) };
    assert_eq!(done(0).time(0), "less than a minute");
    assert_eq!(task("t", 0).time(epoch_ms(&time(12))), "12 min");
    assert_eq!(done(80).time(0), "1 h 20 min");
    assert_eq!(done(120).time(0), "2 h");
}

#[test]
fn a_list_reads_what_it_knows() {
    let plugins: Vec<Plugin> = list(json!({ "plugins": [{ "id": "github", "added": true, "settings": { "a": "b" }, "later": 1 }] }), "plugins").unwrap();
    assert_eq!(plugins[0].settings, Some(BTreeMap::from([("a".to_owned(), "b".to_owned())])));
}
