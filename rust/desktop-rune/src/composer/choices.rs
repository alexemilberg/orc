//! What a chat can run with, and what a pick changes (`lib/composer-settings.ts`, `lib/chat-defaults.ts`).

use serde_json::{Map, Value, json};

use super::Choice;
use crate::settings::ChatDefaults;
use crate::wire::{ChatModel, PermissionModeChoice, TurnSettings, Usage};

/// Every agent a chat can run with, and whether it can go without its coding tools, as plain chats and bots do.
pub const HARNESSES: [(&str, &str, bool); 5] =
    [("claude-code", "Claude Code", true), ("codex", "Codex", true), ("opencode", "OpenCode", false), ("cursor", "Cursor", false), ("grok", "Grok", false)];

pub const DEFAULT_HARNESS: &str = "claude-code";

/// Chats from before agents were recorded are Claude Code's.
pub fn harness_id(harness: &str) -> &str {
    if harness.is_empty() { DEFAULT_HARNESS } else { harness }
}

pub fn harness_name(harness: &str) -> &str {
    let id = harness_id(harness);
    HARNESSES.iter().find(|h| h.0 == id).map_or(id, |h| h.1)
}

/// Who answers in a plain chat: "Claude" there, not the coding agent's name.
pub fn plain_chat_name(harness: &str) -> &str {
    match harness_name(harness) {
        "Claude Code" => "Claude",
        name => name,
    }
}

// ── Permissions ──

/// The choices to show before the agent has reported its own.
pub fn fallback_modes() -> Vec<PermissionModeChoice> {
    let mode = |approval: &str, plan_mode, name: &str, description: &str| PermissionModeChoice {
        approval_mode: approval.into(),
        plan_mode,
        name: name.into(),
        description: Some(description.into()),
    };
    vec![
        mode("default", false, "Manual", "Asks before edits and commands"),
        mode("accept-edits", false, "Accept Edits", "File edits apply without asking"),
        mode("default", true, "Plan Mode", "Plans without making changes"),
        mode("bypass-permissions", false, "Bypass Permissions", "Never asks before acting"),
    ]
}

/// The agent's own name for a mode, except its default ("Manual" in Claude Code), which says what it does.
pub fn permission_label(c: &PermissionModeChoice) -> String {
    match c.name.trim() {
        _ if !c.plan_mode && c.approval_mode == "default" => "Ask for approval".into(),
        "" => c.approval_mode.clone(),
        name => name.into(),
    }
}

/// The picker's rows. Plan mode is not one: it is a switch of its own.
pub fn approval_choices(all: &[PermissionModeChoice]) -> impl Iterator<Item = &PermissionModeChoice> {
    all.iter().filter(|c| !c.plan_mode)
}

pub fn offers_plan(all: &[PermissionModeChoice]) -> bool {
    all.iter().any(|c| c.plan_mode)
}

pub fn selected_approval(s: &TurnSettings) -> &str {
    s.approval_mode.as_deref().unwrap_or("default")
}

// ── Models ──

fn chosen<'a>(models: &'a [ChatModel], selected: Option<&str>) -> Option<&'a ChatModel> {
    models.iter().find(|m| selected.map_or(m.default, |id| m.id == id))
}

/// The model a default row stands for, from its description ("Opus 5.5 · Best for everyday, complex tasks"), if it says.
pub fn resolves_to(m: &ChatModel) -> Option<&str> {
    if m.id != "default" {
        return None;
    }
    m.description.as_deref()?.split(" · ").next().map(str::trim).filter(|s| !s.is_empty())
}

pub fn model_row_label(m: &ChatModel) -> &str {
    if m.id == "default" { "Default" } else { &m.display_name }
}

/// The picker's label: the model chosen, the default by the model it stands for.
pub fn model_label<'a>(models: &'a [ChatModel], selected: Option<&'a str>) -> &'a str {
    match chosen(models, selected) {
        Some(m) => resolves_to(m).unwrap_or(&m.display_name),
        None => selected.unwrap_or("Default model"),
    }
}

pub fn selected_model<'a>(models: &'a [ChatModel], s: &'a TurnSettings) -> Option<&'a str> {
    s.model.as_deref().or_else(|| models.iter().find(|m| m.default).map(|m| m.id.as_str()))
}

