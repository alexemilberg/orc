//! The chats' rows: under their projects, in one list of recent ones, and the plain ones (`Sidebar.tsx`, `SidebarRecent.tsx`).

use std::f32::consts::PI;

use rune::{Color, Current, El, LoopSpec, Shadow, TextStyle, Transition, Tx, col, el, row};

use super::chats::{self, Stripe};
use super::{actions, pulls};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, CONTROL, LABEL, Theme, Tint, weight};
use crate::ui::{self, Size, Ui, icon_button};
use crate::wire::{SessionView, is_remote};

/// Rows this app lists are flush with the sidebar's edges, so their focus ring draws inside.
pub fn inner_ring(e: El, t: &Theme) -> El {
    e.focusable(true).focus_ring(2.0, -2.0, t.ring)
}

/// Follows the pointer and the keyboard's focus over a row and its buttons.
pub fn hot_row(id: String, e: El) -> El {
    let (hover, focus) = (id.clone(), id.clone());
    e.key(format!("row/{id}"))
        .on_hover_change(move |app: &mut App, on, _| mark(&mut app.sidebar.hot, &hover, on))
        .on_focus_within_change(move |app: &mut App, on, tx: &mut Tx| mark(&mut app.sidebar.focused, &focus, on && tx.focus_visible()))
}

fn mark(at: &mut Option<String>, id: &str, on: bool) {
    if on {
        *at = Some(id.to_owned());
    } else if at.as_deref() == Some(id) {
        *at = None;
    }
}

/// Buttons over the right end of a row.
pub fn over_right(buttons: Vec<El>) -> El {
    row().center_y().pin(None, Some(0.0), Some(6.0), Some(0.0)).transition(Transition::none()).children(buttons)
}

pub fn note(t: &Theme, words: &str) -> El {
    ui::label(words, CAPTION, t.passive).px(12.0).py(4.0)
}

fn host_icon(id: &str, name: &str, ink: Color) -> El {
    let mark = if is_remote(id) { &icons::SERVER } else { &icons::MONITOR };
    row().role("img").label(format!("On {name}")).help(name).child(ui::glyph(mark, 12.0, ink))
}

/// What a row's colours come down to.
struct Look {
    current: bool,
    hot: bool,
    tint: Option<Tint>,
}

impl Look {
    fn of(app: &App, s: &SessionView, tint: Option<Tint>) -> Self {
        Self { current: app.page_chat() == Some(s.id.as_str()), hot: app.sidebar.is_hot(&s.id), tint }
    }

    fn ink(&self, t: &Theme) -> Color {
        self.tint.map_or(if self.current || self.hot { t.text } else { t.muted }, |c| c.text)
    }

    fn font(&self) -> TextStyle {
        if self.tint.is_some() { weight(LABEL, 600.0) } else { LABEL }
    }

    fn fill(&self, t: &Theme) -> Option<Color> {
        match self.tint {
            _ if self.current => Some(t.active),
            Some(c) => Some(if self.hot { c.hover } else { c.fill }),
            None => self.hot.then_some(t.hover),
        }
    }

    /// The buttons that show take the place of the title's end.
    fn right(&self, s: &SessionView, rest: f32) -> f32 {
        if self.hot && !s.is_terminated { 56.0 } else { rest }
    }
}

fn open(s: &SessionView) -> impl Fn(&mut App, &mut Tx) + 'static {
    let (project, id) = (s.project_id.clone(), s.id.clone());
    move |app, tx| app.open_session(&project, &id, tx)
}

/// The row with its right-click menu and, while hot, its buttons.
fn whole(app: &App, ui: &mut Ui, s: &SessionView, look: &Look, button: El) -> El {
    let button = inner_ring(button.role("button").w_full().on_press(open(s)), &ui.t).key(format!("chat/{}", s.id));
    let button = if look.current { button.current(Current::Page) } else { button };
    let mut e = col().role("listitem").w_full().child(button);
    if look.hot && !s.is_terminated {
        e = e.child(over_right(row_actions(&ui.t, s, look.tint)));
    }
    let e = hot_row(s.id.clone(), e);
    actions::chat_menu(app, ui, s, e)
}

