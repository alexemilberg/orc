//! One chat: its page, transcript, approvals and tabs (`ChatPage.tsx`).

pub mod agent;
pub mod file_ref;
pub mod files;
mod images;
pub mod markdown;
mod page;
mod questions;
pub mod rows;
pub mod sub_agents;
mod tab_strip;
pub mod tabs;
pub mod timeline;
mod transcript;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rune::{Cx, El, KeyEvent, Tx};
use serde_json::Value;

use crate::app::{App, Feature};
use crate::composer;
use crate::inspector;
use crate::prefs::Prefs;
use crate::ui::Ui;
use crate::wire::{Activity, SessionView};

#[allow(unused_imports, reason = "the composer calls it when it sends images")]
pub use images::remember_sent as remember_sent_images;
pub use transcript::viewport_key;

/// A permission or question request being decided, by `<chat>/<activity>`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Deciding {
    /// The option on its way to the daemon.
    option: Option<String>,
    error: Option<String>,
}

/// The step a jump just brought into view, marked until it fades.
struct Flash {
    chat: String,
    activity: String,
    /// Tells two jumps to the same step apart.
    turn: u64,
}

#[derive(Default)]
pub struct State {
    tabs: HashMap<String, tabs::ChatTabs>,
    /// Rows that show what is under them, by `<chat>/<row>`.
    open: HashSet<String>,
    shown: RefCell<HashMap<String, Rc<transcript::Shown>>>,
    /// The sub-agent in each chat's agent tab, by its id.
    agents: RefCell<HashMap<String, (String, Rc<transcript::Shown>)>>,
    deciding: HashMap<String, Deciding>,
    drafts: HashMap<String, questions::Drafts>,
    flash: Option<Flash>,
    code: Rc<markdown::Code>,
    images: images::Images,
    /// Why something the header or a note was asked to do failed, by chat.
    errors: HashMap<String, String>,
    folder_errors: HashMap<String, String>,
    /// Bumped with every change here that a row shows, so unchanged rows can be kept.
    revision: u64,
}

impl State {
    pub fn new(_prefs: &Prefs) -> Self {
        Self::default()
    }

    pub fn is_open(&self, chat: &str, row: &str) -> bool {
        self.open.contains(&format!("{chat}/{row}"))
    }

    fn toggle(&mut self, chat: &str, row: &str) {
        let key = format!("{chat}/{row}");
        if !self.open.remove(&key) {
            self.open.insert(key);
        }
        self.revision += 1;
    }

    fn set_open(&mut self, chat: &str, row: &str) {
        self.open.insert(format!("{chat}/{row}"));
        self.revision += 1;
    }
}

pub const FEATURE: Feature = Feature { navigated, key, overlays: images::lightbox, ..Feature::NONE };

fn navigated(app: &mut App, _tx: &mut Tx) {
    let shown = app.shown_chats();
    app.chat.shown.borrow_mut().retain(|id, _| shown.contains(id));
    app.chat.agents.borrow_mut().retain(|id, _| shown.contains(id));
    app.chat.errors.retain(|id, _| shown.contains(id));
    app.chat.folder_errors.retain(|id, _| shown.contains(id));
}

/// Ctrl+Shift+B shows or hides the details rail of the window's chat.
fn key(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !(key.is_command('b') && key.mods.shift && !key.mods.alt) {
        return false;
    }
    let own = tx.window_key().and_then(|w| w.strip_prefix("chat:")).map(str::to_owned);
    let Some(id) = own.or_else(|| app.page_chat().map(str::to_owned)) else { return false };
    if app.data.session(&id).is_none_or(SessionView::is_plain) {
        return false;
    }
    inspector::toggle_rail(app, &id);
    true
}

/// The whole page: header, tabs, transcript, composer, and the details rail beside it.
pub fn page(app: &App, cx: &mut Cx<App>, ui: &mut Ui, id: &str) -> El {
    page::view(app, cx, ui, id)
}

/// The transcript alone, as a scrolling column, for bots and their tasks. A bot's chat reads as
/// messages between two people; a task's as a chat, without the list of changed files.
pub fn transcript(app: &App, _cx: &mut Cx<App>, ui: &mut Ui, id: &str) -> El {
    let bot = app.data.session(id).is_some_and(|s| crate::bots::is_bot_session(&s.project_id, id));
    transcript::view(app, ui, id, if bot { rows::Look::Bot } else { rows::Look::Task })
}

