use serde_json::{Value, json};

use super::*;

/// A chat, the desktop and a clock.
struct World {
    rules: Notifier,
    now: u64,
    due: Vec<(u64, String, Ticket)>,
    focused: bool,
    settings: Notifications,
    session: Value,
    turns: Value,
    messages: Value,
    activities: Value,
    /// How many of the next reads the daemon does not answer.
    silent: usize,
    reads: usize,
    shown: Vec<Notice>,
    dismissed: Vec<String>,
}

fn at(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(1_767_261_600_000 + ms).unwrap().to_string()
}

fn world() -> World {
    World {
        rules: Notifier::default(),
        now: 0,
        due: vec![],
        focused: false,
        settings: Notifications { needs_input: true, finished: true, sound: true },
        session: json!({ "displayName": "Fix login" }),
        turns: json!([]),
        messages: json!([]),
        activities: json!([]),
        silent: 0,
        reads: 0,
        shown: vec![],
        dismissed: vec![],
    }
}

impl World {
    fn act(&mut self, acts: Vec<Act>) {
        for a in acts {
            match a {
                Act::Show(n) => self.shown.push(n),
                Act::Dismiss(id) => self.dismissed.push(id),
                Act::LookIn { ms, chat, ticket } => self.due.push((self.now + ms, chat, ticket)),
            }
        }
    }

    fn send_to(&mut self, project: &str, id: &str, kind: &str, payload: Value, ms: i64) {
        let project_id = if project.is_empty() { String::new() } else { qualify("local", project) };
        let event = ChangeEvent { daemon_id: "local".into(), project_id, session_id: Some(qualify("local", id)), kind: kind.into(), payload, created_at: at(ms), ..Default::default() };
        let acts = self.rules.event(&event);
        self.act(acts);
    }

    fn send(&mut self, activity: &str, ms: i64) {
        self.send_to("orc", "orc-1", "session_updated", json!({ "activity": activity, "isTerminated": false }), ms);
    }

    fn read(&self) -> Read {
        let read = |v: Value| serde_json::from_value(v).unwrap();
        let conversation = json!({ "turns": self.turns, "messages": self.messages, "activities": self.activities });
        Some((serde_json::from_value(self.session.clone()).unwrap(), read(conversation)))
    }

    fn pass(&mut self, ms: u64) {
        let until = self.now + ms;
        while let Some(i) = (0..self.due.len()).filter(|i| self.due[*i].0 <= until).min_by_key(|i| self.due[*i].0) {
            let (when, chat, ticket) = self.due.remove(i);
            self.now = when;
            if !self.rules.wants(&chat, ticket, self.settings, self.focused) {
                continue;
            }
            self.reads += 1;
            let read = if self.silent > 0 { None } else { self.read() };
            self.silent = self.silent.saturating_sub(1);
            let acts = self.rules.found(&chat, ticket, &read, self.settings, self.focused);
            self.act(acts);
        }
        self.now = until;
    }

    fn settle(&mut self) {
        self.pass(2000);
    }

    fn bodies(&self) -> Vec<&str> {
        self.shown.iter().map(|n| n.body.as_str()).collect()
    }
}

fn turn(state: &str, ms: i64) -> Value {
    json!({ "id": "t1", "state": state, "completedAt": at(ms) })
}

fn approval(id: &str, summary: &str) -> Value {
    json!({ "id": id, "activityKind": "approval", "status": "pending", "summary": summary })
}

fn reply(text: &str) -> Value {
    json!([{ "role": "user", "turnId": "t1", "text": "go" }, { "role": "assistant", "turnId": "t1", "text": text }])
}

#[test]
fn tells_that_a_turn_finished_with_the_reply() {
    let mut w = world();
    w.send("active", 0);
    w.turns = json!([turn("completed", 5000)]);
    w.messages = reply("**Done.**\n\nAll tests pass.");
    w.send("idle", 5000);
    // Its title arrives before the look.
    w.send("idle", 5100);
    w.settle();
    let open = ("local:orc".to_owned(), "local:orc-1".to_owned());
    assert_eq!(w.shown, [Notice { chat: "local:orc-1".into(), open, title: "Fix login".into(), body: "Finished: Done. All tests pass.".into(), silent: false }]);
}

