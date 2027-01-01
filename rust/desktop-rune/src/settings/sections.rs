//! The settings pages that only show choices: closing, appearance, new chats, notifications and "Open in".

use std::rc::Rc;

use rune::{El, Icon};
use serde::{Deserialize, Serialize};

use super::appearance::{MODES, swatch};
use super::controls::{Choice, Select, Switch, group, hint, setting};
use super::palettes::THEMES;
use super::themes::{self, Mode};
use crate::app::App;
use crate::icons;
use crate::inspector;
use crate::platform::{self, CloseAction, Notifications, OpenTarget};
use crate::prefs::Prefs;
use crate::ui::{Ui, glyph};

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
    vec![group(&t, None, vec![setting(&t, narrow, "When I close the window", Some(hint(about, t.muted)), pick)])]
}

pub fn appearance(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let (mode, style) = themes::choice(&app.prefs);
    let (ink, dark, line) = (t.text, t.dark, t.border);
    let mode = Select {
        key: "theme-mode",
        label: "Mode",
        value: Some(mode.id()),
        placeholder: "None",
        disabled: false,
        choices: MODES.iter().map(|&(m, name, icon)| Choice::new(m.id(), name).icon(move || glyph(icon, 14.0, ink))).collect(),
    };
    let mode = mode.show(app, ui, |app, id, _| themes::set_mode(app, Mode::from_id(id).unwrap_or_default()));
    let style = Select {
        key: "theme-style",
        label: "Theme",
        value: Some(style.id),
        placeholder: "None",
        disabled: false,
        choices: THEMES.iter().map(|d| Choice::new(d.id, d.label).icon(move || swatch(d, dark, line))).collect(),
    };
    let style = style.show(app, ui, |app, id, _| themes::set_style(app, id));
    vec![
        group(&t, None, vec![setting(&t, narrow, "Mode", None, mode), setting(&t, narrow, "Theme", None, style)]),
        inspector::code_view_settings(app, ui),
    ]
}

/// How a new chat starts (`lib/chat-defaults.ts`); the new-chat composer applies it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatDefaults {
    pub approval_mode: String,
    pub plan_mode: bool,
}

impl Default for ChatDefaults {
    fn default() -> Self {
        Self { approval_mode: "default".into(), plan_mode: false }
    }
}

const CHAT_DEFAULTS: &str = "orc.chat-defaults";

pub const APPROVALS: [(&str, &str, &Icon); 4] = [
    ("default", "Ask for approval", &icons::HAND),
    ("accept-edits", "Accept edits", &icons::PENCIL_LINE),
    ("auto", "Auto", &icons::SHIELD_CHECK),
    ("bypass-permissions", "Bypass permissions", &icons::SHIELD_ALERT),
];

pub fn chat_defaults(prefs: &Prefs) -> ChatDefaults {
    let mut d: ChatDefaults = prefs.get(CHAT_DEFAULTS).unwrap_or_default();
    if !APPROVALS.iter().any(|a| a.0 == d.approval_mode) {
        d.approval_mode = ChatDefaults::default().approval_mode;
    }
    d
}

pub fn chats(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let now = chat_defaults(&app.prefs);
    let bypass = now.approval_mode == "bypass-permissions";
    let about = if bypass {
        hint("Every new chat edits files and runs commands without asking first.", t.needs_you)
    } else {
        hint("What a new chat starts with. Where its agent doesn't offer it, the chat starts by asking for approval.", t.muted)
    };
    let pick = Select {
        key: "default-permissions",
        label: "Permissions",
        value: Some(&now.approval_mode),
        placeholder: "None",
        disabled: false,
        choices: APPROVALS
            .iter()
            .map(|&(id, name, icon)| {
                let ink = if id == "bypass-permissions" { t.needs_you } else { t.text };
                Choice::new(id, name).icon(move || glyph(icon, 14.0, ink))
            })
            .collect(),
    };
    let pick = pick.show(app, ui, |app, id, _| {
        let next = ChatDefaults { approval_mode: id.to_owned(), ..chat_defaults(&app.prefs) };
        app.prefs.set(CHAT_DEFAULTS, next);
    });
    let plan = Switch { key: "default-plan", label: "Start new chats in plan mode", on: now.plan_mode, disabled: false, help: None }.show(&t, |app, on, _| {
        let next = ChatDefaults { plan_mode: on, ..chat_defaults(&app.prefs) };
        app.prefs.set(CHAT_DEFAULTS, next);
    });
    let plan_about = hint("The agent plans before it changes anything. Where its agent has no plan mode, the chat starts without it.", t.muted);
    vec![group(
        &t,
        Some("Default conversation mode"),
        vec![setting(&t, narrow, "Permissions", Some(about), pick), setting(&t, narrow, "Start in plan mode", Some(plan_about), plan)],
    )]
}

pub fn notifications(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let now = platform::notifications(app);
    let needs = Switch { key: "notify-needs-you", label: "Notify when a chat needs you", on: now.needs_input, disabled: false, help: None }
        .show(&t, |app, on, _| platform::set_notifications(app, Notifications { needs_input: on, ..platform::notifications(app) }));
    let finished = Switch { key: "notify-finished", label: "Notify when a chat finishes", on: now.finished, disabled: false, help: None }
        .show(&t, |app, on, _| platform::set_notifications(app, Notifications { finished: on, ..platform::notifications(app) }));
    vec![group(
        &t,
        Some("When orc is not focused"),
        vec![
            setting(&t, narrow, "Needs you", Some(hint("A chat asks for approval or has a question.", t.muted)), needs),
            setting(&t, narrow, "Finished", Some(hint("A chat finishes its work, or fails.", t.muted)), finished),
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
    let app_pick = Select { key: "open-in-default", label: "Default app", value: now.preferred.as_deref(), placeholder: "None found", disabled: false, choices: apps }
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
    fn chat_defaults_ignore_what_they_do_not_know() {
        let mut p = Prefs::memory();
        assert_eq!(chat_defaults(&p), ChatDefaults::default());
        p.set(CHAT_DEFAULTS, serde_json::json!({ "approvalMode": "auto", "planMode": true }));
        assert_eq!(chat_defaults(&p), ChatDefaults { approval_mode: "auto".into(), plan_mode: true });
        p.set(CHAT_DEFAULTS, serde_json::json!({ "approvalMode": "yolo", "planMode": true }));
        assert_eq!(chat_defaults(&p), ChatDefaults { approval_mode: "default".into(), plan_mode: true });
        p.set(CHAT_DEFAULTS, "auto");
        assert_eq!(chat_defaults(&p), ChatDefaults::default());
    }

    #[test]
    fn names_read_as_a_sentence() {
        assert_eq!(list_names(&["Vim"]), "Vim");
        assert_eq!(list_names(&["Neovim", "Vim", "Helix"]), "Neovim, Vim and Helix");
    }
}
