//! Decides when a chat is worth a desktop notification (`main/chat-notifier.ts`): it asks for an approval or an
//! answer, or its work ended. It follows every daemon's changes, whether or not a window shows the chat.
//!
//! An event says only what the agent does now, and a change can be over in a moment (a queued message starts the
//! next turn right after the last). So the chat is looked at again shortly after; its conversation also has the words.

use std::collections::{HashMap, HashSet};

use rune::Tx;

use super::{Notifications, windows};
use crate::app::App;
use crate::wire::{ChangeEvent, Conversation, SessionView, daemon_of, qualify};

/// Long enough for an approval answered at once, or a next queued turn, to show up first.
const ASK_DELAY: u64 = 300;
const END_DELAY: u64 = 1000;
/// Between looks at a chat that keeps changing while it waits: each reads the whole conversation.
const ASK_AGAIN: u64 = 1000;
/// Waits before reading a chat again after its daemon did not answer.
const RETRY: [u64; 6] = [1000, 2000, 5000, 10_000, 30_000, 60_000];
const MAX_BODY: usize = 180;

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Whom it is about: a chat has one notification at a time.
    pub chat: String,
    /// What a click opens: the chat, or for a bot's task the bot, where it is answered.
    pub open: (String, String),
    pub title: String,
    pub body: String,
    /// Shown without a sound: the user was told of it before.
    pub silent: bool,
}

/// Why a chat is looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Ask,
    /// The work that began then ended.
    End { since: i64 },
}

/// A look at a chat, scheduled or under way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ticket {
    number: u64,
    look: Look,
    attempt: usize,
}

#[derive(Debug, PartialEq)]
pub enum Act {
    Dismiss(String),
    LookIn { ms: u64, chat: String, ticket: Ticket },
    Show(Notice),
}

#[derive(Default)]
struct Watched {
    project: String,
    /// When the work under way began, by the daemon's clock; None while the chat rests.
    busy_since: Option<i64>,
    pending: Option<Ticket>,
    /// The waiting chat changed since that look was scheduled: look once more after it.
    again: bool,
    /// The approvals already told about, or seen while the app was focused.
    asked: HashSet<String>,
    /// The approval its notification shows.
    shown: Option<String>,
}

type Read = Option<(SessionView, Conversation)>;

/// The rules, apart from clocks, the network and the desktop.
#[derive(Default)]
pub struct Notifier {
    chats: HashMap<String, Watched>,
    tickets: u64,
}

fn millis(time: &str) -> Option<i64> {
    time.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond())
}

impl Notifier {
    pub fn event(&mut self, event: &ChangeEvent) -> Vec<Act> {
        let Some(key) = event.session_id.clone() else { return vec![] };
        let at = millis(&event.created_at).unwrap_or_default();
        let watch = |chats: &mut HashMap<String, Watched>| {
            let chat = chats.entry(key.clone()).or_default();
            chat.project.clone_from(&event.project_id);
        };
        if event.kind == "session_created" {
            // Its setup is work too: one that fails goes straight to `exited`.
            watch(&mut self.chats);
            self.chats.get_mut(&key).unwrap().busy_since.get_or_insert(at);
            return vec![];
        }
        let Some(activity) = event.payload["activity"].as_str().filter(|_| event.kind == "session_updated") else { return vec![] };
        if event.payload["isTerminated"] == true {
            self.chats.remove(&key);
            return vec![Act::Dismiss(key)];
        }
        watch(&mut self.chats);
        let chat = self.chats.get_mut(&key).unwrap();
        match activity {
            "idle" | "exited" => {
                // Already resting, or first heard of at rest: nothing ended just now. A look already scheduled still runs.
                let Some(since) = chat.busy_since.take() else { return vec![] };
                chat.shown = None;
                vec![Act::Dismiss(key.clone()), self.schedule(&key, Look::End { since }, END_DELAY, 0)]
            }
            "waiting_input" => {
                chat.busy_since.get_or_insert(at);
                // A second approval can join the first, or one of two be answered. Other output can keep the
                // events coming, so a look already on its way is left to finish.
                if chat.pending.is_some_and(|t| t.look == Look::Ask) {
                    chat.again = true;
                    return vec![];
                }
                vec![self.schedule(&key, Look::Ask, ASK_DELAY, 0)]
            }
            _ => {
                // Working (again): what was asked is answered, what ended goes on.
                chat.busy_since.get_or_insert(at);
                chat.pending = None;
                chat.again = false;
                chat.shown = None;
                vec![Act::Dismiss(key)]
            }
        }
    }

