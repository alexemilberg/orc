import { describe, expect, it } from "vitest";
import { parseAppSettings } from "./app-settings";

describe("parseAppSettings", () => {
	it("keeps the defaults for anything missing or malformed", () => {
		for (const raw of [null, "x", {}, { zoom: 7, autoUpdate: "no" }, { zoom: "110" }]) expect(parseAppSettings(raw)).toEqual({ autoUpdate: true });
	});

	it("puts a change on top of what is set", () => {
		expect(parseAppSettings({ autoUpdate: false }, { zoom: 125, autoUpdate: true })).toEqual({ zoom: 125, autoUpdate: false });
		expect(parseAppSettings({ zoom: 90 }, { zoom: 125, autoUpdate: false })).toEqual({ zoom: 90, autoUpdate: false });
	});
});
