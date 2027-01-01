//! The rail beside a bot's chat (`BotTasksRail`): the bot's routines and tasks, or one task's work. Hidden, it slides
//! in over the chat when the pointer reaches the window's right edge.

use rune::{Cx, El, ScrollSpec, Tx, col, el, row};

use super::model::{Bot, BotTask, Clock};
use super::{Closed, routines, tasks};
use crate::peek::{self, Side};
use crate::app::{App, MAIN_WINDOW};
use crate::schedules::{self, Target};
use crate::theme::{CAPTION, CONTROL, LABEL, Theme, weight};
use crate::ui::{self, Size, Ui};
use crate::{chat, icons, inspector};
use crate::ui::Scrolls as _;

/// How close to the edge the pointer must come.
const EDGE: f32 = 10.0;

#[derive(Default)]
pub struct State {
    pub open: bool,
    /// The task whose work shows; None for the list.
    pub task: Option<String>,
    closed: Closed,
}

pub fn is_up(app: &App) -> bool {
    app.bots.rail.open || peek::shown(app, Side::Right, MAIN_WINDOW)
}

pub fn set_open(app: &mut App, open: bool, _: &mut Tx) {
    app.bots.rail.open = open;
    peek::clear(app, Side::Right);
    read_task(app);
}

/// Opens the rail on a task's work, or with None on its lists.
pub fn show_task(app: &mut App, task: Option<&str>, tx: &mut Tx) {
    app.bots.rail.task = task.map(str::to_owned);
    set_open(app, true, tx);
}

/// The open task's conversation is only kept current while it shows.
pub fn read_task(app: &mut App) {
    if let Some(id) = app.bots.rail.task.clone().filter(|_| is_up(app)) {
        app.refresh_conversation(&id);
    }
}

/// `page` with the rail beside it, or over it while it peeks.
pub fn beside(app: &App, cx: &mut Cx<App>, ui: &mut Ui, bot: &Bot, page: El) -> El {
    let r = &app.bots.rail;
    if r.open {
        let panel = panel(app, cx, ui, bot, false).key("activity");
        return page.child(panel);
    }
    // Reaching the edge below the bar, whose button is there to be pressed.
    let band = peek::band(Side::Right, &ui.window).key("activity-edge").w(EDGE).pin(None, Some(36.0), Some(0.0), Some(0.0));
    let mut page = peek::anchor(page.child(band), Side::Right, &ui.window);
    if peek::mounted(app, Side::Right, &ui.window) {
        let width = inspector::rail_width(app).min(ui.size.0 * 0.45);
        let panel = panel(app, cx, ui, bot, true);
        page = page.child(peek::overlay(app, &ui.t, Side::Right, &ui.window, width, 0.0, panel));
    }
    page
}

fn panel(app: &App, cx: &mut Cx<App>, ui: &mut Ui, bot: &Bot, peek: bool) -> El {
    let t = ui.t.clone();
    let task = app.bots.rail.task.as_ref().and_then(|id| app.bots.tasks(&bot.id).iter().find(|x| x.id == *id));
    let mut head = row().w_full().h(35.0).px(8.0).gap(4.0).center_y();
    if task.is_some() {
        head = head.child(ui::icon_button(&icons::CHEVRON_LEFT, "Back to activity").on_press(|app: &mut App| app.bots.rail.task = None).build(&t).key("activity-back"));
    }
    head = head.child(ui::label(if task.is_some() { "Task" } else { "Activity" }, weight(CONTROL, 500.0), t.text).truncate().grow(1.0).shrink().px(4.0));
    // While peeking, the button keeps the rail open.
    let (mark, name) = if peek { (&icons::PANEL_RIGHT, "Show activity") } else { (&icons::PANEL_RIGHT_CLOSE, "Hide activity") };
    let toggle = ui::icon_button(mark, name).help(format!("{name} (Ctrl+Shift+B)")).on_press(move |app: &mut App, tx: &mut Tx| set_open(app, peek, tx));
    head = head.child(toggle.build(&t).expanded(!peek).key("activity-toggle"));
    let clock = Clock::of(cx);
    let body = match task {
        Some(task) => work(app, cx, ui, task, clock),
        None => overview(app, cx, ui, bot, clock),
    };
    let column = col()
        .w_full()
        .h_full()
        .child(head)
        .child(ui::hairline(&t))
        // Keyed, so each view starts at its own top.
        .child(col().key(task.map_or("lists", |x| &x.id).to_owned()).w_full().grow(1.0).shrink().min_h(0.0).child(body));
    let out = if peek { row() } else { row().w(inspector::rail_width(app)).max_w_frac(0.45) };
    out
        .role("complementary")
        .label("Activity")
        .h_full()
        .fill(t.background)
        .child(el().w(1.0).h_full().fill(t.border))
        .child(column.grow(1.0).shrink().min_w(0.0))
        .child(inspector::resize_handle(app, &t, "Resize activity"))
}

