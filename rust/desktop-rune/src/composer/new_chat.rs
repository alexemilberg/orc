//! Starting chats: the box on a project's page (`NewChatComposer.tsx`), and what starting does for every new-chat box.

use std::rc::Rc;
use std::time::Duration;

use rune::{Cx, El, Tx, col, row};

use super::calls::Attached;
use super::choices::{MODES_WAIT_MS, Pick, StartingMode, harness_name};
use super::editor::{self, Text};
use super::pickers::{self, Picker};
use super::{Choice, Source, attachments, dialog, models_of, slash};
use crate::app::App;
use crate::board;
use crate::settings::chat_defaults;
use crate::theme::{CAPTION, RADIUS_LG};
use crate::ui::{self, Size, Ui, Variant, label};
use crate::wire::{TurnSettings, daemon_of};

/// The box to start from, and where its chat goes.
#[derive(Clone, PartialEq)]
pub struct Start {
    pub key: String,
    pub to: To,
}

#[derive(Clone, PartialEq)]
pub enum To {
    Project(String),
    /// A plain chat, on this daemon's computer.
    Plain(String),
}

impl To {
    pub fn daemon(&self) -> &str {
        match self {
            Self::Project(id) => daemon_of(id),
            Self::Plain(daemon) => daemon,
        }
    }
}

/// What a box would start its chat with.
pub struct Plan {
    pub harness: String,
    pub source: Source,
    settings: TurnSettings,
    /// While waiting for the agent's modes the pickers show the default they wait to apply.
    shown: TurnSettings,
    /// The agent's modes are not in yet, and there is a default to fit to them.
    waiting: bool,
    skipped: bool,
}

pub fn plan(app: &App, s: &Start) -> Plan {
    let draft = app.composer.drafts.get(&s.key);
    let defaults = chat_defaults(&app.prefs);
    // Until an agent is picked: the project's, else the default one.
    let harness = match (draft.map_or("", |d| &d.harness), &s.to) {
        ("", To::Project(id)) => defaults.first_harness(app.data.project(id).map_or("", |p| &p.default_agent)),
        ("", To::Plain(_)) => defaults.first_plain_harness(),
        (picked, _) => picked,
    }
    .to_owned();
    let picked = draft.map(|d| d.picked.clone()).unwrap_or_default();
    let source = Source::Agent { daemon: s.to.daemon().to_owned(), agent: harness.clone() };
    let offers = models_of(app, &source);
    let picked = defaults.with_agent(&harness, &picked, offers.as_ref().map_or(&[], |m| &m.models));
    if matches!(s.to, To::Plain(_)) {
        return Plan { harness, source, shown: picked.clone(), settings: picked, waiting: false, skipped: false };
    }
    let settled = app.composer.catalogs.get(&source).is_some_and(|c| c.settled);
    let offered = offers.map(|m| m.permission_modes.clone()).unwrap_or_default();
    let waiting = !defaults.is_built_in(&harness) && !settled;
    let settings = defaults.fitted(&picked, &offered);
    let shown = if waiting { defaults.under(&picked) } else { settings.clone() };
    let skipped = !defaults.is_built_in(&harness) && settled && offered.is_empty();
    Plan { harness, source, settings, shown, waiting, skipped }
}

/// Another project or computer has its own models and modes: its chat starts from the defaults.
pub fn picker(app: &App, s: &Start, plan: &Plan, disabled: bool) -> Picker {
    let key = s.key.clone();
    Picker {
        key: s.key.clone(),
        harness: plan.harness.clone(),
        catalog: models_of(app, &plan.source),
        source: plan.source.clone(),
        settings: plan.settings.clone(),
        fixed: false,
        plain: matches!(s.to, To::Plain(_)),
        disabled,
        on: Rc::new(move |app: &mut App, pick: Pick, _: &mut Tx| {
            let d = app.composer.draft(&key);
            if let Pick::Harness(h) = &pick {
                d.harness = h.clone();
            }
            d.picked = pick.apply(&d.picked);
        }),
    }
}

