//! Asks before a bot is deleted (`DeleteBotDialog`).

use rune::{Tx, col};

use super::model::Bot;
use crate::app::App;
use crate::theme::BODY;
use crate::ui::{self, Ui, Variant};

pub struct Delete {
    id: String,
    name: String,
    deleting: bool,
    error: Option<String>,
}

pub fn ask(app: &mut App, bot: &Bot) {
    app.bots.delete = Some(Delete { id: bot.id.clone(), name: bot.name.clone(), deleting: false, error: None });
}

pub fn dialog(app: &App, ui: &mut Ui) {
    let Some(d) = &app.bots.delete else { return };
    let t = ui.t.clone();
    let words = "Its tasks stop, and its conversation and the files it made are gone. This can't be undone. Claude Code keeps its own log of the conversation, which it clears after a while.";
    let mut body = col().w_full().gap(16.0).child(ui::label(words, BODY, t.muted).wrap());
    if let Some(e) = &d.error {
        body = body.child(ui::error_text(&t, e));
    }
    let close = |app: &mut App, _: &mut Tx| app.bots.delete = None;
    let buttons = vec![
        ui::button("Cancel", Variant::Ghost).on_press(close).build(&t).key("delete-bot-cancel"),
        ui::button(if d.deleting { "Deleting…" } else { "Delete bot" }, Variant::Destructive).disabled(d.deleting).on_press(remove).build(&t).key("delete-bot-confirm"),
    ];
    super::details::sheet(ui, "delete-bot", &format!("Delete {}?", d.name), false, close, body, buttons);
}

fn remove(app: &mut App) {
    let Some(d) = &mut app.bots.delete else { return };
    d.deleting = true;
    d.error = None;
    let (ask, own) = (d.id.clone(), d.id.clone());
    app.spawn(
        move |api| api.delete_bot(&ask),
        move |app, res, _| {
            let Some(d) = app.bots.delete.as_mut().filter(|d| d.id == own) else { return };
            d.deleting = false;
            match res {
                Ok(()) => app.bots.delete = None,
                Err(e) => d.error = Some(e.message),
            }
        },
    );
}
