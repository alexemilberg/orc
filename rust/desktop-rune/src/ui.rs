//! The app's own building blocks, after `DESIGN.md` and `components/ui/`. Views use these before rune-kit's raw parts,
//! so buttons, dialogs and pages look the same everywhere.
#![allow(dead_code, reason = "the shared set, not all of it on screen yet")]

use std::rc::Rc;

use rune::{Color, Cx, El, Icon, IntoPressHandler, ScrollSpec, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::{Dialog, Loader, Menu, MenuItem, ScrollBar, ScrollBarStyle};

use crate::app::{App, MAIN_WINDOW, Notice};
use crate::icons;
use crate::theme::{BODY, CAPTION, CONTROL, LABEL, RADIUS, RADIUS_SM, SUBTITLE, Theme, Tint, weight};
use crate::wire::SessionView;

/// Handed to every view: the theme, and the layer dialogs and menus draw on.
pub struct Ui {
    pub t: Rc<Theme>,
    /// Pass it to rune-kit parts that open something (`.build(&ui.t.kit, &mut ui.layer)`).
    pub layer: Vec<El>,
    /// `main`, or `chat:<qualified id>` for a chat in its own window.
    pub window: String,
    /// The window's size in points.
    pub size: (f32, f32),
    /// Set by whatever shows a dialog, so that no shortcut opens another over it.
    pub dialog: bool,
}

impl Ui {
    pub fn is_main(&self) -> bool {
        self.window == MAIN_WINDOW
    }
}

pub fn label(s: impl Into<String>, font: TextStyle, color: Color) -> El {
    text(s.into()).font(font).color(color)
}

pub fn glyph(i: &'static Icon, size: f32, color: Color) -> El {
    icon(i, size).color(color)
}

pub fn spinner(t: &Theme, size: f32, color: Color) -> El {
    Loader::new().size(size).color(color).build(&t.kit)
}

pub fn hairline(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.border)
}

pub fn space() -> El {
    el().grow(1.0)
}

/// A status line with a spinner: "Opening the chat".
pub fn loading(t: &Theme, what: &str) -> El {
    row().gap(8.0).center_y().child(spinner(t, 14.0, t.muted)).child(label(what, LABEL, t.muted))
}

/// An error in the flow of a form or list.
pub fn error_text(t: &Theme, message: &str) -> El {
    label(message, LABEL, t.danger).role("alert").wrap().selectable(true)
}

// ── Buttons (components/ui/button.tsx) ──

#[derive(Clone, Copy, PartialEq)]
pub enum Variant {
    /// The one main action in a region.
    Primary,
    /// Brand blue: a decision the turn is waiting on.
    Accent,
    /// Quiet filled surface for the other actions.
    Secondary,
    Outline,
    /// Transparent, full-strength text.
    Ghost,
    /// Transparent and muted until hovered: toolbars and rows.
    Quiet,
    Destructive,
    /// Quiet, with a red hover.
    DestructiveGhost,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Size {
    /// 24
    Xs,
    /// 28
    Sm,
    /// 32
    Md,
}

pub struct Btn {
    label: String,
    icon: Option<&'static Icon>,
    lead: Option<El>,
    trail: Option<El>,
    icon_only: bool,
    variant: Variant,
    size: Size,
    disabled: bool,
    on: bool,
    pill: bool,
    help: Option<String>,
    ink: Option<Color>,
    lit: Option<Tint>,
    press: Option<Box<dyn FnOnce(El) -> El>>,
}

/// A button with a text label.
pub fn button(label: impl Into<String>, variant: Variant) -> Btn {
    Btn {
        label: label.into(),
        icon: None,
        lead: None,
        trail: None,
        icon_only: false,
        variant,
        size: Size::Md,
        disabled: false,
        on: false,
        pill: false,
        help: None,
        ink: None,
        lit: None,
        press: None,
    }
}

/// A square button with only an icon; `label` is its tooltip and accessible name.
pub fn icon_button(icon: &'static Icon, label: impl Into<String>) -> Btn {
    let label = label.into();
    Btn { icon: Some(icon), icon_only: true, help: Some(label.clone()), size: Size::Sm, ..button(label, Variant::Quiet) }
}

impl Btn {
    pub fn variant(mut self, v: Variant) -> Self {
        self.variant = v;
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn icon(mut self, i: &'static Icon) -> Self {
        self.icon = Some(i);
        self
    }
    /// Before the label, in place of an icon.
    pub fn lead(mut self, e: El) -> Self {
        self.lead = Some(e);
        self
    }
    pub fn trail(mut self, e: El) -> Self {
        self.trail = Some(e);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    /// Pressed in, or its menu is open.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    pub fn pill(mut self) -> Self {
        self.pill = true;
        self
    }
    pub fn help(mut self, s: impl Into<String>) -> Self {
        self.help = Some(s.into());
        self
    }
    /// Another text colour, as on a tinted row.
    pub fn ink(mut self, c: Color) -> Self {
        self.ink = Some(c);
        self
    }
    /// Under the pointer it takes this fill, and its icon the fill's text colour.
    pub fn lit(mut self, c: Tint) -> Self {
        self.lit = Some(c);
        self
    }
    pub fn on_press<M: 'static>(mut self, handler: impl IntoPressHandler<M> + 'static) -> Self {
        self.press = Some(Box::new(move |e| e.on_press(handler)));
        self
    }

