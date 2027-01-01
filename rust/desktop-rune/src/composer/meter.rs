//! How full a chat's context window is, as a ring with its details on hover (`ContextMeter.tsx`).

use std::f32::consts::{FRAC_PI_2, TAU};

use rune::{Color, El, LineCap, Path, Shape, Tx, col, el, row};
use rune_kit::{Placement, popover};

use super::choices::{Severity, context_reading, format_tokens, grouped};
use crate::app::App;
use crate::theme::{CONTROL, LABEL, RADIUS_LG, weight};
use crate::ui::{Ui, label};
use crate::wire::Usage;

/// None until the agent has reported a window.
pub fn view(app: &App, ui: &mut Ui, key: &str, usage: Option<&Usage>) -> Option<El> {
    let (fraction, severity) = context_reading(usage)?;
    let usage = usage?;
    let t = ui.t.clone();
    let percent = (fraction * 100.0).round();
    let (ink, words) = match severity {
        Severity::Normal => (t.brand, t.text),
        Severity::Warn => (t.in_review, t.in_review),
        Severity::Critical => (t.danger, t.danger),
    };
    let id = format!("{key}-context");
    if app.composer.meter.as_ref() == Some(&id) {
        ui.layer.push(popover::anchored(&t.kit, card(ui, usage, fraction, severity, ink, words), &id, Placement::Top, 6.0));
    }
    let own = id.clone();
    let (hover, focus) = (own.clone(), own);
    let point = |app: &mut App, own: &String, on: bool| {
        if on {
            app.composer.meter = Some(own.clone());
        } else if app.composer.meter.as_ref() == Some(own) {
            app.composer.meter = None;
        }
    };
    let exact = format!("{} / {} tokens ({percent}%)", grouped(usage.context_used), grouped(usage.context_window));
    Some(
        row()
            .key(id)
            .role("progressbar")
            .label(format!("Context window used: {exact}"))
            .size(28.0, 28.0)
            .center()
            .radius(14.0)
            .focusable(true)
            .on_hover_change(move |app: &mut App, on, _: &mut Tx| point(app, &hover, on))
            .on_focus_change(move |app: &mut App, on, _: &mut Tx| point(app, &focus, on))
            .child(ring(fraction, ink)),
    )
}

fn ring(fraction: f32, ink: Color) -> El {
    // A nearly empty conversation keeps a visible sliver; zero stays an empty track.
    let shown = if fraction > 0.0 { fraction.max(0.08) } else { 0.0 };
    let arc = |part: f32| Path::arc([10.0, 10.0], 7.5, -FRAC_PI_2, -FRAC_PI_2 + TAU * part);
    let mut shape = Shape::new().stroke_path(&arc(1.0), 2.5, LineCap::Butt, ink.alpha(0.22));
    if shown > 0.0 {
        shape = shape.stroke_path(&arc(shown), 2.5, LineCap::Round, ink);
    }
    el().size(20.0, 20.0).shape(shape).a11y_hidden()
}

fn card(ui: &Ui, usage: &Usage, fraction: f32, severity: Severity, ink: Color, words: Color) -> El {
    let t = &ui.t;
    let head = weight(CONTROL, 500.0);
    let mut card = col()
        .w(256.0)
        .px(12.0)
        .pt(10.0)
        .pb(12.0)
        .gap(8.0)
        .child(row().w_full().justify_between().child(label("Context window", head, t.text)).child(label(format!("{}%", (fraction * 100.0).round()), head, words)))
        .child(el().w_full().h(4.0).radius(2.0).fill(t.text.alpha(0.10)).child(el().w(232.0 * fraction).h(4.0).radius(2.0).fill(ink)))
        .child(label(format!("{} / {} tokens", format_tokens(usage.context_used), format_tokens(usage.context_window)), LABEL, t.muted));
    let warning = match severity {
        Severity::Normal => None,
        Severity::Warn => Some("Room is running low. A long task may not fit."),
        Severity::Critical => Some("The next turn may not fit. Starting a new chat will reclaim room."),
    };
    if let Some(s) = warning {
        card = card.child(label(s, LABEL, words).wrap());
    }
    popover::raised(&t.kit, card, RADIUS_LG).inert()
}