    fn schedule(&mut self, key: &str, look: Look, ms: u64, attempt: usize) -> Act {
        self.tickets += 1;
        let ticket = Ticket { number: self.tickets, look, attempt };
        let chat = self.chats.entry(key.to_owned()).or_default();
        chat.pending = Some(ticket);
        chat.again = false;
        Act::LookIn { ms, chat: key.to_owned(), ticket }
    }

    /// Whether a look that is due should still read the chat.
    pub fn wants(&mut self, key: &str, ticket: Ticket, settings: Notifications, focused: bool) -> bool {
        let Some(chat) = self.chats.get_mut(key).filter(|c| c.pending == Some(ticket)) else { return false };
        if ticket.look != Look::Ask && (!settings.finished || focused) {
            chat.pending = None;
            return false;
        }
        true
    }

    /// What a look found; None when the daemon did not answer. One overtaken while it read says nothing.
    pub fn found(&mut self, key: &str, ticket: Ticket, read: &Read, settings: Notifications, focused: bool) -> Vec<Act> {
        let Some(chat) = self.chats.get_mut(key).filter(|c| c.pending == Some(ticket)) else { return vec![] };
        let Some((session, conversation)) = read else {
            let quiet = ticket.look != Look::Ask && focused;
            return match RETRY.get(ticket.attempt).filter(|_| !quiet) {
                Some(ms) => vec![self.schedule(key, ticket.look, *ms, ticket.attempt + 1)],
                None => {
                    chat.pending = None;
                    vec![]
                }
            };
        };
        let mut acts: Vec<Act> = match ticket.look {
            Look::Ask => chat.asks(key, session, conversation, settings.needs_input && !focused),
            Look::End { since } if settings.finished && !focused => ended(session, conversation, since).map(|body| chat.show(key, session, &body, false)).into_iter().collect(),
            Look::End { .. } => vec![],
        };
        if chat.again {
            acts.push(self.schedule(key, ticket.look, ASK_AGAIN, 0));
        } else {
            chat.pending = None;
        }
        acts
    }

    /// The user has the chat in front of them.
    pub fn seen(&mut self, key: &str) -> Act {
        if let Some(chat) = self.chats.get_mut(key) {
            chat.shown = None;
        }
        Act::Dismiss(key.to_owned())
    }

    /// Forgets a daemon's chats: the app no longer connects to it, or its id now names another server.
    pub fn remove_daemon(&mut self, daemon: &str) -> Vec<Act> {
        let gone: Vec<String> = self.chats.keys().filter(|k| daemon_of(k) == daemon).cloned().collect();
        self.chats.retain(|k, _| !gone.contains(k));
        gone.into_iter().map(Act::Dismiss).collect()
    }
}

impl Watched {
    fn asks(&mut self, key: &str, session: &SessionView, conversation: &Conversation, tell: bool) -> Vec<Act> {
        let pending: Vec<_> = conversation.activities.iter().filter(|a| a.activity_kind == "approval" && a.status == "pending").collect();
        let mut fresh = None;
        for a in &pending {
            if self.asked.insert(a.id.clone()) {
                fresh = Some(*a);
            }
        }
        let answered = self.shown.as_ref().is_some_and(|id| !pending.iter().any(|a| a.id == *id));
        if fresh.is_none() && !answered {
            return vec![];
        }
        // A new one, or the one still open once the one shown was answered.
        match fresh.or(pending.last().copied()).filter(|_| tell) {
            Some(next) => {
                self.shown = Some(next.id.clone());
                let question = next.detail.as_ref().and_then(|d| d.questions.as_ref()?.first()).map(|q| &q.question).filter(|q| !q.is_empty());
                let body = question.map_or_else(|| format!("Needs your approval: {}", next.summary), |q| format!("Asks: {q}"));
                vec![self.show(key, session, &body, fresh.is_none())]
            }
            None if answered => {
                self.shown = None;
                vec![Act::Dismiss(key.to_owned())]
            }
            None => vec![],
        }
    }