    /// Give the result a `.key(…)` when a sibling could be mistaken for it.
    pub fn build(self, t: &Theme) -> El {
        let (height, font, mark) = match self.size {
            Size::Xs => (24.0, CAPTION, 14.0),
            Size::Sm => (28.0, LABEL, 16.0),
            Size::Md => (32.0, CONTROL, 16.0),
        };
        let red = t.danger;
        let (fill, ink, hover, press) = match self.variant {
            Variant::Primary => (Some(t.primary), t.on_primary, t.primary.alpha(0.9), t.primary.alpha(0.8)),
            Variant::Accent => (Some(t.brand), t.on_brand, t.brand.alpha(0.9), t.brand.alpha(0.8)),
            Variant::Secondary => (Some(t.secondary), t.text, t.secondary.alpha(0.8), t.secondary.alpha(0.6)),
            Variant::Destructive => (Some(red), Color::WHITE, red.alpha(0.9), red.alpha(0.8)),
            Variant::Outline | Variant::Ghost => (None, t.text, t.hover, t.active),
            Variant::Quiet => (None, if self.on { t.text } else { t.muted }, t.hover, t.active),
            Variant::DestructiveGhost => (None, t.muted, red.alpha(0.12), red.alpha(0.20)),
        };
        let (hover, press) = self.lit.map_or((hover, press), |c| (c.fill, c.hover));
        let ink = self.ink.unwrap_or(ink);
        let mut b = row()
            .role("button")
            .label(self.label.clone())
            .h(height)
            .center()
            .gap(6.0)
            .radius(if self.pill { height / 2.0 } else if height < 28.0 { RADIUS_SM } else { RADIUS })
            .hover(hover)
            .press_fill(press)
            .focusable(true);
        b = if self.icon_only { b.w(height) } else { b.px(if self.size == Size::Md { 12.0 } else { 9.0 }) };
        if let Some(fill) = fill {
            b = b.fill(fill);
        } else if self.on {
            b = b.fill(t.active);
        }
        if self.variant == Variant::Outline {
            b = b.border(1.0, t.border);
        }
        if let Some(e) = self.lead {
            b = b.child(e);
        } else if let Some(i) = self.icon {
            let mark = glyph(i, mark, ink);
            b = match self.lit {
                Some(c) => b.hover_group_pointer().child(mark.group_color(c.text)),
                None => b.child(mark),
            };
        }
        if !self.icon_only {
            b = b.child(label(self.label, font, ink).truncate().shrink());
        }
        if let Some(e) = self.trail {
            b = b.child(e);
        }
        if let Some(s) = self.help {
            b = b.help(s);
        }
        if self.disabled {
            return b.disabled(true).opacity(0.5);
        }
        match self.press {
            Some(press) => press(b),
            None => b,
        }
    }
}

/// Text that acts like a link, in its line's own size.
pub fn link<M: 'static>(t: &Theme, s: &str, font: TextStyle, handler: impl IntoPressHandler<M> + 'static) -> El {
    label(s, font, t.brand_text).role("link").focusable(true).hover(t.hover).radius(4.0).on_press(handler)
}

