import { describe, expect, it } from "vitest";
import { sends } from "./send-key";

const press = (over: Partial<Parameters<typeof sends>[0]> = {}) => ({ key: "Enter", shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, ...over });

describe("sends", () => {
	it("sends with Enter, and not with Shift or while composing", () => {
		expect(sends(press(), false, "enter", false)).toBe(true);
		expect(sends(press({ shiftKey: true }), false, "enter", false)).toBe(false);
		expect(sends(press(), true, "enter", false)).toBe(false);
		expect(sends(press({ key: "a" }), false, "enter", false)).toBe(false);
	});

	it("leaves Enter for a new line when Ctrl+Enter sends", () => {
		expect(sends(press(), false, "mod-enter", false)).toBe(false);
		expect(sends(press({ ctrlKey: true }), false, "mod-enter", false)).toBe(true);
		expect(sends(press({ metaKey: true }), false, "mod-enter", true)).toBe(true);
		expect(sends(press({ ctrlKey: true }), false, "mod-enter", true)).toBe(false);
	});
});
