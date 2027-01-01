//! The message box of a chat, a plain chat or a bot (`Composer` in `ChatPage.tsx`).

use std::rc::Rc;

use rune::{Anim, Color, Curve, Cx, Easing, El, Spring, Transition, Tx, col, el, row};

use super::calls::Attached;
use super::choices::Pick;
use super::editor::{self, Text};
use super::pickers::{self, Picker};
use super::{Source, attachments, box_key, client_id, meter, models_of, slash};
use crate::app::App;
use crate::{bots, chat};
use crate::icons;
use crate::inspector;
use crate::settings::SendKey;
use crate::theme::RADIUS_LG;
use crate::ui::{self, Ui, Variant, glyph, spinner};
use crate::wire::{TurnSettings, daemon_of};

/// The message box of a chat, a plain chat or a bot, with its pickers, attachments, queue and stop button.
pub struct Message<'a> {
    pub chat: &'a str,
    pub placeholder: &'a str,
    /// Why it takes no message.
    pub disabled: Option<&'a str>,
    pub over: Option<Over>,
}

/// Tabs that stand on the box, and over them what the open one shows.
pub struct Over {
    pub panel: Option<El>,
    pub tabs: El,
}

/// Below this the column and its margins no longer fit: the box takes the pane's whole width, square and flush.
const COLUMN: f32 = 768.0;
const MAX_HEIGHT: f32 = 188.0;
/// How the box's margins and corners change between the two (`duration-panel`, `ease-out`).
const SETTLE: Curve = Curve::tween(0.28, Easing::cubic(0.23, 1.0, 0.32, 1.0));
const CORNERS: Spring = Spring::new(0.28, 0.0);

