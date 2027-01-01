//! A chat's model, effort, fast mode and permission mode, and the agent's settings catalog.
//!
//! Agents over ACP advertise their settings as `configOptions`: usually a
//! `mode` select and a `model` select, among others. The daemon stores the
//! catalog per chat, the values the chat runs with, and answers in the Go
//! API's shapes: `ConversationTurnSettingsPayload` (`approvalMode`,
//! `planMode`, `model`, `reasoningEffort`) and `ConversationModelsResponse`, plus a Rust-only
//! `fastMode` switch and a `permissionModes` list for the picker.
//!
//! Go's approval modes map onto each agent's modes ([`modes`]). Where the
//! agent's `mode` select *is* its permission modes, the chat stores the
//! agent's ids:
//!
//! - Claude Code: `default`, `acceptEdits`, `auto`, `bypassPermissions`,
//!   and `plan` for plan mode. Its `dontAsk` has no Go name and is not offered.
//! - OpenCode: the agents the launch adds (`orc-default`, `orc-accept-edits`,
//!   `orc-auto`, `orc-bypass`, see `agent`) and its own `plan` agent. Its other
//!   agents (`build`, the user's) are not offered.
//!
//! - Codex: our driver's own modes, which carry Go's names (see
//!   `orc_codex::settings` for the sandbox and approval policy of each).
//!
//! Where it is not, the chat stores Go's names (`default`, `accept-edits`,
//! `auto`, `bypass-permissions`, and `plan`) and the daemon enforces them: by
//! how it launches the agent ([`Launch`], so changing between those restarts
//! it), by answering its permission requests ([`Answers`]), and by the agent
//! mode a chat mode selects:
//!
//! - Cursor: `--auto-review` for auto, `--force` for bypass; accept-edits is
//!   the daemon allowing edits. Its `mode` select (`agent`, `plan`, `ask`) is
//!   `plan` in plan mode and `agent` otherwise; `ask` is not offered.
//! - Grok: auto is `_meta.autoMode` on the session, bypass `--always-approve`.
//!   It has no accept-edits and no plan mode.

use orc_acp::{ConfigChoice, ConfigOption, parse_config_options};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::{Harness, supports_effort, supports_fast};
use crate::envelope::ApiError;

/// What a mode needs from the agent's launch. Chat modes that differ in this
/// cannot be switched on a running agent: it is restarted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Plain,
    Auto,
    Bypass,
}

/// Which permission requests the daemon answers itself in a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    /// None: the user decides.
    Ask,
    /// File edits (`edit`, `delete`, `move`), allowed once.
    Edits,
    /// Everything, allowed once.
    All,
    /// Everything, allowed always where offered (else once).
    AllAlways,
}

/// One of a chat's permission modes in Go terms.
struct Mode {
    /// What the chat stores.
    id: &'static str,
    approval: &'static str,
    plan: bool,
    name: &'static str,
    description: &'static str,
    /// Offered before the agent has reported its own list.
    fallback: bool,
    /// The agent's `mode` value it selects, where that differs from `id`.
    agent: Option<&'static str>,
    launch: Launch,
    answers: Answers,
}

const fn mode(
    id: &'static str,
    approval: &'static str,
    name: &'static str,
    description: &'static str,
) -> Mode {
    Mode {
        id,
        approval,
        plan: false,
        name,
        description,
        fallback: true,
        agent: None,
        launch: Launch::Plain,
        answers: Answers::Ask,
    }
}

impl Mode {
    const fn plan(mut self) -> Self {
        self.plan = true;
        self
    }
    const fn not_before_reported(mut self) -> Self {
        self.fallback = false;
        self
    }
    const fn agent(mut self, agent: &'static str) -> Self {
        self.agent = Some(agent);
        self
    }
    const fn launch(mut self, launch: Launch) -> Self {
        self.launch = launch;
        self
    }
    const fn answers(mut self, answers: Answers) -> Self {
        self.answers = answers;
        self
    }
}

const MANUAL: &str = "Asks before edits and commands";
const EDITS: &str = "File edits apply without asking";
const PLANS: &str = "Plans without making changes";
const NEVER_ASKS: &str = "Never asks before acting";

const CLAUDE_MODES: &[Mode] = &[
    mode("default", "default", "Manual", MANUAL),
    mode("acceptEdits", "accept-edits", "Accept Edits", EDITS),
    // Depends on the model and account: only once Claude Code offers it.
    mode(
        "auto",
        "auto",
        "Auto",
        "Approves what a classifier judges safe",
    )
    .not_before_reported(),
    mode("plan", "default", "Plan Mode", PLANS).plan(),
    mode(
        "bypassPermissions",
        "bypass-permissions",
        "Bypass Permissions",
        NEVER_ASKS,
    ),
];

const CODEX_MODES: &[Mode] = &[
    mode("default", "default", "Manual", MANUAL),
    // Codex has no rule for edits alone: its sandbox is the project.
    mode(
        "accept-edits",
        "accept-edits",
        "Accept Edits",
        "Edits and commands inside the project run without asking",
    ),
    mode(
        "auto",
        "auto",
        "Auto",
        "Codex reviews what goes beyond the project",
    ),
    mode("plan", "default", "Plan Mode", PLANS).plan(),
    mode(
        "bypass-permissions",
        "bypass-permissions",
        "Bypass Permissions",
        NEVER_ASKS,
    ),
];

