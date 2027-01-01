//! The settings dialog (`SettingsDialog.tsx`): a rail of pages on the left and the page's grouped rows on the right.
//! Every choice saves as it is made, so there is no Save button.

use rune::{Current, El, Icon, ScrollSpec, col, row};
use rune_kit::{Dialog, DialogMetrics};

use super::{Section, close, controls, sections, servers};
use crate::app::App;
use crate::icons;
use crate::theme::{BODY, MICRO, RADIUS, RADIUS_LG, Theme, weight};
use crate::ui::{Size, Ui, glyph, icon_button, label};
use crate::ui::Scrolls as _;

const RAIL: f32 = 176.0;

const PAGES: [(Section, &str, &Icon); 6] = [
    (Section::General, "General", &icons::SLIDERS_HORIZONTAL),
    (Section::Appearance, "Appearance", &icons::PALETTE),
    (Section::Chats, "Chats", &icons::MESSAGE_SQUARE),
    (Section::Notifications, "Notifications", &icons::BELL),
    (Section::Servers, "Servers", &icons::SERVER),
    (Section::OpenIn, "Open in", &icons::SQUARE_ARROW_OUT_UP_RIGHT),
];

pub fn view(app: &App, ui: &mut Ui) {
    if app.settings.open_in.as_ref() != Some(&ui.window) {
        return;
    }
    let (w, h) = ui.size;
    // Nearly fills the window; the margin, less in a small one, shows it is a dialog.
    let margin = (w.min(h) * 0.05).clamp(16.0, 40.0);
    let (w, h) = (w - 2.0 * margin, h - 2.0 * margin);
    let t = ui.t.clone();
    let mut kit = t.kit.clone();
    kit.metrics.dialog = Some(DialogMetrics {
        radius: RADIUS_LG,
        fill: Some(t.popover),
        border_width: 1.0,
        border_color: Some(t.text.alpha(0.02)),
        ..DialogMetrics::kit(&t.kit)
    });
    controls::over(
        ui,
        |ui| layout(app, ui, w),
        |ui, body| {
            ui.dialog = true;
            Dialog::new("settings", "Settings")
                .header(false)
                .body_padded(false)
                .body_scrollable(false)
                .width(w)
                .height(h)
                .layer_margin(margin)
                .open(true)
                .on_close(close)
                .child(body)
                .build(&kit, &mut ui.layer);
        },
    );
}

fn layout(app: &App, ui: &mut Ui, w: f32) -> El {
    let t = ui.t.clone();
    let section = app.settings.section;
    let name = PAGES.iter().find(|p| p.0 == section).map_or("", |p| p.1);
    // From 576 the rail goes down the left; narrower, the pages are a row under "Settings".
    let wide = w >= 576.0;
    let pane = if wide { w - RAIL } else { w };
    let shut = icon_button(&icons::X, "Close settings").size(Size::Sm).on_press(close).build(&t).key("settings-close");
    let title = label(if wide { name } else { "Settings" }, weight(BODY, 600.0), t.text).role("heading").truncate().grow(1.0).shrink();
    let head = row().w_full().py(12.0).pr(12.0).pl(if wide { 32.0 } else { 28.0 }).gap(8.0).center_y().child(title).child(shut);
    let body = col()
        .key(format!("settings-page-{name}"))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().gap(24.0).px(if wide { 16.0 } else { 12.0 }).pt(if wide { 0.0 } else { 12.0 }).pb(16.0).children(page(app, ui, section, pane - 32.0 < 384.0)))
        .bar(&t);
    let nav = PAGES.iter().map(|&(id, name, icon)| tab(&t, id, name, icon, id == section, wide));
    if !wide {
        let nav = row().w_full().scroll_x().gap(4.0).px(18.0).pb(8.0).role("navigation").label("Settings sections").children(nav);
        return col().w_full().h_full().child(head).child(nav).child(crate::ui::hairline(&t)).child(body);
    }
    let nav = col().w_full().px(8.0).pb(8.0).gap(2.0).role("navigation").label("Settings sections").children(nav);
    let rail = col()
        .w(RAIL)
        .h_full()
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .child(row().px(12.0).pt(14.0).pb(4.0).child(label("Settings", MICRO.tracking(0.3), t.passive)))
        .child(nav);
    row().w_full().h_full().child(rail).child(col().grow(1.0).shrink().min_w(0.0).h_full().child(head).child(body))
}

fn tab(t: &Theme, id: Section, name: &str, icon: &'static Icon, on: bool, wide: bool) -> El {
    let ink = if on { t.text } else { t.muted };
    let mut b = row()
        .key(format!("settings-tab-{}", name.to_lowercase().replace(' ', "-")))
        .role("button")
        .label(name)
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(RADIUS)
        .hover(t.hover)
        .focusable(true)
        .child(glyph(icon, 16.0, ink))
        .child(label(name, BODY, ink).truncate())
        .on_press(move |app: &mut App| {
            if app.settings.section != id {
                app.settings.section = id;
                app.settings.servers.leave();
            }
        });
    if wide {
        b = b.w_full();
    }
    // The dialog lands on the current page, not on its close button.
    if on { b.fill(t.hover).current(Current::Page).autofocus() } else { b }
}

fn page(app: &App, ui: &mut Ui, section: Section, narrow: bool) -> Vec<El> {
    match section {
        Section::General => sections::general(app, ui, narrow),
        Section::Appearance => sections::appearance(app, ui, narrow),
        Section::Chats => sections::chats(app, ui, narrow),
        Section::Notifications => sections::notifications(app, ui, narrow),
        Section::Servers => servers::view(app, &ui.t.clone(), narrow),
        Section::OpenIn => sections::open_in(app, ui, narrow),
    }
}
