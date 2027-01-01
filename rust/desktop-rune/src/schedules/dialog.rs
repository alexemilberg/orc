//! The schedule dialog (`ScheduleDialog.tsx`): a prompt, when to send it, and, for one that starts new chats, the
//! project, agent and approval mode those start with. Times are this computer's; the schedule keeps its time zone,
//! so it runs at the same wall-clock time on a server elsewhere.

use rune::{El, Key, KeyEvent, Span, TextEdit, Tx, col, rich, row};
use rune_kit::{DateField, DateFieldState, Kit, NumberField, NumberFieldState, TextArea, TextAreaMetrics, TimeField, TimeFieldState};

use super::api::Place as Goes;
use super::dates::{self, Place};
use super::timing::{DEFAULT_HARNESS, Fields, REPEATS, Repeat, Timing, WEEKDAYS, is_plain, is_routine};
use super::{Schedule, Target, daemon_name, ready_daemons};
use crate::app::{App, MAIN_WINDOW, Mode};
use crate::platform;
use crate::settings::controls::{self, Choice, Field, Select, field_box, field_kit};
use crate::composer::HARNESSES;
use crate::settings::{APPROVALS, chat_defaults};
use crate::theme::{BODY, LABEL, Theme};
use crate::ui::{Modal, Ui, Variant, button, error_text, label};
use crate::wire::daemon_of;

/// Unattended runs stop at approval prompts, so a new schedule starts in Auto.
const DEFAULT_APPROVAL: &str = "auto";
const MAX_NAME: usize = 100;
/// The computer plain chats were last started on.
const LAST_DAEMON: &str = "orc.chat.daemon";

#[derive(Default)]
pub struct Form {
    open: bool,
    window: String,
    editing: Option<Schedule>,
    /// The chat it sends to.
    chat: Option<String>,
    /// A bot's routine is made like a schedule of plain chats: no project, agent or approvals.
    bot: Option<String>,
    routine: bool,
    /// No project: it runs, and keeps its chats, on `daemon`.
    plain: bool,
    project: Option<String>,
    daemon: Option<String>,
    prompt: TextEdit,
    name: TextEdit,
    repeat: Repeat,
    weekday: u8,
    time: TimeFieldState,
    date: DateFieldState,
    minute: NumberFieldState,
    cron: TextEdit,
    /// Empty until picked: the project's agent, else the default one.
    harness: String,
    approval: String,
    saving: bool,
    error: Option<String>,
}

impl Form {
    fn timing(&self) -> Timing {
        let minute = self.minute.value().filter(|m| m.fract() == 0.0 && (0.0..60.0).contains(m)).map(|m| m as u8);
        Timing { repeat: self.repeat, time: self.time.value(), date: self.date.value(), weekday: self.weekday, minute, cron: self.cron.text.clone() }
    }

    fn set_timing(&mut self, t: Timing) {
        self.repeat = t.repeat;
        self.weekday = t.weekday;
        self.time = TimeFieldState::new(t.time);
        self.date = DateFieldState::new(t.date);
        self.minute = NumberFieldState::new(t.minute.map(f64::from));
        self.cron = TextEdit::new(t.cron);
    }
}

