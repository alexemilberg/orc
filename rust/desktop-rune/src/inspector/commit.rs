//! A commit's tab (`CommitDiffView.tsx`): its message, then each file's diff under its own bar. A file's text
//! loads as it nears the view, so a commit with hundreds of files opens at once. A commit never changes, so
//! nothing loads again.

use std::rc::Rc;
use std::sync::Arc;

use rune::{El, Tx, col, row};

use crate::app::App;
use crate::chat::{files::status_mark, tabs::Tab};
use crate::icons;
use crate::theme::{CAPTION, LABEL};
use crate::ui::{Ui, glyph, label};
use crate::ui::Scrolls as _;

use super::code_look::Look;
use super::parts::{change_counts, effect, failed, file_path, header, loading, say};
use super::sheet::{Diffed, Frame, Part, Sheet, keeps_place, rows};
use super::time;
use super::workspace::{CommitDetail, GitFile, git_error, short_sha};

/// A file with more changed lines than this starts closed, so a lockfile does not bury the rest.
const LARGE_CHANGE: i64 = 1000;

#[derive(Default)]
struct FileDoc {
    open: bool,
    asked: bool,
    diffed: Option<Arc<Diffed>>,
    error: Option<String>,
}

/// The commit a chat's tab shows. It stays while another tab is on show, with its folded files.
#[derive(Default)]
pub struct Doc {
    sha: String,
    detail: Option<Rc<CommitDetail>>,
    error: Option<String>,
    files: Vec<FileDoc>,
    sheet: Rc<Sheet>,
}

impl Doc {
    fn arrange(&mut self, version: u64) {
        let Some(detail) = &self.detail else { return };
        let mut parts = Vec::new();
        for (i, (file, doc)) in detail.files.iter().zip(&self.files).enumerate() {
            parts.push(Part::Header(i));
            match &doc.diffed {
                _ if !doc.open => {}
                _ if doc.error.is_some() => parts.push(Part::Note(i)),
                Some(d) => parts.extend(d.parts(i, true)),
                None => parts.push(Part::Room { edit: i, lines: (file.additions + file.deletions + 6) as usize }),
            }
        }
        self.sheet = Rc::new(Sheet::new(self.files.iter().map(|f| f.diffed.clone()).collect(), parts, version));
    }
}

fn load(app: &mut App, chat: &str, sha: &str) {
    let doc = &mut app.inspector.docs(chat).commit;
    if doc.sha == sha && doc.detail.is_some() {
        return;
    }
    *doc = Doc { sha: sha.to_owned(), ..Doc::default() };
    let (id, commit, own, asked) = (chat.to_owned(), sha.to_owned(), chat.to_owned(), sha.to_owned());
    app.spawn(
        move |api| api.commit(&id, &commit),
        move |app, res, _| {
            let version = app.inspector.next_version();
            let doc = &mut app.inspector.docs(&own).commit;
            if doc.sha != asked {
                return;
            }
            match res {
                Ok(detail) => {
                    doc.files = detail.files.iter().map(|f| FileDoc { open: f.additions + f.deletions <= LARGE_CHANGE, ..FileDoc::default() }).collect();
                    doc.detail = Some(Rc::new(detail));
                    doc.arrange(version);
                }
                Err(e) => doc.error = Some(git_error(&e)),
            }
        },
    );
}

fn load_file(app: &mut App, chat: &str, at: usize) {
    let doc = &mut app.inspector.docs(chat).commit;
    let (Some(detail), Some(file)) = (&doc.detail, doc.files.get_mut(at)) else { return };
    if !file.open || std::mem::replace(&mut file.asked, true) {
        return;
    }
    let (id, own, sha, path) = (chat.to_owned(), chat.to_owned(), doc.sha.clone(), detail.files[at].path.clone());
    let asked = sha.clone();
    app.spawn(
        move |api| {
            let edit = api.commit_change(&id, &sha, &path).map_err(|e| git_error(&e))?.into_edit().ok_or("This commit did not change the file.")?;
            Ok(Arc::new(Diffed::new(edit, &path)))
        },
        move |app, res: Result<_, String>, _| {
            let version = app.inspector.next_version();
            let doc = &mut app.inspector.docs(&own).commit;
            if doc.sha != asked {
                return;
            }
            if let Some(file) = doc.files.get_mut(at) {
                match res {
                    Ok(diffed) => file.diffed = Some(diffed),
                    Err(e) => file.error = Some(e),
                }
            }
            doc.arrange(version);
        },
    );
}

fn toggle(app: &mut App, chat: &str, at: usize) {
    let version = app.inspector.next_version();
    let doc = &mut app.inspector.docs(chat).commit;
    if let Some(file) = doc.files.get_mut(at) {
        file.open = !file.open;
        // Closed after it failed: opening it tries again.
        if !file.open && file.error.take().is_some() {
            file.asked = false;
        }
    }
    doc.arrange(version);
    load_file(app, chat, at);
}

