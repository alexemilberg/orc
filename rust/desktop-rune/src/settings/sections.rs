//! The settings pages General, Notifications, Shortcuts and "Open in".

use std::rc::Rc;

use rune::{El, el};

use super::controls::{Choice, Select, Switch, error_line, group, hint, setting};
use super::defaults::SendKey;
use super::update;
use crate::app::App;
use crate::platform::{self, CloseAction, Notifications, OpenTarget, Update};
use crate::theme::CONTROL;
use crate::ui::{Ui, label};

const CLOSE: [(CloseAction, &str, &str, &str); 3] = [
    (CloseAction::Tray, "tray", "Keep running in the tray", "Chats and schedules carry on. Open or quit orc from its tray icon."),
    (CloseAction::Quit, "quit", "Quit orc", "Chats running on this computer stop, and schedules wait until orc is open again."),
    (CloseAction::Ask, "ask", "Ask every time", "Choose each time you close the window."),
];

pub fn general(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let (action, tray) = platform::close_action(app);
    let action = if tray { action } else { CloseAction::Quit };
    let (_, id, _, about) = CLOSE.into_iter().find(|c| c.0 == action).unwrap_or(CLOSE[2]);
    let about = if tray { about } else { "orc has no tray icon here, so closing the last window quits it." };
    let pick = Select {
        key: "close-action",
        label: "When I close the window",
        value: Some(id),
        placeholder: "Loading…",
        disabled: !tray,
        choices: CLOSE.iter().map(|c| Choice::new(c.1, c.2)).collect(),
    };
    let pick = pick.show(app, ui, |app, id, _| {
        if let Some(c) = CLOSE.iter().find(|c| c.1 == id) {
            platform::set_close_action(app, c.0);
        }
    });
    let mut first = vec![setting(&t, narrow, "When I close the window", Some(hint(about, t.muted)), pick)];
    let (at_login, refused) = platform::starts_at_login(app);
    if let Some(on) = at_login {
        let about = hint("Schedules on this computer run only while orc does.", t.muted);
        let name = "Start orc when I sign in";
        let switch = Switch { key: "start-at-login", label: name, on, disabled: false, help: None }.show(&t, |app, on, _| platform::set_starts_at_login(app, on));
        first.push(setting(&t, narrow, name, Some(about), switch));
    }
    let mut out = vec![group(&t, None, first)];
    out.extend(refused.map(|e| error_line(&t, e)));

    let now = platform::update(app);
    let line = hint(update::summary(&now), t.muted).role("status");
    let version = format!("orc {}", platform::app_version());
    let mut updates = vec![setting(&t, narrow, &version, Some(line), update::action(app, &t).unwrap_or_else(el))];
    if now != Update::Unsupported {
        let on = platform::auto_update(app);
        let name = "Download updates automatically";
        let switch = Switch { key: "auto-update", label: name, on, disabled: false, help: None }.show(&t, |app, on, _| platform::set_auto_update(app, on));
        updates.push(setting(&t, narrow, name, (!on).then(|| hint("orc still tells you when there is a new version.", t.muted)), switch));
    }
    out.push(group(&t, Some("Updates"), updates));
    out
}

/// A list to look them up in.
pub fn shortcuts(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let send = SendKey::of(&app.prefs);
    let rows = |rows: &[(&str, &str)]| rows.iter().map(|(name, keys)| setting(&t, narrow, name, None, label(*keys, CONTROL, t.muted))).collect();
    let anywhere = rows(&[
        ("Find a chat or run an action", "Ctrl+K"),
        ("New chat", "Ctrl+N"),
        ("Settings", "Ctrl+,"),
        ("Show or hide the sidebar", "Ctrl+B"),
        ("Show or hide a chat's details", "Ctrl+Shift+B"),
        ("Make everything larger or smaller", "Ctrl++ and Ctrl+−"),
        ("Back to the normal size", "Ctrl+0"),
    ]);
    let writing = rows(&[("Send a message", send.label()), ("Start a new line", send.new_line()), ("Save the file being edited", "Ctrl+S")]);
    vec![group(&t, Some("Anywhere"), anywhere), group(&t, Some("Writing"), writing)]
}

pub fn notifications(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let now = platform::notifications(app);
    let needs = Switch { key: "notify-needs-you", label: "Notify when a chat needs you", on: now.needs_input, disabled: false, help: None }
        .show(&t, |app, on, _| platform::set_notifications(app, Notifications { needs_input: on, ..platform::notifications(app) }));
    let finished = Switch { key: "notify-finished", label: "Notify when a chat finishes", on: now.finished, disabled: false, help: None }
        .show(&t, |app, on, _| platform::set_notifications(app, Notifications { finished: on, ..platform::notifications(app) }));
    let silent = !(now.needs_input || now.finished);
    let sound = Switch { key: "notify-sound", label: "Play a sound with notifications", on: now.sound, disabled: silent, help: None }
        .show(&t, |app, on, _| platform::set_notifications(app, Notifications { sound: on, ..platform::notifications(app) }));
    vec![group(
        &t,
        Some("When orc is not focused"),
        vec![
            setting(&t, narrow, "Needs you", Some(hint("A chat asks for approval or has a question.", t.muted)), needs),
            setting(&t, narrow, "Finished", Some(hint("A chat finishes its work, or fails.", t.muted)), finished),
            setting(&t, narrow, "Play a sound", None, sound),
        ],
    )]
}

pub fn open_in(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let now = platform::open_targets(app);
    let choices = |ui: &Ui, wanted: fn(&OpenTarget) -> bool| -> Vec<Choice> {
        now.targets
            .iter()
            .filter(|o| wanted(o))
            .map(|o| {
                let icon = Rc::new(platform::target_icon(app, ui, o, 16.0));
                Choice::new(&o.id, &o.name).icon(move || (*icon).clone())
            })
            .collect()
    };
    let apps = choices(ui, |_| true);
    let terminals = choices(ui, |o| o.runs_editors);
    let app_pick = Select { key: "open-in-default", label: "Default app", value: platform::main_target(&now).map(|o| o.id.as_str()), placeholder: "None found", disabled: false, choices: apps }
        .show(app, ui, |app, id, _| platform::set_open_in_default(app, id));
    let terminal_pick = Select { key: "open-in-terminal", label: "Terminal", value: now.terminal.as_deref(), placeholder: "None found", disabled: false, choices: terminals }
        .show(app, ui, |app, id, _| platform::set_open_in_terminal(app, id));
    let editors: Vec<&str> = now.targets.iter().filter(|o| o.in_terminal).map(|o| o.name.as_str()).collect();
    let about = match editors.len() {
        0 => "Neovim, Vim and Helix open in this terminal once one is installed.".to_owned(),
        n => format!("{} {} in this terminal.", list_names(&editors), if n == 1 { "opens" } else { "open" }),
    };
    vec![group(
        &t,
        None,
        vec![
            setting(&t, narrow, "Default app", Some(hint("What the Open in button at the top of a chat opens the worktree in.", t.muted)), app_pick),
            setting(&t, narrow, "Terminal for terminal editors", Some(hint(about, t.muted)), terminal_pick),
        ],
    )]
}

fn list_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_as_a_sentence() {
        assert_eq!(list_names(&["Vim"]), "Vim");
        assert_eq!(list_names(&["Neovim", "Vim", "Helix"]), "Neovim, Vim and Helix");
    }
}
