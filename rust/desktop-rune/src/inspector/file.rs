//! A file's tab (`FileView.tsx`): the whole file as it is now. An image is drawn, markdown can be edited and
//! previewed, and anything else is read-only text drawn like the diffs. With a line it opens there.

use std::rc::Rc;
use std::sync::Arc;

use rune::{El, TextEdit, col, row};

use crate::app::App;
use crate::chat::tabs::Tab;
use crate::icons;
use crate::ui::Ui;
use crate::ui::Scrolls as _;

use super::code::{Code, columns};
use super::code_look::Look;
use super::file_rules::{is_markdown, is_svg, size_words};
use super::parts::{Segment, copy_button, effect, failed, file_header, loading, say, segmented};
use super::sheet::keeps_place;
use super::workspace::{FileText, git_error};
use super::{image, markdown_file};

/// A file ready to draw, made off the UI thread.
#[derive(Default)]
pub struct Loaded {
    pub code: Code,
    /// The widest line sets how far the view scrolls sideways.
    widest: String,
    pub has_text: bool,
    picture: Option<Arc<[u8]>>,
}

impl Loaded {
    pub fn new(file: FileText, path: &str) -> Self {
        let picture = file.image.as_ref().and_then(image::bytes).map(Arc::from);
        let has_text = file.text.is_some();
        let text = file.text.unwrap_or_default();
        // Markdown's editor colours its own lines.
        let code = Code::new(text, if is_markdown(path) { "" } else { path });
        let widest = code.lines().into_iter().max_by_key(|l| columns(l)).unwrap_or_default().to_owned();
        Self { code, widest, has_text, picture }
    }
}

/// The file a chat's tab shows, as last read.
#[derive(Default)]
pub struct Doc {
    pub key: String,
    pub loaded: Option<Rc<Loaded>>,
    pub error: Option<String>,
    version: u64,
    /// Only the last read counts, and none from before a save.
    pub reads: u64,
    /// The line it went to: once per open, so a reload keeps the reader's place.
    went_to: Option<u32>,
    svg_source: Option<bool>,
    pub picture: image::Picture,
    pub editor: markdown_file::Editor,
}

impl Doc {
    /// The file was opened, maybe again: go to its line even if it went there before.
    pub fn goes_to_line(&mut self) {
        self.went_to = None;
        self.editor.goes_to_line();
        self.svg_source = None;
    }

    pub fn text(&self) -> &str {
        self.loaded.as_ref().map_or("", |l| l.code.text())
    }
}

pub fn load(app: &mut App, chat: &str, path: &str, key: &str) {
    let doc = &mut app.inspector.docs(chat).file;
    if doc.key != key {
        *doc = Doc { key: key.to_owned(), reads: doc.reads, ..Doc::default() };
    }
    doc.reads += 1;
    let (id, own, path, key, read) = (chat.to_owned(), chat.to_owned(), path.to_owned(), key.to_owned(), doc.reads);
    app.spawn(move |api| api.workspace_file(&id, &path).map(|f| Loaded::new(f, &path)).map_err(|e| git_error(&e)), move |app, res, _| {
        if app.inspector.docs(&own).file.reads == read {
            show(app, &own, &key, res);
        }
    });
}

/// Puts a file as it was read, or saved, on show.
pub fn show(app: &mut App, chat: &str, key: &str, res: Result<Loaded, String>) {
    let version = app.inspector.next_version();
    let draft = app.inspector.drafts.get(&markdown_file::draft_key(chat, key)).cloned();
    let picture = match &res {
        Ok(Loaded { picture: Some(bytes), .. }) => Some(image::decode(app, bytes.clone())),
        Ok(l) if is_svg(key) && !l.code.text().is_empty() => Some(image::decode(app, l.code.text().as_bytes().into())),
        _ => None,
    };
    let doc = &mut app.inspector.docs(chat).file;
    if doc.key != key {
        return;
    }
    match res {
        Ok(loaded) => {
            doc.picture.image = picture;
            if loaded.has_text && is_markdown(key) {
                doc.editor.follow(draft.as_ref(), loaded.code.text());
            }
            (doc.loaded, doc.error, doc.version) = (Some(Rc::new(loaded)), None, version);
        }
        Err(e) => doc.error = Some(e),
    }
}

const SVG_VIEWS: [Segment<bool>; 2] = [(true, "Source", &icons::CODE_XML), (false, "Image", &icons::IMAGE)];

