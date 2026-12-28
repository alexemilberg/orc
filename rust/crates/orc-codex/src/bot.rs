//! Bots and their background tasks: Codex locked down as for a plain chat
//! (see [`chat`]), with a folder to keep files in ([`files`]), orc's own tools
//! and those of the plugins the user gave the bot.
//!
//! Codex opens web pages on OpenAI's side and asks nobody first. What a bot
//! reads through a plugin could end up in an address, so one that has or had
//! a plugin searches a saved copy of the web instead, which opens no page that
//! is not in it.

use std::path::Path;

use orc_claude::cli::bot_prompt;
use serde_json::{Map, Value, json};

use crate::agent::{ORC_SERVER, servers};
use crate::{chat, files};

/// Before the names of a bot's tool servers in Codex's configuration, where
/// one with the name of a server of the user's own would be mixed with it.
const SERVER_PREFIX: &str = "orc_bot_";

const FILES_PROMPT: &str = "\
Your files: you have a folder of the bot's own, kept between conversations and \
shared by the bot and its tasks. read_file, write_file, edit_file, list_files \
and search_files work there and nowhere else, except that files the user \
attached can be read too; a message that has some ends with their paths. They \
open text and images. Where a file's text is listed beside it (Word, Excel, \
PowerPoint, zip), read that instead; other formats, such as PDF, you cannot \
open, so say so. Keep notes and documents there when they are worth keeping, \
in plain formats such as Markdown, under clear names. The user doesn't see \
that folder in the app, so put what they need in your message. Notes about a \
sandbox, shell or git describe the host app, not something you can use; don't \
bring them up.";

const WEB_PROMPT: &str = "\
You can search the web and open pages. Do so when something depends on recent \
events, facts you are unsure of, prices or documentation, and say where it \
comes from, with Markdown links. If a search or page fails, or you couldn't \
check something, say so. Never invent a source, quote or link.";

const SAVED_WEB_PROMPT: &str = "\
You can search the web and open pages, but only in a saved copy of it: since \
you have had a plugin, no page is fetched for you, so that nothing you read \
through one can leave in an address. The copy can be old and lacks many \
pages. Use it when something depends on facts you are unsure of, prices or \
documentation, say where it comes from, with Markdown links, and say that it \
may be out of date where that matters. If a page isn't there, tell the user \
so and give them the link instead of trying other ways. Never invent a \
source, quote or link, and never put anything you read through a plugin in a \
search or an address.";

/// The name Codex knows the server `name` by.
pub fn server_name(name: &str) -> String {
    format!("{SERVER_PREFIX}{name}")
}

/// The server's own name, given Codex's for it; `None` for one that is not a
/// bot's.
pub fn own_server(server: &str) -> Option<&str> {
    server.strip_prefix(SERVER_PREFIX)
}

/// A bot's fields of `thread/start` and `thread/resume`, given the session's
/// parameters and the user's configuration (`config/read`).
pub fn thread(params: &Value, user: &Value, task: bool) -> Map<String, Value> {
    let orc = &params["_meta"]["orc"];
    let mut config = chat::config(user);
    let mut has_plugins = false;
    for (name, mut server) in servers(params) {
        let ours = name == ORC_SERVER;
        has_plugins |= !ours;
        // A plugin's tool always comes by us, who know which only read.
        server["default_tools_approval_mode"] = json!(if ours { "approve" } else { "prompt" });
        config.insert(format!("mcp_servers.{}", server_name(name)), server);
    }
    let saved = has_plugins || orc["guardPages"] == true;
    config.insert(
        "web_search".into(),
        json!(if saved { "cached" } else { "live" }),
    );
    let prompt = bot_prompt(
        task,
        &[
            FILES_PROMPT,
            if saved { SAVED_WEB_PROMPT } else { WEB_PROMPT },
        ],
        None,
        orc["instructions"].as_str().unwrap_or(""),
    );
    let fields = json!({
        "config": config,
        "sandbox": "read-only",
        "approvalPolicy": approval_policy(),
        "baseInstructions": prompt,
    });
    let Value::Object(fields) = fields else {
        unreachable!("an object");
    };
    fields
}

/// Only a tool server's tools can be asked about; whatever else Codex would
/// ask is refused by itself.
pub fn approval_policy() -> Value {
    json!({ "granular": {
        "sandbox_approval": false, "rules": false, "skill_approval": false,
        "request_permissions": false, "mcp_elicitations": true,
    } })
}

/// Answers a call of one of the bot's own tools, if `tool` is one.
pub async fn call(
    tool: &str,
    arguments: &Value,
    home: &Path,
    attached: Option<&Path>,
) -> Option<Value> {
    if !files::is_file_tool(tool) {
        return None;
    }
    let (tool, arguments) = (tool.to_string(), arguments.clone());
    let (home, attached) = (home.to_path_buf(), attached.map(Path::to_path_buf));
    let work = move || files::call(&tool, &arguments, &home, attached.as_deref());
    let answer = tokio::task::spawn_blocking(work).await;
    Some(answer.unwrap_or_else(|e| chat::tool_answer(Err(format!("The tool failed: {e}")))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(servers: Value, guard: bool) -> Map<String, Value> {
        let params = json!({
            "mcpServers": servers,
            "_meta": { "orc": { "instructions": "Your name is Ada.", "guardPages": guard } },
        });
        let user = json!({ "mcp_servers": { "github": { "command": "x" } } });
        thread(&params, &user, false)
    }

    #[test]
    fn a_bot_searches_a_saved_web_once_it_had_a_plugin() {
        let orc = json!({ "name": "orc", "command": "orcd", "args": [], "env": [] });
        let github = json!({ "name": "github", "command": "orcd", "args": [], "env": [] });
        let web = |servers: Value, guard: bool| {
            let fields = opened(servers, guard);
            let prompt = fields["baseInstructions"].as_str().unwrap();
            let search = fields["config"]["web_search"].as_str().unwrap().to_string();
            assert_eq!(prompt.contains("saved copy"), search == "cached");
            assert!(prompt.ends_with("Your name is Ada."));
            search
        };
        assert_eq!(web(json!([]), false), "live");
        assert_eq!(web(json!([orc]), false), "live");
        assert_eq!(web(json!([orc, github]), false), "cached");
        assert_eq!(web(json!([orc]), true), "cached");
    }

    #[test]
    fn its_servers_are_kept_apart_from_the_users() {
        let server = |name: &str| json!({ "name": name, "command": "orcd", "args": [], "env": [] });
        let fields = opened(json!([server("orc"), server("github")]), false);
        let config = &fields["config"];
        assert_eq!(config["mcp_servers.github.enabled"], false);
        assert!(config["mcp_servers.github"].is_null());
        let mode = |name: &str| {
            let server = &config[format!("mcp_servers.{}", server_name(name))];
            server["default_tools_approval_mode"].clone()
        };
        assert_eq!(
            (mode("orc"), mode("github")),
            (json!("approve"), json!("prompt"))
        );
        assert_eq!(own_server(&server_name("github")), Some("github"));
        assert_eq!(own_server("github"), None);
    }
}
