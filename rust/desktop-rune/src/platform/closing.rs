//! Closing windows and quitting (`main/window-close.ts`): hide to the tray, quit, or ask.

use rune::{CloseResponse, QuitCleanup, QuitReason, QuitResponse, Tx, col};
use rune_kit::Checkbox;
use serde::{Deserialize, Serialize};

use super::{notifier, update, windows};
use crate::app::{App, MAIN_WINDOW};
use crate::prefs::Prefs;
use crate::theme::{CONTROL, LABEL};
use crate::ui::{self, Modal, Ui, Variant};
use crate::wire::{LOCAL_DAEMON, SessionView, daemon_of};

const ACTION: &str = "orc.close-action";
const NOTICE_SHOWN: &str = "orc.tray-notice-shown";

/// What closing the main window does (`shared/window-close.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseAction {
    Tray,
    Quit,
    #[default]
    Ask,
}

/// `Close` lets the window go and the app run on; the others keep it meanwhile.
#[derive(Debug, PartialEq)]
enum Step {
    Close,
    Hide,
    Ask,
    Quit,
}

/// The choice in force. Linux quits unless told otherwise: some desktops show no tray, and the app cannot tell,
/// so hiding there could lose the window.
fn action_in_force(chosen: Option<CloseAction>, linux: bool) -> CloseAction {
    chosen.unwrap_or(if linux { CloseAction::Quit } else { CloseAction::Tray })
}

/// Only the main window hides or asks. "Quit" quits with the last window, so chats in windows of their own stay
/// open. Without a tray icon there would be no way back from hiding, so the app then quits too.
fn step(main: bool, last: bool, action: CloseAction, tray: bool) -> Step {
    match if tray { action } else { CloseAction::Quit } {
        CloseAction::Quit if last => Step::Quit,
        CloseAction::Quit => Step::Close,
        _ if !main => Step::Close,
        CloseAction::Tray => Step::Hide,
        CloseAction::Ask => Step::Ask,
    }
}

/// How many chats quitting would cut off: this computer's only, as a server's run on without the app.
fn count_running(sessions: &[SessionView]) -> usize {
    sessions.iter().filter(|s| daemon_of(&s.id) == LOCAL_DAEMON && !s.is_terminated && matches!(s.status.as_str(), "working" | "needs_input")).count()
}

fn running_note(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 chat is still running.".into()),
        n => Some(format!("{n} chats are still running.")),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum About {
    /// "Ask every time": hide or quit.
    Closing,
    Quitting,
    Updating,
}

struct Question {
    about: About,
    window: String,
    running: Option<String>,
    remember: bool,
    /// False while it fades out.
    open: bool,
}

pub struct State {
    chosen: Option<CloseAction>,
    question: Option<Question>,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self { chosen: prefs.get(ACTION), question: None }
    }
}

/// The choice in force before the app runs.
pub fn saved_action(prefs: &Prefs) -> CloseAction {
    action_in_force(prefs.get(ACTION), cfg!(target_os = "linux"))
}

/// The choice, and whether there is a tray icon to keep running in.
pub fn close_action(app: &App) -> (CloseAction, bool) {
    (action_in_force(app.platform.closing.chosen, cfg!(target_os = "linux")), app.platform.tray.is_some())
}

pub fn set_close_action(app: &mut App, action: CloseAction) {
    app.platform.closing.chosen = Some(action);
    super::save_choice(app, ACTION, action);
}

/// The user closes a window: by Alt+F4, the taskbar or its own button.
pub fn on_close_request(app: &mut App, tx: &mut Tx) -> CloseResponse {
    let window = tx.window_key().filter(|k| k.starts_with("chat:")).unwrap_or(MAIN_WINDOW).to_owned();
    let (action, tray) = close_action(app);
    match step(window == MAIN_WINDOW, app.platform.windows.is_last(&window), action, tray) {
        Step::Close => CloseResponse::Close,
        // The main window is kept when it closes, as `App::keep_running` says.
        Step::Hide => {
            note_still_running(app);
            CloseResponse::Close
        }
        Step::Ask => {
            ask(app, About::Closing, window);
            CloseResponse::Defer
        }
        Step::Quit => {
            if ask_if_running(app, About::Quitting, window) {
                tx.quit();
            }
            CloseResponse::Defer
        }
    }
}

