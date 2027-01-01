//! "Open in": a chat's worktree in an installed editor, the file manager or a terminal (`main/open-in.ts`).

mod apps;
pub mod button;
mod icon;
mod launch;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{Pixels, Tx};

use self::apps::{DIR, Entry, Finder, Os, RealDisk, THIS_OS};
use self::launch::Spec;
use crate::api::Api;
use crate::app::App;
use crate::chat;
use crate::prefs::Prefs;
use crate::wire::{SessionView, is_remote};

const DEFAULT: &str = "orc.open-in";
const TERMINAL: &str = "orc.open-in-terminal";
/// How long a scan of the installed apps is reused.
const SCAN_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetKind {
    Editor,
    FileManager,
    Terminal,
}

/// An app a chat's folder can open in (`shared/open-in.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTarget {
    pub id: String,
    pub name: String,
    pub kind: TargetKind,
    /// An editor that runs inside a terminal.
    pub in_terminal: bool,
    /// A terminal that can run one.
    pub runs_editors: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenTargets {
    pub targets: Vec<OpenTarget>,
    pub preferred: Option<String>,
    pub terminal: Option<String>,
}

pub struct State {
    /// None until first looked for.
    entries: Option<Vec<Entry>>,
    scanned: Option<Instant>,
    scanning: bool,
    /// By app id; None when its icon could not be read.
    icons: HashMap<String, Option<Pixels>>,
    preferred: Option<String>,
    terminal: Option<String>,
    /// The chat whose folder is being opened.
    opening: Option<String>,
    choosing_terminal: bool,
}

impl State {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            entries: None,
            scanned: None,
            scanning: false,
            icons: HashMap::new(),
            preferred: prefs.get(DEFAULT),
            terminal: prefs.get(TERMINAL),
            opening: None,
            choosing_terminal: false,
        }
    }
}

fn find_apps() -> Vec<Entry> {
    let home = std::env::home_dir().unwrap_or_default().display().to_string();
    Finder { os: THIS_OS, env: &|name| std::env::var(name).ok(), home, disk: &RealDisk }.find()
}

/// Looks for the installed apps again, unless that was done just now.
pub fn scan(app: &mut App) {
    let state = &mut app.platform.open_in;
    if state.scanning || state.scanned.is_some_and(|at| at.elapsed() < SCAN_TTL) {
        return;
    }
    state.scanning = true;
    let known: Vec<String> = state.icons.keys().cloned().collect();
    app.spawn(
        move |_| {
            let entries = find_apps();
            let icon = |e: &Entry| Some((e.target.id.clone(), e.icon.as_deref().and_then(icon::read)));
            let icons: Vec<_> = entries.iter().filter(|e| !known.contains(&e.target.id)).filter_map(icon).collect();
            (entries, icons)
        },
        |app, (entries, icons), _| {
            let state = &mut app.platform.open_in;
            state.scanning = false;
            state.scanned = Some(Instant::now());
            state.entries = Some(entries);
            state.icons.extend(icons.into_iter().map(|(id, icon)| (id, icon.map(|(w, h, rgba)| Pixels::from_rgba(w, h, rgba)))));
        },
    );
}

/// The terminal that terminal editors run in: the chosen one while it can, else the first that can.
fn host<'a>(entries: &'a [Entry], chosen: Option<&str>) -> Option<&'a Entry> {
    let hosts = || entries.iter().filter(|e| e.target.runs_editors);
    hosts().find(|e| Some(e.target.id.as_str()) == chosen).or_else(|| hosts().next())
}

/// The installed apps and the choices made among them; empty until they were looked for.
pub fn open_targets(app: &App) -> OpenTargets {
    let state = &app.platform.open_in;
    let entries = state.entries.as_deref().unwrap_or_default();
    OpenTargets {
        targets: entries.iter().map(|e| e.target.clone()).collect(),
        preferred: state.preferred.clone().filter(|id| entries.iter().any(|e| e.target.id == *id)),
        terminal: host(entries, state.terminal.as_deref()).map(|e| e.target.id.clone()),
    }
}

/// The button's app: the remembered one while it is installed, else the first editor, else the file manager.
pub fn main_target(all: &OpenTargets) -> Option<&OpenTarget> {
    let kind = |k| all.targets.iter().find(|t| t.kind == k);
    all.targets.iter().find(|t| Some(&t.id) == all.preferred.as_ref()).or_else(|| kind(TargetKind::Editor)).or_else(|| kind(TargetKind::FileManager))
}

pub fn set_open_in_default(app: &mut App, target: &str) {
    app.platform.open_in.preferred = Some(target.to_owned());
    super::save_choice(app, DEFAULT, target);
}

