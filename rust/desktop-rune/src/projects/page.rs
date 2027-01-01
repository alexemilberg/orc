//! A project: its details, its chats and removing it (`ProjectPage.tsx`).

use rune::{Cx, El, Tx, col, row};

use crate::app::{App, Page};
use crate::composer;
use crate::icons;
use crate::settings;
use crate::sidebar;
use crate::theme::{BODY, CAPTION, CONTROL, HEADING, LABEL, RADIUS, SUBTITLE, Theme, weight};
use crate::ui::{self, Modal, Size, Ui, Variant, button, glyph, label};
use crate::wire::{ProjectSummary, SessionView};

/// The question whether to remove a project.
pub struct Removing {
    id: String,
    name: String,
    busy: bool,
    error: Option<String>,
}

/// Another page is on screen: a project's page starts afresh.
pub fn shown(app: &mut App) {
    let id = match &app.page {
        Page::Project { id, .. } => id.clone(),
        _ => String::new(),
    };
    let s = &mut app.projects;
    (s.shown, s.project, s.load_error) = (id, None, None);
    (s.archived_open, s.done_open) = (false, false);
    s.removing = None;
    load(app);
}

/// Reads the shown project again.
pub fn load(app: &mut App) {
    let id = app.projects.shown.clone();
    if id.is_empty() {
        return;
    }
    let ask = id.clone();
    app.load(
        "project-page",
        100,
        move |api| api.project(&ask),
        move |app, res, _| {
            let s = &mut app.projects;
            if s.shown != id {
                return;
            }
            match res {
                Ok(p) => (s.project, s.load_error) = (Some(p), None),
                // Gone: its page closes with the next list.
                Err(e) if e.status == 404 => {}
                Err(e) => s.load_error = Some(e.message),
            }
        },
    );
}

pub fn page(app: &App, cx: &mut Cx<App>, ui: &mut Ui, id: &str) -> El {
    let Some(summary) = app.data.project(id) else { return rune::el() };
    let missing = app.projects.project.as_ref().map_or(summary.folder_missing, |p| p.folder_missing);
    let (own, name) = (id.to_owned(), summary.name.clone());
    let remove = button("Remove project", Variant::DestructiveGhost)
        .size(Size::Sm)
        .on_press(move |app: &mut App| app.projects.removing = Some(Removing { id: own.clone(), name: name.clone(), busy: false, error: None }))
        .build(&ui.t)
        .key("remove-project");
    let own = id.to_owned();
    let set = ui::icon_button(&icons::SETTINGS, "Project settings").on_press(move |app: &mut App, tx: &mut Tx| settings::open_project(app, &own, tx)).build(&ui.t).key("project-settings");
    let body = vec![details(app, &ui.t, summary, missing), chats(app, cx, ui, id, missing)];
    ui::page(app, ui, &summary.name, vec![set, remove], body)
}

fn details(app: &App, t: &Theme, summary: &ProjectSummary, missing: bool) -> El {
    let project = app.projects.project.as_ref();
    let mut out = col().w_full().gap(16.0).child(label(&summary.name, weight(HEADING, 600.0), t.text).role("heading").wrap());
    if missing {
        out = out.child(
            row()
                .role("status")
                .gap(8.0)
                .center_y()
                .child(glyph(&icons::TRIANGLE_ALERT, 14.0, t.in_review))
                .child(label("The folder is missing. Move it back, or remove the project.", LABEL, t.in_review).wrap().shrink()),
        );
    }
    let repository = match project {
        None => ui::detail(t, "Repository", "…", false),
        Some(p) if p.repo.is_empty() => quiet(t, "Repository", "No remote"),
        Some(p) => ui::detail(t, "Repository", &p.repo, true),
    };
    let branch = match project {
        None => ui::detail(t, "Default branch", "…", false),
        Some(p) if p.default_branch == "auto" => quiet(t, "Default branch", "Detected when a session starts"),
        Some(p) => ui::detail(t, "Default branch", &p.default_branch, true),
    };
    let base = project.and_then(|p| p.settings.as_ref()).map(|s| s.base_branch.as_str()).filter(|b| !b.is_empty());
    let agent = Some(summary.default_agent.as_str()).filter(|a| !a.is_empty());
    out = out.child(
        col()
            .w_full()
            .gap(8.0)
            .children([ui::detail(t, "Folder", &summary.path, true), repository, branch])
            .children(base.map(|b| ui::detail(t, "Chats start from", b, true)))
            .child(ui::detail(t, "Session prefix", &summary.session_prefix, true))
            .children(agent.map(|a| ui::detail(t, "Agent", composer::harness_name(a), false))),
    );
    match &app.projects.load_error {
        Some(e) => out.child(ui::error_text(t, e)),
        None => out,
    }
}

/// `ui::detail` for a value that stands for none.
fn quiet(t: &Theme, name: &str, value: &str) -> El {
    row().w_full().gap(24.0).items_start().child(label(name, BODY, t.muted).w(140.0)).child(label(value, BODY, t.muted).wrap().grow(1.0).shrink())
}

/// A project's chats that are still open, archived, and done (marked done, or ended). One marked done counts as done even
/// while its agent is still busy.
fn split_chats<'a>(chats: impl Iterator<Item = &'a SessionView>) -> [Vec<&'a SessionView>; 3] {
    let mut out = [vec![], vec![], vec![]];
    for s in chats {
        let group = if s.is_terminated || s.ends_at.is_some() {
            2
        } else if s.status == "done" {
            1
        } else {
            0
        };
        out[group].push(s);
    }
    out
}

