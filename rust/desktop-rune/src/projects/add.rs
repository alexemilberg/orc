//! Adding a project, one decision at a time (`AddProjectDialog.tsx`): where the repository comes from, then that
//! source's step.
//!
//! - Clone a repository: on the daemon's machine, with git's progress; the checkout is registered once it is complete,
//!   or removed.
//! - Open a folder: this computer's folder picker, or with a server, a browser over the server's folders. One that is
//!   not a Git repository yet, or has no commit, can be made one.
//! - Create a project: a new folder with a new repository in it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{FileDialogOptions, TextEdit, Tx};

use super::calls::{ClonePreparation, CloneProgress, DirListing, is_folder_name, join_path, repository_name};
use crate::api::ApiError;
use crate::app::{App, Notice};
use crate::wire::{DaemonInfo, DaemonState, LOCAL_DAEMON, daemon_of};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Step {
    #[default]
    Source,
    Clone,
    /// Naming a new project's folder.
    Create,
    /// Offering to make the opened folder (`Add::plain`) a repository.
    Initialize,
    /// Browsing a server's folders, for the project itself or for where a clone or a new project goes.
    Folder(Purpose),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    Add,
    Destination,
    Location,
}

/// An opened folder that is no project yet, for want of a repository or its first commit.
pub struct Plain {
    pub path: String,
    /// It is a repository, without a commit.
    pub unborn: bool,
    /// The repository it is a part of.
    pub inside: Option<String>,
}

#[derive(Default)]
pub struct Browser {
    pub listing: Option<DirListing>,
    pub loading: bool,
    pub error: Option<String>,
    asked: u64,
}

/// The open dialog.
#[derive(Default)]
pub struct Add {
    opened: u64,
    chosen: Option<String>,
    /// The daemon offered first when it is up: the current project's.
    preferred: Option<String>,
    pub step: Step,
    pub url: TextEdit,
    pub name: TextEdit,
    /// Where a clone or a new project goes; empty for the default.
    pub destination: TextEdit,
    pub plain: Option<Plain>,
    pub progress: Option<CloneProgress>,
    pub busy: bool,
    pub error: Option<String>,
    pub browser: Browser,
    /// The running clone; setting it stops the clone.
    clone: Option<Arc<AtomicBool>>,
}

impl Add {
    /// The daemon the project goes on: its chats run there.
    pub fn daemon<'a>(&self, app: &'a App) -> Option<&'a DaemonInfo> {
        let ready = || app.data.daemons().iter().filter(|d| d.state.is_ready());
        let find = |id: &Option<String>| ready().find(|d| Some(&d.id) == id.as_ref());
        find(&self.chosen).or_else(|| find(&self.preferred)).or_else(|| ready().next())
    }

    pub fn daemon_id(&self, app: &App) -> String {
        self.daemon(app).map_or(LOCAL_DAEMON, |d| &d.id).to_owned()
    }

    /// Where clones and new projects go unless told otherwise.
    pub fn default_parent(&self, app: &App) -> Option<String> {
        match &self.daemon(app)?.state {
            DaemonState::Ready(r) => Some(join_path(&r.home, "repos")),
            _ => None,
        }
    }

    /// The folder `name` gets where clones and new projects go.
    pub fn target(&self, app: &App, name: &str) -> Option<String> {
        let typed = self.destination.text.trim();
        let parent = if typed.is_empty() { self.default_parent(app)? } else { typed.to_owned() };
        Some(join_path(&parent, name))
    }

    fn stop_clone(&mut self) {
        if let Some(cancelled) = self.clone.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}

/// Opens the add-project dialog: pick a folder, browse a server's, or clone.
pub fn open_add(app: &mut App, _tx: &mut Tx) {
    let preferred = app.page_project().map(|p| daemon_of(p).to_owned());
    app.close_menu();
    app.projects.opened += 1;
    app.projects.add = Some(Add { opened: app.projects.opened, preferred, ..Add::default() });
}

/// Closes the dialog, which stops a running clone.
pub fn close(app: &mut App) {
    if let Some(mut add) = app.projects.add.take() {
        add.stop_clone();
    }
    app.close_menu();
}

/// The dialog, if it is still the one opened as `opened`.
fn still(app: &mut App, opened: u64) -> Option<&mut Add> {
    app.projects.add.as_mut().filter(|a| a.opened == opened)
}

pub fn go(app: &mut App, step: Step, tx: &mut Tx) {
    let Some(add) = &mut app.projects.add else { return };
    (add.step, add.error) = (step, None);
    match step {
        Step::Clone => tx.focus_when_shown_in("clone-url", "input", false),
        Step::Create => tx.focus_when_shown_in("project-name", "input", false),
        _ => {}
    }
}

pub fn choose_daemon(app: &mut App, id: &str) {
    if let Some(add) = &mut app.projects.add {
        (add.chosen, add.destination, add.error) = (Some(id.to_owned()), TextEdit::new(""), None);
    }
}

