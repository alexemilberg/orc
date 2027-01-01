//! What a bot's tasks look like wherever they show (`BotTasks`): an icon for the state, and a stop button.

use rune::El;

use super::model::BotTask;
use crate::app::App;
use crate::icons;
use crate::theme::Theme;
use crate::ui;

/// Stopping one: under way, or why it did not work.
#[derive(Default)]
pub struct Stop {
    busy: bool,
    failed: Option<String>,
}

pub fn mark(t: &Theme, task: &BotTask) -> El {
    match task.state.as_str() {
        _ if task.asks() => ui::glyph(&icons::CIRCLE_QUESTION_MARK, 16.0, t.in_review),
        "running" => ui::spinner(t, 16.0, t.working),
        "completed" => ui::glyph(&icons::CIRCLE_CHECK, 16.0, t.muted),
        "failed" => ui::glyph(&icons::CIRCLE_ALERT, 16.0, t.danger),
        _ => ui::glyph(&icons::CIRCLE_SLASH, 16.0, t.muted),
    }
}

/// Stops a task for good.
pub fn stop_button(app: &App, t: &Theme, task: &BotTask) -> El {
    let stop = app.bots.stops.get(&task.id);
    let failed = stop.and_then(|s| s.failed.as_deref());
    let (bot, id) = (task.bot_id.clone(), task.id.clone());
    // The icon of a small button, but smaller.
    let square = ui::glyph(&icons::SQUARE, 12.0, if failed.is_some() { t.danger } else { t.muted });
    let mut b = rune::el()
        .key(format!("stop-{}", task.id))
        .role("button")
        .label(format!("Stop {}", task.title))
        .help(failed.unwrap_or("Stop this task").to_owned())
        .size(28.0, 28.0)
        .center()
        .radius(crate::theme::RADIUS)
        .focusable(true)
        .child(square);
    if stop.is_some_and(|s| s.busy) {
        b = b.disabled(true).opacity(0.5);
    } else {
        b = b.hover(t.hover).press_fill(t.active).on_press(move |app: &mut App| run(app, &bot, &id));
    }
    b
}

fn run(app: &mut App, bot: &str, task: &str) {
    app.bots.stops.insert(task.to_owned(), Stop { busy: true, failed: None });
    let (bot, ask, own) = (bot.to_owned(), task.to_owned(), task.to_owned());
    app.spawn(
        move |api| api.stop_bot_task(&bot, &ask),
        move |app, res, _| match res {
            Ok(()) => drop(app.bots.stops.remove(&own)),
            Err(e) => drop(app.bots.stops.insert(own, Stop { busy: false, failed: Some(e.message) })),
        },
    );
}
