//! Bots mode's start page (`NewBotPage`): a new bot's face, name and job.

use std::rc::Rc;

use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row};
use serde_json::json;

use super::model::{Look, MAX_INSTRUCTIONS, MAX_NAME, MAX_ROLE, SUGGESTIONS, Selected, Status, Suggestion};
use super::{avatar, edit, fields, settle};
use crate::app::App;
use crate::composer::{self, Choice, OnChoice};
use crate::icons;
use crate::theme::{CAPTION, CONTROL, LABEL, RADIUS_LG, weight};
use crate::ui::{self, Ui, Variant};
use crate::wire::{DaemonInfo, daemon_of};
use crate::ui::Scrolls as _;

/// The computer picked last, which the start page of chat mode shares.
const DAEMON_KEY: &str = "orc.chat.daemon";

pub struct State {
    look: Look,
    name: TextEdit,
    role: TextEdit,
    instructions: TextEdit,
    /// None until picked: the defaults.
    run: Option<Choice>,
    creating: bool,
    error: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            look: Look { color: "blue", shape: "circle" },
            name: TextEdit::default(),
            role: TextEdit::default(),
            instructions: TextEdit::default(),
            run: None,
            creating: false,
            error: None,
        }
    }
}

/// The computers a bot can live on.
fn hosts(app: &App) -> Vec<&DaemonInfo> {
    app.data.daemons().iter().filter(|d| app.bots.hosts.contains(&d.id)).collect()
}

/// The computer picked last, while it is up; else the first one that is.
fn daemon<'a>(app: &'a App) -> Option<&'a DaemonInfo> {
    let picked: Option<String> = app.prefs.get(DAEMON_KEY);
    let hosts: Vec<&'a DaemonInfo> = hosts(app);
    hosts.iter().find(|d| Some(&d.id) == picked.as_ref()).or(hosts.first()).copied()
}

fn run(app: &App, daemon: &str) -> Choice {
    app.bots.new.run.clone().unwrap_or_else(|| composer::plain_choice(app, daemon, None))
}

pub fn page(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let s = &app.bots.new;
    let daemon = daemon(app);
    let named = !s.name.text.trim().is_empty();
    let name = fields::input(&t, "new-bot-name", "Name", &s.name, |i| {
        i.max_len(MAX_NAME).placeholder("What to call it").on_edit(|app: &mut App| &mut app.bots.new.name).on_submit(create)
    });
    let role = fields::input(&t, "new-bot-role", "Job", &s.role, |i| {
        i.max_len(MAX_ROLE).placeholder("What it does, in a few words").on_edit(|app: &mut App| &mut app.bots.new.role).on_submit(create)
    });
    let how = fields::area(&t, "new-bot-instructions", "Instructions (optional)", 3, &s.instructions, |a| {
        a.max_len(MAX_INSTRUCTIONS).placeholder("How it should work. You can change this later.").on_edit(|app: &mut App| &mut app.bots.new.instructions)
    });
    let mut form = col()
        .key("new-bot-form")
        .w_full()
        .max_w(360.0)
        .items_center()
        .gap(20.0)
        .child(avatar::lively(&t, s.look, 96.0))
        .child(fields::look_picker(&t, "new-bot", s.look, |app| Some(&mut app.bots.new.look)))
        .child(fields::labelled(&t, "Name", name))
        .child(fields::labelled(&t, "Job", role))
        .child(fields::labelled(&t, "Instructions (optional)", how));
    let id = daemon.map(|d| d.id.as_str()).unwrap_or_default();
    let run = run(app, id);
    let (on_daemon, was) = (id.to_owned(), run.harness.clone());
    // Another agent starts from its own defaults.
    let on: OnChoice = Rc::new(move |app, choice, _| {
        app.bots.new.run = Some(if choice.harness == was { choice } else { composer::plain_choice(app, &on_daemon, Some(&choice.harness)) });
    });
    let model = composer::plain_model_picker(app, ui, "new-bot-model", id, &run, on.clone());
    let effort = composer::effort_picker(app, ui, "new-bot-effort", id, &run, on);
    let mut pickers = row().w_full().gap(4.0).center_y().child(model).child(effort);
    if daemon.is_none() || s.creating {
        pickers = pickers.inert().opacity(0.5);
    }
    form = form.child(
        fields::labelled(&t, "Agent", pickers).role("group").label("Agent").child(ui::label("The agent stays with the bot. You can change the model later.", CAPTION, t.passive).wrap()),
    );
    if hosts(app).len() > 1
        && let Some(now) = daemon
    {
        form = form.child(lives_on(app, ui, now));
    }
    let mut make = ui::button(if s.creating { "Creating…" } else { "Create bot" }, Variant::Primary).disabled(!named || daemon.is_none() || s.creating).on_press(create);
    if !named {
        make = make.help("Give the bot a name first");
    }
    form = form.child(make.build(&t).key("create-bot"));
    let missing = daemon.is_none().then_some("No connected computer can run bots. Update orc there first.");
    if let Some(e) = s.error.as_deref().or(missing) {
        form = form.child(ui::error_text(&t, e));
    }

    // As many equal columns of at least 260pt as fit in 720.
    let mut grid = col().w_full().gap(8.0);
    let mut cards = SUGGESTIONS.iter().map(|s| suggestion(&t, s));
    while let Some(first) = cards.next() {
        grid = grid.child(row().w_full().gap(8.0).child(first).child(cards.next().unwrap_or_else(|| el().w(0.0).grow(1.0))));
    }
    let ideas = col().w_full().max_w(720.0).mt(32.0).gap(8.0).role("region").label("Suggestions").child(ui::label("Suggestions", LABEL, t.muted).px(12.0)).child(grid);
    let body = col()
        .key("new-bot-page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .on_mount(|_: &mut App, tx: &mut Tx| tx.focus_when_shown_in("new-bot-name", "input", false))
        .child(col().w_full().min_h_frac(1.0).items_center().px(24.0).py(32.0).child(ui::space()).child(form).child(ui::space()).child(ideas))
        .bar(&t);
    ui::fill_page(app, ui, "New bot", vec![], body)
}

fn suggestion(t: &crate::theme::Theme, s: &'static Suggestion) -> El {
    row()
        .key(format!("idea-{}", s.name))
        .role("button")
        .label(format!("{}: {}", s.name, s.description))
        .w(0.0)
        .grow(1.0)
        .gap(12.0)
        .padding(12.0)
        .center_y()
        .radius(RADIUS_LG)
        .fill(t.card)
        .hover_fill(t.secondary)
        .focusable(true)
        .on_press(move |app: &mut App| {
            let new = &mut app.bots.new;
            new.look = s.look;
            new.name = edit(s.name);
            new.role = edit(s.role);
            new.instructions = edit(s.instructions);
        })
        .child(avatar::face(t, s.look, 36.0, Status::Idle))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(ui::label(s.name, weight(CONTROL, 500.0), t.text)).child(ui::label(s.description, LABEL, t.muted).wrap()),
        )
}

