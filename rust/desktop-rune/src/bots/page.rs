//! Bots mode's page: the open bot's chat, or the page that makes a new one (`BotsPage`).

use rune::{Cx, El, Tx, col, el, row};

use super::model::Bot;
use super::chat::transcript;
use super::{avatar, details, mark_read, new, rail, unread_to};
use crate::app::App;
use crate::theme::{CAPTION, CONTROL, RADIUS_SM, weight};
use crate::ui::{self, Ui};
use crate::{composer, icons};

pub fn view(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    match app.bots.shown() {
        Some(bot) => bot_chat(app, cx, ui, bot),
        None if app.bots.loaded => new::page(app, ui),
        None => ui::page(app, ui, "Bots", vec![], vec![ui::loading(&ui.t, "Loading bots").role("status")]),
    }
}

fn bot_chat(app: &App, cx: &mut Cx<App>, ui: &mut Ui, bot: &Bot) -> El {
    let t = ui.t.clone();
    let details = bot.clone();
    let mut name = row()
        .key("bot-details")
        .role("button")
        .label(format!("{}'s details", bot.name))
        .help(format!("{}'s details", bot.name))
        .h(28.0)
        .px(6.0)
        .gap(6.0)
        .shrink()
        .center_y()
        .radius(RADIUS_SM)
        .hover(t.hover)
        .focusable(true)
        .on_press(move |app: &mut App| details::open(app, &details, details::View::Profile))
        .child(avatar::face(&t, bot.look(), 20.0, bot.status()))
        .child(ui::label(&bot.name, weight(CONTROL, 500.0), t.text).truncate().shrink());
    if !bot.role.is_empty() {
        name = name.child(ui::label(&bot.role, CAPTION, t.muted).truncate().shrink());
    }
    let open = app.bots.rail.open;
    let show = ui::icon_button(&icons::PANEL_RIGHT, "Show activity")
        .help("Show activity (Ctrl+Shift+B)")
        .on_press(|app: &mut App, tx: &mut Tx| rail::set_open(app, true, tx))
        .build(&t)
        .expanded(false)
        .key("show-activity");
    // The bar's inset is the title's; the name's own padding goes back over it.
    let title = row().shrink().ml(if app.sidebar_open { -10.0 } else { 0.0 }).child(name);
    let bar = ui::topbar(app, ui, title, if open { vec![] } else { vec![show] });
    let transcript = transcript(app, cx, ui, bot);
    let placeholder = format!("Message {}", bot.name);
    let message = composer::message_box(app, cx, ui, composer::Message { chat: &bot.id, placeholder: &placeholder, disabled: None, over: None });
    let mut main = col().key("bot").grow(1.0).shrink().min_w(0.0).h_full().child(bar).child(col().w_full().grow(1.0).shrink().min_h(0.0).child(transcript)).child(message);
    if let Some(to) = unread_to(app, bot) {
        // Mounts anew for each message that came in, which tells when there is something to report as read.
        main = main.child(el().key(format!("read-{}-{to}", bot.id)).size(0.0, 0.0).on_mount(mark_read));
    }
    let page = row().key(format!("chat-{}", bot.id)).w_full().h_full().clip_rounded(0.0).child(main);
    rail::beside(app, cx, ui, bot, page)
}