pub fn view(app: &App, ui: &Ui, chat: &str, tab: &Tab) -> El {
    let Tab::File { path, display, line } = tab else { return rune::el() };
    let t = ui.t.clone();
    let key = tab.key();
    let doc = app.inspector.docs.get(chat).map(|d| &d.file).filter(|d| d.key == key);
    let loaded = doc.and_then(|d| d.loaded.clone());
    let error = doc.and_then(|d| d.error.clone());
    let conversation = app.data.conversation(chat).conversation;
    // A save here is on show already.
    let fresh = super::model::work_key(conversation.as_deref());
    let (id, whole, own) = (chat.to_owned(), path.clone(), key.clone());
    let trigger = effect(format!("load {chat} {key} {fresh}"), move |app, _| load(app, &id, &whole, &own));
    let page = col().w_full().h_full().child(trigger);

    let source = doc.and_then(|d| d.svg_source).unwrap_or(line.is_some());
    let has_text = loaded.as_ref().is_some_and(|l| !l.code.text().is_empty());
    let switch = (is_svg(path) && has_text).then(|| {
        let id = chat.to_owned();
        segmented(&t, "svg-view", source, &SVG_VIEWS, move |app, source, _| app.inspector.docs(&id).file.svg_source = Some(source))
    });
    if let (None, Some(doc), Some(l)) = (&error, doc, &loaded) {
        if l.picture.is_some() || (switch.is_some() && !source) {
            let size = l.picture.as_ref().map(|p| size_words(p.len()));
            return image::view(page, &t, chat, display, &doc.picture, size, switch);
        }
        if l.has_text && is_markdown(path) {
            return markdown_file::view(page, app, ui, chat, tab, doc);
        }
    }

    let look = app.inspector.look(ui);
    let lines = loaded.as_ref().filter(|_| error.is_none()).map_or(0, |l| l.code.len());
    let copy = (has_text && error.is_none()).then(|| {
        let id = chat.to_owned();
        copy_button(app, &t, &key, "Copy file", move |app| app.inspector.docs.get(&id).map(|d| d.file.text().to_owned()).unwrap_or_default())
    });
    let facts = (lines > 0).then(|| line_count(lines));
    let bar = file_header(&t, display, facts, copy.into_iter().chain(switch.filter(|_| error.is_none())));
    let place = format!("place {chat} {key}");
    let line = line.map(|l| l.clamp(1, lines.max(1) as u32));
    let body = match (&error, &loaded) {
        (Some(e), _) => failed(&look.t, e),
        (_, None) => loading(&look.t, "Loading the file"),
        (_, Some(l)) if !l.has_text => say(&look.t, "This file is binary or too large to show."),
        (_, Some(_)) if lines == 0 => say(&look.t, "This file is empty."),
        (_, Some(l)) => rows(l.clone(), &look, line, doc.map_or(0, |d| d.version)),
    };
    let scroller = col().w_full().grow(1.0).shrink().min_h(0.0).role("region").label("File contents").focusable(true).fill(look.t.background).scroll_xy().child(body);
    let page = page.child(bar).child(keeps_place(scroller, place.clone()).bars(&look.t));
    let Some(line) = line.filter(|l| lines > 0 && doc.is_some_and(|d| d.went_to != Some(*l))) else { return page };
    let id = chat.to_owned();
    page.child(effect(format!("go {place} {line}"), move |app, tx| {
        app.inspector.docs(&id).file.went_to = Some(line);
        tx.scroll_center_in_instant(place.clone(), line_key(line as usize));
    }))
}

pub fn line_count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "line" } else { "lines" })
}

fn line_key(number: usize) -> String {
    format!("line {number}")
}

fn rows(l: Rc<Loaded>, look: &Rc<Look>, line: Option<u32>, version: u64) -> El {
    let ruler = row().h(0.0).pr(24.0).child(look.gutter(" ".repeat(8), look.t.text)).child(look.code(&l.widest, &[])).opacity(0.0).inert();
    let (count, look) = (l.code.len(), look.clone());
    let changes = (version, line, look.line.to_bits(), look.t.dark);
    let height = look.line;
    let list = col()
        .key("rows")
        .w_full()
        .selection_group(true)
        .virtual_rows(count, height, |_: &App, i| line_key(i + 1).into(), move |_: &App, i| {
            let number = i + 1;
            let r = row()
                .key(line_key(number))
                .w_full()
                .h(height)
                .pr(24.0)
                .center_y()
                .child(look.gutter(format!("{number:>6}  "), look.t.passive))
                .child(look.code(l.code.line(i), l.code.paint(i)).selectable(true));
            if line == Some(number as u32) { r.fill(look.t.active) } else { r }
        })
        .virtual_rows_version(changes);
    col().w_fit().min_w_frac(1.0).pt(4.0).pb(24.0).child(ruler).child(list)
}

/// A field holding `text`, with the caret at its start.
pub fn field(text: &str) -> TextEdit {
    let mut edit = TextEdit::new(text);
    (edit.anchor, edit.focus) = (0, 0);
    edit
}
