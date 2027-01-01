//! A markdown file (`MarkdownFile.tsx`): its source in an editor, the rendered document, or both side by side. An
//! edit is a draft until it is saved; when the agent changes the file meanwhile, the user chooses which to keep.

use rune::{Color, El, KeyEvent, LineFill, ScrollSpec, TextEdit, Tx, col, el, row};
use rune_kit::CodeEditor;

use crate::app::App;
use crate::chat::tabs::Tab;
use crate::icons;
use crate::theme::{LABEL, Theme};
use crate::ui::{self, Size, Ui, Variant, glyph, hairline, label};
use crate::ui::Scrolls as _;

use super::document;
use super::file::{self, Doc, Loaded, line_count};
use super::file_rules::{DraftState, Page, VIEW_KEY, View, draft_state, edit_draft, page, to_lf, with_endings_of};
use super::parts::{Segment, copy_button, effect, file_header, segmented};
use super::workspace::git_error;

pub use super::file_rules::Draft;

const VIEWS: [Segment<View>; 3] =
    [(View::Editor, "Editor", &icons::SQUARE_PEN), (View::Split, "Editor and preview", &icons::COLUMNS_2), (View::Preview, "Preview", &icons::EYE)];
/// The panes stand side by side from this width, and one over the other below it.
const SIDE_BY_SIDE: f32 = 672.0;

/// What the editor of a chat's file tab holds.
#[derive(Default)]
pub struct Editor {
    edit: TextEdit,
    /// The same text for the preview.
    page: Page,
    saving: bool,
    error: Option<String>,
    /// The reader chose a view since the file was opened at a line.
    picked: bool,
    went_to: Option<u32>,
    width: f32,
    /// The pane in use scrolls the other: whether that is the preview, and how far each can scroll.
    preview_leads: bool,
    room: [f32; 2],
}

impl Editor {
    pub fn goes_to_line(&mut self) {
        (self.went_to, self.picked) = (None, false);
    }

    /// Takes up the file as it was just read, unless there is an edit of it.
    pub fn follow(&mut self, draft: Option<&Draft>, disk: &str) {
        let text = match draft.filter(|_| draft_state(draft, disk) != DraftState::Clean) {
            Some(d) => d.text.clone(),
            None => to_lf(disk),
        };
        if self.edit.text != text {
            let focused = self.edit.focused;
            self.edit = file::field(&text);
            self.edit.focused = focused;
            self.page = page(&text);
        }
    }
}

pub fn draft_key(chat: &str, key: &str) -> String {
    format!("{chat}\0{key}")
}

fn state(app: &App, chat: &str, doc: &Doc) -> DraftState {
    draft_state(app.inspector.drafts.get(&draft_key(chat, &doc.key)), doc.text())
}

fn set_draft(app: &mut App, chat: &str, key: &str, draft: Option<Draft>) {
    let own = draft_key(chat, key);
    match draft {
        Some(d) => app.inspector.drafts.insert(own, d),
        None => app.inspector.drafts.remove(&own),
    };
}

fn changed(app: &mut App, chat: &str) {
    let editor = &mut app.inspector.docs(chat).file.editor;
    editor.page = page(&editor.edit.text);
    let Some(doc) = app.inspector.docs.get(chat).map(|d| &d.file) else { return };
    let key = doc.key.clone();
    let draft = edit_draft(app.inspector.drafts.get(&draft_key(chat, &key)), doc.text(), &doc.editor.edit.text);
    set_draft(app, chat, &key, draft);
}

fn discard(app: &mut App, chat: &str) {
    let doc = &mut app.inspector.docs(chat).file;
    let (key, disk) = (doc.key.clone(), doc.text().to_owned());
    doc.editor.follow(None, &disk);
    set_draft(app, chat, &key, None);
}