fn lives_on(app: &App, ui: &mut Ui, now: &DaemonInfo) -> El {
    let t = ui.t.clone();
    let trigger = ui::button(&now.label, Variant::Secondary)
        .size(ui::Size::Sm)
        .trail(ui::glyph(&icons::CHEVRON_DOWN, 14.0, t.text))
        .disabled(app.bots.new.creating)
        .on_press(|app: &mut App| app.toggle_menu("new-bot-daemon"))
        .build(&t)
        .label(format!("Lives on: {}", now.label))
        .key("new-bot-daemon");
    let mut menu = ui::menu(app, "new-bot-daemon", trigger).group_label("Lives on");
    for d in hosts(app) {
        let id = d.id.clone();
        let pick = move |app: &mut App, _: &mut Tx| {
            app.prefs.set(DAEMON_KEY, &id);
            // Another computer has its own models: start from the defaults there.
            if let Some(run) = app.bots.new.run.take() {
                app.bots.new.run = Some(composer::plain_choice(app, &id, Some(&run.harness)));
            }
        };
        menu = menu.item(ui::item(&d.label, pick).radio(d.id == now.id));
    }
    menu.build(&t.kit, &mut ui.layer)
}

fn create(app: &mut App, _: &mut Tx) {
    let Some(daemon) = daemon(app).map(|d| d.id.clone()) else { return };
    let run = run(app, &daemon);
    let s = &mut app.bots.new;
    if s.name.text.trim().is_empty() || s.creating {
        return;
    }
    s.creating = true;
    s.error = None;
    let fields = json!({ "name": s.name.text, "role": s.role.text, "instructions": s.instructions.text, "color": s.look.color, "shape": s.look.shape });
    app.spawn(
        move |api| api.create_bot(&daemon, fields, &run),
        |app, res, tx| {
            app.bots.new.creating = false;
            match res {
                Ok(bot) => {
                    app.bots.selected = Selected::Bot(bot.id.clone());
                    app.bots.new = State::default();
                    // The list has it soon; it is shown at once.
                    if app.bots.bot(&bot.id).is_none() && app.bots.hosts.iter().any(|h| h == daemon_of(&bot.id)) {
                        app.bots.bots.push(bot);
                    }
                    settle(app, tx);
                }
                Err(e) => app.bots.new.error = Some(e.message),
            }
        },
    );
}