pub fn open(app: &mut App, target: Target, tx: &mut Tx) {
    app.close_menu();
    let (place, now) = (Place::here(), dates::now());
    let usable = |app: &App, id: &str| app.data.project(id).is_some_and(|p| !p.folder_missing);
    let mut f = Form {
        open: true,
        window: tx.window_key().unwrap_or(MAIN_WINDOW).to_owned(),
        approval: DEFAULT_APPROVAL.into(),
        project: app.data.projects.iter().find(|p| !p.folder_missing).map(|p| p.id.clone()),
        ..Form::default()
    };
    f.set_timing(Timing::new(&place, now));
    match target {
        Target::Edit(s) => {
            f.routine = is_routine(&s);
            f.plain = is_plain(&s) || f.routine;
            f.daemon = Some(daemon_of(&s.id).to_owned());
            f.project = Some(s.project_id.clone()).filter(|p| !p.is_empty());
            f.chat = s.session_id.clone().filter(|_| !f.routine);
            f.name = TextEdit::new(s.name.clone());
            f.prompt = TextEdit::new(s.prompt.clone());
            f.harness = s.harness.clone().filter(|h| !h.is_empty()).unwrap_or_else(|| DEFAULT_HARNESS.into());
            f.approval = s.permission_mode.clone().unwrap_or_default();
            f.set_timing(Timing::of(s.cron.as_deref(), s.run_at.as_deref(), &place, now));
            f.editing = Some(*s);
        }
        Target::New { project } => {
            let project = project.filter(|id| !id.is_empty());
            f.plain = project.is_none() && app.mode == Mode::Chat;
            f.project = project.filter(|id| usable(app, id)).or(f.project);
            let ready = ready_daemons(app);
            let last = app.prefs.get::<String>(LAST_DAEMON).filter(|id| ready.iter().any(|d| d.0 == *id));
            f.daemon = last.or_else(|| ready.first().map(|d| d.0.clone()));
        }
        Target::Chat(id) => {
            let project = app.data.session(&id).map(|s| s.project_id.clone()).unwrap_or_default();
            f.plain = project.is_empty();
            f.project = Some(project).filter(|p| usable(app, p)).or(f.project);
            f.daemon = Some(daemon_of(&id).to_owned());
            f.chat = Some(id);
        }
        Target::Bot(id) => {
            f.plain = true;
            f.routine = true;
            f.daemon = Some(daemon_of(&id).to_owned());
            f.bot = Some(id);
        }
    }
    app.schedules.form = f;
}

fn close(app: &mut App) {
    if !app.schedules.form.saving {
        app.close_menu();
        app.schedules.form.open = false;
    }
}

fn can_save(f: &Form) -> bool {
    !f.saving && (f.editing.is_some() || if f.plain { f.daemon.is_some() } else { f.project.is_some() })
}

/// The fields to send and where a new one goes, or what is missing.
fn asked(f: &Form, harness: String) -> Result<(Fields, Goes), &'static str> {
    let trigger = f.timing().trigger(&Place::here())?;
    if f.prompt.text.trim().is_empty() {
        return Err(if f.routine { "Write what it should do." } else { "Write the prompt to send." });
    }
    let goes = match (&f.bot, f.plain) {
        (Some(bot), _) => Goes::Bot(bot.clone()),
        (None, true) => Goes::Plain(f.daemon.clone().ok_or("No computer is connected.")?, f.chat.clone()),
        (None, false) => Goes::Project(f.project.clone().ok_or("Pick a project.")?, f.chat.clone()),
    };
    // A plain chat runs Claude with web tools only: no agent or approvals to pick.
    let own_chats = f.chat.is_none() && !f.plain;
    let fields = Fields {
        name: Some(f.name.text.trim().to_owned()).filter(|n| !n.is_empty()),
        prompt: f.prompt.text.clone(),
        harness: own_chats.then_some(harness),
        permission_mode: own_chats.then(|| f.approval.clone()),
        trigger,
        // An edited schedule keeps its time zone: its times are shown, and read, in it.
        timezone: f.editing.as_ref().map_or_else(platform::time_zone, |s| s.timezone.clone()),
    };
    Ok((fields, goes))
}

/// The agent its chats start with.
fn harness(app: &App) -> String {
    let f = &app.schedules.form;
    let own = f.project.as_deref().and_then(|id| app.data.project(id)).map_or("", |p| &p.default_agent);
    if f.harness.is_empty() { chat_defaults(&app.prefs).first_harness(own).to_owned() } else { f.harness.clone() }
}

