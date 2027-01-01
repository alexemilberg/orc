//! The sidebar's frame: its header, what each mode lists, the footer and the edge that resizes it (`Sidebar.tsx`).

use rune::{Current, Cursor, Cx, Drag, El, Icon, Key, Phase, ScrollSpec, Tx, col, el, row};
use serde::Deserialize;

use super::{chats, rows, usage_view};
use crate::peek::{self, Side};
use crate::app::{App, Mode, Page};
use crate::composer::{self, NewChat};
use crate::icons;
use crate::theme::{CAPTION, CONTROL};
use crate::ui::{self, Size, Ui, icon_button};
use crate::wire::{DaemonState, FailReason, LOCAL_DAEMON, SessionView};
use crate::{bots, projects, schedules, settings};
use crate::ui::Scrolls as _;

pub const WIDTH: &str = "orc.sidebar-width";
pub const LAYOUT: &str = "orc.sidebar.layout";
pub const DEFAULT_WIDTH: f32 = 240.0;
const MIN: f32 = 180.0;
const MAX: f32 = 520.0;
/// How close to the window's edge the pointer brings a hidden sidebar in; less beside the page's bar, whose first button
/// is there.
const EDGE: f32 = 10.0;
const EDGE_BESIDE_BAR: f32 = 6.0;
const BAR: f32 = 36.0;

pub fn clamp(width: f32) -> f32 {
    width.clamp(MIN, MAX).round()
}

pub fn view(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    let width = app.sidebar.width.min(ui.size.0 * 0.45);
    let top = cx.layout_with("main", |r| r[1]).unwrap_or(0.0);
    // Both go on the layer: the page is drawn after the sidebar, and would cover them.
    if app.sidebar_open {
        ui.layer.push(handle(app, ui).pin(Some(width - 4.0), Some(top), None, Some(0.0)));
        return frame(app, cx, ui, width).h_full();
    }
    let window = ui.window.clone();
    let strip = |key: &str, width: f32| peek::band(Side::Left, &window).key(key).w(width);
    ui.layer.push(strip("sidebar-edge", EDGE).pin(Some(0.0), Some(top + BAR), None, Some(0.0)));
    ui.layer.push(strip("sidebar-edge-bar", EDGE_BESIDE_BAR).h(BAR).pin(Some(0.0), Some(top), None, None));
    if peek::mounted(app, Side::Left, &window) {
        let slot = ui.layer.len();
        let panel = frame(app, cx, ui, width).child(handle(app, ui).pin(None, Some(0.0), Some(-4.0), Some(0.0)));
        // Under what its own rows open.
        ui.layer.insert(slot, peek::overlay(app, &ui.t, Side::Left, &window, width, top, panel));
    }
    el()
}

fn frame(app: &App, cx: &mut Cx<App>, ui: &mut Ui, width: f32) -> El {
    let t = ui.t.clone();
    let ready = app.data.daemons().iter().any(|d| d.state.is_ready());
    let mut e = col()
        .key("sidebar")
        .role("complementary")
        .label("Sidebar")
        .w(width)
        .fill(t.sidebar)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .child(header(app, ui).key("sidebar-head"));
    e = match app.mode {
        Mode::Bots => e.child(col().key("bots").w_full().grow(1.0).shrink().child(bots::sidebar(app, cx, ui))),
        Mode::Chat => e.child(links(app, ui).key("sidebar-links")).child(plain_header(ui, ready).key("list-head")).child(scroll(&t, "Chats", plain(app, ui))),
        Mode::Code => {
            let name = if app.sidebar.flat { "Chats" } else { "Projects" };
            let list = code(app, cx, ui, ready);
            e.child(links(app, ui).key("sidebar-links")).child(code_header(app, ui, ready).key("list-head")).child(scroll(&t, name, list))
        }
    };
    if ready {
        e = e.child(usage_view::view(app, cx, ui).key("usage"));
    }
    e.child(footer(app, ui).key("sidebar-foot"))
}

