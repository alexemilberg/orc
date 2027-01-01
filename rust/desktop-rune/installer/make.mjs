#!/usr/bin/env node
// Builds orc-rune's Windows installer, with the release orcd beside the app:
//
//   node rust/desktop-rune/installer/make.mjs
//
// -> rust/desktop-rune/out/orc-rune-<version>-windows-x64-setup.exe and its .blockmap. The version is orc's own
// (rust/Cargo.toml). The app updates itself only when ORC_RELEASE_REPO=<owner>/<repo> is set, as the release
// workflow does (.github/workflows/rune.yml).
//
// It uses the Electron app's installer library, so run `npm ci` in rust/desktop first.

import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { readCargoVersion } from "../../tools/release/version-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const app = resolve(here, "..");
const rust = resolve(app, "..");
const out = join(app, "out");
const files = join(out, "app");

if (process.platform !== "win32") throw new Error("The installer is built on Windows.");
const { build } = createRequire(join(rust, "desktop", "package.json"))("app-builder-lib");
const version = readCargoVersion(readFileSync(join(rust, "Cargo.toml"), "utf8"));

function cargo(cwd, ...args) {
	console.log(`> cargo ${args.join(" ")}`);
	const result = spawnSync("cargo", args, { cwd, stdio: "inherit", windowsHide: true, env: { ...process.env, ORC_VERSION: version } });
	if (result.error) throw result.error;
	if (result.status !== 0) throw new Error(`cargo exited ${result.status}`);
}
cargo(rust, "build", "--release", "--locked", "-p", "orcd", "--bin", "orcd");
cargo(app, "build", "--release", "--locked");

rmSync(out, { recursive: true, force: true });
mkdirSync(files, { recursive: true });
copyFileSync(join(app, "target", "release", "orc-rune.exe"), join(files, "orc-rune.exe"));
copyFileSync(join(rust, "target", "release", "orcd.exe"), join(files, "orcd.exe"));
copyFileSync(join(app, "assets", "GEIST-LICENSE"), join(files, "GEIST-LICENSE"));
// What electron-builder names the app by.
writeFileSync(join(out, "package.json"), JSON.stringify({ name: "orc-rune", version, description: "orc on Rune", author: "orc" }));

await build({
	projectDir: out,
	prepackaged: files,
	win: ["nsis:x64"],
	config: {
		// As in src/platform/mod.rs (`app_id`), or Windows does not tie the running app to its shortcut.
		appId: "dev.orc.desktop.rune",
		productName: "orc-rune",
		directories: { output: out },
		// Nothing here is Electron; electron-builder only insists on a version.
		electronVersion: "0.0.0",
		publish: null,
		win: { executableName: "orc-rune", icon: join(app, "assets", "icon.ico") },
		nsis: {
			oneClick: false,
			perMachine: false,
			// Only an install for all users needs it.
			packElevateHelper: false,
			allowToChangeInstallationDirectory: true,
			createDesktopShortcut: true,
			createStartMenuShortcut: true,
			artifactName: "orc-rune-${version}-windows-x64-setup.${ext}",
			include: join(here, "installer.nsh"),
			// The uninstall registry key. Never change it, or an update installs a second orc-rune beside the first.
			guid: "b950419b-23c0-4011-a99f-92727c5a2c87",
		},
	},
});
