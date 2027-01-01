//! A hidden panel slides in over the page when the pointer reaches the window edge it lives on, and out again once the
//! pointer has left it (`lib/edge-peek.ts`, `components/EdgePeek.ts`): the sidebar on the left, a chat's details or a
//! bot's activity on the right.

use std::collections::HashMap;
use std::time::Instant;

use rune::{Anim, Curve, Easing, El, PointerEvent, Tx, el};

use crate::app::App;
use crate::{bots, inspector, platform, sidebar};
use crate::theme::Theme;

/// How long the pointer may stray from the panel before it hides.
const CLOSE_MS: u64 = 120;
/// The same while it is out of the window past the edge: a quick swipe overshoots.
const OUTSIDE_MS: u64 = 1500;
/// How often to ask where the pointer is meanwhile.
const FOLLOW_MS: u64 = 100;
/// The pointer leaving from this close to the edge has left through it.
const NEAR: f32 = 10.0;
/// How far past the edge a hidden panel waits, so that its shadow does not show.
const PAST: f32 = 16.0;
/// `duration-panel`, `ease-out`.
const SLIDE: Curve = Curve::tween(0.28, Easing::cubic(0.23, 1.0, 0.32, 1.0));

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    Left,
    Right,
}

#[derive(Default)]
struct Peek {
    shown: bool,
    /// It has peeked since it was hidden, so it stays to slide out and back.
    mounted: bool,
    at_edge: bool,
    over: bool,
    trail: Trail,
    /// The newest leave; an older one's timer does nothing.
    leave: u64,
}

/// How far from the edge the pointer last was, and before that.
#[derive(Clone, Copy)]
struct Trail {
    before: f32,
    last: f32,
}

impl Default for Trail {
    fn default() -> Self {
        Self { before: f32::MAX, last: f32::MAX }
    }
}

impl Trail {
    fn moved(&mut self, gap: f32) {
        (self.before, self.last) = (self.last, gap);
    }

    /// Whether a pointer that is gone seems to have gone out past the edge: from right beside it, or so fast that its
    /// next step would have crossed it. Only for where the system does not tell (`is_past`).
    fn went_past(self) -> bool {
        self.last <= NEAR || (self.before < f32::MAX && self.last - (self.before - self.last) * 1.5 <= 0.0)
    }
}

/// By window and side.
#[derive(Default)]
pub struct State(HashMap<(String, Side), Peek>);

fn at<'a>(app: &'a mut App, side: Side, window: &str) -> &'a mut Peek {
    app.peek.0.entry((window.to_owned(), side)).or_default()
}

fn get<'a>(app: &'a App, side: Side, window: &str) -> Option<&'a Peek> {
    app.peek.0.get(&(window.to_owned(), side))
}

pub fn shown(app: &App, side: Side, window: &str) -> bool {
    get(app, side, window).is_some_and(|p| p.shown)
}

/// Whether the panel is to be drawn, in view or waiting past its edge.
pub fn mounted(app: &App, side: Side, window: &str) -> bool {
    get(app, side, window).is_some_and(|p| p.mounted)
}

/// Ends every peek on a side: its panel was put in its place, or taken away.
pub fn clear(app: &mut App, side: Side) {
    for ((_, of), p) in &mut app.peek.0 {
        if *of == side {
            *p = Peek { leave: p.leave + 1, ..Peek::default() };
        }
    }
}

fn follow(app: &mut App, side: Side, window: &str, e: PointerEvent) {
    at(app, side, window).trail.moved(match side {
        Side::Left => e.window_x,
        Side::Right => e.w - e.x,
    });
}

/// The page beside a hidden panel, whose outer side is the window's. The pointer leaving the window through there
/// peeks too: a quick swipe lands on no strip.
pub fn anchor(page: El, side: Side, window: &str) -> El {
    let (own, gone) = (window.to_owned(), window.to_owned());
    page.on_pointer_move_local(move |app: &mut App, e: PointerEvent, tx: &mut Tx| {
        follow(app, side, &own, e);
        tx.live_only();
    })
    .on_hover_change(move |app: &mut App, on, _| {
        if on {
            return;
        }
        let guess = at(app, side, &gone).trail.went_past();
        if !at(app, side, &gone).shown && is_past(app, side, &gone).unwrap_or(guess) {
            show(app, side, &gone);
            left(app, side, &gone);
        }
        // Not as it enters: its first move is heard before that.
        at(app, side, &gone).trail = Trail::default();
    })
}

/// The strip that watches for the pointer; pin it against the edge. It takes no press from what lies under it.
pub fn band(side: Side, window: &str) -> El {
    let (own, crossed) = (window.to_owned(), window.to_owned());
    el().on_pointer_move_local(move |app: &mut App, e: PointerEvent, tx: &mut Tx| {
        at(app, side, &own).trail.moved(0.0);
        if e.pressing || at(app, side, &own).shown {
            tx.live_only();
        } else {
            show(app, side, &own);
        }
    })
    .on_hover_change(move |app: &mut App, on, _| {
        at(app, side, &crossed).at_edge = on;
        if !on {
            left(app, side, &crossed);
        }
    })
}

