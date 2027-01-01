//! The Schedules page (`SchedulesPage.tsx`): every daemon's schedules as one list, each with a switch and its actions.

use rune::{Cx, El, HasPopup, col, row};
use rune_kit::{MenuItem, Placement};

use super::dates::{self, Place};
use super::{Schedule, Target, delete, loading, open_dialog, run_now, set_enabled, timing};
use crate::app::{App, Mode};
use crate::icons;
use crate::settings::controls::Switch;
use crate::theme::{BODY, CAPTION, CONTROL, HEADING, LABEL, RADIUS, RADIUS_LG, weight};
use crate::ui::{self, Modal, Size, Ui, Variant, button, glyph, hairline, icon_button, label};

pub fn page(app: &App, _: &mut Cx<App>, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let plain = app.mode == Mode::Chat;
    let can_create = if plain { !super::ready_daemons(app).is_empty() } else { !app.data.projects.is_empty() };
    let new = |variant, size, icon| button("New schedule", variant).size(size).icon(icon).disabled(!can_create).on_press(|app: &mut App, tx: &mut rune::Tx| open_dialog(app, Target::New { project: None }, tx));
    let list: Vec<&Schedule> = super::all(app).iter().filter(|s| timing::mode_of(s) == app.mode).collect();
    if loading(app) {
        return ui::page(app, ui, "Schedules", vec![], vec![ui::loading(&t, "Loading schedules").key("schedules-loading").role("status")]);
    }
    if list.is_empty() {
        let why = if plain {
            "Send a prompt on a timetable, like a morning news briefing. Each run starts a plain chat. They run on the computer, so the app can be closed."
        } else if app.data.projects.is_empty() {
            "Add a project first: a schedule starts its chats in a project."
        } else {
            "Send a prompt on a timetable, like a morning triage or a weekly report. They run on the daemon, so the app can be closed."
        };
        let empty = col()
            .key("schedules-empty")
            .w_full()
            .pt(40.0)
            .gap(12.0)
            .items_start()
            .child(label("No schedules yet", HEADING, t.text).role("heading"))
            .child(label(why, BODY, t.muted).wrap())
            .child(new(Variant::Secondary, Size::Md, &icons::CALENDAR_CLOCK).build(&t).key("new-schedule"));
        return ui::page(app, ui, "Schedules", vec![], vec![empty]);
    }
    let mut card = col().key("schedules-list").w_full().radius(RADIUS_LG).fill(t.card).role("list");
    let (place, now) = (Place::here(), dates::now());
    for (i, s) in list.into_iter().enumerate() {
        if i > 0 {
            card = card.child(hairline(&t).key(format!("schedule-line-{}", s.id)));
        }
        card = card.child(schedule_row(app, ui, s, &place, now));
    }
    let actions = vec![new(Variant::Quiet, Size::Sm, &icons::PLUS).build(&t).key("new-schedule")];
    ui::page(app, ui, "Schedules", actions, vec![card])
}

fn detail(app: &App, s: &Schedule) -> String {
    let zone = Some(s.timezone.clone()).filter(|z| s.cron.is_some() && *z != crate::platform::time_zone());
    let runs_in = match (timing::is_plain(s), &s.session_id) {
        (true, Some(_)) => None,
        (true, None) => Some("New plain chat".to_owned()),
        _ => Some(app.data.project(&s.project_id).map_or_else(|| "Removed project".into(), |p| p.name.clone())),
    };
    let to = s.session_id.as_ref().map(|id| format!("to {}", app.data.session(id).map_or_else(|| "a chat".into(), |c| c.title())));
    [zone, runs_in, app.data.daemon_label(&s.id).map(str::to_owned), to].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn edit(s: &Schedule) -> impl Fn(&mut App, &mut rune::Tx) + 'static {
    let s = Box::new(s.clone());
    move |app, tx| open_dialog(app, Target::Edit(s.clone()), tx)
}