/// Archive or Unarchive, and Done or its undo. A chat marked done or archived is here only while it is on screen.
fn row_actions(t: &Theme, s: &SessionView, tint: Option<Tint>) -> Vec<El> {
    let (title, plain) = (s.title(), s.is_plain());
    let ends = s.ends_at.as_deref().filter(|e| !e.is_empty());
    // Archive's icon turns yellow and Done's green, but not on a filled row, where they would not read.
    let build = |icon, label: String, help: String, name: &str, lit: Option<Color>, act: fn(&mut App, &str, &mut Tx)| {
        let id = s.id.clone();
        let mut b = icon_button(icon, label).size(Size::Xs).help(help).on_press(move |app: &mut App, tx: &mut Tx| act(app, &id, tx));
        if let Some(c) = tint {
            b = b.ink(c.text);
        } else if let Some(c) = lit {
            b = b.lit(c);
        }
        b.build(t).key(format!("{name}/{}", s.id))
    };
    let archive = if chats::is_set(&s.done_at) {
        build(&icons::ARCHIVE_RESTORE, format!("Unarchive {title}"), "Unarchive".into(), "unarchive", None, |app, id, tx| actions::set_archived(app, id, false, tx))
    } else {
        let help = if plain { "Archive" } else { "Archive (keeps the worktree)" };
        build(&icons::ARCHIVE, format!("Archive {title}"), help.into(), "archive", Some(t.tint_asking.fill), |app, id, tx| actions::set_archived(app, id, true, tx))
    };
    match ends {
        Some(at) => {
            let help = format!("Undo done (it would end {})", chats::ends_label(at, chats::now_ms()));
            vec![build(&icons::UNDO_2, format!("Undo done: {title}"), help, "undo", None, |app, id, tx| actions::set_done(app, id, false, tx))]
        }
        None => {
            let help = if plain { "Done (ends the chat later)" } else { "Done (ends the chat and removes the worktree later)" };
            vec![archive, build(&icons::CIRCLE_CHECK, format!("Mark {title} as done"), help.into(), "done", Some(t.tint_ready.fill), |app, id, tx| actions::set_done(app, id, true, tx))]
        }
    }
}

fn line(look: &Look, t: &Theme, s: &SessionView, left: f32) -> El {
    let e = row().h(32.0).gap(8.0).center_y().pl(left).pr(look.right(s, 12.0));
    look.fill(t).into_iter().fold(e, El::fill)
}

/// A coding chat under its project. A quiet one has no glyph: only working and waiting are marked.
pub fn project_chat(app: &App, ui: &mut Ui, s: &SessionView) -> El {
    let t = ui.t.clone();
    let look = Look::of(app, s, super::row_tint(app, &t, s));
    let ink = look.tint.map(|c| c.text);
    let title = s.title();
    let mut e = line(&look, &t, s, 22.0)
        .label(title.clone())
        .help(format!("{title} ({})", s.status_text()))
        .child(ui::label(title, look.font(), look.ink(&t)).truncate().grow(1.0).shrink());
    if matches!(s.status.as_str(), "working" | "needs_input") {
        e = e.child(ui::session_glyph(&t, s, ink));
    }
    let e = e.children(pulls::icon(ui, s, ink));
    whole(app, ui, s, &look, e)
}

/// A plain chat, with an icon for its computer when there are several.
pub fn plain_chat(app: &App, ui: &mut Ui, s: &SessionView) -> El {
    let t = ui.t.clone();
    let look = Look::of(app, s, super::row_tint(app, &t, s));
    let computer = app.data.daemon_label(&s.id);
    let title = s.title();
    let on = computer.map(|c| format!("\nOn {c}")).unwrap_or_default();
    let host_ink = look.tint.map_or(t.passive, |c| c.text.alpha(0.8));
    let e = line(&look, &t, s, 14.0)
        .label(title.clone())
        .help(format!("{title} ({}){on}", s.status_text()))
        .child(ui::session_glyph(&t, s, look.tint.map(|c| c.text)))
        .children(computer.map(|c| host_icon(&s.id, c, host_ink)))
        .child(ui::label(title, look.font(), look.ink(&t)).truncate().grow(1.0).shrink());
    whole(app, ui, s, &look, e)
}

/// A recent chat: its project over its title, and its status as the card's right edge.
/// `still`: the user wants less motion.
pub fn card(app: &App, ui: &mut Ui, s: &SessionView, still: bool) -> El {
    let t = ui.t.clone();
    let stripe = chats::stripe(s, super::is_unseen(app, &s.id));
    // Only a finished turn not yet seen fills the card; every other status is the edge alone.
    let tint = if stripe == Some(Stripe::Ready) { super::row_tint(app, &t, s) } else { None };
    let look = Look::of(app, s, tint);
    let title = s.title();
    let found = app.data.projects.iter().position(|p| p.id == s.project_id);
    let project = found.map_or("Unknown project", |i| &app.data.projects[i].name);
    let hue = found.map_or(t.muted, |i| t.hues[i % t.hues.len()]);
    let daemon = app.data.daemon_label(&s.project_id);
    let ink = tint.map(|c| c.text);

    let mut marker = el().size(8.0, 8.0).radius(2.0).fill(hue);
    if let Some(c) = ink {
        marker = marker.box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: c.alpha(0.4), inset: false });
    }
    let head_ink = ink.map_or(t.passive, |c| c.alpha(0.8));
    let head = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(marker)
        .child(ui::label(project, LABEL, head_ink).truncate().shrink())
        .children(daemon.map(|d| host_icon(&s.project_id, d, head_ink)))
        .children(pulls::icon(ui, s, ink.map(|c| c.alpha(0.8))));

    let place = daemon.map(|d| format!(" on {d}")).unwrap_or_default();
    let mut said = vec![format!("{title}, in {project}{place}")];
    said.extend(s.prs.iter().flatten().map(pulls::line));
    let fill = match tint {
        _ if look.current => Some(t.text.alpha(0.13)),
        Some(c) => Some(if look.hot { c.hover } else { c.fill }),
        None if look.hot => Some(t.text.alpha(0.08)),
        None => stripe.map(|_| t.text.alpha(0.05)),
    };
    let e = col()
        .gap(2.0)
        .py(6.0)
        .pl(12.0)
        .pr(look.right(s, 12.0))
        .label(said.join("; "))
        .help(format!("{project}{}\n{title} ({})", daemon.map(|d| format!(" ({d})")).unwrap_or_default(), s.status_text()))
        .child(head)
        .child(ui::label(title, weight(LABEL, 600.0), look.ink(&t)).truncate().w_full())
        .children(stripe.map(|s| edge(&t, s, tint, still)).unwrap_or_default());
    let e = fill.into_iter().fold(e, El::fill);
    whole(app, ui, s, &look, e)
}

