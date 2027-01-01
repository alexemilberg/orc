//! orc's colour and text tokens (`desktop/src/renderer/tokens.css`, `DESIGN.md`) and rune-kit's theme made from them.
#![allow(dead_code, reason = "the design system's roles, not all of them on screen yet")]

use rune::{Color, TextStyle, hex, oklch};
use rune_kit::Kit;

pub const FONTS: &[&[u8]] =
    &[include_bytes!("../assets/geist-latin-wght-normal.woff2"), include_bytes!("../assets/geist-mono-latin-wght-normal.woff2")];

const fn style(size: f32, weight: f32, line: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(line)
}

/// 11px: tight pills.
pub const MICRO: TextStyle = style(11.0, 400.0, 15.0);
pub const CAPTION: TextStyle = style(12.0, 400.0, 17.0);
/// Secondary chrome, sidebar rows.
pub const LABEL: TextStyle = style(13.0, 400.0, 19.0);
/// Buttons, fields, page titles.
pub const CONTROL: TextStyle = style(14.0, 400.0, 20.0);
pub const BODY: TextStyle = style(15.0, 400.0, 23.0);
/// Dialog titles.
pub const SUBTITLE: TextStyle = style(16.0, 500.0, 22.0);
/// Empty states.
pub const HEADING: TextStyle = style(18.0, 500.0, 26.0);

pub const RADIUS_SM: f32 = 6.0;
/// Buttons, fields and rows.
pub const RADIUS: f32 = 8.0;
pub const RADIUS_LG: f32 = 10.0;
/// Dialogs and panels.
pub const RADIUS_PANEL: f32 = 14.0;
pub const RADIUS_COMPOSER: f32 = 20.0;

pub fn weight(font: TextStyle, weight: f32) -> TextStyle {
    TextStyle { weight, ..font }
}

/// A status-coloured row: its fill, the fill under the pointer, and its text.
#[derive(Clone, Copy, PartialEq)]
pub struct Tint {
    pub fill: Color,
    pub hover: Color,
    pub text: Color,
}

impl Tint {
    /// For a button on a row that may be filled: where the row has this same fill, fill and text swap.
    pub fn over(self, row: Option<Tint>) -> Self {
        if row == Some(self) { Self { fill: self.text, hover: self.text, text: self.fill } } else { self }
    }
}

pub struct Theme {
    pub dark: bool,
    pub kit: Kit,
    pub background: Color,
    pub sidebar: Color,
    pub card: Color,
    pub popover: Color,
    /// `--secondary` / `--muted`: a quiet filled surface.
    pub secondary: Color,
    pub text: Color,
    /// `--muted-foreground`.
    pub muted: Color,
    pub passive: Color,
    pub border: Color,
    /// `--input`: a field's fill, a stronger hairline.
    pub input: Color,
    pub ring: Color,
    /// `--color-interactive-hover` and `-active`.
    pub hover: Color,
    pub active: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub brand: Color,
    pub on_brand: Color,
    pub brand_text: Color,
    pub link_hover: Color,
    /// A file chip in a message.
    pub file_fill: Color,
    pub file_hover: Color,
    pub file_text: Color,
    pub danger: Color,
    pub working: Color,
    pub needs_you: Color,
    pub validating: Color,
    pub in_review: Color,
    pub ready: Color,
    pub merged: Color,
    pub scrim: Color,
    pub scrollbar: Color,
    pub scrollbar_hover: Color,
    pub tint_working: Tint,
    pub tint_asking: Tint,
    pub tint_ready: Tint,
    pub tint_failed: Tint,
    /// Project markers, in the order projects take them: magenta, cyan, blue, green, yellow, red.
    pub hues: [Color; 6],
}

fn c(s: &str) -> Color {
    hex(s).expect("a colour literal")
}

fn tint(fill: &str, hover: &str, text: &str) -> Tint {
    Tint { fill: c(fill), hover: c(hover), text: c(text) }
}

impl Theme {
    /// The default theme, "Orchestrate". `settings::themes` makes the named ones.
    pub fn orchestrate(dark: bool) -> Self {
        if dark { Self::orchestrate_dark() } else { Self::orchestrate_light() }
    }

    fn orchestrate_dark() -> Self {
        let text = oklch(0.970, 0.002, 85.0);
        let background = oklch(0.222, 0.002, 75.0);
        let brand = c("#338ad3");
        Self {
            dark: true,
            kit: Kit::neutral(true),
            background,
            sidebar: oklch(0.192, 0.002, 75.0),
            card: oklch(0.260, 0.002, 75.0),
            popover: oklch(0.260, 0.002, 75.0),
            secondary: oklch(0.303, 0.002, 75.0),
            text,
            muted: oklch(0.730, 0.003, 80.0),
            passive: oklch(0.48, 0.0, 0.0),
            border: Color::WHITE.alpha(0.07),
            input: Color::WHITE.alpha(0.04),
            ring: oklch(0.620, 0.002, 75.0),
            hover: text.alpha(0.04),
            active: text.alpha(0.07),
            primary: oklch(0.905, 0.002, 85.0),
            on_primary: background,
            brand,
            on_brand: Color::WHITE,
            brand_text: c("#66a4de"),
            link_hover: c("#88b8e5"),
            file_fill: brand.alpha(0.16),
            file_hover: brand.alpha(0.24),
            file_text: c("#b4cfe8"),
            danger: c("#fb4934"),
            working: c("#60a5fa"),
            needs_you: c("#f06445"),
            validating: c("#e58bb5"),
            in_review: c("#f59e0b"),
            ready: c("#4ade80"),
            merged: c("#c084fc"),
            scrim: background.alpha(0.85),
            scrollbar: text.alpha(0.26),
            scrollbar_hover: text.alpha(0.45),
            tint_working: tint("#60a5fa", "#74b0fc", "#1b3453"),
            tint_asking: tint("#facc15", "#fbd34e", "#614e03"),
            tint_ready: tint("#4ade80", "#69e390", "#17552e"),
            tint_failed: tint("#ff6467", "#ff7a79", "#551c1d"),
            hues: ["#c678dd", "#56b6c2", "#5b9cff", "#44c97a", "#e5c34b", "#f05d5e"].map(c),
        }
        .with_kit()
    }

