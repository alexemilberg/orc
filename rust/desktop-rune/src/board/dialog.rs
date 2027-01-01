//! Writes a new idea down, or edits one: a title, an optional description and an optional project. Together they are the
//! chat's first message.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row};
use rune_kit::{TextArea, TextAreaMetrics};

use super::ideas::{self, Idea};
use super::{change_ideas, idea};
use crate::app::App;
use crate::icons;
use crate::projects::fields::{Input, Select, field_label, shell};
use crate::theme::CONTROL;
use crate::ui::{self, Modal, Size, Ui, Variant, button, label};

pub struct IdeaDialog {
    /// The idea being edited; None writes a new one.
    editing: Option<String>,
    title: TextEdit,
    body: TextEdit,
    project: Option<String>,
}

pub fn new_idea(app: &mut App, tx: &mut Tx) {
    let project = app.board.last_project.clone();
    open(app, IdeaDialog { editing: None, title: TextEdit::new(""), body: TextEdit::new(""), project }, tx);
}

pub fn edit_idea(app: &mut App, id: &str, tx: &mut Tx) {
    let Some(i) = idea(app, id) else { return };
    let (title, body) = (TextEdit::new(i.title()), TextEdit::new(i.body()));
    open(app, IdeaDialog { editing: Some(i.id.clone()), title, body, project: i.project_id.clone() }, tx);
}

fn open(app: &mut App, dialog: IdeaDialog, tx: &mut Tx) {
    app.close_menu();
    app.board.dialog = Some(dialog);
    tx.focus_when_shown_in("idea-title", "input", false);
}

fn close(app: &mut App) {
    app.close_menu();
    app.board.dialog = None;
}

fn save(app: &mut App) {
    let Some(d) = app.board.dialog.take_if(|d| !d.title.text.trim().is_empty()) else { return };
    app.close_menu();
    let text = ideas::join(&d.title.text, &d.body.text);
    // A project that went away is no longer offered.
    let project = d.project.filter(|id| app.data.project(id).is_some());
    match d.editing {
        Some(id) => change_ideas(app, |list| {
            if let Some(i) = list.iter_mut().find(|i| i.id == id) {
                (i.text, i.project_id) = (text, project);
            }
        }),
        None => {
            app.board.last_project.clone_from(&project);
            change_ideas(app, |list| list.insert(0, Idea::new(&text, project)));
        }
    }
}

fn delete(app: &mut App) {
    if let Some(id) = app.board.dialog.as_ref().and_then(|d| d.editing.clone()) {
        remove(app, &id);
    }
    close(app);
}

pub fn remove(app: &mut App, id: &str) {
    change_ideas(app, |list| list.retain(|i| i.id != id));
}

/// Ctrl+Enter saves from the description too, where Enter alone is a new line.
fn body_key(app: &mut App, key: &KeyEvent, _: &mut Tx) -> bool {
    let send = key.key == Key::Enter && !key.mods.shift && (key.mods.ctrl || key.mods.cmd);
    if send {
        save(app);
    }
    send
}

pub fn show(app: &App, ui: &mut Ui) {
    let Some(d) = &app.board.dialog else { return };
    let t = ui.t.clone();
    let ready = !d.title.text.trim().is_empty();
    let field = |name: El, e: El| col().w_full().gap(6.0).child(name).child(e);

    let title = Input { key: "idea-title", label: "Title", placeholder: "What should be done?", mono: false, invalid: false, disabled: false }.build(
        &t,
        &d.title,
        |app| app.board.dialog.as_mut().map(|d| &mut d.title),
        |app, _| save(app),
    );
    let mut kit = t.kit.clone();
    kit.metrics.text_area = Some(TextAreaMetrics { style: CONTROL, padding: 8.0 });
    let area = TextArea::new(&d.body)
        .plain()
        .label("Description")
        .placeholder("Details, links, acceptance criteria…")
        .width(None)
        .auto_grow(6, 14)
        .on_edit_opt(|app: &mut App| app.board.dialog.as_mut().map(|d| &mut d.body))
        .on_key_preview(body_key)
        .build(&kit);
    let body = shell(&t, d.body.focused, false).key("idea-body").px(4.0).child(area);
    let body_name = row().gap(4.0).child(field_label(&t, "Description", 500.0)).child(label("(optional)", CONTROL, t.muted));

    // The project in use may have gone, as in `save`.
    let chosen = d.project.as_deref().filter(|id| app.data.project(id).is_some()).unwrap_or_default();
    let mut options = vec![(String::new(), "No project".to_owned())];
    options.extend(app.data.projects.iter().map(|p| (p.id.clone(), super::view::project_label(app, p))));
    let mut over = Vec::new();
    let select = Select { key: "idea-project", name: "Project", options: &options, value: chosen, disabled: false }.build(app, ui, &mut over, |app, id| {
        if let Some(d) = &mut app.board.dialog {
            d.project = Some(id.to_owned()).filter(|id| !id.is_empty());
        }
    });
    let content = col()
        .w_full()
        .gap(16.0)
        .child(field(field_label(&t, "Title", 500.0), title))
        .child(field(body_name, body))
        .child(row().w_full().gap(12.0).center_y().child(field_label(&t, "Project", 500.0)).child(ui::space()).child(select));

    let mut buttons = Vec::new();
    if d.editing.is_some() {
        buttons.push(button("Delete", Variant::DestructiveGhost).size(Size::Sm).icon(&icons::TRASH_2).on_press(delete).build(&t).key("idea-delete"));
        buttons.push(ui::space());
    }
    buttons.push(button("Cancel", Variant::Secondary).size(Size::Sm).on_press(close).build(&t).key("idea-cancel"));
    let done = if d.editing.is_some() { "Save" } else { "Add idea" };
    buttons.push(button(done, Variant::Primary).size(Size::Sm).disabled(!ready).on_press(save).build(&t).key("idea-save"));

    let title = if d.editing.is_some() { "Edit idea" } else { "New idea" };
    Modal { key: "idea-dialog", title: title.into(), description: None, width: 512.0, open: true }.show(ui, |app, _| close(app), content, buttons);
    ui.layer.append(&mut over);
}
