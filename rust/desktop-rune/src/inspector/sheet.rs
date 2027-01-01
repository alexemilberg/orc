//! Diffs as one long list of rows, so that only those in view are built (`DiffLines.tsx`, `lib/diffed-edit.ts`).

use std::rc::Rc;
use std::sync::Arc;

use rune::{El, GrowthSpec, Tx, col, row};

use crate::app::App;

use super::code::{Code, columns};
use super::code_look::Look;
use super::line_diff::{Kind, Line, Row, count, diff, with_context};
use super::parts::loading;
use super::workspace::Edit;

/// An edit ready to draw, made off the UI thread.
#[derive(Debug, Default)]
pub struct Diffed {
    pub edit: Edit,
    old: Code,
    new: Code,
    /// Empty when its text was omitted, or did not change.
    rows: Vec<Row>,
    pub additions: i64,
    pub deletions: i64,
    widest: (usize, String),
}

impl Diffed {
    pub fn new(edit: Edit, path: &str) -> Self {
        let text = |side: &Option<String>| side.clone().unwrap_or_default();
        if edit.omitted {
            return Self { edit, ..Self::default() };
        }
        let (old, new) = (text(&edit.old_text), text(&edit.new_text));
        let lines = diff(&old.lines().collect::<Vec<_>>(), &new.lines().collect::<Vec<_>>());
        let (additions, deletions) = count(&lines);
        // Removed lines come from the old text and every other line from the new, so skip a side nothing shows.
        let old = Code::new(old, if deletions > 0 { path } else { "" });
        let new = Code::new(new, if additions + deletions > 0 { path } else { "" });
        let rows = with_context(&lines);
        let mut out = Self { edit, old, new, rows, additions, deletions, widest: Default::default() };
        let widest = out.rows.iter().filter_map(|r| if let Row::Line(l) = r { Some(out.text(l)) } else { None }).map(|l| (columns(l), l)).max_by_key(|(n, _)| *n);
        out.widest = widest.map(|(n, l)| (n, l.to_owned())).unwrap_or_default();
        out
    }

    /// A file's edits, keeping those `before` already has: a reload while the agent works then costs only what is new.
    pub fn all(edits: Vec<Edit>, path: &str, before: &[Arc<Self>]) -> Vec<Arc<Self>> {
        let made = edits.into_iter().enumerate().map(|(i, edit)| match before.get(i) {
            Some(had) if had.edit == edit => had.clone(),
            _ => Arc::new(Self::new(edit, path)),
        });
        made.collect()
    }

    fn side(&self, line: &Line) -> &Code {
        if line.kind == Kind::Del { &self.old } else { &self.new }
    }

    fn text(&self, line: &Line) -> &str {
        self.side(line).line(line.at)
    }

    /// Its rows in a sheet, or the note that stands for them.
    pub fn parts(&self, edit: usize, numbers: bool) -> Vec<Part> {
        if self.rows.is_empty() {
            return vec![Part::Note(edit)];
        }
        let rows = self.rows.iter().map(|r| match r {
            Row::Line(line) => Part::Line { edit, line: *line, numbers },
            Row::Gap(count) => Part::Gap(*count),
        });
        [Part::Space(4.0)].into_iter().chain(rows).chain([Part::Space(4.0)]).collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// The bar over an edit or a file, by its place.
    Header(usize),
    /// Words in place of an edit's lines.
    Note(usize),
    Line { edit: usize, line: Line, numbers: bool },
    Gap(usize),
    Space(f32),
    /// Room for an edit still loading, about as tall as it will be.
    Room { edit: usize, lines: usize },
}

/// The bar over a part of a sheet, its border included.
pub const HEADER: f32 = 28.0;
const NOTE: f32 = 43.0;
/// Rows beyond the view that count as near it.
const NEAR: usize = 30;

#[derive(Debug, Default)]
pub struct Sheet {
    pub edits: Vec<Option<Arc<Diffed>>>,
    parts: Vec<Part>,
    /// Changes with the rows.
    version: u64,
}

impl Sheet {
    pub fn new(edits: Vec<Option<Arc<Diffed>>>, mut parts: Vec<Part>, version: u64) -> Self {
        parts.push(Part::Space(24.0));
        Self { edits, parts, version }
    }

