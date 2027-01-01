//! The details rail beside a chat, and the files, diffs and commits its tabs show.

mod activity;
mod box_tabs;
mod changes;
mod code;
mod code_look;
mod commit;
mod diff;
mod document;
mod edge;
mod file;
mod file_icon_data;
mod file_rules;
mod files;
mod fonts;
mod icons;
mod image;
mod line_diff;
mod markdown_file;
mod model;
mod overview;
mod parts;
mod pull_words;
mod pulls;
mod rail;
mod rail_prefs;
mod settings_view;
mod sheet;
pub mod time;
mod tree;
mod workspace;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rune::{Cx, El, Tx};
use serde_json::Value;

use crate::peek::{self, Side};
use crate::app::{App, Feature};
use crate::chat::{self, tabs::Tab};
use crate::composer::Over;
use crate::prefs::Prefs;
use crate::ui::Ui;
use crate::wire::{Conversation, SessionView};

use code_look::{Choice, Look};
use rail_prefs::{Rail, RailPrefs};

pub use pulls::pull_icon;
#[allow(unused_imports, reason = "called by the bots")]
pub use edge::resize_handle;
#[allow(unused_imports, reason = "called by the bots")]
pub use rail::section_with;
pub use settings_view::view as code_view_settings;

/// What a chat's tabs show, as last read.
#[derive(Default)]
struct Docs {
    diff: diff::Doc,
    file: file::Doc,
    commit: commit::Doc,
}

#[derive(Default)]
pub struct State {
    rails: RailPrefs,
    /// The rail's own reads and choices, by chat.
    chats: HashMap<String, rail::Chat>,
    /// The tab open over each chat's message box, and what those tabs say.
    box_tabs: HashMap<String, box_tabs::BoxTab>,
    facts: RefCell<HashMap<String, Rc<box_tabs::Facts>>>,
    docs: HashMap<String, Docs>,
    /// How far each tab was scrolled.
    places: HashMap<String, (f32, f32)>,
    /// Edits to markdown files not saved yet, by chat and file.
    drafts: HashMap<String, markdown_file::Draft>,
    /// Files saved here, by chat: git may say something else after.
    /// A rail is being resized: a peeking one stays.
    resizing: bool,
    saves: HashMap<String, u64>,
    choice: Choice,
    markdown_view: file_rules::View,
    /// None until the settings asked for them.
    fonts: Option<Vec<String>>,
    /// The copy button that shows its check, and how many copies there were.
    copied: Option<String>,
    copies: u64,
    images: Option<rune::ImageCache>,
    /// The images markdown files show, by chat and path; None for one that is not there.
    pictures: HashMap<String, Option<rune::Image>>,
    version: u64,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            rails: RailPrefs::read(&prefs.get::<Value>(rail_prefs::KEY).unwrap_or_default(), time::now_ms()),
            choice: Choice::read(prefs),
            markdown_view: file_rules::View::read(prefs),
            ..Self::default()
        }
    }

    fn docs(&mut self, chat: &str) -> &mut Docs {
        self.docs.entry(chat.to_owned()).or_default()
    }

    fn next_version(&mut self) -> u64 {
        self.version += 1;
        self.version
    }

    fn look(&self, ui: &Ui) -> Rc<Look> {
        Rc::new(Look::new(&ui.t, &self.choice))
    }

    /// Changes when the agent, or a save here, may have changed the worktree.
    fn work_key(&self, chat: &str, c: Option<&Conversation>) -> u64 {
        model::work_key(c).wrapping_add(self.saves.get(chat).copied().unwrap_or_default())
    }
}

pub const FEATURE: Feature = Feature {
    navigated: |app, _| {
        let shown = app.shown_chats();
        app.inspector.facts.borrow_mut().retain(|chat, _| shown.contains(chat));
        // Keep what is on screen and a few more, for going back and forth.
        if app.inspector.docs.len() > 8 {
            app.inspector.docs.retain(|chat, _| shown.contains(chat));
        }
    },
    focus: |app, focused, _| {
        if focused {
            // The user may have used git elsewhere.
            rail::refresh_shown(app);
        }
    },
    ..Feature::NONE
};

fn created_at<'a>(app: &'a App, chat: &str) -> &'a str {
    app.data.session(chat).map_or("", |s| &s.created_at)
}

fn rail_of(app: &App, chat: &str) -> Rail {
    app.inspector.rails.rail(chat, created_at(app, chat))
}

fn set_rail(app: &mut App, chat: &str, change: impl FnOnce(&mut Rail)) {
    let mut rail = rail_of(app, chat);
    change(&mut rail);
    let created = created_at(app, chat).to_owned();
    app.inspector.rails.remember(chat, &created, rail);
    save_rails(app);
}

fn save_rails(app: &mut App) {
    app.prefs.set(rail_prefs::KEY, app.inspector.rails.write());
}

/// The rail (`ChatInspector`), with its own width and the handle that changes it. While it is closed, nothing but
/// the band at the edge that slides it in; put it last in the row it closes, which must reach the window's edge.
pub fn rail(app: &App, cx: &mut Cx<App>, ui: &mut Ui, chat: &str) -> El {
    rail::view(app, cx, ui, chat)
}

/// Whether the rail stands beside the chat. A plain chat has none.
pub fn rail_open(app: &App, chat: &str) -> bool {
    has_rail(app, chat) && rail_of(app, chat).open
}

fn has_rail(app: &App, chat: &str) -> bool {
    app.data.session(chat).is_some_and(|s| !s.is_plain())
}

/// The tabs on a chat's message box, for what the rail tells and what runs now.
pub fn box_tabs(app: &App, cx: &Cx<App>, ui: &Ui, s: &SessionView) -> Option<Over> {
    box_tabs::view(app, cx, ui, s)
}

pub fn toggle_rail(app: &mut App, chat: &str) {
    if has_rail(app, chat) {
        set_rail(app, chat, |r| r.open = !r.open);
        peek::clear(app, Side::Right);
    }
}

/// How wide the rails are: the chats' details and the bots' activity share one width, which `resize_handle` changes.
pub fn rail_width(app: &App) -> f32 {
    app.inspector.rails.width
}

/// Whether a rail's width is being dragged, when a peeking one should stay.
pub fn resizing(app: &App) -> bool {
    app.inspector.resizing
}

/// What a chat's file, diff, commit or agent tab shows.
pub fn tab_view(app: &App, cx: &mut Cx<App>, ui: &mut Ui, chat: &str, tab: &Tab) -> El {
    match tab {
        Tab::Diff { .. } => diff::view(app, ui, chat, tab),
        Tab::Commit { .. } => commit::view(app, ui, chat, tab),
        Tab::File { .. } => file::view(app, ui, chat, tab),
        Tab::Agent { id, .. } => chat::agent::view(app, cx, ui, chat, id),
    }
}

/// Opens a file of a chat's worktree in its tabs, at a line. `path` may be absolute.
pub fn open_file(app: &mut App, chat: &str, path: &str, line: Option<u32>, tx: &mut Tx) {
    app.inspector.docs(chat).file.goes_to_line();
    chat::view_file(app, chat, path, line, tx);
}
