//! The settings dialog (`SettingsDialog.tsx`): a rail of pages on the left and the page's grouped rows on the right.
//! Every choice saves as it is made, so there is no Save button.

use rune::{Current, El, Icon, ScrollSpec, TextStyle, Tx, col, row};
use rune_kit::{Dialog, DialogMetrics};

use super::{Section, chats, close, controls, look, projects, sections, servers, turn_to};
use crate::app::App;
use crate::icons;
use crate::platform;
use crate::theme::{CONTROL, HEADING, LABEL, RADIUS, RADIUS_LG, Theme, weight};
use crate::ui::{Size, Ui, glyph, hairline, icon_button, label};
use crate::ui::Scrolls as _;

const RAIL: f32 = 200.0;
/// The same size for every page, as wide as its rows read well; a small window it nearly fills.
const SIZE: (f32, f32) = (960.0, 736.0);
/// From here the pages are a rail down the left; narrower, a row under "Settings".
const WIDE: f32 = 576.0;
const TITLE: TextStyle = TextStyle { weight: 600.0, ..HEADING };

type PageTab = (Section, &'static str, &'static Icon);

/// The app itself first, then the work done in it.
const PAGES: [[PageTab; 4]; 2] = [
    [
        (Section::General, "General", &icons::SLIDERS_HORIZONTAL),
        (Section::Appearance, "Appearance", &icons::PALETTE),
        (Section::Notifications, "Notifications", &icons::BELL),
        (Section::Shortcuts, "Shortcuts", &icons::KEYBOARD),
    ],
    [
        (Section::Chats, "Chats", &icons::MESSAGE_SQUARE),
        (Section::Projects, "Projects", &icons::FOLDER),
        (Section::OpenIn, "Open in", &icons::SQUARE_ARROW_OUT_UP_RIGHT),
        (Section::Servers, "Servers", &icons::SERVER),
    ],
];

fn name_of(section: Section) -> &'static str {
    PAGES.iter().flatten().find(|p| p.0 == section).map_or("", |p| p.1)
}

fn tab_key(section: Section) -> String {
    format!("settings-tab-{}", name_of(section).to_lowercase().replace(' ', "-"))
}

/// In a small window the pages are a strip that scrolls.
pub fn reveal_tab(app: &App, tx: &mut Tx) {
    tx.scroll_into_view(tab_key(app.settings.section));
}

pub fn view(app: &App, ui: &mut Ui) {
    if app.settings.open_in.as_ref() != Some(&ui.window) {
        return;
    }
    let (w, h) = ((ui.size.0 - 32.0).min(SIZE.0), (ui.size.1 - 32.0).min(SIZE.1));
    let t = ui.t.clone();
    let mut kit = t.kit.clone();
    kit.metrics.dialog = Some(DialogMetrics {
        radius: RADIUS_LG,
        // The page's own surface, so that the groups stand one step off it as cards.
        fill: Some(t.background),
        border_width: 1.0,
        border_color: Some(t.border),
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
                .layer_margin(16.0)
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
    let name = name_of(section);
    let wide = w >= WIDE;
    let side = if wide { 32.0 } else { 12.0 };
    let width = (if wide { w - RAIL } else { w }) - 2.0 * side;
    let shut = icon_button(&icons::X, "Close settings").size(Size::Sm).on_press(close).build(&t).key("settings-close");
    let title = label(if wide { name } else { "Settings" }, TITLE, t.text).role("heading").truncate().grow(1.0).shrink();
    let head = row().w_full().pt(if wide { 20.0 } else { 12.0 }).pb(if wide { 16.0 } else { 12.0 }).pr(if wide { 20.0 } else { 12.0 }).pl(side + 16.0);
    let head = head.gap(8.0).center_y().child(title).child(shut);
    let rows = col().w_full().gap(28.0).px(side).pt(if wide { 4.0 } else { 12.0 }).pb(if wide { 32.0 } else { 16.0 }).children(page(app, ui, section, width));
    let body = col().key(format!("settings-page-{name}")).w_full().grow(1.0).shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(rows).bar(&t);
    let tabs = |group: &[PageTab]| group.iter().map(|&(id, name, icon)| tab(&t, id, name, icon, id == section, wide)).collect::<Vec<_>>();
    if !wide {
        let nav = row().w_full().scroll_x().gap(4.0).px(18.0).pb(8.0).role("navigation").label("Settings sections").children(PAGES.iter().flat_map(|g| tabs(g)));
        return col().w_full().h_full().child(head).child(nav).child(hairline(&t)).child(body);
    }
    let nav = PAGES.iter().map(|g| col().w_full().gap(2.0).children(tabs(g)));
    let nav = col().w_full().grow(1.0).shrink().min_h(0.0).px(10.0).pb(12.0).gap(20.0).role("navigation").label("Settings sections").scroll(ScrollSpec { stick_bottom: false }).children(nav);
    let rail = col()
        .w(RAIL)
        .h_full()
        // Inside the dialog's border and its corners.
        .corners([RADIUS_LG - 1.0, 0.0, 0.0, RADIUS_LG - 1.0])
        .fill(t.card)
        .child(row().px(20.0).pt(24.0).pb(12.0).child(label("Settings", weight(CONTROL, 600.0), t.text)))
        .child(nav)
        .child(row().px(20.0).pb(16.0).child(label(format!("orc {}", platform::app_version()), LABEL, t.passive)));
    row().w_full().h_full().padding(1.0).child(rail).child(col().grow(1.0).shrink().min_w(0.0).h_full().child(head).child(body))
}

fn tab(t: &Theme, id: Section, name: &str, icon: &'static Icon, on: bool, wide: bool) -> El {
    let ink = if on { t.text } else { t.muted };
    let mut b = row()
        .key(tab_key(id))
        .role("button")
        .label(name)
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(RADIUS)
        .focusable(true)
        .child(glyph(icon, 16.0, ink))
        .child(label(name, CONTROL, ink).truncate())
        .on_press(move |app: &mut App, tx: &mut Tx| turn_to(app, id, tx));
    if wide {
        b = b.w_full();
    }
    // The dialog lands on the current page, not on its close button.
    if on { b.fill(t.active).current(Current::Page).autofocus() } else { b.hover(t.hover) }
}

/// `width` is the page's, without its margins.
fn page(app: &App, ui: &mut Ui, section: Section, width: f32) -> Vec<El> {
    // Here a control goes under its name rather than squeezing it.
    let narrow = width < 384.0;
    match section {
        Section::General => sections::general(app, ui, narrow),
        Section::Appearance => look::view(app, ui, narrow, width),
        Section::Notifications => sections::notifications(app, ui, narrow),
        Section::Shortcuts => sections::shortcuts(app, ui, narrow),
        Section::Chats => chats::view(app, ui, narrow),
        Section::Projects => projects::view(app, ui, narrow),
        Section::OpenIn => sections::open_in(app, ui, narrow),
        Section::Servers => servers::view(app, &ui.t.clone(), narrow),
    }
}