    fn height(&self, at: usize, line: f32) -> f32 {
        match self.parts[at] {
            Part::Header(_) => HEADER,
            Part::Note(_) => NOTE,
            Part::Line { .. } | Part::Gap(_) => line,
            Part::Space(h) => h,
            Part::Room { lines, .. } => (lines as f32 * line).max(NOTE),
        }
    }

    /// The edits with a row between two rows on show.
    pub fn edits_between(&self, rows: std::ops::Range<usize>) -> Vec<usize> {
        let mut out: Vec<usize> = self.parts[rows.start.min(self.parts.len())..rows.end.min(self.parts.len())]
            .iter()
            .filter_map(|p| match p {
                Part::Header(edit) | Part::Note(edit) | Part::Line { edit, .. } | Part::Room { edit, .. } => Some(*edit),
                Part::Gap(_) | Part::Space(_) => None,
            })
            .collect();
        out.dedup();
        out
    }
}

/// Draws the bars and notes of a sheet; the lines are the same everywhere.
pub trait Frame: 'static {
    /// What the bar over an edit holds; it stays at the left edge however far the lines scroll.
    fn header(&self, app: &App, edit: usize) -> El;
    fn note(&self, app: &App, edit: usize) -> El;
    /// Which edits have a row on screen, or near it.
    fn shown(&self, _app: &mut App, _edits: Vec<usize>) {}
}

/// The rows, for a viewport that scrolls both ways.
pub fn rows(sheet: Rc<Sheet>, look: Rc<Look>, frame: impl Frame) -> El {
    let widest = sheet.edits.iter().flatten().map(|d| &d.widest).max_by_key(|(n, _)| *n).map_or("", |(_, l)| l);
    let ruler = row().h(0.0).pr(24.0).child(look.gutter(" ".repeat(10), look.t.text)).child(look.code(widest, &[])).opacity(0.0).inert();
    let line = look.line;
    let headers: Vec<usize> = sheet.parts.iter().enumerate().filter(|(_, p)| matches!(p, Part::Header(_))).map(|(i, _)| i).collect();
    let (count, version) = (sheet.parts.len(), sheet.version);
    let heights = sheet.clone();
    let (shown, frame) = (sheet.clone(), Rc::new(frame));
    let drawn = frame.clone();
    let list = col()
        .key("rows")
        .w_full()
        .selection_group(true)
        .growth(GrowthSpec::default())
        .virtual_rows(count, line, |_: &App, i| i.to_string().into(), move |app: &App, i| part(app, &sheet, &look, &*drawn, i))
        .virtual_rows_version(version)
        .virtual_row_heights(move |_: &App, i| heights.height(i, line))
        .virtual_row_heights_version((version, line.to_bits()))
        .virtual_sticky_headers(headers)
        .on_visible_rows(move |app: &mut App, r| {
            frame.shown(app, shown.edits_between(r.start.saturating_sub(NEAR)..r.end + NEAR));
            false
        });
    col().w_fit().min_w_frac(1.0).child(ruler).child(list)
}