pub fn message_box(app: &App, cx: &mut Cx<App>, ui: &mut Ui, m: Message) -> El {
    let t = ui.t.clone();
    let chat = m.chat;
    let key = box_key(&ui.window, chat);
    let pane = format!("{key}-pane");
    let bot = bots::session(app, chat);
    let known = app.composer.flush.get(&ui.window).filter(|(of, _)| *of == pane).map(|(_, flush)| *flush);
    let flush = known.unwrap_or_else(|| {
        // Not measured yet. A guess from what is beside it, so that a chat opened in a narrow window does not ease into place.
        let open = if bot.is_some() { bots::rail_open(app) } else { inspector::rail_open(app, chat) };
        let page = if ui.is_main() { cx.layout("main").map_or(ui.size.0, |r| r[2]) } else { ui.size.0 };
        page - if open { inspector::rail_width(app).min(page * 0.45) } else { 0.0 } < COLUMN
    });
    let session = bot.or_else(|| app.data.session(chat));
    // A bot has no coding tools either.
    let plain = bot.is_some() || session.is_some_and(|s| s.is_plain());
    let harness = session.map_or("", |s| s.harness.as_str());
    let online = app.data.daemon_state(chat).is_ready();
    let conversation = app.data.conversation(chat).conversation;
    let draft = app.composer.drafts.get(&key);
    let sending = draft.is_some_and(|d| d.sending);
    let closed = m.disabled.is_some();
    let commands = (!plain && online && !closed).then(|| Source::Chat(chat.to_owned()));

    let (own, id) = (key.clone(), chat.to_owned());
    let submit = move |app: &mut App, _: &mut Tx| {
        if !closed {
            send(app, &own, &id);
        }
    };
    let text = Text {
        padding: 6.0,
        max_height: Some(MAX_HEIGHT),
        disabled: closed,
        slash: commands.clone(),
        ..Text::new(ui, &key, "Message", m.disabled.unwrap_or(m.placeholder))
    };
    let text = editor::text(app, ui, text, submit.clone());

    let mut left = row().shrink().gap(4.0).center_y();
    let mut right = row().gap(4.0).center_y();
    if !closed {
        let source = Source::Chat(chat.to_owned());
        // Until the chat's own list is in, what its agent last offered on that computer.
        let last = Source::Agent { daemon: daemon_of(chat).to_owned(), agent: super::choices::harness_id(harness).to_owned() };
        let (own, id) = (key.clone(), chat.to_owned());
        let p = Picker {
            key: key.clone(),
            harness: harness.to_owned(),
            catalog: models_of(app, &source).or_else(|| models_of(app, &last)),
            source,
            settings: settings(app, chat),
            fixed: true,
            plain: false,
            disabled: !online,
            on: Rc::new(move |app: &mut App, pick: Pick, _: &mut Tx| change_settings(app, &own, &id, &pick)),
        };
        left = left.child(attachments::button(ui, &key, sending)).child(pickers::agent_model(app, ui, &p)).children(pickers::effort(app, ui, &p)).children(pickers::fast(ui, &p));
        if !plain {
            right = right.child(pickers::permission(app, ui, &p)).children(pickers::plan_pill(ui, &p));
        }
    }
    right = right.children(meter::view(app, ui, &key, conversation.as_ref().and_then(|c| c.usage.as_ref())));
    if conversation.as_ref().is_some_and(|c| c.controller == "busy") {
        let (own, id) = (key.clone(), chat.to_owned());
        right = right.child(
            ui::icon_button(&icons::SQUARE, "Stop")
                .variant(Variant::Secondary)
                .lead(glyph(&icons::SQUARE, 12.0, t.text))
                .disabled(draft.is_some_and(|d| d.stopping))
                .on_press(move |app: &mut App, _: &mut Tx| stop(app, &own, &id))
                .build(&t)
                .key(format!("{key}-stop")),
        );
    }
    let mark = if sending { spinner(&t, 16.0, t.on_primary) } else { glyph(&icons::ARROW_UP, 16.0, t.on_primary) };
    right = right.child(
        ui::icon_button(&icons::ARROW_UP, "Send")
            .variant(Variant::Primary)
            .lead(mark)
            .help(format!("Send ({})", SendKey::of(&app.prefs).label()))
            .disabled(closed || !draft.is_some_and(|d| d.can_send()))
            .on_press(submit)
            .build(&t)
            .key(format!("{key}-send")),
    );

    let radius = if flush { 0.0 } else { RADIUS_LG };
    let body = col()
        .w_full()
        .gap(4.0)
        .padding(8.0)
        .radius(radius)
        .children(attachments::tiles(app, ui, &key))
        .child(text)
        .child(row().w_full().h(28.0).gap(8.0).center_y().justify_between().child(left).child(right));
    let field = col().w_full().child(back(t.card, radius)).child(editor::frame(app, ui, &key, closed || sending, body));
    let (side, above) = if flush { (0.0, 0.0) } else { (24.0, 12.0) };
    let beside = |key: &str| el().key(key).animated_changes().animated_width(side, SETTLE);
    let space = |key: &str| el().key(key).animated_changes().animated_height(above, SETTLE);
    let mut middle = col().grow(1.0).shrink().min_w(0.0).child(space("above"));
    if let Some(Over { panel, tabs }) = m.over {
        middle = middle.children(panel.map(|p| p.fill(t.card).corners([radius, radius, 0.0, 0.0]))).child(tabs);
    }
    middle = middle.child(field);
    if let Some(e) = editor::error(app, ui, &key) {
        middle = middle.child(if flush { row().w_full().px(14.0).py(8.0).child(e) } else { row().w_full().pt(6.0).child(e) });
    }
    let column = row().w_full().max_w(COLUMN).child(beside("left")).child(middle.child(space("below"))).child(beside("right"));
    if let Some(source) = &commands {
        slash::show(app, cx, ui, &key, source, true);
    }
    let window = ui.window.clone();
    col().key(pane.clone()).w_full().items_center().child(column).on_layout_tx(move |app: &mut App, [_, _, w, _], tx: &mut Tx| {
        let now = (pane.clone(), w < COLUMN);
        if app.composer.flush.get(&window) == Some(&now) {
            tx.live_only();
        } else {
            app.composer.flush.insert(window.clone(), now);
            // Rune would land the corners at once while the window is being resized.
            tx.animated();
        }
    })
}

