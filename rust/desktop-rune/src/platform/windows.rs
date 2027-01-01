//! The app's windows (`main.ts`): starting, the main window's place across runs, and chats in windows of their own.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::ExitCode;
use std::time::Duration;

use rune::{SharedWindowSpec, Titlebar, Tx, WindowHandle, WindowPlacement, el};
use serde::{Deserialize, Serialize};

use super::{closing, connections, login, notifier, open_in, region, tray, update};
use crate::app::{App, MAIN_WINDOW};
use crate::prefs::Prefs;
use crate::shell;
use crate::ui::Ui;

const MIN_SIZE: (f32, f32) = (400.0, 320.0);
const CHAT_SIZE: (f32, f32) = (900.0, 720.0);
const PLACEMENT: &str = "orc.window";

type Area = ((i32, i32), (u32, u32));

pub struct State {
    /// The chats in windows of their own, in the order they were opened.
    chats: Vec<(String, WindowHandle)>,
    /// Neither closed nor hidden in the tray.
    pub main_open: bool,
    pub focused: Option<String>,
    /// The screen area and scale under each window, to centre what opens from it.
    screens: HashMap<String, (Area, f64)>,
    /// Where each window's content is on the desktop.
    contents: HashMap<String, Area>,
}

impl Default for State {
    fn default() -> Self {
        Self { chats: vec![], main_open: true, focused: None, screens: HashMap::new(), contents: HashMap::new() }
    }
}

impl State {
    pub fn content(&self, window: &str) -> Option<Area> {
        self.contents.get(window).copied()
    }

    /// Whether no other window than `window` is on screen.
    pub fn is_last(&self, window: &str) -> bool {
        (window == MAIN_WINDOW || !self.main_open) && self.chats.iter().all(|(id, _)| chat_key(id) == window)
    }
}

fn chat_key(chat: &str) -> String {
    format!("chat:{chat}")
}

/// The caption buttons are the app's own; macOS keeps its traffic lights.
fn frame() -> Titlebar {
    Titlebar::new(super::titlebar::HEIGHT).controls(cfg!(target_os = "macos")).own_frame(true)
}

/// What is saved of a `WindowPlacement`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Place {
    position: (i32, i32),
    size: (u32, u32),
    scale: f64,
    maximized: bool,
}

impl Place {
    fn of(p: &WindowPlacement) -> Self {
        let (position, size) = p.restore.unwrap_or((p.position, p.content_size));
        Self { position, size, scale: p.scale, maximized: p.maximized }
    }

    fn placement(&self) -> WindowPlacement {
        WindowPlacement { position: self.position, content_size: self.size, scale: self.scale, maximized: self.maximized, ..Default::default() }
    }
}

/// Builds the windows and runs until the user quits.
pub fn run(app: rune::App<App>) {
    let headless = rune::is_headless();
    region::prepare();
    if !headless {
        if !rune::single_instance(&instance_id()) {
            return;
        }
        if move_earlier_state() == ExitCode::FAILURE {
            std::process::exit(1);
        }
        rune::set_app_id(super::app_id());
    }
    let prefs = Prefs::open();
    // Started with the computer, orc waits in the tray if that is where closing leaves it.
    let hidden = !headless && login::started_at_login() && closing::saved_action(&prefs) == closing::CloseAction::Tray;
    let saved: Option<Place> = prefs.get(PLACEMENT);
    let app = app.pipeline_cache(false).resize_sync(rune::ResizeSync::On).titlebar(frame()).on_focus(on_focus).on_placement(on_placement);
    let app = app.keep_running().on_close_request(closing::on_close_request).on_close(on_main_closed);
    let app = app.on_quit_request_with_reason(closing::on_quit_request).on_quit_cleanup(Duration::from_secs(8), closing::on_quit);
    let app = app.on_reopen(|app, _, _| {
        show_main(app);
        true
    });
    let app = if login::started_at_login() { app.args(login::other_args()) } else { app };
    let app = if hidden { app.windowless() } else { app };
    let app = match saved {
        Some(place) => app.window_placement(place.placement()),
        None => app,
    };
    let handle = app.handle();
    let ready = handle.clone();
    if !headless {
        notifier::desktop::register(&handle);
    }
    if hidden {
        // No window gets ready.
        handle.update(|app: &mut App, _| {
            app.focused = false;
            app.platform.windows.main_open = false;
            start(app);
            if app.platform.tray.is_none() {
                show_main(app);
            }
        });
    }
    app.init(move || App::new(handle, prefs))
        .on_ready(move |_| ready.update(|app, _| start(app)))
        .settle_ready(Duration::from_secs(5), |app| app.data.settled())
        .run();
}

