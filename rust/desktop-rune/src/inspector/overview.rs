//! The rail's Overview: what the agent is doing, its plan, the files it changed, a feed of its steps, and where it works.

use rune::{Color, Cx, El, Icon, LoopSpec, Tx, col, el, row};

use crate::app::App;
use crate::chat::{self, files::{show_all, status_mark}, tabs::Tab};
use crate::icons;
use crate::theme::{BODY, CAPTION, LABEL, Theme, weight};
use crate::ui::{self, Size, Ui, Variant, glyph, label, spinner};
use crate::wire::{Conversation, PlanEntry, SessionView};

use super::model::{self, ChangedFile, FeedEvent, FeedTone, StatusTone};
use super::parts::{change_counts, cut, empty, file_path, list_row};
use super::rail::{own_section, state, wide};
use super::rail_prefs::{Rail, Section};
use super::time;

/// Changed files listed before "Show all"; the rest open in place.
const FILES_SHOWN: usize = 5;

pub fn view(app: &App, cx: &mut Cx<App>, ui: &Ui, chat: &str, rail: &Rail) -> Vec<El> {
    let Some(s) = app.data.session(chat) else { return Vec::new() };
    let t = &ui.t;
    let loaded = app.data.conversation(chat).conversation;
    let c = loaded.as_deref();
    let now = time::now_ms();
    let files = c.map(|c| model::changed_files(&c.activities, s.folder())).unwrap_or_default();
    let count = |n: usize| (n > 0).then(|| n.to_string());

    let mut out = vec![own_section(t, chat, rail, Section::Status, "Status", None, || vec![status(t, cx, s, c, files.len(), now)])];
    if let Some(plan) = c.and_then(|c| model::latest_plan(&c.activities)) {
        let done = plan.iter().filter(|e| e.status == "completed").count();
        out.push(own_section(t, chat, rail, Section::Plan, "Plan", Some(&format!("{done}/{}", plan.len())), || {
            vec![plan_list(t, plan)]
        }));
    }
    out.push(own_section(t, chat, rail, Section::Files, "Files changed", count(files.len()).as_deref(), || {
        if files.is_empty() { vec![empty(t, "No edits yet.")] } else { changed(app, t, chat, &files) }
    }));
    let (feed, total) = c.map(model::feed).unwrap_or_default();
    let note = if total > feed.len() { Some(format!("{} of {total}", feed.len())) } else { count(feed.len()) };
    out.push(own_section(t, chat, rail, Section::Activity, "Activity", note.as_deref(), || {
        if feed.is_empty() {
            return vec![empty(t, "Commands, edits and permission requests show up here.")];
        }
        vec![wide(feed.iter().map(|e| step(t, chat, e, now)))]
    }));
    out.push(own_section(t, chat, rail, Section::Workspace, "Workspace", None, || workspace(app, t, s, c, now)));
    out
}

/// The steps of a plan, those done struck out.
pub fn plan_list(t: &Theme, plan: &[PlanEntry]) -> El {
    let entries = plan.iter().map(|e| {
        let (mark, ink) = match e.status.as_str() {
            "completed" => (&icons::CIRCLE_CHECK, t.muted),
            "in_progress" => (&icons::CIRCLE_DOT, t.working),
            _ => (&icons::CIRCLE, t.text),
        };
        let done = e.status == "completed";
        let mut words = label(&e.content, LABEL, if done { t.muted } else { t.text }).wrap().grow(1.0).shrink();
        if done {
            words = words.strike(0, e.content.len(), Some(t.passive));
        }
        row().w_full().gap(8.0).items_start().child(row().pt(3.0).child(glyph(mark, 12.0, ink)).label(e.status.replace('_', " "))).child(words)
    });
    col().role("list").w_full().gap(4.0).px(6.0).children(entries)
}

pub(super) fn dot(size: f32, ink: Color) -> El {
    el().size(size, size).radius(size / 2.0).fill(ink)
}

/// A dot that pulses while something runs.
pub(super) fn pulse(size: f32, ink: Color) -> El {
    dot(size, ink).looping(LoopSpec::opacity(2.0, 0.0, 0.5, 1.0))
}

