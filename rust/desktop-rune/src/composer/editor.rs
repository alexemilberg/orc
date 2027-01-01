//! What every message box is made of: its text, its frame that takes drops, its errors, and the image viewer.

use std::path::PathBuf;

use rune::{ClipboardContent, Color, El, KeyEvent, SurfaceFit, TextStyle, Tx, col, el};
use rune_kit::{TextArea, TextAreaMetrics};

use super::{Source, attachments, slash};
use crate::app::App;
use crate::settings::SendKey;
use crate::theme::{BODY, LABEL, RADIUS, RADIUS_PANEL};
use crate::ui::{Ui, label};

pub struct Text<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub placeholder: &'a str,
    pub font: TextStyle,
    pub hint: Color,
    /// On every side.
    pub padding: f32,
    /// How many lines it shows, and how tall it grows.
    pub rows: usize,
    pub max_height: Option<f32>,
    pub disabled: bool,
    pub read_only: bool,
    /// Where its `/` menu comes from; None has none.
    pub slash: Option<Source>,
}

impl<'a> Text<'a> {
    pub fn new(ui: &Ui, key: &'a str, label: &'a str, placeholder: &'a str) -> Self {
        Self { key, label, placeholder, font: BODY, hint: ui.t.passive, padding: 4.0, rows: 1, max_height: None, disabled: false, read_only: false, slash: None }
    }
}

pub fn text_key(key: &str) -> String {
    format!("{key}-text")
}

pub fn text(app: &App, ui: &Ui, x: Text, submit: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let edit = app.composer.drafts.get(x.key).map_or(&app.composer.blank, |d| &d.edit);
    let mut kit = ui.t.kit.clone();
    kit.c.text_faint = x.hint;
    kit.metrics.text_area = Some(TextAreaMetrics { style: x.font, padding: x.padding });
    kit.metrics.text_area_min_height = Some(0.0);
    let own = x.key.to_owned();
    let paste_key = own.clone();
    let mut area = TextArea::new(edit)
        .plain()
        .width(None)
        .label(x.label)
        .placeholder(x.placeholder)
        .disabled(x.disabled)
        .read_only(x.read_only)
        .scroll_bar(true)
        .return_inserts_newline(SendKey::of(&app.prefs) == SendKey::ModEnter)
        .on_edit(move |app: &mut App| &mut app.composer.draft(&own).edit)
        .on_input_paste(move |app: &mut App, content: &ClipboardContent, _: &mut Tx| attachments::paste(app, &paste_key, content))
        .on_submit(submit);
    let lines = x.rows as f32 * x.font.line_px();
    area = match x.max_height {
        Some(h) => area.auto_grow(x.rows, (h / x.font.line_px()).ceil() as usize).max_height(h),
        None => area.auto_grow(x.rows, x.rows).max_height(lines),
    };
    if let Some(source) = x.slash {
        let key = x.key.to_owned();
        let (change_key, change_source) = (key.clone(), source.clone());
        let (caret_key, caret_source) = (key.clone(), source.clone());
        area = area
            .on_change(move |app: &mut App, _: &mut Tx| slash::follow(app, &change_key, &change_source))
            .on_input_selection(move |app: &mut App, _: &mut Tx| slash::follow(app, &caret_key, &caret_source))
            .on_key_preview(move |app: &mut App, ev: &KeyEvent, tx: &mut Tx| slash::on_key(app, &key, &source, ev, tx));
    }
    area.build(&kit).key(text_key(x.key))
}

/// The box around it: the focus ring is inset, and files dropped anywhere on it attach.
pub fn frame(app: &App, ui: &Ui, key: &str, closed: bool, body: El) -> El {
    let ring = ui.t.ring;
    let mut body = body.key(key).focus_within_ring(2.0, -2.0, ring);
    if app.composer.drafts.get(key).is_some_and(|d| d.dragging) {
        body = body.outline(2.0, -2.0, ring);
    }
    if closed {
        return body;
    }
    let (own, hover) = (key.to_owned(), key.to_owned());
    body.on_drop_files(move |app: &mut App, paths: &[PathBuf], tx: &mut Tx| {
        app.composer.draft(&own).dragging = false;
        attachments::add_paths(app, &own, paths);
        super::focus_box(&own, tx);
    })
    .on_drop_hover(move |app: &mut App, over, _: &mut Tx| app.composer.draft(&hover).dragging = over)
}

/// Why the last send or attachment failed.
pub fn error(app: &App, ui: &Ui, key: &str) -> Option<El> {
    let d = app.composer.drafts.get(key)?;
    d.error.as_ref().or(d.attach_error.as_ref()).map(|e| crate::ui::error_text(&ui.t, e))
}

/// The image opened from a tile, over the window it was opened in.
pub fn viewer(app: &App, ui: &mut Ui) {
    let Some(v) = app.composer.viewer.as_ref().filter(|v| v.window == ui.window) else { return };
    let t = &ui.t;
    let (iw, ih) = v.pixels.size();
    let (ww, wh) = ui.size;
    let scale = ((ww * 0.9 - 16.0) / iw as f32).min(wh * 0.85 / ih as f32).min(1.0);
    let (w, h) = (iw as f32 * scale, ih as f32 * scale);
    ui.dialog = true;
    ui.layer.push(el().key("viewer-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(t.scrim).a11y_hidden());
    ui.layer.push(
        col()
            .key("viewer")
            .role("dialog")
            .label(v.name.clone())
            .absolute((ww - w - 18.0) / 2.0, (wh - h - 18.0) / 2.0)
            .padding(8.0)
            .radius(RADIUS_PANEL)
            .border(1.0, t.border)
            .fill(t.popover)
            .modal_tx(true, |app: &mut App, _: &mut Tx| app.composer.viewer = None)
            .child(el().role("img").label(v.name.clone()).size(w, h).radius(RADIUS).pixels_fit(&v.pixels, SurfaceFit::Fit)),
    );
}

/// A quiet line under a box.
pub fn note(ui: &Ui, s: &str) -> El {
    label(s, LABEL, ui.t.muted).role("status").wrap()
}
