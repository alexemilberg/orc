//! The details rail (`ChatInspector.tsx`): the overview, the sub-agents, what git says, and the worktree's files.

use rune::{Cx, El, Icon, ScrollSpec, Tx, col, el, row};

use crate::peek::{self, Side};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, LABEL, Theme};
use crate::ui::{self, Ui, glyph, hairline, label};
use crate::ui::Scrolls as _;

use super::rail_prefs::{Rail, Section, View};
use super::{activity, box_tabs, changes, edge, files, has_rail, overview, pulls, rail_of, set_rail, toggle_rail};

/// What a chat's rail has read, and what the user did in it for this run of the app.
#[derive(Default)]
pub struct Chat {
    pub git: changes::Read,
    pub files: files::Read,
    pub pulls: pulls::Read,
    /// "Show all" files was pressed.
    pub all_files: bool,
    /// Why the worktree's folder did not open.
    pub folder_error: bool,
}

pub fn state<'a>(app: &'a mut App, chat: &str) -> &'a mut Chat {
    app.inspector.chats.entry(chat.to_owned()).or_default()
}

const VIEWS: [(View, &str, &Icon); 4] = [
    (View::Overview, "Overview", &icons::LAYOUT_LIST),
    (View::Activity, "Activity", &icons::ACTIVITY),
    (View::Changes, "Changes", &icons::GIT_COMPARE),
    (View::Files, "Files", &icons::FOLDER_TREE),
];

/// The view a chat's rail shows right now, in some window; None while it is hidden.
pub fn shown_view(app: &App, chat: &str) -> Option<View> {
    let rail = rail_of(app, chat);
    let own = format!("chat:{chat}");
    let peeks = |window: &str| peek::shown(app, Side::Right, window);
    let peeking = peeks(&own) || (app.page_chat() == Some(chat) && peeks(crate::app::MAIN_WINDOW));
    (has_rail(app, chat) && (rail.open || peeking)).then_some(rail.view)
}

/// Reads again what the shown rails list.
pub fn refresh_shown(app: &mut App) {
    for chat in app.shown_chats() {
        match shown_view(app, &chat) {
            Some(View::Changes) => changes::load(app, &chat),
            Some(View::Files) => files::load(app, &chat),
            _ => {}
        }
        if shown_view(app, &chat) == Some(View::Changes) || box_tabs::shows_pulls(app, &chat) {
            pulls::refresh(app, &chat);
        }
    }
}

/// How close to the edge the pointer brings a hidden rail in. Less than the sidebar's: the page's scroll bar is on this side.
const EDGE: f32 = 4.0;
/// The page's bar has its own button there.
const BAR: f32 = 36.0;

pub fn view(app: &App, cx: &mut Cx<App>, ui: &mut Ui, chat: &str) -> El {
    if !has_rail(app, chat) {
        return el();
    }
    let rail = rail_of(app, chat);
    let width = app.inspector.rails.width;
    if rail.open {
        return panel(app, cx, ui, chat, &rail, None).key("rail").w(width).max_w_frac(0.45).h_full();
    }
    // The panel over the band, which would take the hover from it.
    let band = peek::band(Side::Right, &ui.window).w(EDGE).pin(None, Some(BAR), Some(0.0), Some(0.0));
    let mut out = el().key("rail-edge").w(0.0).h_full().child(band);
    if peek::mounted(app, Side::Right, &ui.window) {
        let panel = panel(app, cx, ui, chat, &rail, Some(peek::shown(app, Side::Right, &ui.window)));
        let width = width.min(ui.size.0 * 0.45);
        out = out.child(peek::overlay(app, &ui.t, Side::Right, &ui.window, width, 0.0, panel));
    }
    out
}