/// The Close button the app draws.
pub fn close_window(app: &mut App, tx: &mut Tx) {
    if on_close_request(app, tx) == CloseResponse::Close {
        tx.close_window();
    }
}

/// Every way to quit but the last window closing comes through here: the tray, the system, the Dock.
pub fn on_quit_request(app: &mut App, reason: QuitReason, _: &mut Tx) -> QuitResponse {
    // The system does not wait for an answer.
    if reason == QuitReason::SessionEnd || app.platform.quitting {
        return QuitResponse::Quit;
    }
    let window = app.platform.windows.focused.clone().unwrap_or_else(|| MAIN_WINDOW.into());
    if ask_if_running(app, About::Quitting, window) { QuitResponse::Quit } else { QuitResponse::Defer }
}

/// Stops the daemons before the app ends. If this is skipped (a crash), this computer's still stops: its stdin
/// pipe closes with the process.
pub fn on_quit(app: &mut App, cleanup: QuitCleanup, _: &mut Tx) {
    app.platform.quitting = true;
    app.platform.tray = None;
    notifier::clear(app);
    let workers = app.platform.hub.stop_all();
    let installer = update::installer(app);
    std::thread::spawn(move || {
        for w in workers {
            w.join();
        }
        if let Some(mut installer) = installer
            && let Err(e) = installer.spawn()
        {
            eprintln!("the update could not start: {e}");
        }
        cleanup.finish();
    });
}

/// The tray's "Restart to update". From there running chats are out of sight, so it asks as quitting does.
pub fn request_update(app: &mut App, tx: &mut Tx) {
    let window = app.platform.windows.focused.clone().unwrap_or_else(|| MAIN_WINDOW.into());
    if ask_if_running(app, About::Updating, window) {
        update::install_update(app, tx);
    }
}

/// True when nothing runs that it would stop; else asks.
fn ask_if_running(app: &mut App, about: About, window: String) -> bool {
    let idle = count_running(&app.data.sessions) == 0;
    if !idle {
        ask(app, about, window);
    }
    idle
}

/// One question at a time, however often the user closes or quits meanwhile.
fn ask(app: &mut App, about: About, window: String) {
    if window == MAIN_WINDOW && app.platform.windows.focused.is_none() {
        windows::show_main(app);
    }
    if app.platform.closing.question.as_ref().is_none_or(|q| !q.open) {
        let running = running_note(count_running(&app.data.sessions));
        app.platform.closing.question = Some(Question { about, window, running, remember: false, open: true });
    }
}

fn note_still_running(app: &mut App) {
    if app.prefs.get(NOTICE_SHOWN) != Some(true) {
        app.prefs.set(NOTICE_SHOWN, true);
        notifier::desktop::post_still_running();
    }
}

fn dismiss(app: &mut App) -> bool {
    app.platform.closing.question.as_mut().is_some_and(|q| {
        q.open = false;
        q.remember
    })
}