const OPENCODE_MODES: &[Mode] = &[
    mode("orc-default", "default", "Manual", MANUAL),
    mode("orc-accept-edits", "accept-edits", "Accept Edits", EDITS).answers(Answers::Edits),
    mode(
        "orc-auto",
        "auto",
        "Auto",
        "Approves whatever is not denied",
    )
    .answers(Answers::All),
    mode("plan", "default", "Plan Mode", PLANS).plan(),
    mode(
        "orc-bypass",
        "bypass-permissions",
        "Bypass Permissions",
        NEVER_ASKS,
    ),
];

const CURSOR_MODES: &[Mode] = &[
    mode("default", "default", "Manual", MANUAL).agent("agent"),
    mode("accept-edits", "accept-edits", "Accept Edits", EDITS)
        .agent("agent")
        .answers(Answers::Edits),
    mode("auto", "auto", "Auto", "Cursor reviews what to approve")
        .agent("agent")
        .launch(Launch::Auto),
    mode("plan", "default", "Plan Mode", PLANS)
        .plan()
        .agent("plan"),
    mode(
        "bypass-permissions",
        "bypass-permissions",
        "Bypass Permissions",
        NEVER_ASKS,
    )
    .agent("agent")
    .launch(Launch::Bypass)
    .answers(Answers::AllAlways),
];

const GROK_MODES: &[Mode] = &[
    mode("default", "default", "Manual", MANUAL),
    mode(
        "auto",
        "auto",
        "Auto",
        "Grok reviews commands before running them",
    )
    .launch(Launch::Auto),
    mode(
        "bypass-permissions",
        "bypass-permissions",
        "Bypass Permissions",
        NEVER_ASKS,
    )
    .launch(Launch::Bypass),
];

/// The modes `harness` offers, in Go terms.
fn modes(harness: Harness) -> &'static [Mode] {
    match harness {
        Harness::ClaudeCode => CLAUDE_MODES,
        Harness::Codex => CODEX_MODES,
        Harness::OpenCode => OPENCODE_MODES,
        Harness::Cursor => CURSOR_MODES,
        Harness::Grok => GROK_MODES,
    }
}

fn entry(harness: Harness, mode: &str) -> Option<&'static Mode> {
    modes(harness).iter().find(|m| m.id == mode)
}

/// Whether the chat's modes are the daemon's (Go's names) rather than the
/// agent's own `mode` values.
fn owns_modes(harness: Harness) -> bool {
    matches!(harness, Harness::Cursor | Harness::Grok)
}

/// Whether the picker shows our names rather than the agent's (OpenCode
/// names its modes after the agents, `orc-default` and so on).
fn names_modes(harness: Harness) -> bool {
    harness != Harness::ClaudeCode
}

/// The chat's `mode` for Go's (`approvalMode`, `planMode`), `None` when
/// the agent has no such mode.
pub fn mode_for(harness: Harness, approval: &str, plan: bool) -> Option<&'static str> {
    if plan {
        return modes(harness).iter().find(|m| m.plan).map(|m| m.id);
    }
    modes(harness)
        .iter()
        .find(|m| !m.plan && m.approval == approval)
        .map(|m| m.id)
}

/// Go's (`approvalMode`, `planMode`) for one of the chat's modes.
pub fn go_mode(harness: Harness, mode: &str) -> Option<(&'static str, bool)> {
    entry(harness, mode).map(|m| (m.approval, m.plan))
}

/// How the agent is launched in `mode` (an unknown mode as manual).
pub fn launch(harness: Harness, mode: &str) -> Launch {
    entry(harness, mode).map_or(Launch::Plain, |m| m.launch)
}

/// Which requests the daemon answers itself in `mode`.
pub fn answers(harness: Harness, mode: &str) -> Answers {
    entry(harness, mode).map_or(Answers::Ask, |m| m.answers)
}

/// The agent's `mode` value the chat's `mode` selects, if any.
pub fn agent_mode(harness: Harness, mode: &str) -> Option<&str> {
    if owns_modes(harness) {
        entry(harness, mode).and_then(|m| m.agent)
    } else {
        Some(mode)
    }
}

/// Whether `catalog` lets the chat use `mode`: it is one of the harness's
/// modes, and the agent offers the `mode` value it selects (anything is
/// accepted before the agent has reported, to be checked when it starts).
pub fn offers_mode(harness: Harness, catalog: &[ConfigOption], mode: &str) -> bool {
    if !owns_modes(harness) {
        return offers(catalog, "mode", mode);
    }
    entry(harness, mode).is_some_and(|m| m.agent.is_none_or(|a| offers(catalog, "mode", a)))
}

/// The chat's mode now that the agent's own `mode` value is `agent` (`chat`
/// is the mode it had). `None`: nothing to record.
///
/// For an agent whose modes are the chat's, that value. Otherwise the chat
/// keeps its mode while the agent is in the mode it selects; when the agent
/// moves on its own (Cursor leaving plan mode) the chat follows to the first
/// mode that selects the new one.
pub fn chat_mode(harness: Harness, chat: &str, agent: Option<&str>) -> Option<String> {
    if !owns_modes(harness) {
        return agent.map(str::to_string);
    }
    let chat = if entry(harness, chat).is_some() {
        chat
    } else {
        modes(harness)[0].id
    };
    let Some(agent) = agent else {
        return Some(chat.to_string());
    };
    match entry(harness, chat).and_then(|m| m.agent) {
        None => Some(chat.to_string()),
        Some(a) if a == agent => Some(chat.to_string()),
        Some(_) => Some(
            modes(harness)
                .iter()
                .find(|m| m.agent == Some(agent))
                .map_or(chat, |m| m.id)
                .to_string(),
        ),
    }
}

