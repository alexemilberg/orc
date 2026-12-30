# CLAUDE.md

Read and follow [`AGENTS.md`](AGENTS.md) for repository layout, commands,
coding conventions, and hard rules. The product is in `rust/`.

## App state lives under `~/.orc` only

All of orc's state, the `orcd` daemon's home (`~/.orc`, overridable via
`ORC_HOME`), its run file, worktrees, and the Electron app's `userData`
(Chromium cache, cookies, local/session storage, crash dumps), must resolve
under `~/.orc`. Never write state to `~/Library/Application Support`,
`%APPDATA%` or any other OS-default app-data location. `rust/desktop/src/main.ts`
pins Electron's `userData` under `~/.orc`; do not remove that override.

## Design system

Read [`DESIGN.md`](DESIGN.md) before making any visual or UI decision. Its
reference files are in the old app's repository, which it links to. Build new UI from the
shadcn primitives in `rust/desktop/src/renderer/components/ui` where a
component fits.
