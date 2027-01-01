//! The rules of the file tab's viewers (`lib/file-view.ts`): which files are images or markdown, how a markdown
//! document's own links resolve, and what an edited file is saved as.

use crate::prefs::Prefs;

fn has_extension(path: &str, of: &[&str]) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| of.iter().any(|o| e.eq_ignore_ascii_case(o)))
}

pub fn is_markdown(path: &str) -> bool {
    has_extension(path, &["md", "markdown", "mdown", "mkd"])
}

pub fn is_svg(path: &str) -> bool {
    has_extension(path, &["svg"])
}

/// `1.4 MB`.
pub fn size_words(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..0x10_0000 => format!("{} KB", (bytes as f64 / 1024.0).round()),
        _ => format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0),
    }
}

const ZOOM_STEPS: [f32; 12] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0];

/// The next zoom step above (or below) a scale; the scale itself at the end.
pub fn next_zoom(scale: f32, closer: bool) -> f32 {
    // A scale a hair off a step (a fitted 0.7499) counts as on it.
    let found = if closer { ZOOM_STEPS.into_iter().find(|s| *s > scale * 1.01) } else { ZOOM_STEPS.into_iter().rfind(|s| *s < scale * 0.99) };
    found.unwrap_or(scale)
}

/// Where a document's link leads, relative to the worktree: from the document's own folder, or with a leading slash
/// from the worktree, as code hosts read it. A Windows drive path is left alone.
pub fn resolve(document: &str, target: &str) -> String {
    let path = target.replace('\\', "/");
    if path.as_bytes().get(1..3) == Some(b":/") {
        return path;
    }
    let from = document.replace('\\', "/");
    let mut out: Vec<&str> = if path.starts_with('/') { Vec::new() } else { from.split('/').collect() };
    out.pop();
    for part in path.split('/') {
        match part {
            // Above the worktree stays visible in the path, for the daemon to refuse.
            ".." if out.last().is_some_and(|l| *l != "..") => drop(out.pop()),
            "" | "." => {}
            part => out.push(part),
        }
    }
    out.join("/")
}

/// A markdown file ready to be drawn as a page.
#[derive(Debug, Default, PartialEq)]
pub struct Page {
    pub text: String,
    /// Where each heading starts, and its anchor as code hosts name it: `## What's new?` is `whats-new`, and a
    /// repeated one is `name-1`.
    pub headings: Vec<(usize, String)>,
    /// What its images name, as written.
    pub images: Vec<String>,
}

fn anchor(heading: &str) -> String {
    let kept = heading.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect::<String>();
    kept.replace(' ', "-")
}

/// The document with its front matter as a YAML block, which markdown alone would take for a rule and a heading,
/// and without HTML comments, which are notes to whoever edits it.
pub fn page(text: &str) -> Page {
    let mut out = Page::default();
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).split_inclusive('\n');
    let is = |line: &&str, mark: &str| line.trim_end() == mark;
    if lines.clone().next().is_some_and(|l| is(&l, "---")) {
        let rest: Vec<&str> = lines.clone().skip(1).collect();
        if let Some(end) = rest.iter().position(|l| is(l, "---") || is(l, "...")).filter(|end| *end > 0) {
            out.text = format!("~~~~yaml\n{}~~~~\n", rest[..end].concat());
            lines.by_ref().take(end + 2).for_each(drop);
        }
    }
    let (mut fence, mut comment) = (None, false);
    let mut seen = std::collections::HashMap::<String, usize>::new();
    for line in lines {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| start.starts_with(m)).filter(|_| !comment);
        if fence.is_some() || mark.is_some() {
            fence = match (fence, mark) {
                (Some(open), Some(m)) if open == m => None,
                (None, m) => m,
                (open, _) => open,
            };
            out.text += line;
            continue;
        }
        let line = without_comments(line, &mut comment);
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&level) && line[level..].starts_with(' ') {
            let base = anchor(&line[level..].trim_end().trim_end_matches('#').replace(['`', '*'], ""));
            let count = seen.entry(base.clone()).or_default();
            out.headings.push((out.text.len(), if *count > 0 { format!("{base}-{count}") } else { base }));
            *count += 1;
        }
        for (at, _) in line.match_indices("![") {
            let target = line[at..].split_once("](").map(|(_, t)| t.trim_start_matches('<'));
            let target = target.and_then(|t| t.split([')', ' ', '>', '\n']).next()).unwrap_or_default();
            if !target.is_empty() && !out.images.iter().any(|i| i == target) {
                out.images.push(target.to_owned());
            }
        }
        out.text += &line;
    }
    out
}

/// A line without the comments in it; `inside` says whether one goes on to the next line.
fn without_comments(line: &str, inside: &mut bool) -> String {
    let (mut out, mut rest) = (String::new(), line);
    loop {
        if *inside {
            let Some((_, after)) = rest.split_once("-->") else {
                // Its line stays, so what is around it does not become one paragraph.
                return if out.is_empty() { "\n".into() } else { out };
            };
            (*inside, rest) = (false, after);
        }
        match rest.split_once("<!--").filter(|(before, _)| before.matches('`').count() % 2 == 0) {
            Some((before, after)) => {
                out += before;
                (*inside, rest) = (true, after);
            }
            None => return out + rest,
        }
    }
}

