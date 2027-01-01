//! Scheduled prompts and bots' routines.

mod api;
mod dates;
mod dialog;
mod page;
mod timing;

use std::collections::HashMap;

use rune::Tx;
use serde::{Deserialize, Serialize};

use crate::app::{App, Feature, MAIN_WINDOW, Notice, Page};
use crate::prefs::Prefs;
use crate::wire::qualify;
use dates::Place;

pub use dialog::open as open_dialog;
pub use page::page;

#[derive(Default)]
pub struct State {
    by_daemon: HashMap<String, Vec<Schedule>>,
    /// All of them, in the daemons' order.
    list: Vec<Schedule>,
    form: dialog::Form,
    deleting: page::Deleting,
    ticking: bool,
}

impl State {
    pub fn new(_prefs: &Prefs) -> Self {
        Self::default()
    }
}

pub const FEATURE: Feature = Feature {
    daemon_ready: |app, daemon, _| {
        // It (re)started: what it had is not current.
        app.schedules.by_daemon.remove(daemon);
        refresh(app, daemon);
    },
    event: |app, event, _| {
        if event.kind.starts_with("schedule_") || event.kind == "project_removed" {
            refresh(app, &event.daemon_id);
        }
    },
    lists: |app, _| {
        let ready = |id: &String| app.data.daemon(id).is_some_and(|d| d.state.is_ready());
        app.schedules.by_daemon.retain(|id, _| ready(id));
        order(app);
    },
    navigated: |app, _| tick(app),
    overlays: |app, _, ui| {
        dialog::view(app, ui);
        page::delete_dialog(app, ui);
    },
    ..Feature::NONE
};

/// A schedule as the daemon sends it (`lib/schedules.ts`), with qualified ids.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    /// `chat`, `code` or `bot`.
    pub kind: Option<String>,
    pub project_id: String,
    pub name: String,
    pub prompt: String,
    pub harness: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub plan_mode: bool,
    pub cron: Option<String>,
    pub run_at: Option<String>,
    pub timezone: String,
    pub session_id: Option<String>,
    pub enabled: bool,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Its latest run, skipped ones included.
    #[serde(skip)]
    pub last_run: Option<ScheduleRun>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScheduleRun {
    /// `started`, `skipped` or `failed`.
    pub status: String,
    pub session_id: Option<String>,
    pub note: Option<String>,
}

impl ScheduleRun {
    fn qualified(mut self, daemon: &str) -> Self {
        self.session_id = self.session_id.filter(|s| !s.is_empty()).map(|s| qualify(daemon, &s));
        self
    }
}

/// What the schedule dialog opens for.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A new one in the current mode, with a project to choose.
    New { project: Option<String> },
    /// One that sends to this chat.
    Chat(String),
    /// A routine of this bot.
    Bot(String),
    Edit(Box<Schedule>),
}

/// Every daemon's schedules, kept current by live changes.
pub fn all(app: &App) -> &[Schedule] {
    &app.schedules.list
}

fn find(app: &App, id: &str) -> Option<Schedule> {
    all(app).iter().find(|s| s.id == id).cloned()
}

fn order(app: &mut App) {
    let s = &app.schedules;
    app.schedules.list = app.data.daemons().iter().filter_map(|d| s.by_daemon.get(&d.id)).flatten().cloned().collect();
}

/// Until every ready daemon's schedules have been read.
fn loading(app: &App) -> bool {
    app.data.daemons.is_none() || app.data.daemons().iter().any(|d| d.state.is_ready() && !app.schedules.by_daemon.contains_key(&d.id))
}

/// Reads a daemon's schedules again.
pub fn refresh(app: &mut App, daemon: &str) {
    let key = |app: &App, id: &str| app.data.daemon(id).and_then(|d| d.state.ready_key());
    let Some(asked) = key(app, daemon) else { return };
    let (id, own) = (daemon.to_owned(), daemon.to_owned());
    app.load(
        format!("schedules:{daemon}"),
        250,
        move |api| api.schedules(&id),
        move |app, res, _| {
            // Stopped or restarted meanwhile: that answer is stale.
            if key(app, &own).as_ref() != Some(&asked) {
                return;
            }
            app.schedules.by_daemon.insert(own, res.unwrap_or_default());
            order(app);
        },
    );
}

/// Draws the page again each minute, so "Today 09:00" turns into "Tomorrow 09:00" on time.
fn tick(app: &mut App) {
    if app.page != Page::Schedules || std::mem::replace(&mut app.schedules.ticking, true) {
        return;
    }
    app.after(60_000, |app, _| {
        app.schedules.ticking = false;
        tick(app);
    });
}

/// "Weekdays at 09:00", for a cron or a one-time schedule.
pub fn describe(s: &Schedule) -> String {
    match timing::describe(s, &Place::here(), dates::now()) {
        (words, Some(cron)) => format!("{words} {cron}"),
        (words, None) => words,
    }
}

/// "Tomorrow 09:00", "Off", "Done".
pub fn next_run_label(s: &Schedule) -> String {
    timing::next_run(s, &Place::here(), dates::now())
}

fn failed(app: &mut App, what: &str, why: &str) {
    app.notice = Some(Notice { error: true, message: format!("Could not {what}: {why}"), fix: None, subject: None });
}

pub fn set_enabled(app: &mut App, id: &str, on: bool, _: &mut Tx) {
    app.notice = None;
    let own = id.to_owned();
    let change = serde_json::Map::from_iter([("enabled".to_owned(), on.into())]);
    app.spawn(
        move |api| api.update_schedule(&own, change),
        move |app, res, _| {
            if let Err(e) = res {
                failed(app, if on { "turn the schedule on" } else { "turn the schedule off" }, &e.message);
            }
        },
    );
}

/// Runs it now, and opens the chat that starts.
pub fn run_now(app: &mut App, id: &str, _: &mut Tx) {
    app.notice = None;
    let Some(s) = find(app, id) else { return };
    app.spawn(
        {
            let id = s.id.clone();
            move |api| api.run_schedule(&id)
        },
        move |app, res, tx| match res {
            Err(e) => failed(app, "run the schedule", &e.message),
            Ok(run) if run.status == "failed" => failed(app, "run the schedule", run.note.as_deref().unwrap_or("the run failed")),
            Ok(run) => {
                if let Some(chat) = run.session_id.filter(|_| s.session_id.is_none()) {
                    app.open_session(&s.project_id, &chat, tx);
                }
            }
        },
    );
}

/// Asks first.
pub fn delete(app: &mut App, id: &str, tx: &mut Tx) {
    if let Some(s) = find(app, id) {
        app.schedules.deleting = page::Deleting::ask(s, tx.window_key().unwrap_or(MAIN_WINDOW));
    }
}

/// The computers a new schedule of plain chats can run on.
fn ready_daemons(app: &App) -> Vec<(String, String)> {
    app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| (d.id.clone(), d.label.clone())).collect()
}

fn daemon_name(app: &App, daemon: &str) -> Option<String> {
    app.data.daemon(daemon).map(|d| d.label.clone())
}