/// The catalog as stored (empty when none was reported).
pub fn parse_stored(json: &str) -> Vec<ConfigOption> {
    if json.is_empty() {
        return Vec::new();
    }
    serde_json::from_str::<Value>(json)
        .map(|v| parse_config_options(&json!({ "configOptions": v })))
        .unwrap_or_default()
}

/// The catalog to store.
pub fn to_stored(catalog: &[ConfigOption]) -> String {
    Value::Array(catalog.iter().map(ConfigOption::to_wire).collect()).to_string()
}

/// The kind ([`find`]) of the effort option.
pub const EFFORT: &str = "thought_level";

/// The kind ([`find`]) of the fast mode option: a select of `on` and `off`.
pub const FAST: &str = "fast";

/// The catalog's option for `kind` (`mode`, `model`, [`EFFORT`] or [`FAST`]): by
/// category, else by id.
pub fn find<'a>(catalog: &'a [ConfigOption], kind: &str) -> Option<&'a ConfigOption> {
    catalog
        .iter()
        .find(|o| o.category.as_deref() == Some(kind))
        .or_else(|| catalog.iter().find(|o| o.id == kind))
}

/// The current value of the catalog's `kind` option, if it has one.
pub fn current<'a>(catalog: &'a [ConfigOption], kind: &str) -> Option<&'a str> {
    find(catalog, kind).and_then(ConfigOption::current)
}

/// Records that `kind` is now `value` (an agent that accepted a change
/// without answering a catalog, or reported only its new mode).
pub fn set_current(catalog: &mut [ConfigOption], kind: &str, value: &str) {
    let id = match find(catalog, kind) {
        Some(o) => o.id.clone(),
        None => return,
    };
    if let Some(orc_acp::ConfigValue::Select { current, .. }) = catalog
        .iter_mut()
        .find(|o| o.id == id)
        .map(|o| &mut o.value)
    {
        *current = value.to_string();
    }
}

/// Whether the catalog offers `value` for `kind`. Without such an option
/// (no catalog yet) anything is accepted, to be checked when the agent starts.
pub fn offers(catalog: &[ConfigOption], kind: &str, value: &str) -> bool {
    find(catalog, kind).is_none_or(|o| o.choices().iter().any(|c| c.value == value))
}

/// Whether a new chat starts with this model.
fn is_default(model: &ConfigChoice) -> bool {
    model.value == "default"
        || model
            .meta
            .as_ref()
            .is_some_and(|m| m["orc"]["default"] == true)
}

/// The catalog's choice for `model` (empty: the agent's default).
fn model_choice<'a>(catalog: &'a [ConfigOption], model: &str) -> Option<&'a ConfigChoice> {
    find(catalog, "model")?.choices().iter().find(|c| {
        if model.is_empty() {
            is_default(c)
        } else {
            c.value == model
        }
    })
}

/// Whether `model` has fast mode. `None`: not known (a catalog from before
/// the driver said so tells only that the current model has it).
fn has_fast(catalog: &[ConfigOption], model: &ConfigChoice) -> Option<bool> {
    let said = model.meta.as_ref().and_then(|m| m["orc"]["fast"].as_bool());
    said.or_else(|| {
        let current = current(catalog, "model") == Some(model.value.as_str());
        (current && find(catalog, FAST).is_some()).then_some(true)
    })
}

/// The effort levels `model` takes, `default` left out. `None`: not known (a
/// catalog from before the drivers said so tells only the current model's).
fn efforts(catalog: &[ConfigOption], model: &ConfigChoice) -> Option<Vec<String>> {
    let levels = model.meta.as_ref().map(|m| &m["orc"]["efforts"]);
    if let Some(levels) = levels.and_then(Value::as_array) {
        let levels = levels.iter().filter_map(Value::as_str);
        return Some(levels.map(str::to_string).collect());
    }
    if current(catalog, "model") != Some(model.value.as_str()) {
        return None;
    }
    let choices = find(catalog, EFFORT)?.choices().iter();
    Some(
        choices
            .map(|c| c.value.clone())
            .filter(|v| v != "default")
            .collect(),
    )
}

/// The effort `model` runs with unless another is picked, if the agent says.
fn default_effort(model: &ConfigChoice) -> Option<&str> {
    model.meta.as_ref()?["orc"]["defaultEffort"].as_str()
}

/// `ConversationTurnSettingsPayload` for the chat's model, effort, fast mode
/// and mode. The agent's default effort is left out, and fast mode unless on.
pub fn selected_view(harness: Harness, model: &str, effort: &str, fast: &str, mode: &str) -> Value {
    let mut v = json!({});
    if !model.is_empty() {
        v["model"] = json!(model);
    }
    if !effort.is_empty() && effort != "default" {
        v["reasoningEffort"] = json!(effort);
    }
    if fast == "on" {
        v["fastMode"] = json!(true);
    }
    if let Some((approval, plan)) = go_mode(harness, mode) {
        v["approvalMode"] = json!(approval);
        if plan {
            v["planMode"] = json!(true);
        }
    }
    v
}

