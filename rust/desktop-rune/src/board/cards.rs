//! One card of the board: an idea, an open chat, or one that is closed.

use rune::{Cursor, El, Icon, Tx, col, row};

use super::ideas::{Closed, Lane, reopen};
use super::lanes::Card;
use super::{change_ideas, dialog, ideas, reopen_chat, start, time};
use crate::app::App;
use crate::icons;
use crate::sidebar;
use crate::theme::{CONTROL, LABEL, RADIUS, Theme, weight};
use crate::ui::{self, Size, Ui, Variant, glyph, icon_button, label};
use crate::wire::{SessionView, is_remote};

/// What every card shares: its title and optional body, one line of facts, and its buttons, shown under the pointer.
#[derive(Default)]
struct Frame<'a> {
    label: String,
    title: String,
    body: &'a str,
    /// Muted, for a card in Done or Won't do.
    closed: bool,
    struck: bool,
    place: Option<El>,
    status: Option<El>,
    actions: Vec<El>,
    error: Option<&'a str>,
    disabled: bool,
}

impl Frame<'_> {
    fn build(self, t: &Theme) -> El {
        let font = weight(CONTROL, if self.closed { 400.0 } else { 500.0 }).lh(19.0);
        let mut title = label(&self.title, font, if self.closed { t.muted } else { t.text }).max_lines(2).w_full();
        if self.struck {
            title = title.strike(0, self.title.len(), Some(t.passive));
        }
        let mut words = col().w_full().padding(12.0).gap(6.0).child(title);
        if !self.body.is_empty() {
            words = words.child(label(self.body, LABEL.lh(18.0), t.muted).max_lines(2).w_full());
        }
        if self.place.is_some() || self.status.is_some() {
            let mut facts = row().w_full().mt(4.0).gap(12.0).center_y();
            facts = facts.child(row().grow(1.0).shrink().gap(6.0).center_y().children(self.place));
            words = words.child(facts.children(self.status));
        }
        if let Some(e) = self.error {
            words = words.child(ui::error_text(t, e));
        }
        let mut card = col().w_full().role("button").label(self.label).radius(RADIUS).fill(t.card).hover_group().hover_fill(t.secondary).focusable(true).child(words);
        if !self.actions.is_empty() {
            card = card.child(row().pin(None, Some(6.0), Some(6.0), None).radius(RADIUS).fill(t.secondary).group_opacity(0.0, 1.0).children(self.actions));
        }
        if self.disabled { card.disabled(true) } else { card }
    }
}

fn action(t: &Theme, key: String, icon: &'static Icon, help: impl Into<String>, name: String, act: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    icon_button(icon, help).size(Size::Xs).on_press(act).build(t).label(name).key(key)
}

