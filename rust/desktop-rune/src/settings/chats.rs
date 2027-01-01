//! Settings → Chats (`ChatSettings.tsx`): what new chats start with, the key that sends, and what each daemon does
//! with its chats.

use rune::{El, SpanFamily};
use serde_json::json;

use super::controls::{Choice, Select, Switch, error_line, group, hint, scope, setting};
use super::defaults::{APPROVALS, AgentDefaults, SendKey, change_chat_defaults, chat_defaults};
use super::kept::{self, Which};
use super::text_rows::text_row;
use crate::app::App;
use crate::composer::{self, HARNESSES, effort_label, harness_name, model_row_label, resolves_to};
use crate::ui::{Ui, glyph};
use crate::wire::DaemonSettings;

/// Stands for "no choice" in the selects.
const DEFAULT: &str = "";

pub fn view(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let mut out = vec![new_chats(app, ui, narrow), writing(app, ui, narrow)];
    out.extend(daemon(app, ui, narrow));
    out
}

pub fn agent_choices(ui: &Ui) -> Vec<Choice> {
    HARNESSES
        .iter()
        .map(|&(id, name, _)| {
            let mark = composer::agent_mark(ui, id, 14.0);
            Choice::new(id, name).icon(move || mark.clone())
        })
        .collect()
}

fn set_agent(app: &mut App, agent: &str, change: impl FnOnce(&mut AgentDefaults)) {
    change_chat_defaults(app, |d| change(d.agents.entry(agent.to_owned()).or_default()));
}

fn new_chats(app: &App, ui: &mut Ui, narrow: bool) -> El {
    let t = ui.t.clone();
    let now = chat_defaults(&app.prefs);
    let agent = now.first_harness("").to_owned();
    let agent_name = harness_name(&agent).to_owned();
    let own = now.agents.get(&agent).cloned().unwrap_or_default();
    // Any computer's list will do: the agents offer the same where they are signed in alike.
    let (offers, settled) = app.data.daemons().iter().find(|d| d.state.is_ready()).map_or((None, false), |d| composer::agent_offers(app, &d.id, &agent));
    let models = offers.as_ref().map_or(&[][..], |o| &o.models);
    let standard = models.iter().find(|m| m.default);
    let picked = own.model.as_deref().and_then(|id| models.iter().find(|m| m.id == id));
    let running = picked.or(standard);

    let pick = Select { key: "default-agent", label: "Agent", value: Some(&agent), placeholder: "", disabled: false, choices: agent_choices(ui) };
    let pick = pick.show(app, ui, |app, id, _| change_chat_defaults(app, |d| d.harness = Some(id.to_owned())));
    let mut rows = vec![setting(&t, narrow, "Agent", Some(hint("A project can have its own, under Projects.", t.muted)), pick)];

    let named = standard.map(|m| resolves_to(m).unwrap_or(&m.display_name));
    let mut choices = vec![Choice::new(DEFAULT, named.map_or("Default".into(), |n| format!("Default ({n})")))];
    choices.extend(own.model.as_ref().filter(|_| picked.is_none()).map(|id| Choice::new(id, id)));
    choices.extend(models.iter().filter(|m| m.id != "default").map(|m| Choice::new(&m.id, model_row_label(m))));
    let about = if settled && models.is_empty() {
        Some(format!("The models appear once {agent_name} has started in a chat."))
    } else if own.model.is_some() && !models.is_empty() && picked.is_none() {
        Some(format!("{agent_name} no longer offers this model, so its default is used."))
    } else {
        None
    };
    let disabled = models.is_empty() && own.model.is_none();
    let of = agent.clone();
    let model = Select { key: "default-model", label: "Model", value: Some(own.model.as_deref().unwrap_or(DEFAULT)), placeholder: "", disabled, choices };
    let model = model.show(app, ui, move |app, id, _| set_agent(app, &of, |a| a.model = Some(id.to_owned()).filter(|id| id != DEFAULT)));
    rows.push(setting(&t, narrow, "Model", about.map(|s| hint(s, t.muted)), model));

    let efforts = running.and_then(|m| m.efforts.as_deref()).unwrap_or_default();
    if !efforts.is_empty() {
        let standard = running.and_then(|m| m.default_effort.as_deref()).map_or("Default".into(), |e| format!("Default ({})", effort_label(e)));
        let choices = std::iter::once(Choice::new(DEFAULT, standard)).chain(efforts.iter().map(|e| Choice::new(e, effort_label(e)))).collect();
        let value = own.effort.as_deref().filter(|e| efforts.iter().any(|x| x == e)).unwrap_or(DEFAULT);
        let effort = Select { key: "default-effort", label: "Effort", value: Some(value), placeholder: "", disabled: false, choices };
        let effort = effort.show(app, ui, move |app, level, _| set_agent(app, &agent, |a| a.effort = Some(level.to_owned()).filter(|e| e != DEFAULT)));
        rows.push(setting(&t, narrow, "Effort", Some(hint("How hard the model thinks.", t.muted)), effort));
    }

    let about = if now.approval_mode == "bypass-permissions" {
        hint("Every new chat edits files and runs commands without asking first.", t.needs_you)
    } else {
        hint("What a new chat starts with. Where its agent doesn't offer it, the chat starts by asking for approval.", t.muted)
    };
    let choices = APPROVALS.iter().map(|&(id, name, icon)| {
        let ink = if id == "bypass-permissions" { t.needs_you } else { t.text };
        Choice::new(id, name).icon(move || glyph(icon, 14.0, ink))
    });
    let pick = Select { key: "default-permissions", label: "Permissions", value: Some(&now.approval_mode), placeholder: "", disabled: false, choices: choices.collect() };
    let pick = pick.show(app, ui, |app, id, _| change_chat_defaults(app, |d| d.approval_mode = id.to_owned()));
    rows.push(setting(&t, narrow, "Permissions", Some(about), pick));
    let plan = Switch { key: "default-plan", label: "Start new chats in plan mode", on: now.plan_mode, disabled: false, help: None }
        .show(&t, |app, on, _| change_chat_defaults(app, |d| d.plan_mode = on));
    let about = hint("The agent plans before it changes anything. Where its agent has no plan mode, the chat starts without it.", t.muted);
    rows.push(setting(&t, narrow, "Start in plan mode", Some(about), plan));
    group(&t, Some("New chats"), rows)
}