fn save(app: &mut App, _: &mut Tx) {
    let harness = harness(app);
    let f = &mut app.schedules.form;
    if !can_save(f) {
        return;
    }
    let (fields, goes) = match asked(f, harness) {
        Ok(ok) => ok,
        Err(e) => {
            f.error = Some(e.into());
            return;
        }
    };
    f.saving = true;
    f.error = None;
    let editing = f.editing.clone();
    app.spawn(
        move |api| match editing {
            Some(s) => api.update_schedule(&s.id, fields.changes(&s)),
            None => api.create_schedule(&goes, fields.body()),
        },
        |app, res, _| {
            let f = &mut app.schedules.form;
            f.saving = false;
            f.open = res.is_err();
            f.error = res.err().map(|e| e.message);
        },
    );
}

fn on_enter(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    let enter = key.key == Key::Enter;
    if enter {
        save(app, tx);
    }
    enter
}

pub fn view(app: &App, ui: &mut Ui) {
    let f = &app.schedules.form;
    if !f.open || f.window != ui.window {
        return;
    }
    let t = ui.t.clone();
    let title = match (f.routine, f.editing.is_some()) {
        (true, true) => "Edit routine",
        (true, false) => "New routine",
        (false, true) => "Edit schedule",
        (false, false) if f.chat.is_some() => "Schedule a follow-up",
        _ => "New schedule",
    };
    let doing = match (f.saving, f.editing.is_some(), f.routine) {
        (true, ..) => "Saving…",
        (_, true, _) => "Save",
        (.., true) => "Add routine",
        _ => "Schedule",
    };
    let mut buttons: Vec<El> = f.error.iter().map(|e| error_text(&t, e).key("schedule-error").grow(1.0).shrink()).collect();
    buttons.push(button("Cancel", Variant::Secondary).disabled(f.saving).on_press(close).build(&t).key("schedule-cancel"));
    buttons.push(button(doing, Variant::Primary).disabled(!can_save(f)).on_press(save).build(&t).key("schedule-save"));
    let modal = Modal { key: "schedule", title: title.into(), description: None, width: 512.0, open: true };
    controls::over(ui, |ui| body(app, ui), |ui, body| modal.show(ui, |app, _| close(app), body, buttons));
}

fn field(t: &Theme, name: &str, control: El) -> El {
    col().key(format!("field-{name}")).gap(6.0).min_w(0.0).child(label(name, LABEL, t.muted)).child(control)
}

fn body(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let f = &app.schedules.form;
    let prompt = if f.routine {
        "Look for new reviews of the dishwashers we compared, and tell me if any changes the pick"
    } else if f.chat.is_some() {
        "Any news on this?"
    } else if f.plain {
        "Give me a short briefing on today's tech news"
    } else {
        "Triage the open pull requests and summarise what needs me"
    };
    let mut kit = field_kit(&t);
    kit.metrics.text_area = Some(TextAreaMetrics { style: BODY, padding: 8.0 });
    let what = if f.routine { "What to do" } else { "Prompt" };
    let area = TextArea::new(&f.prompt)
        .plain()
        .width(None)
        .auto_grow(4, 12)
        .label(what)
        .placeholder(prompt)
        .return_inserts_newline(true)
        .autofocus()
        .disabled(f.saving)
        .on_edit(|a: &mut App| &mut a.schedules.form.prompt)
        .build(&kit);
    let area = field_box(&t, f.prompt.focused, area).key("schedule-prompt");
    let mut out = col().w_full().gap(16.0).child(goes_to(app, ui).key("schedule-goes-to")).child(field(&t, what, area).w_full()).child(when(app, ui, &kit).key("schedule-when"));
    if let Some(s) = f.editing.as_ref().filter(|s| f.repeat != Repeat::Once && s.timezone != platform::time_zone()) {
        out = out.child(label(format!("Times are in {}.", s.timezone), LABEL, t.muted).mt(-8.0).key("zone-note"));
    }
    if f.chat.is_none() && !f.plain {
        out = out.child(runs_with(app, ui).key("schedule-with"));
        if f.approval == "default" {
            out = out.child(label("Runs stop at the first approval prompt until you answer it.", LABEL, t.muted).wrap().mt(-8.0).key("approval-note"));
        }
    }
    let hint = if f.routine { "Named after what it does" } else { "Named after the prompt" };
    let name = Field { key: "schedule-name", label: "Name", placeholder: hint, disabled: f.saving, max_len: Some(MAX_NAME), ..Field::default() };
    out.child(field(&t, "Name", name.show(&t, &f.name, |a| &mut a.schedules.form.name, save)).w_full())
}

