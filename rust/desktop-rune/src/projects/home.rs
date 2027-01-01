//! Home: each daemon's state, or an invitation to add the first project (`HomePage.tsx`, `DaemonPanel.tsx`).

use rune::{Cx, El, ScrollSpec, Tx, col, row};

use super::open_add;
use crate::app::App;
use crate::icons;
use crate::platform;
use crate::settings;
use crate::theme::{BODY, CAPTION, HEADING, LABEL, RADIUS, Theme, weight};
use crate::ui::{self, Ui, Variant, button, glyph, label};
use crate::wire::{DaemonInfo, DaemonReady, DaemonState, FailReason, is_remote};
use crate::ui::Scrolls as _;

pub fn home(app: &App, _cx: &mut Cx<App>, ui: &mut Ui) -> El {
    // No project on any daemon yet: offer to add one (to any daemon that is up).
    let first_run = app.data.daemons().iter().any(|d| d.state.is_ready()) && !app.data.loading() && app.data.projects.is_empty();
    let body = if first_run { first_project(app, &ui.t) } else { panels(app, &ui.t) };
    ui::page(app, ui, "Home", vec![], vec![body])
}

fn heading(t: &Theme, s: impl Into<String>) -> El {
    label(s, weight(HEADING, 600.0), t.text).role("heading").wrap().shrink()
}

fn open_servers(app: &mut App, tx: &mut Tx) {
    settings::open(app, settings::Section::Servers, tx);
}

fn first_project(app: &App, t: &Theme) -> El {
    let adding = app.projects.adding;
    col()
        .w_full()
        .items_start()
        .gap(12.0)
        .child(heading(t, "Add your first project"))
        .child(label("Clone a repository, or choose a folder with a Git repository that has at least one commit.", BODY, t.muted).wrap())
        .child(
            button(if adding { "Adding…" } else { "Add project" }, Variant::Primary)
                .icon(&icons::PLUS)
                .disabled(adding)
                .on_press(open_add)
                .build(t)
                .key("add-first-project"),
        )
}

/// Every daemon's panel, one under another; a note when the app is connected to none.
fn panels(app: &App, t: &Theme) -> El {
    let Some(daemons) = &app.data.daemons else { return starting(t, "Starting the daemon".into()) };
    if daemons.is_empty() {
        return col()
            .w_full()
            .items_start()
            .gap(12.0)
            .child(heading(t, "Not connected to a daemon"))
            .child(label("Turn on this computer's daemon or connect to a server to run chats.", BODY, t.muted).wrap())
            .child(button("Server settings", Variant::Primary).on_press(open_servers).build(t).key("server-settings"));
    }
    let named = daemons.len() > 1;
    col().w_full().gap(32.0).children(daemons.iter().map(|d| panel(app, t, d, named).key(format!("daemon-{}", d.id))))
}

/// One daemon's state. `named`: the app has several, so the heading names this one.
fn panel(app: &App, t: &Theme, d: &DaemonInfo, named: bool) -> El {
    let remote = is_remote_daemon(d);
    match &d.state {
        DaemonState::Starting => starting(
            t,
            match (named, remote) {
                (true, true) => format!("{}: connecting to server", d.label),
                (true, false) => format!("{}: starting daemon", d.label),
                (false, true) => format!("Connecting to {}", d.label),
                (false, false) => "Starting the daemon".into(),
            },
        ),
        DaemonState::Ready(ready) => connected(app, t, d, ready, named),
        DaemonState::Failed { message, detail, reason } => failed(t, d, message, detail.as_deref(), *reason, named),
    }
}

fn is_remote_daemon(d: &DaemonInfo) -> bool {
    is_remote(&format!("{}:x", d.id))
}

fn starting(t: &Theme, what: String) -> El {
    row().w_full().gap(8.0).center_y().role("status").child(ui::spinner(t, 18.0, t.working)).child(heading(t, what))
}

fn failed(t: &Theme, d: &DaemonInfo, message: &str, detail: Option<&str>, reason: Option<FailReason>, named: bool) -> El {
    let title = if named { format!("{}: {message}", d.label) } else { message.to_owned() };
    let refused = reason == Some(FailReason::Unauthorized);
    let id = d.id.clone();
    let mut panel = col()
        .w_full()
        .gap(12.0)
        .role("status")
        .child(row().w_full().gap(8.0).center_y().child(glyph(&icons::CIRCLE_ALERT, 18.0, t.danger)).child(heading(t, title)));
    if let Some(detail) = detail {
        panel = panel.child(
            col()
                .key("detail")
                .w_full()
                .max_h(240.0)
                .radius(RADIUS)
                .fill(t.card)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(label(detail, CAPTION.mono(), t.muted).wrap_anywhere().selectable(true).w_full().padding(12.0))
                .bar(t),
        );
    }
    if reason == Some(FailReason::Unreachable) {
        panel = panel.child(label("orc keeps trying to reconnect.", LABEL, t.muted));
    }
    let mut buttons = row().gap(8.0);
    if !refused {
        buttons = buttons.child(
            button("Try again", Variant::Primary).on_press(move |app: &mut App, tx: &mut Tx| platform::restart_daemon(app, &id, tx)).build(t).key("retry"),
        );
    }
    if is_remote_daemon(d) {
        let variant = if refused { Variant::Primary } else { Variant::Secondary };
        buttons = buttons.child(button("Server settings", variant).on_press(open_servers).build(t).key("server-settings"));
    }
    panel.child(buttons)
}

fn connected(app: &App, t: &Theme, d: &DaemonInfo, ready: &DaemonReady, named: bool) -> El {
    let remote = is_remote_daemon(d);
    let title = match (named, remote) {
        (true, _) => &d.label,
        (_, true) => "Connected to the server",
        _ => "Connected to the daemon",
    };
    let (folder, error) = match app.projects.details.get(&d.id) {
        Some(Ok(folder)) => (folder.as_str(), None),
        Some(Err(e)) => ("…", Some(e)),
        None => ("…", None),
    };
    let mut rows = vec![ui::detail(t, "Version", &ready.version, false), ui::detail(t, "Address", &ready.address, true)];
    if !remote {
        rows.push(ui::detail(t, "Process", &ready.pid.to_string(), true));
    }
    rows.push(ui::detail(t, "Data folder", folder, true));
    let mut panel = col()
        .w_full()
        .gap(16.0)
        .child(row().w_full().gap(8.0).center_y().child(glyph(&icons::CIRCLE_CHECK, 18.0, t.ready)).child(heading(t, title)))
        .child(col().w_full().gap(8.0).children(rows));
    if let Some((own, theirs)) = &ready.version_mismatch {
        let words = format!("The server runs orc {theirs} and this app is {own}. Update the older one; until then some things may not work.");
        panel = panel.child(label(words, LABEL, t.needs_you).role("alert").wrap());
    }
    if let Some(e) = error {
        panel = panel.child(ui::error_text(t, e));
    }
    panel
}

pub fn load_details(app: &mut App, daemon: &str) {
    app.projects.details.remove(daemon);
    let (id, own) = (daemon.to_owned(), daemon.to_owned());
    app.load(
        format!("daemon-details:{daemon}"),
        0,
        move |api| api.daemon_details(&id),
        move |app, res, _| {
            let details = match res {
                Ok(d) if !d.data_dir.is_empty() => Ok(d.data_dir),
                Ok(_) => Err("The daemon did not say where its data is.".into()),
                Err(e) => Err(format!("{} ({})", e.message, e.code)),
            };
            app.projects.details.insert(own, details);
        },
    );
}