/// `ConversationModelsResponse` (plus `permissionModes`) for a catalog.
pub fn models_view(
    harness: Harness,
    catalog: &[ConfigOption],
    model: &str,
    effort: &str,
    fast: &str,
    mode: &str,
) -> Value {
    let models: Vec<Value> = find(catalog, "model")
        .map(|o| {
            o.choices()
                .iter()
                .map(|c| {
                    let mut m = json!({
                        "id": c.value,
                        "displayName": c.name,
                        "default": is_default(c),
                    });
                    if supports_effort(harness) {
                        if let Some(levels) = efforts(catalog, c) {
                            m["efforts"] = json!(levels);
                        }
                        if let Some(level) = default_effort(c) {
                            m["defaultEffort"] = json!(level);
                        }
                    }
                    if supports_fast(harness)
                        && let Some(fast) = has_fast(catalog, c)
                    {
                        m["fast"] = json!(fast);
                    }
                    if let Some(d) = &c.description {
                        m["description"] = json!(d);
                    }
                    m
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "models": models,
        "selected": selected_view(harness, model, effort, fast, mode),
        "permissionModes": permission_modes(harness, catalog),
    })
}

/// The permission picker's choices, in Go terms: as the agent names and
/// orders them, or (for an agent whose names are ids) as we do.
fn permission_modes(harness: Harness, catalog: &[ConfigOption]) -> Vec<Value> {
    let entry = |m: &Mode, name: &str, description: Option<&str>| {
        let mut v = json!({ "approvalMode": m.approval, "planMode": m.plan, "name": name });
        if let Some(d) = description {
            v["description"] = json!(d);
        }
        v
    };
    let ours = |m: &Mode| entry(m, m.name, Some(m.description));
    if owns_modes(harness) {
        return modes(harness)
            .iter()
            .filter(|m| offers_mode(harness, catalog, m.id))
            .map(ours)
            .collect();
    }
    match find(catalog, "mode") {
        Some(option) if names_modes(harness) => {
            let offered = option.choices();
            modes(harness)
                .iter()
                .filter(|m| offered.iter().any(|c| c.value == m.id))
                .map(ours)
                .collect()
        }
        Some(option) => option
            .choices()
            .iter()
            .filter_map(|c| {
                let m = modes(harness).iter().find(|m| m.id == c.value)?;
                Some(entry(m, &c.name, c.description.as_deref()))
            })
            .collect(),
        None => modes(harness)
            .iter()
            .filter(|m| m.fallback)
            .map(ours)
            .collect(),
    }
}

/// `PATCH .../conversation/settings`: the parts orcd uses.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInput {
    #[serde(default)]
    pub model: Option<String>,
    /// One of the model's effort levels, or `default` for its own.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub fast_mode: Option<bool>,
    #[serde(default)]
    pub approval_mode: Option<String>,
    #[serde(default)]
    pub plan_mode: Option<bool>,
}

/// What to change: the model, its effort, fast mode (`on` or `off`) and the
/// agent's mode id (`None`: unchanged).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub fast: Option<String>,
    pub mode: Option<String>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.effort.is_none() && self.fast.is_none() && self.mode.is_none()
    }
}

fn invalid_approval(mode: &str) -> ApiError {
    ApiError::bad_request(
        "INVALID_APPROVAL_MODE",
        format!(
            "Unknown approval mode {mode:?}: use default, accept-edits, auto or bypass-permissions."
        ),
    )
}

/// The effort to set for `wanted` with `model` (empty: the agent's default).
/// What is not known yet is accepted, to be checked when the agent starts.
fn resolve_effort(
    harness: Harness,
    wanted: Option<&str>,
    model: &str,
    catalog: &[ConfigOption],
) -> Result<Option<String>, ApiError> {
    let Some(wanted) = wanted.map(str::trim).filter(|e| !e.is_empty()) else {
        return Ok(None);
    };
    let choice = model_choice(catalog, model);
    if wanted == "default" {
        let own = choice.and_then(default_effort).unwrap_or(wanted);
        return Ok(Some(own.to_string()));
    }
    let levels = choice.and_then(|c| efforts(catalog, c));
    if !supports_effort(harness) || levels.is_some_and(|l| !l.iter().any(|e| e == wanted)) {
        return Err(effort_not_offered(wanted));
    }
    Ok(Some(wanted.to_string()))
}

/// The effort to store for a chat whose agent is not running when its model
/// goes from `old` to `new`: as our drivers do on a running one, only an
/// effort that was picked and that the new model has is kept. `Some("")`:
/// back to the new model's own.
pub fn effort_after_model(
    catalog: &[ConfigOption],
    effort: &str,
    old: &str,
    new: &str,
) -> Option<String> {
    let model =
        |id: &str| find(catalog, "model").and_then(|o| o.choices().iter().find(|c| c.value == id));
    if effort.is_empty() || old == new {
        return None;
    }
    let picked = effort != "default" && model(old).and_then(default_effort) != Some(effort);
    let has = model(new)
        .and_then(|m| efforts(catalog, m))
        .is_none_or(|levels| levels.iter().any(|l| l == effort));
    (!picked || !has).then(String::new)
}