fn scroll(t: &crate::theme::Theme, name: &str, body: El) -> El {
    col()
        .key("sidebar-scroll")
        .role("navigation")
        .label(name)
        .w_full()
        .grow(1.0)
        .shrink()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().pb(8.0).child(body))
        .bar(t)
}

// ── The header ──

fn header(app: &App, ui: &Ui) -> El {
    // While peeking, the button keeps the sidebar open.
    let (mark, name) = if app.sidebar_open { (&icons::PANEL_LEFT_CLOSE, "Hide sidebar") } else { (&icons::PANEL_LEFT, "Show sidebar") };
    let toggle = icon_button(mark, name).help(format!("{name} (Ctrl+B)")).on_press(super::toggle).build(&ui.t).expanded(app.sidebar_open);
    row().w_full().h(36.0).px(6.0).center_y().child(toggle.key("sidebar-toggle")).child(ui::space()).child(mode_switch(app, ui))
}

/// Which chats the app shows; they never mix. Choosing the current one goes to its start page.
fn mode_switch(app: &App, ui: &Ui) -> El {
    let t = &ui.t;
    let option = |mode: Mode, name: &str, mark: &'static Icon| {
        let on = app.mode == mode;
        let e = row()
            .key(format!("mode-{}", mode.id()))
            .role("radio")
            .checked(on)
            .label(name)
            .help(name)
            .size(28.0, 24.0)
            .center()
            .radius(5.0)
            .focusable(true)
            .child(ui::glyph(mark, 14.0, if on || app.sidebar.is_hot(mode.id()) { t.text } else { t.muted }))
            .on_hover_change(move |app: &mut App, on, _| app.sidebar.hot = on.then(|| mode.id().to_owned()))
            .on_press(move |app: &mut App, tx: &mut Tx| if app.mode == mode { app.go_home(tx) } else { app.set_mode(mode, tx) });
        if on { e.fill(t.active) } else { e }
    };
    row()
        .role("radiogroup")
        .label("Mode")
        .h(28.0)
        .padding(2.0)
        .gap(2.0)
        .center_y()
        .radius(6.0)
        .fill(t.text.alpha(0.05))
        .child(option(Mode::Code, "Code", &icons::CODE_XML))
        .child(option(Mode::Chat, "Chat", &icons::MESSAGES_SQUARE))
        .child(option(Mode::Bots, "Bots", &icons::BOT))
}

// ── Board and Schedules ──

/// Code mode has both; chat mode only its own schedules.
fn links(app: &App, ui: &Ui) -> El {
    let mut e = col().w_full().pb(4.0);
    if app.mode == Mode::Code {
        let n = waiting_ideas(app);
        let said = format!("{n} {} waiting", if n == 1 { "idea" } else { "ideas" });
        e = e.child(link(app, ui, "Board", &icons::SQUARE_KANBAN, app.page == Page::Board, n, said, App::open_board));
    }
    let n = schedules::all(app).iter().filter(|s| s.enabled && schedule_mode(s) == app.mode).count();
    let said = format!("{n} {} on", if n == 1 { "schedule" } else { "schedules" });
    e.child(link(app, ui, "Schedules", &icons::CALENDAR_CLOCK, app.page == Page::Schedules, n, said, App::open_schedules))
}

fn schedule_mode(s: &schedules::Schedule) -> Mode {
    match s.kind.as_deref() {
        Some("bot") => Mode::Bots,
        Some("chat") => Mode::Chat,
        _ if s.project_id.is_empty() => Mode::Chat,
        _ => Mode::Code,
    }
}

