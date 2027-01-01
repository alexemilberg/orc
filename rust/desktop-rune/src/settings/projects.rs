//! Settings → Projects (`ProjectSettings.tsx`): where one project's chats start from, and what their worktrees need.

use rune::El;
use serde_json::json;

use super::chats::agent_choices;
use super::controls::{Choice, Select, error_line, group, hint, scope, setting};
use super::defaults::chat_defaults;
use super::kept::{self, Which};
use super::text_rows::{text_row, wide_text_row};
use crate::app::App;
use crate::composer::harness_name;
use crate::ui::Ui;

pub fn view(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let say = |s: &str| hint(s, t.muted).px(16.0);
    let Some(id) = kept::project(app) else {
        return if app.data.settled() { vec![say("Add a project first, from the sidebar.")] } else { vec![] };
    };
    let named = |p: &crate::wire::ProjectSummary| app.data.daemon_label(&p.id).map_or_else(|| p.name.clone(), |on| format!("{} · {on}", p.name));
    let choices = app.data.projects.iter().map(|p| Choice::new(&p.id, named(p))).collect();
    let pick = Select { key: "settings-project", label: "Project", value: Some(&id), placeholder: "", disabled: false, choices };
    let pick = pick.show(app, ui, |app, id, _| kept::pick_project(app, id));
    let mut out = vec![scope(&t, "Project", pick)];

    let s = &app.settings.kept;
    let error = s.project_error.as_deref().map(|e| error_line(&t, e));
    let Some(p) = s.project_shown.as_ref().filter(|p| p.id == id) else {
        out.extend(error.map(|e| e.mt(0.0)));
        return out;
    };
    let Some(settings) = &p.settings else {
        out.push(say("orc on this project's server is too old for project settings. Update it to change them."));
        return out;
    };
    let standard = chat_defaults(&app.prefs);
    let standard = Choice::new("", format!("Default ({})", harness_name(standard.first_harness(""))));
    let choices = std::iter::once(standard).chain(agent_choices(ui)).collect();
    let agent = Select { key: "project-agent", label: "Agent", value: Some(&settings.agent), placeholder: "", disabled: false, choices };
    let agent = agent.show(app, ui, |app, agent, _| kept::change_project(app, json!({ "agent": agent })));
    let about = if p.folder_missing { "The project's folder is missing." } else { "Leave it empty for the repository's default." };
    let standard = if p.default_branch == "auto" { "Default branch" } else { &p.default_branch };
    let branch = text_row(app, &t, narrow, Which::BaseBranch, "Start from branch", hint(about, t.muted), standard, 200, p.folder_missing);
    out.push(group(&t, Some("New chats"), vec![setting(&t, narrow, "Agent", None, agent), branch]));
    out.extend(error);
    let setup = "Runs in each new worktree before the agent starts. If it fails, the chat says so and starts anyway.";
    let copy = "One per line, copied from the project's folder. A worktree only has what git tracks, so list what it needs besides.";
    out.push(group(
        &t,
        Some("New worktrees"),
        vec![
            wide_text_row(app, &t, Which::SetupCommand, "Setup command", setup, "e.g. npm ci", 1),
            wide_text_row(app, &t, Which::CopyFiles, "Ignored files to copy", copy, "e.g. .env", 3),
        ],
    ));
    out
}