pub fn effort_label(level: &str) -> String {
    if level == "xhigh" {
        return "Extra high".into();
    }
    let mut c = level.chars();
    c.next().map(|first| first.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[derive(Debug, PartialEq)]
pub struct Efforts {
    /// From the least effort to the most.
    pub levels: Vec<String>,
    /// The level it runs with; None for a default the agent does not name.
    pub current: Option<usize>,
    /// `current` is only the default, not a level picked over it.
    pub is_default: bool,
}

/// None when the model has no levels, or they are not known.
pub fn efforts(models: &[ChatModel], s: &TurnSettings) -> Option<Efforts> {
    let model = chosen(models, s.model.as_deref())?;
    let levels = model.efforts.clone().filter(|l| !l.is_empty())?;
    let at = |level: &Option<String>| level.as_ref().and_then(|l| levels.iter().position(|x| x == l));
    let default = at(&model.default_effort);
    let current = at(&s.reasoning_effort).or(default);
    Some(Efforts { is_default: current == default, current, levels })
}

/// Whether fast mode is on; None when the model has none, or it is not known.
pub fn fast(models: &[ChatModel], s: &TurnSettings) -> Option<bool> {
    chosen(models, s.model.as_deref())?.fast.filter(|has| *has).map(|_| s.fast_mode == Some(true))
}

// ── Picks ──

/// One change made in a picker.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Harness(String),
    /// `keeps_effort`: the model has the effort level picked before.
    Model { id: String, keeps_effort: bool },
    /// `default` goes back to the model's own.
    Effort(String),
    Fast(bool),
    Approval(String),
    Plan(bool),
}

impl Pick {
    pub fn model(m: &ChatModel, now: &TurnSettings) -> Self {
        let keeps_effort = match (&now.reasoning_effort, &m.efforts) {
            (Some(level), Some(efforts)) => efforts.contains(level),
            _ => true,
        };
        Self::Model { id: m.id.clone(), keeps_effort }
    }

    /// What it changes, as the daemon takes it for a running chat.
    pub fn change(&self, now: &TurnSettings) -> TurnSettings {
        let none = TurnSettings::default();
        match self {
            Self::Harness(_) => none,
            Self::Model { id, .. } => TurnSettings { model: Some(id.clone()), ..none },
            Self::Effort(level) => TurnSettings { reasoning_effort: Some(level.clone()), ..none },
            Self::Fast(on) => TurnSettings { fast_mode: Some(*on), ..none },
            // Picking a mode leaves plan mode; switching plan mode keeps the mode.
            Self::Approval(mode) => TurnSettings { approval_mode: Some(mode.clone()), plan_mode: Some(false), ..none },
            Self::Plan(on) => TurnSettings { approval_mode: Some(selected_approval(now).into()), plan_mode: Some(*on), ..none },
        }
    }

    pub fn apply(&self, now: &TurnSettings) -> TurnSettings {
        if matches!(self, Self::Harness(_)) {
            // Another agent has its own models and modes.
            return TurnSettings::default();
        }
        let c = self.change(now);
        let drop_effort = matches!(self, Self::Model { keeps_effort: false, .. });
        TurnSettings {
            model: c.model.or_else(|| now.model.clone()),
            reasoning_effort: c.reasoning_effort.or_else(|| now.reasoning_effort.clone().filter(|_| !drop_effort)),
            fast_mode: c.fast_mode.or(now.fast_mode),
            approval_mode: c.approval_mode.or_else(|| now.approval_mode.clone()),
            plan_mode: c.plan_mode.or(now.plan_mode),
        }
    }

    pub fn choose(&self, now: &Choice) -> Choice {
        let harness = if let Self::Harness(h) = self { h.clone() } else { now.harness.clone() };
        Choice::from_settings(&harness, &self.apply(&now.settings()))
    }
}

impl Choice {
    pub fn from_settings(harness: &str, s: &TurnSettings) -> Self {
        Self {
            harness: harness.to_owned(),
            model: s.model.clone(),
            effort: s.reasoning_effort.clone().filter(|e| e != "default"),
            permission: s.approval_mode.clone(),
            plan: s.plan_mode == Some(true),
        }
    }

    pub fn settings(&self) -> TurnSettings {
        TurnSettings {
            model: self.model.clone(),
            reasoning_effort: self.effort.clone(),
            fast_mode: None,
            approval_mode: self.permission.clone(),
            plan_mode: self.plan.then_some(true),
        }
    }

    /// The fields of the request that starts a chat.
    pub fn start_fields(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for (name, value) in [("model", &self.model), ("effort", &self.effort), ("permissionMode", &self.permission)] {
            if let Some(v) = value.as_ref().filter(|v| !v.is_empty()) {
                out.insert(name.into(), json!(v));
            }
        }
        if self.plan {
            out.insert("planMode".into(), json!(true));
        }
        out
    }
}

// ── The mode a new chat starts in ──

/// How long a new chat waits for what its agent offers before starting without the default.
pub const MODES_WAIT_MS: u64 = 2500;

/// Settings → Chats sets what new chats start with; here it is fitted to a chat.
pub trait StartingMode {
    /// Whether a chat with the agent starts as it would without any defaults set.
    fn is_built_in(&self, harness: &str) -> bool;
    /// The agent's default model and effort under what was picked. Nothing until its models are known, and nothing it
    /// no longer offers: a chat must not fail to start over a model that was taken away.
    fn with_agent(&self, harness: &str, picked: &TurnSettings, models: &[ChatModel]) -> TurnSettings;
    /// The defaults under what was picked, not yet fitted to an agent.
    fn under(&self, picked: &TurnSettings) -> TurnSettings;
    /// The settings a new chat starts with: the defaults under what was picked, less what the agent does not offer.
    /// Until the agent's own modes are known the picks go as made.
    fn fitted(&self, picked: &TurnSettings, offered: &[PermissionModeChoice]) -> TurnSettings;
}

impl StartingMode for ChatDefaults {
    fn is_built_in(&self, harness: &str) -> bool {
        self.approval_mode == "default" && !self.plan_mode && !self.agents.contains_key(harness)
    }

    fn with_agent(&self, harness: &str, picked: &TurnSettings, models: &[ChatModel]) -> TurnSettings {
        let Some(own) = self.agents.get(harness) else { return picked.clone() };
        let mut out = picked.clone();
        if out.model.is_none() {
            out.model = own.model.clone().filter(|id| models.iter().any(|m| m.id == *id));
        }
        if out.reasoning_effort.is_none() {
            let offered = chosen(models, out.model.as_deref()).and_then(|m| m.efforts.as_ref());
            out.reasoning_effort = own.effort.clone().filter(|e| offered.is_some_and(|all| all.contains(e)));
        }
        out
    }

    fn under(&self, picked: &TurnSettings) -> TurnSettings {
        let mode = (self.approval_mode != "default").then(|| self.approval_mode.clone());
        TurnSettings {
            approval_mode: picked.approval_mode.clone().or(mode),
            plan_mode: picked.plan_mode.or(self.plan_mode.then_some(true)),
            ..picked.clone()
        }
    }

    fn fitted(&self, picked: &TurnSettings, offered: &[PermissionModeChoice]) -> TurnSettings {
        if offered.is_empty() {
            return picked.clone();
        }
        let mut out = self.under(picked);
        // The agent's default is always there to fall back on.
        out.approval_mode = out.approval_mode.filter(|m| m == "default" || approval_choices(offered).any(|c| c.approval_mode == *m));
        if out.plan_mode == Some(true) && !offers_plan(offered) {
            out.plan_mode = None;
        }
        out
    }
}

// ── The context window ──

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Severity {
    Normal,
    Warn,
    Critical,
}

/// How full the context is, 0 to 1; None when there is nothing to show yet.
pub fn context_reading(usage: Option<&Usage>) -> Option<(f32, Severity)> {
    let u = usage.filter(|u| u.context_window > 0)?;
    let fraction = (u.context_used as f64 / u.context_window as f64).min(1.0);
    let severity = if fraction >= 0.9 {
        Severity::Critical
    } else if fraction >= 0.7 {
        Severity::Warn
    } else {
        Severity::Normal
    };
    Some((fraction as f32, severity))
}

/// A token count for a glance: 950, 12k, 1.2M.
pub fn format_tokens(n: u64) -> String {
    let short = |v: f64, unit: &str| {
        let v = if v < 10.0 { (v * 10.0).round() / 10.0 } else { v.round() };
        format!("{v}{unit}")
    };
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => short(n as f64 / 1e3, "k"),
        _ => short(n as f64 / 1e6, "M"),
    }
}

