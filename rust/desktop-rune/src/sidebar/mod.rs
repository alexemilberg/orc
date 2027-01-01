//! The sidebar, the command palette, and what can be done to a chat from a list.

mod actions;
mod chats;
pub mod command_list;
mod palette;
mod panel;
mod pulls;
mod rows;
mod search;
mod usage;
mod usage_view;

use std::collections::{BTreeSet, HashMap, HashSet};

use rune::{Cx, El, Tx};

use crate::peek::{self, Side};
use crate::app::{App, Feature, MAIN_WINDOW};
use crate::platform;
use crate::prefs::Prefs;
use crate::theme::{Theme, Tint};
use crate::ui::Ui;
use crate::wire::{LOCAL_DAEMON, SessionView, daemon_of, qualify};

pub use actions::{chat_menu, end_now, set_archived, set_done};
pub use pulls::{icon as pull_icon, line as pull_line};

const EXPANDED: &str = "orc.sidebar.expanded-projects";
const UNSEEN: &str = "orc.sidebar.unseen-chats";

#[derive(Default)]
pub struct State {
    width: f32,
    /// The width when the drag under way began.
    resizing: Option<f32>,
    /// One list of recent chats rather than the project tree.
    flat: bool,
    usage_open: bool,
    /// Projects that show their chats.
    expanded: BTreeSet<String>,
    /// The page's project as last seen; it unfolds when it changes.
    project: Option<String>,
    /// The row under the pointer, and the one with the keyboard's focus: they show their buttons.
    hot: Option<String>,
    focused: Option<String>,
    unseen: BTreeSet<String>,
    statuses: HashMap<String, String>,
    /// Whether the main window can be seen.
    visible: bool,
    ticking: bool,
    usage: usage::Usage,
    pulls: pulls::Refresh,
    palette: palette::Palette,
    ask: Option<actions::Ask>,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        // Ids kept from before there were several daemons have none in front: they were this computer's.
        let ids = |key: &str| -> BTreeSet<String> {
            let all: Vec<String> = prefs.get(key).unwrap_or_default();
            all.into_iter().map(|id| if id.contains(':') { id } else { qualify(LOCAL_DAEMON, &id) }).collect()
        };
        Self {
            width: prefs.get(panel::WIDTH).filter(|w| *w > 0.0).map_or(panel::DEFAULT_WIDTH, panel::clamp),
            flat: prefs.get::<String>(panel::LAYOUT).as_deref() == Some("recent"),
            usage_open: prefs.get(usage_view::OPEN).unwrap_or(true),
            expanded: ids(EXPANDED),
            unseen: ids(UNSEEN),
            visible: true,
            ..Self::default()
        }
    }

    fn is_hot(&self, row: &str) -> bool {
        [&self.hot, &self.focused].into_iter().any(|r| r.as_deref() == Some(row))
    }
}

pub const FEATURE: Feature = Feature {
    lists: |app, tx| {
        forget_removed_projects(app);
        noticed(app, tx);
        if !app.sidebar.ticking {
            app.sidebar.ticking = true;
            tick(app, tx);
        }
    },
    navigated: |app, tx| {
        let project = app.page_project().map(str::to_owned);
        if project != app.sidebar.project {
            if let Some(id) = &project
                && app.sidebar.expanded.insert(id.clone())
            {
                save_expanded(app);
            }
            app.sidebar.project = project;
        }
        noticed(app, tx);
    },
    focus: |app, _, tx| noticed(app, tx),
    key: palette::on_key,
    overlays: |app, cx, ui| {
        actions::overlays(app, ui);
        palette::overlay(app, cx, ui);
    },
    ..Feature::NONE
};

/// The sidebar with its own width, resize handle and edge peek. Empty while hidden.
pub fn view(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    panel::view(app, cx, ui)
}

/// Whether a chat finished a turn the user has not seen (`lib/unseen-chats.ts`).
pub fn is_unseen(app: &App, chat: &str) -> bool {
    app.sidebar.unseen.contains(chat)
}

/// The colours of a chat's row in any list, when there is something to notice. The chat on screen has none.
pub fn row_tint(app: &App, t: &Theme, chat: &SessionView) -> Option<Tint> {
    if app.page_chat() == Some(chat.id.as_str()) { None } else { chats::tint(t, chat, is_unseen(app, &chat.id)) }
}

/// Whether the sidebar shows, in its place or over the page.
fn on_screen(app: &App) -> bool {
    app.sidebar_open || peek::shown(app, Side::Left, MAIN_WINDOW)
}

/// Shows or hides the sidebar in its place, which ends a peek.
fn toggle(app: &mut App) {
    app.toggle_sidebar();
    peek::clear(app, Side::Left);
}

/// Something the sidebar opened is up, or its edge is being dragged.
pub fn busy(app: &App) -> bool {
    actions::asking(app) || palette::is_open(app) || app.sidebar.resizing.is_some()
}

/// What follows from a list, a page or the window's focus having changed.
pub fn noticed(app: &mut App, tx: &mut Tx) {
    if !tx.window_key().is_some_and(|k| k.starts_with("chat:")) {
        app.sidebar.visible = tx.window_visible();
    }
    mark_unseen(app);
    usage::keep_current(app);
    pulls::refresh(app);
}

fn tick(app: &mut App, tx: &mut Tx) {
    noticed(app, tx);
    app.after(15_000, tick);
}

fn mark_unseen(app: &mut App) {
    // An empty list is one still loading: the marks stay until chats arrive.
    if app.data.sessions.is_empty() {
        return;
    }
    let mut on_screen: HashSet<String> = platform::chat_windows(app).into_iter().collect();
    on_screen.extend(app.page_chat().map(str::to_owned));
    let s = &app.sidebar;
    let next = chats::next_unseen(&s.unseen, &s.statuses, &app.data.sessions, &on_screen);
    app.sidebar.statuses = app.data.sessions.iter().map(|s| (s.id.clone(), s.status.clone())).collect();
    if next != app.sidebar.unseen {
        app.prefs.set(UNSEEN, &next);
        app.sidebar.unseen = next;
    }
}

fn save_expanded(app: &mut App) {
    app.prefs.set(EXPANDED, &app.sidebar.expanded);
}

/// Only for a daemon whose list has loaded: the empty list of one that is down would forget them all.
fn forget_removed_projects(app: &mut App) {
    let data = &app.data;
    let complete = |id: &str| data.by_daemon.get(daemon_of(id)).is_some_and(|l| !l.loading && l.error.is_none());
    let before = app.sidebar.expanded.len();
    app.sidebar.expanded.retain(|id| data.project(id).is_some() || !complete(id));
    if app.sidebar.expanded.len() != before {
        save_expanded(app);
    }
}

fn toggle_project(app: &mut App, id: &str) {
    if !app.sidebar.expanded.remove(id) {
        app.sidebar.expanded.insert(id.to_owned());
    }
    save_expanded(app);
}