fn save(app: &mut App, chat: &str, path: &str, overwrite: bool) {
    let Some(doc) = app.inspector.docs.get(chat).map(|d| &d.file) else { return };
    let state = state(app, chat, doc);
    if doc.editor.saving || state == DraftState::Clean || (state == DraftState::Conflict && !overwrite) {
        return;
    }
    let doc = &mut app.inspector.docs(chat).file;
    (doc.editor.saving, doc.editor.error) = (true, None);
    let (key, text, disk) = (doc.key.clone(), doc.editor.edit.text.clone(), doc.text().to_owned());
    let (id, own, path, again) = (chat.to_owned(), chat.to_owned(), path.to_owned(), path.to_owned());
    let sent = with_endings_of(&text, &disk);
    app.spawn(
        move |api| {
            api.save_workspace_file(&id, &path, &disk, &sent).map(|f| {
                let saved = f.text.clone().unwrap_or_default();
                (saved, Loaded::new(f, &path))
            })
        },
        move |app, res, _| {
            let doc = &mut app.inspector.docs(&own).file;
            let shown = doc.key == key;
            if shown {
                doc.editor.saving = false;
            }
            match res {
                Ok((saved, loaded)) => {
                    // What was typed while it saved is a new edit of what was saved.
                    let typed = app.inspector.drafts.get(&draft_key(&own, &key)).filter(|d| d.text != text).map(|d| d.text.clone());
                    set_draft(app, &own, &key, typed.map(|text| Draft { text, base: saved }));
                    *app.inspector.saves.entry(own.clone()).or_default() += 1;
                    if shown {
                        app.inspector.docs(&own).file.reads += 1;
                        file::show(app, &own, &key, Ok(loaded));
                    }
                }
                Err(_) if !shown => {}
                // It is not what this edit began from any more: read it again.
                Err(e) if e.code == "FILE_CHANGED" => file::load(app, &own, &again, &key),
                // A server from before editing has the path, but not the method.
                Err(e) => {
                    doc.editor.error = Some(if e.status == 405 {
                        "This chat's server runs an older orc that cannot save files. Update that server to edit here.".into()
                    } else {
                        git_error(&e)
                    });
                }
            }
        },
    );
}

pub fn view(page: El, app: &App, ui: &Ui, chat: &str, tab: &Tab, doc: &Doc) -> El {
    let Tab::File { path, display, line } = tab else { return page };
    let t = ui.t.clone();
    let editor = &doc.editor;
    let state = state(app, chat, doc);
    let text = &editor.edit.text;
    let lines = text.split('\n').count();

    // A line to go to is in the source: until the reader picks a view, show that.
    let preferred = app.inspector.markdown_view;
    let view = if line.is_some() && preferred == View::Preview && !editor.picked { View::Editor } else { preferred };

    let [press, copy, pick, layout] = [(); 4].map(|()| chat.to_owned());
    let whole = path.clone();
    let save_button = (state == DraftState::Unsaved).then(|| {
        ui::button(if editor.saving { "Saving" } else { "Save" }, Variant::Secondary)
            .size(Size::Xs)
            .help("Save (Ctrl+S)")
            .disabled(editor.saving)
            .on_press(move |app: &mut App| save(app, &press, &whole, false))
            .build(&t)
            .key("save")
    });
    let copy = copy_button(app, &t, &doc.key, "Copy file", move |app| app.inspector.docs.get(&copy).map(|d| d.file.editor.edit.text.clone()).unwrap_or_default());
    let views = segmented(&t, "markdown-view", view, &VIEWS, move |app, view, _| {
        app.inspector.docs(&pick).file.editor.picked = true;
        app.inspector.markdown_view = view;
        app.prefs.set(VIEW_KEY, view.id());
    });
    let count = if text.is_empty() { 0 } else { lines - usize::from(text.ends_with('\n')) };
    let bar = file_header(&t, display, Some(line_count(count)), save_button.into_iter().chain([copy, views]));

    let wide = editor.width >= SIDE_BY_SIDE;
    let mut panes = if wide { row() } else { col() }.key("panes").w_full().grow(1.0).shrink().min_h(0.0);
    if view != View::Preview {
        panes = panes.child(source(app, ui, chat, doc, (path, display), line.map(|l| l.clamp(1, lines as u32)), view));
    }
    if view == View::Split {
        panes = panes.child(if wide { el().w(1.0).h_full().fill(t.border) } else { hairline(&t) }.key("between"));
    }
    if view != View::Editor {
        panes = panes.child(preview(app, ui, chat, doc, display, view));
    }
    let (id, whole) = (chat.to_owned(), path.clone());
    page.on_layout(move |app: &mut App, [_, _, w, _]| app.inspector.docs(&layout).file.editor.width = w)
        .on_key(move |app: &mut App, e: &KeyEvent, _: &mut Tx| save_key(app, &id, &whole, e))
        .child(bar)
        .children(alert(&t, chat, path, state, editor))
        .child(panes)
}

