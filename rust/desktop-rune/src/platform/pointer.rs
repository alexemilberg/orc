//! Where the pointer is while it is out of a window, which hears nothing of it then (`windowCursorPoint` in `main.ts`).

use crate::app::App;

/// The pointer and the size of the window's content, in physical pixels from the content's top left. None where the
/// system does not tell.
pub fn in_window(app: &App, window: &str) -> Option<((i32, i32), (i32, i32))> {
    let (at, (w, h)) = app.platform.windows.content(window)?;
    let (x, y) = position()?;
    Some(((x - at.0, y - at.1), (i32::try_from(w).ok()?, i32::try_from(h).ok()?)))
}

fn position() -> Option<(i32, i32)> {
    // A scripted pointer is not the system's.
    if rune::is_headless() {
        return None;
    }
    #[cfg(windows)]
    return rune_host::platform::win32::pointer_position();
    #[cfg(not(windows))]
    None
}
