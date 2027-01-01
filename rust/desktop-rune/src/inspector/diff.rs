//! A file's diff tab (`FileDiffView.tsx`): each edit the agent made to the file, in order, for one turn or the
//! whole chat, each under its own bar. An edit is often a snippet of the file (what the tool replaced), so only
//! one that holds the whole file (created or deleted) shows line numbers. An uncommitted diff is git's instead:
//! the whole file at HEAD against now.

use std::rc::Rc;
use std::sync::Arc;

use rune::{El, Tx, col, row};

use crate::app::App;
use crate::chat::tabs::Tab;
use crate::icons;
use crate::theme::{CAPTION, LABEL};
use crate::ui::{self, Size, Ui, label};
use crate::ui::Scrolls as _;

use super::code_look::Look;
use super::parts::{change_counts, effect, failed, file_path, header, loading, say};
use super::sheet::{Diffed, Frame, Part, Sheet, keeps_place, rows};
use super::workspace::git_error;
use super::{model, open_file, time};

/// The diff a chat's tab shows, as last read.
#[derive(Default)]
pub struct Doc {
    key: String,
    sheet: Option<Rc<Sheet>>,
    error: Option<String>,
}

fn has_numbers(diffed: &Diffed, uncommitted: bool) -> bool {
    uncommitted || matches!(diffed.edit.status.as_str(), "added" | "deleted")
}

fn load(app: &mut App, chat: &str, tab: &Tab) {
    let Tab::Diff { path, turn, uncommitted, .. } = tab.clone() else { return };
    let key = tab.key();
    let doc = &mut app.inspector.docs(chat).diff;
    if doc.key != key {
        *doc = Doc { key: key.clone(), ..Doc::default() };
    }
    let before: Vec<Arc<Diffed>> = doc.sheet.iter().flat_map(|s| s.edits.iter().flatten().cloned()).collect();
    let version = app.inspector.next_version();
    let (id, own) = (chat.to_owned(), chat.to_owned());
    app.load(
        format!("diff:{chat}"),
        0,
        move |api| {
            let edits = if uncommitted {
                api.workspace_change(&id, &path).map(|c| c.into_edit().into_iter().collect()).map_err(|e| git_error(&e))
            } else {
                api.file_edits(&id, &path, turn.as_ref().map(|t| t.0.as_str())).map(|e| e.edits).map_err(|e| e.message)
            };
            let diffed = Diffed::all(edits?, &path, &before);
            let parts = diffed.iter().enumerate().flat_map(|(i, d)| [vec![Part::Header(i)], d.parts(i, has_numbers(d, uncommitted))].concat()).collect();
            Ok(Sheet::new(diffed.into_iter().map(Some).collect(), parts, version))
        },
        move |app, res: Result<Sheet, String>, _| {
            let doc = &mut app.inspector.docs(&own).diff;
            if doc.key != key {
                return;
            }
            match res {
                Ok(sheet) => (doc.sheet, doc.error) = (Some(Rc::new(sheet)), None),
                Err(e) => doc.error = Some(e),
            }
        },
    );
}

struct Bars {
    look: Rc<Look>,
    sheet: Rc<Sheet>,
    uncommitted: bool,
}

impl Frame for Bars {
    fn header(&self, _: &App, at: usize) -> El {
        let t = &self.look.t;
        let Some(Some(diffed)) = self.sheet.edits.get(at) else { return rune::el() };
        let word = match diffed.edit.status.as_str() {
            "added" => "Created",
            "deleted" => "Deleted",
            _ => "Edited",
        };
        let count = self.sheet.edits.len();
        let mut r = row().px(12.0).gap(8.0).center_y().child(label(word, LABEL, t.text));
        if count > 1 {
            r = r.child(label(format!("{} of {count}", at + 1), LABEL, t.muted));
        }
        if !self.uncommitted {
            r = r.child(label(time::clock(&diffed.edit.at, time::now_ms()), CAPTION.mono(), t.passive));
        }
        r.children(change_counts(t, diffed.additions, diffed.deletions)).label(format!("Edit {} of {count}", at + 1))
    }

    fn note(&self, _: &App, at: usize) -> El {
        let Some(Some(diffed)) = self.sheet.edits.get(at) else { return rune::el() };
        let edit = &diffed.edit;
        let words = match (edit.omitted, self.uncommitted) {
            (true, true) => "This file is binary or too large to show.",
            (true, false) => "The text of this edit was not kept (it was too large, or the agent did not report it).",
            (false, false) if edit.old_text == edit.new_text => "This edit left the text as it was.",
            _ => edit.unchanged_note(),
        };
        say(&self.look.t, words)
    }
}

pub fn view(app: &App, ui: &Ui, chat: &str, tab: &Tab) -> El {
    let Tab::Diff { path, display, uncommitted, .. } = tab else { return rune::el() };
    let (t, look, key) = (&ui.t, app.inspector.look(ui), tab.key());
    let doc = app.inspector.docs.get(chat).map(|d| &d.diff).filter(|d| d.key == key);
    let sheet = doc.and_then(|d| d.sheet.clone());
    let error = doc.and_then(|d| d.error.as_deref());

    let edits = sheet.as_ref().map_or(0, |s| s.edits.len());
    let scope = tab.scope().unwrap_or_default();
    let facts = if sheet.is_some() && !uncommitted { format!("{edits} {} · {scope}", if edits == 1 { "edit" } else { "edits" }) } else { scope };
    let (added, removed) = sheet.iter().flat_map(|s| s.edits.iter().flatten()).fold((0, 0), |(a, d), e| (a + e.additions, d + e.deletions));
    let (id, whole) = (chat.to_owned(), path.clone());
    let bar = header(
        t,
        [file_path(t, display).help(display.clone()), label(facts, LABEL, t.muted)].into_iter().chain(change_counts(t, added, removed)).chain([ui::icon_button(&icons::FILE_TEXT, "View file")
            .help("View the whole file")
            .size(Size::Xs)
            .on_press(move |app: &mut App, tx: &mut Tx| open_file(app, &id, &whole, None, tx))
            .build(t)]),
    );
    let body = match sheet {
        _ if error.is_some() => failed(&look.t, error.unwrap_or_default()),
        None => loading(&look.t, "Loading the diff"),
        Some(s) if s.edits.is_empty() => say(&look.t, if *uncommitted { "This file has no uncommitted changes." } else { "No edits to this file were recorded." }),
        Some(sheet) => rows(sheet.clone(), look.clone(), Bars { look: look.clone(), sheet, uncommitted: *uncommitted }),
    };
    let conversation = app.data.conversation(chat).conversation;
    let fresh = if *uncommitted { app.inspector.work_key(chat, conversation.as_deref()) } else { model::edits_key(conversation.as_deref()) };
    let (id, own) = (chat.to_owned(), tab.clone());
    col()
        .w_full()
        .h_full()
        .child(effect(format!("load {chat} {key} {fresh}"), move |app, _| load(app, &id, &own)))
        .child(bar)
        .child(keeps_place(col().w_full().grow(1.0).shrink().min_h(0.0).fill(look.t.background).scroll_xy().child(body), format!("place {chat} {key}")).bars(&look.t))
}
