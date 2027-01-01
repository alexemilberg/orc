//! Bots as the daemon keeps them (`lib/bots.ts`): each is one lasting conversation, and hands longer work to
//! background tasks, sessions of their own.

use std::collections::BTreeMap;

use rune::LocalTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::wire::{Activity, SessionView, split_id};

pub const COLORS: [&str; 10] = ["brown", "red", "orange", "amber", "green", "teal", "blue", "violet", "pink", "gray"];
pub const SHAPES: [&str; 8] = ["circle", "pebble", "square", "pill", "triangle", "hexagon", "cloud", "drop"];

/// The longest a bot's fields can be (the daemon's limits).
pub const MAX_NAME: usize = 40;
pub const MAX_ROLE: usize = 200;
pub const MAX_INSTRUCTIONS: usize = 8000;
pub const MAX_MEMORY: usize = 500;

/// A colour and a shape, each one of the lists above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: &'static str,
    pub shape: &'static str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Idle,
    Working,
    Waiting,
}

macro_rules! wire {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $field:ident: $ty:ty,)* })*) => {
        $($(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name { $($(#[$fm])* pub $field: $ty,)* })*
    };
}

wire! {
    Said { role: String, text: String, created_at: String, }
    /// `id` is its session's, and qualified in the app.
    Bot {
        id: String, name: String, role: String, instructions: String, color: String, shape: String, pinned: bool, created_at: String,
        /// It said something the user has not seen.
        unread: bool,
        running_tasks: u32,
        /// How many of those wait for the user to say yes or no.
        waiting_tasks: u32,
        /// The newest thing the user or the bot said; its text may be cut.
        last_message: Option<Said>,
        session: SessionView,
    }
    /// Work a bot handed out; `id` is its session's. `state`: `running`, `completed`, `failed` or `stopped`.
    BotTask {
        id: String, bot_id: String, title: String, instructions: String,
        /// The routine (a schedule's id) it is a run of; missing for one the bot started.
        routine_id: Option<String>,
        state: String,
        /// What it does right now.
        step: Option<String>,
        /// What it waits for the user to say yes or no to.
        approvals: Option<Vec<Activity>>,
        created_at: String, finished_at: Option<String>,
    }
    PluginField { id: String, label: String, placeholder: String, help: String,
        /// The daemon keeps it and never sends it back.
        secret: bool,
    }
    /// A set of tools a bot can be given, and what this bot has of it.
    Plugin {
        id: String, name: String, about: String, fields: Vec<PluginField>, added: bool,
        /// By field id, on one the bot has; secret fields are left out.
        settings: Option<BTreeMap<String, String>>,
        /// Why it does not work on the bot's computer now.
        problem: Option<String>,
    }
    /// A tool the user lets a bot use without asking.
    Grant { tool: String, created_at: String, }
    Memory { id: i64, text: String, created_at: String, updated_at: String, }
}

impl Bot {
    /// The bot's face; a colour or shape this app does not know becomes a plain one.
    pub fn look(&self) -> Look {
        Look {
            color: COLORS.into_iter().find(|c| *c == self.color).unwrap_or("gray"),
            shape: SHAPES.into_iter().find(|s| *s == self.shape).unwrap_or("circle"),
        }
    }

    pub fn status(&self) -> Status {
        match self.session.status.as_str() {
            _ if self.waiting_tasks > 0 => Status::Waiting,
            "working" => Status::Working,
            "needs_input" => Status::Waiting,
            _ => Status::Idle,
        }
    }

    fn last_at(&self) -> i64 {
        epoch_ms(self.last_message.as_ref().map_or(&self.created_at, |m| &m.created_at))
    }

    /// The second line of its row: what it is doing, or its last message as plain text.
    pub fn preview(&self) -> String {
        match (self.status(), &self.last_message) {
            (Status::Waiting, _) => "Needs your OK".into(),
            (Status::Working, _) => "Working…".into(),
            (_, None) => "No messages yet".into(),
            (_, Some(m)) if m.role == "user" => format!("You: {}", plain(&m.text)),
            (_, Some(m)) => plain(&m.text),
        }
    }
}

impl BotTask {
    pub fn asks(&self) -> bool {
        self.approvals.as_ref().is_some_and(|a| !a.is_empty())
    }

    /// `3 min`, `1 h 20 min`: how long it ran or has been running.
    pub fn time(&self, now: i64) -> String {
        let end = self.finished_at.as_deref().map_or(now, epoch_ms);
        match (end - epoch_ms(&self.created_at)).div_euclid(60_000) {
            m if m < 1 => "less than a minute".into(),
            m if m < 60 => format!("{m} min"),
            m if m % 60 == 0 => format!("{} h", m / 60),
            m => format!("{} h {} min", m / 60, m % 60),
        }
    }

    /// What it is up to, on one line: its step while it works, else how it ended.
    pub fn line(&self, now: i64) -> String {
        match self.state.as_str() {
            _ if self.asks() => "Needs your OK".into(),
            "running" => self.step.clone().unwrap_or_else(|| "Getting started".into()),
            "completed" => format!("Done in {}", self.time(now)),
            "failed" => format!("Failed after {}", self.time(now)),
            _ => format!("Stopped after {}", self.time(now)),
        }
    }
}

/// Markdown without its links, emphasis and list marks, on one line.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let label = &rest[at + 1..];
        let link = label.find(']').and_then(|end| Some((&label[..end], label[end + 1..].strip_prefix('(')?)));
        let link = link.and_then(|(name, target)| Some((name, &target[target.find(')')? + 1..])));
        match link {
            Some((name, after)) => {
                let before = &rest[..at];
                out.push_str(before.strip_suffix('!').unwrap_or(before));
                out.push_str(name);
                rest = after;
            }
            None => {
                out.push_str(&rest[..=at]);
                rest = label;
            }
        }
    }
    out.push_str(rest);
    let out = out.replace(['*', '`'], "");
    let mut lines = out.split('\n');
    let first = lines.next().unwrap_or_default().to_owned();
    lines.fold(first, |mut all, line| {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || c == '-');
        all.truncate(all.trim_end().len());
        all.push(' ');
        all.push_str(line);
        all
    })
}

/// The sidebar's sections: pinned bots, then the rest, the latest message first. Search looks at name and role.
pub fn sections<'a>(bots: &'a [Bot], query: &str) -> Vec<(&'static str, Vec<&'a Bot>)> {
    let q = query.trim().to_lowercase();
    let mut found: Vec<&Bot> = bots.iter().filter(|b| b.name.to_lowercase().contains(&q) || b.role.to_lowercase().contains(&q)).collect();
    found.sort_by_key(|b| std::cmp::Reverse(b.last_at()));
    let (pinned, others): (Vec<&Bot>, Vec<&Bot>) = found.into_iter().partition(|b| b.pinned);
    [("Pinned", pinned), ("Bots", others)].into_iter().filter(|(_, bots)| !bots.is_empty()).collect()
}

