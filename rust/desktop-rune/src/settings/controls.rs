//! The form parts dialogs are made of: selects, switches, text fields, and the settings pages' grouped rows.

use std::rc::Rc;

use rune::{Color, El, HasPopup, TextEdit, TextStyle, Tx, col, el, row};
use rune_kit::{Placement, TextInput};

use crate::app::App;
use crate::icons;
use crate::theme::{BODY, CONTROL, LABEL, RADIUS, RADIUS_LG, Theme, weight};
use crate::ui::{self, Ui, glyph, label};

/// Draws a dialog whose body has menus of its own: they go over it, not under.
pub fn over<B>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> B, dialog: impl FnOnce(&mut Ui, B)) {
    let below = std::mem::take(&mut ui.layer);
    let body = body(ui);
    let menus = std::mem::replace(&mut ui.layer, below);
    dialog(ui, body);
    ui.layer.extend(menus);
}

// ── Select (components/ui/select.tsx) ──

pub struct Choice {
    pub value: String,
    pub label: String,
    /// Drawn both on the closed select and in its list.
    pub icon: Option<Rc<dyn Fn() -> El>>,
}

impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), icon: None }
    }

    pub fn icon(mut self, icon: impl Fn() -> El + 'static) -> Self {
        self.icon = Some(Rc::new(icon));
        self
    }
}

pub struct Select<'a> {
    pub key: &'a str,
    /// Names the control for screen readers, and heads the open list.
    pub label: &'a str,
    pub value: Option<&'a str>,
    pub placeholder: &'a str,
    pub disabled: bool,
    pub choices: Vec<Choice>,
}

impl Select<'_> {
    pub fn show(self, app: &App, ui: &mut Ui, on: impl Fn(&mut App, &str, &mut Tx) + 'static) -> El {
        let t = ui.t.clone();
        let picked = self.choices.iter().find(|c| Some(c.value.as_str()) == self.value);
        let shown = picked.map_or(self.placeholder, |c| c.label.as_str());
        let open = app.is_open(self.key);
        let mut trigger = row()
            .role("button")
            .has_popup(HasPopup::Menu)
            .expanded(open)
            .label(format!("{}: {shown}", self.label))
            .h(28.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .shrink()
            .radius(RADIUS)
            .fill(t.secondary)
            .border(1.0, if t.dark { Color::TRANSPARENT } else { t.text.alpha(0.02) })
            .hover(t.secondary.mix(t.text, 0.03))
            .focusable(true);
        if let Some(icon) = picked.and_then(|c| c.icon.as_ref()) {
            trigger = trigger.child(icon());
        }
        trigger = trigger
            .child(label(shown, CONTROL, if picked.is_some() { t.text } else { t.muted }).truncate().shrink())
            .child(glyph(if open { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, 13.0, t.text));
        if self.disabled || self.choices.is_empty() {
            return trigger.key(self.key.to_owned()).disabled(true).opacity(0.5);
        }
        let key = self.key.to_owned();
        let trigger = trigger.key(self.key.to_owned()).on_press(move |app: &mut App| app.toggle_menu(&key));
        let on = Rc::new(on);
        let mut menu = ui::menu(app, self.key, trigger).placement(Placement::BottomEnd).min_width(144.0).max_width(320.0).label(self.label).group_label(self.label);
        for c in self.choices {
            let (on, value) = (on.clone(), c.value.clone());
            let mut item = ui::item(c.label, move |app, tx| on(app, &value, tx)).key(format!("{}:{}", self.key, c.value)).selected(Some(c.value.as_str()) == self.value);
            if let Some(icon) = &c.icon {
                item = item.lead(icon());
            }
            menu = menu.item(item);
        }
        menu.build(&t.kit, &mut ui.layer)
    }
}

// ── Switch (components/ui/switch.tsx) ──

pub struct Switch<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub on: bool,
    pub disabled: bool,
    pub help: Option<&'a str>,
}

impl Switch<'_> {
    /// `set` gets the other state.
    pub fn show(self, t: &Theme, set: impl Fn(&mut App, bool, &mut Tx) + 'static) -> El {
        let thumb = el().size(12.0, 12.0).radius(6.0).fill(t.background).absolute(if self.on { 14.0 } else { 2.0 }, 2.0);
        let (fill, press) = if self.on { (t.primary, t.primary.alpha(0.85)) } else { (t.text.alpha(0.2), t.text.alpha(0.3)) };
        let mut s = el().key(self.key.to_owned()).role("switch").label(self.label).checked(self.on).size(28.0, 16.0).radius(8.0).fill(fill).press_fill(press).child(thumb);
        if let Some(help) = self.help {
            s = s.help(help);
        }
        if self.disabled {
            return s.disabled(true).opacity(0.5);
        }
        let to = !self.on;
        s.focusable(true).on_press(move |app: &mut App, tx: &mut Tx| set(app, to, tx))
    }
}