fn is_remote(app: &App) -> bool {
    app.projects.add.as_ref().is_some_and(|a| a.daemon_id(app) != LOCAL_DAEMON)
}

/// This computer's folder picker; a server's folders are on its own disk.
fn pick_folder(app: &App, tx: &mut Tx, picked: impl FnOnce(&mut App, String, &mut Tx) + 'static) {
    let Some(opened) = app.projects.add.as_ref().map(|a| a.opened) else { return };
    let options = FileDialogOptions { title: "Add project".into(), ..Default::default() };
    tx.open_folder(options, move |app: &mut App, answer, tx| {
        let Some(add) = still(app, opened) else { return };
        match answer {
            Ok(Some(path)) => picked(app, path.to_string_lossy().into_owned(), tx),
            Ok(None) => {}
            Err(e) => add.error = Some(e.to_string()),
        }
    });
}

pub fn open_folder(app: &mut App, tx: &mut Tx) {
    if is_remote(app) {
        go(app, Step::Folder(Purpose::Add), tx);
        browse(app, None);
    } else {
        pick_folder(app, tx, |app, path, _| add_folder(app, path));
    }
}

pub fn choose_destination(app: &mut App, tx: &mut Tx) {
    if !is_remote(app) {
        pick_folder(app, tx, |app, path, _| set_destination(app, path));
        return;
    }
    let Some(add) = &app.projects.add else { return };
    let purpose = if add.step == Step::Create { Purpose::Location } else { Purpose::Destination };
    go(app, Step::Folder(purpose), tx);
    let Some(add) = &app.projects.add else { return };
    let typed = add.destination.text.trim();
    let start = if typed.is_empty() { add.default_parent(app) } else { Some(typed.to_owned()) };
    browse(app, start);
}

fn set_destination(app: &mut App, path: String) {
    if let Some(add) = &mut app.projects.add {
        add.destination = TextEdit::new(path);
    }
}

/// "Add this folder" or "Use this folder".
pub fn use_folder(app: &mut App, tx: &mut Tx) {
    let Some(add) = &app.projects.add else { return };
    let Some(path) = add.browser.listing.as_ref().map(|l| l.path.clone()) else { return };
    let back = match add.step {
        Step::Folder(Purpose::Destination) => Step::Clone,
        Step::Folder(Purpose::Location) => Step::Create,
        _ => return add_folder(app, path),
    };
    set_destination(app, path);
    go(app, back, tx);
}

/// Lists a folder on the daemon's machine; its home folder without `path`.
pub fn browse(app: &mut App, path: Option<String>) {
    let Some(add) = &app.projects.add else { return };
    let daemon = add.daemon_id(app);
    let Some(add) = &mut app.projects.add else { return };
    let first = path.is_none() || add.browser.listing.is_none();
    let b = &mut add.browser;
    (b.loading, b.error, b.asked) = (true, None, b.asked + 1);
    let (opened, asked) = (add.opened, b.asked);
    app.spawn(
        move |api| {
            let res = api.list_dirs(&daemon, path.as_deref());
            match res {
                // A destination that does not exist yet starts from the home folder instead.
                Err(e) if first && path.is_some() && e.code == "FS_NOT_FOUND" => api.list_dirs(&daemon, None),
                res => res,
            }
        },
        move |app, res, _| {
            let Some(b) = still(app, opened).map(|a| &mut a.browser).filter(|b| b.asked == asked) else { return };
            b.loading = false;
            match res {
                Ok(listing) => b.listing = Some(listing),
                Err(e) => b.error = Some(e.message),
            }
        },
    );
}

pub fn add_folder(app: &mut App, path: String) {
    let Some(add) = &app.projects.add else { return };
    let (daemon, opened) = (add.daemon_id(app), add.opened);
    set_busy(app);
    register(app, daemon, path.clone(), None, move |app, res| {
        let plain = match &res {
            Err(e) if e.code == "NOT_A_GIT_REPO" || e.code == "PROJECT_UNBORN" => {
                Plain { path, unborn: e.code == "PROJECT_UNBORN", inside: e.details["insideRepository"].as_str().map(str::to_owned) }
            }
            _ => return finish(app, opened, res),
        };
        if let Some(add) = still(app, opened) {
            (add.busy, add.step, add.plain) = (false, Step::Initialize, Some(plain));
        }
    });
}

/// "Create repository": the opened folder becomes one, then a project.
pub fn initialize(app: &mut App) {
    let Some(add) = &app.projects.add else { return };
    if let Some(path) = add.plain.as_ref().map(|p| p.path.clone()) {
        make(app, path, false);
    }
}

/// "Create project": a new folder with a repository.
pub fn create(app: &mut App) {
    let Some(add) = &app.projects.add else { return };
    let name = add.name.text.trim();
    if name.is_empty() {
        return;
    }
    let target = if is_folder_name(name) { add.target(app, name).ok_or("The daemon is not running.") } else { Err("Enter a name without / \\ : * ? \" < > | or a dot at the end.") };
    match target {
        Ok(path) => make(app, path, true),
        Err(e) => {
            if let Some(add) = &mut app.projects.add {
                add.error = Some(e.into());
            }
        }
    }
}

