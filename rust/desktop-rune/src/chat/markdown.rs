//! An agent's answer as markdown (`ChatMarkdown.tsx`, `CodeBlock.tsx`): files it names open in the
//! chat's file tab, and code blocks have their language, wrap and copy over them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use rune::{El, Tx, col, row};
use rune_kit::markdown::{CodeFrame, Markdown, MarkdownStyle};

use super::file_ref::{FileRef, code_file_ref, link_file_ref};
use crate::app::App;
use crate::icons;
use crate::theme::{BODY, CONTROL, RADIUS_PANEL, Theme, syntax, weight};
use crate::ui::{self, Size, label};

/// How long "Copied" shows.
const COPIED_MS: u64 = 1400;
/// Marks a link made from inline code, whose text is the path as it stands.
pub const CODE_LINK: &str = "orc-file:";

/// What the code blocks remember, shared with the closures that draw them.
#[derive(Default)]
pub struct Code {
    /// By `<answer>/<block>`. A block starts as the last choice left it.
    wrapped: RefCell<HashMap<String, bool>>,
    /// The last choice. Not saved: a choice made days ago should not reflow every block on launch.
    preferred: Cell<bool>,
    copied: RefCell<Option<String>>,
}

impl Code {
    fn wraps(&self, key: String) -> bool {
        *self.wrapped.borrow_mut().entry(key).or_insert_with(|| self.preferred.get())
    }
}

fn toggle_wrap(app: &mut App, key: &str) {
    let code = &app.chat.code;
    let wrap = !code.wraps(key.to_owned());
    code.preferred.set(wrap);
    code.wrapped.borrow_mut().insert(key.to_owned(), wrap);
    app.chat.revision += 1;
}

/// Says "Copied" only once the text is on the clipboard.
fn copy(key: &str, text: &str, tx: &mut Tx) {
    let key = key.to_owned();
    tx.copy_then(text, move |app: &mut App, res, _| {
        if res.is_err() {
            return;
        }
        app.chat.code.copied.replace(Some(key.clone()));
        app.chat.revision += 1;
        let mine = app.chat.revision;
        app.after(COPIED_MS, move |app, _| {
            // A second copy meanwhile shows for its own time.
            if mine <= app.chat.revision && app.chat.code.copied.borrow().as_ref() == Some(&key) {
                app.chat.code.copied.replace(None);
                app.chat.revision += 1;
            }
        });
    });
}

fn style(t: &Theme) -> MarkdownStyle {
    let body = BODY.lh(24.0);
    let mut s = MarkdownStyle::from_kit(&t.kit)
        .text(t.text)
        .muted(t.muted)
        .body_font(body)
        .paragraph_margin(0.0, 12.0)
        .code_margin(10.0, 10.0)
        .list(20.0, 4.0)
        .list_margin(0.0, 12.0)
        .quote_margin(0.0, 12.0)
        .table_margin(0.0, 12.0)
        .strong_weight(600.0)
        .shortcut_keycaps(false)
        .inline_code_bg(t.secondary)
        .inline_code_text(t.brand_text)
        .inline_code_font(0.9, 400.0)
        .inline_code_pad(5.0)
        .linked_code_chip(t.secondary, 1.0, 4.0)
        .code_block(t.background, t.background)
        .code_block_padding(12.0, 4.0)
        .code_block_radius(0.0)
        .code_block_font(rune::TextStyle::new(13.0, 400.0).lh(21.0).mono())
        .code_block_text(t.text)
        .plain_code_text(t.text)
        .syntax_theme(syntax(t))
        .link(t.brand_text)
        .link_hover(t.link_hover)
        .link_underline(t.brand_text)
        .quote(t.border, 2.0, 12.0, t.muted)
        .rule(t.border)
        .table(t.border, rune::Color::TRANSPARENT)
        .table_font(body)
        .table_cell_padding(8.0, 4.0)
        .table_column_rules(Some(t.border))
        .table_radius(0.0)
        .table_header_weight(600.0);
    for level in 1..=6 {
        s = s.heading_font(level, weight(rune::TextStyle::new(16.0, 600.0).lh(26.0), 600.0)).heading_margin(level, 16.0, 8.0);
    }
    s
}

