# orc

orc is an independent desktop app for supervising AI coding agents: projects,
chats with Claude Code over the Agent Client Protocol, a git worktree per chat.
The `orcd` daemon is written in Rust, and a native app drawn with
[Rune](https://github.com/anomalyco/rune) drives it.

It began as a fork of [Agent Orchestrator](https://github.com/OrchestratorInc/agent-orchestrator)
and has since been written from scratch in Rust. Some styling and API
conventions come from that project (Apache-2.0).

Everything lives in [`rust/`](rust/); [`rust/README.md`](rust/README.md) covers
the phases, the API, running it, releases and where state lives.

| Path | What it is |
| --- | --- |
| `rust/crates` | The `orcd` daemon and its libraries (ACP client, SQLite store) |
| `rust/desktop-rune` | orc, the desktop app |
| `rust/tools` | Release versioning and the db-flow dev tool |
| `DESIGN.md` | The design standard the desktop UI follows |

## Getting started

```bash
cd rust
cargo build                              # the orcd daemon
cd desktop-rune && cargo run             # the app, with a home of its own (~/.orc/dev)
```

The app runs on Windows. Its installer is published as `orc-rune-v<version>`
GitHub releases (see [Releases](rust/README.md#releases)).

## The old app

orc was first developed in a fork of OrchestratorInc/agent-orchestrator with
Forgejo/Gitea support added. That Go backend and Electron app are no longer
developed. The fork's repository keeps their history, along with orc's pull
requests from before it moved here, so `#123` in an older commit message means
a pull request there. The last commit that still contained the old app is
[`5d2708674c`](https://github.com/alexemilberg/agent-orchestrator-forgejo/tree/5d2708674cdd97df5e72d555bc5ff77d895b851c).

## License

Apache-2.0, see [LICENSE](LICENSE).
