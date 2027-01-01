//! A conversation as the rows of a transcript (`lib/timeline.ts`).

use std::collections::{HashMap, HashSet};

use super::sub_agents::is_late_step;
use crate::wire::{Activity, Conversation, Message, Turn};

/// One row's subject, as an index into its conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Message(usize),
    Activity(usize),
    /// The note after a turn that did not complete.
    TurnEnd(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    at: f64,
    pub what: What,
}

/// One file a turn changed. Counts and status are absent when the agent reported only where it edited.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnFile {
    /// As the agent reported it: usually absolute.
    pub path: String,
    pub status: Option<String>,
    pub additions: Option<i64>,
    pub deletions: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item(Item),
    /// Tool calls made one straight after another, shown as one row that opens to list them.
    Tools { key: String, items: Vec<Item> },
    /// A turn's tools, reasoning and the notes between them, held behind one disclosure.
    Work { key: String, items: Vec<Item> },
    Files { key: String, turn: usize, files: Vec<TurnFile> },
}

impl Entry {
    pub fn key(&self) -> &str {
        match self {
            Self::Item(i) => &i.key,
            Self::Tools { key, .. } | Self::Work { key, .. } | Self::Files { key, .. } => key,
        }
    }

    /// The rows inside, for an entry that opens.
    pub fn items(&self) -> &[Item] {
        match self {
            Self::Item(i) => std::slice::from_ref(i),
            Self::Tools { items, .. } | Self::Work { items, .. } => items,
            Self::Files { .. } => &[],
        }
    }
}

fn is_user(m: &Message) -> bool {
    m.role == "user"
}

fn message<'a>(c: &'a Conversation, item: &Item) -> Option<&'a Message> {
    match item.what {
        What::Message(i) => c.messages.get(i),
        _ => None,
    }
}

fn activity<'a>(c: &'a Conversation, item: &Item) -> Option<&'a Activity> {
    match item.what {
        What::Activity(i) => c.activities.get(i),
        _ => None,
    }
}

fn turn_of<'a>(c: &'a Conversation, item: &Item) -> Option<&'a str> {
    match item.what {
        What::Message(i) => c.messages[i].turn_id.as_deref(),
        What::Activity(i) => c.activities[i].turn_id.as_deref(),
        What::TurnEnd(i) => Some(&c.turns[i].id),
    }
}

/// Messages and activities in sequence order, plus a note right after the last item of each turn
/// that did not complete.
///
/// A message sent while another turn runs is recorded at once, in the middle of that turn's output,
/// but the agent reads it only when its own turn starts. So it sits right before its turn's first
/// reply, a started turn with no reply yet keeps it at the bottom, and one still waiting is left out
/// (see `queued_messages`). So is what a sub-agent did after the turn that started it.
pub fn build(c: &Conversation) -> Vec<Item> {
    let states: HashMap<&str, &str> = c.turns.iter().map(|t| (t.id.as_str(), t.state.as_str())).collect();
    let state = |id: &str| states.get(id).copied().unwrap_or_default();
    let mut items: Vec<Item> = Vec::with_capacity(c.messages.len() + c.activities.len());
    for (i, m) in c.messages.iter().enumerate() {
        if !(is_user(m) && m.turn_id.as_deref().is_some_and(|t| state(t) == "queued")) {
            items.push(Item { key: m.id.clone(), at: m.sequence as f64, what: What::Message(i) });
        }
    }
    let steps = c.activities.iter().enumerate().filter(|(_, a)| !is_late_step(a));
    items.extend(steps.map(|(i, a)| Item { key: a.id.clone(), at: a.sequence as f64, what: What::Activity(i) }));

    let prompt = |item: &Item| message(c, item).is_some_and(is_user);
    let mut first_reply: HashMap<&str, f64> = HashMap::new();
    for item in items.iter().filter(|i| !prompt(i)) {
        if let Some(id) = turn_of(c, item) {
            let at = first_reply.entry(id).or_insert(f64::INFINITY);
            *at = at.min(item.at);
        }
    }
    let mut end = items.iter().fold(0.0_f64, |max, i| max.max(i.at));
    let mut prompts: Vec<usize> = (0..items.len()).filter(|&i| prompt(&items[i])).collect();
    prompts.sort_by(|&a, &b| items[a].at.total_cmp(&items[b].at));
    for i in prompts {
        let Some(id) = turn_of(c, &items[i]) else { continue };
        if let Some(reply) = first_reply.get(id) {
            // After the previous turn's end note (its last item + 0.5).
            items[i].at = reply - 0.25;
        } else if state(id) == "running" {
            end += 1.0;
            items[i].at = end;
        }
    }

    let mut last: HashMap<&str, f64> = HashMap::new();
    for item in &items {
        if let Some(id) = turn_of(c, item) {
            let at = last.entry(id).or_insert(item.at);
            *at = at.max(item.at);
        }
    }
    for (i, t) in c.turns.iter().enumerate() {
        if matches!(t.state.as_str(), "failed" | "interrupted" | "cancelled") {
            let anchor = t.anchor_sequence as f64;
            let at = last.get(t.id.as_str()).map_or(anchor, |l| l.max(anchor));
            items.push(Item { key: format!("end-{}", t.id), at: at + 0.5, what: What::TurnEnd(i) });
        }
    }
    items.sort_by(|a, b| a.at.total_cmp(&b.at));
    items
}

