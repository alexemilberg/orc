//! Settings → Servers (`ServerSettings.tsx`): which daemons orc runs chats on.

use rune::{El, SpanFamily, TextEdit, Tx, col, row};

use super::controls::{Field, Switch, group, hint, problem, setting};
use crate::app::App;
use crate::icons;
use crate::platform::{self, ConnectionChange, Server};
use crate::theme::{BODY, Theme};
use crate::ui::{Size, Variant, button, icon_button, label};
use crate::wire::{DaemonState, ENV_DAEMON, LOCAL_DAEMON};

const MAX_SERVER_NAME: usize = 64;
/// `busy` while the form's own change runs; otherwise it holds a daemon's id.
const FORM: &str = "form";

type Problem = (String, Option<String>);

#[derive(Default)]
pub struct State {
    /// The saved server being edited; None while adding a new one.
    editing: Option<String>,
    name: TextEdit,
    url: TextEdit,
    token: TextEdit,
    busy: Option<String>,
    error: Option<Problem>,
    form_error: Option<Problem>,
}

impl State {
    fn reset_form(&mut self) {
        *self = Self { busy: self.busy.take(), error: self.error.take(), ..Self::default() };
    }

    /// Forgets what was typed, as leaving the page does; a change still running keeps its place.
    pub fn leave(&mut self) {
        *self = Self { busy: self.busy.take(), ..Self::default() };
    }
}

/// One line on a daemon's connection now.
pub fn summary(daemon: &str, state: &DaemonState) -> String {
    match state {
        DaemonState::Starting if daemon == LOCAL_DAEMON => "Starting…".into(),
        DaemonState::Starting => "Connecting…".into(),
        DaemonState::Ready(r) => format!("Connected, orc {}.", r.version),
        DaemonState::Failed { message, .. } => message.clone(),
    }
}

fn change(app: &mut App, key: &str, change: ConnectionChange) {
    let s = &mut app.settings.servers;
    s.busy = Some(key.to_owned());
    s.error = None;
    platform::change_connections(app, change, |app, res, _| {
        let s = &mut app.settings.servers;
        s.busy = None;
        s.error = res.err();
    });
}

fn can_save(app: &App) -> bool {
    let s = &app.settings.servers;
    s.busy.is_none() && !s.url.text.trim().is_empty() && (!s.token.text.trim().is_empty() || keeps_token(app))
}

fn keeps_token(app: &App) -> bool {
    let editing = &app.settings.servers.editing;
    editing.is_some() && platform::connections(app).servers.iter().any(|s| Some(&s.id) == editing.as_ref() && s.has_token)
}

fn save(app: &mut App, _: &mut Tx) {
    if !can_save(app) {
        return;
    }
    let s = &mut app.settings.servers;
    s.busy = Some(FORM.into());
    s.form_error = None;
    let filled = |e: &TextEdit| Some(e.text.trim().to_owned()).filter(|t| !t.is_empty());
    let asked = ConnectionChange::SaveServer { id: s.editing.clone(), url: s.url.text.trim().to_owned(), token: filled(&s.token), name: filled(&s.name) };
    platform::change_connections(app, asked, |app, res, _| {
        let s = &mut app.settings.servers;
        s.busy = None;
        match res {
            Ok(_) => s.reset_form(),
            Err(e) => s.form_error = Some(e),
        }
    });
}

pub fn view(app: &App, t: &Theme, narrow: bool) -> Vec<El> {
    let view = platform::connections(app);
    let state_of = |id: &str| app.data.daemon(id).map(|d| summary(id, &d.state));
    if let Some(url) = &view.from_env {
        let name = if url.is_empty() { "ORC_REMOTE_URL" } else { url };
        let status = hint(state_of(ENV_DAEMON).unwrap_or_else(|| "…".into()), t.muted).role("status");
        let how = hint("Set by ORC_REMOTE_URL for this run. Start orc without it to choose servers here.", t.muted);
        return vec![group(t, None, vec![setting(t, narrow, name, Some(how), status)])];
    }
    let s = &app.settings.servers;
    let busy = s.busy.is_some();
    let here = state_of(LOCAL_DAEMON).filter(|_| view.local).unwrap_or_else(|| "Off. Its projects and chats are hidden while it is off.".into());
    let toggle = Switch { key: "server-local", label: "Run chats on this computer", on: view.local, disabled: busy, help: None }
        .show(t, |app, on, _| change(app, LOCAL_DAEMON, ConnectionChange::Local(on)));
    let mut out = vec![group(t, None, vec![setting(t, narrow, "This computer", Some(hint(here, t.muted)), toggle)])];
    if !view.servers.is_empty() {
        out.push(group(t, Some("Servers"), view.servers.iter().map(|server| server_row(app, t, narrow, server, busy)).collect()));
    }
    if let Some((message, detail)) = &s.error {
        out.push(col().px(16.0).mt(-12.0).child(problem(t, message, detail.as_deref())));
    }
    out.push(form(app, t));
    out
}