/// A project's line on a card; with several hosts a chat's has an icon for the one it is on.
fn place(t: &Theme, name: String, host: Option<(&'static Icon, String)>) -> El {
    let mut e = row().shrink().gap(6.0).center_y().child(glyph(&icons::FOLDER, 12.0, t.muted)).child(label(name, LABEL, t.muted).truncate().shrink());
    if let Some((icon, name)) = host {
        e = e.child(glyph(icon, 12.0, t.muted).label(format!("On {name}")).help(name));
    }
    e
}

fn idea_place(app: &App, t: &Theme, project: Option<&str>) -> Option<El> {
    let p = app.data.project(project?)?;
    Some(place(t, super::view::project_label(app, p), None))
}

fn chat_place(app: &App, t: &Theme, s: &SessionView) -> Option<El> {
    let p = app.data.project(&s.project_id)?;
    let icon = if is_remote(&s.id) { &icons::SERVER } else { &icons::MONITOR };
    Some(place(t, p.name.clone(), app.data.daemon_label(&s.id).map(|host| (icon, host.to_owned()))))
}

fn words(t: &Theme, s: impl Into<String>) -> El {
    label(s, LABEL, t.muted)
}

/// The card, ready to be dragged by the lane that holds it.
pub fn view(app: &App, ui: &mut Ui, card: Card, now: i64) -> El {
    let t = ui.t.clone();
    let closed = matches!(card.lane(), Lane::Done | Lane::WontDo);
    let e = match card {
        Card::Idea(i) if i.lane() == Lane::Ideas => waiting(app, &t, card),
        Card::Idea(_) if !closed => {
            let status = Some(words(&t, "Chat not loaded"));
            Frame { label: format!("Open chat: {}", card.title()), title: card.title(), place: card_place(app, &t, card), status, disabled: true, ..Frame::default() }.build(&t)
        }
        Card::Idea(_) => closed_idea(app, &t, card),
        Card::Chat(s, _) => {
            let e = if closed { closed_chat(app, &t, card, s, now) } else { open_chat(app, &t, card, s) };
            let (project, id) = (s.project_id.clone(), s.id.clone());
            let e = e.key(card.key()).on_press(move |app: &mut App, tx: &mut Tx| app.open_session(&project, &id, tx));
            return grab(sidebar::chat_menu(app, ui, s, e), card);
        }
    };
    grab(e.key(card.key()), card)
}

fn grab(e: El, card: Card) -> El {
    if card.movable() { e.cursor(Cursor::Grab) } else { e }
}

fn card_place(app: &App, t: &Theme, card: Card) -> Option<El> {
    match card {
        Card::Idea(i) => idea_place(app, t, i.project_id.as_deref()),
        Card::Chat(s, _) => chat_place(app, t, s),
    }
}

/// An idea waiting to start: drag it, start it, set it aside, or press it to edit.
fn waiting(app: &App, t: &Theme, card: Card) -> El {
    let Card::Idea(i) = card else { return rune::el() };
    let title = card.title();
    let help = match i.project_id.as_deref().and_then(|id| app.data.project(id)) {
        Some(p) => format!("Start a chat in {}", super::view::project_label(app, p)),
        None => "Start a chat".into(),
    };
    let starting = app.board.starting.contains(&i.id);
    let (edit, go, drop) = (i.id.clone(), i.id.clone(), i.id.clone());
    Frame {
        label: format!("Edit idea: {title}"),
        body: i.body(),
        place: Some(card_place(app, t, card).unwrap_or_else(|| place(t, "No project yet".into(), None))),
        status: starting.then(|| ui::loading(t, "Starting the chat…")),
        error: app.board.errors.get(&i.id).map(String::as_str),
        disabled: starting,
        actions: if starting { vec![] } else { vec![
            action(t, format!("start-{}", i.id), &icons::PLAY, help, format!("Start a chat: {title}"), move |app, tx| start(app, &go, tx)),
            action(t, format!("wont-do-{}", i.id), &icons::BAN, "Won't do", format!("Won't do: {title}"), move |app, _| {
                change_ideas(app, |list| ideas::close(list, &drop, Closed::WontDo, super::now()));
            }),
        ] },
        title,
        ..Frame::default()
    }
    .build(t)
    .on_press(move |app: &mut App, tx: &mut Tx| dialog::edit_idea(app, &edit, tx))
}

/// An open chat: press it to open the chat; Done marks it done.
fn open_chat(app: &App, t: &Theme, card: Card, s: &SessionView) -> El {
    let (title, id) = (card.title(), s.id.clone());
    let help = "Done (ends the chat and removes the worktree later)";
    Frame {
        label: format!("Open chat: {title}"),
        place: card_place(app, t, card),
        status: Some(row().gap(6.0).center_y().child(ui::session_glyph(t, s, None)).child(words(t, s.status_text()))),
        actions: vec![action(t, format!("done-{id}"), &icons::CIRCLE_CHECK, help, format!("Mark done: {title}"), {
            move |app, tx| sidebar::set_done(app, &id, true, tx)
        })],
        title,
        ..Frame::default()
    }
    .build(t)
}

/// An idea in Done or Won't do: press one that never started to edit it.
fn closed_idea(app: &App, t: &Theme, card: Card) -> El {
    let Card::Idea(i) = card else { return rune::el() };
    let title = card.title();
    let mut frame = Frame {
        label: title.clone(),
        struck: i.closed == Some(Closed::WontDo),
        closed: true,
        place: card_place(app, t, card),
        title: title.clone(),
        ..Frame::default()
    };
    if i.session_id.is_some() {
        return frame.build(t);
    }
    let (edit, back, gone) = (i.id.clone(), i.id.clone(), i.id.clone());
    frame.actions = vec![
        action(t, format!("reopen-{}", i.id), &icons::ROTATE_CCW, "Reopen (back to Ideas)", format!("Reopen: {title}"), move |app, _| {
            change_ideas(app, |list| reopen(list, &back));
        }),
        icon_button(&icons::TRASH_2, "Delete from the board")
            .variant(Variant::DestructiveGhost)
            .size(Size::Xs)
            .on_press(move |app: &mut App| dialog::remove(app, &gone))
            .build(t)
            .label(format!("Delete: {title}"))
            .key(format!("delete-{}", i.id)),
    ];
    frame.build(t).on_press(move |app: &mut App, tx: &mut Tx| dialog::edit_idea(app, &edit, tx))
}

/// A chat marked done or archived: press it to open the chat. One marked done can be cleaned up now, before its time.
fn closed_chat(app: &App, t: &Theme, card: Card, s: &SessionView, now: i64) -> El {
    let (title, id) = (card.title(), s.id.clone());
    let back = move |app: &mut App, tx: &mut Tx| reopen_chat(app, &id, tx);
    let (status, actions) = match &s.ends_at {
        Some(at) => {
            let undo = action(t, format!("undo-{}", s.id), &icons::UNDO_2, "Undo done (back to Started)", format!("Undo done: {title}"), back);
            let gone = s.id.clone();
            let clean_up = icon_button(&icons::TRASH_2, "Clean up now (ends the chat and removes its worktree)")
                .variant(Variant::DestructiveGhost)
                .size(Size::Xs)
                .on_press(move |app: &mut App, tx: &mut Tx| sidebar::end_now(app, &gone, tx))
                .build(t)
                .label(format!("Clean up now: {title}"))
                .key(format!("clean-up-{}", s.id));
            (format!("Ends {}", time::ends_at_label(at, now)), vec![undo, clean_up])
        }
        None => {
            let undo = action(t, format!("undo-{}", s.id), &icons::ARCHIVE_RESTORE, "Unarchive (back to Started)", format!("Unarchive: {title}"), back);
            ("Archived".into(), vec![undo])
        }
    };
    Frame { label: title.clone(), title, closed: true, place: card_place(app, t, card), status: Some(words(t, status)), actions, ..Frame::default() }.build(t)
}