fn overview(app: &App, cx: &mut Cx<App>, ui: &mut Ui, bot: &Bot, clock: Clock) -> El {
    let t = ui.t.clone();
    let all = app.bots.tasks(&bot.id);
    let timed = routines::of(app, &bot.id);
    let list = if timed.is_empty() {
        vec![empty(&t, &format!("Things {} does on a schedule, like a morning briefing.", bot.name))]
    } else {
        routines::rows(app, cx, ui, &timed)
    };
    let id = bot.id.clone();
    let add = ui::icon_button(&icons::PLUS, "New routine")
        .size(Size::Xs)
        .on_press(move |app: &mut App, tx: &mut Tx| schedules::open_dialog(app, Target::Bot(id.clone()), tx))
        .build(&t)
        .key("new-routine");
    let routines = section(app, ui, "Routines", timed.len(), Some(add), list);

    let list = if all.is_empty() {
        vec![empty(&t, &format!("Longer work {} does in the background.", bot.name))]
    } else {
        // The newest first.
        all.iter().rev().map(|task| task_row(app, &t, task, clock)).collect()
    };
    let tasks = col().key("tasks").w_full().child(section(app, ui, "Tasks", all.len(), None, list));
    col().key("activity-lists").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(col().w_full().pb(8.0).child(routines).child(tasks)).bar(&t)
}

fn section(app: &App, ui: &Ui, title: &'static str, count: usize, action: Option<El>, body: Vec<El>) -> El {
    let toggle = move |app: &mut App, _: &mut Tx| {
        let closed = &mut app.bots.rail.closed;
        if !closed.remove(title) {
            closed.insert(title);
        }
    };
    let count = (count > 0).then(|| count.to_string());
    inspector::section_with(&ui.t, title, count.as_deref(), action, !app.bots.rail.closed.contains(title), toggle, body)
}

fn empty(t: &Theme, words: &str) -> El {
    ui::label(words, LABEL, t.passive).wrap().px(6.0)
}

fn task_row(app: &App, t: &Theme, task: &BotTask, clock: Clock) -> El {
    let id = task.id.clone();
    let line = task.line(clock.now);
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(ui::label(&task.title, LABEL, t.text).truncate().w_full())
        .child(ui::label(&line, CAPTION, t.muted).truncate().w_full());
    let mut open = row()
        .key("open")
        .role("button")
        .label(format!("{}, {line}", task.title))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .py(6.0)
        .pl(18.0)
        .pr(6.0)
        .center_y()
        .focusable(true)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.bots.rail.task = Some(id.clone());
            if app.bots.rail.open {
                set_open(app, true, tx);
            } else {
                read_task(app);
            }
        })
        .child(tasks::mark(t, task))
        .child(words);
    let runs = task.state == "running";
    if !runs {
        open = open.child(ui::glyph(&icons::CHEVRON_RIGHT, 12.0, t.passive));
    }
    let row = edge_row(t, &task.id).child(open);
    if runs { row.child(tasks::stop_button(app, t, task)) } else { row }
}

/// A row that reaches the rail's edges from inside a section's padding.
pub fn edge_row(t: &Theme, key: &str) -> El {
    row().key(key.to_owned()).mx(-12.0).self_stretch().gap(4.0).pr(16.0).center_y().hover(t.hover)
}

/// A task's own conversation: what it was told, what it does, and its result.
fn work(app: &App, cx: &mut Cx<App>, ui: &mut Ui, task: &BotTask, clock: Clock) -> El {
    let t = ui.t.clone();
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(ui::label(&task.title, weight(CONTROL, 500.0), t.text).wrap().role("heading"))
        .child(ui::label(task.line(clock.now), LABEL, t.muted).wrap());
    let mut head = row().w_full().gap(8.0).items_start().px(16.0).pt(16.0).child(row().pt(2.0).child(tasks::mark(&t, task))).child(words);
    if task.state == "running" {
        head = head.child(tasks::stop_button(app, &t, task));
    }
    let mut out = col().w_full().h_full().child(head);
    if let Some(e) = app.data.conversation(&task.id).error {
        out = out.child(ui::error_text(&t, &e).px(16.0).pt(12.0));
    }
    out.child(col().w_full().grow(1.0).shrink().min_h(0.0).child(chat::transcript(app, cx, ui, &task.id)))
}