/// Starts the box's chat, or queues it until its agent's modes are known.
pub fn start(app: &mut App, s: &Start) {
    if !app.composer.drafts.get(&s.key).is_some_and(|d| d.can_send()) {
        return;
    }
    let plan = plan(app, s);
    let d = app.composer.draft(&s.key);
    if plan.waiting {
        d.queued = Some(s.clone());
        super::load_models(app, &plan.source);
        return;
    }
    d.sending = true;
    d.error = None;
    let (prompt, images, files) = (d.edit.text.trim().to_owned(), d.images(), d.to_upload());
    let with = Choice::from_settings(&plan.harness, &plan.settings);
    let (to, own) = (s.to.clone(), s.clone());
    app.spawn(
        move |api| {
            let files = api.upload_files(to.daemon(), &files)?;
            let attached = Attached { images, files };
            let res = match &to {
                To::Project(id) => api.start_chat(id, &prompt, &with, &attached),
                To::Plain(daemon) => api.start_plain_chat(daemon, &prompt, &with, &attached),
            };
            res.map(|chat| chat.id).map_err(|e| e.message)
        },
        move |app, res: Result<String, String>, tx| {
            let d = app.composer.draft(&own.key);
            d.sending = false;
            match res {
                Ok(chat) => {
                    app.composer.drafts.remove(&own.key);
                    started(app, &own, &chat, tx);
                }
                Err(e) => d.error = Some(e),
            }
        },
    );
}

fn started(app: &mut App, s: &Start, chat: &str, tx: &mut Tx) {
    app.refresh_sessions(s.to.daemon());
    let project = match &s.to {
        To::Project(id) => id.as_str(),
        To::Plain(_) => "",
    };
    // An idea's chat leaves the board on screen.
    if s.key == dialog::KEY
        && let Some(idea) = dialog::done(app, project)
    {
        board::idea_started(app, &idea, chat, tx);
        return;
    }
    app.open_session(project, chat, tx);
}

/// An agent's modes are in, or were waited for long enough.
pub fn start_queued(app: &mut App) {
    let ready: Vec<Start> = app.composer.drafts.values().filter_map(|d| d.queued.clone()).filter(|s| !plan(app, s).waiting).collect();
    for s in ready {
        app.composer.draft(&s.key).queued = None;
        start(app, &s);
    }
}

/// Starts a coding chat with the defaults and no box: a board idea that has its project already.
/// `done` hears the new chat's id, or why it did not start; opening the chat is up to it.
pub fn start_chat(app: &mut App, project: &str, prompt: &str, done: impl FnOnce(&mut App, Result<String, String>, &mut Tx) + Send + 'static) {
    let (defaults, project, prompt) = (chat_defaults(&app.prefs), project.to_owned(), prompt.trim().to_owned());
    let daemon = daemon_of(&project).to_owned();
    let harness = defaults.first_harness(app.data.project(&project).map_or("", |p| &p.default_agent)).to_owned();
    app.spawn(
        move |api| {
            let offered = if defaults.is_built_in(&harness) {
                Default::default()
            } else {
                // Without what its agent offers in time, the chat starts without the defaults.
                let (tell, hear) = std::sync::mpsc::channel();
                let (api, daemon, agent) = (api.clone(), daemon_of(&project).to_owned(), harness.clone());
                std::thread::spawn(move || drop(tell.send(api.agent_models(&daemon, &agent))));
                hear.recv_timeout(Duration::from_millis(MODES_WAIT_MS)).ok().and_then(Result::ok).unwrap_or_default()
            };
            let run = defaults.with_agent(&harness, &TurnSettings::default(), &offered.models);
            let with = Choice::from_settings(&harness, &defaults.fitted(&run, &offered.permission_modes));
            api.start_chat(&project, &prompt, &with, &Attached::default()).map(|chat| chat.id).map_err(|e| e.message)
        },
        move |app, res, tx| {
            app.refresh_sessions(&daemon);
            done(app, res, tx);
        },
    );
}

