//! Ctrl+K: find a chat or project and go there, or run an action (`CommandPalette.tsx`).
//! What is typed only searches: chats are started with Ctrl+N, never from here.

use std::rc::Rc;

use rune::{Cx, Icon, KeyEvent, Tx, row};

use super::command_list::{CommandList, Item, Typed};
use super::search::{self, Group, Rank};
use super::{actions, chats};
use crate::app::{App, Mode, Page};
use crate::icons;
use crate::platform;
use crate::schedules::{self, Target};
use crate::theme::CAPTION;
use crate::ui::{self, Ui};
use crate::wire::SessionView;
use crate::{projects, settings};

#[derive(Default)]
pub struct Palette {
    open: bool,
    typed: Typed,
}

pub fn is_open(app: &App) -> bool {
    app.sidebar.palette.open
}

/// Opens the command palette (Ctrl+K).
pub fn open(app: &mut App, _: &mut Tx) {
    app.close_menu();
    app.sidebar.palette = Palette { open: true, ..Palette::default() };
}

fn close(app: &mut App) {
    app.sidebar.palette.open = false;
}

pub fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods.shift || key.mods.alt || tx.window_key().is_some_and(|k| k.starts_with("chat:")) {
        return false;
    }
    if key.is_command('b') {
        super::toggle(app);
        return true;
    }
    // Not over a dialog: the two would fight over focus.
    if !key.is_command('k') || app.dialog_open.get() {
        return false;
    }
    if is_open(app) { close(app) } else { open(app, tx) }
    true
}

pub fn overlay(app: &App, cx: &mut Cx<App>, ui: &mut Ui) {
    if !is_open(app) || !ui.is_main() {
        return;
    }
    let typed = &app.sidebar.palette.typed;
    let searching = !typed.query.text.trim().is_empty();
    let mut last = None;
    let found = search::filter(entries(app, cx.unix_ms(), cx.system_dark()), &typed.query.text, |e| &e.item.label, |e| &e.rank);
    let items = found.into_iter().map(|e| {
        let heading = (last != Some(e.rank.group)).then(|| e.rank.group.title(searching));
        last = Some(e.rank.group);
        Item { heading, ..e.item }
    });
    let t = &ui.t;
    let footer = row()
        .w_full()
        .child(ui::label("↑↓ to move · Enter to open · Esc to close", CAPTION, t.muted).truncate().grow(1.0).shrink())
        .child(ui::label("Ctrl+N new chat", CAPTION, t.muted));
    let list = CommandList {
        key: "palette",
        name: "Command palette",
        label: "Results",
        placeholder: "Search chats, projects and actions…",
        items: items.collect(),
        empty: "Nothing matches.",
        footer: Some(footer),
        typed: |app| &mut app.sidebar.palette.typed,
        close,
    };
    list.show(typed, ui);
}

struct Entry {
    item: Item,
    rank: Rank,
}

impl Entry {
    fn new(id: impl Into<String>, group: Group, label: impl Into<String>, words: &[&str], run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        let item = Item { id: id.into(), label: label.into(), icon: None, chat: None, hint: None, shortcut: None, heading: None, run: Rc::new(run) };
        Self { item, rank: Rank { group, keywords: words.iter().map(|w| (*w).to_owned()).collect(), when_empty: false, tier: 0, recency: 0 } }
    }
    fn icon(mut self, i: &'static Icon) -> Self {
        self.item.icon = Some(i);
        self
    }
    fn hint(mut self, s: impl Into<String>) -> Self {
        self.item.hint = Some(s.into()).filter(|s: &String| !s.is_empty());
        self
    }
    fn shortcut(mut self, s: &'static str) -> Self {
        self.item.shortcut = Some(s);
        self
    }
    fn always(mut self) -> Self {
        self.rank.when_empty = true;
        self
    }
}

fn entries(app: &App, now: i64, system_dark: bool) -> Vec<Entry> {
    let current = match &app.page {
        Page::Session { id, .. } => app.data.session(id),
        _ => None,
    };
    let mut all = current.map(|s| this_chat(s, now)).unwrap_or_default();

    let join = |parts: [Option<&str>; 3]| parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
    // Open chats show with nothing typed; archived and done ones only when searched for.
    for s in app.data.sessions.iter().filter(|s| chats::in_mode(Mode::Code, s)) {
        let project = app.data.project(&s.project_id).map(|p| p.name.as_str());
        let daemon = app.data.daemon_label(&s.id);
        let (tier, state) = match () {
            _ if chats::is_finished(s) => (2, Some("Done")),
            _ if chats::is_done(s) => (1, Some("Archived")),
            _ => (0, None),
        };
        let words = [project.unwrap_or(""), s.branch.as_deref().unwrap_or(""), daemon.unwrap_or("")];
        let (to, id) = (s.project_id.clone(), s.id.clone());
        let mut e = Entry::new(format!("session:{}", s.id), Group::Chats, s.title(), &words, move |app, tx| app.open_session(&to, &id, tx))
            .hint(join([project, daemon, state]));
        e.item.chat = Some(s.clone());
        e.rank.when_empty = tier == 0 && current.is_none_or(|c| c.id != s.id);
        e.rank.tier = tier;
        e.rank.recency = [&s.activity.last_activity_at, &s.created_at].into_iter().find_map(|t| chats::time_ms(t)).unwrap_or(0);
        all.push(e);
    }

    for p in &app.data.projects {
        let daemon = app.data.daemon_label(&p.id);
        let id = p.id.clone();
        let words = [p.path.as_str(), "project", daemon.unwrap_or("")];
        all.push(
            Entry::new(format!("project:{}", p.id), Group::Projects, &p.name, &words, move |app, tx| app.open_project(&id, tx))
                .icon(&icons::FOLDER_OPEN)
                .hint(join([daemon, p.folder_missing.then_some("Folder missing"), None])),
        );
    }
    all.extend(app_actions(app, current, system_dark));
    all
}

