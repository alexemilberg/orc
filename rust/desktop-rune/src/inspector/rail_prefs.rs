//! The details rail's saved choices (`lib/inspector-prefs.ts`). Its width is one preference for every window;
//! whether it is open, its view and its open sections belong to the chat. A new chat starts with it closed.
//!
//! A record from before chats had their own holds one shared `open` flag. When that was on, `openBefore` is
//! stamped: chats made before then keep starting open, so nobody's rail closes under them.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::time::parse_ms;

pub const KEY: &str = "orc.chat-inspector";
pub const MIN_WIDTH: f32 = 240.0;
pub const MAX_WIDTH: f32 = 520.0;
pub const DEFAULT_WIDTH: f32 = 300.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum View {
    #[default]
    Overview,
    /// The sub-agents.
    Activity,
    Changes,
    Files,
}

impl View {
    pub const ALL: [Self; 4] = [Self::Overview, Self::Activity, Self::Changes, Self::Files];

    fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Activity => "activity",
            Self::Changes => "changes",
            Self::Files => "files",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    Status,
    Plan,
    Files,
    Activity,
    Workspace,
    Pulls,
    Uncommitted,
    Commits,
}

const SECTIONS: [(Section, &str); 8] = [
    (Section::Status, "status"),
    (Section::Plan, "plan"),
    (Section::Files, "files"),
    (Section::Activity, "activity"),
    (Section::Workspace, "workspace"),
    (Section::Pulls, "pulls"),
    (Section::Uncommitted, "uncommitted"),
    (Section::Commits, "commits"),
];

/// One chat's rail. `closed` has a bit for each folded section.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rail {
    pub open: bool,
    pub view: View,
    closed: u8,
}

impl Rail {
    pub fn shows(&self, section: Section) -> bool {
        self.closed & (1 << section as u8) == 0
    }

    pub fn toggle(&mut self, section: Section) {
        self.closed ^= 1 << section as u8;
    }

    fn default_look(&self) -> bool {
        self.view == View::Overview && self.closed == 0
    }

    fn read(value: &Value, fallback_open: bool) -> Option<Self> {
        let record = value.as_object()?;
        let mut rail = Self { open: record.get("open").and_then(Value::as_bool).unwrap_or(fallback_open), ..Self::default() };
        let view = record.get("tab").and_then(Value::as_str);
        rail.view = View::ALL.into_iter().find(|v| Some(v.id()) == view).unwrap_or_default();
        for (section, name) in SECTIONS {
            if value["sections"][name] == Value::Bool(false) {
                rail.toggle(section);
            }
        }
        Some(rail)
    }

