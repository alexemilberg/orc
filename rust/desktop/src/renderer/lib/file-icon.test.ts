import { describe, expect, it } from "vitest";
import { fileIconName } from "./file-icon";
import { FILE_ICONS, ICON_BY_EXTENSION, ICON_BY_NAME } from "./file-icon-data";

describe("fileIconName", () => {
	it.each([
		["src/lib.rs", "rust"],
		["Cargo.toml", "rust"],
		["a/tsconfig.toml", "text"],
		["src/App.tsx", "react"],
		["src/a.ts", "typescript"],
		["src/a.test.ts", "typescript-test"],
		["docs/CLAUDE.md", "claude"],
		["package.json", "npm"],
		[".gitignore", "git"],
		["my.notes.md", "markdown"],
		["LICENSE", "default"],
		["a.constructor", "default"],
		["constructor", "default"],
	])("%s: %s", (path, icon) => expect(fileIconName(path)).toBe(icon));

	it("only names icons there are", () => {
		for (const icon of [...Object.values(ICON_BY_NAME), ...Object.values(ICON_BY_EXTENSION), "default", "folder", "folder-open"]) {
			expect(FILE_ICONS[icon]?.paths.length, icon).toBeGreaterThan(0);
		}
	});
});