fn server_row(app: &App, t: &Theme, narrow: bool, server: &Server, busy: bool) -> El {
    let name = server.name.as_deref().unwrap_or(&server.url);
    let status = match app.data.daemon(&server.id) {
        _ if !server.enabled => "Off".into(),
        Some(d) => summary(&server.id, &d.state),
        None => "Connecting…".into(),
    };
    let line = if server.name.is_some() {
        hint(format!("{} · {status}", server.url), t.muted).span_family(0..server.url.len(), SpanFamily::Mono)
    } else {
        hint(status, t.muted)
    };
    let (edited, removed, switched) = (server.clone(), server.id.clone(), server.id.clone());
    let edit = icon_button(&icons::PENCIL, format!("Edit {name}")).help("Edit").size(Size::Xs).disabled(busy).on_press(move |app: &mut App, tx: &mut Tx| {
        let s = &mut app.settings.servers;
        s.editing = Some(edited.id.clone());
        s.name = TextEdit::new(edited.name.clone().unwrap_or_default());
        s.url = TextEdit::new(edited.url.clone());
        s.token = TextEdit::default();
        s.form_error = None;
        tx.focus_and_reveal("server-name", false);
    });
    let remove = icon_button(&icons::TRASH_2, format!("Remove {name}")).help("Remove").size(Size::Xs).variant(Variant::DestructiveGhost).disabled(busy).on_press(move |app: &mut App| {
        if app.settings.servers.editing.as_ref() == Some(&removed) {
            app.settings.servers.reset_form();
        }
        change(app, &removed, ConnectionChange::RemoveServer(removed.clone()));
    });
    let key = format!("server-on-{}", server.id);
    let toggle = Switch { key: &key, label: &format!("Run chats on {name}"), on: server.enabled, disabled: busy, help: None }
        .show(t, move |app, on, _| change(app, &switched, ConnectionChange::ServerEnabled { id: switched.clone(), enabled: on }));
    let controls = row().gap(4.0).center_y().child(edit.build(t).key(format!("server-edit-{}", server.id))).child(remove.build(t).key(format!("server-remove-{}", server.id))).child(toggle.ml(4.0));
    setting(t, narrow, name, Some(line), controls)
}

fn form(app: &App, t: &Theme) -> El {
    let s = &app.settings.servers;
    let (busy, editing) = (s.busy.is_some(), s.editing.is_some());
    let labelled = |name: El, field: El, note: Option<El>| col().w_full().px(16.0).py(10.0).gap(6.0).child(name).child(field).children(note);
    let word = |w: &str| label(w, BODY, t.text);
    let name = labelled(
        row().gap(4.0).child(word("Name")).child(label("(optional)", BODY, t.muted)),
        Field { key: "server-name", label: "Name", placeholder: "Home server", disabled: busy, max_len: Some(MAX_SERVER_NAME), ..Field::default() }
            .show(t, &s.name, |a| &mut a.settings.servers.name, save),
        Some(hint("What orc calls this server. Leave it empty to use its address.", t.muted)),
    );
    let url = labelled(
        word("Address"),
        Field { key: "server-url", label: "Address", placeholder: "http://192.168.1.50:3301", mono: true, disabled: busy, ..Field::default() }
            .show(t, &s.url, |a| &mut a.settings.servers.url, save),
        None,
    );
    let kept = if keeps_token(app) { "Saved; enter a new one to replace it" } else { "orc_…" };
    let how = "Make one on the server with orcd token create <name>.";
    let command = 28..how.len() - 1;
    let token = labelled(
        word("Device token"),
        Field { key: "server-token", label: "Device token", placeholder: kept, mono: true, secret: true, disabled: busy, ..Field::default() }
            .show(t, &s.token, |a| &mut a.settings.servers.token, save),
        Some(hint(how, t.muted).span_family(command, SpanFamily::Mono)),
    );
    let doing = match (s.busy.as_deref() == Some(FORM), editing) {
        (true, true) => "Saving…",
        (true, false) => "Connecting…",
        (false, true) => "Save",
        (false, false) => "Connect",
    };
    let mut end = row().w_full().px(16.0).py(10.0).gap(8.0).center_y();
    end = match &s.form_error {
        Some((message, detail)) => end.child(problem(t, message, detail.as_deref()).grow(1.0)),
        None => end.justify_end(),
    };
    if editing {
        end = end.child(button("Cancel", Variant::Secondary).disabled(busy).on_press(|app: &mut App| app.settings.servers.reset_form()).build(t).key("server-cancel"));
    }
    end = end.child(button(doing, Variant::Primary).disabled(!can_save(app)).on_press(save).build(t).key("server-save"));
    group(t, Some(if editing { "Edit server" } else { "Add a server" }), vec![name, url, token, end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_connection_is_doing() {
        let ready = DaemonState::Ready(crate::wire::DaemonReady { version: "0.49.2".into(), ..Default::default() });
        assert_eq!(summary(LOCAL_DAEMON, &DaemonState::Starting), "Starting…");
        assert_eq!(summary("srv1", &DaemonState::Starting), "Connecting…");
        assert_eq!(summary("srv1", &ready), "Connected, orc 0.49.2.");
    }
}