// ── Menus and dialogs ──

/// A menu under its trigger, open while `app.is_open(key)`. The trigger should `app.toggle_menu(key)`.
/// Add items, then `.build(&ui.t.kit, &mut ui.layer)`, which gives back the trigger.
pub fn menu(app: &App, key: &str, trigger: El) -> Menu {
    Menu::new(key).trigger(trigger).open(app.is_open(key)).on_close(|app: &mut App| app.close_menu())
}

/// A right-click menu over `trigger`. Opened with `app.open_menu_at(key, at)` from `on_secondary_press`.
pub fn context_menu(app: &App, key: &str, trigger: El) -> Menu {
    let at = app.menu().filter(|m| m.key == key).and_then(|m| m.at);
    rune_kit::context_menu(key, trigger, at).on_close(|app: &mut App| app.close_menu())
}

/// A menu item that closes the menu and then acts.
pub fn item(label: impl Into<String>, act: impl Fn(&mut App, &mut Tx) + 'static) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |app: &mut App, tx: &mut Tx| {
        app.close_menu();
        act(app, tx);
    })
}

/// A dialog with its body and a row of buttons; call it on every draw, so it can animate shut.
pub struct Modal {
    pub key: &'static str,
    pub title: String,
    pub description: Option<String>,
    pub width: f32,
    pub open: bool,
}

impl Modal {
    pub fn show(self, ui: &mut Ui, on_close: impl Fn(&mut App, &mut Tx) + 'static, body: El, buttons: Vec<El>) {
        let t = ui.t.clone();
        ui.dialog |= self.open;
        let mut head = col().w_full().gap(6.0).child(label(self.title.clone(), weight(SUBTITLE, 600.0), t.text).role("heading").wrap());
        if let Some(s) = self.description {
            head = head.child(label(s, BODY, t.muted).wrap());
        }
        let mut inner = col().w_full().padding(16.0).gap(16.0).child(head).child(body);
        if !buttons.is_empty() {
            inner = inner.child(row().w_full().gap(8.0).justify_end().children(buttons));
        }
        Dialog::new(self.key, self.title)
            .header(false)
            .body_padded(false)
            .width(self.width)
            .fit()
            .open(self.open)
            .on_close_tx(on_close)
            .child(inner)
            .build(&t.kit, &mut ui.layer);
    }
}

// ── Pages (components/PageLayout.tsx) ──

/// The 36px bar over a page: the button that brings a hidden sidebar back, the title, then `actions`.
pub fn topbar(app: &App, ui: &Ui, title: El, actions: Vec<El>) -> El {
    let t = &ui.t;
    let toggle = ui.is_main() && !app.sidebar_open;
    let mut left = row().shrink().grow(1.0).gap(6.0).center_y();
    if toggle {
        left = left.child(icon_button(&icons::PANEL_LEFT, "Show sidebar (Ctrl+B)").on_press(|app: &mut App| app.toggle_sidebar()).build(t));
    }
    let bar = row()
        .window_drag_thresholded()
        .w_full()
        .h(35.0)
        .pl(if toggle { 6.0 } else { 16.0 })
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .child(left.child(title))
        .child(row().gap(4.0).center_y().children(actions));
    col().w_full().child(bar).child(hairline(t))
}

pub fn title(t: &Theme, s: &str) -> El {
    label(s, weight(CONTROL, 500.0), t.text).truncate().shrink()
}

