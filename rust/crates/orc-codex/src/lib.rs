//! An Agent Client Protocol (ACP) agent for Codex, built on `codex
//! app-server`, the protocol OpenAI's own editor extensions use. Codex speaks
//! no ACP itself, so this stands between it and the daemon.
//!
//! Run it with `orcd codex-acp`: ACP on stdin and stdout, Codex's stderr
//! passed through on stderr. Codex is `CODEX_EXECUTABLE`, else `codex` on
//! `PATH`; its login and configuration are the user's own.
//!
//! - [`rpc`]: newline-delimited JSON-RPC, spoken on both sides;
//! - [`app_server`]: one `codex app-server` process;
//! - [`settings`]: the permission modes, models and reasoning efforts;
//! - [`chat`]: plain chats, without the coding tools;
//! - [`bot`]: bots and their tasks, with [`files`] for tools of their own;
//! - [`convert`]: Codex's items as ACP `session/update`s;
//! - [`agent`]: the ACP side, with approvals, questions and plan mode.

pub mod agent;
pub mod app_server;
pub mod bot;
pub mod chat;
pub mod convert;
pub mod files;
mod helpers;
pub mod rpc;
pub mod settings;

pub use agent::{Config, run};

/// Serves ACP on this process's stdin and stdout.
pub async fn run_stdio() -> std::io::Result<()> {
    run(tokio::io::stdin(), tokio::io::stdout(), Config::from_env()).await
}

/// What a conversation is for (`_meta.orc.profile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// A coding chat: Codex as it is.
    Code,
    /// A plain chat, without coding tools (see [`chat`]).
    Chat,
    /// A bot, and a background task of one (see [`bot`]).
    Bot,
    BotTask,
}

impl Profile {
    pub fn is_bot(self) -> bool {
        matches!(self, Self::Bot | Self::BotTask)
    }
}
