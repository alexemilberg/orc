# CLAUDE.md

Read and follow [`AGENTS.md`](AGENTS.md) for repository layout, commands,
coding conventions, and hard rules. The product is in `rust/`.

## App state lives under `~/.orc` only

All of orc's state, the `orcd` daemon's home (`~/.orc`, overridable via
`ORC_HOME`), its run file, worktrees, and the desktop app's settings and
downloaded updates, must resolve under `~/.orc`. Never write state to `~/Library/Application Support`,
`%APPDATA%` or any other OS-default app-data location. The desktop app's own
folder is `app_dir` in `rust/desktop-rune/src/prefs.rs`. The one exception is the
tokens of saved servers, which are in the system's credential store.

## Design system

Read [`DESIGN.md`](DESIGN.md) before making any visual or UI decision. Its
reference files are in the old app's repository, which it links to. Build new UI from
the components in `rust/desktop-rune/src/ui.rs` and rune-kit where one fits.
