//! Images and files attached to a message: picked, pasted or dropped (`Attachments.tsx`, `lib/attachments.ts`).
//!
//! Images go inside the message; any other file is uploaded when the message is sent, so one taken out again sends nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use rune::{ClipboardContent, El, FileDialogOptions, ImageLimits, Pixels, SurfaceFit, Tx, row};

use super::Viewer;
use crate::app::App;
use crate::chat::files::file_chip;
use crate::icons;
use crate::theme::{RADIUS_LG, RADIUS_SM};
use crate::ui::{self, Ui, glyph};
use crate::wire::ImageContent;

/// How many images and files one message may carry together. The limits match the daemon's.
const MAX_ATTACHMENTS: usize = 10;
/// The largest image as base64 (Claude's API refuses more than 5 MiB).
const MAX_IMAGE_BASE64: usize = 5 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_MESSAGE_FILE_BYTES: u64 = 100 * 1024 * 1024;
/// Claude scales images down to about this long edge anyway.
const MAX_EDGE: u32 = 2048;
const TILE: f32 = 56.0;

pub struct Image {
    id: u64,
    name: String,
    pub content: Arc<ImageContent>,
    thumb: Pixels,
    full: Pixels,
}

#[derive(Clone)]
pub struct File {
    id: u64,
    pub name: String,
    pub path: PathBuf,
    size: u64,
}

/// What a picked path or a pasted picture turned out to be.
enum Read {
    Image { name: String, content: ImageContent, thumb: Pixels, full: Pixels },
    File { name: String, path: PathBuf, size: u64 },
    Folder,
    Failed(String),
}

fn mime_of(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        _ => return None,
    })
}

/// The image types agents take as they are; others are converted.
fn as_is(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
}

fn scaled(w: u32, h: u32, rgba: &[u8], scale: f32) -> Option<(u32, u32, Vec<u8>)> {
    let to = |v: u32| ((v as f32 * scale).round() as u32).clamp(1, v);
    let (dw, dh) = (to(w), to(h));
    Some((dw, dh, rune::downsample_rgba(w, h, rgba, dw, dh).ok()?))
}

/// Smaller each time until it fits: as PNG, or as JPEG when that is still too big.
fn reencode(w: u32, h: u32, rgba: &[u8]) -> Option<ImageContent> {
    let mut scale = 1.0;
    for _ in 0..6 {
        let (w, h, small) = scaled(w, h, rgba, scale)?;
        let rgb = || small.as_chunks::<4>().0.iter().flat_map(|p| [0, 1, 2].map(|i| (u16::from(p[i]) * u16::from(p[3]) / 255) as u8)).collect::<Vec<_>>();
        let png = rune::encode_png_rgba8(w, h, &small).ok().map(|b| ("image/png", b));
        let fits = |(mime, bytes): (&str, Vec<u8>)| {
            let data = BASE64.encode(bytes);
            (data.len() <= MAX_IMAGE_BASE64).then(|| ImageContent { mime_type: mime.into(), data })
        };
        let content = png.and_then(fits).or_else(|| rune::encode_jpeg_rgb8(w, h, &rgb(), 85).ok().and_then(|b| fits(("image/jpeg", b))));
        if content.is_some() {
            return content;
        }
        scale *= 0.7;
    }
    None
}

/// None when it is not a picture this app can show (SVG, HEIC, damaged): the agent gets it as a file.
fn read_image(name: String, mime: &str, bytes: Vec<u8>) -> Option<Read> {
    let bytes: Arc<[u8]> = bytes.into();
    let (w, h, rgba) = rune::task::block_on(rune::decode_rgba_scaled(bytes.clone(), MAX_EDGE, ImageLimits::new())).ok()?;
    let own = as_is(mime) && bytes.len().div_ceil(3) * 4 <= MAX_IMAGE_BASE64;
    let content = if own { ImageContent { mime_type: mime.into(), data: BASE64.encode(&bytes) } } else { reencode(w, h, &rgba)? };
    // Enough for the tile on a dense screen.
    let (tw, th, thumb) = scaled(w, h, &rgba, (3.0 * TILE / w.min(h) as f32).min(1.0))?;
    Some(Read::Image { name, content, thumb: Pixels::from_rgba(tw, th, thumb), full: Pixels::from_rgba(w, h, rgba) })
}

fn read_path(path: PathBuf) -> Read {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    let size = match std::fs::metadata(&path) {
        Ok(m) if m.is_dir() => return Read::Folder,
        Ok(m) => m.len(),
        Err(_) => return Read::Failed(name),
    };
    let image = mime_of(&name).filter(|_| size <= MAX_MESSAGE_FILE_BYTES).and_then(|mime| read_image(name.clone(), mime, std::fs::read(&path).ok()?));
    image.unwrap_or(Read::File { name, path, size })
}

