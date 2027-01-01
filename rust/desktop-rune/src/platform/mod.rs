//! What Electron's main process did: daemons, windows, notifications, the tray, "Open in" and updates.

mod closing;
mod connections;
mod daemons;
mod login;
mod notifier;
mod open_in;
mod pointer;
mod region;
mod titlebar;
mod tray;
mod update;
mod windows;

use std::path::PathBuf;
use std::process::Command;

use rune::Tx;
use serde::{Deserialize, Serialize};

pub use closing::{CloseAction, close_action, set_close_action};
pub use login::{refresh as refresh_login, set_starts_at_login, starts_at_login};
pub use open_in::button::{open_in_button, target_icon};
pub use open_in::{OpenTarget, main_target, open_targets, set_open_in_default, set_open_in_terminal};
pub use pointer::in_window as pointer_in_window;
pub use region::{locale, time_zone};
pub use titlebar::titlebar;
pub use update::{Update, auto_update, check_for_updates, download_update, install_update, set_auto_update, update};
pub use windows::{chat_windows, open_chat_window, run};

use crate::app::{App, Feature, Notice};
use crate::prefs::{Prefs, app_dir};

pub struct State {
    hub: daemons::Hub,
    connections: connections::State,
    notifier: notifier::State,
    notifications: Notifications,
    windows: windows::State,
    closing: closing::State,
    titlebar: titlebar::State,
    tray: Option<rune::Tray>,
    open_in: open_in::State,
    updater: update::State,
    login: login::State,
    /// The daemons, the tray and the updater are started, once.
    started: bool,
    /// The daemons are being stopped; the app ends once they have.
    quitting: bool,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            hub: Default::default(),
            connections: Default::default(),
            notifier: Default::default(),
            notifications: prefs.get(NOTIFICATIONS).unwrap_or_default(),
            windows: Default::default(),
            closing: closing::State::new(prefs),
            titlebar: titlebar::State::new(prefs),
            tray: None,
            open_in: open_in::State::new(prefs),
            updater: Default::default(),
            login: Default::default(),
            started: false,
            quitting: false,
        }
    }
}

pub const FEATURE: Feature = Feature {
    event: |app, event, _| notifier::on_event(app, event),
    navigated: |app, _| windows::note_seen_chat(app),
    overlays: |app, cx, ui| {
        titlebar::border(cx, ui);
        closing::question(app, ui);
        windows::name_window(app, ui);
    },
    ..Feature::NONE
};

/// Starts this computer's daemon again, or connects to a server again now.
pub fn restart_daemon(app: &mut App, daemon: &str, tx: &mut Tx) {
    daemons::restart(app, daemon, tx);
}

/// Saves a choice, and tells the user when that fails.
fn save_choice(app: &mut App, key: &str, value: impl Serialize) {
    let handle = app.handle.clone();
    app.prefs.set_or(key, value, move || {
        handle.update(|app: &mut App, _| {
            let message = "The choice could not be saved, so it lasts only until orc quits.".into();
            app.notice = Some(Notice { error: true, message, fix: None, subject: None });
        });
    });
}

const NOTIFICATIONS: &str = "orc.notifications";

/// What orc notifies about while it is not focused (`shared/notifications.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notifications {
    pub needs_input: bool,
    pub finished: bool,
    /// Whether either makes a sound.
    pub sound: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self { needs_input: true, finished: true, sound: true }
    }
}

pub fn notifications(app: &App) -> Notifications {
    app.platform.notifications
}

pub fn set_notifications(app: &mut App, n: Notifications) {
    app.platform.notifications = n;
    save_choice(app, NOTIFICATIONS, n);
}

/// A saved server; its token never leaves the platform layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub id: String,
    pub url: String,
    pub name: Option<String>,
    pub has_token: bool,
    pub enabled: bool,
}

/// The daemons orc connects to (`ConnectionsView` in `shared/bridge.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connections {
    /// Whether this computer's own daemon runs.
    pub local: bool,
    pub servers: Vec<Server>,
    /// `ORC_REMOTE_URL` chose the one daemon for this run: nothing can be changed.
    pub from_env: Option<String>,
}

pub enum ConnectionChange {
    Local(bool),
    /// Connects only once the server answers with the token. No `token` keeps the saved one.
    SaveServer { id: Option<String>, url: String, token: Option<String>, name: Option<String> },
    ServerEnabled { id: String, enabled: bool },
    RemoveServer(String),
}

pub fn connections(app: &App) -> Connections {
    app.platform.connections.view()
}

/// `done` gets the server's version, or why it was refused and a detail.
pub fn change_connections(
    app: &mut App,
    change: ConnectionChange,
    done: impl FnOnce(&mut App, Result<Option<String>, (String, Option<String>)>, &mut Tx) + Send + 'static,
) {
    connections::change(app, change, done);
}

// ── Shared by the platform's parts ──

/// This build's version; `dev` where the build was not given one, which matches every daemon.
pub fn app_version() -> &'static str {
    option_env!("ORC_VERSION").unwrap_or("dev")
}

/// Names the app to the system. Not what the Electron app had, which may still be installed.
fn app_id() -> &'static str {
    if cfg!(debug_assertions) { "dev.orc.desktop.rune.development" } else { "dev.orc.desktop.rune" }
}

fn icon_png() -> &'static [u8] {
    if cfg!(debug_assertions) { include_bytes!("../../assets/icon-dev.png") } else { include_bytes!("../../assets/icon.png") }
}

/// The icon as a file, for the system's notifications.
fn icon_file() -> Option<PathBuf> {
    let path = app_dir().join("icon.png");
    if std::fs::read(&path).is_ok_and(|now| now == icon_png()) {
        return Some(path);
    }
    crate::prefs::write_atomic(&path, icon_png()).ok().map(|()| path)
}

fn random_hex(bytes: usize) -> String {
    let mut raw = vec![0; bytes];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut raw).expect("the system gives random bytes");
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_iso() -> String {
    format!("{:.3}", jiff::Timestamp::now())
}

/// Keeps a console program from opening a window of its own on Windows.
fn hide_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