/// `peek`: it lies over the chat, and whether it is in view.
fn panel(app: &App, cx: &mut Cx<App>, ui: &mut Ui, chat: &str, rail: &Rail, peek: Option<bool>) -> El {
    let t = ui.t.clone();
    let working = activity::working(app, chat);
    let views = VIEWS.map(|(view, name, icon)| {
        let id = chat.to_owned();
        let busy = view == View::Activity && working > 0;
        let says = if busy { format!("{name}, {working} sub-agent{} working", if working == 1 { "" } else { "s" }) } else { name.to_owned() };
        let button = ui::icon_button(icon, says).on(rail.view == view).on_press(move |app: &mut App| set_rail(app, &id, |r| r.view = view)).build(&t).key(name).a11y_selected(rail.view == view);
        if busy { button.child(overview::pulse(6.0, t.working).pin(None, Some(4.0), Some(4.0), None)) } else { button }
    });
    let id = chat.to_owned();
    // While it peeks, the button keeps it open.
    let (icon, name) = if peek.is_some() { (&icons::PANEL_RIGHT, "Show details") } else { (&icons::PANEL_RIGHT_CLOSE, "Hide details") };
    let toggle = ui::icon_button(icon, name).help(format!("{name} (Ctrl+Shift+B)")).on_press(move |app: &mut App| toggle_rail(app, &id)).build(&t).key("toggle").expanded(peek.is_none());
    let head = row().w_full().h(35.0).px(8.0).center_y().child(row().role("group").label("Details views").gap(4.0).children(views)).child(ui::space()).child(toggle);
    let live = peek != Some(false);
    let body = match rail.view {
        View::Overview => overview::view(app, cx, ui, chat, rail),
        View::Activity => activity::view(app, cx, ui, chat),
        View::Changes => changes::view(app, ui, chat, rail, live),
        View::Files => files::view(app, ui, chat, live),
    };
    // Keyed, so each view starts at its own top.
    let scroll = format!("rail-{chat}-{}", rail.view as u8);
    let handle = edge::resize_handle(app, &t, "Resize details");
    let content = col().grow(1.0).shrink().h_full().child(head).child(hairline(&t)).child(
        col().key(scroll).w_full().grow(1.0).shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(col().w_full().pb(8.0).children(body)).bar(&t),
    );
    row().role("complementary").label("Chat details").fill(t.background).child(el().w(1.0).h_full().fill(t.border)).child(content).child(handle)
}

/// `section`, with a small button (`Size::Xs`) right after its title.
pub fn section_with(t: &Theme, title: &str, note: Option<&str>, action: Option<El>, open: bool, toggle: impl Fn(&mut App, &mut Tx) + 'static, body: Vec<El>) -> El {
    let mut head = row()
        .key("head")
        .role("button")
        .label(title)
        .expanded(open)
        .focusable(true)
        .hover(t.hover)
        .on_press(toggle)
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(4.0)
        .center_y()
        .child(label(title, LABEL, t.muted).truncate().shrink())
        .children(action)
        .child(ui::space());
    if let Some(note) = note {
        head = head.child(label(note, CAPTION.mono(), t.passive));
    }
    let chevron = if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT };
    let mut out = col().key(format!("section-{title}")).w_full().child(head.child(row().pl(4.0).child(glyph(chevron, 12.0, t.passive))));
    if open {
        out = out.child(col().w_full().px(12.0).pt(2.0).pb(12.0).children(body));
    }
    out.child(hairline(t))
}

/// A section of a chat's own rail, whose folding is remembered.
pub fn own_section(t: &Theme, chat: &str, rail: &Rail, which: Section, title: &str, note: Option<&str>, body: impl FnOnce() -> Vec<El>) -> El {
    let (id, open) = (chat.to_owned(), rail.shows(which));
    section_with(t, title, note, None, open, move |app, _| set_rail(app, &id, |r| r.toggle(which)), if open { body() } else { Vec::new() })
}

/// A list whose rows reach the rail's edges.
pub fn wide(rows: impl IntoIterator<Item = El>) -> El {
    col().mx(-12.0).self_stretch().children(rows)
}