/// Messages the agent has not read yet, in the order they will run.
pub fn queued_messages(c: &Conversation) -> Vec<&Message> {
    let waiting: HashSet<&str> = c.turns.iter().filter(|t| t.state == "queued").map(|t| t.id.as_str()).collect();
    let mut out: Vec<&Message> =
        c.messages.iter().filter(|m| is_user(m) && m.turn_id.as_deref().is_some_and(|t| waiting.contains(t))).collect();
    out.sort_by_key(|m| m.sequence);
    out
}

/// A tool call: not reasoning, a plan, a decision or a system note.
pub fn is_tool_call(a: &Activity) -> bool {
    !matches!(a.activity_kind.as_str(), "reasoning" | "plan" | "approval" | "system")
}

/// Puts each run of two or more tool calls into one group. A single call, reasoning, notes and
/// decisions stay rows of their own.
pub fn group_tool_calls(c: &Conversation, items: Vec<Item>) -> Vec<Entry> {
    fn flush(run: &mut Vec<Item>, out: &mut Vec<Entry>) {
        match run.len() {
            0 => {}
            1 => out.extend(run.pop().map(Entry::Item)),
            _ => out.push(Entry::Tools { key: format!("tools:{}", run[0].key), items: std::mem::take(run) }),
        }
    }
    let (mut out, mut run) = (Vec::new(), Vec::new());
    for item in items {
        if activity(c, &item).is_some_and(is_tool_call) {
            run.push(item);
        } else {
            flush(&mut run, &mut out);
            out.push(Entry::Item(item));
        }
    }
    flush(&mut run, &mut out);
    out
}

/// The files an edit touched: the tool call's locations, or, for an agent that gives none, the path
/// in its title ("Edit src/lib.rs").
pub fn edited_paths(a: &Activity) -> Vec<String> {
    if let Some(locations) = a.detail.as_ref().and_then(|d| d.locations.as_ref()).filter(|l| !l.is_empty()) {
        return locations.iter().filter(|l| !l.is_empty()).cloned().collect();
    }
    let mut words = a.summary.trim().splitn(2, char::is_whitespace);
    let verb = words.next().unwrap_or_default().to_ascii_lowercase();
    if !matches!(verb.as_str(), "edit" | "write" | "create" | "delete" | "move" | "update") {
        return Vec::new();
    }
    let rest = words.next().unwrap_or_default().trim_start();
    let rest = rest.strip_prefix('`').unwrap_or(rest);
    let path = rest.split(|c: char| c == '`' || c.is_whitespace()).next().unwrap_or_default();
    if path.is_empty() { Vec::new() } else { vec![path.to_owned()] }
}

