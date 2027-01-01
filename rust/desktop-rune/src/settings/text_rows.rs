//! Rows with a text that saves as its field is left (`TextRow` and `WideTextRow` in `SettingsRows.tsx`).

use rune::{El, Tx, col};
use rune_kit::{TextArea, TextAreaMetrics};

use super::controls::{Field, ROW_LABEL, field_box, field_kit, hint, setting};
use super::kept::{Which, edit_of, save_text, submit};
use crate::app::App;
use crate::theme::{LABEL, Theme};
use crate::ui::label;

const MAX_COMMAND: usize = 4000;

fn key(which: Which) -> &'static str {
    match which {
        Which::BranchPrefix => "branch-prefix",
        Which::BaseBranch => "base-branch",
        Which::SetupCommand => "setup-command",
        Which::CopyFiles => "copy-files",
    }
}

/// The field with what it saves.
fn field(app: &App, t: &Theme, which: Which, name: &str, placeholder: &str, max_len: usize, disabled: bool) -> El {
    let text = app.settings.kept.text(which);
    let f = Field { key: key(which), label: name, placeholder, mono: true, small: true, disabled, height: 28.0, max_len: Some(max_len), ..Field::default() };
    f.show(t, &text.edit, edit_of(which), submit(which)).on_focus_within_change(saver(which))
}

fn saver(which: Which) -> impl Fn(&mut App, bool, &mut Tx) + 'static {
    move |app, within, _| {
        if !within {
            save_text(app, which);
        }
    }
}

fn error(app: &App, t: &Theme, which: Which) -> Option<El> {
    app.settings.kept.text(which).error.as_ref().map(|e| hint(e, t.danger).role("alert").selectable(true))
}

/// A short text at the row's end.
#[allow(clippy::too_many_arguments, reason = "each is a word of the row")]
pub fn text_row(app: &App, t: &Theme, narrow: bool, which: Which, name: &str, about: El, placeholder: &str, max_len: usize, disabled: bool) -> El {
    let f = field(app, t, which, name, placeholder, max_len, disabled);
    setting(t, narrow, name, Some(error(app, t, which).unwrap_or(about)), if narrow { f } else { f.w(208.0) })
}

/// The field under its name, for text that needs the width.
pub fn wide_text_row(app: &App, t: &Theme, which: Which, name: &str, about: &str, placeholder: &str, lines: usize) -> El {
    let f = if lines == 1 {
        field(app, t, which, name, placeholder, MAX_COMMAND, false)
    } else {
        let edit = &app.settings.kept.text(which).edit;
        let mut kit = field_kit(t);
        kit.metrics.text_area = Some(TextAreaMetrics { style: LABEL.mono(), padding: 8.0 });
        let area = TextArea::new(edit).plain().width(None).auto_grow(lines, 8).label(name).placeholder(placeholder).return_inserts_newline(true).on_edit(edit_of(which));
        field_box(t, edit.focused, area.build(&kit)).key(key(which)).on_focus_within_change(saver(which))
    };
    let under = error(app, t, which).unwrap_or_else(|| hint(about, t.muted));
    col().w_full().px(16.0).py(10.0).gap(8.0).child(label(name, ROW_LABEL, t.text)).child(f).child(under)
}
