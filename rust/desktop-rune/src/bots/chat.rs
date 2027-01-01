//! A bot's conversation (`BotChat` in `BotsPage`): messages as in any chat with bubbles on both sides, its tasks as
//! cards, and lines for what came in. Only the rows near the screen are built.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use rune::{Cx, El, ScrollSpec, Tx, col, row};

use super::model::{Bot, BotTask, Clock, Status};
use super::rows::{About, Entry, Kind, Note, Row, entry_of, result_of, rows, starts_run, step};
use super::{avatar, details, rail, tasks};
use crate::app::App;
use crate::chat::rows::{Look, Rows};
use crate::chat::timeline;
use crate::chat::viewport_key;
use crate::icons;
use crate::theme::{BODY, CAPTION, CONTROL, HEADING, LABEL, RADIUS_LG, RADIUS_SM, Theme, weight};
use crate::ui::{self, Ui};
use crate::wire::{Conversation, qualify, split_id};
use crate::ui::Scrolls as _;

/// A bot's chat as rows, kept until its conversation or tasks are read again.
pub struct Shown {
    conversation: Rc<Conversation>,
    entries: Vec<timeline::Entry>,
    rows: Vec<Row>,
}

/// Called while drawing, so what it works out is kept.
fn shown(app: &App, bot: &str) -> Option<Rc<Shown>> {
    let conversation = app.data.conversation(bot).conversation?;
    let mut kept = app.bots.shown_rows.borrow_mut();
    if let Some(s) = kept.as_ref().filter(|s| Rc::ptr_eq(&s.conversation, &conversation)) {
        return Some(s.clone());
    }
    let entries = timeline::present(&conversation, timeline::build(&conversation));
    let running = running(&conversation);
    let known: Vec<(String, Entry)> = entries.iter().map(|e| (e.key().to_owned(), entry_of(&conversation, e))).collect();
    let mut rows = rows(&known, app.bots.tasks(bot));
    // While it works, the line at the bottom says what it does.
    if running.is_some() {
        rows.retain(|r| !matches!(r.kind, Kind::Entry(at) if works_on(&known[at].1, running)));
    }
    rows.retain(|r| !matches!(r.kind, Kind::Entry(at) if matches!(known[at].1, Entry::Message(m) if m.role == "assistant" && m.text.trim().is_empty())));
    drop(known);
    let out = Rc::new(Shown { conversation, entries, rows });
    *kept = Some(out.clone());
    Some(out)
}

fn running(c: &Conversation) -> Option<&str> {
    c.turns.iter().find(|t| t.state == "running").map(|t| t.id.as_str())
}

/// A step of the turn that runs now, other than a question to the user or the folded work of one that is over.
fn works_on(entry: &Entry, running: Option<&str>) -> bool {
    match entry {
        Entry::Tools(items) => items.first().is_some_and(|e| works_on(e, running)),
        Entry::Activity(a) => a.turn_id.as_deref() == running && a.activity_kind != "approval",
        _ => false,
    }
}

/// One row on screen.
enum Line {
    ProvisionError(String),
    LoadError(String),
    Empty,
    Row(usize),
    /// What the bot does now.
    Working(String),
    /// What this background task waits for: answered here, where the user is, not in the task.
    Asks(String),
    Queued,
}

fn lines(app: &App, bot: &Bot, shown: Option<&Shown>) -> Vec<(String, Line)> {
    let mut out = vec![];
    let mut add = |key: &str, line| out.push((key.to_owned(), line));
    let provision = bot.session.provision_error.as_ref();
    if let Some(e) = provision {
        add("provision-error", Line::ProvisionError(e.clone()));
    }
    if let Some(e) = app.data.conversation(&bot.id).error {
        add("load-error", Line::LoadError(e));
    }
    let queued = shown.is_some_and(|s| !queued(&s.conversation).is_empty());
    if let Some(s) = shown {
        let c = &*s.conversation;
        if s.rows.is_empty() && !queued {
            add("empty", Line::Empty);
        }
        for (i, r) in s.rows.iter().enumerate() {
            add(&r.key, Line::Row(i));
        }
        match running(c) {
            Some(turn) if !c.messages.iter().any(|m| m.streaming) => add("working", Line::Working(step(turn, &c.activities))),
            None if c.controller == "connecting" && provision.is_none() => add("working", Line::Working("Waking up".into())),
            _ => {}
        }
    }
    for task in app.bots.tasks(&bot.id).iter().filter(|t| t.asks()) {
        add(&format!("asks-{}", task.id), Line::Asks(task.id.clone()));
    }
    if queued {
        add("queued", Line::Queued);
    }
    out
}

/// The messages that wait for their turn. A result that waits is not the user's message.
fn queued(c: &Conversation) -> Vec<&crate::wire::Message> {
    timeline::queued_messages(c).into_iter().filter(|m| result_of(m).is_none()).collect()
}

