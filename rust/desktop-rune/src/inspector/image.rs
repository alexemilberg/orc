//! An image in the file tab (`ImageView.tsx`): fitted to the panel, never enlarged, until the reader zooms with the
//! buttons, Ctrl and the wheel, or a click for its real size.

use std::sync::Arc;

use base64::Engine;
use rune::{Cursor, El, Image, ImageCache, ImageFilter, WheelEvent, col, el, row};

use crate::app::App;
use crate::icons;
use crate::theme::{LABEL, Theme};
use crate::ui::{self, Size, label};
use crate::wire::ImageContent;

use super::file_rules::next_zoom;
use super::parts::{file_header, loading, say};

/// The room around a fitted image, on each side.
const MARGIN: f32 = 16.0;

#[derive(Default)]
pub struct Picture {
    pub image: Option<Image>,
    /// None: fitted.
    zoom: Option<f32>,
    /// The panel it is fitted to.
    room: Option<(f32, f32)>,
}

/// What a message carries as base64.
pub fn bytes(image: &ImageContent) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(&image.data).ok()
}

/// Starts decoding; the window is drawn again when it is done.
pub fn decode(app: &mut App, bytes: Arc<[u8]>) -> Image {
    let handle = app.handle.clone();
    let cache = app.inspector.images.get_or_insert_with(|| ImageCache::new(Arc::new(move || handle.update(|_: &mut App, _| {}))));
    cache.load(bytes)
}

impl Picture {
    /// Its own size, and the scale that fits it.
    fn fit(&self) -> Option<([f32; 2], f32)> {
        let size = self.image.as_ref()?.intrinsic_size()?;
        let (w, h) = self.room.unwrap_or((f32::MAX, f32::MAX));
        let side = |room: f32, size: f32| (room - 2.0 * MARGIN).max(1.0) / size.max(1.0);
        Some((size, side(w, size[0]).min(side(h, size[1])).min(1.0)))
    }

    fn step(&mut self, closer: bool) {
        if let Some((_, fit)) = self.fit() {
            self.zoom = Some(next_zoom(self.zoom.unwrap_or(fit), closer));
        }
    }
}

/// `size`: the file's, in words. `more`: buttons after the zoom.
pub fn view(page: El, t: &Theme, chat: &str, path: &str, picture: &Picture, size: Option<String>, more: Option<El>) -> El {
    let failed = picture.image.as_ref().is_none_or(|i| i.error().is_some());
    let ready = picture.fit().filter(|_| !failed);
    let scale = ready.map_or(1.0, |(_, fit)| picture.zoom.unwrap_or(fit));
    let zoom = ready.map(|_| {
        let button = |icon, name: &'static str, on: bool, change: fn(&mut Picture)| {
            let id = chat.to_owned();
            ui::icon_button(icon, name).size(Size::Xs).disabled(!on).on_press(move |app: &mut App| change(&mut app.inspector.docs(&id).file.picture))
        };
        row()
            .gap(2.0)
            .center_y()
            .child(button(&icons::ZOOM_OUT, "Zoom out", next_zoom(scale, false) != scale, |p| p.step(false)).build(t))
            .child(row().w(40.0).center().child(label(format!("{}%", (scale * 100.0).round()), LABEL, t.muted)))
            .child(button(&icons::ZOOM_IN, "Zoom in", next_zoom(scale, true) != scale, |p| p.step(true)).build(t))
            .child(button(&icons::MAXIMIZE, "Fit to the panel", true, |p| p.zoom = None).on(picture.zoom.is_none()).build(t))
    });
    let facts: Vec<String> = ready.map(|([w, h], _)| format!("{w} × {h}")).into_iter().chain(size).collect();
    let bar = file_header(t, path, Some(facts.join(" · ")), zoom.into_iter().chain(more));

    let body = match (ready, &picture.image) {
        (Some(([w, h], fit)), Some(image)) => {
            let id = chat.to_owned();
            let real = picture.zoom.is_none() && fit < 1.0;
            let mut img = el()
                .role("img")
                .label(path.rsplit('/').next().unwrap_or(path))
                .size(w * scale, h * scale)
                .pixels(image.pixels())
                .image_filter(if scale >= 3.0 { ImageFilter::Nearest } else { ImageFilter::Linear })
                .on_press(move |app: &mut App| app.inspector.docs(&id).file.picture.zoom = real.then_some(1.0));
            if real || picture.zoom.is_some() {
                img = img.cursor(if real { Cursor::ZoomIn } else { Cursor::ZoomOut });
            }
            col().w_fit().min_w_frac(1.0).min_h_frac(1.0).center().child(img)
        }
        _ if failed => say(t, "This image could not be drawn. The file may be damaged."),
        _ => loading(t, "Loading the file"),
    };
    let (id, own) = (chat.to_owned(), chat.to_owned());
    let scroller = col()
        .key(format!("image {chat} {path}"))
        .role("region")
        .label("Image")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll_xy()
        .on_layout(move |app: &mut App, [_, _, w, h]| app.inspector.docs(&own).file.picture.room = Some((w, h)))
        .on_wheel(move |app: &mut App, e: WheelEvent, _| {
            if !e.mods.cmd && !e.mods.ctrl {
                return false;
            }
            if e.dy != 0.0 {
                app.inspector.docs(&id).file.picture.step(e.dy < 0.0);
            }
            true
        })
        .child(body);
    page.child(bar).child(scroller)
}
