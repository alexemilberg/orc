//! The window's title bar and border (`WindowFrame.tsx`). Kept open, or hidden above the window until the pointer
//! reaches the top edge; it then slides in and pushes the page down.

use std::collections::HashMap;
use std::time::Duration;

use rune::{Curve, Cx, Easing, El, Icon, Tx, col, el, row};

use super::closing;
use crate::app::App;
use crate::icons;
use crate::prefs::Prefs;
use crate::theme::{CONTROL, RADIUS, caption_close, weight};
use crate::ui::{self, Ui};

pub const HEIGHT: f32 = 36.0;
const KEEP: &str = "orc.titlebar-open";
/// How deep the edge that brings it in is. Windows keeps the top 4 for resizing and tells the app nothing there.
const EDGE: f32 = if cfg!(windows) { 8.0 } else { 4.0 };
/// How long the pointer may stray before it hides.
const STRAY: Duration = Duration::from_millis(120);
const MAC_TRAFFIC_LIGHTS: f32 = 78.0;
const SLIDE: Curve = Curve::tween(0.28, Easing::cubic(0.23, 1.0, 0.32, 1.0));

pub struct State {
    keep: bool,
    /// The windows whose bar the pointer brought in.
    peeking: HashMap<String, bool>,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self { keep: prefs.get(KEEP).unwrap_or(false), peeking: HashMap::new() }
    }

    pub fn forget(&mut self, window: &str) {
        self.peeking.remove(window);
    }
}

fn is_shown(app: &App, window: &str) -> bool {
    let bars = &app.platform.titlebar;
    cfg!(target_os = "macos") || bars.keep || bars.peeking.get(window) == Some(&true)
}

/// The bar at a window's top, which drags it.
pub fn titlebar(app: &App, cx: &mut Cx<App>, ui: &mut Ui) -> El {
    let t = &ui.t;
    let shown = is_shown(app, &ui.window);
    // A pinned layer over the bar would take its presses, so the title is drawn inert.
    let title = row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().inert().child(ui::label("orc", weight(CONTROL, 500.0), t.text));
    let mut bar = row().key("titlebar").w_full().h(HEIGHT - 1.0).fill(t.sidebar).window_drag_thresholded().child(title);
    if cfg!(target_os = "macos") {
        bar = bar.pl(MAC_TRAFFIC_LIGHTS);
    }
    bar = bar.child(ui::space());
    if !cfg!(target_os = "macos") {
        let keep = app.platform.titlebar.keep;
        let zoomed = cx.is_maximized();
        let (pin, pin_label) = if keep { (&icons::PANEL_TOP_CLOSE, "Hide title bar") } else { (&icons::PANEL_TOP, "Keep title bar open") };
        let (zoom, zoom_label) = if zoomed { (&icons::COPY, "Restore") } else { (&icons::SQUARE, "Maximize") };
        bar = bar.child(
            row()
                .role("group")
                .label("Window")
                .h_full()
                .no_window_drag()
                .child(caption(ui, pin, 14.0, "window-keep-titlebar", pin_label, toggle_keep))
                .child(caption(ui, &icons::MINUS, 14.0, "window-minimize", "Minimize", |_, tx| tx.minimize()))
                .child(caption(ui, zoom, 12.0, "window-maximize", zoom_label, |_, tx| tx.toggle_maximized()))
                .child(caption(ui, &icons::X, 14.0, "window-close", "Close", closing::close_window)),
        );
    }
    let whole = col().w_full().h(HEIGHT).child(bar).child(ui::hairline(t));
    let whole = if shown { whole } else { whole.inert() };
    let height = if shown { HEIGHT } else { 0.0 };
    let slot = || el().w_full().animated_changes().animated_height(height, SLIDE);
    // It hangs from the slot's lower edge, so it comes down from above the window.
    let slide = slot().clip_rounded(0.0).child(whole.pin(Some(0.0), None, Some(0.0), Some(0.0)));
    let mut edge = el().key("titlebar-edge").pin(Some(0.0), Some(0.0), Some(0.0), None).child(slide);
    if !cfg!(target_os = "macos") {
        // The bar lies in what watches the pointer: a strip over the bar would take the hover from its buttons.
        let window = ui.window.clone();
        edge = edge
            .h(if shown { HEIGHT } else { EDGE })
            .on_hover_change(move |app: &mut App, over, _: &mut Tx| peek(app, &window, over))
            .hover_delays(Duration::ZERO, STRAY);
    }
    ui.layer.push(edge);
    // Its room in the page, which it pushes down.
    slot()
}

fn caption(ui: &Ui, icon: &'static Icon, size: f32, key: &str, label: &str, act: fn(&mut App, &mut Tx)) -> El {
    let t = &ui.t;
    let (hover, press, ink) = if label == "Close" {
        let (hover, press) = caption_close();
        (hover, press, rune::Color::WHITE)
    } else {
        (t.text.alpha(0.08), t.text.alpha(0.12), t.text)
    };
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .w(46.0)
        .h_full()
        .center()
        .hover(hover)
        .press_fill(press)
        .hover_group()
        .cursor(rune::Cursor::Default)
        .on_press(act)
        .child(ui::glyph(icon, size, t.muted).group_color(ink))
}

fn toggle_keep(app: &mut App, _: &mut Tx) {
    let keep = !app.platform.titlebar.keep;
    app.platform.titlebar.keep = keep;
    app.prefs.set(KEEP, keep);
}

fn peek(app: &mut App, window: &str, over: bool) {
    app.platform.titlebar.peeking.insert(window.to_owned(), over);
}

/// The hairline around a window that is not maximized. macOS draws its own.
pub fn border(cx: &Cx<App>, ui: &mut Ui) {
    if cfg!(target_os = "macos") || cx.is_maximized() || cx.is_full_screen() {
        return;
    }
    let ring = el().key("window-border").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert().radius(RADIUS).border(1.0, ui.t.text.alpha(0.24));
    ui.layer.push(ring);
}