/// The files a turn changed: the daemon's turn diff, or, for a turn without one, the paths its edit
/// tools named. Failed and cancelled edits changed nothing.
fn turn_files(turn: &Turn, activities: &[&Activity]) -> Vec<TurnFile> {
    if let Some(diff) = turn.diff.as_ref().filter(|d| !d.files.is_empty()) {
        return diff
            .files
            .iter()
            .map(|f| TurnFile { path: f.path.clone(), status: Some(f.status.clone()), additions: Some(f.additions), deletions: Some(f.deletions) })
            .collect();
    }
    let mut out: Vec<TurnFile> = Vec::new();
    for a in activities.iter().filter(|a| a.activity_kind == "file_change" && !matches!(a.status.as_str(), "failed" | "cancelled")) {
        for path in edited_paths(a) {
            if !out.iter().any(|f| f.path == path) {
                out.push(TurnFile { path, ..Default::default() });
            }
        }
    }
    out
}

/// Folds a finished turn's working rows into one block, placed where that work happened, and leaves
/// the answer after it. A turn that is still producing its answer keeps every row in the list. A
/// finished turn that changed files ends with their list.
pub fn present(c: &Conversation, items: Vec<Item>) -> Vec<Entry> {
    // A turn's list goes after its last row, and covers all of its edits.
    let mut last_index: HashMap<String, usize> = HashMap::new();
    let mut activities: HashMap<String, Vec<&Activity>> = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        let Some(id) = turn_of(c, item) else { continue };
        last_index.insert(id.to_owned(), i);
        if let Some(a) = activity(c, item) {
            activities.entry(id.to_owned()).or_default().push(a);
        }
    }
    let turns: HashMap<&str, usize> = c.turns.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
    let mut out = Vec::new();
    let mut index = 0;
    let mut items = items.into_iter().peekable();
    while let Some(first) = items.next() {
        let id = turn_of(c, &first).map(str::to_owned);
        let mut slice = vec![first];
        while let Some(next) = items.next_if(|i| turn_of(c, i) == id.as_deref()) {
            slice.push(next);
        }
        index += slice.len();
        let Some(id) = id else {
            out.extend(slice.into_iter().map(Entry::Item));
            continue;
        };
        let turn = turns.get(id.as_str()).copied();
        let settled = turn.is_some_and(|t| !matches!(c.turns[t].state.as_str(), "running" | "queued"));
        // Until the answer is in, the work stays in the list, its runs of tool calls grouped.
        let mut folded = if settled || trailing_answer_finished(c, &slice) { fold_work(c, slice) } else { group_tool_calls(c, slice) };
        if let Some(t) = turn.filter(|_| settled && last_index[&id] == index - 1) {
            let files = turn_files(&c.turns[t], activities.get(&id).map_or(&[], Vec::as_slice));
            if !files.is_empty() {
                // Before the note on how a turn that did not complete ended, so that note stays last.
                let note = matches!(folded.last(), Some(Entry::Item(Item { what: What::TurnEnd(_), .. })));
                folded.insert(folded.len() - usize::from(note), Entry::Files { key: format!("files:{id}"), turn: t, files });
            }
        }
        out.append(&mut folded);
    }
    out
}

/// What the folded block says about itself: thinking, tool calls, or that it worked.
pub fn work_label(c: &Conversation, items: &[Item]) -> String {
    let kinds: Vec<&Activity> = items.iter().filter_map(|i| activity(c, i)).collect();
    let tools = kinds.iter().filter(|a| is_tool_call(a)).count();
    let mut parts = Vec::new();
    if kinds.iter().any(|a| a.activity_kind == "reasoning") {
        parts.push("Thought".to_owned());
    }
    match tools {
        0 => {}
        1 => parts.push("1 tool call".into()),
        n => parts.push(format!("{n} tool calls")),
    }
    if !parts.is_empty() {
        parts.join(" · ")
    } else if kinds.iter().any(|a| a.activity_kind == "plan") {
        "Plan".into()
    } else {
        "Worked".into()
    }
}

fn fold_work(c: &Conversation, items: Vec<Item>) -> Vec<Entry> {
    fn flush(group: &mut Vec<Item>, out: &mut Vec<Entry>) {
        if !group.is_empty() {
            out.push(Entry::Work { key: format!("work:{}", group[0].key), items: std::mem::take(group) });
        }
    }
    let keep = answer_indexes(c, &items);
    let (mut out, mut group) = (Vec::new(), Vec::new());
    for (i, item) in items.into_iter().enumerate() {
        if keep.contains(&i) || !is_work(c, &item) {
            flush(&mut group, &mut out);
            out.push(Entry::Item(item));
        } else {
            group.push(item);
        }
    }
    flush(&mut group, &mut out);
    out
}