fn chats(app: &App, cx: &mut Cx<App>, ui: &mut Ui, id: &str, missing: bool) -> El {
    let t = ui.t.clone();
    let [open, archived, done] = split_chats(app.data.sessions.iter().filter(|s| s.project_id == id));
    let mut composer = composer::new_chat(app, cx, ui, id);
    if missing {
        composer = composer.inert().opacity(0.5);
    }
    let mut out = col().w_full().gap(12.0).child(label("Chats", weight(SUBTITLE, 600.0), t.text).role("heading")).child(composer);
    out = if !open.is_empty() {
        out.child(chat_list(app, ui, &open))
    } else {
        out.child(label(if archived.len() + done.len() > 0 { "No open chats." } else { "No chats yet." }, LABEL, t.muted))
    };
    if !archived.is_empty() {
        out = out.child(folded(app, ui, "Archived", &archived, app.projects.archived_open, |app| app.projects.archived_open ^= true));
    }
    if !done.is_empty() {
        out = out.child(folded(app, ui, "Done", &done, app.projects.done_open, |app| app.projects.done_open ^= true));
    }
    out
}

fn chat_list(app: &App, ui: &mut Ui, chats: &[&SessionView]) -> El {
    let t = ui.t.clone();
    let mut list = col().w_full().role("list");
    for s in chats {
        let (project, id) = (s.project_id.clone(), s.id.clone());
        let line = row()
            .key(format!("chat-{}", s.id))
            .label(s.title())
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(10.0)
            .center_y()
            .radius(RADIUS)
            .hover(t.hover)
            .focusable(true)
            .on_press(move |app: &mut App, tx: &mut Tx| app.open_session(&project, &id, tx))
            .child(ui::session_glyph(&t, s, None))
            .child(label(s.title(), CONTROL, t.text).truncate().grow(1.0).shrink())
            .child(label(s.status_text(), CAPTION, t.muted));
        list = list.child(sidebar::chat_menu(app, ui, s, line));
    }
    list
}

/// Archived or done chats, which the sidebar hides; folded away until asked for.
fn folded(app: &App, ui: &mut Ui, name: &'static str, chats: &[&SessionView], open: bool, toggle: fn(&mut App)) -> El {
    let t = ui.t.clone();
    let head = row()
        .key(format!("fold-{name}"))
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(RADIUS)
        .hover_group()
        .focusable(true)
        .expanded(open)
        .on_press(toggle)
        .child(glyph(&icons::CHEVRON_RIGHT, 14.0, t.muted).group_color(t.text).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }))
        .child(label(format!("{name} ({})", chats.len()), LABEL, t.muted).group_color(t.text));
    let out = col().w_full().gap(4.0).items_start().child(head);
    if open { out.child(chat_list(app, ui, chats)) } else { out }
}

// ── Removing it ──

pub fn remove_dialog(app: &App, ui: &mut Ui) {
    let Some(r) = &app.projects.removing else { return };
    let t = ui.t.clone();
    let body = r.error.as_ref().map_or_else(|| rune::el().mt(-16.0), |e| ui::error_text(&t, e));
    let cancel = button("Cancel", Variant::Secondary).size(Size::Sm).disabled(r.busy).on_press(|app: &mut App| app.projects.removing = None);
    let confirm = button(if r.busy { "Removing…" } else { "Remove project" }, Variant::Destructive).size(Size::Sm).disabled(r.busy).on_press(remove);
    Modal {
        key: "remove-project-dialog",
        title: format!("Remove {}?", r.name),
        description: Some("orc stops tracking this project. The folder and its files stay where they are, and you can add it again later.".into()),
        width: 448.0,
        open: true,
    }
    .show(ui, |app, _| app.projects.removing = None, body, vec![cancel.build(&t).key("cancel-remove"), confirm.build(&t).key("confirm-remove")]);
}

fn remove(app: &mut App) {
    let Some(r) = app.projects.removing.as_mut().filter(|r| !r.busy) else { return };
    (r.busy, r.error) = (true, None);
    let (id, own) = (r.id.clone(), r.id.clone());
    app.spawn(
        move |api| api.remove_project(&id),
        move |app, res, tx| {
            let asking = app.projects.removing.as_mut().filter(|r| r.id == own);
            match res {
                Err(e) if e.status != 404 => {
                    if let Some(r) = asking {
                        (r.busy, r.error) = (false, Some(e.message));
                    }
                }
                _ => {
                    app.refresh_projects(crate::wire::daemon_of(&own));
                    if matches!(&app.page, Page::Project { id, .. } if *id == own) {
                        app.go_home(tx);
                    }
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chats_split_by_how_finished_they_are() {
        let chat = |id: &str, status: &str, ends: bool, ended: bool| SessionView {
            id: id.into(),
            status: status.into(),
            ends_at: ends.then(|| "t".into()),
            is_terminated: ended,
            ..Default::default()
        };
        let all = [chat("a", "idle", false, false), chat("b", "done", false, false), chat("c", "working", true, false), chat("d", "terminated", false, true)];
        let ids = split_chats(all.iter()).map(|g| g.iter().map(|s| s.id.as_str()).collect::<Vec<_>>());
        assert_eq!(ids, [vec!["a"], vec!["b"], vec!["c", "d"]]);
    }
}