/// `1,234,567`.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, name: &str, default: bool, efforts: &[&str], default_effort: Option<&str>) -> ChatModel {
        ChatModel {
            id: id.into(),
            display_name: name.into(),
            default,
            efforts: Some(efforts.iter().map(|s| s.to_string()).collect()),
            default_effort: default_effort.map(Into::into),
            ..Default::default()
        }
    }

    fn effort(level: &str) -> TurnSettings {
        TurnSettings { reasoning_effort: Some(level.into()), ..Default::default() }
    }

    fn modes(approval: Option<&str>, plan: Option<bool>) -> TurnSettings {
        TurnSettings { approval_mode: approval.map(Into::into), plan_mode: plan, ..Default::default() }
    }

    fn grok() -> Vec<PermissionModeChoice> {
        ["default", "auto", "bypass-permissions"].map(|m| PermissionModeChoice { approval_mode: m.into(), ..Default::default() }).into()
    }

    #[test]
    fn names_agents() {
        assert_eq!(["opencode", "", "someday"].map(harness_name), ["OpenCode", "Claude Code", "someday"]);
        assert_eq!(["", "codex"].map(plain_chat_name), ["Claude", "Codex"]);
    }

    #[test]
    fn names_the_default_mode_by_what_it_does() {
        let all = fallback_modes();
        assert_eq!(all.iter().map(permission_label).collect::<Vec<_>>(), ["Ask for approval", "Accept Edits", "Plan Mode", "Bypass Permissions"]);
        assert_eq!(permission_label(&PermissionModeChoice { approval_mode: "auto".into(), ..Default::default() }), "auto");
        assert_eq!(approval_choices(&all).count(), 3);
        assert!(offers_plan(&all) && !offers_plan(&grok()));
    }

    #[test]
    fn a_mode_leaves_plan_mode_and_plan_mode_keeps_the_mode() {
        assert_eq!(Pick::Approval("accept-edits".into()).change(&modes(None, Some(true))), modes(Some("accept-edits"), Some(false)));
        assert_eq!(Pick::Plan(true).change(&modes(Some("accept-edits"), None)), modes(Some("accept-edits"), Some(true)));
        assert_eq!(Pick::Plan(false).change(&modes(None, None)), modes(Some("default"), Some(false)));
    }

    #[test]
    fn shows_the_model_the_default_stands_for() {
        let mut models = vec![model("default", "Default (recommended)", true, &[], None), model("opus", "Opus 5.5", false, &[], None)];
        assert_eq!(model_label(&models, None), "Default (recommended)");
        models[0].description = Some("Opus 5.5 · Best for everyday, complex tasks".into());
        assert_eq!([None, Some("default"), Some("opus"), Some("sonnet[1m]")].map(|m| model_label(&models, m)), ["Opus 5.5", "Opus 5.5", "Opus 5.5", "sonnet[1m]"]);
        assert_eq!(model_label(&[], None), "Default model");
        assert_eq!(resolves_to(&models[1]), None);
        assert_eq!(model_row_label(&models[0]), "Default");
    }

    #[test]
    fn offers_the_chosen_models_effort_levels() {
        // Claude Code does not say which level its default is.
        let claude = [model("default", "Default", true, &["low", "xhigh"], None), model("haiku", "Haiku", false, &[], None)];
        let at = |models: &[ChatModel], s: &TurnSettings| efforts(models, s).map(|e| (e.current, e.is_default));
        assert_eq!(at(&claude, &TurnSettings::default()), Some((None, true)));
        assert_eq!(at(&claude, &effort("default")), Some((None, true)));
        assert_eq!(at(&claude, &effort("xhigh")), Some((Some(1), false)));
        assert_eq!(at(&claude, &TurnSettings { model: Some("haiku".into()), ..effort("low") }), None);
        // Codex does.
        let codex = [model("gpt", "GPT", true, &["low", "medium"], Some("medium"))];
        assert_eq!(at(&codex, &TurnSettings::default()), Some((Some(1), true)));
        assert_eq!(at(&codex, &effort("low")), Some((Some(0), false)));
        assert_eq!(at(&codex, &effort("max")), Some((Some(1), true)));
        assert_eq!(["low", "xhigh"].map(effort_label), ["Low", "Extra high"]);

        assert_eq!(Pick::model(&claude[0], &effort("low")).apply(&effort("low")).reasoning_effort.as_deref(), Some("low"));
        assert_eq!(Pick::model(&claude[1], &effort("low")).apply(&effort("low")).reasoning_effort, None);
    }

    #[test]
    fn offers_fast_mode_where_the_model_has_it() {
        let has = |id: &str, default, fast| ChatModel { fast, ..model(id, id, default, &[], None) };
        let models = [has("opus", true, Some(true)), has("haiku", false, Some(false)), has("old", false, None)];
        let on = Pick::Fast(true).apply(&TurnSettings::default());
        assert_eq!(fast(&models, &TurnSettings::default()), Some(false));
        assert_eq!(fast(&models, &on), Some(true));
        assert_eq!(["haiku", "old"].map(|m| fast(&models, &TurnSettings { model: Some(m.into()), ..on.clone() })), [None, None]);
        assert_eq!(serde_json::to_value(Pick::Fast(false).change(&on)).unwrap(), json!({"fastMode": false}));
        assert_eq!(Pick::Effort("low".into()).apply(&on).fast_mode, Some(true));
    }

    #[test]
    fn starts_a_chat_with_the_requests_names() {
        let fields = |s: &TurnSettings| Value::Object(Choice::from_settings("codex", s).start_fields());
        assert_eq!(fields(&TurnSettings::default()), json!({}));
        assert_eq!(fields(&effort("default")), json!({}));
        assert_eq!(fields(&TurnSettings { model: Some("opus".into()), ..modes(Some("accept-edits"), Some(false)) }), json!({"model": "opus", "permissionMode": "accept-edits"}));
        assert_eq!(fields(&modes(Some("default"), Some(true))), json!({"permissionMode": "default", "planMode": true}));
    }

    #[test]
    fn fits_the_defaults_to_what_the_agent_offers() {
        let both = ChatDefaults { approval_mode: "accept-edits".into(), plan_mode: true, ..Default::default() };
        let none = TurnSettings::default();
        let claude = fallback_modes();
        // Nothing until the agent has said; picks go as made.
        assert_eq!(both.fitted(&none, &[]), none);
        assert_eq!(both.fitted(&modes(Some("default"), Some(true)), &[]), modes(Some("default"), Some(true)));
        assert_eq!(ChatDefaults::default().fitted(&none, &claude), none);
        assert_eq!(both.fitted(&none, &claude), modes(Some("accept-edits"), Some(true)));
        assert_eq!(both.fitted(&none, &grok()), none);
        let auto = ChatDefaults { approval_mode: "auto".into(), plan_mode: true, ..Default::default() };
        assert_eq!(auto.fitted(&none, &claude), modes(None, Some(true)));
        // Picks win, unless the agent turns out not to offer them.
        let picked = modes(Some("bypass-permissions"), Some(false));
        assert_eq!(both.fitted(&picked, &claude), picked);
        assert_eq!(ChatDefaults::default().fitted(&modes(Some("accept-edits"), Some(true)), &grok()), none);
        assert_eq!(ChatDefaults::default().fitted(&modes(Some("default"), Some(false)), &grok()), modes(Some("default"), Some(false)));
    }

    #[test]
    fn an_agents_defaults_go_under_the_picks_while_it_offers_them() {
        use crate::settings::AgentDefaults;
        let d = |model: Option<&str>, level: &str| ChatDefaults {
            agents: [("codex".to_owned(), AgentDefaults { model: model.map(Into::into), effort: Some(level.into()) })].into(),
            ..Default::default()
        };
        let models = [model("gpt", "GPT", true, &["low", "high"], None), model("mini", "Mini", false, &["low"], None)];
        let none = TurnSettings::default();
        let run = |m: Option<&str>, e: Option<&str>| TurnSettings { model: m.map(Into::into), reasoning_effort: e.map(Into::into), ..Default::default() };
        assert_eq!(d(Some("mini"), "low").with_agent("codex", &none, &models), run(Some("mini"), Some("low")));
        assert_eq!(d(Some("mini"), "low").with_agent("codex", &none, &[]), none);
        assert_eq!(d(Some("mini"), "low").with_agent("claude-code", &none, &models), none);
        // Without a model of its own the effort is the default model's; the small one has no high.
        assert_eq!(d(None, "high").with_agent("codex", &none, &models), run(None, Some("high")));
        assert_eq!(d(Some("mini"), "high").with_agent("codex", &none, &models), run(Some("mini"), None));
        assert_eq!(d(Some("gone"), "high").with_agent("codex", &none, &models), run(None, Some("high")));
        // Picks win, the agent's own default among them.
        assert_eq!(d(Some("mini"), "low").with_agent("codex", &run(Some("gpt"), Some("default")), &models), run(Some("gpt"), Some("default")));
        assert!(!d(None, "low").is_built_in("codex") && d(None, "low").is_built_in("grok"));
    }

    #[test]
    fn reads_the_context_window() {
        let at = |used, window| context_reading(Some(&Usage { context_used: used, context_window: window }));
        assert_eq!(context_reading(None), None);
        assert_eq!(at(500, 0), None);
        assert_eq!(at(50_000, 200_000), Some((0.25, Severity::Normal)));
        assert_eq!(at(140_000, 200_000).unwrap().1, Severity::Warn);
        assert_eq!(at(180_000, 200_000).unwrap().1, Severity::Critical);
        assert_eq!(at(210_000, 200_000), Some((1.0, Severity::Critical)));
        let counts = [0, 950, 1000, 1250, 12_400, 200_000, 1_000_000, 1_250_000, 12_000_000];
        assert_eq!(counts.map(format_tokens), ["0", "950", "1k", "1.3k", "12k", "200k", "1M", "1.3M", "12M"]);
        assert_eq!([7, 1000, 1_234_567].map(grouped), ["7", "1,000", "1,234,567"]);
    }
}
