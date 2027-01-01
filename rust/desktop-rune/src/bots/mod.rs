//! Bots mode: named bots with a lasting chat each, their tasks, memory, plugins and routines.

mod api;
mod avatar;
mod chat;
mod delete;
mod details;
mod fields;
mod grants;
mod list;
mod memory;
mod model;
mod new;
mod page;
mod plugins;
mod rail;
mod routines;
mod rows;
mod tasks;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rune::{Cx, El, KeyEvent, TextEdit, Tx};
use serde_json::json;

use crate::app::{App, Feature, Mode, Page};
use crate::prefs::Prefs;
use crate::ui::Ui;
use crate::wire::{ChangeEvent, SessionView, daemon_of};

pub use model::{Bot, BotTask, is_bot_session};

use model::Selected;

#[derive(Default)]
pub struct State {
    /// Every ready daemon's bots, in the daemons' order.
    bots: Vec<Bot>,
    /// The daemons that have bots: ready, and not from before them.
    hosts: Vec<String>,
    loaded: bool,
    selected: Selected,
    /// The bot whose chat is on screen now, None for another page.
    on_screen: Option<String>,
    /// Each shown bot's tasks, oldest first.
    tasks: HashMap<String, Vec<BotTask>>,
    /// The shown bot's chat as rows.
    shown_rows: RefCell<Option<Rc<chat::Shown>>>,
    /// The conversation last reported as read, and how far.
    read: Option<(String, i64)>,
    list: list::State,
    new: new::State,
    rail: rail::State,
    stops: HashMap<String, tasks::Stop>,
    details: Option<Box<details::Details>>,
    delete: Option<delete::Delete>,
}

impl State {
    pub fn new(_prefs: &Prefs) -> Self {
        Self::default()
    }

    fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|b| b.id == id)
    }

    fn shown(&self) -> Option<&Bot> {
        model::shown(&self.bots, &self.selected)
    }

    fn tasks(&self, bot: &str) -> &[BotTask] {
        self.tasks.get(bot).map_or(&[], Vec::as_slice)
    }
}

pub const FEATURE: Feature = Feature {
    conversation: Feature::NONE.conversation,
    daemon_ready: |app, _, _| refresh(app),
    event: on_event,
    lists: on_lists,
    navigated: |app, tx| settle(app, tx),
    focus: |app, focused, tx| {
        if focused {
            mark_read(app, tx);
        }
    },
    key: on_key,
    overlays: |app, _, ui| {
        if ui.is_main() {
            details::dialog(app, ui);
            delete::dialog(app, ui);
        }
    },
};

// ── What the other features call ──

/// The shown bot's chat, or the page that makes a new one.
pub fn page(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    page::view(app, cx, ui)
}

/// The bot list the sidebar shows in bots mode (`BotsSidebar`).
pub fn sidebar(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    list::view(app, cx, ui)
}

/// Shows a bot in bots mode; None for the page that makes a new one.
pub fn select(app: &mut App, bot: Option<&str>, tx: &mut Tx) {
    if bot.is_none() && app.bots.selected != Selected::New {
        app.bots.new = new::State::default();
    }
    app.bots.selected = bot.map_or(Selected::New, |id| Selected::Bot(id.to_owned()));
    settle(app, tx);
}

/// The chats on screen in bots mode: the shown bot's, and a task's when one is open.
pub fn shown_chats(app: &App) -> Vec<String> {
    let Some(bot) = app.bots.shown() else { return vec![] };
    let task = app.bots.rail.task.clone().filter(|_| rail::is_up(app));
    std::iter::once(bot.id.clone()).chain(task).collect()
}

/// A bot's session. The daemon's chat list leaves bots out, so `data.session` does not have it.
pub fn session<'a>(app: &'a App, chat: &str) -> Option<&'a SessionView> {
    app.bots.bot(chat).map(|b| &b.session)
}

/// What the agent of a bot's chat is called where a chat names its agent; None for other chats.
pub fn agent_name<'a>(app: &'a App, chat: &str) -> Option<&'a str> {
    app.bots.bot(chat).map(|b| b.name.as_str())
}

// ── Keeping current (`useBots`, `useBotTasks`) ──

/// Reads every ready daemon's bots again.
fn refresh(app: &mut App) {
    let ids: Vec<String> = app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| d.id.clone()).collect();
    if ids.is_empty() {
        return;
    }
    app.load(
        "bots",
        250,
        move |api| ids.into_iter().map(|id| { let res = api.bots(&id); (id, res) }).collect::<Vec<_>>(),
        |app, lists, tx| {
            let before = std::mem::take(&mut app.bots.bots);
            app.bots.hosts = lists.iter().filter(|(_, res)| res.is_ok()).map(|(id, _)| id.clone()).collect();
            for (id, res) in lists {
                match res {
                    Ok(bots) => app.bots.bots.extend(bots),
                    Err(e) if e.status == 404 => {}
                    // One that did not answer this time keeps what it had.
                    Err(_) => app.bots.bots.extend(before.iter().filter(|b| daemon_of(&b.id) == id).cloned()),
                }
            }
            app.bots.loaded = true;
            settle(app, tx);
        },
    );
}

