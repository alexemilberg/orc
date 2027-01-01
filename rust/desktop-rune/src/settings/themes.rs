//! The user's appearance (`lib/theme.ts`), and the named themes made from their palettes (`lib/theme-tokens.ts`).

use std::rc::Rc;

use rune::{Color, ColorScheme, hex};
use rune_kit::Kit;

use super::palettes::{Definition, THEMES};
use crate::app::App;
use crate::prefs::Prefs;
use crate::theme::{Theme, Tint};

const MODE_KEY: &str = "orc.theme";
const STYLE_KEY: &str = "orc.theme-style";
const DEFAULT_STYLE: &str = "orchestrate";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [Self::System, Self::Light, Self::Dark].into_iter().find(|m| m.id() == id)
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }

    pub fn scheme(self) -> ColorScheme {
        match self {
            Self::System => ColorScheme::System,
            Self::Light => ColorScheme::Light,
            Self::Dark => ColorScheme::Dark,
        }
    }
}

/// The chosen mode and named theme; anything unknown reads as the default.
pub fn choice(prefs: &Prefs) -> (Mode, &'static Definition) {
    let mode = prefs.get::<String>(MODE_KEY).and_then(|m| Mode::from_id(&m)).unwrap_or_default();
    (mode, definition(&prefs.get::<String>(STYLE_KEY).unwrap_or_default()))
}

fn definition(id: &str) -> &'static Definition {
    THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0])
}

pub fn build(def: &Definition, dark: bool) -> Theme {
    if def.id == DEFAULT_STYLE { Theme::orchestrate(dark) } else { derive(&Palette::of(def, dark), dark) }
}

pub fn set_mode(app: &mut App, mode: Mode) {
    app.prefs.set(MODE_KEY, mode.id());
    sync(app, app.settings.system_dark);
}

pub fn set_style(app: &mut App, id: &str) {
    app.prefs.set(STYLE_KEY, definition(id).id);
    apply(app);
}

/// Whether the saved mode is not the one on screen: another feature saved it, or the system changed.
/// `dark` is what a window reports, which is the forced mode's while there is one.
pub fn is_stale(app: &App, dark: bool) -> bool {
    let mode = choice(&app.prefs).0;
    mode != app.settings.mode || (mode == Mode::System && dark != app.theme.dark)
}

/// Puts the saved mode on screen, in the windows' own parts too. `system_dark` is the operating system's.
pub fn sync(app: &mut App, system_dark: bool) {
    let mode = choice(&app.prefs).0;
    if mode != app.settings.mode {
        app.settings.mode = mode;
        app.handle.set_color_scheme(mode.scheme());
    } else if mode == Mode::System {
        app.settings.system_dark = system_dark;
    }
    apply(app);
}

fn apply(app: &mut App) {
    let (mode, def) = choice(&app.prefs);
    app.theme = Rc::new(build(def, mode.is_dark(app.settings.system_dark)));
}

pub struct Palette {
    pub bg: Color,
    sidebar: Color,
    pub panel: Color,
    element: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    primary: Color,
    red: Color,
    pub orange: Color,
    yellow: Color,
    pub green: Color,
    blue: Color,
    purple: Color,
    cyan: Color,
}

impl Palette {
    pub fn of(def: &Definition, dark: bool) -> Self {
        let c = if dark { def.dark } else { def.light }.map(Color::srgb);
        let [bg, sidebar, panel, element, text, muted, accent, primary, red, orange, yellow, green, blue, purple, cyan] = c;
        Self { bg, sidebar, panel, element, text, muted, accent, primary, red, orange, yellow, green, blue, purple, cyan }
    }
}

/// Rounded to the eight bits a CSS colour has, so every value matches the Electron app's.
fn rounded(c: Color) -> Color {
    hex(&c.hex()).unwrap_or(c)
}

/// `amount` of the way to `to` in OKLab.
fn mix(from: Color, to: Color, amount: f32) -> Color {
    let (a, b) = (from.to_oklab(), to.to_oklab());
    rounded(Color::from_oklab(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount)))
}

/// CSS's `color-mix(in srgb, …)`.
fn mix_srgb(from: Color, to: Color, amount: f32) -> Color {
    let bytes = |c: Color| u32::from_str_radix(&c.hex()[1..7], 16).unwrap_or_default().to_be_bytes();
    let (a, b) = (bytes(from), bytes(to));
    let [_, r, g, b] = std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * amount).round() as u8);
    Color::srgb_u8(r, g, b)
}

/// A button's label: white until the fill is clearly light (22% past the even point).
fn text_on(fill: Color) -> Color {
    let even = (0.05f32 * 1.05).sqrt() - 0.05;
    if fill.luminance() < even + (1.0 - even) * 0.22 { Color::WHITE } else { Color::BLACK }
}

/// What a row tint's text must clear on its fill: WCAG AA for body text.
const ROW_TINT_MIN_CONTRAST: f32 = 4.5;

/// The fill's own hue, taken towards black or white just far enough to read on it.
fn text_on_tint(fill: Color) -> Color {
    for step in 10..=20 {
        let amount = step as f32 * 0.05;
        let dark = mix(fill, Color::BLACK, amount);
        let light = mix(fill, Color::WHITE, amount);
        let best = if dark.contrast(fill) >= light.contrast(fill) { dark } else { light };
        if best.contrast(fill) >= ROW_TINT_MIN_CONTRAST {
            return best;
        }
    }
    if Color::BLACK.contrast(fill) >= Color::WHITE.contrast(fill) { Color::BLACK } else { Color::WHITE }
}

/// A status-coloured sidebar row. Under the pointer the fill moves away from the text.
fn row_tint(fill: Color) -> Tint {
    let text = text_on_tint(fill);
    let away = if text.contrast(Color::BLACK) < text.contrast(Color::WHITE) { Color::WHITE } else { Color::BLACK };
    Tint { fill, hover: mix(fill, away, 0.12), text }
}

