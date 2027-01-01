//! The app's one state, shared by every window, and what every feature leans on:
//! background calls, the daemons' lists, live changes and navigation.
#![allow(dead_code, reason = "the features' common ground")]

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{AppHandle, Cx, KeyEvent, PointerPress, Tx};

use crate::peek;
use crate::api::Api;
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui::Ui;
use crate::wire::{ChangeEvent, Conversation, DaemonInfo, DaemonState, ProjectSummary, SessionView, daemon_of};
use crate::{board, bots, chat, composer, inspector, platform, projects, schedules, settings, sidebar};

/// The main window's name in `Ui::window`; a chat's own window is named `chat:<qualified id>`.
pub const MAIN_WINDOW: &str = "main";

/// What a feature hears about. Each feature folder exports one as `FEATURE`.
#[derive(Clone, Copy)]
pub struct Feature {
    /// A daemon came up, restarted or reconnected.
    pub daemon_ready: fn(&mut App, &str, &mut Tx),
    /// A live change from a daemon; its ids are qualified.
    pub event: fn(&mut App, &ChangeEvent, &mut Tx),
    /// The project or chat lists changed.
    pub lists: fn(&mut App, &mut Tx),
    /// Another page is on screen.
    pub navigated: fn(&mut App, &mut Tx),
    /// A chat's conversation was read again (`data.conversation(id)`).
    pub conversation: fn(&mut App, &str, &mut Tx),
    /// A window gained (true) or lost focus.
    pub focus: fn(&mut App, bool, &mut Tx),
    /// A key nothing focused wanted, in any window. True when taken.
    pub key: fn(&mut App, &KeyEvent, &mut Tx) -> bool,
    /// Dialogs and menus that can open over any page: push them on `ui.layer`.
    pub overlays: fn(&App, &mut Cx<App>, &mut Ui),
}

impl Feature {
    pub const NONE: Self = Self {
        daemon_ready: |_, _, _| {},
        event: |_, _, _| {},
        lists: |_, _| {},
        navigated: |_, _| {},
        conversation: |_, _, _| {},
        focus: |_, _, _| {},
        key: |_, _, _| false,
        overlays: |_, _, _| {},
    };
}

pub const FEATURES: [Feature; 10] = [
    platform::FEATURE,
    settings::FEATURE,
    sidebar::FEATURE,
    projects::FEATURE,
    chat::FEATURE,
    composer::FEATURE,
    inspector::FEATURE,
    board::FEATURE,
    schedules::FEATURE,
    bots::FEATURE,
];

/// What the app is for right now; each mode lists only its own chats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// Projects and their coding chats.
    #[default]
    Code,
    /// Plain chats, with no project.
    Chat,
    /// Named bots with a lasting chat each.
    Bots,
}

impl Mode {
    pub fn id(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Chat => "chat",
            Self::Bots => "bots",
        }
    }
}

/// The main window's page. `since`: the list version when it opened, so an older list does not count as the project having gone.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Page {
    /// The mode's start page: Home, a new plain chat, or the shown bot.
    #[default]
    Home,
    Board,
    Schedules,
    Project { id: String, since: u64 },
    /// A coding chat.
    Session { project: String, id: String, since: u64 },
    /// A plain chat.
    Plain { id: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub error: bool,
    pub message: String,
    /// A concrete next step.
    pub fix: Option<String>,
    /// What it is about, such as the folder that was picked.
    pub subject: Option<String>,
}

/// One daemon's project list.
#[derive(Clone, Default)]
pub struct DaemonProjects {
    pub projects: Vec<ProjectSummary>,
    /// Until the first list since the daemon became ready has loaded.
    pub loading: bool,
    pub error: Option<String>,
    pub loaded_at: u64,
}

/// A chat's conversation as last read.
#[derive(Clone, Default)]
pub struct Loaded {
    pub conversation: Option<Rc<Conversation>>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Data {
    /// Every connected daemon, this computer's first; None until known.
    pub daemons: Option<Vec<DaemonInfo>>,
    pub by_daemon: HashMap<String, DaemonProjects>,
    chats: HashMap<String, Vec<SessionView>>,
    /// Every daemon's projects, in the daemons' order.
    pub projects: Vec<ProjectSummary>,
    /// Every daemon's chats, in the daemons' order, the latest message first.
    pub sessions: Vec<SessionView>,
    /// Bumped each time a project list loads.
    pub version: u64,
    conversations: HashMap<String, Loaded>,
}

impl Data {
    pub fn session(&self, id: &str) -> Option<&SessionView> {
        self.sessions.iter().find(|s| s.id == id)
    }

