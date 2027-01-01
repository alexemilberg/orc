//! The choices this app keeps itself: what new chats start with (`lib/chat-defaults.ts`), the key that sends a
//! message (`lib/send-key.ts`) and the size of the interface (`shared/app-settings.ts`).

use std::collections::BTreeMap;

use rune::{Icon, KeyEvent};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::composer::{DEFAULT_HARNESS, HARNESSES};
use crate::icons;
use crate::prefs::Prefs;

// ── New chats ──

/// How a new chat starts; the new-chat composer applies it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatDefaults {
    pub approval_mode: String,
    pub plan_mode: bool,
    /// The agent offered first; Claude Code when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// What each agent runs with, by its id; its own default where missing.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, AgentDefaults>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl Default for ChatDefaults {
    fn default() -> Self {
        Self { approval_mode: "default".into(), plan_mode: false, harness: None, agents: BTreeMap::new() }
    }
}

const CHAT_DEFAULTS: &str = "orc.chat-defaults";

pub const APPROVALS: [(&str, &str, &Icon); 4] = [
    ("default", "Ask for approval", &icons::HAND),
    ("accept-edits", "Accept edits", &icons::PENCIL_LINE),
    ("auto", "Auto", &icons::SHIELD_CHECK),
    ("bypass-permissions", "Bypass permissions", &icons::SHIELD_ALERT),
];

fn is_harness(id: &str) -> bool {
    HARNESSES.iter().any(|h| h.0 == id)
}

impl ChatDefaults {
    /// The agent a new chat is offered first: the project's (`own`), else the default one.
    pub fn first_harness<'a>(&'a self, own: &'a str) -> &'a str {
        if is_harness(own) { own } else { self.harness.as_deref().unwrap_or(DEFAULT_HARNESS) }
    }

    /// The same for a plain chat or a bot, which not every agent can run.
    pub fn first_plain_harness(&self) -> &str {
        self.harness.as_deref().filter(|id| HARNESSES.iter().any(|h| h.0 == *id && h.2)).unwrap_or(DEFAULT_HARNESS)
    }
}

pub fn chat_defaults(prefs: &Prefs) -> ChatDefaults {
    let mut d: ChatDefaults = prefs.get(CHAT_DEFAULTS).unwrap_or_default();
    if !APPROVALS.iter().any(|a| a.0 == d.approval_mode) {
        d.approval_mode = ChatDefaults::default().approval_mode;
    }
    d.harness = d.harness.filter(|h| is_harness(h));
    d.agents.retain(|id, own| is_harness(id) && *own != AgentDefaults::default());
    d
}

pub fn change_chat_defaults(app: &mut App, change: impl FnOnce(&mut ChatDefaults)) {
    let mut next = chat_defaults(&app.prefs);
    change(&mut next);
    app.prefs.set(CHAT_DEFAULTS, next);
}

// ── The key that sends ──

const SEND_KEY: &str = "orc.send-key";

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SendKey {
    /// Shift+Enter starts a new line.
    #[default]
    Enter,
    /// Ctrl+Enter, where Enter starts one.
    ModEnter,
}

impl SendKey {
    pub const ALL: [Self; 2] = [Self::Enter, Self::ModEnter];

    pub fn of(prefs: &Prefs) -> Self {
        prefs.get(SEND_KEY).unwrap_or_default()
    }

    pub fn save(self, app: &mut App) {
        app.prefs.set(SEND_KEY, self);
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Enter => "Enter",
            Self::ModEnter if cfg!(target_os = "macos") => "⌘Enter",
            Self::ModEnter => "Ctrl+Enter",
        }
    }

    /// The key that starts a new line meanwhile.
    pub fn new_line(self) -> &'static str {
        match self {
            Self::Enter => "Shift+Enter",
            Self::ModEnter => "Enter",
        }
    }
}

// ── The size of the interface ──

const ZOOM: &str = "orc.zoom";
/// In percent of the normal size.
pub const ZOOM_LEVELS: [u32; 5] = [90, 100, 110, 125, 150];
const NORMAL: u32 = 100;

