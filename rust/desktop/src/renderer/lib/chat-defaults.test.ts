import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatModel, PermissionModeChoice } from "../../shared/bridge";
import { BUILT_IN_DEFAULTS, CHAT_DEFAULTS_KEY, defaultSettingsFor, defaultSkipped, firstHarness, firstPlainHarness, isBuiltIn, newChatSettings, parseChatDefaults, readChatDefaults, setChatDefaults, withAgentDefaults } from "./chat-defaults";
import { FALLBACK_PERMISSION_MODES } from "./composer-settings";

const GROK: PermissionModeChoice[] = [
	{ approvalMode: "default", planMode: false, name: "Manual" },
	{ approvalMode: "auto", planMode: false, name: "Auto" },
	{ approvalMode: "bypass-permissions", planMode: false, name: "Bypass" },
];

const MODELS: ChatModel[] = [
	{ id: "big", displayName: "Big", default: true, efforts: ["low", "high"], defaultEffort: "low" },
	{ id: "small", displayName: "Small", default: false, efforts: ["low"] },
];

describe("the default agent", () => {
	it("is the project's, else the chosen one, else Claude Code", () => {
		const codex = { ...BUILT_IN_DEFAULTS, harness: "codex" };
		expect(firstHarness(BUILT_IN_DEFAULTS)).toBe("claude-code");
		expect(firstHarness(codex)).toBe("codex");
		expect(firstHarness(codex, "opencode")).toBe("opencode");
		expect(firstHarness(codex, "from-a-newer-orc")).toBe("codex");
	});

	it("runs plain chats only where it can", () => {
		expect(firstPlainHarness({ ...BUILT_IN_DEFAULTS, harness: "codex" })).toBe("codex");
		expect(firstPlainHarness({ ...BUILT_IN_DEFAULTS, harness: "cursor" })).toBe("claude-code");
	});

	it("is stored with each agent's model and effort, without what is malformed", () => {
		const stored = { approvalMode: "auto", planMode: false, harness: "codex", agents: { codex: { model: "small", effort: 3 }, nobody: { model: "x" }, grok: {} } };
		expect(parseChatDefaults(JSON.stringify(stored))).toEqual({ approvalMode: "auto", planMode: false, harness: "codex", agents: { codex: { model: "small" } } });
		expect(parseChatDefaults(JSON.stringify({ harness: "nobody", agents: 1 }))).toEqual(BUILT_IN_DEFAULTS);
	});
});

describe("withAgentDefaults", () => {
	const defaults = { ...BUILT_IN_DEFAULTS, agents: { codex: { model: "big", effort: "high" } } };

	it("applies the agent's own, once its models are known", () => {
		expect(withAgentDefaults(defaults, "codex", {}, MODELS)).toEqual({ model: "big", reasoningEffort: "high" });
		expect(withAgentDefaults(defaults, "codex", {}, null)).toEqual({});
		expect(withAgentDefaults(defaults, "claude-code", {}, MODELS)).toEqual({});
		expect(isBuiltIn(defaults, "codex")).toBe(false);
		expect(isBuiltIn(defaults, "claude-code")).toBe(true);
	});

	it("puts picks over them, and leaves out an effort the picked model lacks", () => {
		expect(withAgentDefaults(defaults, "codex", { model: "small" }, MODELS)).toEqual({ model: "small" });
		expect(withAgentDefaults(defaults, "codex", { reasoningEffort: "default" }, MODELS)).toEqual({ model: "big", reasoningEffort: "default" });
	});

	it("drops a model the agent no longer offers", () => {
		expect(withAgentDefaults({ ...BUILT_IN_DEFAULTS, agents: { codex: { model: "gone", effort: "low" } } }, "codex", {}, MODELS)).toEqual({ reasoningEffort: "low" });
	});
});