/// Which bot is on screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Selected {
    /// None was picked yet, so the first shows.
    #[default]
    First,
    /// The page that makes a new one.
    New,
    Bot(String),
}

/// The bot to show; None for the new-bot page.
pub fn shown<'a>(bots: &'a [Bot], selected: &Selected) -> Option<&'a Bot> {
    match selected {
        Selected::New => None,
        Selected::Bot(id) => bots.iter().find(|b| b.id == *id),
        Selected::First => sections(bots, "").first().and_then(|(_, bots)| bots.first().copied()),
    }
}

/// Whether a session's (qualified) id is a bot's: only bots without a project are numbered so.
pub fn is_bot_session(project: &str, chat: &str) -> bool {
    let number = split_id(chat).1.strip_prefix("bot-");
    project.is_empty() && number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A plugin's tool in words: `mcp__github__create_issue` is "GitHub: create issue", and a site's pages
/// `WebFetch(domain:svt.se)` are "Web pages: svt.se".
pub fn tool_label(tool: &str) -> String {
    if let Some(site) = tool.strip_prefix("WebFetch(domain:").and_then(|s| s.strip_suffix(')')).filter(|s| !s.is_empty()) {
        return format!("Web pages: {site}");
    }
    let Some((server, name)) = tool.strip_prefix("mcp__").and_then(|t| t.split_once("__")).filter(|(s, n)| !s.is_empty() && !n.is_empty()) else {
        return tool.to_owned();
    };
    let server = match server {
        "github" => "GitHub".to_owned(),
        "calendarlink" => "Calendar link".to_owned(),
        "ssh" => "Servers".to_owned(),
        s => s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect(),
    };
    format!("{server}: {}", name.replace('_', " "))
}

// ── Times ──

/// An RFC 3339 time as milliseconds since 1970; 0 when it is not one.
pub fn epoch_ms(s: &str) -> i64 {
    fn read(s: &str) -> Option<i64> {
        let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
        let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
        let secs = n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?;
        let rest = s.get(19..)?;
        let zone = rest.find(['Z', 'z', '+', '-'])?;
        let ms = rest[..zone].strip_prefix('.').map_or(Some(0), |f| format!("{f:0<3}").get(..3)?.parse::<i64>().ok())?;
        let offset = match rest[zone..].split_at(1) {
            ("Z" | "z", _) => 0,
            (sign, z) => (z.get(..2)?.parse::<i64>().ok()? * 60 + z.get(3..5)?.parse::<i64>().ok()?) * if sign == "-" { -60 } else { 60 },
        };
        // Howard Hinnant's `days_from_civil`.
        let y = if m <= 2 { y - 1 } else { y };
        let (era, doy) = (y.div_euclid(400), (153 * ((m + 9) % 12) + 2) / 5 + d - 1);
        let yoe = y.rem_euclid(400);
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        Some((days * 86_400 + secs - offset) * 1000 + ms)
    }
    read(s).unwrap_or(0)
}

/// The time now, and how the user's system writes times.
#[derive(Clone, Copy)]
pub struct Clock {
    pub now: i64,
    pub twelve: bool,
    pub month_first: bool,
}

impl Clock {
    pub fn of<S>(cx: &rune::Cx<S>) -> Self {
        let month_first = crate::platform::locale().is_none_or(|l| l.ends_with("-US"));
        Self { now: cx.unix_ms(), twelve: cx.system_hour_cycle() == rune::HourCycle::H12, month_first }
    }

    fn time(self, at: i64) -> String {
        let t = LocalTime::at(at);
        match (self.twelve, t.hour) {
            (false, h) => format!("{h:02}:{:02}", t.minute),
            (true, h) => format!("{:02}:{:02} {}", (h + 11) % 12 + 1, t.minute, if h < 12 { "AM" } else { "PM" }),
        }
    }

    fn days_ago(self, at: i64) -> i64 {
        day(self.now) - day(at)
    }

    /// A row's time: the clock today, then "Yesterday", the weekday, the date.
    pub fn row(self, at: i64) -> String {
        const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        match self.days_ago(at) {
            d if d <= 0 => self.time(at),
            1 => "Yesterday".into(),
            d if d < 7 => DAYS[day(at).rem_euclid(7) as usize].into(),
            _ => {
                let t = LocalTime::at(at);
                let month = MONTHS[t.month as usize - 1];
                if self.month_first { format!("{month} {}", t.day) } else { format!("{} {month}", t.day) }
            }
        }
    }

    /// The time over a run of messages, e.g. "Yesterday 14:02".
    pub fn stamp(self, at: i64) -> String {
        if self.days_ago(at) <= 0 { format!("Today {}", self.time(at)) } else { format!("{} {}", self.row(at), self.time(at)) }
    }
}

/// The local calendar day, counted from 1970.
fn day(at: i64) -> i64 {
    (at.div_euclid(1000) + i64::from(LocalTime::at(at).offset)).div_euclid(86_400)
}

/// The ready-made bots on the new-bot page.
pub struct Suggestion {
    pub name: &'static str,
    pub role: &'static str,
    pub description: &'static str,
    pub instructions: &'static str,
    pub look: Look,
}

pub const SUGGESTIONS: [Suggestion; 4] = [
    Suggestion {
        name: "Scout",
        role: "Research",
        description: "Digs into a question and comes back with sources",
        instructions: "Look at several independent sources before you answer. Start with the answer, then what backs it up, with links. Say what you are unsure of.",
        look: Look { color: "blue", shape: "drop" },
    },
    Suggestion {
        name: "Bargain",
        role: "Shopping research",
        description: "Compares products and prices before you buy",
        instructions: "Ask what I need it for and my budget if I haven't said. Compare a few real options in a table with prices and links, and tell me which one you would pick and why.",
        look: Look { color: "orange", shape: "hexagon" },
    },
    Suggestion {
        name: "Redline",
        role: "Editing",
        description: "Tightens your texts and explains the changes",
        instructions: "Keep my voice and my meaning. Give me the edited text first, then the few changes that matter most and why.",
        look: Look { color: "pink", shape: "cloud" },
    },
    Suggestion {
        name: "Compass",
        role: "Trip planning",
        description: "Plans trips day by day, with times and links",
        instructions: "Check opening hours and travel times instead of guessing. Plan day by day, leave room to breathe, and keep the plan in a file so we can change it later.",
        look: Look { color: "green", shape: "pebble" },
    },
];

/// Reads a daemon's list field; a missing one is empty.
pub fn list<T: serde::de::DeserializeOwned>(mut body: Value, field: &str) -> crate::api::ApiResult<Vec<T>> {
    crate::api::parse(body[field].take())
}
