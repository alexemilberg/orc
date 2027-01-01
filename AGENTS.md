# AGENTS.md

## Repo layout

- `rust/`: the product. A Cargo workspace (`rust/crates/*`: `orcd` binary,
  `orc-daemon`, `orc-acp`, `orc-claude`, `orc-codex`, `orc-store`) and the orc desktop app
  (`rust/desktop-rune`). `rust/README.md` is the reference for
  phases, API, chat, worktrees, releases, state and process lifecycle.
- `rust/desktop-rune/`: the desktop app, drawn natively with Rune, in its own Cargo
  workspace. Released as `orc-rune-v<version>`; see its `README.md`.
- `DESIGN.md`: the UI design standard.

## Commands

Rust (from `rust/`):

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Desktop (from `rust/desktop-rune/`):

```bash
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo run                   # run orc against a locally built orcd
```

Version (Node 24): `node rust/tools/release/version.mjs check`.

CI is `.github/workflows/test.yml` (daemon on Linux and Windows, version,
server image; its `ci` check sums them up and reports on every pull request) and
`.github/workflows/rune.yml` (the desktop app, when a pull request changes it).
On main, `.github/workflows/version.yml` bumps the version when there is something
to release, and `.github/workflows/publish.yml` tests, builds and publishes it.

## Coding conventions and hard rules

- **State lives under `~/.orc` only.** The daemon keeps everything under
  `~/.orc` (`ORC_HOME`), never an OS-default app-data location. The desktop
  app keeps its own in `~/.orc/rune` (`app_dir` in `src/prefs.rs`).
- **API compatibility.** Endpoints use the old Go daemon's paths and JSON
  shapes ([`openapi.yaml`](https://github.com/alexemilberg/agent-orchestrator-forgejo/blob/5d2708674cdd97df5e72d555bc5ff77d895b851c/backend/internal/httpd/apispec/openapi.yaml)),
  including the error envelope, but orc's own names: the event stream's
  header is `X-Orc-Event-After`. Endpoints that exist only here are listed in
  `rust/README.md`.
- **Use the scripted agent for tests and demos.** `fake-acp-agent`
  (`ORC_CLAUDE_ACP_COMMAND`) costs nothing, and so do `fake-claude`
  (`ORC_CLAUDE_EXECUTABLE`) and `fake-codex` (`ORC_CODEX_EXECUTABLE`) for our own
  drivers; a check against real Claude Code or Codex spends the user's tokens, so
  keep it to one tiny no-tools prompt.
- **UI work follows `DESIGN.md`.** Build from the components in
  `rust/desktop-rune/src/ui.rs` and from rune-kit; tokens are in
  `rust/desktop-rune/src/theme.rs`.
- **Claude Code is driven by `orcd claude-acp`** (`rust/crates/orc-claude`), our
  own ACP agent over Claude Code's stream-json protocol; no Node adapter ships.
  Test it with `fake-claude`, whose scenarios are recorded-shape stream-json.
- **Codex is driven by `orcd codex-acp`** (`rust/crates/orc-codex`), the same over
  `codex app-server`. Test it with `fake-codex`.
- One PR per feature; conventional commit messages. They decide orc's next
  version (`feat` minor, `fix`/`perf` patch, see
  [Releases](rust/README.md#releases)), so pick the type a user would see, and
  do not bump the version by hand in a feature PR.