// ── Text fields (components/ui/input.tsx) ──

pub struct Field<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub placeholder: &'a str,
    pub mono: bool,
    pub secret: bool,
    /// Smaller text.
    pub small: bool,
    pub disabled: bool,
    pub height: f32,
    pub max_len: Option<usize>,
}

impl Default for Field<'_> {
    fn default() -> Self {
        Self { key: "", label: "", placeholder: "", mono: false, secret: false, small: false, disabled: false, height: 32.0, max_len: None }
    }
}

impl Field<'_> {
    pub fn show(self, t: &Theme, edit: &TextEdit, at: fn(&mut App) -> &mut TextEdit, submit: fn(&mut App, &mut Tx)) -> El {
        let font = if self.small { LABEL } else { BODY };
        let mut input = TextInput::new(edit)
            .plain()
            .width(None)
            .height(self.height)
            .text_style(if self.mono { font.mono() } else { font })
            .label(self.label)
            .placeholder(self.placeholder)
            .disabled(self.disabled)
            .on_edit(at);
        if self.secret {
            input = input.secure();
        }
        if !self.disabled {
            input = input.on_submit(submit);
        }
        if let Some(max) = self.max_len {
            input = input.on_change(move |app: &mut App, _: &mut Tx| {
                let edit = at(app);
                if let Some((end, _)) = edit.text.char_indices().nth(max) {
                    *edit = TextEdit::new(edit.text[..end].to_owned());
                    edit.focused = true;
                }
            });
        }
        field_box(t, edit.focused, input.build(&field_kit(t))).key(self.key.to_owned())
    }
}

/// The filled box every field sits in; the kit's own field inside is plain.
pub fn field_box(t: &Theme, focused: bool, inside: El) -> El {
    row().w_full().radius(RADIUS).fill(if focused { t.hover } else { t.input.alpha(t.input.a * 0.5) }).px(4.0).child(inside)
}

/// The kit, with placeholders as strong as the Electron app's.
pub fn field_kit(t: &Theme) -> rune_kit::Kit {
    let mut kit = t.kit.clone();
    kit.c.text_faint = t.muted;
    kit
}

// ── Settings rows (SettingsGroup and SettingsRow in SettingsDialog.tsx) ──

pub const ROW_LABEL: TextStyle = TextStyle { line_height: 20.0, ..CONTROL };

/// A card of rows with hairlines between, under an optional title.
pub fn group(t: &Theme, title: Option<&str>, rows: Vec<El>) -> El {
    let line = if t.dark { t.text.alpha(0.05) } else { t.border };
    let mut card = col().w_full().radius(RADIUS_LG).fill(t.card).py(4.0);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(el().w_full().h(1.0).fill(line));
        }
        card = card.child(r);
    }
    let mut out = col().w_full().gap(10.0);
    if let Some(title) = title {
        out = out.child(col().px(16.0).child(label(title, weight(ROW_LABEL, 500.0), t.text).role("heading")));
    }
    out.child(card)
}

/// A label, an optional muted line under it, and the control at the end; under it in a narrow pane.
pub fn setting(t: &Theme, narrow: bool, name: &str, description: Option<El>, control: El) -> El {
    let mut words = col().gap(2.0).child(label(name, ROW_LABEL, t.text).wrap());
    if let Some(d) = description {
        words = words.child(d);
    }
    if narrow {
        return col().w_full().px(16.0).py(10.0).gap(8.0).child(words.w_full()).child(row().w_full().child(control));
    }
    row().w_full().px(16.0).py(10.0).gap(12.0).center_y().child(words.grow(1.0).shrink().min_w(0.0)).child(row().shrink().max_w(420.0).justify_end().child(control))
}

/// The muted line under a setting's name.
pub fn hint(s: impl Into<String>, color: Color) -> El {
    label(s, LABEL, color).wrap()
}

/// Which of several things (a computer, a project) the groups under it are about.
pub fn scope(t: &Theme, name: &str, pick: El) -> El {
    let name = label(name, weight(ROW_LABEL, 500.0), t.text).role("heading").grow(1.0);
    row().w_full().px(16.0).gap(12.0).center_y().child(name).child(row().shrink().child(pick))
}

/// What went wrong, under the group it happened in.
pub fn error_line(t: &Theme, message: &str) -> El {
    col().w_full().px(16.0).mt(-16.0).child(problem(t, message, None))
}

/// What went wrong with the choice above it, and a detail.
pub fn problem(t: &Theme, message: &str, detail: Option<&str>) -> El {
    let mut out = col().role("alert").shrink().child(label(message, CONTROL, t.danger).wrap().selectable(true));
    if let Some(d) = detail {
        out = out.child(label(d, CONTROL, t.muted).wrap().selectable(true));
    }
    out
}