/// Why a file cannot be attached beside others of `total` bytes.
fn refused_file(name: &str, size: u64, total: u64) -> Option<String> {
    match size {
        0 => Some(format!("{name} is empty.")),
        _ if size > MAX_FILE_BYTES => Some(format!("{name} is larger than 50 MB.")),
        _ if size + total > MAX_MESSAGE_FILE_BYTES => Some("A message's files can be at most 100 MB together.".into()),
        _ => None,
    }
}

// ── Adding ──

fn add(app: &mut App, key: &str, count: usize, read: impl FnOnce() -> Vec<Read> + Send + 'static) {
    let d = app.composer.drafts.entry(key.to_owned()).or_default();
    if d.sending {
        return;
    }
    // Something was picked: an earlier send's error is over.
    d.error = None;
    d.attach_error = None;
    d.reading += count;
    let key = key.to_owned();
    app.spawn(move |_| read(), move |app, all, _| added(app, &key, count, all));
}

fn added(app: &mut App, key: &str, count: usize, all: Vec<Read>) {
    let first_id = app.composer.next_id;
    app.composer.next_id += all.len() as u64;
    let Some(d) = app.composer.drafts.get_mut(key) else { return };
    d.reading = d.reading.saturating_sub(count);
    let mut problems: Vec<String> = vec![];
    let mut say = |s: String| {
        if !problems.contains(&s) {
            problems.push(s);
        }
    };
    for (id, one) in (first_id..).zip(all) {
        let full = d.images.len() + d.files.len() >= MAX_ATTACHMENTS;
        match one {
            Read::Folder => say("Folders can't be attached. Zip the folder first.".into()),
            _ if full => say(format!("A message can carry at most {MAX_ATTACHMENTS} files and images.")),
            Read::Failed(name) => say(format!("{name} can no longer be read. Remove it, or attach it again.")),
            Read::Image { name, content, thumb, full } => d.images.push(Image { id, name, content: Arc::new(content), thumb, full }),
            Read::File { name, path, size } => match refused_file(&name, size, d.files.iter().map(|f| f.size).sum()) {
                Some(why) => say(why),
                None => d.files.push(File { id, name, path, size }),
            },
        }
    }
    d.attach_error = (!problems.is_empty()).then(|| problems.join(" "));
}

pub fn add_paths(app: &mut App, key: &str, paths: &[PathBuf]) {
    // One over the limit is enough to say so.
    let paths: Vec<PathBuf> = paths.iter().take(MAX_ATTACHMENTS + 1).cloned().collect();
    if !paths.is_empty() {
        add(app, key, paths.len(), move || paths.into_iter().map(read_path).collect());
    }
}

/// Takes a paste's files or picture. One that also carries text (a copy from Word or a spreadsheet has a picture of
/// itself) is left to paste as text.
pub fn paste(app: &mut App, key: &str, content: &ClipboardContent) -> bool {
    if !content.text().trim().is_empty() || app.composer.drafts.get(key).is_some_and(|d| d.sending) {
        return false;
    }
    if !content.files().is_empty() {
        add_paths(app, key, content.files());
        return true;
    }
    let Some(image) = content.image().cloned() else { return false };
    add(app, key, 1, move || read_image("image.png".into(), "image/png", image.png().to_vec()).into_iter().collect());
    true
}

/// The paperclip.
pub fn button(ui: &Ui, key: &str, disabled: bool) -> El {
    let own = key.to_owned();
    ui::icon_button(&icons::PAPERCLIP, "Attach files")
        .disabled(disabled)
        .on_press(move |_: &mut App, tx: &mut Tx| {
            let own = own.clone();
            tx.open_files(FileDialogOptions { title: "Attach files".into(), ..Default::default() }, move |app: &mut App, picked, tx| {
                if let Ok(Some(paths)) = picked {
                    add_paths(app, &own, &paths);
                    super::focus_box(&own, tx);
                }
            });
        })
        .build(&ui.t)
        .key(format!("{key}-attach"))
}

// ── What is attached ──