/// The first window is ready, or none is wanted yet. Called again when the window is made again.
fn start(app: &mut App) {
    if std::mem::replace(&mut app.platform.started, true) {
        return;
    }
    connections::start(app);
    open_in::scan(app);
    if !rune::is_headless() {
        tray::create(app);
        update::start(app);
    }
}

/// One orc runs per home folder; a second start brings the first one's window forward.
fn instance_id() -> String {
    match std::env::var_os("ORC_HOME").filter(|h| !h.is_empty()) {
        Some(home) => {
            let mut hash = DefaultHasher::new();
            home.hash(&mut hash);
            format!("{}.h{:x}", super::app_id(), hash.finish())
        }
        None => super::app_id().to_owned(),
    }
}

/// Earlier builds kept their state in `~/.ao/rust`. Moves it to `~/.orc` (and fixes the chats' paths) before
/// anything creates that folder, or says why it could not.
fn move_earlier_state() -> ExitCode {
    let home = std::env::home_dir().unwrap_or_default();
    let (now, earlier) = (home.join(".orc"), home.join(".ao").join("rust"));
    if now.exists() || !earlier.exists() {
        return ExitCode::SUCCESS;
    }
    let moved = super::daemons::daemon_binary().and_then(|bin| {
        let mut command = std::process::Command::new(bin);
        let out = super::hide_console(command.arg("move-home")).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
    });
    let Err(reason) = moved else { return ExitCode::SUCCESS };
    let detail = format!("orc keeps its data in {} now, and could not move it there from {}.\n\n{reason}", now.display(), earlier.display());
    rune::MessageDialog::error("orc could not move its data").title("orc").detail(detail).show();
    // Not further: an empty ~/.orc would make the next start skip the move.
    ExitCode::FAILURE
}

fn window_of(tx: &Tx) -> String {
    tx.window_key().filter(|k| k.starts_with("chat:")).unwrap_or(MAIN_WINDOW).to_owned()
}

fn on_focus(app: &mut App, focused: bool, tx: &mut Tx) {
    let window = window_of(tx);
    let now = &mut app.platform.windows;
    if focused {
        now.main_open |= window == MAIN_WINDOW;
        now.focused = Some(window);
    } else if now.focused.as_ref() == Some(&window) {
        now.focused = None;
    }
    // Between two of the app's windows the new one may gain focus before the old one loses it.
    let any = now.focused.is_some();
    shell::on_focus(app, any, tx);
    note_seen_chat(app);
}

/// Takes back the notification of the chat in the focused window.
pub fn note_seen_chat(app: &mut App) {
    let chat = match app.platform.windows.focused.as_deref() {
        Some(MAIN_WINDOW) => app.page_chat().map(str::to_owned).or_else(|| crate::bots::shown_chats(app).first().filter(|_| app.mode == crate::app::Mode::Bots).cloned()),
        Some(window) => window.strip_prefix("chat:").map(str::to_owned),
        None => None,
    };
    if let Some(chat) = chat {
        notifier::seen(app, &chat);
    }
}

fn on_placement(app: &mut App, p: WindowPlacement, tx: &mut Tx) -> bool {
    let window = window_of(tx);
    if window == MAIN_WINDOW && !p.minimized && !p.full_screen {
        app.prefs.set(PLACEMENT, Place::of(&p));
    }
    app.platform.windows.contents.insert(window.clone(), (p.content_position, p.content_size));
    if let Some(area) = p.work_area {
        app.platform.windows.screens.insert(window, (area, p.scale));
    }
    false
}

fn on_main_closed(app: &mut App, _: &mut Tx) {
    app.platform.windows.main_open = false;
}

