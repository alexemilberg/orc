//! Done, archive and end, with their confirmations, and a chat's right-click menu (`EndChat.tsx`, `ChatContextMenu.tsx`).

use rune::{El, Tx, col};

use super::chats;
use crate::app::App;
use crate::icons;
use crate::platform;
use crate::schedules::{self, Target};
use crate::ui::{self, Modal, Size, Ui, Variant, button};
use crate::wire::SessionView;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Archive,
    End,
}

/// The confirmation on screen, or the one closing.
#[derive(Clone)]
pub struct Ask {
    kind: Kind,
    chat: String,
    title: String,
    plain: bool,
    /// The window it was asked in, as in `Ui::window`.
    window: String,
    open: bool,
    busy: bool,
    error: Option<String>,
}

/// Marks a chat done at once, or takes that back. Nothing stops yet: the daemon ends the chat after the time set in Settings → Chats.
pub fn set_done(app: &mut App, chat: &str, done: bool, _: &mut Tx) {
    let (id, own) = (chat.to_owned(), chat.to_owned());
    app.spawn(
        move |api| api.session(&id, if done { "POST" } else { "DELETE" }, "/finish", None),
        move |app, res, tx| match res {
            Ok(_) if done => app.chat_closed(&own, tx),
            Ok(_) => {}
            Err(e) => eprintln!("Could not {}: {e}", if done { "mark the chat done" } else { "undo done" }),
        },
    );
}

/// Asks whether to archive a chat, and does so on yes; or brings it back at once.
pub fn set_archived(app: &mut App, chat: &str, archived: bool, tx: &mut Tx) {
    if archived {
        return ask(app, Kind::Archive, chat, tx);
    }
    let id = chat.to_owned();
    app.spawn(
        move |api| api.session(&id, "DELETE", "/done", None),
        |_, res, _| {
            if let Err(e) = res {
                eprintln!("Could not unarchive the chat: {e}");
            }
        },
    );
}

/// Asks whether to end a chat now rather than when its time is up.
pub fn end_now(app: &mut App, chat: &str, tx: &mut Tx) {
    ask(app, Kind::End, chat, tx);
}

fn ask(app: &mut App, kind: Kind, chat: &str, tx: &mut Tx) {
    let Some(s) = app.data.session(chat) else { return };
    let window = tx.window_key().filter(|k| k.starts_with("chat:")).unwrap_or(crate::app::MAIN_WINDOW).to_owned();
    app.sidebar.ask = Some(Ask { kind, chat: chat.to_owned(), title: s.title(), plain: s.is_plain(), window, open: true, busy: false, error: None });
}

pub fn asking(app: &App) -> bool {
    app.sidebar.ask.as_ref().is_some_and(|a| a.open)
}

fn cancel(app: &mut App) {
    if let Some(a) = &mut app.sidebar.ask {
        a.open &= a.busy;
    }
}

fn confirm(app: &mut App) {
    let Some(a) = app.sidebar.ask.as_mut().filter(|a| a.open && !a.busy) else { return };
    (a.busy, a.error) = (true, None);
    let (kind, id, own) = (a.kind, a.chat.clone(), a.chat.clone());
    app.spawn(
        // The daemon calls off a scheduled end in the same step: archived and done exclude each other.
        move |api| match kind {
            Kind::Archive => api.session(&id, "POST", "/done", None),
            Kind::End => api.session(&id, "DELETE", "", None),
        },
        move |app, res, tx| {
            let Some(a) = app.sidebar.ask.as_mut() else { return };
            a.busy = false;
            match res {
                Ok(_) => {
                    a.open = false;
                    app.chat_closed(&own, tx);
                }
                Err(e) => a.error = Some(e.message),
            }
        },
    );
}