fn schedule_row(app: &App, ui: &mut Ui, s: &Schedule, place: &Place, now: i64) -> El {
    let t = ui.t.clone();
    let (words, cron) = timing::describe(s, place, now);
    let mut when = row().gap(4.0).center_y().child(label(words, LABEL, t.muted));
    if let Some(cron) = cron {
        when = when.child(label(cron, CAPTION.mono(), t.muted));
    }
    when = when.child(label(format!("· {}", detail(app, s)), LABEL, t.muted).truncate().shrink());
    let open = col()
        .key(format!("schedule-{}", s.id))
        .role("button")
        .label(s.name.clone())
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .px(8.0)
        .py(4.0)
        .radius(RADIUS)
        .hover(t.hover)
        .focusable(true)
        .child(label(&s.name, weight(CONTROL, 500.0), if s.enabled { t.text } else { t.muted }).truncate())
        .child(when)
        .on_press(edit(s));
    let mut end = row().gap(8.0).center_y();
    if let Some(run) = s.last_run.as_ref().filter(|r| r.status != "started") {
        let said = format!("Last run {}: {}", run.status, run.note.as_deref().unwrap_or_default());
        let ink = if run.status == "failed" { t.danger } else { t.in_review };
        end = end.child(row().child(glyph(&icons::CIRCLE_ALERT, 14.0, ink)).role("img").label(said.clone()).help(said));
    }
    let mut next = label(timing::next_run(s, place, now), LABEL, if s.enabled { t.text } else { t.muted }).font_features([(*b"tnum", 1)]);
    if let Some(at) = s.next_run_at.as_deref().and_then(dates::parse_iso) {
        next = next.help(format!("Next run {}", place.full(at)));
    }
    let over = timing::is_over(s, now);
    let id = s.id.clone();
    let toggle = Switch {
        key: &format!("schedule-on-{}", s.id),
        label: &format!("{} {}", if s.enabled { "Turn off" } else { "Turn on" }, s.name),
        on: s.enabled,
        disabled: over,
        help: over.then_some("Edit it to pick a new time"),
    };
    let toggle = toggle.show(&t, move |app, on, tx| set_enabled(app, &id, on, tx));
    end = end.child(row().min_w(96.0).justify_end().child(next)).child(toggle).child(actions(app, ui, s));
    row().key(format!("schedule-row-{}", s.id)).w_full().gap(12.0).py(8.0).pl(4.0).pr(8.0).center_y().role("listitem").child(open).child(end)
}

fn actions(app: &App, ui: &mut Ui, s: &Schedule) -> El {
    let t = ui.t.clone();
    let key = format!("schedule-menu-{}", s.id);
    let own = key.clone();
    let open = app.is_open(&key);
    let trigger = icon_button(&icons::ELLIPSIS, format!("{} actions", s.name)).help("Actions").size(Size::Xs).on(open).on_press(move |app: &mut App| app.toggle_menu(&own));
    let trigger = trigger.build(&t).key(key.clone()).has_popup(HasPopup::Menu).expanded(open);
    let (run, gone) = (s.id.clone(), s.id.clone());
    let named = |item: MenuItem, name: &str| item.key(format!("{key}:{name}"));
    let mut menu = ui::menu(app, &key, trigger)
        .placement(Placement::BottomEnd)
        .item(named(ui::item("Run now", move |app, tx| run_now(app, &run, tx)).icon(&icons::PLAY), "run"))
        .item(named(ui::item("Edit…", edit(s)).icon(&icons::PENCIL), "edit"));
    if let Some(chat) = s.last_run.as_ref().filter(|r| r.status == "started").and_then(|r| r.session_id.clone()) {
        let project = s.project_id.clone();
        menu = menu.item(named(ui::item("Open last chat", move |app, tx| app.open_session(&project, &chat, tx)).icon(&icons::MESSAGE_SQUARE), "chat"));
    }
    menu.separator().item(named(ui::item("Delete…", move |app, tx| delete(app, &gone, tx)).icon(&icons::TRASH_2).danger(true), "delete")).build(&t.kit, &mut ui.layer)
}

/// Asks before a schedule, or a bot's routine, is deleted.
#[derive(Default)]
pub struct Deleting {
    schedule: Schedule,
    window: String,
    open: bool,
    busy: bool,
    error: Option<String>,
}

impl Deleting {
    pub fn ask(schedule: Schedule, window: &str) -> Self {
        Self { schedule, window: window.to_owned(), open: true, ..Self::default() }
    }

    fn close(app: &mut App) {
        let d = &mut app.schedules.deleting;
        d.open = d.busy;
    }
}

pub fn delete_dialog(app: &App, ui: &mut Ui) {
    let d = &app.schedules.deleting;
    if !d.open || d.window != ui.window {
        return;
    }
    let t = ui.t.clone();
    let about = if timing::is_routine(&d.schedule) { "It stops running. What it found so far stays in the chat." } else { "It stops running and its run history goes. Chats it started stay." };
    let body = col().w_full().children(d.error.as_ref().map(|e| ui::error_text(&t, e)));
    let id = d.schedule.id.clone();
    let remove = button(if d.busy { "Deleting…" } else { "Delete" }, Variant::Destructive).disabled(d.busy).on_press(move |app: &mut App| {
        app.schedules.deleting.busy = true;
        app.schedules.deleting.error = None;
        let id = id.clone();
        app.spawn(
            move |api| api.delete_schedule(&id),
            |app, res, _| {
                let d = &mut app.schedules.deleting;
                d.busy = false;
                d.open = res.is_err();
                d.error = res.err().map(|e| e.message);
            },
        );
    });
    let cancel = button("Cancel", Variant::Secondary).disabled(d.busy).on_press(Deleting::close);
    let modal = Modal { key: "delete-schedule", title: format!("Delete “{}”?", d.schedule.name), description: Some(about.into()), width: 448.0, open: true };
    modal.show(ui, |app, _| Deleting::close(app), body, vec![cancel.build(&t).key("delete-cancel"), remove.build(&t).key("delete-confirm")]);
}
