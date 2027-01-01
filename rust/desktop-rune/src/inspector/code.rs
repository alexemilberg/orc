//! A text cut into lines and coloured, made off the UI thread (`lib/diff-highlight.ts`).

use std::ops::Range;

use rune_kit::syntax::{Highlight, SyntaxSession, lang_for_path};

/// Above this size a text stays plain.
const MAX_HIGHLIGHT_CHARS: usize = 100_000;

#[derive(Debug, Default)]
pub struct Code {
    text: String,
    lines: Vec<Range<usize>>,
    /// Per line, by byte in the line; empty where the text stays plain.
    paint: Vec<Vec<Highlight>>,
}

impl Code {
    pub fn new(text: String, path: &str) -> Self {
        let paint = match language(path) {
            Some(lang) if !text.is_empty() && text.len() <= MAX_HIGHLIGHT_CHARS => highlight(&text, lang),
            _ => Vec::new(),
        };
        let start = text.as_ptr() as usize;
        let lines = text
            .lines()
            .map(|l| {
                let from = l.as_ptr() as usize - start;
                from..from + l.len()
            })
            .collect();
        Self { text, lines, paint }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn line(&self, at: usize) -> &str {
        self.lines.get(at).map_or("", |r| &self.text[r.clone()])
    }

    pub fn lines(&self) -> Vec<&str> {
        self.lines.iter().map(|r| &self.text[r.clone()]).collect()
    }

    pub fn paint(&self, at: usize) -> &[Highlight] {
        self.paint.get(at).map_or(&[], Vec::as_slice)
    }
}

fn highlight(text: &str, lang: &str) -> Vec<Vec<Highlight>> {
    let mut session = SyntaxSession::new(Some(lang), text);
    session.flush();
    (0..session.line_count()).map(|i| session.line_highlights(i).map(|l| l.highlights).unwrap_or_default()).collect()
}

/// rune's name for a file's language, with the names it does not know.
fn language(path: &str) -> Option<&'static str> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    let more = match name.rsplit('.').next().unwrap_or_default() {
        _ if name == "cargo.lock" => "a.toml",
        _ if name == "containerfile" || name.starts_with("dockerfile") => "Dockerfile",
        "csproj" | "props" | "targets" | "svg" | "xaml" => "a.xml",
        "webmanifest" => "a.json",
        "bashrc" | "zshrc" => "a.sh",
        "psd1" | "psm1" => "a.ps1",
        "pyi" => "a.py",
        "cts" => "a.ts",
        _ => &name,
    };
    lang_for_path(more)
}

/// How wide a line is in characters: tabs go to every 8th column, and wide (CJK) characters take two.
pub fn columns(line: &str) -> usize {
    line.chars().fold(0, |at, c| match c {
        '\t' => at + 8 - at % 8,
        '\u{1100}'.. => at + 2,
        _ => at + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_over_lines_keeps_its_colour_on_each() {
        let c = Code::new("/* one\r\n two */\r\nlet x = \"å\";\n".into(), "a.rs");
        assert_eq!(c.lines(), ["/* one", " two */", "let x = \"å\";"]);
        assert_eq!(c.paint(0)[0].1, c.paint(1)[0].1);
        assert!((0..3).all(|i| c.paint(i).iter().all(|(r, _)| c.line(i).get(r.clone()).is_some())));
        assert!(c.paint(9).is_empty() && c.line(9).is_empty());
    }

    #[test]
    fn unknown_and_huge_texts_stay_plain() {
        assert!(Code::new("let x = 1;".into(), "notes.txt").paint.is_empty());
        assert!(Code::new("let x = 1;\n".repeat(20_000), "a.rs").paint.is_empty());
        assert!(["Dockerfile", "x/Cargo.lock", "a.csproj", "a.tsx", "a.py", "b.md"].iter().all(|p| language(p).is_some()));
    }

    #[test]
    fn a_line_is_as_wide_as_it_draws() {
        assert_eq!((columns("a\tb"), columns("\t\t"), columns("日本")), (9, 16, 4));
    }
}