pub fn effort_not_offered(effort: &str) -> ApiError {
    ApiError::bad_request(
        "EFFORT_NOT_OFFERED",
        format!("This model does not offer the effort {effort:?}."),
    )
}

/// The fast mode to set for `wanted` with `model` (empty: the agent's
/// default). Turning it off where there is none changes nothing.
fn resolve_fast(
    harness: Harness,
    wanted: Option<bool>,
    model: &str,
    catalog: &[ConfigOption],
) -> Result<Option<String>, ApiError> {
    let Some(on) = wanted else { return Ok(None) };
    let has = supports_fast(harness)
        && model_choice(catalog, model)
            .and_then(|c| has_fast(catalog, c))
            .unwrap_or(true);
    match (has, on) {
        (true, on) => Ok(Some(if on { "on" } else { "off" }.to_string())),
        (false, false) => Ok(None),
        (false, true) => Err(fast_not_offered()),
    }
}

/// The fast mode to store for a chat whose agent is not running when its
/// model becomes `new`: none (`Some("")`) where that model has none.
pub fn fast_after_model(catalog: &[ConfigOption], new: &str) -> Option<String> {
    let has = model_choice(catalog, new).and_then(|c| has_fast(catalog, c));
    (has == Some(false)).then(String::new)
}

pub fn fast_not_offered() -> ApiError {
    ApiError::bad_request(
        "FAST_MODE_NOT_OFFERED",
        "This model does not offer fast mode.",
    )
}

