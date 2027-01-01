//! A sent message's images, as tiles that open at full size (`ChatImages.tsx`).

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use rune::{Cx, El, Image, ImageCache, SurfaceFit, Tx, el, row};
use rune_kit::Dialog;

use super::rows::Rows;
use crate::api::enc;
use crate::app::App;
use crate::icons;
use crate::theme::{RADIUS, RADIUS_LG};
use crate::ui::{Ui, glyph};
use crate::wire::{ImageContent, Message};

const TILE: f32 = 56.0;

enum Slot {
    Loading,
    Ready(Image),
    /// A failure may pass (the daemon was restarting): the next time it comes on screen asks again.
    Failed,
}

struct Lightbox {
    open: bool,
    window: String,
    label: String,
    image: Image,
}

#[derive(Default)]
pub struct Images {
    cache: Option<ImageCache>,
    /// By `<chat>/<message>/<index>`, or `sent:<client id>/<index>` for one this app sent.
    slots: HashMap<String, Slot>,
    lightbox: Option<Lightbox>,
}

fn decode(app: &mut App, bytes: Vec<u8>) -> Image {
    let handle = app.handle.clone();
    // An image is decoded off the UI thread; an update then draws it.
    let cache = app.chat.images.cache.get_or_insert_with(|| ImageCache::new(Arc::new(move || handle.update(|app, _| app.chat.revision += 1))));
    cache.load(bytes)
}

/// Keeps the images of a message being sent, so it shows them without asking the daemon.
pub fn remember_sent(app: &mut App, client_message_id: &str, images: Vec<Vec<u8>>) {
    for (i, bytes) in images.into_iter().enumerate() {
        let image = decode(app, bytes);
        app.chat.images.slots.insert(format!("sent:{client_message_id}/{i}"), Slot::Ready(image));
    }
}

fn load(app: &mut App, chat: &str, message: &str, index: usize) {
    let key = format!("{chat}/{message}/{index}");
    if matches!(app.chat.images.slots.get(&key), Some(Slot::Loading | Slot::Ready(_))) {
        return;
    }
    app.chat.images.slots.insert(key.clone(), Slot::Loading);
    app.chat.revision += 1;
    let (chat, rest) = (chat.to_owned(), format!("/conversation/messages/{}/images/{index}", enc(message)));
    app.spawn(
        move |api| {
            let image: ImageContent = api.read_session(&chat, "GET", &rest, None).ok()?;
            base64::engine::general_purpose::STANDARD.decode(image.data).ok()
        },
        move |app, bytes, _| {
            let slot = bytes.map_or(Slot::Failed, |b| Slot::Ready(decode(app, b)));
            app.chat.images.slots.insert(key, slot);
            app.chat.revision += 1;
        },
    );
}

impl Rows<'_> {
    pub fn message_images(&self, m: &Message, count: usize) -> El {
        let tiles = (0..count).map(|i| self.tile(m, i).key(format!("image-{i}")));
        row().role("list").label("Images").max_w_frac(0.85).flex_wrap().justify_end().gap(8.0).children(tiles)
    }

    fn tile(&self, m: &Message, index: usize) -> El {
        let t = self.t;
        let images = &self.app.chat.images;
        let name = format!("Image {}", index + 1);
        let sent = m.client_message_id.as_ref().and_then(|c| images.slots.get(&format!("sent:{c}/{index}")));
        let slot = sent.or_else(|| images.slots.get(&format!("{}/{}/{index}", self.chat, m.id)));
        let tile = el().size(TILE, TILE).center().radius(RADIUS_LG).border(1.0, t.border).fill(t.hover);
        let (chat, message) = (self.chat.to_owned(), m.id.clone());
        let tile = if sent.is_some() { tile } else { tile.on_mount(move |app: &mut App, _: &mut Tx| load(app, &chat, &message, index)) };
        let broken = |tile: El| {
            tile.role("img").label(format!("{name} could not be loaded")).help("Could not load this image").child(glyph(&icons::IMAGE_OFF, 16.0, t.passive))
        };
        match slot {
            Some(Slot::Failed) => broken(tile),
            Some(Slot::Ready(image)) if image.error().is_some() => broken(tile),
            Some(Slot::Ready(image)) if image.is_ready() => {
                let (window, title, full) = (self.window.to_owned(), name.clone(), image.clone());
                tile.role("button").label(format!("Open {name}")).focusable(true).pixels_fit(image.pixels(), SurfaceFit::Fill).on_press(move |app: &mut App| {
                    app.chat.images.lightbox = Some(Lightbox { open: true, window: window.clone(), label: title.clone(), image: full.clone() });
                })
            }
            _ => tile.label(format!("Loading {name}")),
        }
    }
}

/// The image opened from a tile, over its window.
pub fn lightbox(app: &App, _cx: &mut Cx<App>, ui: &mut Ui) {
    let Some(l) = app.chat.images.lightbox.as_ref().filter(|l| l.window == ui.window) else { return };
    let [w, h] = l.image.size().unwrap_or([1, 1]).map(|n| n.max(1) as f32);
    let scale = ((ui.size.0 * 0.9 - 16.0) / w).min(ui.size.1 * 0.85 / h).min(1.0);
    let picture = el().role("img").label(l.label.clone()).size(w * scale, h * scale).radius(RADIUS).pixels_fit(l.image.pixels(), SurfaceFit::Fit);
    ui.dialog |= l.open;
    Dialog::new(format!("image-{}", ui.window), l.label.clone())
        .header(false)
        .body_padded(false)
        .fit()
        .width(w * scale + 16.0)
        .open(l.open)
        .on_close(|app: &mut App| {
            if let Some(l) = &mut app.chat.images.lightbox {
                l.open = false;
            }
        })
        .child(el().padding(8.0).child(picture))
        .build(&ui.t.kit, &mut ui.layer);
}