fn refresh_tasks(app: &mut App, bot: &str) {
    let (ask, own) = (bot.to_owned(), bot.to_owned());
    app.load(
        format!("bot-tasks:{bot}"),
        500,
        move |api| api.bot_tasks(&ask),
        move |app, res, _| {
            if let Ok(tasks) = res {
                app.bots.tasks.insert(own, tasks);
                app.bots.shown_rows.take();
            }
        },
    );
}

fn on_event(app: &mut App, event: &ChangeEvent, _: &mut Tx) {
    let bots = event.kind.starts_with("bot_");
    let Some(id) = &event.session_id else {
        if bots {
            refresh(app);
        }
        return;
    };
    if bots || (event.kind.starts_with("session_") && is_bot_session(&event.project_id, id)) {
        refresh(app);
    }
    if let Some(shown) = app.bots.on_screen.clone() {
        let works = || app.bots.tasks(&shown).iter().any(|t| t.state == "running" && t.id == *id);
        if if *id == shown { bots } else { works() } {
            refresh_tasks(app, &shown);
        }
    }
    if event.kind == "bot_updated" && app.bots.details.as_ref().is_some_and(|d| d.bot.id == *id) {
        memory::refresh(app);
    }
}

/// A daemon went away: its bots go, as `useBots` lists only the ready ones.
fn on_lists(app: &mut App, tx: &mut Tx) {
    let gone = |app: &App, id: &str| !app.data.daemon_state(id).is_ready();
    if app.bots.hosts.iter().any(|id| gone(app, &format!("{id}:"))) {
        let hosts: Vec<String> = app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| d.id.clone()).collect();
        app.bots.loaded = !hosts.is_empty();
        app.bots.bots.retain(|b| hosts.iter().any(|h| h == daemon_of(&b.id)));
        app.bots.hosts.retain(|h| hosts.contains(h));
        settle(app, tx);
    }
}

/// After anything that can put another bot on screen: reads what that one shows.
fn settle(app: &mut App, tx: &mut Tx) {
    let up = app.mode == Mode::Bots && app.page == Page::Home;
    let shown = app.bots.shown().filter(|_| up).map(|b| b.id.clone());
    if app.bots.on_screen == shown {
        return;
    }
    app.bots.rail.task = None;
    app.bots.on_screen.clone_from(&shown);
    if let Some(id) = shown {
        app.refresh_conversation(&id);
        refresh_tasks(app, &id);
        crate::composer::focus(&id, tx);
    }
}

/// Whether what the bot said is on screen, all of it, and not seen before.
fn unread_to(app: &App, bot: &Bot) -> Option<i64> {
    let c = app.data.conversation(&bot.id).conversation?;
    let running = c.turns.iter().any(|t| t.state == "running");
    (bot.unread && !running && c.latest_sequence > 0).then_some(c.latest_sequence)
}

/// What is on screen is read, once it is all there.
fn mark_read(app: &mut App, tx: &mut Tx) {
    let Some(bot) = app.bots.on_screen.as_ref().and_then(|id| app.bots.bot(id)) else { return };
    let (id, Some(to)) = (bot.id.clone(), unread_to(app, bot)) else { return };
    let read = Some((id.clone(), to));
    if !tx.window_visible() || app.bots.read == read {
        return;
    }
    app.bots.read = read;
    change(app, &id, json!({ "readSequence": to }));
}

/// Changes a bot; the daemon's event brings the list up to date.
fn change(app: &App, bot: &str, changes: serde_json::Value) {
    let id = bot.to_owned();
    app.spawn(
        move |api| api.update_bot(&id, &changes),
        |_, res, _| {
            if let Err(e) = res {
                eprintln!("Could not change the bot: {e}");
            }
        },
    );
}

/// A hidden panel came in on the right, which may be the bot's.
pub fn activity_shown(app: &mut App) {
    rail::read_task(app);
}

/// Whether the activity lies beside a bot's chat.
pub fn rail_open(app: &App) -> bool {
    app.bots.rail.open
}

/// Ctrl+Shift+B shows and hides the rail beside a bot's chat.
fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    let ours = key.is_command('b') && key.mods.shift && !key.mods.alt && app.bots.on_screen.is_some();
    if ours {
        rail::set_open(app, !app.bots.rail.open, tx);
    }
    ours
}

fn edit(text: &str) -> TextEdit {
    TextEdit::new(text.to_owned())
}

/// The names of what is folded away, for a list's sections.
type Closed = HashSet<&'static str>;