fn derive(p: &Palette, dark: bool) -> Theme {
    let bright = |c: Color| mix(c, if dark { Color::WHITE } else { p.text }, 0.22);
    let shared = Theme::orchestrate(dark);
    let (wash, wash_hover, wash_text) = if dark { (0.16, 0.24, 0.55) } else { (0.12, 0.18, 0.60) };
    Theme {
        dark,
        kit: Kit::neutral(dark),
        background: p.bg,
        sidebar: p.sidebar,
        card: p.panel,
        // Lifted off the canvas: lighter than panels in dark, near white in light.
        popover: if dark { mix(p.panel, p.element, 0.6) } else { mix(p.panel, Color::WHITE, 0.6) },
        secondary: p.element,
        text: p.text,
        muted: p.muted,
        passive: mix(p.bg, p.text, 0.5),
        border: rounded(p.text.alpha(if dark { 0.09 } else { 0.11 })),
        input: rounded(p.text.alpha(if dark { 0.06 } else { 0.07 })),
        ring: p.accent,
        hover: p.text.alpha(0.04),
        active: p.text.alpha(0.07),
        primary: p.primary,
        on_primary: text_on(p.primary),
        brand: p.accent,
        on_brand: text_on(p.accent),
        brand_text: p.accent,
        link_hover: bright(p.accent),
        file_fill: p.accent.alpha(wash),
        file_hover: p.accent.alpha(wash_hover),
        file_text: mix_srgb(p.accent, p.text, wash_text),
        danger: shared.danger,
        working: p.blue,
        needs_you: p.orange,
        // Palettes have no pink; red and purple mixed stays apart from the other states.
        validating: mix(p.red, p.purple, 0.5),
        in_review: mix(p.orange, p.yellow, 0.5),
        ready: p.green,
        merged: p.purple,
        scrim: if dark { p.bg.alpha(0.85) } else { p.text.alpha(0.45) },
        scrollbar: p.text.alpha(0.26),
        scrollbar_hover: p.text.alpha(0.45),
        tint_working: row_tint(p.blue),
        tint_asking: row_tint(p.yellow),
        tint_ready: row_tint(p.green),
        tint_failed: row_tint(p.red),
        hues: [p.purple, p.cyan, p.blue, p.green, p.yellow, p.red],
    }
    .with_kit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn each() -> impl Iterator<Item = (&'static Definition, bool)> {
        THEMES.iter().flat_map(|t| [(t, true), (t, false)])
    }

    #[test]
    fn reads_the_saved_choice_and_ignores_what_it_does_not_know() {
        let mut p = Prefs::memory();
        let read = |p: &Prefs| (choice(p).0, choice(p).1.id);
        assert_eq!(read(&p), (Mode::System, "orchestrate"));
        p.set(MODE_KEY, "light");
        p.set(STYLE_KEY, "gruvbox");
        assert_eq!(read(&p), (Mode::Light, "gruvbox"));
        p.set(MODE_KEY, "sepia");
        p.set(STYLE_KEY, "not-a-theme");
        assert_eq!(read(&p), (Mode::System, "orchestrate"));
        assert!(!Mode::System.is_dark(false) && Mode::Dark.is_dark(false));
    }

    #[test]
    fn every_palette_matches_its_mode_and_reads_well() {
        for (def, dark) in each().skip(2) {
            let (p, at) = (Palette::of(def, dark), format!("{} dark={dark}", def.id));
            assert_eq!(p.bg.to_oklab()[0] < 0.5, dark, "{at}");
            assert!([p.bg, p.panel, p.sidebar].iter().all(|s| p.text.contrast(*s) >= 7.0), "{at}");
            assert!(p.muted.contrast(p.bg) >= 4.5, "{at}");
            assert!([p.accent, p.red, p.orange, p.yellow, p.green, p.blue, p.purple].iter().all(|c| c.contrast(p.bg) >= 3.0), "{at}");
        }
    }

    #[test]
    fn button_labels_prefer_white() {
        for (fill, white) in [(0x0078d4, true), (0x4493f8, true), (0xcba6f7, false), (0xffdf60, false), (0x000000, true), (0xffffff, false)] {
            assert_eq!(text_on(Color::srgb(fill)) == Color::WHITE, white, "{fill:06x}");
        }
    }

    #[test]
    fn row_tints_stay_readable_at_rest_and_under_the_pointer() {
        for (def, dark) in each() {
            let p = Palette::of(def, dark);
            for t in [p.blue, p.yellow, p.green, p.red].map(row_tint) {
                assert!(t.text.contrast(t.fill) >= ROW_TINT_MIN_CONTRAST && t.text.contrast(t.hover) >= ROW_TINT_MIN_CONTRAST, "{} {dark}", def.id);
            }
        }
    }

    #[test]
    fn orchestrates_own_row_tints_are_the_derived_ones() {
        for dark in [true, false] {
            let (p, t) = (Palette::of(&THEMES[0], dark), Theme::orchestrate(dark));
            let hexes = |t: Tint| [t.fill, t.hover, t.text].map(Color::hex);
            for (fill, own) in [(p.blue, t.tint_working), (p.yellow, t.tint_asking), (p.green, t.tint_ready), (p.red, t.tint_failed)] {
                assert_eq!(hexes(row_tint(fill)), hexes(own));
            }
        }
    }

    #[test]
    fn validating_stays_apart_from_the_other_states() {
        for (def, dark) in each().skip(2) {
            let t = build(def, dark);
            assert!([t.in_review, t.working, t.ready].iter().all(|c| *c != t.validating), "{}", def.id);
        }
    }
}
