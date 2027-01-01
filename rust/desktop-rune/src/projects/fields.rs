//! Form fields as `components/ui/input.tsx` and `select.tsx` draw them.

use rune::{El, TextEdit, TextStyle, Tx, row};
use rune_kit::{Placement, TextInput};

use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, RADIUS, Theme, weight};
use crate::ui::{self, Size, Ui, Variant, button, glyph, label};

pub struct Input<'a> {
    /// The box's key; the editor in it is `input`.
    pub key: &'static str,
    pub label: &'static str,
    pub placeholder: &'a str,
    pub mono: bool,
    pub invalid: bool,
    pub disabled: bool,
}

impl Input<'_> {
    /// `find` reaches the text in the app's state; None once the form has closed.
    pub fn build(
        self,
        t: &Theme,
        edit: &TextEdit,
        find: impl for<'a> Fn(&'a mut App) -> Option<&'a mut TextEdit> + 'static,
        submit: impl Fn(&mut App, &mut Tx) + 'static,
    ) -> El {
        let field = TextInput::new(edit)
            .plain()
            .label(self.label)
            .placeholder(self.placeholder)
            .text_style(font(self.mono))
            .height(30.0)
            .width(None)
            .disabled(self.disabled)
            .on_edit_opt(find)
            .on_submit(submit)
            .build(&t.kit);
        shell(t, edit.focused, self.invalid).key(self.key).h(32.0).px(4.0).center_y().child(field)
    }
}

pub fn font(mono: bool) -> TextStyle {
    if mono { CONTROL.mono() } else { CONTROL }
}

/// A field's box.
pub fn shell(t: &Theme, focused: bool, invalid: bool) -> El {
    let e = row().w_full().radius(RADIUS).fill(if focused { t.hover } else { t.input.alpha(t.input.a * 0.5) });
    if invalid { e.border(1.0, t.danger) } else { e }
}

pub fn field_label(t: &Theme, s: &str, heavy: f32) -> El {
    label(s, weight(CONTROL, heavy), t.text)
}

/// A button with the chosen option that opens the list of them (`select.tsx`).
pub struct Select<'a> {
    pub key: &'static str,
    /// Names the control, and heads the open list.
    pub name: &'a str,
    /// Values and their labels.
    pub options: &'a [(String, String)],
    pub value: &'a str,
    pub disabled: bool,
}

impl Select<'_> {
    /// `over` gets the list: push it on `ui.layer` after the dialog that holds the button, so it draws above it.
    pub fn build(self, app: &App, ui: &Ui, over: &mut Vec<El>, pick: impl Fn(&mut App, &str) + Clone + 'static) -> El {
        let (t, key) = (&ui.t, self.key);
        let chosen = self.options.iter().find(|o| o.0 == self.value).map_or("None", |o| &o.1);
        let trigger = button(chosen, Variant::Secondary)
            .size(Size::Sm)
            .trail(glyph(&icons::CHEVRON_DOWN, 14.0, t.muted))
            .disabled(self.disabled)
            .on_press(move |app: &mut App| app.toggle_menu(key))
            .build(t)
            .label(format!("{}: {chosen}", self.name))
            .key(format!("{key}-button"))
            .max_w(320.0);
        let mut menu = ui::menu(app, key, trigger).placement(Placement::BottomEnd).group_label(self.name);
        for (id, text) in self.options {
            let (id, own, pick) = (id.clone(), id == self.value, pick.clone());
            menu = menu.item(ui::item(text, move |app, _| pick(app, &id)).radio(own));
        }
        menu.build(&t.kit, over)
    }
}
