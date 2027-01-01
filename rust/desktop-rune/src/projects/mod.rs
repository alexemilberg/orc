//! Home, a project's page, and adding a project.

mod add;
mod add_view;
mod calls;
pub mod fields;
mod home;
mod page;

use std::collections::HashMap;

use crate::app::{Feature, Page};
use crate::prefs::Prefs;
use crate::wire::Project;

pub use add::open_add;
pub use home::home;
pub use page::page;

#[derive(Default)]
pub struct State {
    /// Each daemon's data folder, or why it could not be read.
    details: HashMap<String, Result<String, String>>,

    /// The project page on screen, with what its daemon says about it.
    shown: String,
    project: Option<Project>,
    load_error: Option<String>,
    archived_open: bool,
    done_open: bool,
    removing: Option<page::Removing>,

    add: Option<add::Add>,
    /// Counts the add dialog's openings, so a late answer never reaches another one.
    opened: u64,
    /// A project is being registered.
    adding: bool,
    /// The project just added: its page opens once the daemon's list has it.
    open_when_listed: Option<String>,
}

impl State {
    pub fn new(_prefs: &Prefs) -> Self {
        Self::default()
    }
}

pub const FEATURE: Feature = Feature {
    daemon_ready: |app, daemon, _| {
        home::load_details(app, daemon);
        page::load(app);
    },
    event: |app, event, _| {
        if event.kind != "project_removed" && matches!(&app.page, Page::Project { id, .. } if *id == event.project_id) {
            page::load(app);
        }
    },
    lists: |app, tx| {
        if let Some(id) = app.projects.open_when_listed.take_if(|id| app.data.project(id).is_some()) {
            app.open_project(&id, tx);
        }
    },
    navigated: |app, _| {
        app.projects.open_when_listed = None;
        page::shown(app);
    },
    overlays: |app, _, ui| {
        if ui.is_main() {
            page::remove_dialog(app, ui);
            add_view::dialog(app, ui);
        }
    },
    ..Feature::NONE
};