pub fn file_of(url: &str) -> Option<FileRef> {
    url.strip_prefix(CODE_LINK).map_or_else(|| link_file_ref(url), code_file_ref)
}

pub fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Markdown with its colours and code blocks; what its links do is the caller's. `key` names it among all on screen.
pub fn base(app: &App, t: &Rc<Theme>, key: &str, text: &str, streaming: bool, style: impl FnOnce(MarkdownStyle) -> MarkdownStyle) -> Markdown {
    let code = app.chat.code.clone();
    let looks = (app.chat.revision, Rc::as_ptr(t) as usize);
    let mut md = Markdown::new(text)
        .key(key.to_owned())
        .style(style(self::style(t)))
        .selectable(true)
        .streaming(streaming)
        .html_as_text(true)
        .scroll_wide(true)
        .wrap_anywhere(true)
        .code_wrap_key(looks)
        .code_frame_key(looks);
    if streaming {
        md = md.reveal(0.25);
    }
    let (wraps, name) = (code.clone(), key.to_owned());
    md = md.code_wrap(move |index, _| wraps.wraps(format!("{name}/{index}")));
    let (theme, name) = (t.clone(), key.to_owned());
    md = md.code_frame(move |card, frame| code_block(&theme, &code, &name, card, frame));
    md
}

/// `chat` is whose files the links open; without one, only web links do anything.
pub fn view(app: &App, t: &Rc<Theme>, key: &str, text: &str, chat: Option<&str>, streaming: bool) -> El {
    let mut md = base(app, t, key, text, streaming, |s| s);
    let files = chat.is_some();
    if files {
        md = md.code_link(t.brand_text, |code| code_file_ref(code).map(|_| format!("{CODE_LINK}{code}")));
    }
    let chat = chat.map(str::to_owned);
    md.link_targets(move |url| is_web(url) || (files && file_of(url).is_some()))
        .link_help(move |url| {
            let file = file_of(url).filter(|_| files)?;
            Some(match file.line {
                Some(line) => format!("Open {}:{line}", file.path),
                None => format!("Open {}", file.path),
            })
        })
        .link_help_key(files)
        .on_link_key(&chat)
        .on_link_tx(move |app: &mut App, url: &str, tx: &mut Tx| match (&chat, file_of(url)) {
            (Some(chat), Some(file)) => crate::inspector::open_file(app, chat, &file.path, file.line, tx),
            _ if url.starts_with("https://") => drop(tx.open_url(url)),
            _ => {}
        })
        .build(&t.kit)
}

fn code_block(t: &Theme, code: &Code, answer: &str, card: El, frame: &CodeFrame<'_>) -> El {
    let key = format!("{answer}/{}", frame.index);
    let copied = code.copied.borrow().as_ref() == Some(&key);
    let (wrap_key, copy_key, source) = (key.clone(), key, frame.source.to_owned());
    let wrap = ui::icon_button(&icons::WRAP_TEXT, "Wrap long lines")
        .size(Size::Xs)
        .on(frame.wrapped)
        .on_press(move |app: &mut App| toggle_wrap(app, &wrap_key))
        .build(t)
        .key("wrap")
        .checked(frame.wrapped);
    let mut copy_button = ui::icon_button(if copied { &icons::CHECK } else { &icons::COPY }, if copied { "Copied" } else { "Copy code" }).size(Size::Xs);
    if copied {
        copy_button = copy_button.ink(t.ready);
    }
    let copy_button = copy_button.on_press(move |_: &mut App, tx: &mut Tx| copy(&copy_key, &source, tx)).build(t).key("copy");
    let head = row()
        .w_full()
        .min_h(40.0)
        .gap(10.0)
        .pt(4.0)
        .pl(12.0)
        .pr(8.0)
        .center_y()
        .child(label(frame.language.unwrap_or("text"), CONTROL, t.muted).truncate().grow(1.0).shrink())
        .child(row().gap(2.0).child(wrap).child(copy_button));
    col()
        .key(format!("code-{}", frame.index))
        .w_full()
        .radius(RADIUS_PANEL)
        .border(1.0, t.border)
        .fill(t.background)
        .clip_corners([RADIUS_PANEL; 4])
        .pb(8.0)
        .child(head)
        .child(card)
}

