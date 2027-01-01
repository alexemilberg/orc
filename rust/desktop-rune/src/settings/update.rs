//! The updater in the sidebar's footer (`UpdateControl.tsx`). Quiet unless there is something to do: the button that
//! restarts into a downloaded update, progress while it downloads, a mark when the last check failed; otherwise a
//! check button that shows under the pointer. The footer around it must be `.hover_group()`.

use rune::{El, el, row};

use crate::app::App;
use crate::icons;
use crate::platform::{self, Update};
use crate::theme::{LABEL, Theme};
use crate::ui::{Btn, Size, Ui, Variant, button, icon_button, label, spinner};

/// Settings → General's line on updates.
pub fn summary(now: &Update) -> String {
    match now {
        Update::Unsupported => "This build does not update itself.".into(),
        Update::Idle { checked_at: Some(_) } => "Up to date.".into(),
        Update::Idle { checked_at: None } => "Checks for updates on its own.".into(),
        Update::Checking => "Checking for updates…".into(),
        Update::Available { version } => format!("orc {version} is out."),
        Update::Downloading { version, percent } => format!("Downloading orc {version}: {percent}%."),
        Update::Ready { version } => format!("orc {version} is ready. It installs when orc restarts."),
        Update::Error { message } => format!("The update failed: {message}"),
    }
}

/// What can be done about updates now, as a button beside that line.
pub fn action(app: &App, t: &Theme) -> Option<El> {
    let small = |name: &str, variant| button(name, variant).size(Size::Sm);
    let b = match platform::update(app) {
        Update::Unsupported => return None,
        Update::Ready { .. } => return Some(restart(app, t, Size::Sm, Variant::Primary).build(t).key("settings-update")),
        Update::Available { .. } => small("Download", Variant::Primary).on_press(platform::download_update),
        now => small("Check now", Variant::Secondary).disabled(matches!(now, Update::Checking | Update::Downloading { .. })).on_press(check),
    };
    Some(b.build(t).key("settings-update"))
}

fn restart(app: &App, t: &Theme, size: Size, variant: Variant) -> Btn {
    let busy = app.settings.update.installing;
    let mut b = button("Restart to update", variant).size(size).disabled(busy);
    if busy {
        b = b.lead(spinner(t, 12.0, if variant == Variant::Accent { t.on_brand } else { t.on_primary }));
    }
    b.on_press(|app: &mut App, tx: &mut rune::Tx| {
        app.settings.update.installing = true;
        platform::install_update(app, tx);
        // Still here: the installer did not start.
        app.after(10_000, |app, _| app.settings.update.installing = false);
    })
}

#[derive(Default)]
pub struct State {
    /// The user asked for a check, when the last one was at this time.
    asked: Option<Option<String>>,
    /// The user chose to restart; the app quits soon.
    installing: bool,
}

fn check(app: &mut App) {
    if let Update::Idle { checked_at } = platform::update(app) {
        app.settings.update.asked = Some(checked_at);
    }
    platform::check_for_updates(app);
}

/// "Up to date" follows a check the user asked for, until the pointer leaves.
fn confirmed(asked: Option<&Option<String>>, checked_at: &Option<String>) -> bool {
    asked.is_some_and(|before| before != checked_at)
}

pub fn control(app: &App, ui: &mut Ui) -> El {
    let t = &ui.t;
    let s = &app.settings.update;
    match platform::update(app) {
        Update::Unsupported => el(),
        Update::Ready { version } => restart(app, t, Size::Xs, Variant::Accent).help(format!("orc {version} is ready")).build(t).key("update-install"),
        Update::Available { version } => button("Download update", Variant::Accent)
            .size(Size::Xs)
            .help(format!("orc {version} is out"))
            .on_press(platform::download_update)
            .build(t)
            .key("update-download"),
        Update::Downloading { version, percent } => {
            label(format!("Updating {percent}%"), LABEL, t.muted).font_features([(*b"tnum", 1)]).role("status").help(format!("Downloading orc {version}"))
        }
        Update::Checking => {
            row().size(24.0, 24.0).center().role("button").label("Checking for updates").disabled(true).opacity(0.5).child(spinner(t, 14.0, t.muted))
        }
        Update::Error { message } => {
            icon_button(&icons::CIRCLE_ALERT, format!("Update failed: {message}. Check again")).size(Size::Xs).on_press(check).build(t).key("update-check")
        }
        Update::Idle { checked_at } => {
            let confirmed = confirmed(s.asked.as_ref(), &checked_at);
            let help = format!("orc {}. Check for updates", platform::app_version());
            let mut again = icon_button(&icons::REFRESH_CW, "Check for updates").help(help).size(Size::Xs).on_press(check).build(t).key("update-check");
            let mut out = row().gap(4.0).center_y().on_hover_change(|app: &mut App, on, _: &mut rune::Tx| {
                if !on {
                    app.settings.update.asked = None;
                }
            });
            if confirmed {
                out = out.child(label("Up to date", LABEL, t.muted).role("status"));
            } else {
                again = again.group_opacity(0.0, 1.0);
            }
            out.child(again)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::confirmed;

    #[test]
    fn up_to_date_needs_a_check_the_user_asked_for() {
        let (before, after) = (Some("09:00".to_owned()), Some("09:05".to_owned()));
        assert!(!confirmed(None, &after));
        assert!(!confirmed(Some(&before), &before));
        assert!(confirmed(Some(&before), &after) && confirmed(Some(&None), &after));
    }
}