/// Where its prompts go: a line that says so, or a choice.
fn goes_to(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let f = &app.schedules.form;
    let editing = f.editing.is_some();
    // `strong` in full colour in a muted line.
    let line = |before: &str, strong: &str, after: String| {
        let at = before.len()..before.len() + strong.len();
        rich(format!("{before}{strong}{after}"), vec![Span::new(at.start, at.end).color(t.text)]).font(BODY).color(t.muted).wrap()
    };
    let project = f.project.as_deref().and_then(|id| app.data.project(id)).filter(|_| !f.plain);
    let computer = f.daemon.as_deref().and_then(|d| daemon_name(app, d));
    if f.routine {
        let bot = f.bot.as_ref().or(f.editing.as_ref().and_then(|s| s.session_id.as_ref()));
        let bot = bot.and_then(|id| app.data.session(id)).map_or_else(|| "The bot".into(), |s| s.title());
        return line("", "", format!("{bot} does this in the background each time, and tells you the result in its chat."));
    }
    if let Some(chat) = &f.chat {
        let name = app.data.session(chat).map_or_else(|| "its chat".into(), |s| s.title());
        let place = match (project, computer) {
            (Some(p), _) => format!(" in {}.", p.name),
            (None, Some(c)) if f.plain => format!(" on {c}."),
            _ => ".".into(),
        };
        return line("Sends to ", &name, place);
    }
    if f.plain {
        let ready = ready_daemons(app);
        if editing || ready.len() <= 1 {
            let place = computer.filter(|_| editing || app.data.daemons().len() > 1).map(|c| format!(" on {c}")).unwrap_or_default();
            return line("", "", format!("Starts a new plain chat each time{place}: Claude with web search, no project."));
        }
        let choices = ready.into_iter().map(|(id, name)| Choice::new(id, name)).collect();
        let pick = Select { key: "schedule-daemon", label: "Computer", value: f.daemon.as_deref(), placeholder: "None", disabled: f.saving, choices };
        let pick = pick.show(app, ui, |app, id, _| app.schedules.form.daemon = Some(id.to_owned()));
        return field(&t, "Computer", row().child(pick));
    }
    if editing {
        return line("Starts a new chat in ", project.map_or("its project", |p| p.name.as_str()), " each time.".into());
    }
    let named = |p: &crate::wire::ProjectSummary| app.data.daemon_label(&p.id).map_or_else(|| p.name.clone(), |d| format!("{} · {d}", p.name));
    let choices = app.data.projects.iter().filter(|p| !p.folder_missing || Some(&p.id) == f.project.as_ref()).map(|p| Choice::new(&p.id, named(p))).collect();
    let pick = Select { key: "schedule-project", label: "Project", value: f.project.as_deref(), placeholder: "No projects yet", disabled: f.saving, choices };
    let pick = pick.show(app, ui, |app, id, _| app.schedules.form.project = Some(id.to_owned()));
    field(&t, "Project", row().child(pick))
}

