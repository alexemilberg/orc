# orc

orc is an independent desktop app for supervising AI coding agents: projects,
chats with Claude Code over the Agent Client Protocol, a git worktree per chat.
The `orcd` daemon is written in Rust, and a slim Electron + React app drives it.

It began as a fork of [Agent Orchestrator](https://github.com/OrchestratorInc/agent-orchestrator)
and has since been written from scratch in Rust and React. Some styling, UI
components and API conventions come from that project (Apache-2.0).

Everything lives in [`rust/`](rust/); [`rust/README.md`](rust/README.md) covers
the phases, the API, running it, releases and where state lives.

| Path | What it is |
| --- | --- |
| `rust/crates` | The `orcd` daemon and its libraries (ACP client, SQLite store) |
| `rust/desktop` | orc, the Electron + React desktop app |
| `rust/tools` | Release versioning and the db-flow dev tool |
| `legacy/agent-orchestrator` | The old Go + Electron app, for reference only (a submodule, see below) |
| `DESIGN.md` | The design standard the desktop UI follows |

## Getting started

```bash
cd rust
cargo build                              # the orcd daemon
npm ci --prefix desktop && npm start --prefix desktop
```

Releases are Windows zips published as `orc-v<version>` GitHub releases (see
[Releases](rust/README.md#releases)).

## The old app (`legacy/agent-orchestrator`)

orc was first developed in a fork of OrchestratorInc/agent-orchestrator with
Forgejo/Gitea support added. That Go backend and Electron app are no longer
developed. The fork's repository keeps their history, along with orc's pull
requests from before it moved here, so `#123` in an older commit message means
a pull request there. The old app is a submodule pinned to `5d2708674c`, the
last commit that still contained it, so it can be read for inspiration. It is
not fetched by default:

```bash
git submodule update --init legacy/agent-orchestrator   # shallow: just that commit
git submodule deinit legacy/agent-orchestrator          # drop the checkout again
```

Treat it as read-only.

## License

Apache-2.0, see [LICENSE](LICENSE).
