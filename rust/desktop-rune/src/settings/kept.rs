//! The settings a daemon keeps, for all its chats and for one project: read as their page opens, and sent as they
//! change. A text is sent when its field is left, or with Enter; refused text stays in the field with the reason.

use rune::{TextEdit, Tx};
use serde_json::{Value, json};

use super::Section;
use crate::api::{Api, ApiError, ApiResult, enc, parse};
use crate::app::App;
use crate::wire::{DaemonSettings, Project, qualify, split_id};

impl Api {
    pub fn daemon_settings(&self, daemon: &str) -> ApiResult<DaemonSettings> {
        parse(self.call(daemon, "GET", "/api/v1/settings", None)?["settings"].take())
    }

    pub fn change_daemon_settings(&self, daemon: &str, change: &Value) -> ApiResult<DaemonSettings> {
        parse(self.call(daemon, "PATCH", "/api/v1/settings", Some(change))?["settings"].take())
    }

    pub fn change_project_settings(&self, id: &str, change: &Value) -> ApiResult<Project> {
        let (daemon, own) = split_id(id);
        let body = json!({ "settings": change });
        let p: Project = parse(self.call(daemon, "PATCH", &format!("/api/v1/projects/{}", enc(own)), Some(&body))?["project"].take())?;
        Ok(Project { id: qualify(daemon, &p.id), ..p })
    }
}

/// A text setting and its field.
#[derive(Default)]
pub struct Text {
    pub edit: TextEdit,
    /// What was last sent, or came from the daemon: leaving the field with it does not send it again.
    tried: String,
    /// Changes on their way to the daemon.
    waiting: usize,
    pub error: Option<String>,
}

impl Text {
    /// What the daemon has now. What is being typed meanwhile stays, and so does a text whose own answer
    /// is on its way or was no: the answer to another field's change says nothing about it.
    fn settle(&mut self, value: &str) {
        if self.waiting == 0 && self.error.is_none() && self.edit.text == self.tried {
            if self.edit.text != value {
                let focused = self.edit.focused;
                self.edit = TextEdit::new(value);
                self.edit.focused = focused;
            }
            self.tried = value.to_owned();
        }
    }

    /// The text to send, once.
    fn take_change(&mut self) -> Option<String> {
        if self.edit.text == self.tried {
            return None;
        }
        self.tried.clone_from(&self.edit.text);
        self.error = None;
        Some(self.tried.clone())
    }