/// Ideas on the board that no chat was started from.
fn waiting_ideas(app: &App) -> usize {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Idea {
        #[serde(default)]
        closed: serde_json::Value,
        #[serde(default)]
        session_id: Option<String>,
    }
    let unset = |v: &serde_json::Value| matches!(v, serde_json::Value::Null | serde_json::Value::Bool(false));
    let ideas: Vec<Idea> = app.prefs.get("orc.board.ideas").unwrap_or_default();
    ideas.iter().filter(|i| unset(&i.closed) && !chats::is_set(&i.session_id)).count()
}

#[expect(clippy::too_many_arguments, reason = "two rows of one shape")]
fn link(app: &App, ui: &Ui, name: &str, mark: &'static Icon, selected: bool, count: usize, said: String, open: fn(&mut App, &mut Tx)) -> El {
    let t = &ui.t;
    let hot = app.sidebar.is_hot(name);
    let ink = if hot || selected { t.text } else { t.muted };
    let mut e = row()
        .role("button")
        .label(name)
        .w_full()
        .h(32.0)
        .gap(7.0)
        .center_y()
        .pl(13.0)
        .pr(16.0)
        .child(ui::glyph(mark, 14.0, ink))
        .child(ui::label(name, CONTROL, ink).truncate().grow(1.0).shrink())
        .on_press(open);
    if count > 0 {
        e = e.child(ui::label(count.to_string(), CAPTION, t.passive).label(said));
    }
    if selected {
        e = e.fill(t.active).current(Current::Page);
    } else if hot {
        e = e.fill(t.hover);
    }
    rows::hot_row(name.to_owned(), rows::inner_ring(e, t))
}

// ── The lists ──

fn list_header(ui: &Ui, name: &str, buttons: Vec<El>) -> El {
    row()
        .w_full()
        .h(32.0)
        .pl(12.0)
        .pr(6.0)
        .center_y()
        .child(ui::label(name, CAPTION, ui.t.muted))
        .child(ui::space())
        .child(row().gap(2.0).center_y().children(buttons))
}

fn plain_header(ui: &Ui, ready: bool) -> El {
    let new = icon_button(&icons::MESSAGE_SQUARE_PLUS, "New chat").size(Size::Xs).disabled(!ready).on_press(App::go_home);
    list_header(ui, "Chats", vec![new.build(&ui.t).key("new-chat")])
}

fn code_header(app: &App, ui: &Ui, ready: bool) -> El {
    let t = &ui.t;
    let flat = app.sidebar.flat;
    let (mark, name) = if flat { (&icons::FOLDER_TREE, "Show chats by project") } else { (&icons::LIST, "Show recent chats") };
    let layout = icon_button(mark, name).size(Size::Xs).on_press(|app: &mut App| {
        app.sidebar.flat = !app.sidebar.flat;
        app.prefs.set(LAYOUT, if app.sidebar.flat { "recent" } else { "projects" });
    });
    let new = icon_button(&icons::MESSAGE_SQUARE_PLUS, "New chat")
        .size(Size::Xs)
        .disabled(!ready || app.data.projects.is_empty())
        .on_press(|app: &mut App, tx: &mut Tx| composer::open_new_chat(app, NewChat::default(), tx));
    let add = icon_button(&icons::FOLDER_PLUS, "Add project").size(Size::Xs).disabled(!ready).on_press(projects::open_add);
    let buttons = vec![layout.build(t).key("sidebar-layout"), new.build(t).key("new-chat"), add.build(t).key("add-project")];
    list_header(ui, if flat { "Chats" } else { "Projects" }, buttons)
}

fn listed(app: &App) -> Vec<&SessionView> {
    app.data.sessions.iter().filter(|s| chats::in_mode(app.mode, s)).collect()
}

/// The plain chats on every computer in one list; several computers each have an icon.
fn plain(app: &App, ui: &mut Ui) -> El {
    rows::list(app, ui, &listed(app), "Chats", rows::plain_chat)
}