/// The bot's transcript, as a scrolling column that follows new rows while the reader is at the end.
pub fn transcript(app: &App, cx: &mut Cx<App>, ui: &Ui, bot: &Bot) -> El {
    let shown = shown(app, &bot.id);
    let lines: Rc<[(String, Line)]> = lines(app, bot, shown.as_deref()).into();
    let mut keys = DefaultHasher::new();
    lines.iter().for_each(|(key, _)| key.hash(&mut keys));

    let (clock, tall) = (Clock::of(cx), ui.size.1);
    let (t, window, id) = (ui.t.clone(), ui.window.clone(), bot.id.clone());
    let named = lines.clone();
    let build = move |app: &App, i: usize| {
        let Some(bot) = app.bots.bot(&id) else { return col() };
        let draw = Rows::with(app, &t, &window, &id, Look::Bot);
        let body = match (&lines[i].1, &shown) {
            (Line::ProvisionError(e), _) => {
                let detail = ui::label(e, CAPTION.mono(), t.muted).wrap_anywhere().selectable(true);
                banner(&t, &format!("{} could not start.", bot.name)).child(col().key("why").w_full().max_h(192.0).scroll(ScrollSpec { stick_bottom: false }).child(detail).bar(&t))
            }
            (Line::LoadError(e), _) => banner(&t, e),
            (Line::Empty, _) => empty(&t, bot, tall),
            (Line::Row(at), Some(s)) => entry_row(app, &draw, &t, &bot.id, s, *at, clock),
            (Line::Working(doing), _) => {
                let face = avatar::face(&t, bot.look(), 24.0, Status::Working);
                row().role("status").w_full().gap(8.0).pt(6.0).center_y().child(face).child(ui::label(doing, LABEL, t.muted).truncate().shrink())
            }
            (Line::Asks(task), _) => match app.bots.tasks(&bot.id).iter().find(|t| t.id == *task) {
                Some(task) => asks(app, &t, &window, bot, task),
                None => col(),
            },
            (Line::Queued, Some(s)) => draw.queued(&queued(&s.conversation), running(&s.conversation).is_some()),
            _ => col(),
        };
        col().w_full().pt(if i > 0 { 6.0 } else { 0.0 }).child(body)
    };
    let list = col()
        .key("rows")
        .role("log")
        .label("Conversation")
        .w_full()
        .max_w(720.0)
        .padding(24.0)
        .selection_group(true)
        .virtual_rows(named.len(), 40.0, move |_: &App, i| named[i].0.clone().into(), build)
        .virtual_rows_version(keys.finish());
    col()
        .key(viewport_key(&ui.window, &bot.id))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .child(list)
        .bar(&ui.t)
}

fn empty(t: &Theme, bot: &Bot, tall: f32) -> El {
    let words = "Longer work runs in the background, so you can go on talking. Bots can search the web and keep files of their own.";
    col()
        .w_full()
        .items_center()
        .gap(12.0)
        .pt(tall * 0.16)
        .child(avatar::lively(t, bot.look(), 72.0))
        .child(ui::label(format!("What should {} do?", bot.name), weight(HEADING, 600.0), t.text))
        .child(ui::label(words, LABEL, t.muted).wrap().align(rune::Align::Center).max_w(380.0))
}

/// A row of the timeline, under the time when it starts a new run.
fn entry_row(app: &App, draw: &Rows, t: &Theme, bot: &str, s: &Shown, i: usize, clock: Clock) -> El {
    let r = &s.rows[i];
    let tasks = app.bots.tasks(bot);
    let body = match &r.kind {
        Kind::Task(at) => tasks.get(*at).map_or_else(col, |task| card(app, t, task, clock)),
        Kind::Result { task, failed } => result(t, tasks.iter().find(|x| x.id == qualify(split_id(bot).0, task)), *failed),
        Kind::Note(note) => note_line(t, bot, *note),
        Kind::Entry(at) => {
            let body = entry(app, draw, t, &s.conversation, bot, &s.entries[*at]);
            let asked = matches!(entry_of(&s.conversation, &s.entries[*at]), Entry::Message(m) if m.role == "user");
            if asked { col().w_full().py(6.0).child(body) } else { body }
        }
    };
    if !starts_run(&s.rows, i) {
        return body;
    }
    let stamp = row().w_full().center().pt(if i > 0 { 20.0 } else { 0.0 }).pb(12.0).child(ui::label(clock.stamp(r.at), CAPTION, t.passive));
    col().w_full().child(stamp).child(body)
}

