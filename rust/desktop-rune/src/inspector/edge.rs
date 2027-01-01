//! The handle that sets a rail's width.

use rune::{Cursor, El, Key, Orientation, Phase, el, row};

use crate::app::App;
use crate::theme::Theme;

use super::save_rails;
use super::rail_prefs::{MAX_WIDTH, MIN_WIDTH, clamp_width};

/// Drag a rail's left edge to set the width every rail shares, or use the arrow keys; put it in the rail. It is stored
/// once the drag ends, not on every move.
pub fn resize_handle(app: &App, t: &Theme, name: &str) -> El {
    let width = app.inspector.rails.width;
    row()
        .key("resize")
        .role("separator")
        .orientation(Orientation::Vertical)
        .label(name)
        .range_value(f64::from(width), f64::from(MIN_WIDTH), f64::from(MAX_WIDTH))
        .focusable(true)
        .w(8.0)
        .pin(Some(-4.0), Some(0.0), None, Some(0.0))
        .cursor(Cursor::ResizeColumn)
        .hover_group()
        .on_drag(move |app: &mut App, d, _| {
            match d.phase {
                Phase::Down => (d.data, app.inspector.resizing) = (width, true),
                Phase::Move => app.inspector.rails.width = clamp_width(d.data - d.dx),
                Phase::Up => {
                    app.inspector.resizing = false;
                    save_rails(app);
                }
            }
        })
        .on_key(move |app: &mut App, e, _| {
            let step = match e.key {
                Key::Left => 16.0,
                Key::Right => -16.0,
                _ => return false,
            };
            app.inspector.rails.width = clamp_width(width + step);
            save_rails(app);
            true
        })
        .child(el().w(2.0).pin(Some(3.0), Some(0.0), None, Some(0.0)).fill(t.ring).group_opacity(0.0, 0.6))
}
