//! Chat mode's start page: a plain chat's first message, and the computer it is kept on (`PlainChatHome.tsx`).

use rune::{Cx, El, Tx, col, row};

use super::choices::plain_chat_name;
use super::editor::{self, Text};
use super::new_chat::{self, Start, To};
use super::{attachments, pickers};
use crate::app::App;
use crate::icons;
use crate::settings::SendKey;
use crate::theme::{CAPTION, HEADING, RADIUS_LG, weight};
use crate::ui::{self, Size, Ui, Variant, glyph, label, spinner};

pub const KEY: &str = "plain";
const DAEMON_KEY: &str = "orc.chat.daemon";

/// The computer plain chats were last started on, while it is up; else the first that is.
pub fn plain_daemon(app: &App) -> Option<String> {
    let picked: Option<String> = app.prefs.get(DAEMON_KEY);
    let ready = || app.data.daemons().iter().filter(|d| d.state.is_ready());
    ready().find(|d| Some(&d.id) == picked.as_ref()).or_else(|| ready().next()).map(|d| d.id.clone())
}

pub fn set_plain_daemon(app: &mut App, daemon: &str) {
    app.prefs.set(DAEMON_KEY, daemon);
}

pub fn plain_home(app: &App, _: &mut Cx<App>, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let daemon = plain_daemon(app);
    let off = daemon.is_none();
    let s = Start { key: KEY.into(), to: To::Plain(daemon.clone().unwrap_or_default()) };
    let plan = new_chat::plan(app, &s);
    let draft = app.composer.drafts.get(KEY);
    let starting = draft.is_some_and(|d| d.sending);
    let (enter, press) = (s.clone(), s.clone());
    let words = if off { "No computer is connected." } else { "Ask anything" };
    let text = Text { rows: 3, disabled: off, read_only: starting, ..Text::new(ui, KEY, "First message", words) };
    let text = editor::text(app, ui, text, move |app, _| new_chat::start(app, &enter));

    let p = new_chat::picker(app, &s, &plan, off || starting);
    let left = row()
        .shrink()
        .gap(4.0)
        .center_y()
        .child(attachments::button(ui, KEY, off || starting))
        .child(pickers::agent_model(app, ui, &p))
        .children(pickers::effort(app, ui, &p));
    let ready: Vec<(String, String)> = app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| (d.id.clone(), d.label.clone())).collect();
    let kept = ready.iter().find(|(id, _)| Some(id) == daemon.as_ref()).map_or("", |(_, label)| label.as_str());
    let mut right = row().shrink().gap(6.0).center_y();
    if ready.len() > 1 {
        right = right.child(kept_on(app, ui, &ready, daemon.as_deref(), kept, starting));
    }
    let mark = if starting { spinner(&t, 16.0, t.on_primary) } else { glyph(&icons::ARROW_UP, 16.0, t.on_primary) };
    let go = ui::icon_button(&icons::ARROW_UP, "Start chat")
        .variant(Variant::Primary)
        .lead(mark)
        .help(format!("Start chat ({})", SendKey::of(&app.prefs).label()))
        .disabled(off || !draft.is_some_and(|d| d.can_send()))
        .on_press(move |app: &mut App| new_chat::start(app, &press));
    right = right.child(go.build(&t).key("plain-start"));

    let body = col()
        .w_full()
        .gap(8.0)
        .padding(8.0)
        .radius(RADIUS_LG)
        .fill(t.card)
        .children(attachments::tiles(app, ui, KEY))
        .child(row().w_full().px(2.0).child(text))
        .child(row().w_full().h(28.0).gap(8.0).center_y().justify_between().child(left).child(right));
    let mut about = format!("A plain chat: {} can search the web and read the files you attach, nothing else.", plain_chat_name(&plan.harness));
    if ready.len() > 1 {
        about.push_str(&format!(" Kept on {kept}."));
    }
    let section = col()
        .w_full()
        .gap(12.0)
        .pt(ui.size.1 * 0.12)
        .child(label("What's on your mind?", weight(HEADING, 600.0), t.text))
        .child(editor::frame(app, ui, KEY, off || starting, body))
        .child(row().w_full().pl(6.0).child(label(about, CAPTION, t.passive).wrap()))
        .children(editor::error(app, ui, KEY));
    ui::page(app, ui, "New chat", vec![], vec![section])
}

/// Which computer to keep the chat on. Another has its own models: the picks start again.
fn kept_on(app: &App, ui: &mut Ui, ready: &[(String, String)], now: Option<&str>, name: &str, disabled: bool) -> El {
    let t = ui.t.clone();
    let menu = "plain-kept-on";
    let button = ui::button(name, Variant::Secondary)
        .size(Size::Sm)
        .trail(glyph(&icons::CHEVRON_DOWN, 13.0, t.text))
        .on(app.is_open(menu))
        .disabled(disabled)
        .on_press(move |app: &mut App| app.toggle_menu(menu))
        .build(&t)
        .label(format!("Kept on: {name}"));
    let mut list = ui::menu(app, menu, button).group_label("Kept on");
    for (id, label) in ready {
        let own = id.clone();
        let item = ui::item(label, move |app: &mut App, _: &mut Tx| {
            set_plain_daemon(app, &own);
            app.composer.draft(KEY).picked = Default::default();
        });
        list = list.item(item.radio(Some(id.as_str()) == now));
    }
    list.build(&t.kit, &mut ui.layer)
}