/// Tool calls, reasoning, plans and the assistant's notes in between. A decision still waiting, and
/// a system note, stay put.
fn is_work(c: &Conversation, item: &Item) -> bool {
    if let Some(m) = message(c, item) {
        return m.role == "assistant";
    }
    activity(c, item).is_some_and(|a| a.activity_kind != "system" && !(a.activity_kind == "approval" && a.status == "pending"))
}

fn is_aside(c: &Conversation, item: &Item) -> bool {
    matches!(item.what, What::TurnEnd(_)) || activity(c, item).is_some_and(|a| a.activity_kind == "system")
}

/// The answer is the last assistant text, plus any assistant text run straight into it. System rows
/// between those messages do not start a new answer.
fn answer_indexes(c: &Conversation, items: &[Item]) -> HashSet<usize> {
    let assistant = |i: &Item| message(c, i).filter(|m| m.role == "assistant");
    let mut keep = HashSet::new();
    let Some(anchor) = items.iter().rposition(|i| assistant(i).is_some_and(|m| !m.text.trim().is_empty())) else { return keep };
    keep.insert(anchor);
    for (i, item) in items[..anchor].iter().enumerate().rev() {
        if assistant(item).is_some() {
            keep.insert(i);
        } else if !is_aside(c, item) {
            break;
        }
    }
    keep
}