/// The main window, brought forward; made again if it was closed.
pub fn show_main(app: &mut App) {
    app.platform.windows.main_open = true;
    app.handle.open();
}

/// Brings a chat forward: its own window if it has one, else the main window.
pub fn show_chat(app: &mut App, project: &str, chat: &str, tx: &mut Tx) {
    if let Some((_, window)) = app.platform.windows.chats.iter().find(|(id, _)| id == chat) {
        window.open();
        return;
    }
    show_main(app);
    app.open_session(project, chat, tx);
}

/// Opens a chat in a window of its own, or brings its window forward.
pub fn open_chat_window(app: &mut App, chat: &str, tx: &mut Tx) {
    if let Some((_, window)) = app.platform.windows.chats.iter().find(|(id, _)| id == chat) {
        window.open();
        return;
    }
    let mut spec = SharedWindowSpec::new(chat_key(chat), window_title(app, chat), CHAT_SIZE, shell::view)
        .min_size(MIN_SIZE)
        .titlebar(frame())
        .on_key(shell::on_key)
        .on_focus(on_focus)
        .on_placement(on_placement)
        .on_close_request(closing::on_close_request)
        .on_close(|app: &mut App, tx| {
            let window = window_of(tx);
            app.platform.windows.chats.retain(|(id, _)| chat_key(id) != window);
            app.platform.windows.screens.remove(&window);
            app.platform.windows.contents.remove(&window);
            app.platform.titlebar.forget(&window);
        });
    if let Some((area, scale)) = app.platform.windows.screens.get(&window_of(tx)) {
        spec = spec.window_placement(centred(*area, *scale, CHAT_SIZE).placement());
    }
    let window = tx.open_shared_window(spec);
    app.platform.windows.chats.push((chat.to_owned(), window));
    app.refresh_conversation(chat);
}

/// Centred in the screen area, and no larger than it.
fn centred(area: Area, scale: f64, size: (f32, f32)) -> Place {
    let ((x, y), (w, h)) = area;
    let fit = |points: f32, room: u32| ((f64::from(points) * scale).round() as u32).min(room);
    let (width, height) = (fit(size.0, w), fit(size.1, h));
    Place { position: (x + ((w - width) / 2) as i32, y + ((h - height) / 2) as i32), size: (width, height), scale, maximized: false }
}

/// The taskbar and window switcher name the chat.
fn window_title(app: &App, chat: &str) -> String {
    app.data.session(chat).map_or_else(|| "orc".into(), |s| format!("{} · orc", s.title()))
}

/// Keeps a chat window's own title at its chat's name; only its own view can set it.
pub fn name_window(app: &App, ui: &mut Ui) {
    let Some(chat) = ui.window.strip_prefix("chat:") else { return };
    let title = window_title(app, chat);
    let named = el().key(format!("window-title:{title}")).pin(Some(0.0), Some(0.0), None, None).inert();
    ui.layer.push(named.on_mount_any(move |tx| tx.set_title(title.clone())));
}

/// The chats open in windows of their own.
pub fn chat_windows(app: &App) -> Vec<String> {
    app.platform.windows.chats.iter().map(|(id, _)| id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_window_is_centred_and_fits_the_screen() {
        let p = centred(((1920, 0), (3840, 2080)), 2.0, CHAT_SIZE);
        assert_eq!((p.position, p.size), ((1920 + 1020, 320), (1800, 1440)));
        let p = centred(((0, 40), (800, 600)), 1.0, CHAT_SIZE);
        assert_eq!((p.position, p.size), ((0, 40), (800, 600)));
    }

    #[test]
    fn a_maximized_window_keeps_the_place_it_restores_to() {
        let p = WindowPlacement { position: (-8, -8), content_size: (1920, 1040), scale: 1.0, maximized: true, restore: Some(((100, 90), (1100, 720))), ..Default::default() };
        let place = Place::of(&p);
        assert_eq!((place.position, place.size, place.maximized), ((100, 90), (1100, 720), true));
        assert_eq!(serde_json::from_value::<Place>(serde_json::to_value(&place).unwrap()).unwrap(), place);
    }
}