/// An entry as any chat draws it, with what it opens to under it.
fn entry(app: &App, draw: &Rows, t: &Theme, c: &Conversation, bot: &str, e: &timeline::Entry) -> El {
    let head = draw.head(c, e);
    let open = app.chat.is_open(bot, e.key());
    let under = match e {
        timeline::Entry::Work { items, .. } if open => timeline::group_tool_calls(c, items.clone()),
        timeline::Entry::Tools { items, .. } if open => items.iter().cloned().map(timeline::Entry::Item).collect(),
        _ => return head,
    };
    let steps = under.iter().map(|e| col().key(e.key().to_owned()).w_full().child(entry(app, draw, t, c, bot, e)));
    let steps = col().w_full().gap(8.0).border_sides([0.0, 0.0, 0.0, 1.0], t.border).pl(12.0).children(steps);
    col().w_full().child(head).child(col().key("steps").w_full().pl(6.0).pt(8.0).child(steps))
}

/// What a background task waits for, under its name.
fn asks(app: &App, t: &Rc<Theme>, window: &str, bot: &Bot, task: &BotTask) -> El {
    let mut draw = Rows::with(app, t, window, &task.id, Look::Chat);
    draw.agent.clone_from(&bot.name);
    let title = text_button(t, &task.title, LABEL, t.muted, show_task(&task.id)).help("Show its steps").self_start();
    col()
        .role("region")
        .label(format!("{} needs your OK", task.title))
        .w_full()
        .gap(6.0)
        .pt(12.0)
        .child(title)
        .children(task.approvals.iter().flatten().map(|a| draw.approval(a).key(a.id.clone())))
}

fn banner(t: &Theme, title: &str) -> El {
    let mark = row().h(23.0).center_y().child(ui::glyph(&icons::CIRCLE_ALERT, 16.0, t.danger));
    let line = row().w_full().gap(8.0).items_start().child(mark).child(ui::label(title, BODY, t.text).wrap().grow(1.0).shrink().selectable(true));
    col().role("alert").w_full().gap(6.0).radius(RADIUS_SM).fill(t.card).px(12.0).py(10.0).child(line)
}

fn show_task(id: &str) -> impl Fn(&mut App, &mut Tx) + 'static {
    let id = id.to_owned();
    move |app, tx| rail::show_task(app, Some(&id), tx)
}

/// Text that lights up under the pointer and acts.
fn text_button(t: &Theme, s: &str, font: rune::TextStyle, ink: rune::Color, act: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    row()
        .role("button")
        .label(s.to_owned())
        .shrink()
        .radius(4.0)
        .focusable(true)
        .hover_group()
        .on_press(act)
        .child(ui::label(s, font, ink).group_color(t.text).truncate().shrink())
}

/// Work the bot handed out, where it did: a click shows its steps in the rail.
fn card(app: &App, t: &Theme, task: &BotTask, clock: Clock) -> El {
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(ui::label(&task.title, weight(CONTROL, 500.0), t.text).truncate().w_full())
        .child(ui::label(task.line(clock.now), LABEL, t.muted).truncate().w_full());
    let mut open = row()
        .key("open")
        .role("button")
        .label(format!("{}, {}", task.title, task.line(clock.now)))
        .help(format!("{}: show its steps", task.title))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(10.0)
        .py(8.0)
        .pl(12.0)
        .center_y()
        .radius(RADIUS_LG)
        .focusable(true)
        .on_press(show_task(&task.id))
        .child(tasks::mark(t, task))
        .child(words);
    let runs = task.state == "running";
    if !runs {
        open = open.child(ui::glyph(&icons::CHEVRON_RIGHT, 14.0, t.passive));
    }
    let mut card = row().w(320.0).max_w_frac(0.85).gap(4.0).pr(8.0).center_y().radius(RADIUS_LG).fill(t.card).hover_fill(t.secondary).child(open);
    if runs {
        card = card.child(tasks::stop_button(app, t, task));
    }
    row().w_full().py(4.0).child(card)
}

/// Where a task's result came in; what the bot makes of it follows.
fn result(t: &Theme, task: Option<&BotTask>, failed: bool) -> El {
    let name = match task {
        Some(task) => text_button(t, &task.title, LABEL, t.text, show_task(&task.id)).help("Show its steps"),
        None => ui::label("A task", LABEL, t.muted),
    };
    row().w_full().center().gap(4.0).py(10.0).child(name).child(ui::label(if failed { "failed" } else { "finished" }, LABEL, t.muted))
}

/// What the bot changed of its own; a click shows it.
fn note_line(t: &Theme, bot: &str, note: Note) -> El {
    let bot = bot.to_owned();
    let show = move |app: &mut App, tx: &mut Tx| match note.about {
        About::Routines => rail::show_task(app, None, tx),
        About::Memory => {
            if let Some(b) = app.bots.bot(&bot).cloned() {
                details::open(app, &b, details::View::Memory);
            }
        }
    };
    row().w_full().center().py(6.0).child(text_button(t, note.text, LABEL, t.muted, show))
}
