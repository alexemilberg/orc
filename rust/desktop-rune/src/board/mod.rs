//! The board, app-wide: every idea and every coding chat, in lanes (`BoardPage.tsx`). An idea waits in Ideas until it is
//! dragged to Started or its Start button pressed, which starts a chat from it. Moving a chat's card does what the
//! chat's own buttons do: Done marks it done, Won't do archives it, Started takes either back.

mod cards;
mod clean_up;
mod dialog;
mod ideas;
mod lanes;
mod time;
mod view;

use std::collections::{HashMap, HashSet};

use rune::Tx;

use crate::app::{App, Feature};
use crate::composer::{self, NewChat};
use crate::prefs::Prefs;
use crate::sidebar;
use ideas::{Closed, Idea, Lane};
use lanes::Card;

pub use view::page;

const WONT_DO_OPEN: &str = "orc.board.wontDoOpen";

/// Where a dragged card would land: in Ideas in front of an idea (None: at the end), or on another lane.
#[derive(Clone, Debug, PartialEq)]
struct Drop {
    lane: Lane,
    before: Option<String>,
}

#[derive(Default)]
pub struct State {
    ideas: Vec<Idea>,
    wont_do_open: bool,
    /// The key of the card being dragged.
    dragged: Option<String>,
    drop: Option<Drop>,
    dialog: Option<dialog::IdeaDialog>,
    clean_up: Option<clean_up::CleanUp>,
    /// The project a new idea starts with: the one picked for the last new idea.
    last_project: Option<String>,
    /// Ideas whose chat is being started, and why the last try of others failed.
    starting: HashSet<String>,
    errors: HashMap<String, String>,
    ticking: bool,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self { ideas: ideas::read(prefs), wont_do_open: prefs.get(WONT_DO_OPEN).unwrap_or(false), ..Self::default() }
    }
}

pub const FEATURE: Feature = Feature {
    lists: |app, _| {
        prune(app);
        if !std::mem::replace(&mut app.board.ticking, true) {
            tick(app);
        }
    },
    navigated: |app, _| {
        let s = &mut app.board;
        (s.dragged, s.drop, s.dialog, s.clean_up) = (None, None, None, None);
    },
    overlays: |app, _, ui| {
        if ui.is_main() {
            dialog::show(app, ui);
            clean_up::show(app, ui);
        }
    },
    ..Feature::NONE
};

/// An idea's chat started.
pub fn idea_started(app: &mut App, idea: &str, chat: &str, _tx: &mut Tx) {
    let project = app.data.session(chat).map(|s| s.project_id.clone());
    change_ideas(app, |list| ideas::mark_started(list, idea, project, chat, now()));
}

fn now() -> String {
    time::iso(time::now_ms())
}

fn change_ideas(app: &mut App, change: impl FnOnce(&mut Vec<Idea>)) {
    change(&mut app.board.ideas);
    app.prefs.set(ideas::KEY, &app.board.ideas);
}

/// Deletes the ideas the board no longer needs, and learns the project of an idea whose chat was not listed when it started.
fn prune(app: &mut App) {
    let chats = &app.data.sessions;
    let ended: HashSet<&str> = chats.iter().filter(|s| s.is_terminated).map(|s| s.id.as_str()).collect();
    let mut kept = app.board.ideas.clone();
    let now = time::now_ms();
    kept.retain(|i| !lanes::is_stale(i, &ended, now));
    for i in &mut kept {
        if let Some(s) = i.session_id.as_deref().and_then(|id| app.data.session(id)) {
            i.project_id = Some(s.project_id.clone());
        }
    }
    if kept != app.board.ideas {
        change_ideas(app, |list| *list = kept);
    }
}

/// Once a minute: ideas expire, and the time left before a chat ends counts down.
fn tick(app: &App) {
    app.after(60_000, |app, _| {
        prune(app);
        tick(app);
    });
}

fn idea<'a>(app: &'a App, id: &str) -> Option<&'a Idea> {
    app.board.ideas.iter().find(|i| i.id == id)
}

/// The card with this key, as `Card::key` makes it.
fn card<'a>(app: &'a App, key: &str) -> Option<Card<'a>> {
    match key.split_once(':')? {
        ("idea", id) => idea(app, id).map(Card::Idea),
        (_, id) => {
            let from = app.board.ideas.iter().find(|i| i.session_id.as_deref() == Some(id));
            app.data.session(id).map(|s| Card::Chat(s, from))
        }
    }
}

/// Starts the idea's chat in its project. Without one (or when it is gone) the new-chat dialog asks, with the idea already written.
fn start(app: &mut App, id: &str, tx: &mut Tx) {
    if app.board.starting.contains(id) {
        return;
    }
    app.board.errors.remove(id);
    let Some(i) = idea(app, id).cloned() else { return };
    let Some(project) = i.project_id.clone().filter(|p| app.data.project(p).is_some_and(|p| !p.folder_missing)) else {
        composer::open_new_chat(app, NewChat { project: i.project_id, prompt: Some(i.text), idea: Some(i.id) }, tx);
        return;
    };
    app.board.starting.insert(i.id.clone());
    composer::start_chat(app, &project.clone(), &i.text, move |app, res, _| {
        app.board.starting.remove(&i.id);
        match res {
            Ok(chat) => change_ideas(app, |list| ideas::mark_started(list, &i.id, Some(project), &chat, now())),
            Err(e) => drop(app.board.errors.insert(i.id, e)),
        }
    });
}

/// Back to Started: takes back Done and unarchives, whichever is set (older chats can have both).
fn reopen_chat(app: &mut App, id: &str, tx: &mut Tx) {
    let Some((done, archived)) = app.data.session(id).map(|s| (s.ends_at.is_some(), s.done_at.is_some())) else { return };
    if done {
        sidebar::set_done(app, id, false, tx);
    }
    if archived {
        sidebar::set_archived(app, id, false, tx);
    }
}

/// Moves a card to a lane, doing what that means for it.
fn move_to(app: &mut App, key: &str, drop: Drop, tx: &mut Tx) {
    let Some(found) = card(app, key).filter(|c| c.can_drop(drop.lane)) else { return };
    match found {
        Card::Idea(i) => {
            let id = i.id.clone();
            match drop.lane {
                Lane::Ideas => change_ideas(app, |list| {
                    ideas::reopen(list, &id);
                    ideas::move_before(list, &id, drop.before.as_deref());
                }),
                Lane::Started => start(app, &id, tx),
                Lane::Done => change_ideas(app, |list| ideas::close(list, &id, Closed::Done, now())),
                Lane::WontDo => change_ideas(app, |list| ideas::close(list, &id, Closed::WontDo, now())),
            }
        }
        Card::Chat(s, _) => {
            let id = s.id.clone();
            match drop.lane {
                Lane::Done => sidebar::set_done(app, &id, true, tx),
                Lane::WontDo => sidebar::set_archived(app, &id, true, tx),
                _ => reopen_chat(app, &id, tx),
            }
        }
    }
}

fn toggle_wont_do(app: &mut App) {
    app.board.wont_do_open ^= true;
    app.prefs.set(WONT_DO_OPEN, app.board.wont_do_open);
}