fn when(app: &App, ui: &mut Ui, kit: &Kit) -> El {
    let t = ui.t.clone();
    let f = &app.schedules.form;
    let repeat = REPEATS.iter().find(|r| r.0 == f.repeat).map(|r| r.1);
    let choices = REPEATS.iter().map(|r| Choice::new(r.1, r.2)).collect();
    let pick = Select { key: "schedule-repeat", label: "Repeat", value: repeat, placeholder: "None", disabled: f.saving, choices }.show(app, ui, |app, id, _| {
        if let Some(r) = REPEATS.iter().find(|r| r.1 == id) {
            let next = app.schedules.form.timing().with_repeat(r.0, &Place::here(), dates::now());
            app.schedules.form.set_timing(next);
        }
    });
    let mut out = row().w_full().flex_wrap().gap(12.0).items_start().child(field(&t, "Repeat", pick));
    if f.repeat == Repeat::Weekly {
        let day = f.weekday.to_string();
        let choices = WEEKDAYS.iter().enumerate().map(|(i, d)| Choice::new(i.to_string(), *d)).collect();
        let pick = Select { key: "schedule-weekday", label: "Day", value: Some(&day), placeholder: "None", disabled: f.saving, choices };
        out = out.child(field(&t, "On", pick.show(app, ui, |app, d, _| app.schedules.form.weekday = d.parse().unwrap_or(1))));
    }
    let locale = dates::locale();
    if f.repeat == Repeat::Once {
        let date = DateField::new(&f.date).key("schedule-date").label("Date").locale(&locale).height(28.0).text_style(BODY).plain().width(Some(160.0));
        let date = date.disabled(f.saving).on_edit(|a: &mut App| &mut a.schedules.form.date).on_key(on_enter).build(kit, &mut ui.layer);
        out = out.child(field(&t, "Date", field_box(&t, f.date.is_focused(), date).px(0.0)));
    }
    if !matches!(f.repeat, Repeat::Hourly | Repeat::Custom) {
        let time = TimeField::new(&f.time).key("schedule-time").label("Time").locale(&locale).height(28.0).text_style(BODY).plain().width(Some(112.0));
        let time = time.leading_icon(false).disabled(f.saving).on_edit(|a: &mut App| &mut a.schedules.form.time).on_key(on_enter).build(kit);
        out = out.child(field(&t, "Time", field_box(&t, f.time.is_focused(), time).px(0.0)));
    }
    if f.repeat == Repeat::Hourly {
        let minute = NumberField::new(&f.minute).label("Minute past the hour").range(0.0..=59.0).integer().height(28.0).text_style(BODY).plain();
        let minute = minute.width(Some(80.0)).disabled(f.saving).on_edit(|a: &mut App| &mut a.schedules.form.minute).on_key(on_enter).build(kit);
        out = out.child(field(&t, "Minute past the hour", row().child(field_box(&t, f.minute.is_focused(), minute).w(80.0).px(0.0).key("schedule-minute"))));
    }
    if f.repeat == Repeat::Custom {
        let cron = Field { key: "schedule-cron", label: "Cron (minute hour day month weekday)", placeholder: "*/30 9-17 * * 1-5", mono: true, disabled: f.saving, height: 28.0, ..Field::default() };
        let cron = cron.show(&t, &f.cron, |a| &mut a.schedules.form.cron, save);
        out = out.child(field(&t, "Cron (minute hour day month weekday)", cron).grow(1.0));
    }
    out
}

fn runs_with(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let f = &app.schedules.form;
    let harness = harness(app);
    let choices = HARNESSES.iter().map(|h| Choice::new(h.0, h.1)).collect();
    let agent = Select { key: "schedule-agent", label: "Agent", value: Some(&harness), placeholder: "None", disabled: f.saving, choices };
    let agent = agent.show(app, ui, |app, id, _| app.schedules.form.harness = id.to_owned());
    // Only a schedule made without one, over the API, has none.
    let unset = f.editing.as_ref().filter(|s| s.permission_mode.as_deref().unwrap_or_default().is_empty()).map(|_| Choice::new("", "Agent's default"));
    let choices = unset.into_iter().chain(APPROVALS.iter().map(|a| Choice::new(a.0, a.1))).collect();
    let approval = Select { key: "schedule-approvals", label: "Approvals", value: Some(&f.approval), placeholder: "None", disabled: f.saving, choices };
    let approval = approval.show(app, ui, |app, id, _| app.schedules.form.approval = id.to_owned());
    row().w_full().flex_wrap().gap(12.0).items_start().child(field(&t, "Agent", agent)).child(field(&t, "Approvals", approval))
}