struct Bars {
    look: Rc<Look>,
    chat: String,
    detail: Rc<CommitDetail>,
}

impl Bars {
    fn file(&self, at: usize) -> &GitFile {
        &self.detail.files[at]
    }
}

impl Frame for Bars {
    fn header(&self, app: &App, at: usize) -> El {
        let (t, file) = (&self.look.t, self.file(at));
        let open = app.inspector.docs.get(&self.chat).and_then(|d| d.commit.files.get(at)).is_some_and(|f| f.open);
        let title = file.old_path.as_ref().map_or_else(|| file.path.clone(), |old| format!("{old} → {}", file.path));
        let chat = self.chat.clone();
        row()
            .role("button")
            .label(file.path.clone())
            .help(title)
            .expanded(open)
            .focusable(true)
            .on_press(move |app: &mut App| toggle(app, &chat, at))
            .h_full()
            .px(12.0)
            .gap(8.0)
            .center_y()
            .child(glyph(if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 14.0, t.muted))
            .child(status_mark(t, Some(&file.status)))
            .child(file_path(t, &file.path))
            .children(change_counts(t, file.additions, file.deletions))
    }

    fn note(&self, app: &App, at: usize) -> El {
        let Some(doc) = app.inspector.docs.get(&self.chat).and_then(|d| d.commit.files.get(at)) else { return rune::el() };
        if let Some(e) = &doc.error {
            return failed(&self.look.t, e);
        }
        let edit = doc.diffed.as_ref().map(|d| &d.edit);
        say(&self.look.t, edit.map_or("", |e| if e.omitted { "This file is binary or too large to show." } else { e.unchanged_note() }))
    }

    fn shown(&self, app: &mut App, edits: Vec<usize>) {
        for at in edits {
            load_file(app, &self.chat, at);
        }
    }
}

pub fn view(app: &App, ui: &Ui, chat: &str, tab: &Tab) -> El {
    let Tab::Commit { sha, subject } = tab else { return rune::el() };
    let (t, look) = (&ui.t, app.inspector.look(ui));
    let doc = app.inspector.docs.get(chat).map(|d| &d.commit).filter(|d| d.sha == *sha);
    let detail = doc.and_then(|d| d.detail.clone());

    let mut bar = vec![
        label(short_sha(sha), CAPTION.mono(), t.muted).help(sha.clone()),
        label(subject.clone(), LABEL, t.text).truncate().grow(1.0).shrink().help(subject.clone()),
    ];
    if let Some(d) = &detail {
        bar.push(label(format!("{} {}", d.files_total, if d.files_total == 1 { "file" } else { "files" }), LABEL, t.muted));
        bar.extend(change_counts(t, d.additions, d.deletions));
    }
    let body = match (doc, detail) {
        (Some(Doc { error: Some(e), .. }), _) => failed(&look.t, e),
        (Some(doc), Some(detail)) => {
            let list = rows(doc.sheet.clone(), look.clone(), Bars { look: look.clone(), chat: chat.to_owned(), detail: detail.clone() });
            let left = detail.files_total.saturating_sub(detail.files.len());
            col()
                .w_fit()
                .min_w_frac(1.0)
                .child(row().w_full().child(message(&look, &detail).sticky_left(0.0)))
                .children(detail.files.is_empty().then(|| say(&look.t, "This commit changed no files.")))
                .child(list)
                .children((left > 0).then(|| row().w_full().child(say(&look.t, &format!("and {left} more files")).sticky_left(0.0))))
        }
        _ => loading(&look.t, "Loading the commit"),
    };
    let (id, own) = (chat.to_owned(), sha.clone());
    col()
        .w_full()
        .h_full()
        .label(format!("Commit {}", short_sha(sha)))
        .child(effect(format!("load {chat} {sha}"), move |app, _: &mut Tx| load(app, &id, &own)))
        .child(header(t, bar))
        .child(keeps_place(col().w_full().grow(1.0).shrink().min_h(0.0).fill(look.t.background).scroll_xy().child(body), format!("place {chat} {}", tab.key())).bars(&look.t))
}

fn message(look: &Look, d: &CommitDetail) -> El {
    let t = &look.t;
    let mut words = col().px(16.0).py(12.0).gap(8.0).child(label(format!("{}, {}", d.author, time::clock(&d.at, time::now_ms())), LABEL, t.muted));
    if !d.body.is_empty() {
        words = words.child(label(d.body.clone(), LABEL, t.text).wrap().max_w(640.0).selectable(true));
    }
    if d.merge {
        words = words.child(label("A merge commit, compared with its first parent.", LABEL, t.muted));
    }
    words
}
