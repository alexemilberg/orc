//! The chat's page: its bar of tabs, the notes over the transcript, the message box, and the details
//! rail beside them.

use rune::{Cx, El, ScrollSpec, Tx, col, row};

use super::rows::{Look, banner};
use super::{tab_strip, transcript};
use crate::peek::{self, Side};
use crate::app::App;
use crate::composer;
use crate::icons;
use crate::inspector;
use crate::platform;
use crate::theme::CAPTION;
use crate::ui::{self, Scrolls as _, Size, Ui, Variant};
use crate::wire::{SessionView, is_remote};

pub fn view(app: &App, cx: &mut Cx<App>, ui: &mut Ui, id: &str) -> El {
    let Some(s) = app.data.session(id) else { return col() };
    let tabs = super::tabs_of(app, id);
    let bar = header(app, cx, ui, s, &tabs);
    let mut main = col().key(format!("chat-{id}")).h_full().grow(1.0).shrink().min_w(0.0).child(bar);
    if let Some(e) = app.chat.errors.get(id) {
        let chat = id.to_owned();
        let dismiss = ui::icon_button(&icons::X, "Dismiss").size(Size::Xs).on_press(move |app: &mut App| super::show_error(app, &chat, None)).build(&ui.t);
        main = main.child(column(banner(&ui.t, true, e, Some(dismiss), None)));
    }

    // The chat stays under a tab, so its scroll and draft survive.
    let mut chat = col().w_full().h_full().children(worktree_note(app, ui, s)).children(setup_note(ui, s));
    chat = chat.child(transcript::view(app, ui, id, Look::Chat)).child(message_box(app, cx, ui, s));
    let mut body = col().w_full().grow(1.0).shrink().min_h(0.0);
    match tabs.active_tab() {
        Some(tab) => {
            let shown = inspector::tab_view(app, cx, ui, id, tab);
            let name = match (tab, tab.scope()) {
                (super::tabs::Tab::Diff { display, .. }, Some(scope)) => format!("{display}, {scope}"),
                (super::tabs::Tab::Diff { display, .. } | super::tabs::Tab::File { display, .. }, _) => display.clone(),
                (super::tabs::Tab::Commit { subject, .. }, _) => subject.clone(),
                (super::tabs::Tab::Agent { title, .. }, _) => title.clone(),
            };
            body = body.child(chat.inert()).child(
                col()
                    .key(format!("tab-{}", tab.key()))
                    .role("tabpanel")
                    .label(name)
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(ui.t.background)
                    .transition(rune::Transition::none())
                    .child(shown),
            );
        }
        None => body = body.child(chat),
    }
    let mut out = row().w_full().h_full().child(main.child(body));
    if !s.is_plain() {
        out = out.child(inspector::rail(app, cx, ui, id));
        if !inspector::rail_open(app, id) {
            out = peek::anchor(out, Side::Right, &ui.window);
        }
    }
    out
}

fn header(app: &App, cx: &mut Cx<App>, ui: &mut Ui, s: &SessionView, tabs: &super::tabs::ChatTabs) -> El {
    let t = ui.t.clone();
    let toggle = ui.is_main() && !app.sidebar_open;
    let mut bar = row().w_full().h(35.0).gap(4.0).pl(if toggle { 6.0 } else { 0.0 }).pr(8.0).center_y().window_drag_thresholded();
    if toggle {
        bar = bar.child(ui::icon_button(&icons::PANEL_LEFT, "Show sidebar (Ctrl+B)").on_press(|app: &mut App| app.toggle_sidebar()).build(&t).key("show-sidebar"));
    }
    bar = bar.child(tab_strip::view(app, cx, ui, s, tabs));
    if !s.is_plain() {
        if !is_remote(&s.id) {
            bar = bar.child(platform::open_in_button(app, ui, &s.id));
        }
        // While the rail shows, its own header has the hide button.
        if !inspector::rail_open(app, &s.id) {
            let id = s.id.clone();
            let show = ui::icon_button(&icons::PANEL_RIGHT, "Show details")
                .help("Show details (Ctrl+Shift+B)")
                .on_press(move |app: &mut App| inspector::toggle_rail(app, &id))
                .build(&t)
                .key("show-details")
                .expanded(false);
            bar = bar.child(show);
        }
    }
    col().w_full().child(bar).child(ui::hairline(&t))
}