/// Resolves Go's fields against the chat's current model, mode and catalog.
/// In Claude Code and OpenCode plan mode is one of the permission modes, not
/// a switch on top of one, so naming an approval mode leaves plan mode unless
/// `planMode: true` is sent with it (plan wins). Turning plan mode off
/// without naming an approval mode returns to `default`, as leaving plan
/// mode does in Claude Code.
pub fn resolve(
    harness: Harness,
    input: &SettingsInput,
    current_model: &str,
    current_mode: &str,
    catalog: &[ConfigOption],
) -> Result<Change, ApiError> {
    let model = input
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string);
    if let Some(model) = &model
        && !offers(catalog, "model", model)
    {
        return Err(ApiError::bad_request(
            "MODEL_NOT_OFFERED",
            format!("This agent does not offer the model {model:?}."),
        ));
    }
    let effort = resolve_effort(
        harness,
        input.reasoning_effort.as_deref(),
        model.as_deref().unwrap_or(current_model),
        catalog,
    )?;
    let fast = resolve_fast(
        harness,
        input.fast_mode,
        model.as_deref().unwrap_or(current_model),
        catalog,
    )?;
    let approval = input.approval_mode.as_deref().filter(|m| !m.is_empty());
    let mode = match (approval, input.plan_mode) {
        (None, None) => None,
        (approval, plan) => {
            // Only reached with an approval mode or a plan switch named.
            let plan = plan.unwrap_or(false);
            let approval = match approval {
                Some(a) => a,
                None if plan => "default",
                None => match go_mode(harness, current_mode) {
                    Some((a, false)) => a,
                    _ => "default",
                },
            };
            if !matches!(
                approval,
                "default" | "accept-edits" | "auto" | "bypass-permissions"
            ) {
                return Err(invalid_approval(approval));
            }
            let what = if plan {
                "plan mode".to_string()
            } else {
                format!("the permission mode {approval:?}")
            };
            match mode_for(harness, approval, plan) {
                Some(mode) if offers_mode(harness, catalog, mode) => Some(mode.to_string()),
                _ => {
                    return Err(ApiError::bad_request(
                        "PERMISSION_MODE_NOT_OFFERED",
                        format!("This agent does not offer {what} right now."),
                    ));
                }
            }
        }
    };
    Ok(Change {
        model,
        effort,
        fast,
        mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Harness = Harness::ClaudeCode;

    fn catalog() -> Vec<ConfigOption> {
        parse_config_options(&json!({ "configOptions": [
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "default",
              "options": [
                { "value": "default", "name": "Manual" },
                { "value": "acceptEdits", "name": "Accept Edits", "description": "Edits apply" },
                { "value": "plan", "name": "Plan Mode" },
                { "value": "dontAsk", "name": "Don't Ask" }
              ] },
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "default",
              "options": [{ "value": "default", "name": "Default (recommended)" }, { "value": "opus", "name": "Opus" }] }
        ] }))
    }

    /// For a chat on the agent's default model.
    fn resolve(
        harness: Harness,
        input: &SettingsInput,
        mode: &str,
        catalog: &[ConfigOption],
    ) -> Result<Change, ApiError> {
        super::resolve(harness, input, "", mode, catalog)
    }

    #[test]
    fn effort_follows_the_model() {
        let models = |efforts: Value| {
            parse_config_options(&json!({ "configOptions": [
                { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "big",
                  "options": [
                    { "value": "big", "name": "Big", "_meta": { "orc": efforts } },
                    { "value": "small", "name": "Small", "_meta": { "orc": { "efforts": [] } } }
                  ] },
                { "id": "e", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "low",
                  "options": [{ "value": "default", "name": "Default" }, { "value": "low", "name": "Low" }] }
            ] }))
        };
        let codex =
            models(json!({ "efforts": ["low", "high"], "defaultEffort": "low", "default": true }));
        // Kept with the chat, what the driver said about each model included.
        assert_eq!(parse_stored(&to_stored(&codex)), codex);
        let v = models_view(Harness::Codex, &codex, "big", "high", "", "default");
        assert_eq!(v["selected"]["reasoningEffort"], "high");
        assert_eq!(
            v["models"],
            json!([
                { "id": "big", "displayName": "Big", "default": true, "efforts": ["low", "high"], "defaultEffort": "low" },
                { "id": "small", "displayName": "Small", "default": false, "efforts": [] },
            ])
        );
        let pick = |harness,
                    catalog: &[ConfigOption],
                    current: &str,
                    model: Option<&str>,
                    effort: &str| {
            let wanted = SettingsInput {
                reasoning_effort: Some(effort.into()),
                ..input(model, None, None)
            };
            super::resolve(harness, &wanted, current, "", catalog)
                .map(|c| c.effort.unwrap())
                .map_err(|e| e.code)
        };
        let x = Harness::Codex;
        assert_eq!(pick(x, &codex, "", None, "high").unwrap(), "high");
        assert_eq!(
            pick(x, &codex, "small", Some("big"), "default").unwrap(),
            "low"
        );
        for (current, model) in [("small", None), ("big", Some("small"))] {
            assert_eq!(
                pick(x, &codex, current, model, "high").unwrap_err(),
                "EFFORT_NOT_OFFERED"
            );
        }
        assert_eq!(
            pick(x, &[], "", None, "high").unwrap(),
            "high",
            "checked later"
        );
        assert!(pick(Harness::OpenCode, &codex, "", None, "high").is_err());

        // A catalog stored before the drivers said: the current model's only.
        let old = models(Value::Null);
        let v = models_view(C, &old, "big", "default", "", "default");
        assert_eq!(v["models"][0]["efforts"], json!(["low"]));
        assert_eq!(v["selected"].get("reasoningEffort"), None);
        assert_eq!(pick(C, &old, "big", None, "default").unwrap(), "default");
    }

    #[test]
    fn a_sleeping_chats_new_model_brings_its_own_effort() {
        let choice = |id: &str, default: &str, efforts: &[&str]| json!({ "value": id, "name": id, "_meta": { "orc": { "efforts": efforts, "defaultEffort": default } } });
        let catalog = parse_config_options(&json!({ "configOptions": [
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "a",
              "options": [choice("a", "low", &["low", "high"]), choice("b", "medium", &["low", "medium", "high"]),
                          choice("c", "low", &["low"])] },
        ] }));
        let after = |effort, new| effort_after_model(&catalog, effort, "a", new);
        let own = Some(String::new());
        assert_eq!(after("low", "b"), own, "a's default was never picked");
        assert_eq!(after("high", "b"), None, "picked, and b has it");
        assert_eq!(after("high", "c"), own, "c does not");
        assert_eq!(after("low", "a"), None, "no new model");
        assert_eq!(after("", "b"), None);
    }

    #[test]
    fn fast_mode_follows_the_model() {
        let catalog = |meta: fn(bool) -> Value| {
            parse_config_options(&json!({ "configOptions": [
                { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "opus",
                  "options": [{ "value": "opus", "name": "Opus", "_meta": meta(true) },
                              { "value": "haiku", "name": "Haiku", "_meta": meta(false) }] },
                { "id": "fast", "name": "Fast mode", "category": "model_config", "type": "select", "currentValue": "off",
                  "options": [{ "value": "on", "name": "On" }, { "value": "off", "name": "Off" }] },
            ] }))
        };
        let pick = |harness, catalog: &[ConfigOption], model: &str, on| {
            let input = SettingsInput {
                fast_mode: Some(on),
                ..Default::default()
            };
            super::resolve(harness, &input, model, "", catalog)
                .map(|c| c.fast)
                .map_err(|e| e.code)
        };
        let on = Ok(Some("on".to_string()));
        let refused = Err("FAST_MODE_NOT_OFFERED");

        let said = catalog(|fast| json!({ "orc": { "fast": fast } }));
        assert_eq!(pick(C, &said, "opus", true), on);
        assert_eq!(pick(C, &said, "opus", false), Ok(Some("off".into())));
        assert_eq!(pick(C, &said, "haiku", true), refused);
        assert_eq!(pick(C, &said, "haiku", false), Ok(None));
        assert_eq!(pick(Harness::Codex, &said, "opus", true), refused);
        assert_eq!(pick(C, &[], "", true), on, "checked later");
        assert_eq!(fast_after_model(&said, "haiku"), Some(String::new()));
        assert_eq!(fast_after_model(&said, "opus"), None);

        let v = models_view(C, &said, "opus", "", "on", "default");
        assert_eq!(v["selected"]["fastMode"], true);
        assert_eq!(v["models"][0]["fast"], true);
        assert_eq!(v["models"][1]["fast"], false);
        let v = models_view(C, &said, "opus", "", "off", "default");
        assert_eq!(v["selected"].get("fastMode"), None);

        // A catalog stored before the driver said: the current model's only.
        let old = catalog(|_| Value::Null);
        let v = models_view(C, &old, "opus", "", "", "default");
        assert_eq!(v["models"][0]["fast"], true);
        assert_eq!(v["models"][1].get("fast"), None);
    }

    fn input(model: Option<&str>, approval: Option<&str>, plan: Option<bool>) -> SettingsInput {
        SettingsInput {
            model: model.map(str::to_string),
            reasoning_effort: None,
            fast_mode: None,
            approval_mode: approval.map(str::to_string),
            plan_mode: plan,
        }
    }

    #[test]
    fn go_modes_map_both_ways() {
        for mode in [
            "default",
            "acceptEdits",
            "auto",
            "bypassPermissions",
            "plan",
        ] {
            let (approval, plan) = go_mode(C, mode).unwrap();
            assert_eq!(mode_for(C, approval, plan), Some(mode));
        }
        assert_eq!(go_mode(C, "dontAsk"), None);
        assert_eq!(mode_for(C, "sometimes", false), None);
    }

    #[test]
    fn resolving_changes() {
        let c = catalog();
        assert_eq!(
            resolve(C, &input(None, None, None), "default", &c).unwrap(),
            Change::default()
        );
        let change = resolve(
            C,
            &input(Some("opus"), Some("accept-edits"), None),
            "default",
            &c,
        )
        .unwrap();
        assert_eq!(change.model.as_deref(), Some("opus"));
        assert_eq!(change.mode.as_deref(), Some("acceptEdits"));
        // Plan on wins over the approval mode; plan off returns to default.
        assert_eq!(
            resolve(C, &input(None, None, Some(true)), "acceptEdits", &c)
                .unwrap()
                .mode
                .as_deref(),
            Some("plan")
        );
        assert_eq!(
            resolve(C, &input(None, None, Some(false)), "plan", &c)
                .unwrap()
                .mode
                .as_deref(),
            Some("default")
        );
        assert_eq!(
            resolve(C, &input(None, None, Some(false)), "acceptEdits", &c)
                .unwrap()
                .mode
                .as_deref(),
            Some("acceptEdits")
        );
        // An approval mode named while planning leaves plan mode, unless plan is kept on.
        assert_eq!(
            resolve(C, &input(None, Some("accept-edits"), None), "plan", &c)
                .unwrap()
                .mode
                .as_deref(),
            Some("acceptEdits")
        );
        assert_eq!(
            resolve(
                C,
                &input(None, Some("accept-edits"), Some(true)),
                "plan",
                &c
            )
            .unwrap()
            .mode
            .as_deref(),
            Some("plan")
        );
        // Errors: unknown names, and values this agent does not offer.
        assert_eq!(
            resolve(C, &input(None, Some("sometimes"), None), "default", &c)
                .unwrap_err()
                .code,
            "INVALID_APPROVAL_MODE"
        );
        assert_eq!(
            resolve(C, &input(Some("gpt"), None, None), "default", &c)
                .unwrap_err()
                .code,
            "MODEL_NOT_OFFERED"
        );
        assert_eq!(
            resolve(
                C,
                &input(None, Some("bypass-permissions"), None),
                "default",
                &c
            )
            .unwrap_err()
            .code,
            "PERMISSION_MODE_NOT_OFFERED"
        );
        // Without a catalog, anything known is accepted (checked when the agent starts).
        assert_eq!(
            resolve(C, &input(Some("gpt"), Some("auto"), None), "", &[])
                .unwrap()
                .mode
                .as_deref(),
            Some("auto")
        );
    }

    #[test]
    fn views() {
        let c = catalog();
        let v = models_view(C, &c, "opus", "default", "", "plan");
        assert_eq!(
            v["models"][0],
            json!({ "id": "default", "displayName": "Default (recommended)", "default": true })
        );
        assert_eq!(v["models"][1]["id"], "opus");
        assert_eq!(
            v["selected"],
            json!({ "model": "opus", "approvalMode": "default", "planMode": true })
        );
        let modes = v["permissionModes"].as_array().unwrap();
        assert_eq!(modes.len(), 3, "dontAsk has no Go name: {modes:?}");
        assert_eq!(
            modes[1],
            json!({ "approvalMode": "accept-edits", "planMode": false, "name": "Accept Edits", "description": "Edits apply" })
        );
        assert_eq!(modes[2]["planMode"], true);

        let empty = models_view(C, &[], "", "", "", "");
        assert_eq!(empty["models"], json!([]));
        assert_eq!(empty["selected"], json!({}));
        assert_eq!(empty["permissionModes"].as_array().unwrap().len(), 4);
        assert_eq!(parse_stored(&to_stored(&c)), c);
        assert!(parse_stored("").is_empty());
        assert!(parse_stored("not json").is_empty());
    }

    const O: Harness = Harness::OpenCode;

    /// OpenCode's `mode` select: its own agents plus the ones the launch adds.
    fn opencode_catalog() -> Vec<ConfigOption> {
        parse_config_options(&json!({ "configOptions": [
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "orc-default",
              "options": [
                { "value": "build", "name": "build" },
                { "value": "plan", "name": "plan" },
                { "value": "orc-default", "name": "orc-default" },
                { "value": "orc-accept-edits", "name": "orc-accept-edits" },
                { "value": "orc-auto", "name": "orc-auto" },
                { "value": "orc-bypass", "name": "orc-bypass" }
              ] },
            { "id": "model", "name": "Model", "category": "model", "type": "select",
              "currentValue": "anthropic/claude-sonnet",
              "options": [{ "value": "anthropic/claude-sonnet", "name": "Anthropic/Claude Sonnet" }] }
        ] }))
    }

    #[test]
    fn opencode_modes() {
        for mode in [
            "orc-default",
            "orc-accept-edits",
            "orc-auto",
            "orc-bypass",
            "plan",
        ] {
            let (approval, plan) = go_mode(O, mode).unwrap();
            assert_eq!(mode_for(O, approval, plan), Some(mode));
        }
        assert_eq!(go_mode(O, "build"), None);
        assert_eq!(go_mode(O, "acceptEdits"), None);

        let c = opencode_catalog();
        assert_eq!(
            resolve(
                O,
                &input(None, Some("bypass-permissions"), None),
                "orc-default",
                &c
            )
            .unwrap()
            .mode
            .as_deref(),
            Some("orc-bypass")
        );
        assert_eq!(
            resolve(O, &input(None, None, Some(false)), "plan", &c)
                .unwrap()
                .mode
                .as_deref(),
            Some("orc-default")
        );

        // The picker uses our names and order, without `build`.
        let v = models_view(O, &c, "", "", "", "orc-accept-edits");
        let names: Vec<_> = v["permissionModes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "Manual",
                "Accept Edits",
                "Auto",
                "Plan Mode",
                "Bypass Permissions"
            ]
        );
        assert_eq!(v["selected"], json!({ "approvalMode": "accept-edits" }));
        // Before OpenCode has reported: all five, auto included.
        assert_eq!(
            models_view(O, &[], "", "", "", "")["permissionModes"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
    }

    /// Cursor's `mode` select: agent modes, not permission modes.
    fn cursor_catalog(current: &str) -> Vec<ConfigOption> {
        parse_config_options(&json!({ "configOptions": [
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": current,
              "options": [
                { "value": "agent", "name": "Agent" },
                { "value": "plan", "name": "Plan" },
                { "value": "ask", "name": "Ask" }
              ] },
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "default[]",
              "options": [{ "value": "default[]", "name": "Auto" }] }
        ] }))
    }

    #[test]
    fn cursor_modes_are_ours() {
        let h = Harness::Cursor;
        let c = cursor_catalog("agent");
        let names: Vec<_> = models_view(h, &c, "", "", "", "auto")["permissionModes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "Manual",
                "Accept Edits",
                "Auto",
                "Plan Mode",
                "Bypass Permissions"
            ]
        );
        assert_eq!(
            resolve(
                h,
                &input(None, Some("bypass-permissions"), None),
                "default",
                &c
            )
            .unwrap()
            .mode
            .as_deref(),
            Some("bypass-permissions")
        );
        assert_eq!(launch(h, "bypass-permissions"), Launch::Bypass);
        assert_eq!(launch(h, "auto"), Launch::Auto);
        assert_eq!(launch(h, "plan"), Launch::Plain);
        assert_eq!(answers(h, "accept-edits"), Answers::Edits);
        assert_eq!(answers(h, "bypass-permissions"), Answers::AllAlways);
        assert_eq!(agent_mode(h, "plan"), Some("plan"));
        assert_eq!(agent_mode(h, "auto"), Some("agent"));

        // The chat keeps its mode while Cursor is in the agent mode it
        // selects, and follows Cursor leaving plan mode on its own.
        assert_eq!(chat_mode(h, "auto", Some("agent")).as_deref(), Some("auto"));
        assert_eq!(
            chat_mode(h, "plan", Some("agent")).as_deref(),
            Some("default")
        );
        assert_eq!(chat_mode(h, "auto", Some("plan")).as_deref(), Some("plan"));
        assert_eq!(chat_mode(h, "auto", Some("ask")).as_deref(), Some("auto"));
        assert_eq!(chat_mode(h, "", None).as_deref(), Some("default"));
        // Claude Code's modes are its own.
        assert_eq!(
            chat_mode(C, "acceptEdits", Some("plan")).as_deref(),
            Some("plan")
        );
        assert_eq!(chat_mode(C, "plan", None), None);
    }

    #[test]
    fn grok_has_launch_modes_only() {
        let h = Harness::Grok;
        let c = parse_config_options(&json!({ "configOptions": [
            { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "grok-4.7",
              "options": [{ "value": "grok-4.7", "name": "Grok 4.7" }] }
        ] }));
        let v = models_view(h, &c, "grok-4.7", "", "", "auto");
        assert_eq!(v["permissionModes"].as_array().unwrap().len(), 3);
        assert_eq!(
            v["selected"],
            json!({ "model": "grok-4.7", "approvalMode": "auto" })
        );
        for (approval, plan) in [(Some("accept-edits"), None), (None, Some(true))] {
            assert_eq!(
                resolve(h, &input(None, approval, plan), "default", &c)
                    .unwrap_err()
                    .code,
                "PERMISSION_MODE_NOT_OFFERED"
            );
        }
        assert_eq!(
            resolve(h, &input(None, Some("sometimes"), None), "default", &c)
                .unwrap_err()
                .code,
            "INVALID_APPROVAL_MODE"
        );
        assert_eq!(agent_mode(h, "bypass-permissions"), None);
        assert_eq!(launch(h, "auto"), Launch::Auto);
        assert_eq!(answers(h, "bypass-permissions"), Answers::Ask);
    }
}