/// The turn's answer is sitting at the end and is no longer streaming.
fn trailing_answer_finished(c: &Conversation, items: &[Item]) -> bool {
    items
        .iter()
        .rev()
        .find(|i| !is_aside(c, i))
        .and_then(|i| message(c, i))
        .is_some_and(|m| m.role == "assistant" && !m.text.trim().is_empty() && !m.streaming)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{ActivityDetail, DiffFile, TurnDiff};

    fn turn(id: &str, state: &str, anchor: i64) -> Turn {
        Turn { id: id.into(), state: state.into(), anchor_sequence: anchor, ..Default::default() }
    }

    fn msg(id: &str, sequence: i64, turn: &str, role: &str) -> Message {
        Message { id: id.into(), sequence, role: role.into(), text: id.into(), turn_id: Some(turn.into()), ..Default::default() }
    }

    fn act(id: &str, sequence: i64, turn: &str, kind: &str, status: &str) -> Activity {
        Activity {
            id: id.into(), sequence, activity_kind: kind.into(), status: status.into(), summary: id.into(), turn_id: Some(turn.into()),
            ..Default::default()
        }
    }

    fn chat(turns: Vec<Turn>, messages: Vec<Message>, activities: Vec<Activity>) -> Conversation {
        Conversation { turns, messages, activities, ..Default::default() }
    }

    fn keys(c: &Conversation) -> Vec<String> {
        build(c).into_iter().map(|i| i.key).collect()
    }

    /// The rows in plain sequence order, without `build`'s moves.
    fn in_order(c: &Conversation) -> Vec<Item> {
        let mut items: Vec<Item> = c.messages.iter().enumerate().map(|(i, m)| Item { key: m.id.clone(), at: m.sequence as f64, what: What::Message(i) }).collect();
        items.extend(c.activities.iter().enumerate().map(|(i, a)| Item { key: a.id.clone(), at: a.sequence as f64, what: What::Activity(i) }));
        items.sort_by(|a, b| a.at.total_cmp(&b.at));
        items
    }

    fn shape(entries: &[Entry]) -> Vec<String> {
        let inner = |items: &[Item]| items.iter().map(|i| i.key.as_str()).collect::<Vec<_>>().join("+");
        entries
            .iter()
            .map(|e| match e {
                Entry::Work { items, .. } => format!("work:{}", inner(items)),
                Entry::Tools { items, .. } => format!("tools:{}", inner(items)),
                e => e.key().to_owned(),
            })
            .collect()
    }

    fn shown(c: &Conversation) -> Vec<String> {
        shape(&present(c, build(c)))
    }

    #[test]
    fn notes_a_turn_that_did_not_complete_after_its_last_item() {
        let c = chat(
            vec![turn("t1", "interrupted", 1), turn("t2", "failed", 4), turn("t3", "completed", 6)],
            vec![msg("m1", 2, "t1", "user"), msg("m2", 5, "t2", "user"), msg("m3", 7, "t3", "user")],
            vec![act("a1", 3, "t1", "command", "completed")],
        );
        assert_eq!(keys(&c), ["m1", "a1", "end-t1", "m2", "end-t2", "m3"]);
        let empty = chat(vec![turn("t1", "failed", 3)], vec![msg("m0", 4, "x", "user")], vec![]);
        assert_eq!(keys(&empty), ["end-t1", "m0"]);
    }

    #[test]
    fn a_message_sent_mid_turn_waits_then_sits_before_its_reply() {
        let tools = || vec![act("a1", 2, "t1", "command", "completed"), act("a2", 4, "t1", "command", "completed")];
        let queued = chat(
            vec![turn("t1", "running", 1), turn("t2", "queued", 3), turn("t3", "queued", 5)],
            vec![msg("m1", 1, "t1", "user"), msg("q2", 3, "t2", "user"), msg("q3", 5, "t3", "user")],
            tools(),
        );
        assert_eq!(keys(&queued), ["m1", "a1", "a2"]);
        assert_eq!(queued_messages(&queued).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["q2", "q3"]);

        let replied = chat(
            vec![turn("t1", "interrupted", 1), turn("t2", "completed", 3)],
            vec![msg("m1", 1, "t1", "user"), msg("m2", 3, "t2", "user"), msg("r2", 5, "t2", "assistant")],
            tools(),
        );
        assert_eq!(keys(&replied), ["m1", "a1", "a2", "end-t1", "m2", "r2"]);

        let started = chat(
            vec![turn("t1", "completed", 1), turn("t2", "running", 3)],
            vec![msg("m1", 1, "t1", "user"), msg("m2", 3, "t2", "user"), msg("r1", 4, "t1", "assistant")],
            vec![act("a1", 2, "t1", "command", "completed")],
        );
        assert_eq!(keys(&started), ["m1", "a1", "r1", "m2"]);
    }

    #[test]
    fn a_running_turn_groups_only_back_to_back_tool_calls() {
        let mut c = chat(
            vec![turn("t1", "running", 1)],
            vec![msg("u", 1, "t1", "user"), msg("note", 6, "t1", "assistant")],
            vec![
                act("think", 2, "t1", "reasoning", "completed"),
                act("read", 3, "t1", "mcp_tool", "completed"),
                act("grep", 4, "t1", "command", "completed"),
                act("edit", 5, "t1", "file_change", "running"),
                act("test", 7, "t1", "command", "running"),
                act("ask", 8, "t1", "approval", "pending"),
            ],
        );
        assert_eq!(shown(&c), ["u", "think", "tools:read+grep+edit", "note", "test", "ask"]);
        // An answer still streaming does not fold the work before it.
        c.activities.truncate(1);
        c.messages[1].streaming = true;
        assert_eq!(shown(&c), ["u", "think", "note"]);
        c.messages[1].streaming = false;
        assert_eq!(shown(&c), ["u", "work:think", "note"]);
    }

    #[test]
    fn folds_the_work_once_the_answer_is_in() {
        let c = chat(
            vec![turn("t1", "running", 1)],
            vec![msg("u", 1, "t1", "user"), msg("note", 3, "t1", "assistant"), msg("a1", 6, "t1", "assistant"), msg("a2", 7, "t1", "assistant")],
            vec![
                act("think", 2, "t1", "reasoning", "completed"),
                act("read", 4, "t1", "mcp_tool", "completed"),
                act("edit", 5, "t1", "file_change", "completed"),
            ],
        );
        let entries = present(&c, build(&c));
        assert_eq!(shape(&entries), ["u", "work:think+note+read+edit", "a1", "a2"]);
        assert_eq!(work_label(&c, entries[1].items()), "Thought · 2 tool calls");
    }

    #[test]
    fn a_pending_decision_a_system_note_and_a_stop_note_stay_outside_the_fold() {
        let c = chat(
            vec![turn("t1", "completed", 1)],
            vec![msg("u", 1, "t1", "user"), msg("a", 5, "t1", "assistant")],
            vec![
                act("read", 2, "t1", "mcp_tool", "completed"),
                act("ask", 3, "t1", "approval", "pending"),
                act("note", 4, "t1", "system", "completed"),
            ],
        );
        assert_eq!(shown(&c), ["u", "work:read", "ask", "note", "a"]);
        let stopped = chat(vec![turn("t1", "interrupted", 1)], vec![msg("u", 1, "t1", "user")], vec![act("test", 2, "t1", "command", "cancelled")]);
        assert_eq!(shown(&stopped), ["u", "work:test", "end-t1"]);
    }

    #[test]
    fn each_side_of_a_later_message_folds_on_its_own() {
        let c = chat(
            vec![turn("t1", "completed", 1)],
            vec![msg("u1", 1, "t1", "user"), msg("u2", 3, "t1", "user"), msg("a", 5, "t1", "assistant")],
            vec![act("read", 2, "t1", "command", "completed"), Activity { summary: "Edit src/lib.rs".into(), ..act("edit", 4, "t1", "file_change", "completed") }],
        );
        assert_eq!(shape(&present(&c, in_order(&c))), ["u1", "work:read", "u2", "work:edit", "a", "files:t1"]);
    }

    #[test]
    fn a_turns_files_come_from_its_diff_once_it_ends() {
        let diff = TurnDiff { files: vec![DiffFile { path: "/w/new.rs".into(), status: "added".into(), additions: 4, deletions: 0 }], truncated: false };
        let mut c = chat(
            vec![Turn { diff: Some(diff), ..turn("t1", "running", 1) }],
            vec![msg("u", 1, "t1", "user"), msg("a", 3, "t1", "assistant")],
            vec![act("edit", 2, "t1", "file_change", "completed")],
        );
        assert_eq!(shown(&c), ["u", "work:edit", "a"]);
        c.turns[0].state = "interrupted".into();
        assert_eq!(shown(&c), ["u", "work:edit", "a", "files:t1", "end-t1"]);
        c.turns.push(turn("t2", "running", 4));
        c.turns[0].state = "completed".into();
        c.messages.push(msg("x", 2, "t2", "user"));
        c.messages.last_mut().unwrap().sequence = 2;
        assert_eq!(shape(&present(&c, in_order(&c))).last().map(String::as_str), Some("files:t1"));
    }

    #[test]
    fn without_a_diff_the_edit_tools_name_the_files() {
        let located = |id: &str, sequence, status: &str, at: &[&str]| Activity {
            detail: Some(ActivityDetail { locations: Some(at.iter().map(|s| (*s).to_owned()).collect()), ..Default::default() }),
            ..act(id, sequence, "t1", "file_change", status)
        };
        let c = chat(
            vec![turn("t1", "completed", 1)],
            vec![msg("a", 6, "t1", "assistant")],
            vec![located("e1", 2, "completed", &["/w/a.rs"]), located("e2", 3, "failed", &["/w/no.rs"]), located("e3", 4, "completed", &["/w/b.rs", "/w/a.rs"])],
        );
        let entries = present(&c, build(&c));
        let Some(Entry::Files { files, .. }) = entries.last() else { panic!("no files") };
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/w/a.rs", "/w/b.rs"]);
        let titled = Activity { summary: "Edit `src/lib.rs` now".into(), ..Default::default() };
        assert_eq!(edited_paths(&titled), ["src/lib.rs"]);
    }

    #[test]
    fn a_fold_says_what_is_in_it() {
        let c = chat(vec![], vec![msg("n", 3, "t", "assistant")], vec![act("think", 1, "t", "reasoning", "completed"), act("plan", 2, "t", "plan", "completed")]);
        let item = |what| [Item { key: String::new(), at: 0.0, what }];
        assert_eq!(work_label(&c, &item(What::Activity(0))), "Thought");
        assert_eq!(work_label(&c, &item(What::Activity(1))), "Plan");
        assert_eq!(work_label(&c, &item(What::Message(0))), "Worked");
    }
}