    /// The answer to one of this text's changes, of which the last one counts.
    fn answered(&mut self, refused: Option<String>) {
        self.waiting = self.waiting.saturating_sub(1);
        if self.waiting == 0 {
            self.error = refused;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    BranchPrefix,
    BaseBranch,
    SetupCommand,
    CopyFiles,
}

const TEXTS: [Which; 4] = [Which::BranchPrefix, Which::BaseBranch, Which::SetupCommand, Which::CopyFiles];

impl Which {
    fn change(self, text: &str) -> Value {
        match self {
            Self::BranchPrefix => json!({ "branchPrefix": text }),
            Self::BaseBranch => json!({ "baseBranch": text }),
            Self::SetupCommand => json!({ "setupCommand": text }),
            Self::CopyFiles => json!({ "copyFiles": text.split('\n').collect::<Vec<_>>() }),
        }
    }
}

#[derive(Default)]
pub struct State {
    /// The daemon picked under Chats; None for the first.
    daemon: Option<String>,
    /// The settings on that page, and whose they are.
    pub daemon_settings: Option<(String, DaemonSettings)>,
    pub daemon_error: Option<String>,
    /// The project picked under Projects; None for the first.
    project: Option<String>,
    pub project_shown: Option<Project>,
    pub project_error: Option<String>,
    texts: [Text; 4],
}

impl State {
    pub fn text(&self, which: Which) -> &Text {
        &self.texts[which as usize]
    }

    pub fn text_mut(&mut self, which: Which) -> &mut Text {
        &mut self.texts[which as usize]
    }

    fn set_daemon(&mut self, daemon: &str, now: DaemonSettings) {
        if self.daemon_settings.as_ref().is_none_or(|(id, _)| id != daemon) {
            *self.text_mut(Which::BranchPrefix) = Text::default();
        }
        self.text_mut(Which::BranchPrefix).settle(&now.branch_prefix);
        self.daemon_settings = Some((daemon.to_owned(), now));
        self.daemon_error = None;
    }

    fn set_project(&mut self, now: Project) {
        if self.project_shown.as_ref().is_none_or(|p| p.id != now.id) {
            for which in &TEXTS[1..] {
                *self.text_mut(*which) = Text::default();
            }
        }
        if let Some(s) = &now.settings {
            self.text_mut(Which::BaseBranch).settle(&s.base_branch);
            self.text_mut(Which::SetupCommand).settle(&s.setup_command);
            self.text_mut(Which::CopyFiles).settle(&s.copy_files.join("\n"));
        }
        self.project_shown = Some(now);
        self.project_error = None;
    }
}

/// The daemon Settings → Chats is about: the one picked while it is up, else the first that is.
pub fn daemon(app: &App) -> Option<String> {
    let mut ready = app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| &d.id);
    let picked = app.settings.kept.daemon.as_ref();
    ready.clone().find(|id| Some(*id) == picked).or_else(|| ready.next()).cloned()
}

/// The project Settings → Projects is about.
pub fn project(app: &App) -> Option<String> {
    let picked = app.settings.kept.project.as_ref();
    let all = &app.data.projects;
    all.iter().find(|p| Some(&p.id) == picked).or(all.first()).map(|p| p.id.clone())
}

pub fn pick_daemon(app: &mut App, id: &str) {
    leave(app);
    app.settings.kept.daemon = Some(id.to_owned());
    enter(app);
}

pub fn pick_project(app: &mut App, id: &str) {
    leave(app);
    app.settings.kept.project = Some(id.to_owned());
    enter(app);
}

/// Reads what the page on screen shows.
pub fn enter(app: &mut App) {
    match app.settings.section {
        _ if app.settings.open_in.is_none() => {}
        Section::Chats => {
            let Some(id) = daemon(app) else { return };
            let ask = id.clone();
            app.load("daemon-settings", 0, move |api| api.daemon_settings(&ask), move |app, res, _| daemon_answer(app, &id, res));
        }
        Section::Projects => {
            let Some(id) = project(app) else { return };
            let ask = id.clone();
            app.load("project-settings", 0, move |api| api.project(&ask), move |app, res, _| {
                if project(app).as_ref() == Some(&id) {
                    match res {
                        Ok(p) => app.settings.kept.set_project(p),
                        Err(e) => app.settings.kept.project_error = Some(e.message),
                    }
                }
            });
        }
        _ => {}
    }
}

/// Saves the texts still being typed, as the page closes or turns to something else. What was refused
/// gives way to what the daemon has on the next visit.
pub fn leave(app: &mut App) {
    for which in TEXTS {
        save_text(app, which);
        app.settings.kept.text_mut(which).error = None;
    }
}

fn daemon_answer(app: &mut App, id: &str, res: ApiResult<DaemonSettings>) {
    if daemon(app).as_deref() != Some(id) {
        return;
    }
    match res {
        Ok(now) => app.settings.kept.set_daemon(id, now),
        Err(e) => {
            let label = app.data.daemon(id).map_or("this computer", |d| d.label.as_str());
            app.settings.kept.daemon_error = Some(reason(&e, label));
        }
    }
}

fn reason(e: &ApiError, label: &str) -> String {
    match e.status {
        404 | 405 => format!("orc on {label} is too old for these settings. Update it to change them."),
        _ => e.message.clone(),
    }
}

pub fn change_daemon(app: &mut App, change: Value) {
    let Some((id, _)) = app.settings.kept.daemon_settings.clone() else { return };
    let ask = id.clone();
    app.spawn(move |api| api.change_daemon_settings(&ask, &change), move |app, res, _| daemon_answer(app, &id, res));
}

pub fn change_project(app: &mut App, change: Value) {
    let Some(id) = app.settings.kept.project_shown.as_ref().map(|p| p.id.clone()) else { return };
    let ask = id.clone();
    app.spawn(move |api| api.change_project_settings(&ask, &change), move |app, res, _| {
        let kept = &mut app.settings.kept;
        if kept.project_shown.as_ref().is_some_and(|p| p.id == id) {
            match res {
                Ok(p) => kept.set_project(p),
                Err(e) => kept.project_error = Some(e.message),
            }
        }
    });
}

pub fn save_text(app: &mut App, which: Which) {
    let kept = &mut app.settings.kept;
    let Some(text) = kept.text_mut(which).take_change() else { return };
    let change = which.change(&text);
    // The answer holds for what it was asked about, which may have left the page since.
    if which == Which::BranchPrefix {
        let Some((id, _)) = kept.daemon_settings.clone() else { return };
        let ask = id.clone();
        kept.text_mut(which).waiting += 1;
        app.spawn(move |api| api.change_daemon_settings(&ask, &change), move |app, res, _| {
            let kept = &mut app.settings.kept;
            if kept.daemon_settings.as_ref().is_some_and(|(now, _)| *now == id) {
                kept.text_mut(which).answered(res.as_ref().err().map(|e| e.message.clone()));
                if let Ok(now) = res {
                    kept.set_daemon(&id, now);
                }
            }
        });
        return;
    }
    let Some(id) = kept.project_shown.as_ref().map(|p| p.id.clone()) else { return };
    let ask = id.clone();
    kept.text_mut(which).waiting += 1;
    app.spawn(move |api| api.change_project_settings(&ask, &change), move |app, res, _| {
        let kept = &mut app.settings.kept;
        if kept.project_shown.as_ref().is_some_and(|p| p.id == id) {
            kept.text_mut(which).answered(res.as_ref().err().map(|e| e.message.clone()));
            if let Ok(p) = res {
                kept.set_project(p);
            }
        }
    });
}

/// Enter in a field.
pub fn submit(which: Which) -> fn(&mut App, &mut Tx) {
    match which {
        Which::BranchPrefix => |app, _| save_text(app, Which::BranchPrefix),
        Which::BaseBranch => |app, _| save_text(app, Which::BaseBranch),
        Which::SetupCommand => |app, _| save_text(app, Which::SetupCommand),
        Which::CopyFiles => |app, _| save_text(app, Which::CopyFiles),
    }
}

pub fn edit_of(which: Which) -> fn(&mut App) -> &mut TextEdit {
    match which {
        Which::BranchPrefix => |app| &mut app.settings.kept.text_mut(Which::BranchPrefix).edit,
        Which::BaseBranch => |app| &mut app.settings.kept.text_mut(Which::BaseBranch).edit,
        Which::SetupCommand => |app| &mut app.settings.kept.text_mut(Which::SetupCommand).edit,
        Which::CopyFiles => |app| &mut app.settings.kept.text_mut(Which::CopyFiles).edit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::ProjectSettings;

    fn typed(t: &mut Text, s: &str) {
        t.edit = TextEdit::new(s);
    }

    #[test]
    fn a_text_is_sent_once_and_takes_the_daemons_spelling() {
        let mut t = Text::default();
        t.settle("orchestrator");
        assert_eq!(t.take_change(), None);
        typed(&mut t, " mine ");
        assert_eq!(t.take_change().as_deref(), Some(" mine "));
        assert_eq!(t.take_change(), None);
        t.settle("mine");
        assert_eq!(t.take_change(), None);
        assert_eq!(t.edit.text, "mine");
    }

    #[test]
    fn what_is_typed_while_an_answer_is_on_its_way_stays() {
        let mut t = Text::default();
        typed(&mut t, "a");
        t.take_change();
        typed(&mut t, "ab");
        t.settle("a");
        assert_eq!(t.edit.text, "ab");
        assert_eq!(t.take_change().as_deref(), Some("ab"));
    }

    #[test]
    fn another_fields_answer_leaves_a_refused_text_and_its_reason() {
        let mut t = Text::default();
        t.settle("main");
        typed(&mut t, "nope");
        t.take_change();
        t.waiting += 1;
        t.settle("main");
        assert_eq!(t.edit.text, "nope");
        t.answered(Some("no such branch".into()));
        t.settle("main");
        assert_eq!((t.edit.text.as_str(), t.error.as_deref()), ("nope", Some("no such branch")));
        typed(&mut t, "dev");
        t.take_change();
        t.waiting += 1;
        t.answered(None);
        t.settle("dev");
        assert_eq!((t.edit.text.as_str(), t.error), ("dev", None));
    }

    #[test]
    fn another_projects_fields_start_afresh() {
        let p = |id: &str, branch: &str| Project { id: id.into(), settings: Some(ProjectSettings { base_branch: branch.into(), ..Default::default() }), ..Default::default() };
        let mut s = State::default();
        s.set_project(p("a", "dev"));
        typed(s.text_mut(Which::BaseBranch), "nope");
        s.text_mut(Which::BaseBranch).take_change();
        s.text_mut(Which::BaseBranch).error = Some("no such branch".into());
        s.set_project(p("b", ""));
        assert!(s.text(Which::BaseBranch).edit.text.is_empty() && s.text(Which::BaseBranch).error.is_none());
    }

    #[test]
    fn an_old_daemon_is_told_apart_from_a_failure() {
        let e = |status| ApiError { status, ..ApiError::new("X", "Went wrong.") };
        assert!(reason(&e(404), "Box").starts_with("orc on Box is too old"));
        assert_eq!(reason(&e(500), "Box"), "Went wrong.");
    }
}