fn writing(app: &App, ui: &mut Ui, narrow: bool) -> El {
    let t = ui.t.clone();
    let now = SendKey::of(&app.prefs);
    let choices = SendKey::ALL.iter().map(|k| Choice::new(k.label(), k.label())).collect();
    let pick = Select { key: "send-key", label: "Send messages with", value: Some(now.label()), placeholder: "", disabled: false, choices };
    let pick = pick.show(app, ui, |app, id, _| {
        if let Some(key) = SendKey::ALL.into_iter().find(|k| k.label() == id) {
            key.save(app);
        }
    });
    group(&t, Some("Writing"), vec![setting(&t, narrow, "Send messages with", Some(hint(format!("{} starts a new line.", now.new_line()), t.muted)), pick)])
}

const HOUR: u32 = 60;
const DAY: u32 = 24 * HOUR;
const END_AFTER: [u32; 6] = [0, HOUR, 12 * HOUR, DAY, 3 * DAY, 7 * DAY];

fn wait_label(minutes: u32) -> String {
    let (n, unit) = match minutes {
        0 => return "Right away".into(),
        m if m % DAY == 0 => (m / DAY, "day"),
        m if m % HOUR == 0 => (m / HOUR, "hour"),
        m => (m, "minute"),
    };
    format!("After {n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// The settings a daemon keeps itself, as they hold for all its chats, whoever uses it.
fn daemon(app: &App, ui: &mut Ui, narrow: bool) -> Vec<El> {
    let t = ui.t.clone();
    let Some(id) = kept::daemon(app) else { return vec![] };
    let ready: Vec<_> = app.data.daemons().iter().filter(|d| d.state.is_ready()).collect();
    let several = ready.len() > 1;
    let mut out = vec![];
    if several {
        let choices = ready.iter().map(|d| Choice::new(&d.id, &d.label)).collect();
        let pick = Select { key: "settings-daemon", label: "Chats on", value: Some(&id), placeholder: "", disabled: false, choices };
        out.push(scope(&t, "Chats on", pick.show(app, ui, |app, id, _| kept::pick_daemon(app, id))));
    }
    let s = &app.settings.kept;
    match s.daemon_settings.as_ref().filter(|(of, _)| *of == id) {
        Some((_, now)) => {
            out.push(group(&t, (!several).then_some("Work in the background"), background(app, ui, narrow, now)));
            out.extend(s.daemon_error.as_deref().map(|e| error_line(&t, e)));
        }
        None => out.extend(s.daemon_error.as_deref().map(|e| hint(e, t.muted).px(16.0))),
    }
    out
}

fn background(app: &App, ui: &mut Ui, narrow: bool, now: &DaemonSettings) -> Vec<El> {
    let t = ui.t.clone();
    let mut waits = END_AFTER.to_vec();
    // One set over the API.
    if !waits.contains(&now.end_after_minutes) {
        waits.push(now.end_after_minutes);
        waits.sort_unstable();
    }
    let value = now.end_after_minutes.to_string();
    let choices = waits.iter().map(|m| Choice::new(m.to_string(), wait_label(*m))).collect();
    let end = Select { key: "end-after", label: "End chats marked done", value: Some(&value), placeholder: "", disabled: false, choices };
    let end = end.show(app, ui, |app, m, _| kept::change_daemon(app, json!({ "endAfterMinutes": m.parse::<u32>().unwrap_or(12 * HOUR) })));
    let about = "New chats work on ";
    let prefix = format!("{}/", now.branch_prefix);
    let mono = about.len()..about.len() + prefix.len();
    let about = hint(format!("{about}{prefix} and the chat's id."), t.muted).span_family(mono, SpanFamily::Mono);
    let value = now.max_bot_tasks.to_string();
    let choices = (1..=10).map(|n| Choice::new(n.to_string(), n.to_string())).collect();
    let tasks = Select { key: "bot-tasks", label: "Tasks a bot runs at once", value: Some(&value), placeholder: "", disabled: false, choices };
    let tasks = tasks.show(app, ui, |app, n, _| kept::change_daemon(app, json!({ "maxBotTasks": n.parse::<u32>().unwrap_or(3) })));
    vec![
        setting(&t, narrow, "End chats marked done", Some(hint("Ending stops the agent and removes the worktree. Until then you can undo it.", t.muted)), end),
        text_row(app, &t, narrow, Which::BranchPrefix, "Branch prefix", about, "orchestrator", 100, false),
        setting(&t, narrow, "Tasks a bot runs at once", None, tasks),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_a_done_chat_waits() {
        assert_eq!([0, 60, 720, 1440, 4320, 90].map(wait_label), ["Right away", "After 1 hour", "After 12 hours", "After 1 day", "After 3 days", "After 90 minutes"]);
    }
}