    fn orchestrate_light() -> Self {
        let text = oklch(0.180, 0.002, 70.0);
        let background = oklch(0.985, 0.002, 85.0);
        let brand = c("#338ad3");
        Self {
            dark: false,
            kit: Kit::neutral(false),
            background,
            sidebar: oklch(0.968, 0.002, 80.0),
            card: Color::WHITE,
            popover: Color::WHITE,
            secondary: oklch(0.955, 0.002, 80.0),
            text,
            muted: oklch(0.480, 0.003, 70.0),
            passive: oklch(0.62, 0.0, 0.0),
            border: Color::BLACK.alpha(0.08),
            input: Color::BLACK.alpha(0.04),
            ring: oklch(0.64, 0.0, 0.0),
            hover: text.alpha(0.04),
            active: text.alpha(0.07),
            primary: oklch(0.240, 0.002, 70.0),
            on_primary: oklch(0.970, 0.002, 85.0),
            brand,
            on_brand: Color::WHITE,
            brand_text: c("#2f6da4"),
            link_hover: c("#295984"),
            file_fill: brand.alpha(0.12),
            file_hover: brand.alpha(0.18),
            file_text: c("#1d3346"),
            danger: c("#9d0006"),
            working: c("#2563eb"),
            needs_you: c("#c2412d"),
            validating: c("#9b4871"),
            in_review: c("#d97706"),
            ready: c("#16a34a"),
            merged: c("#9333ea"),
            scrim: text.alpha(0.45),
            scrollbar: text.alpha(0.26),
            scrollbar_hover: text.alpha(0.45),
            tint_working: tint("#2563eb", "#1d52c6", "#e8f0ff"),
            tint_asking: tint("#ca8a04", "#d1983e", "#422a00"),
            tint_ready: tint("#16a34a", "#45ae60", "#022a0e"),
            tint_failed: tint("#e7000b", "#c30008", "#ffffff"),
            hues: ["#7b5799", "#3d7a7a", "#3b5aa6", "#2e6b3e", "#87660f", "#a13c37"].map(c),
        }
        .with_kit()
    }

    /// Gives rune-kit's components these colours. Call it last on every theme made.
    pub fn with_kit(mut self) -> Self {
        let mut kit = Kit::neutral(self.dark);
        kit.c.page = self.background;
        kit.c.bg_base = self.background;
        kit.c.layer_01 = self.card;
        kit.c.layer_02 = self.popover;
        kit.c.layer_03 = self.secondary;
        kit.c.text_base = self.text;
        kit.c.text_muted = self.muted;
        kit.c.text_faint = self.passive;
        kit.c.text_accent = self.brand_text;
        kit.c.border_focus = self.ring;
        kit.c.scrim = self.scrim;
        kit.c.surface_raised = self.popover;
        // `--color-border-overlay`: menus and popovers are told apart by their fill and shadow.
        kit.metrics.popover = Some(rune_kit::PopoverMetrics { border_color: Some(self.text.alpha(0.02)), ..rune_kit::PopoverMetrics::kit(&kit) });
        kit.roles.code = Some(self.brand_text);
        kit.ty.body = BODY;
        kit.ty.ui = CONTROL;
        kit.ty.mono = style(13.0, 400.0, 20.0).mono();
        self.kit = kit;
        self
    }
}

/// Code colours (`--color-term-*` as `styles.css` gives them to code blocks).
pub fn syntax(t: &Theme) -> rune_kit::syntax::SyntaxTheme {
    use rune_kit::syntax::{Syntax as S, SyntaxTheme};
    let [magenta, cyan, blue, green, yellow, red] = t.hues;
    let kinds: [(Color, &[S]); 8] = [
        (t.text, &[S::Variable]),
        (t.muted, &[S::Comment, S::Punctuation, S::Operator, S::Parameter]),
        (magenta, &[S::Keyword, S::Heading]),
        (green, &[S::String, S::Regex, S::Inserted]),
        (yellow, &[S::Number, S::Link]),
        (blue, &[S::Function]),
        (cyan, &[S::Type]),
        (red, &[S::Property, S::Attribute, S::Deleted]),
    ];
    kinds.iter().fold(SyntaxTheme::from_kit(&t.kit), |theme, (ink, kinds)| kinds.iter().fold(theme, |theme, kind| theme.with(*kind, *ink)))
}

/// A window's Close button under the pointer, and pressed: Windows' own red in every theme.
pub fn caption_close() -> (Color, Color) {
    (c("#c42b1c"), c("#a92015"))
}
