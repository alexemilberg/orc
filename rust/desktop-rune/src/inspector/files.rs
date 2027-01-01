//! The rail's Files view: the worktree's files as a tree, without those git ignores (`FilesPanel.tsx`).

use std::collections::HashSet;
use std::rc::Rc;

use rune::{El, KeyEvent, Tx, col, row};

use crate::app::App;
use crate::chat::{self, tabs::Tab};
use crate::theme::{LABEL, Theme};
use crate::ui::{Ui, label, loading};

use super::parts::{effect, empty, rail_problem};
use super::rail::state;
use super::tree::{self, Move, Row};
use super::workspace::{Files, git_error};
use super::{icons, open_file};

const ROW: f32 = 28.0;

#[derive(Default)]
pub struct Read {
    files: Option<Files>,
    error: Option<String>,
    open: HashSet<String>,
    /// The file the folders were last opened for: once, so the reader can still close them.
    revealed: Option<String>,
    focused: Option<String>,
    /// The rows on show, and a number that changes with them.
    rows: Rc<Vec<Row>>,
    version: u64,
}

impl Read {
    fn lay_out(&mut self) {
        self.rows = Rc::new(tree::rows(self.files.as_ref().map_or(&[], |f| &f.files), &self.open));
        self.version += 1;
    }

    fn toggle(&mut self, path: &str) {
        if !self.open.remove(path) {
            self.open.insert(path.to_owned());
        }
        self.lay_out();
    }
}

pub fn load(app: &mut App, chat: &str) {
    let (id, own) = (chat.to_owned(), chat.to_owned());
    app.load(format!("files:{chat}"), 1000, move |api| api.workspace_files(&id), move |app, res, _| {
        let read = &mut state(app, &own).files;
        (read.files, read.error) = match res {
            Ok(files) => (Some(files), None),
            Err(e) => (None, Some(git_error(&e))),
        };
        read.lay_out();
    });
}

/// The file on show in the chat's tabs, else the one its file tab holds.
fn current(app: &App, chat: &str) -> Option<String> {
    let tabs = chat::tabs_of(app, chat);
    let file = || tabs.tabs.iter().find(|t| matches!(t, Tab::File { .. }));
    match tabs.active_tab().filter(|t| !matches!(t, Tab::Commit { .. } | Tab::Agent { .. })).or_else(file)? {
        Tab::Diff { display, .. } | Tab::File { display, .. } => Some(display.clone()),
        Tab::Commit { .. } | Tab::Agent { .. } => None,
    }
}

fn row_key(path: &str) -> String {
    format!("tree {path}")
}

fn reveal(app: &mut App, chat: &str, path: &str, tx: &mut Tx) {
    let read = &mut state(app, chat).files;
    if read.revealed.as_deref() != Some(path) {
        read.revealed = Some(path.to_owned());
        read.open.extend(tree::parents(path).map(str::to_owned));
        read.lay_out();
    }
    if read.rows.iter().any(|r| r.path == path) {
        tx.scroll_into_view(row_key(path));
    }
}

fn press(app: &mut App, chat: &str, path: &str, tx: &mut Tx) {
    let read = &mut state(app, chat).files;
    if read.rows.iter().any(|r| r.path == path && r.open.is_some()) {
        read.toggle(path);
    } else {
        open_file(app, chat, path, None, tx);
    }
}

fn key(app: &mut App, chat: &str, e: &KeyEvent, tx: &mut Tx) -> bool {
    if e.mods != rune::Mods::default() {
        return false;
    }
    let read = &mut state(app, chat).files;
    let Some(at) = read.rows.iter().position(|r| Some(&r.path) == read.focused.as_ref()) else { return false };
    match tree::key(&read.rows, at, &e.key) {
        Some(Move::Focus(to)) => {
            let next = row_key(&read.rows[to].path);
            tx.scroll_into_view(next.clone());
            tx.focus_when_shown(next, true);
        }
        Some(Move::Toggle) => {
            let path = read.rows[at].path.clone();
            read.toggle(&path);
        }
        None => return false,
    }
    true
}