/// Says that the file changed under an edit, or why it was not saved.
fn alert(t: &Theme, chat: &str, path: &str, state: DraftState, editor: &Editor) -> Option<El> {
    let conflict = state == DraftState::Conflict;
    if !conflict && editor.error.is_none() {
        return None;
    }
    let ink = if editor.error.is_some() { t.danger } else { t.in_review };
    let words = editor.error.as_deref().unwrap_or("This file changed while you were editing it.");
    let mut r = row()
        .role("alert")
        .w_full()
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .child(glyph(&icons::CIRCLE_ALERT, 14.0, ink))
        .child(label(words, LABEL, t.text).wrap().grow(1.0).shrink());
    if conflict {
        let (drop, mine, whole) = (chat.to_owned(), chat.to_owned(), path.to_owned());
        r = r
            .child(ui::button("Discard my edits", Variant::DestructiveGhost).size(Size::Xs).disabled(editor.saving).on_press(move |app: &mut App| discard(app, &drop)).build(t))
            .child(ui::button("Save mine over it", Variant::Secondary).size(Size::Xs).disabled(editor.saving).on_press(move |app: &mut App| save(app, &mine, &whole, true)).build(t));
    }
    Some(col().key("alert").w_full().child(r).child(hairline(t)))
}

fn save_key(app: &mut App, chat: &str, path: &str, e: &KeyEvent) -> bool {
    let is_save = e.is_command('s') && !e.mods.alt && !e.mods.shift;
    if is_save {
        save(app, chat, path, false);
    }
    is_save
}

fn pane_key(chat: &str, key: &str, preview: bool) -> String {
    format!("{} {chat} {key}", if preview { "preview" } else { "source" })
}

/// A pane that scrolls, and side by side takes the other to the same part of the document.
fn pane(chat: &str, key: &str, is_preview: bool, view: View) -> El {
    let [over, pressed, scrolled] = [(); 3].map(|()| chat.to_owned());
    let own = pane_key(chat, key, is_preview);
    let (kept, back, other) = (own.clone(), own.clone(), pane_key(chat, key, !is_preview));
    col()
        .key(own)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .self_stretch()
        .scroll(ScrollSpec { stick_bottom: false })
        .on_hover_change(move |app: &mut App, on, _| {
            if on {
                app.inspector.docs(&over).file.editor.preview_leads = is_preview;
            }
        })
        .on_key(move |app: &mut App, _: &KeyEvent, _: &mut Tx| {
            app.inspector.docs(&pressed).file.editor.preview_leads = is_preview;
            false
        })
        .on_scroll_offset_state(move |app: &mut App, at, tx: &mut Tx| {
            tx.live_only();
            app.inspector.places.insert(kept.clone(), (0.0, at.offset[1]));
            let editor = &mut app.inspector.docs(&scrolled).file.editor;
            editor.room[usize::from(is_preview)] = at.max[1];
            if view == View::Split && editor.preview_leads == is_preview && at.max[1] > 0.0 {
                tx.scroll_to_instant(other.clone(), 0.0, at.offset[1] / at.max[1] * editor.room[usize::from(!is_preview)]);
            }
        })
        .on_mount(move |app: &mut App, tx| {
            if let Some(&(_, y)) = app.inspector.places.get(&back) {
                tx.scroll_to_instant(back.clone(), 0.0, y);
            }
        })
}