/// The dialog, in the window it is about.
pub fn question(app: &App, ui: &mut Ui) {
    let Some(q) = app.platform.closing.question.as_ref().filter(|q| q.window == ui.window) else { return };
    let t = ui.t.clone();
    let button = |label: &str, variant, act: fn(&mut App, &mut Tx)| ui::button(label, variant).on_press(act).build(&t).key(format!("close-{label}"));
    let cancel = button("Cancel", Variant::Secondary, |app, _| {
        dismiss(app);
    });
    let running = q.running.as_deref().unwrap_or_default();
    let (title, detail, buttons) = match q.about {
        About::Closing => {
            let detail = format!("{running} In the tray, chats and schedules carry on. Quitting stops them.");
            let quit = button("Quit orc", Variant::Outline, |app, tx| {
                if dismiss(app) {
                    set_close_action(app, CloseAction::Quit);
                }
                tx.quit();
            });
            let keep = button("Keep running", Variant::Primary, |app, tx| {
                if dismiss(app) {
                    set_close_action(app, CloseAction::Tray);
                }
                tx.close_window();
            });
            ("Keep orc running in the tray?", detail, vec![cancel, quit, keep])
        }
        About::Quitting => {
            let quit = button("Quit orc", Variant::Destructive, |app, tx| {
                dismiss(app);
                tx.quit();
            });
            ("Quit orc?", format!("{running} Quitting orc stops what they are doing."), vec![cancel, quit])
        }
        About::Updating => {
            let restart = button("Restart", Variant::Primary, |app, tx| {
                dismiss(app);
                update::install_update(app, tx);
            });
            ("Restart orc to update?", format!("{running} Restarting orc stops what they are doing."), vec![cancel, restart])
        }
    };
    let mut body = col().w_full().gap(16.0).child(ui::label(detail.trim(), CONTROL, t.muted).wrap());
    if q.about == About::Closing {
        let remember = Checkbox::new(q.remember).label("Remember my choice").on_toggle(|app: &mut App| {
            if let Some(q) = &mut app.platform.closing.question {
                q.remember = !q.remember;
            }
        });
        body = body.child(remember.build(&t.kit).key("close-remember").font(LABEL));
    }
    Modal { key: "close-question", title: title.into(), description: None, width: 440.0, open: q.open }.show(
        ui,
        |app, _| {
            dismiss(app);
        },
        body,
        buttons,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_in_the_tray_unless_told_otherwise_except_on_linux() {
        assert_eq!(action_in_force(None, false), CloseAction::Tray);
        assert_eq!(action_in_force(None, true), CloseAction::Quit);
        assert_eq!(action_in_force(Some(CloseAction::Ask), true), CloseAction::Ask);
        let mut p = Prefs::memory();
        p.set(ACTION, "explode");
        assert_eq!(p.get::<CloseAction>(ACTION), None);
        p.set(ACTION, CloseAction::Tray);
        assert_eq!(p.get::<String>(ACTION).as_deref(), Some("tray"));
    }

    #[test]
    fn only_the_main_window_hides_or_asks() {
        use CloseAction::*;
        for last in [true, false] {
            assert_eq!(step(true, last, Tray, true), Step::Hide);
            assert_eq!(step(true, last, Ask, true), Step::Ask);
            assert_eq!(step(false, last, Tray, true), Step::Close);
            assert_eq!(step(false, last, Ask, true), Step::Close);
        }
    }

    #[test]
    fn quits_with_the_last_window_and_whenever_there_is_no_tray() {
        use CloseAction::*;
        for main in [true, false] {
            assert_eq!(step(main, true, Quit, true), Step::Quit);
            assert_eq!(step(main, false, Quit, true), Step::Close);
            assert_eq!(step(main, true, Tray, false), Step::Quit);
            assert_eq!(step(main, true, Ask, false), Step::Quit);
        }
    }

    #[test]
    fn counts_this_computers_running_chats() {
        let chat = |id: &str, status: &str, is_terminated| SessionView { id: id.into(), status: status.into(), is_terminated, ..Default::default() };
        let all = [
            chat("local:1", "working", false),
            chat("local:2", "needs_input", false),
            chat("local:3", "idle", false),
            chat("local:4", "working", true),
            chat("box:1", "working", false),
        ];
        assert_eq!(count_running(&all), 2);
        assert_eq!(running_note(0), None);
        assert_eq!(running_note(1).unwrap(), "1 chat is still running.");
        assert_eq!(running_note(3).unwrap(), "3 chats are still running.");
    }
}
