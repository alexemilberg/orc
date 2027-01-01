# AGENTS.md

## Repo layout

- `rust/`: the product. A Cargo workspace (`rust/crates/*`: `orcd` binary,
  `orc-daemon`, `orc-acp`, `orc-claude`, `orc-codex`, `orc-store`) and the orc desktop app (`rust/desktop`,
  Electron + React + shadcn primitives). `rust/README.md` is the reference for
  phases, API, chat, worktrees, releases, state and process lifecycle.
- `rust/desktop-rune/`: a trial port of the desktop app to Rune (native, no Electron), in
  its own Cargo workspace. Released beside orc as `orc-rune-v<version>`; see its `README.md`.
- `DESIGN.md`: the UI design standard.

## Commands

Rust (from `rust/`):

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Desktop (from `rust/desktop/`, Node 24; run a real `npm ci` in a fresh worktree):

```bash
npm ci
npm run typecheck
npm test                    # vitest: src/**/*.test.ts and scripts/**/*.test.mjs
npm run build:renderer
node ../tools/release/version.mjs check
npm start                   # run orc against a locally built orcd
```

CI is `.github/workflows/test.yml` (daemon on Linux and Windows, desktop app,
server image; its `ci` check sums them up and reports on every pull request).
On main, `.github/workflows/version.yml` bumps the version when there is something
to release, and `.github/workflows/publish.yml` tests, builds and publishes it.

## Coding conventions and hard rules

- **State lives under `~/.orc` only.** The daemon keeps everything under
  `~/.orc` (`ORC_HOME`), never an OS-default app-data location. The desktop
  app pins Electron's `userData` under `~/.orc`; do not remove that override.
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
- **UI work follows `DESIGN.md`.** Build from the shadcn primitives in
  `rust/desktop/src/renderer/components/ui`; tokens are in
  `rust/desktop/src/renderer/tokens.css`.
- **Claude Code is driven by `orcd claude-acp`** (`rust/crates/orc-claude`), our
  own ACP agent over Claude Code's stream-json protocol; no Node adapter ships.
  Test it with `fake-claude`, whose scenarios are recorded-shape stream-json.
- **Codex is driven by `orcd codex-acp`** (`rust/crates/orc-codex`), the same over
  `codex app-server`. Test it with `fake-codex`.
- One PR per feature; conventional commit messages. They decide orc's next
  version (`feat` minor, `fix`/`perf` patch, see
  [Releases](rust/README.md#releases)), so pick the type a user would see, and
  do not bump the version by hand in a feature PR.