/// The box's fill, apart from the box, so that its corners ease and its size still follows the window at once.
/// Behind the box rather than in it: Rune paints a box's focus ring under its children.
fn back(fill: Color, radius: f32) -> El {
    el()
        .key("back")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(fill)
        .radius(radius)
        .animated_changes()
        .motion(CORNERS)
        .frame_motion(Anim::INSTANT)
        // There at once: `animated_changes` would also have it fade in when a chat opens.
        .transition(Transition::none())
}

/// The settings as the daemon reports them, or the pick that is on its way.
fn settings(app: &App, chat: &str) -> TurnSettings {
    let pending = app.composer.chats.get(chat).and_then(|c| c.pending.clone());
    pending.or_else(|| app.data.conversation(chat).conversation?.settings.clone()).unwrap_or_default()
}

fn change_settings(app: &mut App, key: &str, chat: &str, pick: &Pick) {
    let now = settings(app, chat);
    let change = pick.change(&now);
    app.composer.chats.entry(chat.to_owned()).or_default().pending = Some(pick.apply(&now));
    app.composer.draft(key).error = None;
    let (ask, own, key) = (chat.to_owned(), chat.to_owned(), key.to_owned());
    app.spawn(
        move |api| api.set_chat_settings(&ask, &change),
        move |app, res, _| match res {
            // The answer to a pick may be the only news of it.
            Ok(()) => app.refresh_conversation(&own),
            Err(e) => {
                app.composer.chats.entry(own).or_default().pending = None;
                app.composer.draft(&key).error = Some(e.message);
            }
        },
    );
}

fn send(app: &mut App, key: &str, chat: &str) {
    if !app.composer.drafts.get(key).is_some_and(|d| d.can_send()) {
        return;
    }
    let client = client_id(app);
    let d = app.composer.draft(key);
    d.sending = true;
    d.error = None;
    let (sent, images, files) = (d.edit.text.clone(), d.images(), d.to_upload());
    if !images.is_empty() {
        let shown = images.iter().map(|i| attachments::bytes_of(i)).collect();
        chat::remember_sent_images(app, &client, shown);
    }
    let (chat, key, own) = (chat.to_owned(), key.to_owned(), chat.to_owned());
    let message = sent.trim().to_owned();
    app.spawn(
        move |api| {
            let files = api.upload_files(daemon_of(&chat), &files)?;
            api.send_message(&chat, &message, &client, &Attached { images, files }).map_err(|e| e.message)
        },
        move |app, res: Result<(), String>, _| {
            let d = app.composer.draft(&key);
            d.sending = false;
            match res {
                Ok(()) => d.sent(&sent),
                Err(e) => d.error = Some(e),
            }
            app.refresh_conversation(&own);
        },
    );
}

fn stop(app: &mut App, key: &str, chat: &str) {
    app.composer.draft(key).stopping = true;
    let (chat, key) = (chat.to_owned(), key.to_owned());
    app.spawn(
        move |api| api.interrupt(&chat),
        move |app, res, _| {
            let d = app.composer.draft(&key);
            d.stopping = false;
            // The turn may have ended by itself.
            if let Err(e) = res.map_err(|e| (e.code != "CHAT_NO_ACTIVE_TURN").then_some(e.message)) {
                d.error = e.or(d.error.take());
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page as `shell::view` has it: a box for the chat that is open, or none.
    fn page(chat: &Option<&'static str>, _: &mut Cx<Option<&'static str>>) -> El {
        let open = chat.map(|id| col().key(id).size(200.0, 80.0).child(back(Color::WHITE, 8.0)));
        col().w_full().h_full().instant_changes().children(open)
    }

    #[test]
    fn a_chat_opens_with_its_box_filled() {
        let spec = rune::AppSpec::new("test", (300.0, 200.0), || None, page);
        let mut rt = rune::App::new(spec).headless_runtime((300.0, 200.0), rune::Env::default());
        rt.frame(1.0 / 60.0);
        for chat in ["one", "two"] {
            rt.update(move |open, tx| {
                *open = Some(chat);
                // As a press does.
                tx.animated();
            });
            rt.frame(1.0 / 120.0);
            let fills: Vec<_> = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("back")).map(|e| e.opacity).collect();
            assert!(fills.contains(&1.0), "{chat}: {fills:?}");
        }
    }
}