/// The 3px at a card's right. A working chat's breathes, with a wash just inside it, so a running chat reads as alive.
fn edge(t: &Theme, stripe: Stripe, tint: Option<Tint>, still: bool) -> Vec<El> {
    let bar = |c: Color| el().w(3.0).pin(None, Some(0.0), Some(0.0), Some(0.0)).fill(c);
    let color = match stripe {
        Stripe::Working if still => t.tint_working.fill,
        Stripe::Working => {
            let c = t.tint_working.fill;
            let wash = el().w(14.0).pin(None, Some(0.0), Some(3.0), Some(0.0)).linear_gradient(PI / 2.0, [(0.0, c.alpha(0.0)), (1.0, c.alpha(0.3))]);
            return vec![wash.looping(LoopSpec::opacity(1.8, 0.0, 0.0, 1.0)), bar(c).looping(LoopSpec::opacity(1.8, 0.0, 0.4, 1.0))];
        }
        Stripe::Settled => t.passive,
        // On a filled card the same hue would vanish, so it takes the fill's text colour.
        _ if tint.is_some() => tint.map_or(t.passive, |c| c.text),
        Stripe::Asking => t.tint_asking.fill,
        Stripe::Ready => t.tint_ready.fill,
        Stripe::Failed => t.tint_failed.fill,
    };
    vec![bar(color)]
}

/// A project's own row: all of it shows or hides its chats, and the arrow opens its page.
pub fn project(app: &App, ui: &Ui, p: &crate::wire::ProjectSummary) -> El {
    let t = &ui.t;
    let hot = app.sidebar.is_hot(&p.id);
    let selected = matches!(&app.page, crate::app::Page::Project { id, .. } if *id == p.id);
    let open = app.sidebar.expanded.contains(&p.id);
    let ink = if hot || selected { t.text } else { t.muted };
    let (mark, mark_ink) = match () {
        _ if p.folder_missing => (&icons::FOLDER_X, t.passive),
        _ if open => (&icons::FOLDER_OPEN, ink),
        _ => (&icons::FOLDER, ink),
    };
    let missing = if p.folder_missing { " (folder missing)" } else { "" };
    let toggle = p.id.clone();
    let mut button = row()
        .role("button")
        .label(format!("{}{missing}", p.name))
        .help(format!("{}{missing}", p.path))
        .expanded(open)
        .w_full()
        .h(32.0)
        .gap(7.0)
        .center_y()
        .pl(13.0)
        .pr(if hot { 36.0 } else { 12.0 })
        .child(ui::glyph(mark, 14.0, mark_ink))
        .child(ui::label(&p.name, CONTROL, ink).truncate().shrink())
        .on_press(move |app: &mut App| super::toggle_project(app, &toggle));
    if selected {
        button = button.fill(t.active);
    } else if hot {
        button = button.fill(t.hover);
    }
    let mut e = col().w_full().child(inner_ring(button, t).key(format!("project/{}", p.id)));
    if hot {
        let id = p.id.clone();
        let mut b = icon_button(&icons::ARROW_RIGHT, format!("Open {}", p.name))
            .size(Size::Xs)
            .help("Open project page")
            .on_press(move |app: &mut App, tx: &mut Tx| app.open_project(&id, tx))
            .build(t)
            .key(format!("open/{}", p.id));
        if selected {
            b = b.current(Current::Page);
        }
        e = e.child(over_right(vec![b]));
    }
    hot_row(p.id.clone(), e)
}

/// The list's chats, or what to say when it has none.
pub fn list(app: &App, ui: &mut Ui, all: &[&SessionView], name: &str, draw: impl Fn(&App, &mut Ui, &SessionView) -> El) -> El {
    let shown = chats::recent(all.iter().copied(), app.page_chat());
    if shown.is_empty() {
        return note(&ui.t, if all.is_empty() { "No chats yet" } else { "No open chats" });
    }
    let rows: Vec<El> = shown.into_iter().map(|s| draw(app, ui, s)).collect();
    col().role("list").label(name).w_full().children(rows)
}