fn status(t: &Theme, cx: &Cx<App>, s: &SessionView, c: Option<&Conversation>, files: usize, now: i64) -> El {
    let status = model::status(s, c, now);
    let hollow = || el().size(8.0, 8.0).radius(4.0).border(1.0, t.passive);
    let mark = match status.tone {
        StatusTone::Working => pulse(8.0, t.working),
        StatusTone::Waiting => dot(8.0, t.in_review),
        StatusTone::Starting => dot(8.0, t.working),
        StatusTone::Idle => dot(8.0, t.passive),
        StatusTone::Asleep | StatusTone::Ended => hollow(),
    };
    let quiet = |s: String| label(s, LABEL, t.muted).wrap();
    let turn = c.and_then(model::latest_turn);
    if turn.as_ref().is_some_and(model::TurnSummary::is_running) {
        cx.wake_at_unix(now + 1000);
    }
    let commands = c.map_or(0, |c| c.activities.iter().filter(|a| a.activity_kind == "command").count());
    let mut facts = vec![
        fact("Turns", c.map_or(0, |c| c.turns.len()).to_string()),
        fact("Commands", commands.to_string()),
        fact("Files changed", files.to_string()),
    ];
    if let Some((u, percent)) = c.and_then(|c| c.usage.as_ref()).and_then(|u| Some((u, model::context_percent(u.context_used, u.context_window)?))) {
        let ink = match percent {
            90.. => Some(t.danger),
            70.. => Some(t.in_review),
            _ => None,
        };
        facts.push(Fact { ink, ..fact("Context", format!("{percent}% ({} of {})", model::tokens(u.context_used), model::tokens(u.context_window))) });
    }
    col()
        .w_full()
        .gap(6.0)
        .px(6.0)
        .child(row().gap(8.0).center_y().child(mark).child(label(status.label, weight(BODY, 500.0), t.text)))
        .children(status.hint.map(quiet))
        .child(quiet(turn.map_or_else(|| "No turns yet.".into(), |turn| turn.line(now))))
        .child(fact_list(t, facts).pt(4.0))
}

struct Fact {
    name: &'static str,
    value: String,
    mono: bool,
    ink: Option<Color>,
}

fn fact(name: &'static str, value: String) -> Fact {
    Fact { name, value, mono: false, ink: None }
}

/// Names and values, each column as wide as its widest name.
fn fact_list(t: &Theme, facts: Vec<Fact>) -> El {
    let names = facts.iter().map(|f| label(f.name, LABEL, t.muted).nowrap()).collect::<Vec<_>>();
    let values = facts.into_iter().map(|f| {
        let font = if f.mono { CAPTION.mono().lh(LABEL.line_height) } else { LABEL };
        label(f.value.clone(), font, f.ink.unwrap_or(t.text)).truncate().help(f.value).label(f.name)
    });
    row().w_full().gap(16.0).items_start().child(col().gap(4.0).children(names)).child(col().grow(1.0).shrink().min_w(0.0).gap(4.0).children(values))
}

fn changed(app: &App, t: &Theme, chat: &str, files: &[ChangedFile]) -> Vec<El> {
    let all = app.inspector.chats.get(chat).is_some_and(|c| c.all_files);
    let shown = if all { files } else { &files[..files.len().min(FILES_SHOWN)] };
    let mut out = vec![wide(shown.iter().map(|f| file_row(t, chat, f)))];
    if files.len() > FILES_SHOWN {
        let id = chat.to_owned();
        out.push(show_all(t, files.len(), all, move |app, _| {
            let s = state(app, &id);
            s.all_files = !s.all_files;
        }).mt(2.0));
    }
    out
}

