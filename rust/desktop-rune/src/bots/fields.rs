//! What the new-bot page and a bot's details fill in: text fields, and the bot's colour and shape (`BotFields`).

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, row};
use rune_kit::{TextArea, TextAreaMetrics, TextInput};

use super::avatar;
use super::model::{COLORS, Look, SHAPES, Status};
use crate::app::App;
use crate::theme::{BODY, CONTROL, LABEL, RADIUS, RADIUS_SM, Theme};
use crate::ui;

/// A one-line field (`components/ui/input.tsx`), as wide as its place. `set` gives it its handlers.
pub fn input(t: &Theme, key: &str, label: &str, edit: &TextEdit, set: impl FnOnce(TextInput) -> TextInput) -> El {
    let mut kit = t.kit.clone();
    kit.c.text_faint = t.muted;
    let field = TextInput::new(edit).plain().text_style(CONTROL).height(32.0).width(None).label(label);
    shell(t, edit).px(4.0).child(set(field).build(&kit).key(key.to_owned()))
}

/// A field of several lines, which scrolls when there are more.
pub fn area(t: &Theme, key: &str, label: &str, rows: usize, edit: &TextEdit, set: impl FnOnce(TextArea) -> TextArea) -> El {
    let mut kit = t.kit.clone();
    kit.c.text_faint = t.muted;
    kit.metrics.text_area = Some(TextAreaMetrics { style: BODY, padding: 0.0 });
    let field = TextArea::new(edit).plain().width(None).auto_grow(rows, rows).label(label);
    shell(t, edit).px(12.0).py(8.0).child(set(field).build(&kit).key(key.to_owned()))
}

fn shell(t: &Theme, edit: &TextEdit) -> El {
    let rest = t.input.alpha(t.input.a * 0.5);
    row().w_full().radius(RADIUS).fill(if edit.focused { t.hover } else { rest })
}

/// A name over its field.
pub fn labelled(t: &Theme, name: &str, field: El) -> El {
    col().w_full().gap(6.0).child(ui::label(name, LABEL, t.muted)).child(field)
}

/// A bot's colour and shape. `set` finds the look to change in the app.
pub fn look_picker(t: &Theme, key: &str, look: Look, set: fn(&mut App) -> Option<&mut Look>) -> El {
    let colors = COLORS.map(|color| {
        let on = look.color == color;
        // The chosen one has a ring, 2pt off.
        let mut dot = el().size(16.0, 16.0).radius(8.0).fill(avatar::color(t, color));
        if on {
            dot = dot.outline(2.0, 2.0, t.text);
        }
        choice(t, key, color, 32.0, on, dot).on_press(move |app: &mut App| pick(app, set, |l| l.color = color))
    });
    let shapes = SHAPES.map(|shape| {
        let face = avatar::face(t, Look { shape, ..look }, 26.0, Status::Idle);
        choice(t, key, shape, 40.0, look.shape == shape, face).on_press(move |app: &mut App| pick(app, set, |l| l.shape = shape))
    });
    let group = |name: &str| row().key(name.to_owned()).role("radiogroup").label(name.to_owned());
    let (color_key, shape_key) = (key.to_owned(), key.to_owned());
    col()
        .items_center()
        .gap(8.0)
        .child(group("Colour").children(colors).on_key(move |app: &mut App, e: &KeyEvent, tx: &mut Tx| {
            let Some(next) = set(app).and_then(|l| step(&COLORS, l.color, e)) else { return false };
            pick(app, set, |l| l.color = next);
            tx.focus(format!("{color_key}-{next}"), true);
            true
        }))
        .child(group("Shape").children(shapes).on_key(move |app: &mut App, e: &KeyEvent, tx: &mut Tx| {
            let Some(next) = set(app).and_then(|l| step(&SHAPES, l.shape, e)) else { return false };
            pick(app, set, |l| l.shape = next);
            tx.focus(format!("{shape_key}-{next}"), true);
            true
        }))
}

fn pick(app: &mut App, set: fn(&mut App) -> Option<&mut Look>, change: impl FnOnce(&mut Look)) {
    if let Some(look) = set(app) {
        change(look);
    }
}

fn choice(t: &Theme, key: &str, name: &str, size: f32, on: bool, mark: El) -> El {
    let e = el()
        .key(format!("{key}-{name}"))
        .role("radio")
        .label(name.to_owned())
        .help(name.to_owned())
        .checked(on)
        .size(size, size)
        .center()
        .radius(RADIUS_SM)
        .focusable(true)
        .tab_index(if on { 0 } else { -1 })
        .child(mark);
    if on { e.fill(t.active) } else { e.hover(t.hover) }
}

/// Arrow keys move between a group's choices and pick them.
fn step(all: &[&'static str], now: &str, e: &KeyEvent) -> Option<&'static str> {
    let by = match e.key {
        Key::Right | Key::Down => 1,
        Key::Left | Key::Up => all.len() - 1,
        _ => return None,
    };
    let at = all.iter().position(|c| *c == now)?;
    Some(all[(at + by) % all.len()])
}
