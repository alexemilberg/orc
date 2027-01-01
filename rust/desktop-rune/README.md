# orc on Rune

orc's desktop app drawn natively with [Rune](https://github.com/anomalyco/rune) instead of
Electron: a port of all of [`rust/desktop`](../desktop). It is a trial, released beside the Electron app
for testing (see "Releases" below); the Electron app is still orc.

```bash
cd rust/desktop-rune
cargo run --release
cargo clippy --all-targets -- -D warnings
cargo test
```

A release build uses the installed orc's home (`~/.orc`), a debug build `~/.orc/dev`, and `ORC_HOME`
overrides both. If a daemon already runs there, the app joins it and leaves it running; otherwise it
starts its own (`ORC_BIN`, or the `orcd` beside the app or built in this repository) and stops it on
quit. So **a release build shows your real chats, and a message you send runs the real agent**. To try
it without that, point `ORC_HOME` at a daemon with the scripted agents (see "To try the UI without
spending tokens" in [`rust/README.md`](../README.md)).

Its own settings are in `<home>/rune/`, under the names the Electron app uses in its local storage.
They are not carried over from that app, and neither are board ideas or the tokens of saved servers.

## Layout

`app.rs` holds the one `App` state and the `Feature` hooks each area fills in; `api.rs` and `wire.rs`
talk to daemons; `theme.rs`, `ui.rs` and `icons.rs` are the design system (see `DESIGN.md`). Each area
has a folder: `sidebar`, `projects`, `board`, `chat`, `composer`, `inspector`, `bots`, `schedules`,
`settings`, and `platform` for what Electron's main process did.

A headless picture, optionally after scripted input (Rune's README documents the steps):

```bash
ORC_RUNE_OPEN=board cargo run -- --realtime --snap out.png --at 3 --size 1180x780 --script steps.json
```

`ORC_RUNE_OPEN` (debug builds) is `board`, `schedules`, `mode:chat`, `mode:bots`, `project:<id>` or
`chat:<id>`, with ids as `<daemon>:<id>`, such as `chat:local:demo-1`.

## Releases

Every orc release also publishes this app, with the same version, as a GitHub Release of its own tagged
`orc-rune-v<version>` (`.github/workflows/rune.yml` checks and builds it, `publish.yml` publishes it). If its
build fails, orc is released without it. The app updates itself from those releases only, and the
Electron app only from `orc-v*`.

It installs beside orc, into `%LOCALAPPDATA%\Programs\rune\orc-rune`, with an `orcd` of its own. To build the
installer on Windows:

```bash
(cd rust/desktop && npm ci)                # for its installer library
node rust/desktop-rune/installer/make.mjs  # rust/desktop-rune/out/orc-rune-<version>-windows-x64-setup.exe
```

A build updates itself only when `ORC_RELEASE_REPO=<owner>/<repo>` is set.

## Not done

- Windows only: no Linux build, and it has not been run on macOS or Linux.
- The installer is unsigned.

Rune is pre-release: `Cargo.toml` pins a commit. `assets/` holds Geist and Geist Mono
(OFL, see `assets/GEIST-LICENSE`).
