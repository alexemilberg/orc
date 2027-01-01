//! Small pieces the rail and the tabs share: paths, change marks, the bar over a file, notes and choices.

use rune::{El, Icon, Key, Tx, col, el, row, text};

use crate::app::App;
use crate::chat::files;
use crate::icons as lucide;
use crate::theme::{LABEL, RADIUS_SM, Theme};
use crate::ui::{self, Size, glyph, hairline, label};

/// Runs `f` once each time `key` is new here, for loading what the view beside it shows.
pub fn effect(key: impl Into<String>, f: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    el().key(key.into()).absolute(0.0, 0.0).size(0.0, 0.0).on_mount(f)
}

/// A file path in one row: the folder dimmed and cut at its start first, then the name.
pub fn file_path(t: &Theme, path: &str) -> El {
    files::file_path(t, path, t.text)
}

/// Lines added and removed, leaving out a side with nothing on it. None when there are none.
pub fn change_counts(t: &Theme, additions: i64, deletions: i64) -> Option<El> {
    (additions > 0 || deletions > 0).then(|| files::change_counts(t, additions, deletions).key("counts"))
}

/// The bar over a file, a diff or a commit.
pub fn header(t: &Theme, content: impl IntoIterator<Item = El>) -> El {
    col().w_full().child(row().w_full().h(31.0).px(12.0).gap(12.0).center_y().children(content)).child(hairline(t))
}

/// The bar over a file: its path, a few facts, and what can be done with it (`FileHeader.tsx`).
pub fn file_header(t: &Theme, path: &str, info: Option<String>, actions: impl IntoIterator<Item = El>) -> El {
    let info = info.filter(|s| !s.is_empty()).map(|s| label(s, LABEL, t.muted).key("facts"));
    header(t, [file_path(t, path).help(path)].into_iter().chain(info).chain(actions))
}

/// A line of words where a file's text would be.
pub fn note(words: El) -> El {
    row().px(16.0).py(12.0).child(words)
}

pub fn say(t: &Theme, words: &str) -> El {
    note(label(words, LABEL, t.muted))
}

pub fn failed(t: &Theme, message: &str) -> El {
    let line = row().role("alert").gap(8.0).items_start().child(row().h(19.0).center_y().child(glyph(&lucide::CIRCLE_ALERT, 14.0, t.danger)));
    note(line.child(label(message, LABEL, t.danger).selectable(true)))
}

pub fn loading(t: &Theme, words: &str) -> El {
    note(ui::loading(t, words).role("status"))
}

/// A quiet line in the rail with a mark before it: a problem, or what is being read.
pub fn rail_problem(t: &Theme, message: &str) -> El {
    row()
        .role("status")
        .w_full()
        .gap(8.0)
        .items_start()
        .child(row().h(19.0).center_y().child(glyph(&lucide::CIRCLE_ALERT, 14.0, t.muted)))
        .child(label(message, LABEL, t.muted).wrap().grow(1.0).shrink().selectable(true))
}

/// What a section says when it has nothing to list.
pub fn empty(t: &Theme, words: &str) -> El {
    label(words, LABEL, t.passive).wrap().px(6.0)
}

/// A row of a list in the rail, reaching its edges.
pub fn list_row(t: &Theme, key: String, name: &str) -> El {
    row().key(key).role("button").label(name).w_full().h(28.0).px(18.0).gap(8.0).center_y().hover(t.hover).focusable(true)
}

const COPIED_MS: u64 = 1400;

/// Copies a text, and says so only once it is on the clipboard (`CopyButton.tsx`).
pub fn copy_button(app: &App, t: &Theme, key: &str, name: &str, text: impl Fn(&App) -> String + 'static) -> El {
    let copied = app.inspector.copied.as_deref() == Some(key);
    let own = key.to_owned();
    ui::icon_button(if copied { &lucide::CHECK } else { &lucide::COPY }, if copied { "Copied" } else { name })
        .size(Size::Xs)
        .ink(if copied { t.ready } else { t.muted })
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let own = own.clone();
            tx.copy_then(text(app), move |app: &mut App, done, _| {
                if done.is_err() {
                    return;
                }
                app.inspector.copied = Some(own);
                app.inspector.copies += 1;
                let copy = app.inspector.copies;
                app.after(COPIED_MS, move |app, _| {
                    if app.inspector.copies == copy {
                        app.inspector.copied = None;
                    }
                });
            });
        })
        .build(t)
        .key(format!("copy-{key}"))
}

/// One choice of a `segmented`.
pub type Segment<T> = (T, &'static str, &'static Icon);

/// A choice of a few views by icon. The arrow keys move the choice (`ui/segmented.tsx`).
pub fn segmented<T: Copy + PartialEq + 'static>(t: &Theme, key: &'static str, value: T, options: &'static [Segment<T>], choose: impl Fn(&mut App, T, &mut Tx) + Clone + 'static) -> El {
    let by_key = choose.clone();
    let mut group = row().key(key).role("radiogroup").label("View").h(24.0).padding(2.0).gap(2.0).center_y().radius(RADIUS_SM).fill(t.text.alpha(0.05)).on_key(
        move |app: &mut App, e, tx| {
            let step = match e.key {
                Key::Right | Key::Down => 1,
                Key::Left | Key::Up => options.len() - 1,
                _ => return false,
            };
            let at = (options.iter().position(|(v, ..)| *v == value).unwrap_or_default() + step) % options.len();
            by_key(app, options[at].0, tx);
            tx.focus(format!("{key}-{at}"), true);
            true
        },
    );
    for (at, (option, name, icon)) in options.iter().enumerate() {
        let checked = *option == value;
        let choose = choose.clone();
        let mut b = row()
            .key(format!("{key}-{at}"))
            .role("radio")
            .label(*name)
            .help(*name)
            .checked(checked)
            .w(28.0)
            .h(20.0)
            .center()
            .radius(5.0)
            .focusable(checked)
            .hover(t.hover)
            .on_press(move |app: &mut App, tx: &mut Tx| choose(app, *option, tx))
            .child(glyph(icon, 14.0, if checked { t.text } else { t.muted }));
        if checked {
            b = b.fill(t.active);
        }
        group = group.child(b);
    }
    group
}

/// Words that may be long, on one line.
pub fn cut(words: impl Into<String>, t: &Theme) -> El {
    text(words.into()).font(LABEL).color(t.text).truncate().grow(1.0).shrink()
}