fn code(app: &App, cx: &Cx<App>, ui: &mut Ui, ready: bool) -> El {
    let t = ui.t.clone();
    let nothing = ready && !app.data.loading() && app.data.projects.is_empty();
    let daemons = app.data.daemons();
    if nothing && (app.sidebar.flat || daemons.len() < 2) {
        return rows::note(&t, "No projects yet");
    }
    let all = listed(app);
    if app.sidebar.flat {
        let still = cx.is_reduced_motion();
        return rows::list(app, ui, &all, "Recent chats", |app, ui, s| rows::card(app, ui, s, still));
    }
    if daemons.len() < 2 {
        return tree(app, ui, &all, None);
    }
    // With several daemons, projects sit under the one they are on.
    let mut groups = col().role("list").w_full().gap(8.0);
    for d in daemons {
        let status = status_label(&d.id, &d.state);
        let empty = !app.data.projects.iter().any(|p| crate::wire::daemon_of(&p.id) == d.id);
        let loading = app.data.by_daemon.get(&d.id).is_some_and(|l| l.loading);
        let head = row()
            .h(28.0)
            .px(12.0)
            .gap(6.0)
            .center_y()
            .help(format!("{}: {status}", d.label))
            .child(status_glyph(ui, &d.state, 12.0))
            .child(ui::label(&d.label, CAPTION, t.muted).truncate().shrink());
        let words = match () {
            _ if !d.state.is_ready() => Some(status),
            _ if empty && !loading => Some("No projects yet"),
            _ => None,
        };
        let body = match words {
            Some(words) => row().h(28.0).center_y().pl(34.0).child(ui::label(words, CAPTION, t.passive)),
            None => tree(app, ui, &all, Some(&d.id)),
        };
        groups = groups.child(col().key(format!("daemon/{}", d.id)).role("listitem").w_full().child(head).child(body));
    }
    groups
}

/// The projects, of one daemon or all, with the chats of those unfolded.
fn tree(app: &App, ui: &mut Ui, all: &[&SessionView], daemon: Option<&str>) -> El {
    let t = ui.t.clone();
    let mut list = col().role("list").w_full();
    for p in app.data.projects.iter().filter(|p| daemon.is_none_or(|d| crate::wire::daemon_of(&p.id) == d)) {
        let mut item = col().role("listitem").w_full().child(rows::project(app, ui, p));
        if app.sidebar.expanded.contains(&p.id) {
            let mine = || all.iter().filter(|s| s.project_id == p.id);
            let shown: Vec<El> = mine().filter(|s| chats::listed(s, app.page_chat())).map(|s| rows::project_chat(app, ui, s)).collect();
            item = item.child(if shown.is_empty() {
                let words = if mine().next().is_some() { "No open chats" } else { "No chats yet" };
                row().h(28.0).center_y().pl(22.0).child(ui::label(words, CAPTION, t.passive))
            } else {
                col().role("list").label(format!("Chats in {}", p.name)).w_full().py(4.0).children(shown)
            });
        }
        list = list.child(item.key(format!("item/{}", p.id)));
    }
    list
}

// ── The footer (DaemonPanel.tsx) ──

fn status_label(daemon: &str, state: &DaemonState) -> &'static str {
    let local = daemon == LOCAL_DAEMON;
    match state {
        DaemonState::Starting if local => "Starting daemon",
        DaemonState::Starting => "Connecting to server",
        DaemonState::Ready(_) if local => "Daemon connected",
        DaemonState::Ready(_) => "Server connected",
        DaemonState::Failed { .. } if local => "Daemon not running",
        DaemonState::Failed { reason: Some(FailReason::Unauthorized), .. } => "Server refused this computer",
        DaemonState::Failed { .. } => "Server not reachable",
    }
}

fn daemons_label(app: &App) -> String {
    let Some(all) = &app.data.daemons else { return "Starting".into() };
    let ready = all.iter().filter(|d| d.state.is_ready()).count();
    let failed = all.iter().filter(|d| matches!(d.state, DaemonState::Failed { .. })).count();
    match all.len() {
        0 => "No daemon".into(),
        1 => status_label(&all[0].id, &all[0].state).into(),
        n if ready == n => format!("{n} daemons connected"),
        n if failed > 0 => format!("{failed} of {n} daemons not connected"),
        n => format!("Connecting to {} of {n} daemons", n - ready),
    }
}

