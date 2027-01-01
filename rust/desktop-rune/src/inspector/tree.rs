//! The worktree's files as a tree, for the rail's Files view (`lib/file-tree.ts`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
struct Folder {
    folders: BTreeMap<String, Folder>,
    files: Vec<String>,
}

/// One row on show. `path` is relative to the worktree, with forward slashes, and names the row.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: String,
    pub name: String,
    /// 1 at the top.
    pub level: usize,
    /// None for a file.
    pub open: Option<bool>,
}

/// By name, as a reader sorts: case aside, and numbers by value.
fn by_name(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().flat_map(char::to_lowercase).peekable(), b.chars().flat_map(char::to_lowercase).peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let number = |it: &mut dyn Iterator<Item = char>| it.collect::<String>().trim_start_matches('0').to_owned();
                let m = number(&mut std::iter::from_fn(|| x.next_if(char::is_ascii_digit)));
                let n = number(&mut std::iter::from_fn(|| y.next_if(char::is_ascii_digit)));
                match m.len().cmp(&n.len()).then_with(|| m.cmp(&n)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(p), Some(q)) if p == q => {
                x.next();
                y.next();
            }
            // Punctuation before letters and digits, as in a file list elsewhere.
            (Some(p), Some(q)) => return p.is_alphanumeric().cmp(&q.is_alphanumeric()).then(p.cmp(&q)),
        }
    }
}

/// The rows on show, from the top: folders first, then files, each by name; a folder's own follow it while open.
pub fn rows(files: &[String], open: &HashSet<String>) -> Vec<Row> {
    let mut root = Folder::default();
    for path in files {
        let mut at = &mut root;
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                at.files.push(part.to_owned());
                break;
            }
            at = at.folders.entry(part.to_owned()).or_default();
        }
    }
    let mut out = Vec::new();
    add(&root, "", 1, open, &mut out);
    out
}

fn add(folder: &Folder, base: &str, level: usize, open: &HashSet<String>, out: &mut Vec<Row>) {
    let mut folders: Vec<&String> = folder.folders.keys().collect();
    folders.sort_by(|a, b| by_name(a, b));
    for name in folders {
        let path = format!("{base}{name}");
        let is_open = open.contains(&path);
        let inside = format!("{path}/");
        out.push(Row { path, name: name.clone(), level, open: Some(is_open) });
        if is_open {
            add(&folder.folders[name], &inside, level + 1, open, out);
        }
    }
    let mut files: Vec<&String> = folder.files.iter().collect();
    files.sort_by(|a, b| by_name(a, b));
    out.extend(files.into_iter().map(|name| Row { path: format!("{base}{name}"), name: name.clone(), level, open: None }));
}

/// The folders a path is in, outermost first.
pub fn parents(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

#[derive(Debug, PartialEq)]
pub enum Move {
    Focus(usize),
    Toggle,
}

/// What a key does on the row at `at`: focus another row, or open or close this folder.
pub fn key(rows: &[Row], at: usize, key: &rune::Key) -> Option<Move> {
    use rune::Key;
    let row = rows.get(at)?;
    let focus = |to: usize| (to < rows.len() && to != at).then_some(Move::Focus(to));
    match key {
        Key::Down => focus(at + 1),
        Key::Up => focus(at.checked_sub(1)?),
        Key::Home => focus(0),
        Key::End => focus(rows.len() - 1),
        Key::Right => if row.open? { focus(at + 1) } else { Some(Move::Toggle) },
        Key::Left if row.open == Some(true) => Some(Move::Toggle),
        Key::Left => focus(rows[..at].iter().rposition(|r| r.level < row.level)?),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rune::Key;

    use super::*;

    #[test]
    fn folders_come_first_and_names_sort_as_read() {
        let files = ["b.rs", "a10.rs", "a9.rs", "src/lib.rs", "src/app/view.rs", ".env", "Zed/x"].map(str::to_owned);
        let show = |open: &[&str]| rows(&files, &open.iter().map(|s| (*s).to_owned()).collect()).into_iter().map(|r| format!("{}{}", " ".repeat(r.level - 1), r.name)).collect::<Vec<_>>();
        assert_eq!(show(&[]), ["src", "Zed", ".env", "a9.rs", "a10.rs", "b.rs"]);
        assert_eq!(show(&["src", "src/app"])[..4], ["src", " app", "  view.rs", " lib.rs"]);
    }

    #[test]
    fn arrows_walk_and_fold() {
        assert_eq!(parents("a/b/c.rs").collect::<Vec<_>>(), ["a", "a/b"]);
        let r = rows(&["a/x".to_owned(), "b".to_owned()], &HashSet::from(["a".to_owned()]));
        assert_eq!(key(&r, 0, &Key::Right), Some(Move::Focus(1)));
        assert_eq!(key(&r, 0, &Key::Left), Some(Move::Toggle));
        assert_eq!(key(&r, 1, &Key::Left), Some(Move::Focus(0)));
        assert_eq!(key(&r, 1, &Key::Right), None);
        assert_eq!((key(&r, 0, &Key::Up), key(&r, 2, &Key::Down), key(&r, 0, &Key::End)), (None, None, Some(Move::Focus(2))));
    }
}
