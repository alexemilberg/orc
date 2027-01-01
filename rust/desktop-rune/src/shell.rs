//! What every window shows: the title bar, the sidebar and the page in the main one, a single chat in the others.

use rune::{Cursor, Cx, El, HelpLook, KeyEvent, Tx, col, row};

use crate::peek::{self, Side};
use crate::app::{App, FEATURES, MAIN_WINDOW, Mode, Page};
use crate::ui::{self, Ui};
use crate::{board, bots, chat, composer, platform, projects, schedules, settings, sidebar};

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    // First: what is measured below is in the zoomed window's points.
    cx.zoom(settings::zoom(&app.prefs) as f32 / 100.0);
    let window = cx.window_key().filter(|k| k.starts_with("chat:")).unwrap_or(MAIN_WINDOW).to_owned();
    let mut ui = Ui { t: app.theme.clone(), layer: Vec::new(), window, size: cx.window_size(), dialog: false };
    let ui = &mut ui;
    cx.foreground(ui.t.text);
    // As on a web page: a hand over what can be pressed (the pointer rules in styles.css).
    cx.press_cursor(Cursor::Pointer);
    cx.disabled_cursor(Cursor::NotAllowed);
    // A button that goes away takes the focus with it; Rune would give it to whatever is near.
    cx.no_focus_rescue();
    cx.help_look(HelpLook::system(ui.t.dark).fill(ui.t.popover).ink(ui.t.text).radius(6.0).font(crate::theme::CAPTION));
    let bar = platform::titlebar(app, cx, ui);
    let body = match ui.window.strip_prefix("chat:").map(str::to_owned) {
        Some(id) => chat_or_wait(app, cx, ui, &id),
        None => {
            let sidebar = sidebar::view(app, cx, ui);
            let main = col().key("main").grow(1.0).shrink().h_full().child(page(app, cx, ui));
            let main = if app.sidebar_open { main } else { peek::anchor(main, Side::Left, &ui.window) };
            row().w_full().h_full().child(sidebar).child(main)
        }
    };
    for f in FEATURES {
        (f.overlays)(app, cx, ui);
    }
    if ui.is_main() {
        app.dialog_open.set(ui.dialog);
    }
    // Changes land at once, as on a web page; Rune would otherwise slide and fade all that a press moves.
    let base = col().w_full().h_full().instant_changes().fill(ui.t.background).child(bar).child(col().w_full().grow(1.0).shrink().child(body));
    rune_kit::root(base, std::mem::take(&mut ui.layer))
}

fn page(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    match &app.page {
        Page::Schedules => schedules::page(app, cx, ui),
        Page::Board => board::page(app, cx, ui),
        Page::Plain { id } => chat_or_wait(app, cx, ui, id),
        Page::Session { id, .. } => chat_or_wait(app, cx, ui, id),
        Page::Project { id, .. } if app.data.project(id).is_some() => projects::page(app, cx, ui, id),
        _ => match app.mode {
            Mode::Bots => bots::page(app, cx, ui),
            Mode::Chat => composer::plain_home(app, cx, ui),
            Mode::Code => projects::home(app, cx, ui),
        },
    }
}

fn chat_or_wait(app: &App, cx: &mut Cx<App>, ui: &mut Ui, id: &str) -> El {
    if app.data.session(id).is_some() {
        return chat::page(app, cx, ui, id);
    }
    let gone = app.data.settled() && app.data.daemon_state(id).is_ready() && !ui.is_main();
    let what = if gone {
        ui::label("This chat is not available. Its project may have been removed.", crate::theme::BODY, ui.t.muted).wrap()
    } else {
        ui::loading(&ui.t, "Opening the chat")
    };
    ui::page(app, ui, "Chat", vec![], vec![what])
}

/// Keys no field or control took. A feature's own shortcuts come first.
pub fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    if FEATURES.iter().any(|f| (f.key)(app, key, tx)) {
        return true;
    }
    if key.is_command('b') && !key.mods.shift && !key.mods.alt {
        app.toggle_sidebar();
        return true;
    }
    false
}

pub fn on_focus(app: &mut App, focused: bool, tx: &mut Tx) {
    app.focused = focused;
    if focused {
        // A chat may have gone on in the agent's own terminal, which sends no event.
        for id in app.shown_chats() {
            app.refresh_conversation(&id);
        }
    }
    for f in FEATURES {
        (f.focus)(app, focused, tx);
    }
}