/// Each removable, images also openable. None when nothing is attached.
pub fn tiles(app: &App, ui: &Ui, key: &str) -> Option<El> {
    let d = app.composer.drafts.get(key).filter(|d| !d.no_attachments())?;
    let t = &ui.t;
    let mut all = rune::col().w_full();
    if !d.images.is_empty() {
        let tiles = d.images.iter().enumerate().map(|(i, image)| image_tile(ui, key, i, image, d.sending));
        all = all.child(row().role("list").label("Attached images").w_full().flex_wrap().gap(8.0).px(6.0).pt(8.0).pb(4.0).children(tiles));
    }
    if !d.files.is_empty() {
        let chips = d.files.iter().map(|f| {
            let (own, id) = (key.to_owned(), f.id);
            let remove = row()
                .key(format!("remove-{id}"))
                .role("button")
                .label(format!("Remove {}", f.name))
                .help("Remove")
                .size(20.0, 20.0)
                .center()
                .radius(RADIUS_SM)
                .hover(t.active)
                .focusable(true)
                .preserve_focus_on_press(true)
                .child(glyph(&icons::X, 12.0, t.muted));
            let remove = if d.sending {
                remove.disabled(true).opacity(0.5)
            } else {
                remove.on_press(move |app: &mut App| {
                    if let Some(d) = app.composer.drafts.get_mut(&own) {
                        d.files.retain(|f| f.id != id);
                    }
                })
            };
            file_chip(t, &f.name, f.size, Some(remove))
        });
        all = all.child(row().role("list").label("Attached files").w_full().flex_wrap().gap(6.0).px(6.0).pt(4.0).pb(4.0).children(chips));
    }
    Some(all)
}

fn image_tile(ui: &Ui, key: &str, i: usize, image: &Image, sending: bool) -> El {
    let t = &ui.t;
    let name = if image.name.is_empty() { format!("Image {}", i + 1) } else { image.name.clone() };
    let (own, id) = (key.to_owned(), image.id);
    let viewer = Viewer { window: ui.window.clone(), name: name.clone(), pixels: image.full.clone() };
    let open = row()
        .key(format!("open-{id}"))
        .role("button")
        .label(format!("Open {name}"))
        .size(TILE, TILE)
        .radius(RADIUS_LG)
        .border(1.0, t.border)
        .fill(t.hover)
        .clip_rounded(RADIUS_LG)
        .focusable(true)
        .pixels_fit(&image.thumb, SurfaceFit::Fill)
        .on_press(move |app: &mut App| app.composer.viewer = Some(viewer.clone()));
    let remove = row()
        .key(format!("remove-{id}"))
        .role("button")
        .label(format!("Remove {name}"))
        .help("Remove")
        .size(20.0, 20.0)
        .center()
        .radius(10.0)
        .border(1.0, t.border)
        .fill(t.secondary)
        .focusable(true)
        .preserve_focus_on_press(true)
        .child(glyph(&icons::X, 12.0, t.text))
        .absolute(TILE - 14.0, -6.0);
    let remove = if sending {
        remove.disabled(true).opacity(0.5)
    } else {
        remove.on_press(move |app: &mut App| {
            if let Some(d) = app.composer.drafts.get_mut(&own) {
                d.images.retain(|i| i.id != id);
            }
        })
    };
    rune::el().key(format!("attached-{id}")).size(TILE, TILE).help(name).child(open).child(remove)
}

/// The bytes behind an image, for the transcript to show at once.
pub fn bytes_of(content: &ImageContent) -> Vec<u8> {
    BASE64.decode(&content.data).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_empty_and_too_large_files() {
        assert_eq!(refused_file("a.bin", MAX_FILE_BYTES, 0), None);
        assert_eq!(refused_file("a.bin", 0, 0).unwrap(), "a.bin is empty.");
        assert_eq!(refused_file("a.bin", MAX_FILE_BYTES + 1, 0).unwrap(), "a.bin is larger than 50 MB.");
        assert!(refused_file("a.bin", 1, 2 * MAX_FILE_BYTES).unwrap().contains("100 MB"));
    }

    #[test]
    fn keeps_images_agents_take_and_converts_others() {
        let png = rune::encode_png_rgba8(300, 200, &[200u8; 300 * 200 * 4]).unwrap();
        let content = |mime, bytes| match read_image("a".into(), mime, bytes) {
            Some(Read::Image { content, .. }) => Some(content),
            _ => None,
        };
        assert_eq!(content("image/png", png.clone()).unwrap().data, BASE64.encode(&png));
        let converted = content("image/bmp", png.clone()).unwrap();
        assert_eq!(converted.mime_type, "image/png");
        assert_eq!(content("image/png", b"<svg/>".to_vec()), None);
    }

    #[test]
    fn shrinks_a_picture_until_it_fits() {
        let mut seed = 1u32;
        let noise: Vec<u8> = (0..2048 * 1536 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let out = reencode(2048, 1536, &noise).unwrap();
        assert!(out.data.len() <= MAX_IMAGE_BASE64);
    }
}
