//! The tray icon and its menu. It also offers a downloaded update: in the tray the app seldom quits, which is
//! when an update is otherwise installed.

use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};

use super::update::Update;
use super::{closing, windows};
use crate::app::App;
use crate::composer;

fn action(id: &str, label: &str) -> TrayItem {
    TrayItem::Action { id: id.into(), label: label.into(), enabled: true }
}

fn menu(update_ready: bool) -> Vec<TrayItem> {
    let mut items = vec![action("open", "Open orc"), action("new", "New chat"), TrayItem::Separator];
    if update_ready {
        items.push(action("update", "Restart to update"));
    }
    items.push(action("quit", "Quit orc"));
    items
}

/// Without one the app quits rather than hides.
pub fn create(app: &mut App) {
    let handle = app.handle.clone();
    let on_event = move |event| {
        let picked = match event {
            TrayEvent::Activate { .. } => "open".to_owned(),
            TrayEvent::Menu(id) => id,
            _ => return,
        };
        handle.update(move |app, tx| act(app, &picked, tx));
    };
    let size = if cfg!(target_os = "macos") { 18 } else { 32 };
    let tray = TrayIcon::from_png_resized(super::icon_png(), size)
        .and_then(|icon| Tray::new(TraySpec::new(super::app_id(), "orc", icon).tooltip("orc").menu(menu(false)), on_event));
    match tray {
        Ok(tray) => app.platform.tray = Some(tray),
        Err(e) => eprintln!("no tray icon: {e}"),
    }
}

pub fn refresh(app: &App) {
    if let Some(tray) = &app.platform.tray {
        let ready = matches!(super::update(app), Update::Ready { .. });
        tray.set_tooltip(if ready { "orc: update ready" } else { "orc" });
        tray.set_menu(menu(ready));
    }
}

fn act(app: &mut App, picked: &str, tx: &mut Tx) {
    match picked {
        "open" => windows::show_main(app),
        "new" => {
            windows::show_main(app);
            composer::open_new_chat(app, composer::NewChat::default(), tx);
        }
        "update" => closing::request_update(app, tx),
        "quit" => tx.request_quit(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_a_downloaded_update() {
        let labels = |ready| menu(ready).iter().map(|i| if let TrayItem::Action { label, .. } = i { label.clone() } else { "-".into() }).collect::<Vec<_>>();
        assert_eq!(labels(false), ["Open orc", "New chat", "-", "Quit orc"]);
        assert_eq!(labels(true), ["Open orc", "New chat", "-", "Restart to update", "Quit orc"]);
    }
}
