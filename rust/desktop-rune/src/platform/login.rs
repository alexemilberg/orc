//! Starting orc as the user signs in. The system keeps this, not a file of ours: it is the system that starts orc.

use rune::login_item::{LoginItemOptions, LoginItemStatus, set_enabled_with, status_with};

use crate::app::App;

/// Tells a start with the computer from one by the user.
const ARG: &str = "--login";

#[derive(Default)]
pub struct State {
    /// None until read, and where orc cannot register itself.
    on: Option<bool>,
    error: Option<String>,
}

/// Not for a development run, which would register a build that comes and goes.
fn is_supported() -> bool {
    cfg!(all(windows, not(debug_assertions))) && option_env!("ORC_VERSION").is_some()
}

fn item() -> LoginItemOptions {
    LoginItemOptions::new().app_id(super::app_id()).display_name("orc").arg(ARG)
}

pub fn started_at_login() -> bool {
    std::env::args().skip(1).any(|a| a == ARG)
}

/// The arguments without ours, which Rune does not know.
pub fn other_args() -> Vec<String> {
    std::env::args().skip(1).filter(|a| a != ARG).collect()
}

/// Whether orc starts at sign-in, None where it cannot; and why the last change failed.
pub fn starts_at_login(app: &App) -> (Option<bool>, Option<&str>) {
    (app.platform.login.on, app.platform.login.error.as_deref())
}

/// Reads it again: Task Manager can change it too.
pub fn refresh(app: &App) {
    if is_supported() {
        app.spawn(|_| status_with(&item()), |app, now, _| app.platform.login.on = now.is_supported().then(|| now.is_enabled()));
    }
}

pub fn set_starts_at_login(app: &mut App, on: bool) {
    app.platform.login.on = Some(on);
    app.platform.login.error = None;
    app.spawn(
        move |_| set_enabled_with(on, &item()).map_err(|e| e.to_string()).map(|now| (now, on)),
        |app, res, _| {
            let login = &mut app.platform.login;
            match res {
                Ok((now, asked)) => {
                    login.on = Some(now.is_enabled());
                    login.error = refused(now, asked).map(str::to_owned);
                }
                Err(e) => {
                    login.on = login.on.map(|on| !on);
                    login.error = Some(format!("The choice could not be saved: {e}"));
                }
            }
        },
    );
}

/// The user's own choice in Windows wins over what an app registers.
fn refused(now: LoginItemStatus, asked: bool) -> Option<&'static str> {
    (asked && !now.is_enabled()).then_some("Windows has orc turned off under Startup apps. Turn it on there, in Windows' own settings.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_when_windows_keeps_it_off() {
        assert!(refused(LoginItemStatus::RequiresApproval, true).is_some());
        assert!(refused(LoginItemStatus::Enabled, true).is_none() && refused(LoginItemStatus::Disabled, false).is_none());
    }
}
