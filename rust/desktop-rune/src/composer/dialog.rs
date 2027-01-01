//! The new-chat dialog: pick the project from a searchable list, then write the first message (`NewChatDialog.tsx`).

use std::rc::Rc;

use rune::{Color, Cx, El, KeyEvent, Shadow, TextStyle, Transition, Tx, col, el, row};

use super::editor::{self, Text};
use super::new_chat::{self, Start, To};
use super::{Draft, attachments, focus_box, load_models, slash};
use crate::app::{App, Mode};
use crate::icons;
use crate::settings::{SendKey, controls::over};
use crate::sidebar::command_list::{CommandList, Item, Typed};
use crate::theme::{CAPTION, RADIUS_PANEL, RADIUS_SM, Theme, weight};
use crate::ui::{Ui, glyph, hairline, label};
use crate::wire::ProjectSummary;

pub const KEY: &str = "new-chat-box";
/// The project list.
const LIST: &str = "new-chat-projects";
const INPUT: TextStyle = TextStyle::new(16.0, 400.0).lh(24.0);

/// What the new-chat dialog opens with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewChat {
    /// None asks which project first, unless there is only one.
    pub project: Option<String>,
    pub prompt: Option<String>,
    /// The board idea it comes from: `board::idea_started` hears when it starts.
    pub idea: Option<String>,
}

#[derive(Default)]
pub struct Dialog {
    open: bool,
    project: Option<String>,
    idea: Option<String>,
    typed: Typed,
    /// Fixed when the dialog opens, so a refresh does not move the rows.
    order: Vec<ProjectSummary>,
    /// The project the last chat went to: listed right after the current one.
    last: Option<String>,
}

/// The current project first, then the last one used, then the rest as listed, without missing folders.
fn picker_order(projects: &[ProjectSummary], current: Option<&str>, last: Option<&str>) -> Vec<ProjectSummary> {
    let mut list: Vec<ProjectSummary> = projects.iter().filter(|p| !p.folder_missing).cloned().collect();
    list.sort_by_key(|p| match Some(p.id.as_str()) {
        id if id == current => 0,
        id if id == last => 1,
        _ => 2,
    });
    list
}

/// Every word must be in the name or in one of the keywords.
fn matches(name: &str, keywords: &[&str], query: &str) -> bool {
    let has = |s: &str, w: &str| s.to_lowercase().contains(w);
    query.to_lowercase().split_whitespace().all(|w| has(name, w) || keywords.iter().any(|k| has(k, w)))
}

/// Opens the new-chat dialog (Ctrl+N, the sidebar, the board).
pub fn open_new_chat(app: &mut App, new: NewChat, tx: &mut Tx) {
    if app.composer.drafts.get(KEY).is_some_and(|d| d.sending) {
        return;
    }
    app.close_menu();
    let order = picker_order(&app.data.projects, app.page_project(), app.composer.dialog.last.as_deref());
    let project = new.project.filter(|id| order.iter().any(|p| p.id == *id)).or_else(|| (order.len() == 1).then(|| order[0].id.clone()));
    let mut draft = Draft::default();
    if let Some(prompt) = new.prompt {
        let end = prompt.len();
        draft.edit.replace_text(prompt);
        draft.edit.set_caret(end);
    }
    app.composer.drafts.insert(KEY.into(), draft);
    let last = app.composer.dialog.last.take();
    app.composer.dialog = Dialog { open: true, idea: new.idea, order, last, ..Default::default() };
    match project {
        Some(id) => choose(app, &id, tx),
        None => focus_list(tx),
    }
}

fn focus_list(tx: &mut Tx) {
    tx.focus_when_shown_in(format!("{LIST}-input"), "input", false);
}

fn choose(app: &mut App, project: &str, tx: &mut Tx) {
    app.composer.dialog.project = Some(project.to_owned());
    // Another project may be on another daemon, with other modes.
    app.composer.draft(KEY).picked = Default::default();
    let source = new_chat::plan(app, &Start { key: KEY.into(), to: To::Project(project.to_owned()) }).source;
    load_models(app, &source);
    focus_box(KEY, tx);
}