/// The terminal Neovim and other terminal editors open in.
pub fn set_open_in_terminal(app: &mut App, terminal: &str) {
    app.platform.open_in.terminal = Some(terminal.to_owned());
    super::save_choice(app, TERMINAL, terminal);
}

/// How `dir` opens in a target; None is the file manager's own way.
fn plan(entries: &[Entry], target: &str, terminal: Option<&str>, dir: &str, os: Os, comspec: Option<String>) -> Result<Option<Spec>, String> {
    let entry = entries.iter().find(|e| e.target.id == target).ok_or("That app is not installed any more.")?;
    let fill = |args: &[String]| -> Vec<String> { args.iter().map(|a| a.replacen(DIR, dir, 1)).collect() };
    let name = &entry.target.name;
    let unsafe_for = |what: &str| Err(format!("Could not open {name}: this folder's name cannot be passed safely to {what}."));
    let (command, args) = if let Some(editor) = &entry.terminal_editor {
        let launch = host(entries, terminal).and_then(|h| h.launch.as_ref());
        let Some((command, run)) = launch.and_then(|l| Some((&l.command, l.run.as_ref()?))) else {
            return Err(format!("No terminal to run {name} in was found."));
        };
        // Windows Terminal reads `;` as the start of another tab's command.
        if os == Os::Windows && dir.contains(';') {
            return unsafe_for("the terminal");
        }
        let mut args = fill(run);
        args.extend([editor.clone(), dir.to_owned()]);
        (command, args)
    } else if let Some(launch) = &entry.launch {
        (&launch.command, fill(&launch.args))
    } else {
        return Ok(None);
    };
    let passed = args.iter().any(|a| a.contains(dir));
    let spec = launch::spec(command, args, os, comspec);
    // cmd.exe expands %VAR% even inside quotes.
    if spec.via_cmd && passed && dir.contains(['%', '"']) {
        return unsafe_for("its launcher");
    }
    Ok(Some(spec))
}

/// Why a chat's worktree cannot be opened; None when it can.
fn unavailable(session: &SessionView) -> Option<&'static str> {
    match session.workspace.as_ref().map(|w| w.state.as_str()) {
        Some("removed") => Some("The worktree was removed"),
        Some("preparing") => Some("The worktree is being prepared"),
        _ if session.folder().is_none_or(str::is_empty) => Some("This chat has no worktree yet"),
        _ => None,
    }
}

/// The chat's folder as its daemon says it is now.
fn worktree(api: &Api, chat: &str) -> Result<PathBuf, String> {
    let session = api.session(chat, "GET", "", None).map_err(|e| e.message)?["session"].take();
    let session: SessionView = serde_json::from_value(session).map_err(|_| "The chat could not be found.")?;
    let removed = session.workspace.as_ref().is_some_and(|w| w.state == "removed");
    let dir = session.folder().filter(|d| !d.is_empty() && !removed).ok_or("This chat has no worktree any more.")?;
    let dir = PathBuf::from(dir);
    if dir.is_absolute() && dir.is_dir() { Ok(dir) } else { Err("The worktree folder is gone.".into()) }
}

/// Opens a chat's worktree in an app, and remembers the app.
fn open(app: &mut App, chat: &str, target: &str, _: &mut Tx) {
    if is_remote(chat) || app.platform.open_in.opening.is_some() {
        return;
    }
    app.platform.open_in.opening = Some(chat.to_owned());
    chat::show_error(app, chat, None);
    let (id, shown_in, own) = (chat.to_owned(), chat.to_owned(), target.to_owned());
    let (target, terminal) = (target.to_owned(), app.platform.open_in.terminal.clone());
    app.spawn(
        move |api| {
            let dir = worktree(api, &id)?;
            // Looked for anew: the last scan may predate an install or an uninstall.
            let entries = find_apps();
            let text = dir.to_str().ok_or("The worktree folder is gone.")?;
            let spec = plan(&entries, &target, terminal.as_deref(), text, THIS_OS, std::env::var("ComSpec").ok())?;
            let name = entries.iter().find(|e| e.target.id == target).map_or("", |e| e.target.name.as_str());
            begin(spec.as_ref(), &dir).map_err(|e| format!("Could not open {name}: {e}."))
        },
        move |app, res: Result<(), String>, _| {
            app.platform.open_in.opening = None;
            match res {
                Ok(()) => set_open_in_default(app, &own),
                Err(message) => chat::show_error(app, &shown_in, Some(&message)),
            }
        },
    );
}

fn begin(spec: Option<&Spec>, dir: &std::path::Path) -> Result<(), String> {
    // A scripted run opens nothing on the user's desktop.
    if rune::is_headless() {
        return Err("this run has no desktop".into());
    }
    spec.map_or_else(|| launch::open_folder(dir), |s| launch::start(s, dir))
}

#[cfg(test)]
mod tests;
