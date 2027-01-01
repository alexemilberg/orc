//! The bot's chat as it is shown (`botRows` in `lib/bots.ts`): what was said, the tasks where they were started
//! (a routine's runs only once they have a result), and a line where a result came in or the bot changed its memory
//! or routines. Its own steps are left to the timeline's folded work; a list of changed files has no place here.

use super::model::{BotTask, epoch_ms};
use crate::chat::timeline::{self, What};
use crate::wire::{Activity, Conversation, Message, Turn};

/// An entry of the chat's timeline, as far as a bot's chat needs to know it.
#[derive(Clone, Debug)]
pub enum Entry<'a> {
    Message(&'a Message),
    Activity(&'a Activity),
    /// The note on how a turn ended that did not complete.
    TurnEnd(&'a Turn),
    /// A finished turn's steps, folded.
    Work(Vec<Entry<'a>>),
    /// Tool calls made back to back.
    Tools(Vec<Entry<'a>>),
    /// The files a turn changed.
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum About {
    Memory,
    Routines,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub text: &'static str,
    /// Where it is to be seen.
    pub about: About,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The timeline's entry at this place.
    Entry(usize),
    /// The task at this place.
    Task(usize),
    /// A task's result reached the bot; `task` is unqualified.
    Result { task: String, failed: bool },
    /// The bot changed something of its own that the user can look at.
    Note(Note),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    pub at: i64,
    pub kind: Kind,
}

/// The task a message brought the result of, and its state; None for one of the user's.
pub fn result_of(m: &Message) -> Option<(&str, &str)> {
    if m.role != "user" || m.origin != "task" {
        return None;
    }
    let tag = m.text.strip_prefix("<task_result task=\"").and_then(|t| Some(&t[..t.find('>')?]));
    let task = tag.and_then(|t| t.split('"').next()).unwrap_or_default();
    let state = tag.and_then(|t| t.rsplit_once(" status=\"")).and_then(|(_, s)| s.split('"').next()).unwrap_or("completed");
    Some((task, state))
}

/// orc's own tools, by the names Claude Code gives them: what the bot is doing with each, and what it did that is
/// worth a line in the chat.
fn own_tool(name: &str) -> Option<(&'static str, Option<Note>)> {
    let note = |text, about| Some(Note { text, about });
    Some(match name {
        "mcp__orc__start_task" => ("Starting a task", None),
        "mcp__orc__check_task" => ("Checking on its tasks", None),
        "mcp__orc__message_task" => ("Writing to a task", None),
        "mcp__orc__stop_task" => ("Stopping a task", None),
        "mcp__orc__remember" => ("Remembering", note("Remembered something", About::Memory)),
        "mcp__orc__forget" => ("Forgetting", note("Forgot something", About::Memory)),
        "mcp__orc__list_routines" => ("Looking at its routines", None),
        "mcp__orc__create_routine" => ("Setting up a routine", note("Set up a routine", About::Routines)),
        "mcp__orc__change_routine" => ("Changing a routine", note("Changed a routine", About::Routines)),
        "mcp__orc__delete_routine" => ("Deleting a routine", note("Deleted a routine", About::Routines)),
        _ => return None,
    })
}

/// A step that only used orc's own tools: cards and notes tell it already.
fn is_own(entry: &Entry) -> bool {
    match entry {
        Entry::Activity(a) => a.activity_kind != "approval" && own_tool(&a.summary).is_some(),
        Entry::Work(items) | Entry::Tools(items) => !items.is_empty() && items.iter().all(is_own),
        _ => false,
    }
}

/// What a step changed of the bot's own, each kind of change once.
fn notes_of(entry: &Entry, notes: &mut Vec<Note>) {
    match entry {
        Entry::Work(items) | Entry::Tools(items) => items.iter().for_each(|e| notes_of(e, notes)),
        Entry::Activity(a) if a.status == "completed" => {
            if let Some((_, Some(note))) = own_tool(&a.summary)
                && !notes.contains(&note)
            {
                notes.push(note);
            }
        }
        _ => {}
    }
}

fn time_of(entry: &Entry) -> Option<i64> {
    Some(epoch_ms(match entry {
        Entry::Message(m) => &m.created_at,
        Entry::Activity(a) => &a.created_at,
        Entry::TurnEnd(t) => t.completed_at.as_ref().unwrap_or(&t.requested_at),
        Entry::Work(items) | Entry::Tools(items) => return items.first().and_then(time_of),
        Entry::Files => return None,
    }))
}

pub fn rows(entries: &[(String, Entry)], tasks: &[BotTask]) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    let mut waiting: Vec<(i64, usize)> = tasks.iter().enumerate().filter(|(_, t)| t.routine_id.is_none()).map(|(i, t)| (epoch_ms(&t.created_at), i)).collect();
    waiting.sort_unstable();
    let mut waiting = waiting.into_iter().peekable();
    let mut place_tasks = |rows: &mut Vec<Row>, before: i64| {
        while let Some((at, i)) = waiting.next_if(|(at, _)| *at < before) {
            rows.push(Row { key: tasks[i].id.clone(), at, kind: Kind::Task(i) });
        }
    };
    let mut at = 0;
    for (i, (key, entry)) in entries.iter().enumerate() {
        let mut notes = vec![];
        notes_of(entry, &mut notes);
        let own = is_own(entry);
        if matches!(entry, Entry::Files) || (own && notes.is_empty()) {
            continue;
        }
        // A message that waited for its turn is older than what is above it.
        at = at.max(time_of(entry).unwrap_or(at));
        place_tasks(&mut rows, at);
        if !own {
            let result = if let Entry::Message(m) = entry { result_of(m) } else { None };
            let kind = result.map_or(Kind::Entry(i), |(task, state)| Kind::Result { task: task.to_owned(), failed: state == "failed" });
            rows.push(Row { key: key.clone(), at, kind });
        }
        for note in notes {
            // Said twice in a row, it is one line.
            if rows.last().is_none_or(|r| r.kind != Kind::Note(note)) {
                rows.push(Row { key: format!("{key}-{}", note.text), at, kind: Kind::Note(note) });
            }
        }
    }
    place_tasks(&mut rows, i64::MAX);
    rows
}

/// Whether a row starts a new run: the first one, or an hour after the last.
pub fn starts_run(rows: &[Row], i: usize) -> bool {
    i == 0 || rows[i].at - rows[i - 1].at >= 3_600_000
}

/// What a bot does right now, from its latest step.
pub fn step(turn: &str, activities: &[Activity]) -> String {
    let mut steps = activities.iter().rev().filter(|a| a.turn_id.as_deref() == Some(turn));
    match steps.find(|a| matches!(a.status.as_str(), "running" | "pending")) {
        Some(a) if a.activity_kind != "reasoning" && !a.summary.is_empty() => own_tool(&a.summary).map_or_else(|| a.summary.clone(), |(doing, _)| doing.into()),
        _ => "Thinking".into(),
    }
}

/// An entry of the chat feature's timeline, as this module knows them.
pub fn entry_of<'a>(c: &'a Conversation, e: &timeline::Entry) -> Entry<'a> {
    let item = |i: &timeline::Item| match i.what {
        What::Message(i) => Entry::Message(&c.messages[i]),
        What::Activity(i) => Entry::Activity(&c.activities[i]),
        What::TurnEnd(i) => Entry::TurnEnd(&c.turns[i]),
    };
    match e {
        timeline::Entry::Item(i) => item(i),
        timeline::Entry::Tools { items, .. } => Entry::Tools(items.iter().map(item).collect()),
        timeline::Entry::Work { items, .. } => Entry::Work(items.iter().map(item).collect()),
        timeline::Entry::Files { .. } => Entry::Files,
    }
}