/// The panel, `width` wide, over the page or waiting past its edge; `top` is where it starts.
pub fn overlay(app: &App, t: &Theme, side: Side, window: &str, width: f32, top: f32, panel: El) -> El {
    let shown = shown(app, side, window);
    let (own, crossed) = (window.to_owned(), window.to_owned());
    let (left_at, right_at, away) = match side {
        Side::Left => (Some(0.0), None, -width - PAST),
        Side::Right => (None, Some(0.0), width + PAST),
    };
    let e = el()
        .key(match side {
            Side::Left => "peek-left",
            Side::Right => "peek-right",
        })
        .w(width)
        .pin(left_at, Some(top), right_at, Some(0.0))
        .shadow(4.0, 12.0, if t.dark { rune::Color::BLACK.alpha(0.14) } else { t.text.alpha(0.05) })
        // Only the slide moves; the panel's size and what it holds change at once.
        .animated_changes()
        .frame_motion(Anim::INSTANT)
        .instant_entrances()
        .offset(if shown { 0.0 } else { away }, 0.0)
        .offset_motion(SLIDE)
        .on_pointer_move_local(move |app: &mut App, e: PointerEvent, tx: &mut Tx| {
            follow(app, side, &own, e);
            tx.live_only();
        })
        .on_hover_change(move |app: &mut App, on, _| {
            at(app, side, &crossed).over = on;
            if !on {
                left(app, side, &crossed);
            }
        })
        .child(panel.w_full().h_full().instant_changes());
    if shown { e } else { e.inert() }
}

/// Something it may have opened is up, or a panel's width is being set.
fn busy(app: &App) -> bool {
    app.menu().is_some() || app.dialog_open.get() || sidebar::busy(app) || inspector::resizing(app)
}

fn show(app: &mut App, side: Side, window: &str) {
    if busy(app) {
        return;
    }
    at(app, side, window).mounted = true;
    let window = window.to_owned();
    // Drawn past the edge first, so it slides in from there.
    app.after(1, move |app, tx| {
        let p = at(app, side, &window);
        if p.mounted && !p.shown {
            p.shown = true;
            // Rune lands at once what no press or move brought about.
            tx.animated();
            match side {
                Side::Left => sidebar::noticed(app, tx),
                Side::Right => bots::activity_shown(app),
            }
        }
    });
}

/// Whether the pointer is out of the window past the edge, alongside it; None where the system does not tell.
fn is_past(app: &App, side: Side, window: &str) -> Option<bool> {
    let (at, size) = platform::pointer_in_window(app, window)?;
    Some(beyond(side, at, size))
}

fn beyond(side: Side, (x, y): (i32, i32), (w, h): (i32, i32)) -> bool {
    (0..h).contains(&y) && if side == Side::Left { x < 0 } else { x >= w }
}

fn left(app: &mut App, side: Side, window: &str) {
    let p = at(app, side, window);
    p.leave += 1;
    let (leave, guess) = (p.leave, p.trail.went_past());
    if p.mounted {
        follow_out(app, side, window, leave, guess, Instant::now());
    }
}

/// Hides the panel shortly after the pointer left it, but not while it is past the edge, for as long as that may be;
/// `since` is when it left.
fn follow_out(app: &mut App, side: Side, window: &str, leave: u64, guess: bool, since: Instant) {
    let past = is_past(app, side, window).unwrap_or(guess);
    let gone = move || u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX);
    let wait = if past { OUTSIDE_MS.saturating_sub(gone()).clamp(1, FOLLOW_MS) } else { CLOSE_MS };
    let window = window.to_owned();
    app.after(wait, move |app, tx| {
        let now = is_past(app, side, &window).unwrap_or(guess);
        if at(app, side, &window).leave != leave {
            tx.live_only();
        } else if gone() >= OUTSIDE_MS || !(past || now) {
            hide(app, side, &window, leave, tx);
        } else {
            tx.live_only();
            follow_out(app, side, &window, leave, guess, since);
        }
    });
}

fn hide(app: &mut App, side: Side, window: &str, leave: u64, tx: &mut Tx) {
    let p = at(app, side, window);
    if leave != p.leave || p.at_edge || p.over || !p.shown {
        return;
    }
    if busy(app) {
        let window = window.to_owned();
        app.after(CLOSE_MS, move |app, tx| hide(app, side, &window, leave, tx));
    } else {
        at(app, side, window).shown = false;
        tx.animated();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(gaps: &[f32]) -> bool {
        let mut t = Trail::default();
        gaps.iter().for_each(|g| t.moved(*g));
        t.went_past()
    }

    #[test]
    fn out_past_the_edge_is_alongside_it() {
        let size = (1000, 600);
        assert!(beyond(Side::Left, (-1, 300), size) && beyond(Side::Right, (1000, 300), size));
        assert!(!beyond(Side::Left, (0, 300), size) && !beyond(Side::Right, (999, 300), size), "still in the window");
        assert!(!beyond(Side::Left, (1000, 300), size), "out of the other side");
        assert!(!beyond(Side::Left, (-5, 600), size) && !beyond(Side::Left, (-5, -1), size), "below and above it");
    }

    #[test]
    fn a_swipe_out_through_the_side_counts_as_reaching_its_edge() {
        assert!(past(&[3.0]), "from beside the edge");
        assert!(past(&[300.0, 120.0]), "a fast swipe");
        assert!(!past(&[120.0]), "one place tells no direction");
        assert!(!past(&[125.0, 120.0]), "too slow to have got there");
        assert!(!past(&[120.0, 300.0]), "going the other way");
        assert!(!past(&[]));
    }
}