    fn write(&self) -> Value {
        let mut out = json!({ "open": self.open });
        if self.view != View::Overview {
            out["tab"] = self.view.id().into();
        }
        if self.closed != 0 {
            out["sections"] = SECTIONS.iter().filter(|(s, _)| !self.shows(*s)).map(|(_, name)| ((*name).to_owned(), Value::Bool(false))).collect::<Map<_, _>>().into();
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RailPrefs {
    pub width: f32,
    /// Chats made before this moment (epoch ms) start open.
    open_before: Option<i64>,
    chats: BTreeMap<String, Rail>,
}

impl Default for RailPrefs {
    fn default() -> Self {
        Self { width: DEFAULT_WIDTH, open_before: None, chats: BTreeMap::new() }
    }
}

pub fn clamp_width(width: f32) -> f32 {
    if width.is_finite() { width.clamp(MIN_WIDTH, MAX_WIDTH).round() } else { DEFAULT_WIDTH }
}

impl RailPrefs {
    pub fn read(stored: &Value, now: i64) -> Self {
        if !stored.is_object() {
            return Self::default();
        }
        let shared_open = stored["open"] == Value::Bool(true);
        let open_before = if shared_open { Some(now) } else { stored["openBefore"].as_f64().map(|ms| ms as i64).filter(|_| stored["open"].is_null()) };
        let mut chats = BTreeMap::new();
        for (id, value) in stored["sessions"].as_object().into_iter().flatten() {
            let Some(rail) = Rail::read(value, shared_open).filter(|_| !id.is_empty()) else { continue };
            // Every chat starts closed then, so a closed record with nothing else says nothing.
            if open_before.is_some() || rail.open || !rail.default_look() {
                chats.insert(id.clone(), rail);
            }
        }
        Self { width: stored["width"].as_f64().map_or(DEFAULT_WIDTH, |w| clamp_width(w as f32)), open_before, chats }
    }

    pub fn write(&self) -> Value {
        let mut out = json!({ "width": self.width as i64 });
        if let Some(at) = self.open_before {
            out["openBefore"] = at.into();
        }
        if !self.chats.is_empty() {
            out["sessions"] = self.chats.iter().map(|(id, rail)| (id.clone(), rail.write())).collect::<Map<_, _>>().into();
        }
        out
    }

    fn default_open(&self, created_at: &str) -> bool {
        matches!((self.open_before, parse_ms(created_at)), (Some(before), Some(created)) if created < before)
    }

    /// A chat's rail as it was left. `created_at` decides for a chat without a record.
    pub fn rail(&self, chat: &str, created_at: &str) -> Rail {
        self.chats.get(chat).copied().unwrap_or_else(|| Rail { open: self.default_open(created_at), ..Rail::default() })
    }

    /// Remembers a chat's rail. One back at its defaults drops its record.
    pub fn remember(&mut self, chat: &str, created_at: &str, rail: Rail) {
        if chat.is_empty() {
            return;
        }
        if rail.open == self.default_open(created_at) && rail.default_look() {
            self.chats.remove(chat);
        } else {
            self.chats.insert(chat.to_owned(), rail);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "2026-01-01T00:00:00Z";
    const NEW: &str = "2026-03-01T00:00:00Z";
    const UPGRADE: i64 = 1_770_000_000_000;

    #[test]
    fn a_new_chat_starts_closed_and_keeps_its_own_choices() {
        let mut p = RailPrefs::read(&Value::Null, UPGRADE);
        assert!(!p.rail("a", NEW).open);
        let mut rail = p.rail("a", NEW);
        rail.open = true;
        rail.view = View::Files;
        rail.toggle(Section::Plan);
        p.remember("a", NEW, rail);
        assert_eq!(p.write(), json!({"width": 300, "sessions": {"a": {"open": true, "tab": "files", "sections": {"plan": false}}}}));
        assert_eq!(RailPrefs::read(&p.write(), 0), p);
        assert_eq!(p.rail("b", NEW), Rail::default());
        p.remember("a", NEW, Rail::default());
        assert_eq!(p.write(), json!({"width": 300}));
    }

    #[test]
    fn every_view_is_remembered() {
        for view in View::ALL {
            let mut p = RailPrefs::default();
            p.remember("a", NEW, Rail { open: true, view, ..Rail::default() });
            assert_eq!(RailPrefs::read(&p.write(), 0).rail("a", NEW).view, view);
        }
    }

    #[test]
    fn a_shared_open_flag_keeps_older_chats_open() {
        let mut p = RailPrefs::read(&json!({"width": 9000, "open": true, "sessions": {"x": {"sections": {"files": false}}}}), UPGRADE);
        assert_eq!(p.width, MAX_WIDTH);
        assert!(p.rail("x", NEW).open && !p.rail("x", NEW).shows(Section::Files));
        assert!(p.rail("old", OLD).open && !p.rail("new", NEW).open && !p.rail("unknown", "").open);
        p.remember("old", OLD, Rail::default());
        let again = RailPrefs::read(&p.write(), UPGRADE + 1);
        assert_eq!(again, p);
        assert!(!again.rail("old", OLD).open);
    }

    #[test]
    fn records_that_say_nothing_or_make_no_sense_are_dropped() {
        let p = RailPrefs::read(&json!({"width": "wide", "openBefore": 5, "open": false, "sessions": {"a": {"open": false}, "b": 3, "": {"open": true}, "c": {"open": true, "tab": "nope"}}}), 0);
        assert_eq!(p.write(), json!({"width": 300, "sessions": {"c": {"open": true}}}));
    }
}
