//! A markdown file as a page (`MarkdownDocument` in `ChatMarkdown.tsx`): its links and images start from its own
//! folder, and a link to a heading scrolls there.

use std::collections::HashMap;
use std::rc::Rc;

use rune::{El, Image, TextStyle, Tx, row};
use rune_kit::markdown::MarkdownStyle;

use crate::app::App;
use crate::chat::file_ref::link_file_ref;
use crate::chat::markdown::{self, CODE_LINK, file_of, is_web};
use crate::chat;
use crate::icons;
use crate::theme::{Theme, weight};
use crate::ui::{glyph, label};

use super::file_rules::{Page, is_svg, resolve};
use super::{image, parts::effect};

/// Where an image of a document is in the worktree. One from the web is only named: opening a file should not
/// tell anyone.
fn place(document: &str, target: &str) -> Option<String> {
    link_file_ref(target).map(|f| resolve(document, &f.path))
}

fn image_key(chat: &str, path: &str) -> String {
    format!("{chat}\0{path}")
}

fn load(app: &mut App, chat: &str, paths: &[String]) {
    for path in paths {
        let (id, own, path) = (chat.to_owned(), image_key(chat, path), path.clone());
        app.spawn(
            move |api| {
                let file = api.workspace_file(&id, &path).ok()?;
                let drawn = file.text.filter(|_| is_svg(&path)).map(String::into_bytes);
                drawn.or_else(|| image::bytes(&file.image?))
            },
            move |app, bytes, _| {
                let image = bytes.map(|b| image::decode(app, b.into()));
                app.inspector.pictures.insert(own, image);
            },
        );
    }
}

fn style(s: MarkdownStyle) -> MarkdownStyle {
    let sizes = [28.0, 21.0, 18.0];
    (1..).zip(sizes).fold(s, |s, (level, size): (u8, f32)| s.heading_font(level, weight(TextStyle::new(size, 600.0).lh((size * 1.3).round()), 600.0)).heading_margin(level, 24.0, 8.0))
}

/// `document`: the file, relative to the worktree. `scope`: the viewport it is in. `read` changes when the file's
/// folder may have: its images are read again.
pub fn view(app: &App, t: &Rc<Theme>, chat: &str, document: &str, page: &Page, scope: &str, read: u64) -> El {
    let paths: Vec<(String, String)> = page.images.iter().filter_map(|src| Some((src.clone(), place(document, src)?))).collect();
    let pictures = &app.inspector.pictures;
    let ready: HashMap<String, Image> = paths.iter().filter_map(|(src, path)| Some((src.clone(), pictures.get(&image_key(chat, path))?.clone()?))).collect();
    let keys = page.headings.iter().map(|(at, anchor)| (*at, format!("heading {anchor}")));
    let (id, own) = (chat.to_owned(), document.to_owned());
    let theme = t.clone();
    let shown = markdown::base(app, t, scope, &page.text, false, style)
        .block_keys(keys)
        .images(move |src| ready.get(src).cloned())
        // An SVG decodes larger than it says it is.
        .image_frame(|el, frame| match frame.image.intrinsic_size() {
            Some([w, _]) => el.max_w(w),
            None => el,
        })
        .image_fallback(move |_, alt| {
            let name = if alt.is_empty() { "Image" } else { alt };
            Some(row().gap(4.0).center_y().child(glyph(&icons::IMAGE, 14.0, theme.muted)).child(label(name, crate::theme::BODY, theme.muted)))
        })
        .code_link(t.brand_text, |code| chat::file_ref::code_file_ref(code).map(|_| format!("{CODE_LINK}{code}")))
        .link_targets(|url| is_web(url) || url.starts_with('#') || file_of(url).is_some())
        .on_link_key((chat, document))
        .on_link_tx(move |app: &mut App, url: &str, tx: &mut Tx| {
            if let Some(anchor) = url.strip_prefix('#') {
                let anchor = chat::file_ref::decode(anchor).to_lowercase();
                tx.scroll_key_to(format!("heading {anchor}"), 0.0);
            } else if let Some(file) = file_of(url) {
                // Inline code names a file from the worktree, a link from the document.
                let path = if url.starts_with(CODE_LINK) { file.path } else { resolve(&own, &file.path) };
                super::open_file(app, &id, &path, file.line, tx);
            } else if url.starts_with("https://") {
                drop(tx.open_url(url));
            }
        })
        .build(&t.kit);
    let wanted: Vec<String> = paths.into_iter().map(|(_, path)| path).collect();
    if wanted.is_empty() {
        return shown;
    }
    let id = chat.to_owned();
    rune::col().w_full().child(effect(format!("images {scope} {read} {wanted:?}"), move |app, _| load(app, &id, &wanted))).child(shown)
}
