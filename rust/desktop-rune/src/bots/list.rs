//! Bots mode's part of the sidebar: search and the bots in their sections (`BotsSidebar`).

use rune::{Current, Cx, El, Key, KeyEvent, PointerPress, ScrollSpec, TextEdit, Tx, col, el, row};
use serde_json::json;

use super::model::{Bot, Clock, Status, epoch_ms, sections};
use super::{edit, Closed, avatar, change, delete, details, fields, select};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, CONTROL, LABEL, RADIUS_SM, weight};
use crate::ui::{self, Ui};
use crate::wire::is_remote;
use crate::ui::Scrolls as _;

#[derive(Default)]
pub struct State {
    query: TextEdit,
    closed: Closed,
}

pub fn view(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let (s, list) = (&app.bots, &app.bots.list);
    let shown = s.shown().map(|b| b.id.as_str());
    let searching = !list.query.text.trim().is_empty();
    let search = fields::input(&t, "bot-search", "Search bots", &list.query, |i| {
        i.height(28.0)
            .placeholder("Search bots")
            .leading_icon(&icons::SEARCH)
            .leading_icon_size(14.0)
            .on_edit(|app: &mut App| &mut app.bots.list.query)
            .on_key(|app: &mut App, e: &KeyEvent, _: &mut Tx| {
                let clears = e.key == Key::Escape && !app.bots.list.query.text.is_empty();
                if clears {
                    app.bots.list.query = edit("");
                }
                clears
            })
    });
    let new = ui::icon_button(&icons::PLUS, "New bot").on(s.loaded && shown.is_none()).on_press(|app: &mut App, tx: &mut Tx| select(app, None, tx)).build(&t).key("new-bot");
    let head = row().w_full().px(6.0).pb(4.0).gap(4.0).center_y().child(row().grow(1.0).shrink().min_w(0.0).child(search)).child(new);

    let found = sections(&s.bots, &list.query.text);
    let mut nav = col().w_full().pb(8.0).gap(4.0).role("navigation").label("Bots");
    if found.is_empty() && s.loaded {
        nav = nav.child(ui::label(if searching { "No bots found" } else { "No bots yet" }, CAPTION, t.passive).px(12.0).py(4.0));
    }
    let clock = Clock::of(cx);
    for (title, bots) in found {
        // A search shows what it found, also in a closed section.
        let open = searching || !list.closed.contains(title);
        let mut head = row().key("fold").role("button").label(title).expanded(open).w_full().h(28.0).px(6.0).gap(4.0).center_y().radius(RADIUS_SM).hover_group();
        head = head.child(ui::label(title, CAPTION, t.muted).group_color(t.text));
        if !searching {
            let chevron = ui::glyph(if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 12.0, t.passive);
            head = head.child(if open { chevron.group_opacity(0.0, 1.0) } else { chevron }).focusable(true).on_press(move |app: &mut App| {
                let closed = &mut app.bots.list.closed;
                if !closed.remove(title) {
                    closed.insert(title);
                }
            });
        }
        if !open {
            head = head.child(ui::space()).child(ui::label(bots.len().to_string(), CAPTION, t.passive));
        }
        let mut section = col().key(title).w_full().child(row().w_full().px(6.0).child(head));
        if open {
            let mut rows = col().key("bots").w_full();
            for bot in bots {
                rows = rows.child(bot_row(app, ui, bot, shown == Some(&bot.id), clock));
            }
            section = section.child(rows);
        }
        nav = nav.child(section);
    }
    col().w_full().h_full().child(head).child(col().key("bot-list").w_full().grow(1.0).shrink().scroll(ScrollSpec { stick_bottom: false }).child(nav).bar(&ui.t))
}

fn bot_row(app: &App, ui: &mut Ui, bot: &Bot, current: bool, clock: Clock) -> El {
    let t = ui.t.clone();
    let status = bot.status();
    // The bot on screen is being read.
    let unread = bot.unread && !current;
    let tasks = format!("{} {} running", bot.running_tasks, if bot.running_tasks == 1 { "task" } else { "tasks" });
    let mut name = bot.name.clone();
    name.push_str(match status {
        Status::Idle => "",
        Status::Working => ", working",
        Status::Waiting => ", waiting for you",
    });
    if bot.running_tasks > 0 {
        name.push_str(&format!(", {tasks}"));
    }
    if unread {
        name.push_str(", unread");
    }

    let mut first = row().w_full().gap(8.0).center_y().child(ui::label(&bot.name, weight(CONTROL, if unread { 600.0 } else { 500.0 }), t.text).truncate().grow(1.0).shrink());
    if let Some(host) = app.data.daemon_label(&bot.id) {
        let mark = if is_remote(&bot.id) { &icons::SERVER } else { &icons::MONITOR };
        first = first.child(ui::glyph(mark, 12.0, t.passive).label(format!("On {host}")).help(host.to_owned()));
    }
    if let Some(m) = &bot.last_message {
        first = first.child(ui::label(clock.row(epoch_ms(&m.created_at)), CAPTION, t.passive));
    }
    let ink = if status == Status::Working { t.working } else { t.muted };
    let mut second = row().w_full().gap(8.0).center_y().child(ui::label(bot.preview(), LABEL, ink).truncate().grow(1.0).shrink());
    if bot.running_tasks > 0 {
        let count = ui::label(bot.running_tasks.to_string(), CAPTION, t.muted);
        second = second.child(row().gap(4.0).center_y().help(tasks).child(ui::spinner(&t, 12.0, t.working)).child(count));
    }
    if unread {
        second = second.child(el().size(8.0, 8.0).radius(4.0).fill(t.brand));
    }

    let menu_key = format!("bot:{}", bot.id);
    let (id, open_menu) = (bot.id.clone(), menu_key.clone());
    let mut r = row()
        .key(menu_key.clone())
        .role("button")
        .label(name)
        .help(if bot.role.is_empty() { bot.name.clone() } else { format!("{} ({})", bot.name, bot.role) })
        .w_full()
        .h(48.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .focusable(true)
        .on_press(move |app: &mut App, tx: &mut Tx| select(app, Some(&id), tx))
        .on_secondary_press(move |app: &mut App, at: PointerPress, _: &mut Tx| app.open_menu_at(&open_menu, at))
        .child(avatar::face(&t, bot.look(), 32.0, status))
        .child(col().grow(1.0).shrink().min_w(0.0).child(first).child(second));
    r = if current { r.fill(t.active).current(Current::Page) } else { r.hover(t.hover) };

    let (edit, pin, read, remove) = (bot.clone(), (bot.id.clone(), !bot.pinned), bot.id.clone(), bot.clone());
    let mut menu = ui::context_menu(app, &menu_key, r)
        .item(ui::item("Details", move |app, _| details::open(app, &edit, details::View::Profile)).icon(&icons::PENCIL))
        .item(
            ui::item(if bot.pinned { "Unpin" } else { "Pin" }, move |app, _| change(app, &pin.0, json!({ "pinned": pin.1 })))
                .icon(if bot.pinned { &icons::PIN_OFF } else { &icons::PIN }),
        );
    if unread {
        // The daemon stops at the last item there is.
        menu = menu.item(ui::item("Mark as read", move |app, _| change(app, &read, json!({ "readSequence": 9_007_199_254_740_991_i64 }))).icon(&icons::MAIL_OPEN));
    }
    menu.separator()
        .item(ui::item("Delete bot", move |app, _| delete::ask(app, &remove)).icon(&icons::TRASH_2).danger(true))
        .build(&t.kit, &mut ui.layer)
}