    pub fn project(&self, id: &str) -> Option<&ProjectSummary> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub fn conversation(&self, id: &str) -> Loaded {
        self.conversations.get(id).cloned().unwrap_or_default()
    }

    pub fn daemons(&self) -> &[DaemonInfo] {
        self.daemons.as_deref().unwrap_or_default()
    }

    pub fn daemon(&self, id: &str) -> Option<&DaemonInfo> {
        self.daemons().iter().find(|d| d.id == id)
    }

    /// The state of the daemon a qualified id belongs to.
    pub fn daemon_state(&self, qualified: &str) -> DaemonState {
        self.daemon(daemon_of(qualified)).map(|d| d.state.clone()).unwrap_or_default()
    }

    /// The daemon's name, to tell projects apart when there are several.
    pub fn daemon_label(&self, qualified: &str) -> Option<&str> {
        if self.daemons().len() < 2 { None } else { self.daemon(daemon_of(qualified)).map(|d| d.label.as_str()) }
    }

    /// Until every ready daemon's first project list has loaded.
    pub fn loading(&self) -> bool {
        self.daemons.is_none() || self.daemons().iter().any(|d| d.state.is_ready() && self.by_daemon.get(&d.id).is_none_or(|l| l.loading))
    }

    /// Loaded, and no daemon is still starting.
    pub fn settled(&self) -> bool {
        !self.loading() && self.daemons().iter().all(|d| d.state != DaemonState::Starting)
    }

    fn order(&mut self) {
        let ids: Vec<&str> = self.daemons.iter().flatten().map(|d| d.id.as_str()).collect();
        self.projects = ids.iter().filter_map(|id| self.by_daemon.get(*id)).flat_map(|l| l.projects.clone()).collect();
        self.sessions = ids.iter().filter_map(|id| self.chats.get(*id)).flatten().cloned().collect();
    }
}

type Job = Box<dyn FnOnce(&mut App)>;

#[derive(Default)]
struct Loader {
    running: bool,
    waiting: bool,
    pending: Option<Job>,
    last: Option<Instant>,
}

/// The one menu, popover or list that is open.
#[derive(Clone, PartialEq)]
pub struct OpenMenu {
    pub key: String,
    /// Where a context menu was asked for.
    pub at: Option<PointerPress>,
}

pub struct App {
    pub handle: AppHandle<App>,
    pub api: Api,
    pub prefs: Prefs,
    pub theme: Rc<Theme>,
    pub data: Data,
    pub mode: Mode,
    pub page: Page,
    pub notice: Option<Notice>,
    pub sidebar_open: bool,
    /// Whether a window of the app has focus.
    pub focused: bool,
    #[cfg(debug_assertions)]
    opened_for_test: bool,
    /// Whether the main window last drew a dialog.
    pub dialog_open: Cell<bool>,
    menu: Option<OpenMenu>,
    loaders: HashMap<String, Loader>,

    pub chat: chat::State,
    pub composer: composer::State,
    pub inspector: inspector::State,
    pub sidebar: sidebar::State,
    pub peek: peek::State,
    pub projects: projects::State,
    pub board: board::State,
    pub schedules: schedules::State,
    pub bots: bots::State,
    pub settings: settings::State,
    pub platform: platform::State,
}

impl App {
    pub fn new(handle: AppHandle<App>, prefs: Prefs) -> Self {
        let mode = match prefs.get::<String>("orc.app-mode").as_deref() {
            Some("chat") => Mode::Chat,
            Some("bots") => Mode::Bots,
            _ => Mode::Code,
        };
        handle.set_color_scheme(settings::themes::choice(&prefs).0.scheme());
        let theme = settings::saved_theme(&prefs, true);
        Self {
            handle,
            api: Api::new(),
            theme: Rc::new(theme),
            data: Data::default(),
            mode,
            page: Page::Home,
            notice: None,
            sidebar_open: prefs.get("orc.sidebar-open").unwrap_or(true),
            focused: true,
            #[cfg(debug_assertions)]
            opened_for_test: false,
            dialog_open: Cell::new(false),
            menu: None,
            loaders: HashMap::new(),
            chat: chat::State::new(&prefs),
            composer: composer::State::new(&prefs),
            inspector: inspector::State::new(&prefs),
            sidebar: sidebar::State::new(&prefs),
            peek: peek::State::default(),
            projects: projects::State::new(&prefs),
            board: board::State::new(&prefs),
            schedules: schedules::State::new(&prefs),
            bots: bots::State::new(&prefs),
            settings: settings::State::new(&prefs),
            platform: platform::State::new(&prefs),
            prefs,
        }
    }

    // ── Background work ──