pub fn overlays(app: &App, ui: &mut Ui) {
    menu(app, ui);
    let Some(a) = app.sidebar.ask.as_ref().filter(|a| a.window == ui.window) else { return };
    let (title, words, go, going) = match (a.kind, a.plain) {
        (Kind::Archive, plain) => (
            format!("Archive “{}”?", a.title),
            if plain {
                "The chat leaves the sidebar, and Claude is not stopped. A message brings it back. To have it end, mark it done instead."
            } else {
                "The chat leaves the sidebar, but nothing is cleaned up: its worktree, branch and changes stay as they are, and the agent is not stopped. A message brings it back. To have it end and its worktree removed, mark it done instead."
            },
            "Archive",
            "Archiving…",
        ),
        (Kind::End, plain) => (
            format!("End “{}” now?", a.title),
            if plain {
                "It would end on its own later. Now, Claude stops. The conversation stays here, but you cannot send to it again."
            } else {
                "It would end on its own later. Now, the agent stops and the chat's worktree is removed. A worktree with uncommitted changes is kept, and so is a branch with commits. The conversation stays here, but you cannot send to it again."
            },
            "End now",
            "Ending…",
        ),
    };
    let mut body = col().w_full();
    if let Some(e) = &a.error {
        body = body.child(ui::error_text(&ui.t, e));
    }
    let buttons = vec![
        button("Cancel", Variant::Secondary).size(Size::Sm).disabled(a.busy).on_press(cancel).build(&ui.t).key("ask-cancel"),
        button(if a.busy { going } else { go }, Variant::Primary).size(Size::Sm).disabled(a.busy).on_press(confirm).build(&ui.t).key("ask-go"),
    ];
    let modal = Modal { key: "ask-chat", title, description: Some(words.into()), width: 448.0, open: a.open };
    modal.show(ui, |app, _| cancel(app), body, buttons);
}

fn menu_key(window: &str, chat: &str) -> String {
    format!("chat-menu/{window}/{chat}")
}

/// The right-click menu of a chat, over `trigger`, wherever the chat is listed (`ChatContextMenu`).
/// The menu itself is drawn once a window, so a chat can be listed twice.
pub fn chat_menu(_app: &App, ui: &mut Ui, chat: &SessionView, trigger: El) -> El {
    let key = menu_key(&ui.window, &chat.id);
    trigger.on_secondary_press(move |app: &mut App, at, _| app.open_menu_at(&key, at))
}

fn menu(app: &App, ui: &mut Ui) {
    let prefix = menu_key(&ui.window, "");
    let Some(open) = app.menu().filter(|m| m.key.starts_with(&prefix)) else { return };
    let Some(s) = app.data.session(&open.key[prefix.len()..]) else { return };
    let item = |label: &str, icon, act: fn(&mut App, &str, &mut Tx)| {
        let id = s.id.clone();
        ui::item(label, move |app, tx| act(app, &id, tx)).icon(icon)
    };
    let mut m = ui::context_menu(app, &open.key, rune::el());
    // A chat's own window finds it through its project; a plain chat has none.
    if !s.is_plain() {
        m = m.item(item("Open in new window", &icons::APP_WINDOW, platform::open_chat_window));
    }
    if !s.is_terminated {
        m = m.item(item("Schedule a follow-up…", &icons::CALENDAR_PLUS, |app, id, tx| schedules::open_dialog(app, Target::Chat(id.to_owned()), tx)));
        if chats::is_set(&s.ends_at) {
            m = m.item(item("Undo done", &icons::UNDO_2, |app, id, tx| set_done(app, id, false, tx)));
            m = m.separator().item(item("End now…", &icons::CIRCLE_STOP, end_now).danger(true));
        } else {
            m = m.item(if chats::is_set(&s.done_at) {
                item("Unarchive", &icons::ARCHIVE_RESTORE, |app, id, tx| set_archived(app, id, false, tx))
            } else {
                item("Archive…", &icons::ARCHIVE, |app, id, tx| set_archived(app, id, true, tx))
            });
            m = m.separator().item(item("Mark as done", &icons::CIRCLE_CHECK, |app, id, tx| set_done(app, id, true, tx)));
        }
    }
    let anchor = m.build(&ui.t.kit, &mut ui.layer);
    ui.layer.push(anchor);
}
