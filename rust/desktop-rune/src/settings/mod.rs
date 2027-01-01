//! The settings dialog, themes and appearance, servers, and the update button.

mod appearance;
pub mod controls;
mod dialog;
pub mod palettes;
mod sections;
mod servers;
pub mod themes;
mod update;

use rune::Tx;

use crate::app::{App, Feature, MAIN_WINDOW};
use crate::prefs::Prefs;
use crate::theme::Theme;

#[allow(unused_imports, reason = "called by the sidebar")]
pub use appearance::button as appearance_button;
pub use appearance::swatch;
pub use sections::APPROVALS;
#[allow(unused_imports, reason = "read by the new-chat composer")]
pub use sections::{ChatDefaults, chat_defaults};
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
        taken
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
    Chats,
    Notifications,
    Servers,
    OpenIn,
}

/// Opens the settings dialog on a page.
pub fn open(app: &mut App, section: Section, tx: &mut Tx) {
    show(app, Some(section), tx);
}

/// Ctrl+, opens it on the page it last showed.
fn show(app: &mut App, section: Option<Section>, tx: &mut Tx) {
    app.close_menu();
    if let Some(section) = section {
        app.settings.section = section;
    }
    app.settings.open_in = Some(tx.window_key().unwrap_or(MAIN_WINDOW).to_owned());
}

fn close(app: &mut App) {
    app.close_menu();
    app.settings.open_in = None;
    app.settings.servers.leave();
}

/// The theme and light or dark the user chose; `system_dark` is what "System" means now.
pub fn saved_theme(prefs: &Prefs, system_dark: bool) -> Theme {
    let (mode, def) = themes::choice(prefs);
    themes::build(def, mode.is_dark(system_dark))
}
