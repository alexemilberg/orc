//! A bot's face (`BotAvatar`): its shape and colour with two eyes, so it is known at a glance.

use rune::{Color, El, Icon, el, icon, oklch};

use super::model::{Look, Status};
use crate::theme::Theme;

/// `--account-color-<name>` in `tokens.css`.
pub fn color(t: &Theme, name: &str) -> Color {
    let lightness = if t.dark { 0.65 } else { 0.6 };
    let (chroma, hue) = match name {
        "red" => (0.15, 25.0),
        "orange" => (0.15, 55.0),
        "amber" => (0.15, 85.0),
        "green" => (0.15, 145.0),
        "teal" => (0.15, 185.0),
        "blue" => (0.15, 250.0),
        "violet" => (0.15, 295.0),
        "pink" => (0.15, 350.0),
        "brown" => (0.07, 60.0),
        _ => (0.01, 270.0),
    };
    oklch(lightness, chroma, hue)
}

/// Drawn in a 48pt box. Pointed shapes are rounded by a stroke in the fill's colour.
macro_rules! bodies {
    ($($name:ident = $stroke:literal, $body:literal;)*) => {
        $(static $name: Icon = Icon {
            name: concat!("bot-", stringify!($name)),
            view: 48.0,
            body: concat!(r#"<g fill="currentColor" stroke="currentColor" stroke-linejoin="round" stroke-width=""#, $stroke, r#"">"#, $body, "</g>"),
        };)*
    };
}

bodies! {
    CIRCLE = "0", r#"<circle cx="24" cy="24" r="21"/>"#;
    PEBBLE = "0", r#"<ellipse cx="24" cy="24" rx="22" ry="18.5" transform="rotate(-14 24 24)"/>"#;
    SQUARE = "0", r#"<rect x="5" y="5" width="38" height="38" rx="11"/>"#;
    PILL = "0", r#"<rect x="2" y="10" width="44" height="28" rx="14"/>"#;
    TRIANGLE = "11", r#"<path d="M24 10 40 37H8Z"/>"#;
    HEXAGON = "7", r#"<path d="M24 6 39 15v18L24 42 9 33V15Z"/>"#;
    CLOUD = "0", r#"<circle cx="21" cy="17" r="11"/><circle cx="34" cy="20" r="9.5"/><circle cx="12" cy="28" r="10"/><circle cx="37" cy="30" r="9"/><circle cx="25" cy="31" r="11"/>"#;
    DROP = "3", r#"<path d="M24 5C28 13 39 19 39 30A15 15 0 0 1 9 30C9 19 20 13 24 5Z"/>"#;
}

/// The eyes around the middle of the box; `$open` and `$close` go around each eye, `$all` moves both.
macro_rules! eyes {
    ($($name:ident = $all:literal, $open:literal, $close:literal;)*) => {
        $(static $name: Icon = Icon {
            name: concat!("bot-", stringify!($name)),
            view: 48.0,
            body: concat!(
                r#"<g fill="currentColor">"#, $all,
                r#"<g transform="translate(0 24)">"#, $open,
                r#"<rect x="17.7" y="-4" width="3.6" height="8" rx="1.8" transform="rotate(-12 19.5 0)"/>"#,
                r#"<rect x="26.7" y="-4" width="3.6" height="8" rx="1.8" transform="rotate(-12 28.5 0)"/>"#,
                $close, "</g></g>"
            ),
        };)*
    };
}

eyes! {
    EYES = "", "", "";
    EYES_WORKING = r#"<animateTransform attributeName="transform" type="translate" values="0 0;0 0;-9 0;-9 0;0 0" keyTimes="0;0.4;0.5;0.9;1" dur="2.4s" repeatCount="indefinite"/>"#, "", "";
    EYES_LIVELY = "", r#"<g><animateTransform attributeName="transform" type="scale" values="1 1;1 1;1 0.1;1 1" keyTimes="0;0.94;0.97;1" dur="5s" repeatCount="indefinite"/>"#, "</g>";
}

/// The shape, and where the middle between its eyes is.
fn shape(name: &str) -> (&'static Icon, f32, f32) {
    match name {
        "pebble" => (&PEBBLE, 28.0, 19.0),
        "square" => (&SQUARE, 28.0, 18.0),
        "pill" => (&PILL, 30.0, 21.0),
        "triangle" => (&TRIANGLE, 24.0, 27.0),
        "hexagon" => (&HEXAGON, 28.0, 19.0),
        "cloud" => (&CLOUD, 28.0, 22.0),
        "drop" => (&DROP, 26.0, 27.0),
        _ => (&CIRCLE, 28.0, 18.0),
    }
}

/// The eyes look about while it works; a dot says it waits for an answer.
/// Decorative: the bot's name is always beside it, and its status is spelled out where it matters.
pub fn face(t: &Theme, look: Look, size: f32, status: Status) -> El {
    draw(t, look, size, if status == Status::Working { &EYES_WORKING } else { &EYES }, status == Status::Waiting && size >= 24.0)
}

/// The large idle one that blinks now and then.
pub fn lively(t: &Theme, look: Look, size: f32) -> El {
    draw(t, look, size, &EYES_LIVELY, false)
}

fn draw(t: &Theme, look: Look, size: f32, eyes: &'static Icon, waits: bool) -> El {
    let (body, x, y) = shape(look.shape);
    let k = size / 48.0;
    let mut face = el()
        .size(size, size)
        .a11y_hidden()
        .child(icon(body, size).color(color(t, look.color)).absolute(0.0, 0.0))
        .child(icon(eyes, size).color(Color::WHITE).absolute((x - 24.0) * k, (y - 24.0) * k));
    if waits {
        face = face.child(el().size(10.0, 10.0).radius(5.0).fill(t.in_review).border(2.0, t.sidebar).pin(None, None, Some(0.0), Some(0.0)));
    }
    face
}