fn marked(text: &str, line: usize) -> LineFill {
    let start = text.split_inclusive('\n').take(line - 1).map(str::len).sum::<usize>();
    let end = text[start..].find('\n').map_or(text.len(), |n| start + n);
    LineFill::new(start, end)
}

/// The source with line numbers and colours. Long lines wrap.
fn source(app: &App, ui: &Ui, chat: &str, doc: &Doc, (path, display): (&str, &str), line: Option<u32>, view: View) -> El {
    let look = app.inspector.look(ui);
    let [edit, typed, went, pressed] = [(); 4].map(|()| chat.to_owned());
    let key = pane_key(chat, &doc.key, false);
    let whole = path.to_owned();
    // Line numbers as the other files have them: eight columns, on the text's own ground.
    let mut kit = look.t.kit.clone();
    (kit.c.layer_01, kit.c.border_muted, kit.c.text_faint) = (look.t.background, Color::TRANSPARENT, look.t.passive);
    let editor = CodeEditor::new(&doc.editor.edit)
        .language("markdown")
        .style(look.font)
        .syntax_theme(look.syntax)
        .line_numbers(true)
        .gutter_width((look.font.size * 0.6 * 8.0).round())
        .highlight_active_line(false)
        .line_fills(line.map(|l| marked(&doc.editor.edit.text, l as usize).bg(look.t.active)))
        .line_fills_include_gutter(true)
        .wrap(true)
        .wrap_anywhere(true)
        .auto_close_pairs(false)
        .spellcheck(false)
        .indent_with_tab(false)
        .plain()
        .internal_scroll(false)
        .label(format!("Edit {display}"))
        .on_edit(move |app: &mut App| &mut app.inspector.docs(&edit).file.editor.edit)
        .on_change(move |app: &mut App, _: &mut Tx| changed(app, &typed))
        // A field keeps its keys from what is around it.
        .on_key(move |app: &mut App, e: &KeyEvent, _: &mut Tx| {
            app.inspector.docs(&pressed).file.editor.preview_leads = false;
            save_key(app, &pressed, &whole, e)
        })
        .build(&kit)
        .key("editor");
    let mut out = pane(chat, &doc.key, false, view).fill(look.t.background).child(col().w_full().min_h_frac(1.0).pt(4.0).pb(24.0).pr(24.0).child(editor));
    if let Some(line) = line.filter(|l| doc.editor.went_to != Some(*l)) {
        let at = (line - 1) as f32 * look.line;
        out = out.child(effect(format!("go {key} {line}"), move |app, tx| {
            app.inspector.docs(&went).file.editor.went_to = Some(line);
            tx.scroll_to_instant(key.clone(), 0.0, (at - 200.0).max(0.0));
        }));
    }
    out.bar(&look.t)
}

fn preview(app: &App, ui: &Ui, chat: &str, doc: &Doc, display: &str, view: View) -> El {
    let t = ui.t.clone();
    let text = &doc.editor.edit.text;
    let body = if text.trim().is_empty() {
        row().px(24.0).py(20.0).child(label("Nothing to preview.", LABEL, t.muted))
    } else {
        let words = document::view(app, &t, chat, display, &doc.editor.page, &pane_key(chat, &doc.key, true), app.inspector.saves.get(chat).copied().unwrap_or_default());
        col().w_full().items_center().child(col().w_full().max_w(768.0).px(24.0).py(20.0).child(words))
    };
    pane(chat, &doc.key, true, view).role("region").label("Preview").focusable(true).child(body).bar(&ui.t)
}