#[test]
fn gives_a_bots_reply_as_it_is_and_leaves_its_tasks_to_it() {
    for (kind, bodies) in [("bot", vec!["Take the second one."]), ("bot_task", vec![])] {
        let mut w = world();
        w.session = json!({ "displayName": "Scout", "workspace": { "kind": kind } });
        w.send("active", 0);
        w.turns = json!([turn("completed", 5000)]);
        w.messages = reply("Take the second one.");
        w.send("idle", 5000);
        w.settle();
        assert_eq!(w.bodies(), bodies);
    }
}

#[test]
fn what_a_bots_task_asks_opens_the_bot() {
    let mut w = world();
    w.session = json!({ "displayName": "Compare prices", "workspace": { "kind": "bot_task", "botId": "bot-1" } });
    w.activities = json!([approval("a", "Create an issue")]);
    w.send_to("", "task-2", "session_updated", json!({ "activity": "waiting_input" }), 0);
    w.settle();
    assert_eq!((w.shown[0].chat.as_str(), &w.shown[0].open), ("local:task-2", &(String::new(), "local:bot-1".to_owned())));
    assert_eq!(w.bodies(), ["Needs your approval: Create an issue"]);
}

#[test]
fn tells_why_work_failed() {
    let failed = |state: &str, extra: Value| {
        let mut w = world();
        w.send_to("orc", "orc-1", "session_created", json!({}), 0);
        let mut t = turn(state, 100);
        t.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        w.turns = json!([t]);
        w.send("exited", 100);
        w.settle();
        w.shown.into_iter().map(|n| n.body).collect::<Vec<_>>()
    };
    assert_eq!(failed("failed", json!({ "errorMessage": "Could not create the worktree." })), ["Failed: Could not create the worktree."]);
    assert_eq!(failed("failed", json!({})), ["Failed: The agent stopped."]);
    assert_eq!(failed("interrupted", json!({ "failureCode": "DAEMON_RESTARTED", "errorMessage": "The daemon stopped." })), ["Failed: The daemon stopped."]);
    assert!(failed("interrupted", json!({})).is_empty());
}

#[test]
fn waits_for_the_last_queued_turn() {
    let mut w = world();
    w.send("active", 0);
    w.turns = json!([turn("completed", 100)]);
    w.send("idle", 100);
    w.send("active", 101);
    w.settle();
    assert!(w.shown.is_empty());
    w.turns = json!([turn("completed", 100), turn("completed", 9000)]);
    w.send("idle", 9000);
    w.settle();
    assert_eq!(w.shown.len(), 1);
}

#[test]
fn an_agent_that_only_starts_finished_nothing() {
    let mut w = world();
    w.turns = json!([turn("completed", -60_000)]);
    w.send("starting", 0);
    w.send("idle", 500);
    w.settle();
    assert!(w.shown.is_empty());
}

#[test]
fn tells_about_each_approval_once_and_takes_it_back() {
    let mut w = world();
    w.send("active", 0);
    w.activities = json!([approval("a1", "npm install")]);
    for ms in [100, 200] {
        w.send("waiting_input", ms);
        w.settle();
    }
    assert_eq!(w.bodies(), ["Needs your approval: npm install"]);
    w.activities = json!([approval("a1", "npm install"), approval("a2", "git push")]);
    w.send("waiting_input", 300);
    w.settle();
    assert_eq!(w.bodies()[1], "Needs your approval: git push");
    // The one shown is answered: the other is still open, and quietly takes its place.
    w.activities = json!([approval("a1", "npm install")]);
    w.send("waiting_input", 400);
    w.settle();
    assert_eq!((w.bodies()[2], w.shown[2].silent), ("Needs your approval: npm install", true));
    // Seen by the user: later changes do not bring it back.
    let seen = w.rules.seen("local:orc-1");
    assert_eq!(seen, Act::Dismiss("local:orc-1".into()));
    w.send("waiting_input", 500);
    w.settle();
    assert_eq!(w.shown.len(), 3);
    w.dismissed.clear();
    w.send("active", 600);
    assert_eq!(w.dismissed, ["local:orc-1"]);
}

#[test]
fn shows_the_question_asked() {
    let mut w = world();
    let mut ask = approval("a1", "AskUserQuestion");
    ask["detail"] = json!({ "questions": [{ "question": "Which database?", "options": [] }] });
    w.activities = json!([ask]);
    w.send("waiting_input", 0);
    w.settle();
    assert_eq!(w.bodies(), ["Asks: Which database?"]);
}

