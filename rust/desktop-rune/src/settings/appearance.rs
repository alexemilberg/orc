//! The theme picker in the sidebar's footer (`AppearanceMenu.tsx`): light, dark or the system's mode, then the named themes.

use rune::{Color, El, HasPopup, Icon, el, row};
use rune_kit::Placement;

use super::palettes::{Definition, THEMES};
use super::themes::{self, Mode, Palette};
use crate::app::App;
use crate::icons;
use crate::ui::{self, Size, Ui, glyph, icon_button};

pub const MODES: [(Mode, &str, &Icon); 3] = [(Mode::System, "System", &icons::MONITOR), (Mode::Light, "Light", &icons::SUN), (Mode::Dark, "Dark", &icons::MOON)];

/// A theme's canvas with its accent and two status colours, in the mode on screen.
pub fn swatch(def: &Definition, dark: bool, line: Color) -> El {
    let p = Palette::of(def, dark);
    let dot = |c: Color| el().size(4.0, 4.0).radius(2.0).fill(c);
    row().size(24.0, 14.0).center().gap(2.0).radius(4.0).border(1.0, line).fill(p.bg).children([p.accent, p.green, p.orange].map(dot))
}

pub fn button(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    let key = format!("appearance:{}", ui.window);
    let open = app.is_open(&key);
    let own = key.clone();
    let ink = if open { t.text } else { t.muted };
    let trigger = icon_button(&icons::PALETTE, "Appearance").size(Size::Xs).on(open).ink(ink).on_press(move |app: &mut App| app.toggle_menu(&own));
    let trigger = trigger.build(&t).key("appearance").has_popup(HasPopup::Menu).expanded(open);
    let (mode, style) = themes::choice(&app.prefs);
    let mut menu = ui::menu(app, &key, trigger).placement(Placement::TopEnd).min_width(192.0).label("Appearance").group_label("Mode");
    for (m, name, icon) in MODES {
        let item = ui::item(name, move |app, _| themes::set_mode(app, m));
        menu = menu.item(item.key(format!("mode-{}", m.id())).lead(glyph(icon, 14.0, t.text)).selected(m == mode));
    }
    menu = menu.separator().group_label("Theme");
    for def in THEMES {
        let item = ui::item(def.label, |app, _| themes::set_style(app, def.id));
        menu = menu.item(item.key(format!("theme-{}", def.id)).lead(swatch(def, t.dark, t.border)).selected(def.id == style.id));
    }
    menu.build(&t.kit, &mut ui.layer)
}