/// `live`: the rail is in view; nothing is read until then.
pub fn view(app: &App, ui: &Ui, chat: &str, live: bool) -> Vec<El> {
    let t = &ui.t;
    let mut out = Vec::new();
    let read = app.inspector.chats.get(chat).map(|c| &c.files);
    let current = current(app, chat);
    if live {
        let conversation = app.data.conversation(chat).conversation;
        let work = app.inspector.work_key(chat, conversation.as_deref());
        let place = app.data.session(chat).and_then(|s| s.workspace.as_ref()).map_or("", |w| &w.state);
        let id = chat.to_owned();
        out.push(effect(format!("files {chat} {work} {place}"), move |app, _| load(app, &id)));
        if let Some(path) = current.clone().filter(|_| read.is_some_and(|r| r.files.is_some())) {
            let id = chat.to_owned();
            out.push(effect(format!("reveal {chat} {path}"), move |app, tx| reveal(app, &id, &path, tx)));
        }
    }
    if let Some(error) = read.and_then(|r| r.error.as_deref()) {
        out.push(rail_problem(t, error).px(16.0).py(6.0));
        return out;
    }
    let Some((read, files)) = read.and_then(|r| Some((r, r.files.as_ref()?))) else {
        out.push(loading(t, "Reading the files").role("status").px(16.0).py(6.0));
        return out;
    };
    if read.rows.is_empty() {
        out.push(empty(t, "There are no files yet.").px(12.0));
    }
    // One row takes Tab; the arrow keys move between them.
    let shown = |path: &&String| read.rows.iter().any(|r| r.path == **path);
    let stop = read.focused.as_ref().filter(shown).or(current.as_ref().filter(shown)).or(read.rows.first().map(|r| &r.path)).cloned();
    let (rows, names) = (read.rows.clone(), read.rows.clone());
    let (theme, id, own) = (t.clone(), chat.to_owned(), chat.to_owned());
    let version = (read.version, current.clone(), stop.clone(), t.dark);
    out.push(
        col()
            .key("tree")
            .role("tree")
            .label("Files")
            .w_full()
            .on_key(move |app: &mut App, e, tx| key(app, &own, e, tx))
            .virtual_rows(rows.len(), ROW, move |_: &App, i| row_key(&names[i].path).into(), move |_: &App, i| {
                let r = &rows[i];
                node(&theme, &id, r, current.as_ref() == Some(&r.path), stop.as_ref() == Some(&r.path))
            })
            .virtual_rows_version(version),
    );
    if files.files_total > files.files.len() {
        out.push(label(format!("and {} more files, not listed", files.files_total - files.files.len()), LABEL, t.passive).px(12.0).pt(4.0));
    }
    out
}

fn node(t: &Theme, chat: &str, r: &Row, current: bool, stop: bool) -> El {
    let (id, path) = (chat.to_owned(), r.path.clone());
    let (own, focused) = (chat.to_owned(), r.path.clone());
    let mut out = row()
        .key(row_key(&r.path))
        .role("treeitem")
        .label(r.name.clone())
        .level(r.level as u32)
        .help(r.path.clone())
        .w_full()
        .h(ROW)
        .pl(12.0 + (r.level - 1) as f32 * 12.0)
        .pr(12.0)
        .gap(6.0)
        .center_y()
        .focusable(true)
        .hover(if current { t.active } else { t.hover })
        .on_press(move |app: &mut App, tx: &mut Tx| press(app, &id, &path, tx))
        .on_focus_change(move |app: &mut App, on, _| {
            if on {
                state(app, &own).files.focused = Some(focused.clone());
            }
        })
        .child(match r.open {
            Some(open) => icons::folder(t, open, 14.0),
            None => icons::file(t, &r.path, 14.0),
        })
        .child(label(&r.name, LABEL, t.text).truncate().shrink());
    if let Some(open) = r.open {
        out = out.expanded(open);
    }
    if current {
        out = out.fill(t.active).current(rune::Current::True);
    }
    if stop { out } else { out.tab_index(-1) }
}