pub fn zoom(prefs: &Prefs) -> u32 {
    prefs.get(ZOOM).filter(|z| ZOOM_LEVELS.contains(z)).unwrap_or(NORMAL)
}

pub fn set_zoom(app: &mut App, percent: u32) {
    app.prefs.set(ZOOM, percent);
}

fn step(now: u32, larger: bool) -> u32 {
    let at = ZOOM_LEVELS.iter().position(|z| *z == now).unwrap_or(1);
    ZOOM_LEVELS[if larger { (at + 1).min(ZOOM_LEVELS.len() - 1) } else { at.saturating_sub(1) }]
}

/// Ctrl with plus, minus or 0, as in a browser. The plus may come as the `=` it shares a key with.
pub fn zoom_key(app: &mut App, key: &KeyEvent) -> bool {
    if key.mods.alt {
        return false;
    }
    let now = zoom(&app.prefs);
    let next = if key.is_command('+') || key.is_command('=') {
        step(now, true)
    } else if key.is_command('-') {
        step(now, false)
    } else if key.is_command('0') {
        NORMAL
    } else {
        return false;
    };
    set_zoom(app, next);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chat_defaults_ignore_what_they_do_not_know() {
        let mut p = Prefs::memory();
        assert_eq!(chat_defaults(&p), ChatDefaults::default());
        p.set(CHAT_DEFAULTS, json!({ "approvalMode": "auto", "planMode": true }));
        assert_eq!(chat_defaults(&p), ChatDefaults { approval_mode: "auto".into(), plan_mode: true, ..Default::default() });
        p.set(CHAT_DEFAULTS, json!({ "approvalMode": "yolo", "planMode": true }));
        assert_eq!(chat_defaults(&p), ChatDefaults { plan_mode: true, ..Default::default() });
        p.set(CHAT_DEFAULTS, "auto");
        assert_eq!(chat_defaults(&p), ChatDefaults::default());
        p.set(CHAT_DEFAULTS, json!({ "harness": "hal", "agents": { "hal": { "model": "9000" }, "codex": { "effort": "high" }, "grok": {} } }));
        let d = chat_defaults(&p);
        assert_eq!((d.harness.as_deref(), d.agents.len()), (None, 1));
        assert_eq!(d.agents["codex"], AgentDefaults { model: None, effort: Some("high".into()) });
        assert_eq!(serde_json::to_value(&d).unwrap(), json!({ "approvalMode": "default", "planMode": false, "agents": { "codex": { "effort": "high" } } }));
    }

    #[test]
    fn a_projects_agent_comes_before_the_default_one() {
        let d = |h: Option<&str>| ChatDefaults { harness: h.map(Into::into), ..Default::default() };
        assert_eq!(d(None).first_harness(""), "claude-code");
        assert_eq!(d(Some("codex")).first_harness(""), "codex");
        assert_eq!(d(Some("codex")).first_harness("opencode"), "opencode");
        assert_eq!(d(Some("codex")).first_harness("gone"), "codex");
        // OpenCode cannot go without its coding tools.
        assert_eq!([Some("codex"), Some("opencode"), None].map(|h| d(h).first_plain_harness().to_owned()), ["codex", "claude-code", "claude-code"]);
    }

    #[test]
    fn the_send_key_reads_as_the_electron_apps() {
        let mut p = Prefs::memory();
        assert_eq!(SendKey::of(&p), SendKey::Enter);
        p.set(SEND_KEY, "mod-enter");
        assert_eq!(SendKey::of(&p), SendKey::ModEnter);
        p.set(SEND_KEY, "space");
        assert_eq!(SendKey::of(&p), SendKey::Enter);
    }

    #[test]
    fn the_size_goes_in_steps_and_stops_at_the_ends() {
        assert_eq!([90, 100, 150].map(|z| (step(z, false), step(z, true))), [(90, 100), (90, 110), (125, 150)]);
        let mut p = Prefs::memory();
        p.set(ZOOM, 400);
        assert_eq!(zoom(&p), 100);
    }
}
