//! The rail's Changes view: the chat's pull requests, then what git says rather than the agent's edits: the
//! worktree's uncommitted files, and the commits its base branch does not have, which a pull request would list
//! (`ChangesPanel.tsx`).

use rune::{El, Tx, col, row};

use crate::app::App;
use crate::chat::{self, files::status_mark, tabs::Tab};
use crate::theme::{CAPTION, LABEL, Theme};
use crate::ui::{Ui, label, loading};

use super::parts::{change_counts, effect, empty, file_path, list_row, rail_problem};
use super::rail::{own_section, state, wide};
use super::rail_prefs::{Rail, Section};
use super::workspace::{Git, GitCommit, GitFile, base_label, git_error, short_sha};
use super::{pulls, time};

/// What git last said of a chat's worktree.
#[derive(Default)]
pub struct Read {
    git: Option<Git>,
    error: Option<String>,
}

pub fn load(app: &mut App, chat: &str) {
    let (id, own) = (chat.to_owned(), chat.to_owned());
    app.load(format!("git:{chat}"), 1000, move |api| api.workspace_git(&id), move |app, res, _| {
        state(app, &own).git = match res {
            Ok(git) => Read { git: Some(git), error: None },
            Err(e) => Read { git: None, error: Some(git_error(&e)) },
        };
    });
}

/// `live`: the rail is in view. Until then git and the code hosts are left alone.
pub fn view(app: &App, ui: &Ui, chat: &str, rail: &Rail, live: bool) -> Vec<El> {
    let t = &ui.t;
    let mut out = Vec::new();
    if live {
        let conversation = app.data.conversation(chat).conversation;
        let work = app.inspector.work_key(chat, conversation.as_deref());
        let place = app.data.session(chat).and_then(|s| s.workspace.as_ref()).map_or("", |w| &w.state);
        let (id, own) = (chat.to_owned(), chat.to_owned());
        out.push(effect(format!("git {chat} {work} {place}"), move |app, _| load(app, &id)));
        out.push(effect(format!("pulls {chat} {work}"), move |app, _| pulls::shown(app, &own)));
    }
    out.push(pulls::view(app, t, chat, rail));

    let read = app.inspector.chats.get(chat).map(|c| &c.git);
    if let Some(error) = read.and_then(|r| r.error.as_deref()) {
        out.push(rail_problem(t, error).px(16.0).py(6.0));
        return out;
    }
    let Some(git) = read.and_then(|r| r.git.as_ref()) else {
        out.push(loading(t, "Reading git").role("status").px(16.0).py(6.0));
        return out;
    };
    let count = |n: usize| (n > 0).then(|| n.to_string());
    out.push(own_section(t, chat, rail, Section::Uncommitted, "Uncommitted", count(git.files_total).as_deref(), || {
        let list = if git.files.is_empty() { empty(t, "Everything is committed.") } else { wide(git.files.iter().map(|f| file(t, chat, f))) };
        [Some(list), more(t, git.files.len(), git.files_total)].into_iter().flatten().collect()
    }));
    let base = git.base.as_ref().map(base_label);
    let title = base.as_ref().map_or_else(|| "Commits".into(), |b| format!("Commits not on {b}"));
    out.push(own_section(t, chat, rail, Section::Commits, &title, count(git.commits_total).as_deref(), || {
        let list = match (&base, git.commits.is_empty()) {
            (None, _) => empty(t, "There is no base branch to compare with."),
            (_, true) => empty(t, "No commits yet. A pull request would be empty."),
            _ => wide(git.commits.iter().map(|c| commit(t, chat, c))),
        };
        [Some(list), more(t, git.commits.len(), git.commits_total)].into_iter().flatten().collect()
    }));
    out
}

fn file(t: &Theme, chat: &str, f: &GitFile) -> El {
    let (id, path) = (chat.to_owned(), f.path.clone());
    let from = f.old_path.as_ref().map(|p| format!("{p} → ")).unwrap_or_default();
    list_row(t, format!("git {}", f.path), &f.path)
        .help(format!("{from}{}: show the diff", f.path))
        .child(status_mark(t, Some(&f.status)))
        .child(file_path(t, &f.path))
        .children(change_counts(t, f.additions, f.deletions))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let tab = Tab::Diff { path: path.clone(), display: path.clone(), turn: None, uncommitted: true };
            chat::open_tab(app, &id, tab, tx);
        })
}

fn commit(t: &Theme, chat: &str, c: &GitCommit) -> El {
    let at = time::clock(&c.at, time::now_ms());
    let (id, tab) = (chat.to_owned(), Tab::Commit { sha: c.sha.clone(), subject: c.subject.clone() });
    let mono = CAPTION.mono();
    col()
        .key(format!("commit {}", c.sha))
        .role("button")
        .label(c.subject.clone())
        .help(format!("{}\n{}, {at}\n{}\nShow the diff", c.subject, c.author, c.sha))
        .w_full()
        .px(18.0)
        .py(4.0)
        .gap(2.0)
        .hover(t.hover)
        .focusable(true)
        .on_press(move |app: &mut App, tx: &mut Tx| chat::open_tab(app, &id, tab.clone(), tx))
        .child(label(&c.subject, LABEL, t.text).truncate().w_full())
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(label(short_sha(&c.sha), mono, t.passive))
                .child(label(at, mono, t.passive).truncate().grow(1.0).shrink())
                .children(change_counts(t, c.additions, c.deletions)),
        )
}

fn more(t: &Theme, shown: usize, total: usize) -> Option<El> {
    (total > shown).then(|| label(format!("and {} more", total - shown), LABEL, t.passive).px(6.0).pt(4.0))
}