/// A chat being started finishes first, so it cannot land after the dialog has gone.
fn close(app: &mut App) {
    if !app.composer.drafts.get(KEY).is_some_and(|d| d.sending) {
        app.composer.dialog.open = false;
        app.composer.drafts.remove(KEY);
    }
}

/// The dialog's chat started: closes it, and gives back the idea it came from.
pub fn done(app: &mut App, project: &str) -> Option<String> {
    let d = &mut app.composer.dialog;
    d.open = false;
    d.last = Some(project.to_owned());
    d.idea.take()
}

/// Ctrl+N. In chat and bots mode it opens the page for a new one instead: there is no project to pick.
pub fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !key.is_command('n') || key.mods.shift || key.mods.alt || app.dialog_open.get() || tx.window_key().is_some_and(|w| w.starts_with("chat:")) {
        return false;
    }
    if app.mode == Mode::Code { open_new_chat(app, NewChat::default(), tx) } else { app.go_home(tx) }
    true
}

pub fn show(app: &App, cx: &mut Cx<App>, ui: &mut Ui) {
    let d = &app.composer.dialog;
    if !d.open {
        return;
    }
    let project = d.project.as_ref().and_then(|id| app.data.project(id)).filter(|p| !p.folder_missing);
    let Some(project) = project else { return pick(app, ui) };
    ui.dialog = true;
    let t = ui.t.clone();
    let (ww, wh) = ui.size;
    let width = (ww - 32.0).min(720.0);
    let write = |ui: &mut Ui| write(app, cx, ui, project);
    over(ui, write, |ui, body| {
        let panel = col()
            .key("new-chat-dialog")
            .role("dialog")
            .label(format!("New chat in {}", project.name))
            .description("Write the first message of the chat, and pick its agent and settings.")
            .absolute(((ww - width) / 2.0).round(), (wh * 0.14).round())
            .w(width)
            .radius(RADIUS_PANEL)
            .fill(t.popover.alpha(if t.dark { 0.6 } else { 0.68 }))
            .backdrop_blur(28.0)
            .border(1.0, t.text.alpha(0.02))
            .box_shadow(Shadow { x: 0.0, y: 4.0, blur: 12.0, spread: -4.0, color: Color::BLACK.alpha(0.14), inset: false })
            .transition(Transition::none())
            .modal_tx(true, |app: &mut App, _: &mut Tx| close(app))
            .modal_accessory(slash::panel_key(KEY))
            .child(body);
        ui.layer.push(el().key("new-chat-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(t.scrim).transition(Transition::none()));
        ui.layer.push(panel);
    });
}


fn footer(t: &Theme, left: &str, right: Option<&str>) -> El {
    let line = row().w_full().px(16.0).py(6.0).gap(12.0).child(label(left, CAPTION, t.muted).grow(1.0));
    col().w_full().child(hairline(t)).child(line.children(right.map(|s| label(s, CAPTION, t.muted))))
}

// ── Which project ──

fn pick(app: &App, ui: &mut Ui) {
    let d = &app.composer.dialog;
    let listed = d.order.iter().filter(|p| matches(&p.name, &[&p.path, app.data.daemon_label(&p.id).unwrap_or("")], &d.typed.query.text));
    let items = listed.map(|p| {
        let hint = if app.page_project() == Some(&p.id) { "Current project" } else { &p.path };
        let id = p.id.clone();
        Item {
            id: p.id.clone(),
            label: p.name.clone(),
            icon: Some(&icons::FOLDER),
            chat: None,
            hint: Some(app.data.daemon_label(&p.id).map_or(hint.to_owned(), |on| format!("{on} · {hint}"))),
            shortcut: None,
            heading: None,
            run: Rc::new(move |app: &mut App, tx: &mut Tx| {
                // Choosing a row closes the list; the dialog goes on to its second step.
                app.composer.dialog.open = true;
                choose(app, &id, tx);
            }),
        }
    });
    let list = CommandList {
        key: LIST,
        name: "New chat: choose a project",
        label: "Projects",
        placeholder: "New chat in which project?",
        items: items.collect(),
        empty: if d.order.is_empty() { "Add a project first: chats work in a project's folder." } else { "No project matches." },
        footer: Some(label("↑↓ to move · Enter to choose · Esc to close", CAPTION, ui.t.muted)),
        typed: |app| &mut app.composer.dialog.typed,
        close: |app| app.composer.dialog.open = false,
    };
    list.show(&d.typed, ui);
}

// ── The first message ──

fn write(app: &App, cx: &mut Cx<App>, ui: &mut Ui, p: &ProjectSummary) -> El {
    let t = ui.t.clone();
    let s = Start { key: KEY.into(), to: To::Project(p.id.clone()) };
    let x = new_chat::parts(app, ui, &s, false, |x| Text { rows: 3, font: INPUT, hint: t.muted, padding: 0.0, ..x });
    let lead = if app.composer.dialog.order.len() > 1 {
        let back = row()
            .key("new-chat-back")
            .role("button")
            .label("Choose another project")
            .help("Choose another project")
            .size(24.0, 24.0)
            .center()
            .radius(RADIUS_SM)
            .hover(t.active)
            .focusable(true)
            .child(glyph(&icons::CHEVRON_LEFT, 16.0, t.muted));
        if x.closed {
            back.disabled(true).opacity(0.5)
        } else {
            back.on_press(|app: &mut App, tx: &mut Tx| {
                // Back to the whole list, not the search that led here.
                app.composer.dialog.typed = Typed::default();
                app.composer.dialog.project = None;
                focus_list(tx);
            })
        }
    } else {
        glyph(&icons::FOLDER, 16.0, t.muted)
    };
    let mut title = row().shrink().child(label("New chat in ", INPUT, t.text)).child(label(&p.name, weight(INPUT, 500.0), t.text).truncate().shrink());
    if let Some(on) = app.data.daemon_label(&p.id) {
        title = title.child(label(format!(" on {on}"), INPUT, t.muted));
    }
    let field = col()
        .w_full()
        .child(row().w_full().px(16.0).pt(12.0).pb(8.0).child(x.text))
        .children(attachments::tiles(app, ui, KEY).map(|tiles| row().w_full().px(6.0).pb(4.0).child(tiles)));
    if let Some(source) = &x.slash {
        slash::show(app, cx, ui, KEY, source, false);
    }
    // The field has no ring of its own here, only while files are dragged over it.
    let field = editor::frame(app, ui, KEY, x.closed, field).focus_within_ring(0.0, 0.0, Color::TRANSPARENT);
    let send = SendKey::of(&app.prefs);
    let line = |e: El| row().w_full().px(16.0).pb(8.0).child(e);
    col()
        .w_full()
        .child(row().w_full().h(48.0).px(16.0).gap(10.0).center_y().child(lead).child(title))
        .child(hairline(&t))
        .child(field)
        .child(x.controls.h(40.0).px(6.0))
        .children(editor::error(app, ui, KEY).map(line))
        .children(x.skip_note.map(|n| line(editor::note(ui, &n))))
        .child(footer(&t, &format!("{} to start · {} for a new line · Esc to close", send.label(), send.new_line()), Some("Each chat works on its own branch")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_current_project_then_the_last_used() {
        let p = |id: &str, folder_missing| ProjectSummary { id: id.into(), folder_missing, ..Default::default() };
        let all = [p("a", false), p("b", false), p("gone", true), p("c", false), p("d", false)];
        let ids = |current, last| picker_order(&all, current, last).iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(Some("c"), Some("d")), ["c", "d", "a", "b"]);
        assert_eq!(ids(None, Some("b")), ["b", "a", "c", "d"]);
        assert_eq!(ids(Some("gone"), None), ["a", "b", "c", "d"]);
    }

    #[test]
    fn a_search_needs_every_word() {
        assert!(matches("Web app", &["C:/code/web"], "") && matches("Web app", &["C:/code/web"], "APP code"));
        assert!(!matches("Web app", &["C:/code/web"], "app api"));
    }
}
