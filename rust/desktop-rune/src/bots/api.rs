//! The daemon's calls about bots (`lib/api.ts`). Talking to one goes through the calls for chats.

use serde_json::{Value, json};

use super::model::{Bot, BotTask, Grant, Memory, Plugin, list};
use crate::api::{Api, ApiError, ApiResult, enc, parse};
use crate::composer::{Choice, harness_name};
use crate::wire::{qualify, split_id};

fn qualified(daemon: &str, bot: Bot) -> Bot {
    Bot { id: qualify(daemon, &bot.id), session: bot.session.qualified(daemon), ..bot }
}

impl Api {
    /// A call about one bot; `rest` follows its own path.
    fn bot(&self, bot: &str, method: &str, rest: &str, body: Option<&Value>) -> ApiResult<Value> {
        let (daemon, id) = split_id(bot);
        self.call(daemon, method, &format!("/api/v1/bots/{}{rest}", enc(id)), body)
    }

    /// Every bot on a daemon. One from before bots answers 404.
    pub fn bots(&self, daemon: &str) -> ApiResult<Vec<Bot>> {
        let bots: Vec<Bot> = list(self.call(daemon, "GET", "/api/v1/bots", None)?, "bots")?;
        Ok(bots.into_iter().map(|b| qualified(daemon, b)).collect())
    }

    /// Makes a bot on the daemon's computer, where it lives. `fields` are its name, role, instructions, colour and shape.
    pub fn create_bot(&self, daemon: &str, mut fields: Value, run: &Choice) -> ApiResult<Bot> {
        // An older daemon would make a Claude Code bot of it without a word.
        if run.harness != "claude-code" && !self.daemon_details(daemon)?.features.is_some_and(|f| f.iter().any(|f| f == "botHarness")) {
            let agent = harness_name(&run.harness);
            return Err(ApiError {
                status: 501,
                ..ApiError::new("NOT_SUPPORTED", format!("This server's orc is too old for a bot on {agent}. Update it, or pick Claude Code."))
            });
        }
        fields["harness"] = json!(run.harness);
        if let Some(model) = run.model.as_ref().filter(|m| !m.is_empty()) {
            fields["model"] = json!(model);
        }
        if let Some(effort) = run.effort.as_ref().filter(|e| !e.is_empty() && *e != "default") {
            fields["effort"] = json!(effort);
        }
        let bot = parse(self.call(daemon, "POST", "/api/v1/bots", Some(&fields))?["bot"].take())?;
        Ok(qualified(daemon, bot))
    }

    /// Changes some of its fields, `pinned`, or `readSequence`: the last item of its conversation the user has seen.
    pub fn update_bot(&self, bot: &str, changes: &Value) -> ApiResult<()> {
        self.bot(bot, "PATCH", "", Some(changes)).map(drop)
    }

    /// Ends the bot and its tasks, and removes its files.
    pub fn delete_bot(&self, bot: &str) -> ApiResult<()> {
        self.bot(bot, "DELETE", "", None).map(drop)
    }

    /// The bot's tasks, oldest first.
    pub fn bot_tasks(&self, bot: &str) -> ApiResult<Vec<BotTask>> {
        let daemon = split_id(bot).0;
        let mut tasks: Vec<BotTask> = list(self.bot(bot, "GET", "/tasks", None)?, "tasks")?;
        tasks.reverse();
        for t in &mut tasks {
            t.id = qualify(daemon, &t.id);
            t.bot_id = qualify(daemon, &t.bot_id);
            t.routine_id = t.routine_id.take().map(|id| qualify(daemon, &id));
        }
        Ok(tasks)
    }

    pub fn stop_bot_task(&self, bot: &str, task: &str) -> ApiResult<()> {
        self.bot(bot, "POST", &format!("/tasks/{}/stop", enc(split_id(task).1)), None).map(drop)
    }

    /// Every plugin there is, and what this bot has of each.
    pub fn bot_plugins(&self, bot: &str) -> ApiResult<Vec<Plugin>> {
        list(self.bot(bot, "GET", "/plugins", None)?, "plugins")
    }

    /// Gives the bot a plugin, or changes the settings of one it has.
    pub fn put_bot_plugin(&self, bot: &str, plugin: &str, settings: &Value) -> ApiResult<()> {
        self.bot(bot, "PUT", &format!("/plugins/{}", enc(plugin)), Some(&json!({ "settings": settings }))).map(drop)
    }

    pub fn delete_bot_plugin(&self, bot: &str, plugin: &str) -> ApiResult<()> {
        self.bot(bot, "DELETE", &format!("/plugins/{}", enc(plugin)), None).map(drop)
    }

    /// What the bot and its tasks may do without asking.
    pub fn bot_grants(&self, bot: &str) -> ApiResult<Vec<Grant>> {
        list(self.bot(bot, "GET", "/grants", None)?, "grants")
    }

    pub fn revoke_bot_grant(&self, bot: &str, tool: &str) -> ApiResult<()> {
        self.bot(bot, "DELETE", &format!("/grants/{}", enc(tool)), None).map(drop)
    }

    /// What the bot remembers, oldest first.
    pub fn bot_memories(&self, bot: &str) -> ApiResult<Vec<Memory>> {
        list(self.bot(bot, "GET", "/memories", None)?, "memories")
    }

    pub fn add_bot_memory(&self, bot: &str, text: &str) -> ApiResult<()> {
        self.bot(bot, "POST", "/memories", Some(&json!({ "text": text }))).map(drop)
    }

    pub fn update_bot_memory(&self, bot: &str, memory: i64, text: &str) -> ApiResult<()> {
        self.bot(bot, "PATCH", &format!("/memories/{memory}"), Some(&json!({ "text": text }))).map(drop)
    }

    pub fn delete_bot_memory(&self, bot: &str, memory: i64) -> ApiResult<()> {
        self.bot(bot, "DELETE", &format!("/memories/{memory}"), None).map(drop)
    }
}
