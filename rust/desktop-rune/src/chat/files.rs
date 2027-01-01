//! File names, change marks and the list of files a turn changed
//! (`TurnFiles.tsx`, `ChangeMarks.tsx`, `FilePath.tsx`).

use rune::{Color, El, Tx, col, row};

use super::rows::Rows;
use super::timeline::TurnFile;
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, LABEL, RADIUS, RADIUS_LG, Theme, weight};
use crate::ui::{self, Size, Variant, glyph, label};

/// Files listed before "Show all"; the rest open in place.
const SHOWN: usize = 4;

/// A path as the lists show it: relative to the worktree when inside it, with `/` between folders.
pub fn display_path(path: &str, root: Option<&str>) -> String {
    let path = path.replace('\\', "/");
    let Some(root) = root else { return path };
    let root = root.replace('\\', "/");
    let root = root.trim_end_matches('/');
    let bytes = root.as_bytes();
    let drive = bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let inside = path.get(..root.len()).is_some_and(|start| if drive { start.to_lowercase() == root.to_lowercase() } else { start == root });
    match path.get(root.len()..).and_then(|rest| rest.strip_prefix('/')) {
        Some(rest) if inside => rest.to_owned(),
        _ => path,
    }
}

/// How a file changed, as one coloured letter; a dot when the agent did not say.
pub fn status_mark(t: &Theme, status: Option<&str>) -> El {
    let (letter, name, ink) = match status {
        Some("added") => ("A", "Added", t.ready),
        Some("modified") => ("M", "Modified", t.in_review),
        Some("deleted") => ("D", "Deleted", t.danger),
        Some("untracked") => ("U", "Untracked", t.ready),
        Some("conflicted") => ("!", "Conflicted", t.danger),
        Some("renamed") => ("R", "Renamed", t.merged),
        _ => ("·", "", t.passive),
    };
    let mark = row().w(14.0).justify_center().child(label(letter, CAPTION.mono(), ink));
    if name.is_empty() { mark } else { mark.role("img").label(name) }
}

/// +/− for a file or a turn, leaving out a side with nothing on it.
pub fn change_counts(t: &Theme, additions: i64, deletions: i64) -> El {
    let mut counts = row().gap(4.0);
    for (sign, n, ink) in [("+", additions, t.ready), ("−", deletions, t.danger)] {
        if n != 0 {
            counts = counts.child(label(format!("{sign}{n}"), CAPTION.mono(), ink));
        }
    }
    counts
}

/// A file path in one row: the folder dimmed and giving way first, from its start, then the name.
pub fn file_path(t: &Theme, path: &str, ink: Color) -> El {
    let (dir, name) = path.rfind('/').map_or(("", path), |at| path.split_at(at + 1));
    let mut line = row().grow(1.0).shrink().min_w(0.0);
    if !dir.is_empty() {
        line = line.child(label(dir, CAPTION.mono(), t.passive).truncate_head().shrink().min_w(0.0));
    }
    line.child(label(name, CAPTION.mono(), ink).truncate().max_w_frac(1.0))
}

/// "Show all 9 files", or "Show fewer" once open.
pub fn show_all(t: &Theme, total: usize, open: bool, toggle: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let name = if open { "Show fewer".to_owned() } else { format!("Show all {total} files") };
    ui::button(name, Variant::Quiet)
        .size(Size::Xs)
        .icon(if open { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN })
        .on_press(toggle)
        .build(t)
        .key("show-all")
        .expanded(open)
        .self_start()
}

impl Rows<'_> {
    /// What a finished turn changed. Clicking a file opens its diff for this turn.
    pub fn turn_files(&self, key: &str, turn: &str, files: &[TurnFile]) -> El {
        let t = self.t;
        let open = self.app.chat.is_open(self.chat, key);
        let title = format!("{} {} changed", files.len(), if files.len() == 1 { "file" } else { "files" });
        let sum = |of: fn(&TurnFile) -> Option<i64>| files.iter().filter_map(of).sum();
        let head = row()
            .w_full()
            .h(28.0)
            .gap(8.0)
            .px(6.0)
            .center_y()
            .child(glyph(&icons::FILE_PEN, 14.0, t.muted))
            .child(label(&title, LABEL, t.muted).truncate().grow(1.0).shrink())
            .child(change_counts(t, sum(|f| f.additions), sum(|f| f.deletions)));
        let mut card = col().role("group").label(title).w_full().padding(6.0).radius(RADIUS_LG).fill(t.card).child(head);
        let root = self.app.data.session(self.chat).and_then(|s| s.folder());
        for file in files.iter().take(if open { files.len() } else { SHOWN }) {
            let path = display_path(&file.path, root);
            let (chat, raw, turn) = (self.chat.to_owned(), file.path.clone(), turn.to_owned());
            card = card.child(
                row()
                    .key(format!("file-{path}"))
                    .role("button")
                    .label(path.clone())
                    .help(format!("{path}: show the diff"))
                    .w_full()
                    .h(28.0)
                    .gap(8.0)
                    .px(6.0)
                    .center_y()
                    .radius(RADIUS)
                    .hover(t.hover)
                    .focusable(true)
                    .on_press(move |app: &mut App, tx: &mut Tx| super::view_turn_diff(app, &chat, &raw, &turn, tx))
                    .child(status_mark(t, file.status.as_deref()))
                    .child(file_path(t, &path, t.text))
                    .child(change_counts(t, file.additions.unwrap_or(0), file.deletions.unwrap_or(0))),
            );
        }
        if files.len() > SHOWN {
            card = card.child(show_all(t, files.len(), open, self.toggler(key)).mt(2.0));
        }
        card
    }
}

/// A message's size in words, as a file chip shows it.
pub fn file_size(bytes: u64) -> String {
    let kb = bytes as f64 / 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if kb.round() < 1024.0 {
        format!("{} KB", kb.round())
    } else if kb / 1024.0 < 10.0 {
        format!("{:.1} MB", kb / 1024.0)
    } else {
        format!("{} MB", (kb / 1024.0).round())
    }
}

/// An attached file's name and size; `action` is what can be done with it.
pub fn file_chip(t: &Theme, name: &str, size: u64, action: Option<El>) -> El {
    row()
        .help(name.to_owned())
        .h(28.0)
        .max_w(256.0)
        .gap(6.0)
        .pl(8.0)
        .pr(4.0)
        .center_y()
        .radius(RADIUS)
        .border(1.0, t.border)
        .fill(t.hover)
        .child(glyph(&icons::FILE_TEXT, 14.0, t.muted))
        .child(label(name, weight(LABEL, 400.0), t.text).truncate().shrink().min_w(0.0))
        .child(label(file_size(size), CAPTION, t.muted).pr(4.0))
        .children(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_inside_the_worktree_lose_it() {
        assert_eq!(display_path("/w/src/a.rs", Some("/w/")), "src/a.rs");
        assert_eq!(display_path("/work/a.rs", Some("/w")), "/work/a.rs");
        assert_eq!(display_path("c:\\W\\src\\a.rs", Some("C:\\w")), "src/a.rs");
        assert_eq!(display_path("src\\a.rs", None), "src/a.rs");
    }

    #[test]
    fn sizes_read_short() {
        assert_eq!([12, 2048, 1_048_570, 5_767_168, 20_971_520].map(file_size), ["12 B", "2 KB", "1.0 MB", "5.5 MB", "20 MB"]);
    }
}