#[test]
fn stays_quiet_while_focused_also_later_about_the_same_approval() {
    let mut w = world();
    w.focused = true;
    w.activities = json!([approval("a1", "npm install")]);
    w.send("waiting_input", 0);
    w.settle();
    w.focused = false;
    w.send("waiting_input", 100);
    w.settle();
    w.focused = true;
    w.turns = json!([turn("completed", 200)]);
    w.send("idle", 200);
    w.settle();
    assert!(w.shown.is_empty());
}

#[test]
fn follows_the_settings() {
    let mut w = world();
    w.settings = Notifications { needs_input: false, finished: false, sound: true };
    w.activities = json!([approval("a1", "npm install")]);
    w.send("waiting_input", 0);
    w.settle();
    w.turns = json!([turn("completed", 200)]);
    w.send("idle", 200);
    w.settle();
    assert!(w.shown.is_empty());
}

#[test]
fn says_nothing_about_a_chat_ended_or_on_a_removed_daemon() {
    let mut w = world();
    w.turns = json!([turn("completed", 100)]);
    w.send("active", 0);
    w.send_to("orc", "orc-1", "session_updated", json!({ "activity": "exited", "isTerminated": true }), 100);
    w.settle();
    w.session["endsAt"] = json!(at(0));
    w.send("active", 0);
    w.send("idle", 100);
    w.settle();
    w.session = json!({});
    w.send("active", 0);
    w.send("idle", 100);
    let acts = w.rules.remove_daemon("local");
    w.act(acts);
    w.settle();
    assert!(w.shown.is_empty());
}

#[test]
fn drops_a_look_overtaken_while_it_reads() {
    let mut w = world();
    w.send("active", 0);
    w.turns = json!([turn("completed", 100)]);
    w.send("idle", 100);
    let (_, chat, ticket) = w.due.pop().unwrap();
    assert!(w.rules.wants(&chat, ticket, w.settings, false));
    w.send("active", 1100);
    let read = w.read();
    assert!(w.rules.found(&chat, ticket, &read, w.settings, false).is_empty());
}

#[test]
fn tells_while_other_output_keeps_coming_without_reading_each_time() {
    let mut w = world();
    w.activities = json!([approval("a1", "npm install")]);
    for ms in (0..3000).step_by(100) {
        w.send("waiting_input", ms);
        w.pass(100);
    }
    assert_eq!(w.shown.len(), 1);
    assert!(w.reads <= 4, "{} reads", w.reads);
}

#[test]
fn reads_again_when_the_daemon_did_not_answer_and_gives_up_in_the_end() {
    let mut w = world();
    w.activities = json!([approval("a1", "npm install")]);
    w.silent = 1;
    w.send("waiting_input", 0);
    w.settle();
    assert_eq!(w.shown.len(), 1);
    w.send("active", 3000);
    w.silent = usize::MAX;
    w.send("idle", 4000);
    w.pass(600_000);
    assert_eq!((w.reads, w.due.len(), w.shown.len()), (2 + 1 + RETRY.len(), 0, 1));
}

#[test]
fn names_a_plain_chat_without_a_title() {
    let mut w = world();
    w.session = json!({ "displayName": " " });
    let payload = |activity: &str| json!({ "activity": activity });
    w.send_to("", "orc-1", "session_updated", payload("active"), 0);
    w.turns = json!([turn("completed", 100)]);
    w.send_to("", "orc-1", "session_updated", payload("idle"), 100);
    w.settle();
    assert_eq!((w.shown[0].title.as_str(), w.shown[0].body.as_str(), w.shown[0].open.0.as_str()), ("Chat", "Finished", ""));
}

#[test]
fn text_becomes_one_short_line() {
    assert_eq!(one_line(" a\n\tb __c__ "), "a b __c__");
    assert_eq!(one_line("rm -rf src/__pycache__ src/**/*.pyc"), "rm -rf src/__pycache__ src/**/*.pyc");
    assert_eq!(one_line(&"é".repeat(500)).chars().count(), 180);
    assert_eq!(plain_text("# Title\n\n- see [the docs](https://x.y) and `snake_case`"), "Title see the docs and snake_case");
    assert_eq!(plain_text("![a](b) list[0] [x] (y)"), "a list[0] [x] (y)");
}