    fn show(&self, key: &str, session: &SessionView, body: &str, silent: bool) -> Act {
        let bot = session.workspace.as_ref().and_then(|w| w.bot_id.as_deref()).filter(|b| !b.is_empty());
        let open = bot.map_or_else(|| (self.project.clone(), key.to_owned()), |bot| (String::new(), qualify(daemon_of(key), bot)));
        let title = Some(one_line(&session.display_name)).filter(|t| !t.is_empty()).unwrap_or_else(|| "Chat".into());
        Act::Show(Notice { chat: key.to_owned(), open, title, body: one_line(body), silent })
    }
}

/// What came of the work that began at `since`; None when it is nothing to tell.
fn ended(session: &SessionView, conversation: &Conversation, since: i64) -> Option<String> {
    let kind = session.workspace.as_ref().map_or("", |w| w.kind.as_str());
    // The bot itself tells the user what came of its task. And the user is already done with an ended chat.
    if kind == "bot_task" || session.is_terminated || session.done_at.is_some() || session.ends_at.is_some() {
        return None;
    }
    // Only a turn that ended in this stretch: an agent that merely (re)started, or stopped while idle, finished nothing.
    let turn = conversation.turns.iter().rfind(|t| t.completed_at.as_deref().and_then(millis).is_some_and(|at| at >= since))?;
    if turn.state == "failed" || (turn.state == "interrupted" && turn.failure_code.as_deref() == Some("DAEMON_RESTARTED")) {
        let why = turn.error_message.as_deref().filter(|m| !m.is_empty()).unwrap_or("The agent stopped.");
        return Some(format!("Failed: {why}"));
    }
    if turn.state != "completed" {
        // Interrupted or cancelled: the user did that.
        return None;
    }
    let reply = conversation.messages.iter().rfind(|m| m.role == "assistant" && m.turn_id.as_ref() == Some(&turn.id) && !m.text.trim().is_empty());
    // A bot writes to the user, as people do; a chat reports on its work.
    match (reply, kind == "bot") {
        (Some(m), true) => Some(plain_text(&m.text)),
        (Some(m), false) => Some(format!("Finished: {}", plain_text(&m.text))),
        (None, true) => None,
        (None, false) => Some("Finished".into()),
    }
}

/// One short line, otherwise as written: a command or path must read as it is.
fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_BODY {
        return line;
    }
    let cut: String = line.chars().take(MAX_BODY - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Markdown as one short plain line: a notification renders none of it.
fn plain_text(markdown: &str) -> String {
    let mut out = String::new();
    for line in markdown.lines() {
        let line = line.trim_start();
        let mark = line.split_whitespace().next().unwrap_or_default();
        let is_mark = matches!(mark, ">" | "-" | "*" | "+") || (mark.len() <= 6 && !mark.is_empty() && mark.chars().all(|c| c == '#'));
        out.push_str(if is_mark { &line[mark.len()..] } else { line });
        out.push('\n');
    }
    one_line(&unlink(&out).replace("**", "").replace("__", "").replace('`', ""))
}

/// `[words](address)` as its words.
fn unlink(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let link = rest[open..].find("](").and_then(|mid| {
            let words = &rest[open + 1..open + mid];
            let end = rest[open + mid..].find(')')?;
            (!words.contains(']')).then_some((words, open + mid + end + 1))
        });
        let Some((words, end)) = link else {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        };
        out.push_str(rest[..open].strip_suffix('!').unwrap_or(&rest[..open]));
        out.push_str(words);
        rest = &rest[end..];
    }
    out + rest
}

// ── Acting on them ──

#[derive(Default)]
pub struct State {
    rules: Notifier,
    /// The chats with a notification up.
    up: HashSet<String>,
}

