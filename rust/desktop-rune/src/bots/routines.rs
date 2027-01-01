//! What a bot does on a timetable; each run is one of its tasks (`BotRoutines`).

use rune::{Cx, El, Tx, col, el};

use super::model::epoch_ms;
use super::rail::edge_row;
use crate::app::App;
use crate::schedules::{self, Schedule, Target};
use crate::theme::{CAPTION, LABEL, Theme};
use crate::ui::{self, Size, Ui};
use crate::icons;

/// A bot's routines, as the schedules feature has them.
pub fn of(app: &App, bot: &str) -> Vec<Schedule> {
    schedules::all(app).iter().filter(|s| s.kind.as_deref() == Some("bot") && s.session_id.as_deref() == Some(bot)).cloned().collect()
}

pub fn rows(app: &App, cx: &mut Cx<App>, ui: &mut Ui, routines: &[Schedule]) -> Vec<El> {
    let now = cx.unix_ms();
    // "Tomorrow" becomes "today" by itself.
    cx.wake_at_unix((now.div_euclid(60_000) + 1) * 60_000);
    routines.iter().map(|s| routine(app, ui, s, now)).collect()
}

fn routine(app: &App, ui: &mut Ui, s: &Schedule, now: i64) -> El {
    let t = ui.t.clone();
    // One that ran at its one time.
    let over = !s.enabled && s.run_at.as_deref().is_some_and(|at| epoch_ms(at) <= now);
    let next = schedules::next_run_label(s);
    let words = schedules::describe(s);
    // Here one with a timetable of its own is just its expression.
    let cron = words.strip_prefix("Custom ");
    let mut line = cron.unwrap_or(&words).to_owned();
    if over {
        line.push_str(&format!(" · {next}"));
    }
    let edit = s.clone();
    let mut open = col()
        .key("open")
        .role("button")
        .label(format!("{}, {line}", s.name))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .py(6.0)
        .pl(18.0)
        .pr(6.0)
        .focusable(true)
        .on_press(move |app: &mut App, tx: &mut Tx| schedules::open_dialog(app, Target::Edit(Box::new(edit.clone())), tx))
        .child(ui::label(&s.name, LABEL, if s.enabled { t.text } else { t.muted }).truncate().w_full())
        .child(ui::label(line, if cron.is_some() { CAPTION.mono() } else { CAPTION }, t.muted).truncate().w_full());
    if s.cron.is_some() && s.enabled {
        open = open.help(format!("Next: {next}"));
    }

    let key = format!("routine:{}:{}", ui.window, s.id);
    let toggle = key.clone();
    let trigger = ui::icon_button(&icons::ELLIPSIS, format!("{} actions", s.name))
        .help("Actions")
        .size(Size::Xs)
        .on(app.is_open(&key))
        .on_press(move |app: &mut App| app.toggle_menu(&toggle))
        .build(&t)
        .key(format!("actions-{}", s.id));
    let (run, change, remove) = (s.id.clone(), s.clone(), s.id.clone());
    let menu = ui::menu(app, &key, trigger)
        .item(ui::item("Run now", move |app, tx| schedules::run_now(app, &run, tx)).icon(&icons::PLAY))
        .item(ui::item("Edit…", move |app, tx| schedules::open_dialog(app, Target::Edit(Box::new(change.clone())), tx)).icon(&icons::PENCIL))
        .separator()
        .item(ui::item("Delete…", move |app, tx| schedules::delete(app, &remove, tx)).icon(&icons::TRASH_2).danger(true))
        .build(&t.kit, &mut ui.layer);
    let mut row = edge_row(&t, &s.id).child(open);
    // Its last run did not happen.
    if let Some(run) = s.last_run.as_ref().filter(|r| matches!(r.status.as_str(), "failed" | "skipped")) {
        let why = format!("Last run {}: {}", run.status, run.note.as_deref().unwrap_or_default());
        let color = if run.status == "failed" { t.danger } else { t.in_review };
        row = row.child(ui::glyph(&icons::CIRCLE_ALERT, 14.0, color).key("missed").role("img").label(why.clone()).help(why));
    }
    row.child(switch(&t, s, over)).child(menu)
}

/// `components/ui/switch.tsx`: a 28 by 16 track and a sliding thumb.
fn switch(t: &Theme, s: &Schedule, over: bool) -> El {
    let (id, on) = (s.id.clone(), s.enabled);
    let track = el()
        .key(format!("switch-{}", s.id))
        .role("switch")
        .checked(on)
        .label(format!("{} {}", if on { "Turn off" } else { "Turn on" }, s.name))
        .size(28.0, 16.0)
        .radius(8.0)
        .fill(if on { t.primary } else { t.text.alpha(0.2) })
        .child(el().size(12.0, 12.0).radius(6.0).fill(t.background).absolute(2.0, 2.0).offset(if on { 12.0 } else { 0.0 }, 0.0));
    if over {
        return track.disabled(true).opacity(0.5).help("Edit it to pick a new time");
    }
    track.focusable(true).on_press(move |app: &mut App, tx: &mut Tx| schedules::set_enabled(app, &id, !on, tx))
}
