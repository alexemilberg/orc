//! What a chat runs with: its permission mode, model and reasoning effort.
//! Codex takes them with every turn, so a change needs no restart.

use serde_json::{Map, Value, json};

use crate::Profile;
use crate::bot;

pub const MODE_CONFIG_ID: &str = "mode";
pub const MODEL_CONFIG_ID: &str = "model";
pub const EFFORT_CONFIG_ID: &str = "reasoning_effort";

pub const DEFAULT: &str = "default";
pub const ACCEPT_EDITS: &str = "accept-edits";
pub const AUTO: &str = "auto";
pub const PLAN: &str = "plan";
pub const BYPASS: &str = "bypass-permissions";

/// (id, name, description). Codex has a sandbox and an approval policy
/// rather than modes; [`Settings::turn_params`] says what each stands for.
const MODES: &[(&str, &str, &str)] = &[
    (DEFAULT, "Manual", "Asks before edits and commands"),
    (
        ACCEPT_EDITS,
        "Accept Edits",
        "Edits and commands inside the project run without asking",
    ),
    (AUTO, "Auto", "Codex reviews what goes beyond the project"),
    (PLAN, "Plan Mode", "Plans without making changes"),
    (BYPASS, "Bypass Permissions", "Never asks before acting"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub description: String,
    pub efforts: Vec<String>,
    /// The effort it runs with unless another is picked.
    pub default_effort: Option<String>,
    /// A new conversation starts with this model.
    pub default: bool,
}

impl Model {
    /// The models in a `model/list` page that Codex would show.
    pub fn from_page(page: &Value) -> Vec<Self> {
        let models = page["data"].as_array().into_iter().flatten();
        models
            .filter(|m| m["hidden"] != true)
            .filter_map(|m| {
                let id = m["model"].as_str().or_else(|| m["id"].as_str())?;
                Some(Self {
                    id: id.to_string(),
                    name: m["displayName"].as_str().unwrap_or(id).to_string(),
                    description: m["description"].as_str().unwrap_or("").to_string(),
                    efforts: m["supportedReasoningEfforts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|e| e["reasoningEffort"].as_str().map(str::to_string))
                        .collect(),
                    default_effort: m["defaultReasoningEffort"].as_str().map(str::to_string),
                    default: m["isDefault"] == true,
                })
            })
            .collect()
    }

    /// One the user configured, or one no longer listed.
    fn unlisted(id: &str) -> Self {
        Self {
            id: id.to_string(),
            name: id.to_string(),
            description: String::new(),
            efforts: Vec::new(),
            default_effort: None,
            default: false,
        }
    }

    /// Applies the model and effort the user's own configuration
    /// (`config/read`) starts with, which go before Codex's defaults. A model
    /// Codex does not list is added, as new conversations start with it.
    pub fn configured(models: &mut Vec<Self>, config: &Value) {
        if let Some(model) = config["model"].as_str().filter(|m| !m.is_empty()) {
            if !models.iter().any(|m| m.id == model) {
                models.push(Self::unlisted(model));
            }
            for m in models.iter_mut() {
                m.default = m.id == model;
            }
        }
        if let Some(effort) = config["model_reasoning_effort"].as_str() {
            for m in models.iter_mut() {
                if m.efforts.iter().any(|e| e == effort) {
                    m.default_effort = Some(effort.to_string());
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub mode: String,
    pub model: String,
    /// `None`: Codex's own choice.
    pub effort: Option<String>,
    models: Vec<Model>,
    /// Anything but a coding chat has no tools to have modes for.
    profile: Profile,
    /// The sandbox for working in the project, with the extra folders and
    /// network access the user's own configuration gives it.
    workspace: Value,
}

impl Settings {
    /// From a `thread/start` or `thread/resume` answer, asked for with the
    /// `workspace-write` sandbox.
    pub fn from_thread(opened: &Value, mut models: Vec<Model>, profile: Profile) -> Self {
        let model = opened["model"].as_str().unwrap_or("").to_string();
        if !model.is_empty() && !models.iter().any(|m| m.id == model) {
            models.push(Model::unlisted(&model));
        }
        let workspace = match &opened["sandbox"] {
            sandbox if sandbox["type"] == "workspaceWrite" => sandbox.clone(),
            _ => json!({
                "type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
                "excludeTmpdirEnvVar": false, "excludeSlashTmp": false,
            }),
        };
        Self {
            mode: DEFAULT.to_string(),
            model,
            effort: opened["reasoningEffort"].as_str().map(str::to_string),
            models,
            profile,
            workspace,
        }
    }

    fn modes(&self) -> &'static [(&'static str, &'static str, &'static str)] {
        if self.profile == Profile::Code {
            MODES
        } else {
            &MODES[..1]
        }
    }

    fn current_model(&self) -> Option<&Model> {
        self.models.iter().find(|m| m.id == self.model)
    }

    /// Changes one option; the error is for the client.
    pub fn set(&mut self, option: &str, value: &str) -> Result<(), String> {
        let known = match option {
            MODE_CONFIG_ID => self.modes().iter().any(|(id, ..)| *id == value),
            MODEL_CONFIG_ID => self.models.iter().any(|m| m.id == value),
            EFFORT_CONFIG_ID => self
                .current_model()
                .is_some_and(|m| m.efforts.iter().any(|e| e == value)),
            _ => return Err(format!("Unknown config option: {option}")),
        };
        if !known {
            return Err(format!("Invalid value for config option {option}: {value}"));
        }
        match option {
            MODE_CONFIG_ID => self.mode = value.to_string(),
            MODEL_CONFIG_ID => {
                let default = |s: &Self| s.current_model().and_then(|m| m.default_effort.clone());
                let picked = self.effort.clone().filter(|_| self.effort != default(self));
                self.model = value.to_string();
                // Unless an effort was picked and the new model has it, the
                // new model's own.
                let kept = self
                    .current_model()
                    .is_some_and(|m| picked.is_some_and(|e| m.efforts.contains(&e)));
                if !kept {
                    self.effort = self.current_model().and_then(|m| m.default_effort.clone());
                }
            }
            _ => self.effort = Some(value.to_string()),
        }
        Ok(())
    }

    /// The fields of `turn/start` (and `thread/settings/update`) that carry
    /// these settings. All are sent every time: Codex keeps what a turn set.
    pub fn turn_params(&self) -> Map<String, Value> {
        let read_only = || json!({ "type": "readOnly", "networkAccess": false });
        let (sandbox, approvals, reviewer) = match self.mode.as_str() {
            ACCEPT_EDITS => (self.workspace.clone(), json!("on-request"), "user"),
            AUTO => (self.workspace.clone(), json!("on-request"), "auto_review"),
            BYPASS => (
                json!({ "type": "dangerFullAccess" }),
                json!("never"),
                "user",
            ),
            _ => (read_only(), json!("on-request"), "user"),
        };
        let approvals = match self.profile {
            Profile::Code => approvals,
            // Nothing may ask for more than a chat has.
            Profile::Chat => json!("never"),
            Profile::Bot | Profile::BotTask => bot::approval_policy(),
        };
        let collaboration = if self.mode == PLAN { PLAN } else { DEFAULT };
        let params = json!({
            "sandboxPolicy": sandbox,
            "approvalPolicy": approvals,
            "approvalsReviewer": reviewer,
            "model": self.model,
            "effort": self.effort,
            "collaborationMode": {
                "mode": collaboration,
                "settings": {
                    "model": self.model,
                    "reasoning_effort": self.effort,
                    "developer_instructions": null,
                },
            },
        });
        let Value::Object(mut params) = params else {
            unreachable!("an object");
        };
        if self.profile != Profile::Code {
            // Without an environment there is no shell and there are no files.
            params.insert("environments".into(), json!([]));
        }
        params
    }

    /// The catalog as ACP `configOptions`.
    pub fn config_options(&self) -> Value {
        let modes: Vec<Value> = self
            .modes()
            .iter()
            .map(|(id, name, description)| json!({ "value": id, "name": name, "description": description }))
            .collect();
        let models: Vec<Value> = self
            .models
            .iter()
            .map(|m| {
                // The effort option below is the current model's only.
                let mut orc = json!({ "efforts": m.efforts, "default": m.default });
                if let Some(effort) = &m.default_effort {
                    orc["defaultEffort"] = json!(effort);
                }
                json!({
                    "value": m.id, "name": m.name, "description": m.description,
                    "_meta": { "orc": orc },
                })
            })
            .collect();
        let mut options = vec![
            json!({
                "id": MODE_CONFIG_ID, "name": "Mode", "description": "Session permission mode",
                "category": "mode", "type": "select", "currentValue": self.mode, "options": modes,
            }),
            json!({
                "id": MODEL_CONFIG_ID, "name": "Model", "description": "AI model to use",
                "category": "model", "type": "select", "currentValue": self.model, "options": models,
            }),
        ];
        if let Some(model) = self.current_model()
            && let Some(effort) = self.effort.as_ref().or(model.default_effort.as_ref())
            && !model.efforts.is_empty()
        {
            let efforts: Vec<Value> = model
                .efforts
                .iter()
                .map(|e| json!({ "value": e, "name": capitalized(e) }))
                .collect();
            options.push(json!({
                "id": EFFORT_CONFIG_ID, "name": "Effort", "description": "How long the model thinks",
                "category": "thought_level", "type": "select", "currentValue": effort, "options": efforts,
            }));
        }
        Value::Array(options)
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        let models = Model::from_page(&json!({ "data": [
            { "id": "big", "model": "big", "displayName": "Big", "description": "", "hidden": false,
              "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "high" }],
              "defaultReasoningEffort": "low" },
            { "id": "small", "model": "small", "displayName": "Small", "description": "", "hidden": false,
              "supportedReasoningEfforts": [{ "reasoningEffort": "low" }], "defaultReasoningEffort": "low" },
            { "id": "secret", "model": "secret", "displayName": "Secret", "hidden": true },
        ] }));
        let opened = json!({
            "model": "big", "reasoningEffort": "high",
            "sandbox": { "type": "workspaceWrite", "writableRoots": ["/extra"], "networkAccess": true },
        });
        Settings::from_thread(&opened, models, Profile::Code)
    }

    #[test]
    fn a_plain_chat_has_no_modes_and_no_environment() {
        let opened = json!({ "model": "big", "sandbox": { "type": "readOnly" } });
        let mut s = Settings::from_thread(&opened, vec![], Profile::Chat);
        for mode in [ACCEPT_EDITS, AUTO, PLAN, BYPASS] {
            assert!(s.set(MODE_CONFIG_ID, mode).is_err());
        }
        let turn = s.turn_params();
        assert_eq!(turn["environments"], json!([]));
        assert_eq!(turn["sandboxPolicy"]["type"], "readOnly");
        assert_eq!(turn["approvalPolicy"], "never");
        assert!(!settings().turn_params().contains_key("environments"));
    }

    #[test]
    fn modes_become_a_sandbox_and_an_approval_policy() {
        let mut s = settings();
        let mut turn = |mode: &str| {
            s.set(MODE_CONFIG_ID, mode).unwrap();
            let p = s.turn_params();
            [
                &p["sandboxPolicy"]["type"],
                &p["approvalPolicy"],
                &p["approvalsReviewer"],
                &p["collaborationMode"]["mode"],
            ]
            .map(|v| v.as_str().unwrap().to_string())
        };
        assert_eq!(turn(DEFAULT), ["readOnly", "on-request", "user", "default"]);
        assert_eq!(
            turn(ACCEPT_EDITS),
            ["workspaceWrite", "on-request", "user", "default"]
        );
        assert_eq!(
            turn(AUTO),
            ["workspaceWrite", "on-request", "auto_review", "default"]
        );
        assert_eq!(turn(PLAN), ["readOnly", "on-request", "user", "plan"]);
        assert_eq!(
            turn(BYPASS),
            ["dangerFullAccess", "never", "user", "default"]
        );
    }

    #[test]
    fn the_users_own_sandbox_settings_are_kept() {
        let mut s = settings();
        s.set(MODE_CONFIG_ID, ACCEPT_EDITS).unwrap();
        let params = s.turn_params();
        assert_eq!(params["sandboxPolicy"]["writableRoots"], json!(["/extra"]));
        assert_eq!(params["sandboxPolicy"]["networkAccess"], true);
    }

    #[test]
    fn a_model_without_the_effort_falls_back_to_its_own() {
        let mut s = settings();
        assert!(s.set(MODEL_CONFIG_ID, "secret").is_err());
        s.set(MODEL_CONFIG_ID, "small").unwrap();
        assert_eq!(s.effort.as_deref(), Some("low"));
        assert!(s.set(EFFORT_CONFIG_ID, "high").is_err());
        assert!(s.set("speed", "fast").is_err());
        let options = s.config_options();
        assert_eq!(options[1]["currentValue"], "small");
        assert_eq!(options[2]["options"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_picked_effort_follows_to_a_model_that_has_it() {
        let models = || {
            Model::from_page(&json!({ "data": [
                { "model": "a", "isDefault": true, "defaultReasoningEffort": "low",
                  "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "high" }] },
                { "model": "b", "defaultReasoningEffort": "medium",
                  "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "medium" }, { "reasoningEffort": "high" }] },
            ] }))
        };
        let opened = json!({ "model": "a", "reasoningEffort": "low" });
        let mut s = Settings::from_thread(&opened, models(), Profile::Code);
        s.set(MODEL_CONFIG_ID, "b").unwrap();
        assert_eq!(s.effort.as_deref(), Some("medium"), "nothing was picked");
        s.set(EFFORT_CONFIG_ID, "high").unwrap();
        s.set(MODEL_CONFIG_ID, "a").unwrap();
        assert_eq!(s.effort.as_deref(), Some("high"));
        let models_meta = |s: &Settings| {
            let options = s.config_options();
            [0, 1].map(|i| options[1]["options"][i]["_meta"]["orc"].clone())
        };
        assert_eq!(
            models_meta(&s),
            [
                json!({ "efforts": ["low", "high"], "defaultEffort": "low", "default": true }),
                json!({ "efforts": ["low", "medium", "high"], "defaultEffort": "medium", "default": false }),
            ]
        );
        // The user's configuration goes first, where a model has the effort.
        let mut mine = models();
        let config = json!({ "model": "b", "model_reasoning_effort": "medium" });
        Model::configured(&mut mine, &config);
        assert_eq!([mine[0].default, mine[1].default], [false, true]);
        let efforts = [0, 1].map(|i| mine[i].default_effort.clone().unwrap());
        assert_eq!(efforts, ["low", "medium"]);
        Model::configured(&mut mine, &json!({ "model": "own" }));
        let defaults: Vec<_> = mine.iter().filter(|m| m.default).map(|m| &m.id).collect();
        assert_eq!(defaults, ["own"], "added, as it is not listed");
    }

    #[test]
    fn an_unlisted_model_is_still_offered() {
        let s = Settings::from_thread(&json!({ "model": "mine" }), vec![], Profile::Code);
        let options = s.config_options();
        assert_eq!(options[1]["options"][0]["value"], "mine");
        assert_eq!(options.as_array().unwrap().len(), 2, "no efforts known");
    }
}
