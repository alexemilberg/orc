import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { DEFAULT_CODE_VIEW, ORCHESTRATE_CODE, buildCodeThemes, codeLineHeight, codeThemeTokens, parseCodeView } from "./code-view";
import { THEMES } from "./theme-palettes";

describe("parseCodeView", () => {
	it("looks like the app when nothing usable is stored", () => {
		for (const raw of [null, "nope", "[]", "3", JSON.stringify({ font: 3, size: "12", theme: "none" })]) expect(parseCodeView(raw)).toEqual(DEFAULT_CODE_VIEW);
	});

	it("keeps good choices and drops the rest one by one", () => {
		expect(parseCodeView(JSON.stringify({ font: "Fira Code", size: 14, theme: "dracula" }))).toEqual({ font: "Fira Code", size: 14, theme: "dracula" });
		expect(parseCodeView(JSON.stringify({ font: 'x", serif; color: red', size: 14 }))).toEqual({ font: null, size: 14, theme: null });
		expect(parseCodeView(JSON.stringify({ font: "Hack", size: 900 }))).toEqual({ font: "Hack", size: 12, theme: null });
	});
});

it("keeps the 20px line at the default size", () => {
	expect(codeLineHeight(12)).toBe(20);
});

describe("code themes", () => {
	const css = readFileSync(new URL("../tokens.css", import.meta.url), "utf8");

	it("has a dark and a light block for every theme", () => {
		const sheet = buildCodeThemes();
		for (const { id } of THEMES) {
			expect(sheet).toContain(`:root [data-code-theme="${id}"] {`);
			expect(sheet).toContain(`:root[data-theme="light"] [data-code-theme="${id}"] {`);
		}
	});

	it("only sets tokens that tokens.css defines", () => {
		expect(Object.keys(codeThemeTokens("dracula", THEMES[1].dark, "dark")).filter((name) => !css.includes(`${name}:`))).toEqual([]);
	});

	it("gives Orchestrate the colours tokens.css has", () => {
		const [dark, light] = css.split(':root[data-theme="light"] {');
		for (const [hue, color] of Object.entries(ORCHESTRATE_CODE.dark)) expect(dark).toContain(`--color-term-${hue}: ${color};`);
		for (const [hue, color] of Object.entries(ORCHESTRATE_CODE.light)) expect(light).toContain(`--color-term-${hue}: ${color};`);
	});
});