describe("parseChatDefaults", () => {
	it("asks for approval, out of plan mode, when nothing is stored", () => {
		expect(parseChatDefaults(null)).toEqual(BUILT_IN_DEFAULTS);
		expect(parseChatDefaults("not json")).toEqual(BUILT_IN_DEFAULTS);
		expect(parseChatDefaults("[]")).toEqual(BUILT_IN_DEFAULTS);
	});

	it("keeps a known approval mode and the plan switch", () => {
		expect(parseChatDefaults(JSON.stringify({ approvalMode: "accept-edits", planMode: true }))).toEqual({ approvalMode: "accept-edits", planMode: true });
	});

	it("drops an approval mode it does not know", () => {
		expect(parseChatDefaults(JSON.stringify({ approvalMode: "dontAsk", planMode: "yes" }))).toEqual(BUILT_IN_DEFAULTS);
	});

	it("reads from storage, and survives storage that throws", () => {
		const stored = JSON.stringify({ approvalMode: "auto", planMode: false });
		expect(readChatDefaults({ getItem: (key) => (key === CHAT_DEFAULTS_KEY ? stored : null) })).toEqual({ approvalMode: "auto", planMode: false });
		expect(
			readChatDefaults({
				getItem: () => {
					throw new Error("denied");
				},
			}),
		).toEqual(BUILT_IN_DEFAULTS);
	});
});

describe("newChatSettings", () => {
	const BOTH = { approvalMode: "accept-edits", planMode: true } as const;
	// Claude Code's modes, as the daemon reports them.
	const CLAUDE = FALLBACK_PERMISSION_MODES;

	it("applies no default until the agent has reported its modes", () => {
		expect(newChatSettings(BOTH, {}, null)).toEqual({});
		expect(newChatSettings(BOTH, {}, undefined)).toEqual({});
		// An agent reporting none says nothing of what it offers: Claude Code's fallback must not vouch for it.
		expect(newChatSettings(BOTH, {}, [])).toEqual({});
	});

	it("sends picks as made until the agent's modes are known", () => {
		expect(newChatSettings(BOTH, { planMode: true, approvalMode: "default" }, null)).toEqual({ planMode: true, approvalMode: "default" });
	});

	it("leaves the agent's default alone", () => {
		expect(newChatSettings(BUILT_IN_DEFAULTS, {}, CLAUDE)).toEqual({});
	});

	it("applies what the agent offers", () => {
		expect(newChatSettings(BOTH, {}, CLAUDE)).toEqual({ approvalMode: "accept-edits", planMode: true });
		expect(newChatSettings({ approvalMode: "auto", planMode: false }, {}, GROK)).toEqual({ approvalMode: "auto" });
	});

	it("drops what the agent does not offer", () => {
		expect(newChatSettings(BOTH, {}, GROK)).toEqual({});
		expect(newChatSettings({ approvalMode: "auto", planMode: true }, {}, CLAUDE)).toEqual({ planMode: true });
	});

	it("puts picks over the defaults", () => {
		expect(newChatSettings(BOTH, { approvalMode: "bypass-permissions", planMode: false }, CLAUDE)).toEqual({ approvalMode: "bypass-permissions", planMode: false });
		expect(newChatSettings(BOTH, { model: "opus" }, CLAUDE)).toEqual({ model: "opus", approvalMode: "accept-edits", planMode: true });
	});

	it("drops a pick the agent turns out not to offer", () => {
		// Picked from the fallback menu while Grok's modes were loading.
		expect(newChatSettings(BUILT_IN_DEFAULTS, { approvalMode: "accept-edits", planMode: true, model: "grok-4" }, GROK)).toEqual({ model: "grok-4" });
		expect(newChatSettings(BUILT_IN_DEFAULTS, { approvalMode: "default", planMode: false }, GROK)).toEqual({ approvalMode: "default", planMode: false });
	});
});