/// A file the chat changed; pressing it opens every edit of it.
pub fn file_row(t: &Theme, chat: &str, f: &ChangedFile) -> El {
    let mark = if f.running { row().w(14.0).center().child(spinner(t, 12.0, t.working)).label("Editing") } else { status_mark(t, f.status.as_deref()) };
    let count = change_counts(t, f.additions, f.deletions).or_else(|| (f.edits > 1).then(|| label(format!("×{}", f.edits), CAPTION.mono(), t.passive)));
    let (id, path) = (chat.to_owned(), f.path.clone());
    list_row(t, format!("file {}", f.path), &f.path).help(format!("{}: show the diff", f.path)).child(mark).child(file_path(t, &f.path)).children(count).on_press(
        move |app: &mut App, tx: &mut Tx| {
            let tab = Tab::Diff { path: path.clone(), display: path.clone(), turn: None, uncommitted: false };
            chat::open_tab(app, &id, tab, tx);
        },
    )
}

fn step(t: &Theme, chat: &str, e: &FeedEvent, now: i64) -> El {
    let icon: &'static Icon = match e.kind.as_str() {
        "command" => &icons::SQUARE_TERMINAL,
        "file_change" => &icons::FILE_PEN,
        "approval" => &icons::SHIELD_QUESTION_MARK,
        "turn" => &icons::FLAG,
        _ => &icons::WRENCH,
    };
    let mark = match e.tone {
        FeedTone::Now => pulse(6.0, t.working),
        FeedTone::Good => dot(6.0, t.ready),
        FeedTone::Warn => dot(6.0, t.in_review),
        FeedTone::Bad => dot(6.0, t.danger),
        FeedTone::Neutral => dot(6.0, t.passive),
    };
    let words = cut(e.label.clone(), t);
    let r = if e.activity.is_some() { list_row(t, e.key.clone(), &e.label) } else { row().key(e.key.clone()).w_full().h(28.0).px(18.0).gap(8.0).center_y() };
    let r = r
        .help(e.label.clone())
        .child(mark)
        .child(glyph(icon, 12.0, t.muted))
        .child(if e.activity.is_some() { words } else { words.color(t.muted) })
        .child(label(time::clock(&e.at, now), CAPTION.mono(), t.passive));
    let (id, Some(activity)) = (chat.to_owned(), e.activity.clone()) else { return r };
    r.on_press(move |app: &mut App, tx: &mut Tx| chat::jump_to(app, &id, &activity, tx))
}

fn workspace(app: &App, t: &Theme, s: &SessionView, c: Option<&Conversation>, now: i64) -> Vec<El> {
    let w = s.workspace.as_ref();
    let mono = |name, value: String| Fact { mono: true, ..fact(name, value) };
    let mut facts = Vec::new();
    facts.extend(s.branch.clone().map(|b| mono("Branch", b)));
    facts.extend(w.and_then(|w| w.base.as_ref()).map(|b| mono("Based on", format!("{} @ {}", b.name, b.sha.get(..8).unwrap_or(&b.sha)))));
    facts.extend(s.folder().map(|f| mono("Folder", f.to_owned())));
    facts.extend(w.filter(|w| w.state != "preparing").and_then(|w| w.note.clone()).map(|n| fact("Note", n)));
    facts.extend(c.and_then(|c| c.settings.as_ref()?.model.clone()).map(|m| mono("Model", m)));
    facts.push(fact("Started", time::clock(&s.created_at, now)));
    let mut out = vec![fact_list(t, facts).px(6.0)];

    let gone = s.is_terminated && w.is_some_and(|w| w.state == "removed");
    // A server's folder is on its disk, not this one.
    if let Some(folder) = s.folder().filter(|_| !gone && !crate::wire::is_remote(&s.id)) {
        let (id, folder) = (s.id.clone(), folder.to_owned());
        let open = ui::button("Open folder", Variant::Secondary)
            .size(Size::Sm)
            .icon(&icons::FOLDER_OPEN)
            .on_press(move |app: &mut App, tx: &mut Tx| state(app, &id).folder_error = tx.open_path(&folder).is_err())
            .build(t);
        let failed = app.inspector.chats.get(&s.id).is_some_and(|c| c.folder_error).then(|| ui::error_text(t, "Could not open the folder."));
        out.push(col().pt(8.0).px(6.0).gap(4.0).items_start().child(open).children(failed));
    }
    out
}