pub fn on_event(app: &mut App, event: &ChangeEvent) {
    let acts = app.platform.notifier.rules.event(event);
    act(app, acts);
}

pub fn remove_daemon(app: &mut App, daemon: &str) {
    let acts = app.platform.notifier.rules.remove_daemon(daemon);
    act(app, acts);
}

/// Takes back the notification of a chat the user has in front of them.
pub fn seen(app: &mut App, chat: &str) {
    let done = app.platform.notifier.rules.seen(chat);
    act(app, vec![done]);
}

/// Takes them all back: nothing is left to answer a click on them.
pub fn clear(app: &mut App) {
    let up: Vec<Act> = app.platform.notifier.up.iter().cloned().map(Act::Dismiss).collect();
    act(app, up);
}

fn act(app: &mut App, acts: Vec<Act>) {
    for one in acts {
        match one {
            Act::Dismiss(chat) => {
                if app.platform.notifier.up.remove(&chat) {
                    desktop::remove(&chat);
                }
            }
            Act::Show(notice) => {
                app.platform.notifier.up.insert(notice.chat.clone());
                desktop::post(&notice, app.platform.notifications.sound);
            }
            Act::LookIn { ms, chat, ticket } => app.after(ms, move |app, _| look(app, chat, ticket)),
        }
    }
}

fn look(app: &mut App, chat: String, ticket: Ticket) {
    let (settings, focused) = (super::notifications(app), app.focused);
    if !app.platform.notifier.rules.wants(&chat, ticket, settings, focused) {
        return;
    }
    let id = chat.clone();
    app.spawn(
        move |api| {
            let session = api.session(&id, "GET", "", None).ok()?["session"].take();
            Some((serde_json::from_value(session).ok()?, api.conversation(&id).ok()?))
        },
        move |app, read: Read, _| {
            let (settings, focused) = (super::notifications(app), app.focused);
            let acts = app.platform.notifier.rules.found(&chat, ticket, &read, settings, focused);
            act(app, acts);
        },
    );
}

/// A clicked notification: its chat is shown, in its own window if it has one.
fn clicked(app: &mut App, chat: &str, open: (&str, &str), tx: &mut Tx) {
    seen(app, chat);
    windows::show_chat(app, open.0, open.1, tx);
}

/// The system's notifications. Nothing here runs headless.
pub mod desktop {
    use rune::AppHandle;
    use rune_notify::{Identity, Notification};

    use super::{App, Notice, clicked, windows};
    use crate::platform::{app_id, icon_file};

    const RUNNING: &str = "still-running";

    /// Names the app to the system. On Windows that writes its name and icon under
    /// `HKCU\Software\Classes\AppUserModelId`, without which no notification can show.
    pub fn register(handle: &AppHandle<App>) {
        let mut who = Identity::new(app_id(), "orc");
        if let Some(icon) = icon_file() {
            who = who.icon(icon);
        }
        if let Err(e) = rune_notify::register(&who) {
            eprintln!("notifications are off: {e}");
        }
        let handle = handle.clone();
        rune_notify::on_click(move |click| {
            handle.update(move |app, tx| match (click.get("chat"), click.get("open"), click.get("project")) {
                (Some(chat), Some(open), Some(project)) => clicked(app, chat, (project, open), tx),
                _ => windows::show_main(app),
            });
        });
    }

    pub fn post(n: &Notice, sound: bool) {
        if rune::is_headless() {
            return;
        }
        let note = Notification::new(&n.chat, &n.title).body(&n.body).sound(sound && !n.silent);
        rune_notify::post(&note.info("chat", &n.chat).info("project", &n.open.0).info("open", &n.open.1));
    }

    pub fn remove(chat: &str) {
        if !rune::is_headless() {
            rune_notify::remove(&[chat]);
        }
    }

    /// Says that closing the window did not quit the app.
    pub fn post_still_running() {
        if !rune::is_headless() {
            let body = "Chats and schedules carry on. Open or quit orc from its tray icon, or change this in Settings.";
            rune_notify::post(&Notification::new(RUNNING, "orc is still running").body(body));
        }
    }
}

#[cfg(test)]
#[path = "notifier_tests.rs"]
mod tests;