fn status_glyph(ui: &Ui, state: &DaemonState, size: f32) -> El {
    let t = &ui.t;
    match state {
        DaemonState::Starting => ui::spinner(t, size, t.working),
        DaemonState::Ready(_) => ui::glyph(&icons::CIRCLE_CHECK, size, t.ready),
        DaemonState::Failed { .. } => ui::glyph(&icons::CIRCLE_ALERT, size, t.danger),
    }
}

/// One that failed speaks for all, then one still starting.
fn overall(app: &App) -> DaemonState {
    let all = app.data.daemons();
    let worst = all.iter().find(|d| matches!(d.state, DaemonState::Failed { .. })).or_else(|| all.iter().find(|d| !d.state.is_ready()));
    worst.or(all.first()).map(|d| d.state.clone()).unwrap_or_default()
}

fn footer(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let label = daemons_label(app);
    let each: Vec<String> = app.data.daemons().iter().map(|d| format!("{}: {}", d.label, status_label(&d.id, &d.state))).collect();
    let help = if each.is_empty() { label.clone() } else { each.join("\n") };
    let (update, look) = (settings::update_control(app, ui), settings::appearance_button(app, ui));
    let open = |app: &mut App, tx: &mut Tx| settings::open(app, settings::Section::General, tx);
    let bar = row()
        .hover_group()
        .w_full()
        .h(35.0)
        .pl(12.0)
        .pr(6.0)
        .gap(4.0)
        .center_y()
        .child(status_glyph(ui, &overall(app), 14.0))
        .child(ui::label(label, CAPTION, t.muted).pl(4.0).truncate().grow(1.0).shrink().help(help))
        .child(update)
        .child(look)
        .child(icon_button(&icons::SETTINGS, "Settings (Ctrl+,)").size(Size::Xs).on_press(open).build(&t).key("sidebar-settings"));
    col().w_full().child(ui::hairline(&t)).child(bar)
}

// ── The edge ──

fn set_width(app: &mut App, width: f32, save: bool) {
    app.sidebar.width = clamp(width);
    if save {
        app.prefs.set(WIDTH, app.sidebar.width);
    }
}

/// Drag it, or use the arrow keys. A drag is saved once, when it ends.
fn handle(app: &App, ui: &Ui) -> El {
    let shown = match () {
        _ if app.sidebar.focused.as_deref() == Some("resize") => 1.0,
        _ if app.sidebar.hot.as_deref() == Some("resize") || app.sidebar.resizing.is_some() => 0.6,
        _ => 0.0,
    };
    let bar = el().w(2.0).pin(None, Some(0.0), Some(3.0), Some(0.0)).fill(ui.t.ring).opacity(shown);
    let e = el()
        .role("separator")
        .label("Resize sidebar")
        .range_value(f64::from(app.sidebar.width), f64::from(MIN), f64::from(MAX))
        .w(8.0)
        .cursor(Cursor::ResizeColumn)
        .focusable(true)
        .focus_ring(0.0, 0.0, ui.t.ring)
        .child(bar)
        .on_drag(|app: &mut App, d: &mut Drag, _| {
            let from = *app.sidebar.resizing.get_or_insert(app.sidebar.width);
            set_width(app, from + d.dx, d.phase == Phase::Up);
            if d.phase == Phase::Up {
                app.sidebar.resizing = None;
            }
        })
        .on_key(|app: &mut App, key, _| {
            let step = match key.key {
                Key::Right => 16.0,
                Key::Left => -16.0,
                _ => return false,
            };
            set_width(app, app.sidebar.width + step, true);
            true
        });
    rows::hot_row("resize".into(), e)
}