/// What the chat's right-click menu offers, and its branch.
fn this_chat(s: &SessionView, now: i64) -> Vec<Entry> {
    let entry = |id: &str, label: &str, words: &[&str], icon, act: fn(&mut App, &str, &mut Tx)| {
        let chat = s.id.clone();
        Entry::new(id, Group::Chat, label, words, move |app, tx| act(app, &chat, tx)).icon(icon)
    };
    let ends = s.ends_at.as_deref().filter(|e| !e.is_empty() && !s.is_terminated);
    let mut all = vec![];
    if let Some(at) = ends {
        let undo = entry("chat:undo-done", "Undo done", &["reopen", "keep"], &icons::UNDO_2, |app, id, tx| actions::set_done(app, id, false, tx));
        all.push(undo.always().hint(format!("Ends {}", chats::ends_label(at, now))));
    } else if !s.is_terminated {
        let done = |app: &mut App, id: &str, tx: &mut Tx| actions::set_done(app, id, true, tx);
        all.push(entry("chat:done", "Mark chat as done", &["end", "finish", "complete"], &icons::CIRCLE_CHECK, done).always().hint("Ends in 12 h"));
        all.push(if chats::is_set(&s.done_at) {
            entry("chat:unarchive", "Unarchive chat", &["reopen", "restore"], &icons::ARCHIVE_RESTORE, |app, id, tx| actions::set_archived(app, id, false, tx)).always()
        } else {
            entry("chat:archive", "Archive chat…", &["hide", "keep"], &icons::ARCHIVE, |app, id, tx| actions::set_archived(app, id, true, tx)).always()
        });
    }
    all.push(entry("chat:window", "Open chat in new window", &[], &icons::APP_WINDOW, platform::open_chat_window).always());
    if !s.is_terminated {
        let follow_up = |app: &mut App, id: &str, tx: &mut Tx| schedules::open_dialog(app, Target::Chat(id.to_owned()), tx);
        all.push(entry("chat:schedule", "Schedule a follow-up…", &["later", "remind", "cron", "timer"], &icons::CALENDAR_PLUS, follow_up));
    }
    if let Some(branch) = s.branch.clone().filter(|b| !b.is_empty()) {
        let copied = branch.clone();
        let copy = Entry::new("chat:branch", Group::Chat, "Copy branch name", &[&branch], move |_, tx| tx.copy(copied.clone()));
        all.push(copy.icon(&icons::COPY).hint(branch));
    }
    if ends.is_some() {
        all.push(entry("chat:end", "End chat now…", &["stop", "terminate", "kill", "remove worktree"], &icons::CIRCLE_STOP, actions::end_now));
    }
    all
}

fn app_actions(app: &App, current: Option<&SessionView>, system_dark: bool) -> Vec<Entry> {
    let entry = |id: &str, label: &str, words: &[&str], icon, run: fn(&mut App, &mut Tx)| Entry::new(id, Group::Actions, label, words, run).icon(icon);
    let project = current.map(|s| s.project_id.clone());
    let schedule = move |app: &mut App, tx: &mut Tx| schedules::open_dialog(app, Target::New { project: project.clone() }, tx);
    let theme = |mode: &'static str, label: &str, icon| {
        let words: &[&str] = if mode == "system" { &["appearance", "mode", "auto"] } else { &["appearance", "mode"] };
        let set = move |app: &mut App, _: &mut Tx| {
            app.prefs.set("orc.theme", mode);
            app.theme = Rc::new(settings::saved_theme(&app.prefs, system_dark));
        };
        Entry::new(format!("act:theme-{mode}"), Group::Actions, label, words, set).icon(icon)
    };
    let sidebar = if app.sidebar_open { "Hide sidebar" } else { "Show sidebar" };
    vec![
        entry("act:board", "Open board", &["ideas", "kanban", "notes"], &icons::SQUARE_KANBAN, App::open_board),
        entry("act:schedules", "Open schedules", &["cron", "timer", "recurring", "automation"], &icons::CALENDAR_CLOCK, App::open_schedules),
        Entry::new("act:new-schedule", Group::Actions, "New schedule…", &["cron", "timer", "recurring", "automation", "later"], schedule).icon(&icons::CALENDAR_PLUS),
        entry("act:add-project", "Add project…", &["folder", "open", "repository"], &icons::FOLDER_PLUS, projects::open_add),
        entry("act:settings", "Open settings", &["preferences"], &icons::SETTINGS, |app, tx| settings::open(app, settings::Section::General, tx)).shortcut("Ctrl+,"),
        entry("act:sidebar", sidebar, &["toggle", "panel"], &icons::PANEL_LEFT, |app, _| super::toggle(app)).shortcut("Ctrl+B"),
        theme("light", "Use light theme", &icons::SUN),
        theme("dark", "Use dark theme", &icons::MOON),
        theme("system", "Use system theme", &icons::MONITOR),
    ]
}