/// A page of one centred 640px column that scrolls, with the app's notice on top.
pub fn page(app: &App, ui: &Ui, name: &str, actions: Vec<El>, body: Vec<El>) -> El {
    let mut column = col().w_full().max_w(640.0).gap(24.0);
    if let Some(n) = &app.notice {
        column = column.child(notice(&ui.t, n));
    }
    let scroll = col()
        .key("page-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .items_center()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().items_center().px(24.0).py(40.0).child(column.children(body)))
        .bar(&ui.t);
    fill_page(app, ui, name, actions, scroll)
}

/// A page whose body takes the whole area under the bar.
pub fn fill_page(app: &App, ui: &Ui, name: &str, actions: Vec<El>, body: El) -> El {
    col().w_full().h_full().child(topbar(app, ui, title(&ui.t, name), actions)).child(col().w_full().grow(1.0).shrink().child(body))
}

fn notice(t: &Theme, n: &Notice) -> El {
    let (mark, ink) = if n.error { (&icons::CIRCLE_ALERT, t.danger) } else { (&icons::INFO, t.muted) };
    let mut words = col().grow(1.0).shrink().gap(4.0).child(label(&n.message, BODY, t.text).wrap());
    if let Some(s) = &n.subject {
        words = words.child(label(s, LABEL.mono(), t.muted).wrap());
    }
    if let Some(s) = &n.fix {
        words = words.child(label(s, LABEL, t.muted).wrap());
    }
    row()
        .key("notice")
        .role(if n.error { "alert" } else { "status" })
        .w_full()
        .items_start()
        .gap(8.0)
        .radius(RADIUS)
        .fill(t.card)
        .pl(12.0)
        .pr(6.0)
        .py(10.0)
        .child(row().h(23.0).center_y().child(glyph(mark, 16.0, ink)))
        .child(words)
        .child(icon_button(&icons::X, "Dismiss").size(Size::Xs).on_press(|app: &mut App| app.notice = None).build(t))
}

/// A name and its value, as in `DetailList`.
pub fn detail(t: &Theme, name: &str, value: &str, mono: bool) -> El {
    let font = if mono { LABEL.mono() } else { BODY };
    row()
        .w_full()
        .gap(24.0)
        .items_start()
        .child(label(name, BODY, t.muted).w(140.0))
        .child(label(value, font, t.text).wrap().grow(1.0).shrink().selectable(true))
}

// ── Chat status (components/SessionStatus.tsx) ──

/// The status slot: shape and colour both carry the meaning. `ink` recolours it on a tinted row.
pub fn session_glyph(t: &Theme, s: &SessionView, ink: Option<Color>) -> El {
    let mark = match s.status.as_str() {
        "working" => spinner(t, 12.0, ink.unwrap_or(t.working)),
        "needs_input" => label("?", weight(CAPTION, 600.0), ink.unwrap_or(t.in_review)),
        "done" => glyph(&icons::CHECK, 12.0, ink.unwrap_or(t.passive)),
        "exited" | "terminated" => el().size(8.0, 8.0).radius(4.0).border(1.0, ink.unwrap_or(t.passive)),
        _ => el().size(8.0, 8.0).radius(4.0).fill(ink.unwrap_or(t.passive)),
    };
    row().w(12.0).center().child(mark.label(s.status_text().to_owned()))
}

/// A view that is not built yet.
pub fn todo(ui: &Ui, what: &str) -> El {
    col().w_full().h_full().center().child(label(format!("{what} is not ported yet."), LABEL, ui.t.muted))
}

/// Marks a parameter a stub does not use yet.
pub fn unused(_: &mut Cx<App>) {}

// ── Scroll bars (`::-webkit-scrollbar` in styles.css) ──

/// Electron's bar, over the viewport's edge: 8px with a 4px thumb, there whenever the content overflows.
fn scroll_style(t: &Theme) -> ScrollBarStyle {
    ScrollBarStyle::native(t.scrollbar, t.scrollbar_hover).webkit_parts(8.0, 2.0, 0.0).min_thumb(24.0).inside().always_visible()
}

/// Put it last on a viewport that scrolls: it wraps the viewport.
pub trait Scrolls {
    fn bar(self, t: &Theme) -> El;
    /// For one that scrolls sideways.
    fn bar_x(self, t: &Theme) -> El;
    /// For one that scrolls both ways.
    fn bars(self, t: &Theme) -> El;
}

impl Scrolls for El {
    #[track_caller]
    fn bar(self, t: &Theme) -> El {
        self.scroll_bar_styled(scroll_style(t))
    }

    #[track_caller]
    fn bar_x(self, t: &Theme) -> El {
        self.scroll_bar_styled(scroll_style(t).horizontal())
    }

    #[track_caller]
    fn bars(self, t: &Theme) -> El {
        self.scroll_bars_xy_styled(scroll_style(t), scroll_style(t).horizontal())
    }
}