    /// Runs `work` off the UI thread, then `done` with its result.
    pub fn spawn<T: Send + 'static>(&self, work: impl FnOnce(&Api) -> T + Send + 'static, done: impl FnOnce(&mut App, T, &mut Tx) + Send + 'static) {
        let (api, handle) = (self.api.clone(), self.handle.clone());
        std::thread::spawn(move || {
            let out = work(&api);
            handle.update(move |app, tx| done(app, out, tx));
        });
    }

    /// Runs `f` on the UI thread after `ms`.
    pub fn after(&self, ms: u64, f: impl FnOnce(&mut App, &mut Tx) + Send + 'static) {
        let handle = self.handle.clone();
        rune::task::spawn_after("orc timer", Duration::from_millis(ms), move || handle.update(f)).ok();
    }

    /// `spawn` for what a burst of changes asks for over and over: per `key`, one load runs, the newest waits
    /// behind it, and `gap_ms` passes between starts.
    pub fn load<T: Send + 'static>(
        &mut self,
        key: impl Into<String>,
        gap_ms: u64,
        work: impl FnOnce(&Api) -> T + Send + 'static,
        done: impl FnOnce(&mut App, T, &mut Tx) + Send + 'static,
    ) {
        let key = key.into();
        let own = key.clone();
        let job: Job = Box::new(move |app| {
            app.spawn(work, move |app, out, tx| {
                if let Some(l) = app.loaders.get_mut(&own) {
                    l.running = false;
                }
                done(app, out, tx);
                app.start_loader(&own, gap_ms);
            });
        });
        self.loaders.entry(key.clone()).or_default().pending = Some(job);
        self.start_loader(&key, gap_ms);
    }

    fn start_loader(&mut self, key: &str, gap_ms: u64) {
        let Some(l) = self.loaders.get_mut(key) else { return };
        if l.running || l.waiting || l.pending.is_none() {
            return;
        }
        let wait = l.last.map_or(Duration::ZERO, |at| Duration::from_millis(gap_ms).saturating_sub(at.elapsed()));
        if wait.is_zero() {
            l.running = true;
            l.last = Some(Instant::now());
            if let Some(job) = l.pending.take() {
                job(self);
            }
            return;
        }
        l.waiting = true;
        let key = key.to_owned();
        self.after(wait.as_millis() as u64 + 1, move |app, _| {
            if let Some(l) = app.loaders.get_mut(&key) {
                l.waiting = false;
            }
            app.start_loader(&key, gap_ms);
        });
    }

    // ── Daemons and their lists ──

    /// The platform layer's report of every daemon, whenever one is added, removed or changes state.
    pub fn set_daemons(&mut self, daemons: Vec<DaemonInfo>, tx: &mut Tx) {
        let key = |list: &[DaemonInfo], id: &str| list.iter().find(|d| d.id == id).and_then(|d| d.state.ready_key());
        let before = self.data.daemons.replace(daemons).unwrap_or_default();
        let now = self.data.daemons().to_vec();
        let started: Vec<String> = now.iter().filter(|d| d.state.is_ready() && key(&before, &d.id) != key(&now, &d.id)).map(|d| d.id.clone()).collect();
        // A daemon that stopped or restarted drops its lists rather than showing them as current.
        let current = |id: &String| key(&now, id).is_some() && !started.contains(id);
        self.data.by_daemon.retain(|id, _| current(id));
        self.data.chats.retain(|id, _| current(id));
        for id in &started {
            self.data.by_daemon.insert(id.clone(), DaemonProjects { loading: true, ..Default::default() });
        }
        self.data.order();
        for id in &started {
            self.refresh_projects(id);
            self.refresh_sessions(id);
            for chat in self.shown_chats() {
                if daemon_of(&chat) == id {
                    self.refresh_conversation(&chat);
                }
            }
            for f in FEATURES {
                (f.daemon_ready)(self, id, tx);
            }
        }
        self.lists_changed(tx);
    }

    /// The platform layer's report of a live change.
    pub fn change(&mut self, event: &ChangeEvent, tx: &mut Tx) {
        if event.kind.starts_with("project_") {
            self.refresh_projects(&event.daemon_id);
        }
        if event.kind.starts_with("project_") || event.kind.starts_with("session_") {
            self.refresh_sessions(&event.daemon_id);
        }
        if let Some(id) = &event.session_id
            && self.shown_chats().contains(id)
        {
            self.refresh_conversation(id);
        }
        for f in FEATURES {
            (f.event)(self, event, tx);
        }
    }

    fn ready_key(&self, daemon: &str) -> Option<String> {
        self.data.daemon(daemon)?.state.ready_key()
    }

    pub fn refresh_projects(&mut self, daemon: &str) {
        let Some(asked) = self.ready_key(daemon) else { return };
        let (id, own) = (daemon.to_owned(), daemon.to_owned());
        self.load(
            format!("projects:{daemon}"),
            0,
            move |api| api.projects(&id),
            move |app, res, tx| {
                // Stopped or restarted meanwhile: that answer is stale.
                if app.ready_key(&own).as_ref() != Some(&asked) {
                    return;
                }
                app.data.version += 1;
                let loaded_at = app.data.version;
                let list = app.data.by_daemon.entry(own).or_default();
                list.loading = false;
                match res {
                    Ok(projects) => *list = DaemonProjects { projects, loaded_at, ..Default::default() },
                    Err(e) => list.error = Some(e.message),
                }
                app.data.order();
                app.lists_changed(tx);
            },
        );
    }

    pub fn refresh_sessions(&mut self, daemon: &str) {
        let Some(asked) = self.ready_key(daemon) else { return };
        let (id, own) = (daemon.to_owned(), daemon.to_owned());
        self.load(
            format!("sessions:{daemon}"),
            250,
            move |api| api.sessions(&id),
            move |app, res, tx| {
                let Ok(sessions) = res else { return };
                if app.ready_key(&own).as_ref() != Some(&asked) || app.data.chats.get(&own) == Some(&sessions) {
                    return;
                }
                app.data.chats.insert(own, sessions);
                app.data.order();
                app.lists_changed(tx);
            },
        );
    }

    fn lists_changed(&mut self, tx: &mut Tx) {
        #[cfg(debug_assertions)]
        if !self.opened_for_test && self.data.settled() && self.data.chats.len() == self.data.by_daemon.len() && !self.data.chats.is_empty() {
            self.opened_for_test = true;
            open_for_test(self, tx);
        }
        self.leave_gone_page(tx);
        for f in FEATURES {
            (f.lists)(self, tx);
        }
    }

    // ── Conversations ──

    /// Every chat whose conversation is on screen in some window.
    pub fn shown_chats(&self) -> Vec<String> {
        let mut all = platform::chat_windows(self);
        match &self.page {
            Page::Session { id, .. } | Page::Plain { id } => all.push(id.clone()),
            Page::Home if self.mode == Mode::Bots => all.extend(bots::shown_chats(self)),
            _ => {}
        }
        all
    }

    /// Reads a chat's conversation again (`data.conversation(id)`). It stays current while `shown_chats` has it.
    pub fn refresh_conversation(&mut self, id: &str) {
        let (ask, own) = (id.to_owned(), id.to_owned());
        self.load(
            format!("conversation:{id}"),
            100,
            move |api| api.conversation(&ask),
            move |app, res, tx| {
                let entry = app.data.conversations.entry(own.clone()).or_default();
                match res {
                    Ok(c) => *entry = Loaded { conversation: Some(Rc::new(c)), error: None },
                    Err(e) => entry.error = Some(e.message),
                }
                for f in FEATURES {
                    (f.conversation)(app, &own, tx);
                }
            },
        );
    }

    // ── Navigation (App.tsx) ──

    fn go(&mut self, page: Page, tx: &mut Tx) {
        self.notice = None;
        self.menu = None;
        self.page = page;
        for id in self.shown_chats() {
            self.refresh_conversation(&id);
        }
        // Keep what is on screen and a few more, for going back and forth.
        if self.data.conversations.len() > 24 {
            let shown = self.shown_chats();
            self.data.conversations.retain(|id, _| shown.contains(id));
        }
        for f in FEATURES {
            (f.navigated)(self, tx);
        }
    }

    fn enter_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.prefs.set("orc.app-mode", mode.id());
    }

    /// The sidebar's switch: the new mode starts at its home.
    pub fn set_mode(&mut self, mode: Mode, tx: &mut Tx) {
        if self.mode != mode {
            self.enter_mode(mode);
            self.go(Page::Home, tx);
        }
    }

    /// The mode's start page; in chat and bots mode it is also where a new one is made.
    pub fn go_home(&mut self, tx: &mut Tx) {
        if self.mode == Mode::Bots {
            bots::select(self, None, tx);
        }
        self.go(Page::Home, tx);
    }

    pub fn open_project(&mut self, id: &str, tx: &mut Tx) {
        self.enter_mode(Mode::Code);
        self.go(Page::Project { id: id.to_owned(), since: self.data.version }, tx);
    }

    pub fn open_board(&mut self, tx: &mut Tx) {
        self.enter_mode(Mode::Code);
        self.go(Page::Board, tx);
    }

    /// Code and chat mode each list their own schedules.
    pub fn open_schedules(&mut self, tx: &mut Tx) {
        if self.mode == Mode::Bots {
            self.enter_mode(Mode::Code);
        }
        self.go(Page::Schedules, tx);
    }

    /// Shows a chat in the main window. One without a project is a plain chat, or a bot's.
    pub fn open_session(&mut self, project: &str, id: &str, tx: &mut Tx) {
        if bots::is_bot_session(project, id) {
            self.enter_mode(Mode::Bots);
            bots::select(self, Some(id), tx);
            self.go(Page::Home, tx);
        } else if project.is_empty() {
            self.enter_mode(Mode::Chat);
            self.go(Page::Plain { id: id.to_owned() }, tx);
        } else {
            self.enter_mode(Mode::Code);
            self.go(Page::Session { project: project.to_owned(), id: id.to_owned(), since: self.data.version }, tx);
        }
    }

    /// The chat or plain chat on the main window's page.
    pub fn page_chat(&self) -> Option<&str> {
        match &self.page {
            Page::Session { id, .. } | Page::Plain { id } => Some(id),
            _ => None,
        }
    }

    /// The project the main window's page is about.
    pub fn page_project(&self) -> Option<&str> {
        match &self.page {
            Page::Project { id, .. } => Some(id),
            Page::Session { project, .. } => Some(project),
            _ => None,
        }
    }

    /// A chat was marked done, archived or ended: its page gives way to its project's.
    pub fn chat_closed(&mut self, id: &str, tx: &mut Tx) {
        match self.page.clone() {
            Page::Session { project, id: shown, .. } if shown == id => self.go(Page::Project { id: project, since: self.data.version }, tx),
            Page::Plain { id: shown } if shown == id => self.go(Page::Home, tx),
            _ => {}
        }
    }

    /// Leaves a page once a list loaded after it opened no longer has its project, or its daemon is gone.
    /// A daemon that is down keeps the page.
    fn leave_gone_page(&mut self, tx: &mut Tx) {
        if self.data.daemons.is_none() {
            return;
        }
        let gone = match &self.page {
            Page::Project { id, since } | Page::Session { project: id, since, .. } => {
                let daemon = daemon_of(id);
                self.data.daemon(daemon).is_none()
                    || (self.data.project(id).is_none()
                        && self.data.by_daemon.get(daemon).is_some_and(|l| !l.loading && l.error.is_none() && l.loaded_at > *since))
            }
            // A new plain chat not listed yet keeps its page; `chat_closed` handles one that ends.
            Page::Plain { id } => self.data.daemon(daemon_of(id)).is_none(),
            _ => false,
        };
        if gone {
            self.go(Page::Home, tx);
        }
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar_open = !self.sidebar_open;
        self.prefs.set("orc.sidebar-open", self.sidebar_open);
    }

    // ── The one open menu ──

    pub fn is_open(&self, key: &str) -> bool {
        self.menu.as_ref().is_some_and(|m| m.key == key)
    }

    pub fn menu(&self) -> Option<&OpenMenu> {
        self.menu.as_ref()
    }

    pub fn toggle_menu(&mut self, key: &str) {
        self.menu = if self.is_open(key) { None } else { Some(OpenMenu { key: key.to_owned(), at: None }) };
    }

    /// Opens a context menu where it was asked for.
    pub fn open_menu_at(&mut self, key: &str, at: PointerPress) {
        self.menu = Some(OpenMenu { key: key.to_owned(), at: Some(at) });
    }

    pub fn close_menu(&mut self) {
        self.menu = None;
    }
}

/// Debug builds: `ORC_RUNE_OPEN` names the page to start on, for screenshots and scripts:
/// `board`, `schedules`, `mode:chat`, `mode:bots`, `project:<qualified id>` or `chat:<qualified id>`.
#[cfg(debug_assertions)]
pub fn open_for_test(app: &mut App, tx: &mut Tx) {
    let Ok(what) = std::env::var("ORC_RUNE_OPEN") else { return };
    match what.split_once(':') {
        Some(("mode", "chat")) => app.set_mode(Mode::Chat, tx),
        Some(("mode", "bots")) => app.set_mode(Mode::Bots, tx),
        Some(("project", id)) => app.open_project(id, tx),
        Some(("chat", id)) => {
            let project = app.data.session(id).map(|s| s.project_id.clone()).unwrap_or_default();
            app.open_session(&project, id, tx);
        }
        _ if what == "board" => app.open_board(tx),
        _ if what == "schedules" => app.open_schedules(tx),
        _ => {}
    }
}
