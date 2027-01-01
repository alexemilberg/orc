//! Settings → Appearance (`AppearanceSettings.tsx`): light or dark, the theme, the size, and how code looks.

use rune::{Color, El, Key, KeyEvent, Tx, col, el, row};

use super::appearance::MODES;
use super::controls::{Choice, ROW_LABEL, Select, group, hint, setting};
use super::defaults::{self, ZOOM_LEVELS};
use super::palettes::{Definition, THEMES};
use super::themes::{self, Palette};
use crate::app::App;
use crate::inspector;
use crate::theme::{LABEL, RADIUS, RADIUS_SM, Theme};
use crate::ui::{Ui, glyph, label};

/// `width` is the page's, without its margins.
pub fn view(app: &App, ui: &mut Ui, narrow: bool, width: f32) -> Vec<El> {
    let t = ui.t.clone();
    let now = defaults::zoom(&app.prefs).to_string();
    let size = Select {
        key: "interface-size",
        label: "Interface size",
        value: Some(&now),
        placeholder: "",
        disabled: false,
        choices: ZOOM_LEVELS.iter().map(|z| Choice::new(z.to_string(), format!("{z}%"))).collect(),
    };
    let size = size.show(app, ui, |app, z, _| defaults::set_zoom(app, z.parse().unwrap_or(100)));
    let themes = col().w_full().px(16.0).py(10.0).gap(10.0).child(label("Theme", ROW_LABEL, t.text)).child(tiles(app, &t, width - 32.0));
    vec![
        group(
            &t,
            None,
            vec![setting(&t, narrow, "Mode", None, modes(app, &t)), themes, setting(&t, narrow, "Interface size", Some(hint("Everything in the window, text and icons.", t.muted)), size)],
        ),
        inspector::code_view_settings(app, ui, narrow),
    ]
}

/// Which choice an arrow key moves to.
fn arrow(e: &KeyEvent, at: usize, len: usize) -> Option<usize> {
    match e.key {
        Key::Right | Key::Down => Some((at + 1) % len),
        Key::Left | Key::Up => Some((at + len - 1) % len),
        _ => None,
    }
}

fn modes(app: &App, t: &Theme) -> El {
    let now = themes::choice(&app.prefs).0;
    let mut group = row().key("theme-mode").role("radiogroup").label("Mode").h(28.0).padding(2.0).gap(2.0).center_y().radius(RADIUS).fill(t.text.alpha(0.05)).on_key(
        move |app: &mut App, e: &KeyEvent, tx: &mut Tx| {
            let at = MODES.iter().position(|m| m.0 == now).unwrap_or_default();
            let Some(next) = arrow(e, at, MODES.len()) else { return false };
            themes::set_mode(app, MODES[next].0);
            tx.focus(format!("theme-mode-{}", MODES[next].0.id()), true);
            true
        },
    );
    for (mode, name, icon) in MODES {
        let on = mode == now;
        let ink = if on { t.text } else { t.muted };
        let b = row()
            .key(format!("theme-mode-{}", mode.id()))
            .role("radio")
            .label(name)
            .checked(on)
            .h(24.0)
            .px(9.0)
            .gap(6.0)
            .center_y()
            .radius(RADIUS_SM)
            .focusable(true)
            .tab_index(if on { 0 } else { -1 })
            .child(glyph(icon, 14.0, ink))
            .child(label(name, LABEL, ink))
            .on_press(move |app: &mut App| themes::set_mode(app, mode));
        group = group.child(if on { b.fill(t.active) } else { b.hover(t.hover) });
    }
    group
}

const TILE: f32 = 104.0;
const GAP: f32 = 4.0;

/// As many equal columns as fit.
fn columns(width: f32) -> usize {
    (((width + GAP) / (TILE + GAP)).floor() as usize).max(1)
}

/// Every theme as a small picture of the app in it. The arrow keys move the choice.
fn tiles(app: &App, t: &Theme, width: f32) -> El {
    let now = themes::choice(&app.prefs).1.id;
    let columns = columns(width + 12.0);
    let mut grid = col().key("theme-style").role("radiogroup").label("Theme").w(width + 12.0).ml(-6.0).gap(GAP).on_key(move |app: &mut App, e: &KeyEvent, tx: &mut Tx| {
        let at = THEMES.iter().position(|d| d.id == now).unwrap_or_default();
        let Some(next) = arrow(e, at, THEMES.len()) else { return false };
        themes::set_style(app, THEMES[next].id);
        tx.focus_and_reveal(format!("theme-tile-{}", THEMES[next].id), true);
        true
    });
    let each = (width + 12.0 + GAP) / columns as f32 - GAP;
    for line in THEMES.chunks(columns) {
        grid = grid.child(row().w_full().gap(GAP).children(line.iter().map(|d| tile(t, d, d.id == now).w(each))));
    }
    grid
}

fn tile(t: &Theme, def: &'static Definition, on: bool) -> El {
    let e = col()
        .key(format!("theme-tile-{}", def.id))
        .role("radio")
        .label(def.label)
        .checked(on)
        .gap(6.0)
        .padding(6.0)
        .radius(RADIUS)
        .focusable(true)
        .tab_index(if on { 0 } else { -1 })
        .child(picture(t, &Palette::of(def, t.dark)))
        .child(row().w_full().px(2.0).child(label(def.label, LABEL, if on { t.text } else { t.muted }).truncate().shrink()))
        .on_press(move |app: &mut App| themes::set_style(app, def.id));
    if on { e.fill(t.active) } else { e.hover(t.hover) }
}

fn picture(t: &Theme, p: &Palette) -> El {
    let line = |w: f32, c: Color| row().w_full().child(el().w_frac(w).h(4.0).radius(2.0).fill(c));
    let quiet = p.muted.alpha(0.7);
    let side = col().w_frac(1.0 / 3.0).h_full().gap(4.0).padding(6.0).fill(p.panel).children([0.8, 0.6, 0.7].map(|w| line(w, quiet)));
    let dots = row().gap(4.0).children([p.accent, p.green, p.orange].map(|c| el().size(6.0, 6.0).radius(3.0).fill(c)));
    let page = col().grow(1.0).shrink().h_full().gap(4.0).padding(6.0).child(line(0.75, p.text.alpha(0.8))).child(line(0.45, quiet)).child(el().grow(1.0)).child(dots);
    row().w_full().h(48.0).radius(RADIUS_SM).border(1.0, t.border).fill(p.bg).clip_rounded(RADIUS_SM).a11y_hidden().child(side).child(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_themes_in_a_row_as_fit() {
        assert_eq!([50.0, 104.0, 211.0, 212.0, 660.0].map(columns), [1, 1, 1, 2, 6]);
    }
}