describe("setChatDefaults", () => {
	afterEach(() => vi.unstubAllGlobals());

	it("keeps another window's change to the other field", () => {
		const items = new Map<string, string>();
		vi.stubGlobal("window", {
			localStorage: { getItem: (k: string) => items.get(k) ?? null, setItem: (k: string, v: string) => items.set(k, v) },
			addEventListener: () => {},
			removeEventListener: () => {},
		});
		setChatDefaults({ approvalMode: "accept-edits" });
		// Another window turns plan mode on; this one has not heard.
		items.set(CHAT_DEFAULTS_KEY, JSON.stringify({ approvalMode: "accept-edits", planMode: true }));
		setChatDefaults({ approvalMode: "auto" });
		expect(parseChatDefaults(items.get(CHAT_DEFAULTS_KEY) ?? null)).toEqual({ approvalMode: "auto", planMode: true });
	});

	it("builds on a change storage refused, once it saves again", () => {
		const items = new Map<string, string>([[CHAT_DEFAULTS_KEY, JSON.stringify({ approvalMode: "default", planMode: false })]]);
		let full = true;
		vi.stubGlobal("window", {
			localStorage: {
				getItem: (k: string) => items.get(k) ?? null,
				setItem: (k: string, v: string) => {
					if (full) throw new Error("quota");
					items.set(k, v);
				},
			},
			addEventListener: () => {},
			removeEventListener: () => {},
		});
		setChatDefaults({ planMode: true });
		full = false;
		setChatDefaults({ approvalMode: "auto" });
		expect(parseChatDefaults(items.get(CHAT_DEFAULTS_KEY) ?? null)).toEqual({ approvalMode: "auto", planMode: true });
	});
});

describe("defaultSkipped", () => {
	const SET = { approvalMode: "accept-edits", planMode: false } as const;

	it("says nothing with no default set, or before the read has answered", () => {
		expect(defaultSkipped(BUILT_IN_DEFAULTS, null, true)).toBe(false);
		expect(defaultSkipped(SET, null, false)).toBe(false);
	});

	it("says so when the agent's modes are missing or empty once answered", () => {
		expect(defaultSkipped(SET, null, true)).toBe(true);
		expect(defaultSkipped(SET, [], true)).toBe(true);
		expect(defaultSkipped(SET, FALLBACK_PERMISSION_MODES, true)).toBe(false);
	});
});

describe("defaultSettingsFor", () => {
	const SET = { approvalMode: "accept-edits", planMode: true } as const;
	const CATALOG = { models: MODELS, permissionModes: FALLBACK_PERMISSION_MODES };

	it("waits for the models when only a model is set", async () => {
		const defaults = { ...BUILT_IN_DEFAULTS, agents: { codex: { model: "small" } } };
		expect(await defaultSettingsFor(defaults, "codex", async () => CATALOG)).toEqual({ model: "small" });
		expect(await defaultSettingsFor(defaults, "claude-code", () => Promise.reject(new Error("not read")))).toEqual({});
	});

	it("does not read the agent's modes with no default set", async () => {
		const read = vi.fn(async () => CATALOG);
		expect(await defaultSettingsFor(BUILT_IN_DEFAULTS, "claude-code", read)).toEqual({});
		expect(read).not.toHaveBeenCalled();
	});

	it("fits the default to the agent's modes", async () => {
		expect(await defaultSettingsFor(SET, "claude-code", async () => CATALOG)).toEqual({ approvalMode: "accept-edits", planMode: true });
		expect(await defaultSettingsFor(SET, "grok", async () => ({ models: [], permissionModes: GROK }))).toEqual({});
	});

	it("starts without the default when the read fails", async () => {
		expect(await defaultSettingsFor(SET, "claude-code", async () => null)).toEqual({});
		expect(await defaultSettingsFor(SET, "claude-code", () => Promise.reject(new Error("offline")))).toEqual({});
	});

	it("stops waiting for a slow read", async () => {
		vi.useFakeTimers();
		try {
			const result = defaultSettingsFor(SET, "claude-code", () => new Promise(() => {}), 100);
			await vi.advanceTimersByTimeAsync(100);
			expect(await result).toEqual({});
		} finally {
			vi.useRealTimers();
		}
	});
});