/// The chat's open tabs; `tabs::*` change them.
pub fn tabs_of(app: &App, chat: &str) -> tabs::ChatTabs {
    app.chat.tabs.get(chat).cloned().unwrap_or_default()
}

/// Shows a file, a file's diff, a commit or a sub-agent in the chat's tabs.
pub fn open_tab(app: &mut App, chat: &str, tab: tabs::Tab, _tx: &mut Tx) {
    app.chat.tabs.entry(chat.to_owned()).or_default().show(tab);
}

/// Shows a file a reply or a list names, at a line when it gives one.
pub fn view_file(app: &mut App, chat: &str, path: &str, line: Option<u32>, tx: &mut Tx) {
    let root = app.data.session(chat).and_then(|s| s.folder().map(str::to_owned));
    let mut display = files::display_path(path, root.as_deref());
    while let Some(rest) = display.strip_prefix("./") {
        display = rest.to_owned();
    }
    open_tab(app, chat, tabs::Tab::File { path: path.to_owned(), display, line }, tx);
}

/// Shows what a turn did to a file.
fn view_turn_diff(app: &mut App, chat: &str, path: &str, turn: &str, tx: &mut Tx) {
    let root = app.data.session(chat).and_then(|s| s.folder().map(str::to_owned));
    let number = app.data.conversation(chat).conversation.and_then(|c| c.turns.iter().position(|t| t.id == turn));
    let tab = tabs::Tab::Diff {
        path: path.to_owned(),
        display: files::display_path(path, root.as_deref()),
        turn: number.map(|n| (turn.to_owned(), n + 1)),
        uncommitted: false,
    };
    open_tab(app, chat, tab, tx);
}

fn select_tab(app: &mut App, chat: &str, key: Option<&str>) {
    app.chat.tabs.entry(chat.to_owned()).or_default().select(key);
}

fn close_tab(app: &mut App, chat: &str, key: &str) {
    app.chat.tabs.entry(chat.to_owned()).or_default().close(key);
}

/// Brings a step of the transcript into view and marks it for a moment.
pub fn jump_to(app: &mut App, chat: &str, activity: &str, tx: &mut Tx) {
    select_tab(app, chat, None);
    transcript::jump(app, chat, activity, tx);
}

/// Shows an error over the chat until it is dismissed, or clears it: why "Open in" failed.
pub fn show_error(app: &mut App, chat: &str, message: Option<&str>) {
    match message {
        Some(m) => app.chat.errors.insert(chat.to_owned(), m.to_owned()),
        None => app.chat.errors.remove(chat),
    };
}

/// What the chat's agent is called where the app speaks of it.
fn agent_name(s: &SessionView) -> String {
    if crate::bots::is_bot_session(&s.project_id, &s.id) {
        return s.title();
    }
    match composer::harness_name(&s.harness) {
        "" | "Claude Code" if s.is_plain() => "Claude".into(),
        "" => "Claude Code".into(),
        name => name.to_owned(),
    }
}

/// A request waiting for the user, as its buttons need it.
#[derive(Clone)]
struct Request {
    chat: String,
    activity: String,
    id: String,
}

impl Request {
    fn new(chat: &str, a: &Activity) -> Self {
        Self { chat: chat.to_owned(), activity: a.id.clone(), id: a.request_id.clone().unwrap_or_default() }
    }

    fn key(&self) -> String {
        format!("{}/{}", self.chat, self.activity)
    }
}

/// Sends a decision on a request, with the answers when it asked questions.
fn decide(app: &mut App, request: &Request, option: &str, answers: Option<Value>) {
    let key = request.key();
    if request.id.is_empty() || app.chat.deciding.get(&key).is_some_and(|d| d.option.is_some()) {
        return;
    }
    app.chat.deciding.insert(key.clone(), Deciding { option: Some(option.to_owned()), error: None });
    app.chat.revision += 1;
    let (request, option) = (request.clone(), option.to_owned());
    app.spawn(
        move |api| api.resolve_approval(&request.chat, &request.id, &option, answers),
        move |app, res, _| {
            if let Err(e) = res {
                app.chat.deciding.insert(key, Deciding { option: None, error: Some(e.message) });
                app.chat.revision += 1;
            }
        },
    );
}

/// Opens the folder a finished chat left behind.
fn open_folder(app: &mut App, chat: &str, folder: &str, tx: &mut Tx) {
    app.chat.folder_errors.remove(chat);
    if tx.open_path(folder).is_err() {
        app.chat.folder_errors.insert(chat.to_owned(), "Could not open the folder.".into());
    }
}
