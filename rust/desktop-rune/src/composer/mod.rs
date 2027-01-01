//! Writing to an agent: the message box, what a chat runs with, and starting one.

mod attachments;
mod calls;
mod choices;
mod dialog;
mod editor;
mod marks;
mod message;
mod meter;
mod new_chat;
mod pickers;
mod plain;
mod slash;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rune::{Cx, Pixels, TextEdit, Tx};

use crate::app::{App, Feature, MAIN_WINDOW, Mode, Page};
use crate::prefs::Prefs;
use crate::ui::Ui;
use crate::wire::{ChangeEvent, ImageContent, ModelsResponse, SkillsResponse, TurnSettings, daemon_of};
use crate::bots;

#[allow(unused_imports, reason = "for Settings, the board, bots, schedules and the transcript")]
pub use self::{
    choices::{DEFAULT_HARNESS, HARNESSES, effort_label, harness_name, model_row_label, plain_chat_name, resolves_to},
    dialog::{NewChat, open_new_chat},
    marks::agent_mark,
    message::{Message, Over, message_box},
    new_chat::{new_chat, plain_choice, start_chat},
    pickers::{effort_picker, plain_model_picker},
    plain::{plain_daemon, plain_home, set_plain_daemon},
};

/// Where a list of models comes from, or a list of slash commands.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Source {
    Chat(String),
    /// What an agent last offered on a computer: for chats not started yet.
    Agent { daemon: String, agent: String },
    /// The commands of an agent in a project.
    Project { project: String, agent: String },
}

#[derive(Default)]
struct Catalog {
    /// The last one loaded; a failed reload keeps it.
    data: Option<Rc<ModelsResponse>>,
    /// The first read answered, or failed, or has taken too long to wait for.
    settled: bool,
}

/// One message box's unsent message. Boxes are named by window and chat, so each keeps its own.
#[derive(Default)]
struct Draft {
    edit: TextEdit,
    images: Vec<attachments::Image>,
    files: Vec<attachments::File>,
    /// How many are still being read: wait before sending.
    reading: usize,
    dragging: bool,
    attach_error: Option<String>,
    sending: bool,
    stopping: bool,
    error: Option<String>,
    slash: slash::Menu,
    /// For a chat not started yet.
    harness: String,
    picked: TurnSettings,
    /// Asked to start before the agent's modes were known: it starts once they are.
    queued: Option<new_chat::Start>,
}

impl Draft {
    fn no_attachments(&self) -> bool {
        self.images.is_empty() && self.files.is_empty()
    }

    fn is_empty(&self) -> bool {
        self.edit.text.trim().is_empty() && self.no_attachments()
    }

    /// Something to send, and nothing in the way of it.
    fn can_send(&self) -> bool {
        !self.is_empty() && !self.sending && self.reading == 0 && self.queued.is_none()
    }

    fn images(&self) -> Vec<Arc<ImageContent>> {
        self.images.iter().map(|i| i.content.clone()).collect()
    }

    fn to_upload(&self) -> Vec<(String, std::path::PathBuf)> {
        self.files.iter().map(|f| (f.name.clone(), f.path.clone())).collect()
    }

    /// The message went out: what was typed since `sent` stays.
    fn sent(&mut self, sent: &str) {
        let rest = unsent_text(&self.edit.text, sent).to_owned();
        self.edit.clear();
        if !rest.is_empty() {
            self.edit.replace_text(rest);
        }
        self.images.clear();
        self.files.clear();
        self.attach_error = None;
    }
}

fn unsent_text<'a>(field: &'a str, sent: &str) -> &'a str {
    field.strip_prefix(sent).map_or(field, str::trim_start)
}

/// What a chat is known to run with.
#[derive(Default)]
struct ChatSettings {
    /// The controller and settings its catalog was loaded for.
    seen: Option<(String, TurnSettings)>,
    /// A pick, shown until the daemon reports settings again or refuses it.
    pending: Option<TurnSettings>,
}

/// An image shown at full size over its window.
#[derive(Clone)]
struct Viewer {
    window: String,
    name: String,
    pixels: Pixels,
}

#[derive(Default)]
pub struct State {
    /// By window: the message box last measured there, and whether it takes its pane's whole width.
    flush: HashMap<String, (String, bool)>,
    drafts: HashMap<String, Draft>,
    /// What a box without a draft shows.
    blank: TextEdit,
    catalogs: HashMap<Source, Catalog>,
    skills: HashMap<Source, SkillsResponse>,
    chats: HashMap<String, ChatSettings>,
    /// Counts attachments and messages.
    next_id: u64,
    /// The effort level under the thumb while it is dragged, and in which picker.
    effort_drag: Option<(String, usize)>,
    /// The box whose context meter is pointed at.
    meter: Option<String>,
    viewer: Option<Viewer>,
    dialog: dialog::Dialog,
}

impl State {
    pub fn new(_prefs: &Prefs) -> Self {
        Self::default()
    }

    fn draft(&mut self, key: &str) -> &mut Draft {
        self.drafts.entry(key.to_owned()).or_default()
    }
}

pub const FEATURE: Feature = Feature { daemon_ready, event, navigated, conversation, key: dialog::on_key, overlays, ..Feature::NONE };

fn daemon_ready(app: &mut App, daemon: &str, tx: &mut Tx) {
    for (agent, ..) in HARNESSES {
        load_models(app, &Source::Agent { daemon: daemon.to_owned(), agent: agent.to_owned() });
    }
    if app.page == Page::Home && app.mode == Mode::Chat {
        focus_box(plain::KEY, tx);
    }
}