fn column(child: El) -> El {
    col().w_full().items_center().child(col().w_full().max_w(transcript::COLUMN).px(24.0).pt(16.0).child(child))
}

/// What became of an ended chat's worktree, and its folder when it is still on disk
/// (`lib/workspace.ts`).
fn worktree_outcome(s: &SessionView) -> Option<(&'static str, Option<&str>)> {
    let w = s.workspace.as_ref().filter(|w| s.is_terminated && w.kind == "worktree")?;
    match w.state.as_str() {
        "kept" => Some(("The worktree was kept because it has uncommitted changes.", w.path.as_deref())),
        "removed" if w.note.as_deref() == Some("The branch was kept") => Some(("The worktree was removed. The branch was kept.", None)),
        "removed" => Some(("The worktree was removed.", None)),
        _ => None,
    }
}

fn worktree_note(app: &App, ui: &Ui, s: &SessionView) -> Option<El> {
    let (message, folder) = worktree_outcome(s)?;
    let body = folder.filter(|_| !is_remote(&s.id)).map(|folder| {
        let (id, folder) = (s.id.clone(), folder.to_owned());
        let open = ui::button("Open folder", Variant::Secondary)
            .size(Size::Sm)
            .on_press(move |app: &mut App, tx: &mut Tx| super::open_folder(app, &id, &folder, tx))
            .build(&ui.t);
        let error = app.chat.folder_errors.get(&s.id).map(|e| ui::error_text(&ui.t, e));
        col().gap(6.0).pl(24.0).items_start().child(open).children(error)
    });
    Some(column(banner(&ui.t, false, message, None, body)))
}

/// What went wrong in the project's setup of a live chat's worktree; the only thing noted on one that is ready.
fn setup_problem(s: &SessionView) -> Option<&str> {
    let w = s.workspace.as_ref().filter(|w| !s.is_terminated && w.kind == "worktree" && w.state == "ready")?;
    w.note.as_deref().filter(|n| !n.is_empty())
}

fn setup_note(ui: &Ui, s: &SessionView) -> Option<El> {
    let t = &ui.t;
    let why = ui::label(setup_problem(s)?, CAPTION.mono(), t.muted).wrap_anywhere().selectable(true);
    let body = col().key("setup-problem").w_full().max_h(192.0).pl(24.0).scroll(ScrollSpec { stick_bottom: false }).child(why).bar(t);
    Some(column(banner(t, false, "The worktree's setup did not finish. The agent works without it.", None, Some(body))))
}

fn message_box(app: &App, cx: &mut Cx<App>, ui: &mut Ui, s: &SessionView) -> El {
    let conversation = app.data.conversation(&s.id).conversation;
    let placeholder = match conversation.as_ref().map_or("connecting", |c| c.controller.as_str()) {
        "hibernated" | "stopped" => "Send a message to resume this chat".to_owned(),
        "busy" => "Send another message (it waits for this turn)".to_owned(),
        _ => format!("Message {}", super::agent_name(s)),
    };
    let disabled = s.is_terminated.then_some("This chat is done.");
    let over = inspector::box_tabs(app, cx, ui, s);
    composer::message_box(app, cx, ui, composer::Message { chat: &s.id, placeholder: &placeholder, disabled, over })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Workspace;

    #[test]
    fn a_ready_worktrees_note_is_about_its_setup() {
        let w = Workspace { kind: "worktree".into(), state: "ready".into(), note: Some("npm ci failed".into()), ..Default::default() };
        let mut s = SessionView { workspace: Some(w), ..Default::default() };
        assert_eq!(setup_problem(&s), Some("npm ci failed"));
        s.is_terminated = true;
        assert_eq!(setup_problem(&s), None);
    }

    #[test]
    fn an_ended_chat_says_what_became_of_its_worktree() {
        let w = Workspace { kind: "worktree".into(), path: Some("/w".into()), state: "kept".into(), ..Default::default() };
        let mut s = SessionView { workspace: Some(w), ..Default::default() };
        assert!(worktree_outcome(&s).is_none());
        s.is_terminated = true;
        assert_eq!(worktree_outcome(&s).and_then(|o| o.1), Some("/w"));
        let w = s.workspace.as_mut().unwrap();
        (w.state, w.note) = ("removed".into(), Some("The branch was kept".into()));
        assert_eq!(worktree_outcome(&s), Some(("The worktree was removed. The branch was kept.", None)));
    }
}
