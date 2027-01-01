//! The board's lanes, and dragging cards between them.

use rune::{Align, Cx, DragPayload, El, Icon, PayloadHover, PointerEvent, ScrollSpec, Tx, col, el, row};

use super::ideas::Lane;
use super::lanes::{Card, lanes};
use super::{Drop, card, cards, clean_up, dialog, move_to, time, toggle_wont_do};
use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, LABEL, RADIUS_LG, Theme, weight};
use crate::ui::{self, Size, Ui, glyph, icon_button, label};
use crate::wire::ProjectSummary;
use crate::ui::Scrolls as _;

/// What a drag carries: the card's key.
struct Dragged(String);

/// A project's name, and with several daemons the one it is on.
pub fn project_label(app: &App, p: &ProjectSummary) -> String {
    match app.data.daemon_label(&p.id) {
        Some(host) => format!("{} on {host}", p.name),
        None => p.name.clone(),
    }
}

pub fn page(app: &App, _cx: &mut Cx<App>, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let now = time::now_ms();
    let [waiting, started, done, wont_do] = lanes(&app.board.ideas, &app.data.sessions, now);
    // The three columns share the page up to a readable card width; it scrolls sideways when narrow.
    let column = |e: El| col().w(0.0).grow(1.0).min_w(280.0).max_w(480.0).h_full().gap(10.0).child(e);
    let ideas = ideas_lane(app, ui, &waiting, now);
    let begun = lane(app, ui, Lane::Started, &started, now);
    let finished = lane(app, ui, Lane::Done, &done, now);
    let aside = lane(app, ui, Lane::WontDo, &wont_do, now);
    let columns = row()
        .grow(1.0)
        .min_w(880.0)
        .h_full()
        .padding(10.0)
        .gap(10.0)
        .children([column(ideas).key("column-ideas"), column(begun).key("column-started"), column(finished).key("column-done").child(aside)]);
    ui::fill_page(app, ui, "Board", vec![], row().w_full().h_full().scroll_x().child(columns).bar_x(&t))
}

fn face(t: &Theme, lane: Lane) -> (&'static str, &'static Icon, rune::Color) {
    match lane {
        Lane::Ideas => ("Ideas", &icons::LIGHTBULB, t.in_review),
        Lane::Started => ("Started", &icons::CIRCLE_PLAY, t.working),
        Lane::Done => ("Done", &icons::CIRCLE_CHECK, t.ready),
        Lane::WontDo => ("Won't do", &icons::BAN, t.muted),
    }
}

fn empty(t: &Theme, what: &str) -> El {
    label(what, LABEL, t.muted).wrap().align(Align::Center).w_full().px(24.0).py(32.0)
}

fn drop_hint(t: &Theme, what: &str) -> El {
    row().key("drop-hint").w_full().h(56.0).center().radius(RADIUS_LG).border(1.0, t.ring).border_dash(4.0, 3.0).child(label(what, LABEL, t.muted))
}

// ── Dragging ──

fn draggable(app: &App, e: El, card: Card) -> El {
    let starting = matches!(card, Card::Idea(i) if app.board.starting.contains(&i.id));
    if starting || !card.movable() {
        return e;
    }
    let key = card.key();
    let dragging = app.board.dragged.as_ref() == Some(&key);
    let own = key.clone();
    let e = e
        .on_drag_payload(move |_: &App| Some(DragPayload::new(Dragged(own.clone()))))
        .on_payload_drag_start(move |app: &mut App, _, _| app.board.dragged = Some(key.clone()))
        .on_payload_drag_end(|app: &mut App, _, _| (app.board.dragged, app.board.drop) = (None, None));
    if dragging { e.opacity(0.5) } else { e }
}

/// Takes dragged cards that may go to `lane`; `at` says where a point on `e` would put them.
fn drops(e: El, lane: Lane, at: impl Fn(PointerEvent) -> Drop + 'static) -> El {
    e.accepts_payload(move |app: &App, p: &DragPayload| p.downcast_ref::<Dragged>().and_then(|d| card(app, &d.0)).is_some_and(|c| c.can_drop(lane)))
        .on_payload_hover(move |app: &mut App, hover: &PayloadHover, _| match hover.point() {
            Some(point) => app.board.drop = Some(at(point)),
            None => {
                app.board.drop.take_if(|d| d.lane == lane);
            }
        })
        .on_payload_drop(move |app: &mut App, p: &DragPayload, _, tx: &mut Tx| {
            let to = app.board.drop.take().filter(|d| d.lane == lane).unwrap_or(Drop { lane, before: None });
            app.board.dragged = None;
            if let Some(d) = p.downcast_ref::<Dragged>() {
                move_to(app, &d.0, to, tx);
            }
        })
}

// ── Lanes ──

