//! The settings dialog, themes and appearance, servers, and the update button.

mod appearance;
mod chats;
pub mod controls;
mod defaults;
mod dialog;
mod kept;
mod look;
pub mod palettes;
mod projects;
mod sections;
mod servers;
mod text_rows;
pub mod themes;
mod update;

use rune::Tx;

use crate::app::{App, Feature, MAIN_WINDOW};
use crate::platform;
use crate::prefs::Prefs;
use crate::theme::Theme;

#[allow(unused_imports, reason = "called by the sidebar")]
pub use appearance::button as appearance_button;
pub use appearance::swatch;
#[cfg(test)]
pub use defaults::AgentDefaults;
pub use defaults::{APPROVALS, ChatDefaults, SendKey, chat_defaults, zoom};
#[allow(unused_imports, reason = "called by the sidebar")]
pub use update::control as update_control;

#[derive(Default)]
pub struct State {
    /// The window the dialog is open in.
    open_in: Option<String>,
    section: Section,
    /// The mode the windows were last told.
    mode: themes::Mode,
    /// The operating system's light or dark, as last seen.
    system_dark: bool,
    servers: servers::State,
    kept: kept::State,
    update: update::State,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self { mode: themes::choice(prefs).0, system_dark: true, ..Self::default() }
    }
}

pub const FEATURE: Feature = Feature {
    key: |app, key, tx| {
        let taken = key.is_command(',') && !key.mods.shift && !key.mods.alt;
        if taken {
            show(app, None, tx);
        }
        taken || defaults::zoom_key(app, key)
    },
    daemon_ready: |app, _, _| kept::enter(app),
    event: |app, event, _| {
        if event.kind.starts_with("project_") {
            kept::enter(app);
        }
    },
    overlays: |app, cx, ui| {
        let dark = cx.system_dark();
        if themes::is_stale(app, dark) {
            app.handle.update(move |app, _| themes::sync(app, dark));
        }
        dialog::view(app, ui);
    },
    ..Feature::NONE
};

/// A page of the settings dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Notifications,
    Shortcuts,
    Chats,
    Projects,
    OpenIn,
    Servers,
}

/// Opens the settings dialog on a page.
pub fn open(app: &mut App, section: Section, tx: &mut Tx) {
    show(app, Some(section), tx);
}

/// Opens it on one project's settings.
pub fn open_project(app: &mut App, project: &str, tx: &mut Tx) {
    kept::pick_project(app, project);
    open(app, Section::Projects, tx);
}

/// Ctrl+, opens it on the page it last showed.
fn show(app: &mut App, section: Option<Section>, tx: &mut Tx) {
    app.close_menu();
    if let Some(section) = section {
        app.settings.section = section;
    }
    app.settings.open_in = Some(tx.window_key().unwrap_or(MAIN_WINDOW).to_owned());
    dialog::reveal_tab(app, tx);
    entered(app);
}

/// A page is on screen: what it shows is read again.
fn entered(app: &mut App) {
    kept::enter(app);
    if app.settings.section == Section::General {
        platform::refresh_login(app);
    }
}

fn turn_to(app: &mut App, section: Section, tx: &mut Tx) {
    if app.settings.section != section {
        kept::leave(app);
        app.settings.servers.leave();
        app.settings.section = section;
        dialog::reveal_tab(app, tx);
        entered(app);
    }
}

fn close(app: &mut App) {
    app.close_menu();
    kept::leave(app);
    app.settings.open_in = None;
    app.settings.servers.leave();
}

/// The theme and light or dark the user chose; `system_dark` is what "System" means now.
pub fn saved_theme(prefs: &Prefs, system_dark: bool) -> Theme {
    let (mode, def) = themes::choice(prefs);
    themes::build(def, mode.is_dark(system_dark))
}