/// What a plain chat or a bot on the computer starts with: `harness`, else the default agent, with its defaults.
pub fn plain_choice(app: &App, daemon: &str, harness: Option<&str>) -> Choice {
    let defaults = chat_defaults(&app.prefs);
    let harness = harness.unwrap_or(defaults.first_plain_harness()).to_owned();
    let offers = models_of(app, &Source::Agent { daemon: daemon.to_owned(), agent: harness.clone() });
    Choice::from_settings(&harness, &defaults.with_agent(&harness, &TurnSettings::default(), offers.as_ref().map_or(&[], |m| &m.models)))
}

// ── The box ──

/// The rows a new coding chat's box has, for the card and the dialog to lay out.
pub struct Parts {
    pub text: El,
    pub controls: El,
    pub slash: Option<Source>,
    pub closed: bool,
    pub skip_note: Option<String>,
}

/// `text` sets the field's look; its words and state are set here.
pub fn parts(app: &App, ui: &mut Ui, s: &Start, missing: bool, look: impl FnOnce(Text) -> Text) -> Parts {
    let t = ui.t.clone();
    let plan = plan(app, s);
    let draft = app.composer.drafts.get(&s.key);
    let starting = draft.is_some_and(|d| d.sending);
    let queued = draft.is_some_and(|d| d.queued.is_some());
    let agent = harness_name(&plan.harness);
    let commands = match &s.to {
        To::Project(id) if !missing => Some(Source::Project { project: id.clone(), agent: plan.harness.clone() }),
        _ => None,
    };
    let placeholder = if missing { "The project's folder is missing.".into() } else { format!("What should {agent} do in this project?") };
    let (enter, press) = (s.clone(), s.clone());
    let x = Text { disabled: missing, read_only: starting, slash: commands.clone(), ..Text::new(ui, &s.key, "First message", &placeholder) };
    let text = editor::text(app, ui, look(x), move |app, _| start(app, &enter));

    let p = picker(app, s, &plan, missing || starting);
    let shown = Picker { settings: plan.shown.clone(), disabled: p.disabled || queued || plan.waiting, ..picker(app, s, &plan, false) };
    let left = row()
        .shrink()
        .gap(4.0)
        .center_y()
        .child(attachments::button(ui, &s.key, missing || starting))
        .child(pickers::agent_model(app, ui, &p))
        .children(pickers::effort(app, ui, &p));
    let go = ui::button(if starting || queued { "Starting…" } else { "Start chat" }, Variant::Primary)
        .size(Size::Sm)
        .disabled(missing || !draft.is_some_and(|d| d.can_send()))
        .on_press(move |app: &mut App| start(app, &press))
        .build(&t)
        .key(format!("{}-start", s.key));
    let right = row().gap(4.0).center_y().child(pickers::permission(app, ui, &shown)).children(pickers::plan_pill(ui, &shown)).child(go);
    Parts {
        text,
        controls: row().w_full().gap(8.0).center_y().justify_between().child(left).child(right),
        slash: commands,
        closed: missing || starting,
        skip_note: plan.skipped.then(|| format!("Couldn't check what {agent} offers, so this chat starts without your defaults.")),
    }
}

/// The box that starts a chat in a project, in the flow of a page.
pub fn new_chat(app: &App, cx: &mut Cx<App>, ui: &mut Ui, project: &str) -> El {
    let t = ui.t.clone();
    let s = Start { key: format!("new:{project}"), to: To::Project(project.to_owned()) };
    let missing = app.data.project(project).is_none_or(|p| p.folder_missing);
    let x = parts(app, ui, &s, missing, |x| Text { rows: 2, ..x });
    let body = col()
        .w_full()
        .gap(8.0)
        .padding(8.0)
        .radius(RADIUS_LG)
        .fill(t.card)
        .children(attachments::tiles(app, ui, &s.key))
        .child(row().w_full().px(2.0).child(x.text))
        .child(x.controls.h(28.0))
        .child(row().pl(6.0).child(label("Each chat works on its own branch", CAPTION, t.passive)));
    if let Some(source) = &x.slash {
        slash::show(app, cx, ui, &s.key, source, false);
    }
    col()
        .w_full()
        .gap(8.0)
        .child(editor::frame(app, ui, &s.key, x.closed, body))
        .children(editor::error(app, ui, &s.key))
        .children(x.skip_note.map(|n| editor::note(ui, &n)))
}