/// A sunken tray with a header (icon, name, count) over its cards.
struct Tray {
    lane: Lane,
    count: usize,
    targeted: bool,
    /// At the header's end.
    action: Option<El>,
    /// Folded down to its header, which still takes drops; the words say what one does.
    fold: Option<(bool, &'static str)>,
}

impl Tray {
    fn build(self, t: &Theme, cards: Vec<El>) -> El {
        let (name, icon, tone) = face(t, self.lane);
        let closed = self.fold.is_some_and(|(open, _)| !open);
        let mut head = row()
            .w_full()
            .h(44.0)
            .pl(14.0)
            .pr(8.0)
            .gap(8.0)
            .center_y()
            .child(glyph(icon, 14.0, tone))
            .child(label(name, weight(CONTROL, 600.0), t.text).role("heading"))
            .child(label(self.count.to_string(), LABEL, t.muted))
            .child(ui::space());
        if let Some((open, hint)) = self.fold {
            if self.targeted && closed {
                head = head.child(label(hint, LABEL, t.muted).truncate());
            }
            head = head
                .key("fold")
                .label(name)
                .pr(14.0)
                .radius(RADIUS_LG)
                .focusable(true)
                .expanded(open)
                .on_press(toggle_wont_do)
                .child(glyph(&icons::CHEVRON_DOWN, 14.0, t.muted).rotate(if open { 0.0 } else { std::f32::consts::PI }));
        }
        head = head.children(self.action);
        let mut tray = col().key(format!("lane-{name}")).role("group").label(name).w_full().radius(RADIUS_LG).clip_rounded(RADIUS_LG).fill(if self.targeted { t.active } else { t.sidebar }).child(head);
        if closed {
            return if self.targeted { tray.border(1.0, t.ring) } else { tray };
        }
        let list = col().key("cards").w_full().grow(1.0).shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
        tray = tray.grow(1.0).shrink().min_h(0.0);
        tray.child(list.child(col().w_full().px(8.0).pb(8.0).gap(8.0).children(cards)).bar(t))
    }
}

fn ideas_lane(app: &App, ui: &mut Ui, waiting: &[Card], now: i64) -> El {
    let t = ui.t.clone();
    let line = || el().key("drop-line").w_full().h(2.0).mt(-5.0).mb(-5.0).radius(1.0).fill(t.ring);
    let target = app.board.drop.as_ref().filter(|d| d.lane == Lane::Ideas);
    let dragged = app.board.dragged.as_deref();
    let mut list = Vec::new();
    if waiting.is_empty() {
        list.push(empty(&t, "No ideas yet. Press + to write one down."));
    }
    let id = |c: &Card| match c {
        Card::Idea(i) => i.id.clone(),
        Card::Chat(s, _) => s.id.clone(),
    };
    for (n, c) in waiting.iter().enumerate() {
        let (own, next) = (id(c), waiting.get(n + 1).map(id));
        if target.is_some_and(|d| d.before.as_ref() == Some(&own)) && dragged != Some(&c.key()) {
            list.push(line());
        }
        let e = cards::view(app, ui, *c, now);
        // The upper half drops in front of this card, the lower half after it.
        list.push(drops(draggable(app, e, *c), Lane::Ideas, move |p| Drop {
            lane: Lane::Ideas,
            before: if p.y < p.h / 2.0 { Some(own.clone()) } else { next.clone() },
        }));
    }
    if target.is_some_and(|d| d.before.is_none()) && dragged != waiting.last().map(Card::key).as_deref() {
        list.push(line());
    }
    let add = icon_button(&icons::PLUS, "New idea").size(Size::Xs).on_press(dialog::new_idea).build(&t).key("new-idea");
    let tray = Tray { lane: Lane::Ideas, count: waiting.len(), targeted: false, action: Some(add), fold: None }.build(&t, list);
    drops(tray, Lane::Ideas, |_| Drop { lane: Lane::Ideas, before: None })
}

fn lane(app: &App, ui: &mut Ui, lane: Lane, held: &[Card], now: i64) -> El {
    let t = ui.t.clone();
    let targeted = app.board.drop.as_ref().is_some_and(|d| d.lane == lane);
    let chat = app.board.dragged.as_ref().is_some_and(|k| k.starts_with("chat:"));
    // What a drop does, for a chat and for an idea, and what the lane says while it is empty.
    let (for_chat, for_idea, none) = match lane {
        Lane::Done => ("Drop to mark done (ends later)", "Drop to mark done", "Nothing done yet."),
        Lane::WontDo => ("Drop to archive (keeps the worktree)", "Drop to set aside", "Ideas you drop and chats you archive land here."),
        _ => ("Drop to reopen", "Drop to start a chat", "No open chats. Drag an idea here, or press its Start button, to start one."),
    };
    let mut list = Vec::new();
    if targeted {
        list.push(drop_hint(&t, if chat { for_chat } else { for_idea }));
    } else if held.is_empty() {
        list.push(empty(&t, none));
    }
    for c in held {
        let e = cards::view(app, ui, *c, now);
        list.push(draggable(app, e, *c));
    }
    let fold = (lane == Lane::WontDo).then_some((app.board.wont_do_open, if chat { "Drop to archive" } else { "Drop to set aside" }));
    let action = if lane == Lane::Done { clean_up::lane_button(&t, held) } else { None };
    let tray = Tray { lane, count: held.len(), targeted, action, fold }.build(&t, list);
    drops(tray, lane, move |_| Drop { lane, before: None })
}
