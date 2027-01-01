//! The agents' usage limits above the footer (`UsageMeters.tsx`).

use std::f32::consts::PI;

use rune::{Color, Cx, El, col, el, row};

use super::usage::{self, Group, Severity, Shown, Window};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, Theme};
use crate::ui::{self, Size, Ui, icon_button};

pub const OPEN: &str = "orc.usage-open";

fn number(t: &Theme, used: f64) -> Color {
    match usage::severity(used) {
        Severity::Normal => t.text,
        Severity::Warn => t.in_review,
        Severity::Critical => t.danger,
    }
}

/// Each limit as a percent, the time until it resets and a thin bar. One agent is named in the header; two get a line each.
/// Folded, one line stays with the percent of the limit closest to running out.
pub fn view(app: &App, cx: &mut Cx<App>, ui: &Ui) -> El {
    let t = &ui.t;
    let u = &app.sidebar.usage;
    let now = cx.unix_ms();
    // The countdowns move on.
    cx.wake_at_unix(now + 30_000);
    let open = app.sidebar.usage_open;
    let hot = app.sidebar.is_hot("usage");
    let groups = usage::groups(u.accounts.as_deref(), u.error.as_deref());
    let only = if let [one] = &groups[..] { Some(one) } else { None };

    let ink = if hot { t.text } else { t.muted };
    let mut head = row()
        .role("button")
        .label("Usage")
        .help(if open { "Hide usage" } else { "Show usage" })
        .expanded(open)
        .w_full()
        .h(32.0)
        .gap(6.0)
        .center_y()
        .pl(12.0)
        .pr(if open { 36.0 } else { 12.0 })
        .child(ui::glyph(&icons::CHEVRON_RIGHT, 12.0, ink).rotate(if open { PI / 2.0 } else { 0.0 }))
        .child(ui::label("Usage", CAPTION, ink))
        .on_press(|app: &mut App| {
            app.sidebar.usage_open = !app.sidebar.usage_open;
            app.prefs.set(OPEN, app.sidebar.usage_open);
        });
    if hot {
        head = head.fill(t.hover);
    }
    if let Some(g) = only.filter(|g| matches!(g.shown, Shown::Limits { .. })) {
        head = head.child(ui::label(&g.name, CAPTION, t.passive).truncate().shrink()).children(stale(t, g));
    }
    if let Some((agent, w)) = usage::fullest(&groups).filter(|_| !open) {
        let name = if only.is_some() { w.label.clone() } else { format!("{agent} · {}", w.label) };
        let p = usage::percent(w.used_percent);
        let short = ui::label(format!("{p}%"), CAPTION, number(t, w.used_percent)).label(format!("{p}% of {name} used")).help(format!("{name} used"));
        head = head.child(ui::space()).child(short);
    }
    let mut top = col().w_full().child(super::rows::inner_ring(head, t).key("usage-toggle"));
    if open {
        // The app's own spinner stands in for the turning arrows.
        let button = if u.refreshing {
            row().size(24.0, 24.0).center().child(ui::spinner(t, 14.0, t.muted)).label("Refresh usage")
        } else {
            icon_button(&icons::REFRESH_CW, "Refresh usage").size(Size::Xs).on_press(|app: &mut App| usage::load(app, true)).build(t).key("usage-refresh")
        };
        top = top.child(super::rows::over_right(vec![button]));
    }
    let mut section = col().role("region").label("Usage").w_full().child(ui::hairline(t)).child(super::rows::hot_row("usage".into(), top));
    if open {
        let mut body = col().w_full().gap(12.0).px(12.0).pt(4.0).pb(10.0);
        for g in &groups {
            let mut part = col().w_full();
            if only.is_none() {
                part = part.child(row().gap(6.0).center_y().mb(4.0).child(ui::label(&g.name, CAPTION, t.passive).truncate().shrink()).children(stale(t, g)));
            }
            body = body.child(part.child(limits(t, g, now)));
        }
        section = section.child(body);
    }
    section
}

/// Marks limits from an earlier reading; the tooltip says why.
fn stale(t: &Theme, g: &Group) -> Option<El> {
    let Shown::Limits { stale: Some(why), .. } = &g.shown else { return None };
    Some(row().role("img").label(why).help(why).child(ui::glyph(&icons::CIRCLE_ALERT, 12.0, t.in_review)))
}

fn limits(t: &Theme, g: &Group, now: i64) -> El {
    match &g.shown {
        Shown::Loading => ui::label("Checking limits…", CAPTION, t.passive).truncate(),
        Shown::Message { text, detail } => {
            let e = ui::label(*text, CAPTION, t.passive).truncate();
            detail.iter().fold(e, El::help)
        }
        Shown::Limits { windows, .. } => col().role("list").w_full().gap(8.0).children(windows.iter().map(|w| limit(t, w, now)).collect::<Vec<_>>()),
    }
}

fn limit(t: &Theme, w: &Window, now: i64) -> El {
    let p = usage::percent(w.used_percent);
    let left = usage::countdown(w.resets_at.as_deref(), now);
    let bar = match usage::severity(w.used_percent) {
        Severity::Normal => t.brand,
        _ => number(t, w.used_percent),
    };
    let mut line = row()
        .w_full()
        .center_y()
        .child(ui::label(&w.label, CAPTION, t.muted).truncate().shrink().grow(1.0))
        .child(ui::label(format!("{p}%"), CAPTION, number(t, w.used_percent)).ml(8.0));
    if let Some(left) = &left {
        line = line.child(ui::label(format!(" · {left}"), CAPTION, t.passive));
    }
    let track = row()
        .role("progressbar")
        .label(format!("{} used", w.label))
        .range_value(f64::from(p), 0.0, 100.0)
        .a11y_value(left.as_ref().map_or_else(|| format!("{p}%"), |l| format!("{p}%, resets in {l}")))
        .w_full()
        .h(4.0)
        .mt(4.0)
        .radius(2.0)
        .fill(t.text.alpha(0.1))
        .child(el().h(4.0).radius(2.0).fill(bar).w_frac(w.used_percent.clamp(0.0, 100.0) as f32 / 100.0));
    let e = col().role("listitem").w_full().child(line).child(track);
    let resets = left.and_then(|_| usage::reset_time(w.resets_at.as_deref()?, now));
    resets.into_iter().fold(e, |e, at| e.help(format!("Resets {at}")))
}
