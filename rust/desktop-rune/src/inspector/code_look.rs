//! How files and diffs look: font, size and syntax theme, as the settings have them (`lib/code-view.ts`).
//! Without a choice they look like the rest of the app.

use std::rc::Rc;

use rune::{Color, El, Family, Span, TextStyle};
use rune_kit::syntax::{Highlight, Paint, Syntax, SyntaxTheme};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::prefs::Prefs;
use crate::theme::{self, Theme};

use crate::settings::{palettes::{Definition, THEMES}, themes};

pub const KEY: &str = "orc.code-view";

pub const SIZES: [u32; 11] = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24];
const DEFAULT_SIZE: u32 = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    /// An installed font's family; None for the app's own code font.
    pub font: Option<String>,
    pub size: u32,
    /// None follows the app's theme.
    pub theme: Option<String>,
}

impl Default for Choice {
    fn default() -> Self {
        Self { font: None, size: DEFAULT_SIZE, theme: None }
    }
}

/// A family name that is safe inside a quoted list of fonts.
pub fn is_font_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 100 && !name.chars().any(|c| matches!(c, '"' | '\\') || c.is_control())
}

pub fn named(id: &str) -> Option<&'static Definition> {
    THEMES.iter().find(|t| t.id == id)
}

impl Choice {
    pub fn read(prefs: &Prefs) -> Self {
        prefs.get::<Value>(KEY).map(|v| Self::parse(&v)).unwrap_or_default()
    }

    fn parse(v: &Value) -> Self {
        Self {
            font: v["font"].as_str().filter(|f| is_font_name(f)).map(str::to_owned),
            size: v["size"].as_u64().and_then(|s| SIZES.into_iter().find(|n| u64::from(*n) == s)).unwrap_or(DEFAULT_SIZE),
            theme: v["theme"].as_str().filter(|id| named(id).is_some()).map(str::to_owned),
        }
    }
}

/// Everything a file or diff is drawn with.
#[derive(Clone)]
pub struct Look {
    /// The app's theme, or one in the code theme's colours.
    pub t: Rc<Theme>,
    pub syntax: SyntaxTheme,
    pub font: TextStyle,
    /// Whole points, so rows meet without a seam.
    pub line: f32,
}

impl Look {
    pub fn new(t: &Rc<Theme>, choice: &Choice) -> Self {
        let family = match choice.font.as_deref().filter(|f| is_font_name(f)) {
            Some(name) => Family::try_intern(&format!("\"{name}\", \"Geist Mono\"")).unwrap_or(Family::Mono),
            None => Family::Mono,
        };
        let line = (choice.size as f32 * 1.65).round();
        let font = TextStyle { family, ..TextStyle::new(choice.size as f32, 400.0).lh(line) };
        let t = match choice.theme.as_deref().and_then(named) {
            Some(own) => {
                let t = themes::build(own, t.dark);
                Rc::new(Theme { danger: t.hues[5], ..t })
            }
            None => t.clone(),
        };
        Self { syntax: theme::syntax(&t), t, font, line }
    }

    /// A line of code in its colours; an empty one keeps its height.
    pub fn code(&self, line: &str, paint: &[Highlight]) -> El {
        let text = if line.is_empty() { " " } else { line };
        let spans: Rc<[Span]> = paint
            .iter()
            .filter(|(range, _)| line.get(range.clone()).is_some())
            .map(|(range, paint)| {
                let span = Span { color: Some(self.syntax.paint(*paint)), ..Span::new(range.start, range.end) };
                if *paint == Paint::Kind(Syntax::Comment) { span.italic() } else { span }
            })
            .collect();
        El::rich_shared(text, spans).font(self.font).color(self.t.text).mono_tab_columns(const { std::num::NonZeroU8::new(8).unwrap() }).nowrap()
    }

    /// Text beside the code that a copy leaves out: line numbers and marks.
    pub fn gutter(&self, text: String, color: Color) -> El {
        rune::text(text).font(self.font).color(color).nowrap().unselectable()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_stored_choice_keeps_only_what_makes_sense() {
        assert_eq!(Choice::parse(&json!({"font": "Iosevka", "size": 16, "theme": "vercel"})), Choice { font: Some("Iosevka".into()), size: 16, theme: Some("vercel".into()) });
        for odd in [json!(null), json!([1]), json!({"font": "a\"; b", "size": 17, "theme": "nope"}), json!({"font": " ", "size": "12"})] {
            assert_eq!(Choice::parse(&odd), Choice::default(), "{odd}");
        }
        let choice = Choice { size: 14, ..Choice::default() };
        assert_eq!(Choice::parse(&serde_json::to_value(&choice).unwrap()), choice);
    }

    #[test]
    fn a_code_theme_brings_its_own_colours_in_both_modes() {
        let choice = Choice { theme: Some("vercel".into()), ..Choice::default() };
        let look = |dark, choice| Look::new(&Rc::new(Theme::orchestrate(dark)), choice);
        assert_eq!((look(true, &choice).t.background, look(true, &choice).line), (rune::Color::srgb(0x0a0a0a), 20.0));
        assert_ne!(look(false, &choice).t.background, look(true, &choice).t.background);
        let app = look(true, &Choice::default());
        assert_eq!((app.t.background, app.syntax.color(Syntax::Keyword)), (Theme::orchestrate(true).background, rune::Color::srgb(0xc678dd)));
    }
}