/// A chat that starts or changes may have told the daemon what its agent offers.
fn event(app: &mut App, e: &ChangeEvent, _: &mut Tx) {
    let Some(session) = e.session_id.as_ref().filter(|_| e.kind.starts_with("session_")) else { return };
    if let Some(agent) = app.data.session(session).or_else(|| bots::session(app, session)).map(|s| choices::harness_id(&s.harness).to_owned()) {
        load_models(app, &Source::Agent { daemon: e.daemon_id.clone(), agent });
    }
}

fn navigated(app: &mut App, tx: &mut Tx) {
    // Empty boxes that are no longer on screen come back as new.
    let shown: Vec<String> = app.shown_chats();
    app.composer.drafts.retain(|key, d| !d.is_empty() || d.reading > 0 || d.sending || shown.iter().any(|id| key.ends_with(id.as_str())));
    if app.mode == Mode::Chat && app.page == Page::Home {
        focus_box(plain::KEY, tx);
    }
}

/// A chat's conversation was read: its catalog follows its agent starting and its settings changing.
fn conversation(app: &mut App, chat: &str, _: &mut Tx) {
    let Some(c) = app.data.conversation(chat).conversation else { return };
    let now = (c.controller.clone(), c.settings.clone().unwrap_or_default());
    let known = app.composer.chats.entry(chat.to_owned()).or_default();
    if known.seen.as_ref() == Some(&now) {
        return;
    }
    if known.seen.as_ref().is_none_or(|(_, settings)| *settings != now.1) {
        known.pending = None;
    }
    known.seen = Some(now);
    load_models(app, &Source::Chat(chat.to_owned()));
}

fn overlays(app: &App, cx: &mut Cx<App>, ui: &mut Ui) {
    if ui.is_main() {
        dialog::show(app, cx, ui);
    }
    editor::viewer(app, ui);
}

// ── Loading ──

fn load_models(app: &mut App, source: &Source) {
    if !app.composer.catalogs.contains_key(source) {
        app.composer.catalogs.insert(source.clone(), Catalog::default());
        let own = source.clone();
        app.after(choices::MODES_WAIT_MS, move |app, _| settled(app, &own));
    }
    let (ask, own) = (source.clone(), source.clone());
    app.load(
        format!("models:{source:?}"),
        1000,
        move |api| match &ask {
            Source::Chat(id) => api.chat_models(id),
            Source::Agent { daemon, agent } => api.agent_models(daemon, agent),
            Source::Project { project, agent } => api.agent_models(daemon_of(project), agent),
        },
        move |app, res, _| {
            if let Ok(data) = res {
                app.composer.catalogs.entry(own.clone()).or_default().data = Some(Rc::new(data));
            }
            settled(app, &own);
        },
    );
}

fn settled(app: &mut App, source: &Source) {
    let c = app.composer.catalogs.entry(source.clone()).or_default();
    if !c.settled {
        c.settled = true;
        new_chat::start_queued(app);
    }
}

fn load_skills(app: &mut App, source: &Source) {
    let (ask, own) = (source.clone(), source.clone());
    app.load(
        format!("skills:{source:?}"),
        0,
        move |api| match &ask {
            Source::Chat(id) => api.chat_skills(id),
            Source::Project { project, agent } => api.agent_skills(agent, project),
            Source::Agent { .. } => Ok(SkillsResponse::default()),
        },
        move |app, res, _| {
            if let Ok(skills) = res {
                app.composer.skills.insert(own, skills);
            }
        },
    );
}

fn models_of(app: &App, source: &Source) -> Option<Rc<ModelsResponse>> {
    app.composer.catalogs.get(source)?.data.clone()
}

/// What an agent last offered on a computer, and whether the answer is in.
pub fn agent_offers(app: &App, daemon: &str, agent: &str) -> (Option<Rc<ModelsResponse>>, bool) {
    let c = app.composer.catalogs.get(&Source::Agent { daemon: daemon.to_owned(), agent: agent.to_owned() });
    (c.and_then(|c| c.data.clone()), c.is_some_and(|c| c.settled))
}

// ── Boxes ──

fn box_key(window: &str, chat: &str) -> String {
    format!("box:{window}/{chat}")
}

fn focus_box(key: &str, tx: &mut Tx) {
    tx.focus_when_shown_in(editor::text_key(key), "input", false);
}

/// Puts the cursor in a chat's box, in the main window.
pub fn focus(chat: &str, tx: &mut Tx) {
    focus_box(&box_key(MAIN_WINDOW, chat), tx);
}

/// Names a message for the daemon, which takes each name once.
fn client_id(app: &mut App) -> String {
    app.composer.next_id += 1;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("rune-{now:x}-{:x}-{:x}", std::process::id(), app.composer.next_id)
}

// ── What a chat runs with ──

/// What a chat runs with. None or empty: the agent's own default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// `claude-code`, `codex`, …
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub plan: bool,
}

/// Takes the user's pick.
pub type OnChoice = Rc<dyn Fn(&mut App, Choice, &mut Tx)>;

#[cfg(test)]
mod tests {
    use super::unsent_text;

    #[test]
    fn keeps_what_was_typed_while_a_message_was_sent() {
        assert_eq!(unsent_text("hello", "hello"), "");
        assert_eq!(unsent_text("hello\nand more", "hello"), "and more");
        assert_eq!(unsent_text("something else", "hello"), "something else");
    }
}