fn part(app: &App, sheet: &Sheet, look: &Look, frame: &impl Frame, at: usize) -> El {
    let height = sheet.height(at, look.line);
    match sheet.parts[at] {
        Part::Header(edit) => {
            let edge = || rune::el().w_full().h(1.0).fill(look.t.border);
            let held = row().h_full().sticky_left(0.0).child(frame.header(app, edit));
            col().w_full().h(height).sticky_top(0.0).fill(look.t.card).child(if edit > 0 { edge() } else { rune::el() }).child(row().w_full().grow(1.0).child(held)).child(edge())
        }
        Part::Note(edit) => row().w_full().h(height).child(row().sticky_left(0.0).child(frame.note(app, edit))),
        Part::Room { .. } => row().w_full().h(height).items_start().child(row().sticky_left(0.0).child(loading(&look.t, "Loading the diff"))),
        Part::Space(_) => rune::el().h(height),
        Part::Gap(count) => {
            let words = format!("⋯ {count} unchanged {}", if count == 1 { "line" } else { "lines" });
            row().w_full().h(height).center_y().fill(look.t.card.alpha(0.5)).child(look.gutter(" ".repeat(7), look.t.passive)).child(look.gutter(words, look.t.passive).px(8.0))
        }
        Part::Line { edit, line, numbers } => {
            let Some(Some(diffed)) = sheet.edits.get(edit) else { return rune::el().h(height) };
            let number = if numbers { (diffed.number(&line)).to_string() } else { String::new() };
            let (mark, name, ink) = match line.kind {
                Kind::Add => (" + ", Some("Added"), look.t.ready),
                Kind::Del => (" − ", Some("Removed"), look.t.danger),
                Kind::Same => ("   ", None, look.t.passive),
            };
            let mark = look.gutter(mark.into(), ink);
            let r = row()
                .w_full()
                .h(height)
                .pr(24.0)
                .center_y()
                .child(look.gutter(format!("{number:>6} "), look.t.passive))
                .child(if let Some(name) = name { mark.label(name) } else { mark })
                .child(look.code(diffed.text(&line), diffed.side(&line).paint(line.at)).selectable(true));
            if line.kind == Kind::Same { r } else { r.fill(ink.alpha(0.1)) }
        }
    }
}

impl Diffed {
    /// A line's number in its own side of the edit.
    fn number(&self, line: &Line) -> usize {
        line.at + 1
    }
}

/// Every row at once, for a short sheet that scrolls with what is around it.
pub fn all_rows(app: &App, sheet: &Sheet, look: &Look, frame: &impl Frame) -> El {
    // The room at its end is for a sheet that fills a tab.
    col().w_fit().min_w_frac(1.0).selection_group(true).children((0..sheet.parts.len() - 1).map(|i| part(app, sheet, look, frame, i)))
}

/// Remembers where a viewport is, and puts it back when it is shown again.
pub fn keeps_place(view: El, key: String) -> El {
    let (own, back) = (key.clone(), key.clone());
    view.key(key.clone())
        .on_scroll_offset_state(move |app: &mut App, at, tx: &mut Tx| {
            tx.live_only();
            app.inspector.places.insert(own.clone(), (at.offset[0], at.offset[1]));
        })
        .on_mount(move |app: &mut App, tx| {
            if let Some(&(x, y)) = app.inspector.places.get(&back) {
                tx.scroll_to_instant(back.clone(), x, y);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(id: &str, old: &str, new: &str) -> Edit {
        Edit { activity_id: id.into(), status: "modified".into(), old_text: Some(old.into()), new_text: Some(new.into()), ..Edit::default() }
    }

    #[test]
    fn an_edit_becomes_rows_and_counts() {
        let d = Diffed::new(edit("a", "one\ntwo\n", "one\n2\nthree is wide\n"), "a.txt");
        assert_eq!((d.additions, d.deletions, d.widest.0), (2, 1, 13));
        let parts = d.parts(0, true);
        assert_eq!(parts.len(), 6);
        assert!(matches!(Diffed::new(edit("a", "x", "x\n"), "a").parts(3, true)[..], [Part::Note(3)]));
        let sheet = Sheet::new(vec![], [vec![Part::Header(0)], parts, vec![Part::Header(1), Part::Note(1)]].concat(), 0);
        assert_eq!(sheet.edits_between(0..3), [0]);
        assert_eq!(sheet.edits_between(5..99), [0, 1]);
    }

    #[test]
    fn a_reload_keeps_what_did_not_change() {
        let first = Diffed::all(vec![edit("a", "x", "y")], "a.rs", &[]);
        let second = Diffed::all(vec![edit("a", "x", "y"), edit("b", "y", "z")], "a.rs", &first);
        assert!(Arc::ptr_eq(&first[0], &second[0]) && second.len() == 2);
        assert!(!Arc::ptr_eq(&first[0], &Diffed::all(vec![edit("a", "x", "changed")], "a.rs", &first)[0]));
    }
}