/// The text as an editor holds it, which knows no other line ending.
pub fn to_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Edited text with the line endings its file has (the more common one when mixed).
pub fn with_endings_of(text: &str, file: &str) -> String {
    let crlf = file.matches("\r\n").count() * 2 > file.matches('\n').count();
    if crlf { text.replace('\n', "\r\n") } else { text.to_owned() }
}

/// An edit not saved yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub text: String,
    /// The file's text when the edit began.
    pub base: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DraftState {
    Clean,
    Unsaved,
    /// The file changed too.
    Conflict,
}

pub fn draft_state(draft: Option<&Draft>, disk: &str) -> DraftState {
    match draft {
        Some(d) if d.text != to_lf(disk) => if d.base == disk { DraftState::Unsaved } else { DraftState::Conflict },
        _ => DraftState::Clean,
    }
}

/// The draft after the user changed the text; None once it is the file's again.
pub fn edit_draft(draft: Option<&Draft>, disk: &str, text: &str) -> Option<Draft> {
    let base = draft.filter(|_| draft_state(draft, disk) != DraftState::Clean).map_or(disk, |d| &d.base);
    (text != to_lf(disk)).then(|| Draft { text: text.to_owned(), base: base.to_owned() })
}

pub const VIEW_KEY: &str = "orc.markdown-view";

/// How markdown files are shown: the way last chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum View {
    Editor,
    Split,
    #[default]
    Preview,
}

impl View {
    pub fn id(self) -> &'static str {
        match self {
            Self::Editor => "editor",
            Self::Split => "split",
            Self::Preview => "preview",
        }
    }

    pub fn read(prefs: &Prefs) -> Self {
        let saved = prefs.get::<String>(VIEW_KEY).unwrap_or_default();
        [Self::Editor, Self::Split].into_iter().find(|v| v.id() == saved).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_files_and_sizes() {
        assert!(is_markdown("docs/A.MD") && !is_markdown("a.mdx") && !is_markdown("md") && is_svg("x.svg"));
        assert_eq!([12, 2048, 1_500_000].map(size_words), ["12 B", "2 KB", "1.4 MB"]);
    }

    #[test]
    fn zooms_by_steps() {
        assert_eq!([next_zoom(1.0, true), next_zoom(0.7499, true), next_zoom(0.6, false), next_zoom(16.0, true), next_zoom(0.1, false)], [1.5, 1.0, 0.5, 16.0, 0.1]);
    }

    #[test]
    fn links_resolve_from_the_document() {
        let of = |target| resolve("docs/guide/a.md", target);
        assert_eq!([of("b.md"), of("../x.png"), of("/README.md"), of("../../../up.md"), of("C:\\x.md")], ["docs/guide/b.md", "docs/x.png", "README.md", "../up.md", "C:/x.md"]);
    }

    #[test]
    fn a_page_has_front_matter_headings_and_images_and_no_comments() {
        assert_eq!(page("---\ntitle: x\n---\n# Hi\n").text, "~~~~yaml\ntitle: x\n~~~~\n# Hi\n");
        assert_eq!(page("---\n\nNo end").text, "---\n\nNo end");
        let text = "# What's `new`?\n<!-- a\nb --># not one\n```\n# code <!-- kept -->\n![no](x.png)\n```\n## Twice\n## Twice\n`<!--` ![i](../i.png \"t\") ![j](<k.svg>)\n";
        let got = page(text);
        assert_eq!(got.headings.iter().map(|(_, a)| a.as_str()).collect::<Vec<_>>(), ["whats-new", "not-one", "twice", "twice-1"]);
        assert!(got.headings.iter().all(|(at, _)| got.text[*at..].starts_with('#')));
        assert_eq!(got.images, ["../i.png", "k.svg"]);
        assert!(got.text.contains("code <!-- kept -->") && got.text.contains("`<!--`") && !got.text.contains("b -->"));
    }

    #[test]
    fn an_edit_is_a_draft_until_it_is_the_files_text_again() {
        let disk = "a\r\nb\r\n";
        let draft = edit_draft(None, disk, "a\nc\n");
        assert_eq!(draft_state(draft.as_ref(), disk), DraftState::Unsaved);
        assert_eq!(draft_state(draft.as_ref(), "changed"), DraftState::Conflict);
        assert_eq!(edit_draft(draft.as_ref(), "changed", "more").unwrap().base, disk);
        assert_eq!(edit_draft(draft.as_ref(), disk, "a\nb\n"), None);
        assert_eq!(with_endings_of("a\nc\n", disk), "a\r\nc\r\n");
        assert_eq!(with_endings_of("a\nc\n", "a\nb\r\nc\n"), "a\nc\n");
    }
}