fn make(app: &mut App, path: String, create: bool) {
    let Some(add) = &app.projects.add else { return };
    if add.busy {
        return;
    }
    let (daemon, opened) = (add.daemon_id(app), add.opened);
    set_busy(app);
    let on = daemon.clone();
    app.spawn(
        move |api| api.initialize_repository(&on, &path, create),
        move |app, res, _| match res {
            Ok(path) => register(app, daemon, path, None, move |app, res| finish(app, opened, res)),
            Err(e) => finish(app, opened, Err(e)),
        },
    );
}

fn set_busy(app: &mut App) {
    if let Some(add) = &mut app.projects.add {
        (add.busy, add.error, add.progress) = (true, None, None);
    }
}

fn finish(app: &mut App, opened: u64, res: Result<(), ApiError>) {
    let Some(add) = still(app, opened) else { return };
    match res {
        Ok(()) => app.projects.add = None,
        Err(e) => (add.busy, add.error) = (false, Some(e.message)),
    }
}

pub fn clone(app: &mut App) {
    let Some(add) = &app.projects.add else { return };
    if add.busy || add.url.text.trim().is_empty() {
        return;
    }
    let (daemon, opened, url) = (add.daemon_id(app), add.opened, add.url.text.trim().to_owned());
    let parent = Some(add.destination.text.trim().to_owned()).filter(|p| !p.is_empty());
    if repository_name(&url).is_none() {
        if let Some(add) = &mut app.projects.add {
            add.error = Some("Enter a repository URL, such as git@host:owner/repo.git or https://host/owner/repo.".into());
        }
        return;
    }
    set_busy(app);
    let cancelled = Arc::new(AtomicBool::new(false));
    if let Some(add) = &mut app.projects.add {
        add.clone = Some(cancelled.clone());
    }
    let (handle, stop, on) = (app.handle.clone(), cancelled.clone(), daemon.clone());
    app.spawn(
        move |api| {
            api.clone_repository(&on, &url, parent.as_deref(), &stop, |p| {
                let stop = stop.clone();
                handle.update(move |app, _| {
                    if !stop.load(Ordering::Relaxed)
                        && let Some(add) = still(app, opened)
                    {
                        add.progress = Some(p);
                    }
                });
            })
        },
        move |app, res, _| cloned(app, opened, daemon, &cancelled, res),
    );
}

fn cloned(app: &mut App, opened: u64, daemon: String, cancelled: &AtomicBool, res: Result<ClonePreparation, ApiError>) {
    if cancelled.load(Ordering::Relaxed) {
        // It finished before the daemon heard: the checkout goes again.
        if let Ok(done) = res {
            app.spawn(move |api| api.cleanup_clone(&daemon, &done).ok(), |_, _, _| {});
        }
        return;
    }
    if let Some(add) = still(app, opened) {
        add.clone = None;
    }
    match res {
        Err(e) => finish(app, opened, Err(e)),
        Ok(done) => {
            let on = daemon.clone();
            register(app, daemon, done.path.clone(), Some(done.preparation_id.clone()), move |app, res| match res {
                Ok(()) => finish(app, opened, Ok(())),
                // Not a project after all: the checkout goes again.
                Err(e) => app.spawn(move |api| api.cleanup_clone(&on, &done).ok(), move |app, _, _| finish(app, opened, Err(e))),
            });
        }
    }
}

pub fn cancel_clone(app: &mut App) {
    if let Some(add) = &mut app.projects.add {
        add.stop_clone();
        (add.busy, add.progress) = (false, None);
    }
}

/// Registers a folder on `daemon`'s machine as a project and opens it. `done` hears why it could not (App.tsx).
fn register(app: &mut App, daemon: String, path: String, preparation: Option<String>, done: impl FnOnce(&mut App, Result<(), ApiError>) + Send + 'static) {
    app.projects.adding = true;
    app.notice = None;
    let on = daemon.clone();
    app.spawn(
        move |api| api.add_project(&on, &path, preparation.as_deref()),
        move |app, res, tx| {
            app.projects.adding = false;
            let error = match res {
                Ok(project) => {
                    if app.data.project(&project.id).is_some() {
                        app.open_project(&project.id, tx);
                    } else {
                        app.projects.open_when_listed = Some(project.id);
                        app.refresh_projects(&daemon);
                    }
                    return done(app, Ok(()));
                }
                Err(e) => e,
            };
            if error.code == "PATH_ALREADY_REGISTERED"
                && let Some(existing) = error.details["existingProjectId"].as_str()
            {
                app.open_project(existing, tx);
                app.notice = Some(Notice { error: false, message: "This folder is already a project.".into(), fix: None, subject: None });
                return done(app, Ok(()));
            }
            let message = match error.fix() {
                Some(fix) => format!("{} {fix}", error.message),
                None => error.message,
            };
            done(app, Err(ApiError { message, ..error }));
        },
    );
}
