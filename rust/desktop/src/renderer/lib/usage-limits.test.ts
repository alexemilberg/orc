import { describe, expect, it } from "vitest";
import type { AgentAccount } from "../../shared/bridge";
import { formatCountdown, formatResetTime, fullestWindow, limitSeverity, planLabel, roundPercent, usageGroups, usageView } from "./usage-limits";

const NOW = new Date("2026-12-08T13:24:00Z");

function account(over: Partial<AgentAccount> = {}): AgentAccount {
	return { id: "device-claude", provider: "claude", device: true, kind: "subscription", default: true, signedIn: true, loggedIn: true, ...over };
}

describe("limitSeverity", () => {
	it("turns amber from 75% and red once used up", () => {
		expect(limitSeverity(74.9)).toBe("normal");
		expect(limitSeverity(75)).toBe("warn");
		expect(limitSeverity(99)).toBe("warn");
		expect(limitSeverity(100)).toBe("critical");
	});
});

describe("roundPercent", () => {
	it("rounds, clamps, and keeps a sliver above zero visible", () => {
		expect(roundPercent(16.9)).toBe(17);
		expect(roundPercent(0.2)).toBe(1);
		expect(roundPercent(0)).toBe(0);
		expect(roundPercent(140)).toBe(100);
		expect(roundPercent(-3)).toBe(0);
	});
});

describe("formatCountdown", () => {
	it("reads in days, hours or minutes", () => {
		expect(formatCountdown("2026-12-08T18:10:00Z", NOW)).toBe("4h 46m");
		expect(formatCountdown("2026-12-09T23:00:00Z", NOW)).toBe("1d 9h");
		expect(formatCountdown("2026-12-08T13:36:00Z", NOW)).toBe("12m");
	});

	it("is null without a time or once it has passed", () => {
		expect(formatCountdown(undefined, NOW)).toBeNull();
		expect(formatCountdown(null, NOW)).toBeNull();
		expect(formatCountdown("2026-12-08T13:00:00Z", NOW)).toBeNull();
		expect(formatCountdown("not a date", NOW)).toBeNull();
	});
});

describe("formatResetTime", () => {
	it("says today for a reset later the same day, else the weekday", () => {
		const later = new Date(NOW.getTime() + 60 * 60_000).toISOString();
		expect(formatResetTime(later, NOW, "en-GB")).toMatch(/^today \d\d:\d\d$/);
		const nextWeek = new Date(NOW.getTime() + 3 * 86_400_000).toISOString();
		expect(formatResetTime(nextWeek, NOW, "en-GB")).toMatch(/^[A-Z][a-z]{2} \d\d:\d\d$/);
	});
});

describe("planLabel", () => {
	it("capitalises the plan", () => {
		expect(planLabel("pro")).toBe("Pro");
		expect(planLabel("max")).toBe("Max");
		expect(planLabel("")).toBeNull();
		expect(planLabel(undefined)).toBeNull();
	});
});

describe("usageView", () => {
	it("is loading until the first answer", () => {
		expect(usageView(null, null)).toEqual({ kind: "loading" });
	});

	it("says so when the daemon could not be asked", () => {
		expect(usageView(null, "boom")).toEqual({ kind: "message", text: "Usage unavailable", detail: "boom" });
	});

	it("lists the session first, then the week, then model weeks", () => {
		const view = usageView(
			account({
				plan: "max",
				limits: {
					fetchedAt: NOW.toISOString(),
					windows: [
						{ id: "seven_day_opus", label: "Weekly · Opus", usedPercent: 3 },
						{ id: "seven_day", label: "Weekly", usedPercent: 62 },
						{ id: "five_hour", label: "Session (5h)", usedPercent: 17 },
					],
				},
			}),
			null,
		);
		expect(view.kind).toBe("limits");
		if (view.kind !== "limits") return;
		expect(view.windows.map((w) => w.id)).toEqual(["five_hour", "seven_day", "seven_day_opus"]);
		expect(view.plan).toBe("Max");
		expect(view.stale).toBeUndefined();
	});

	it("keeps an old reading and says why it is not newer", () => {
		const view = usageView(
			account({ problem: "renewing", problemKind: "unavailable", limits: { fetchedAt: NOW.toISOString(), windows: [{ id: "five_hour", label: "Session (5h)", usedPercent: 5 }] } }),
			null,
		);
		expect(view).toMatchObject({ kind: "limits", stale: "renewing" });
	});

	it("explains a missing CLI, a signed-out login and a failed read", () => {
		expect(usageView(account({ signedIn: false, problem: "not installed", problemKind: "cli_missing" }), null)).toMatchObject({ text: "Claude Code is not installed" });
		expect(usageView(account({ signedIn: false, problemKind: "other_login" }), null)).toMatchObject({ text: "Sign in to Claude Code to see limits" });
		expect(usageView(account({ problem: "timed out", problemKind: "unavailable" }), null)).toMatchObject({ text: "Limits unavailable", detail: "timed out" });
		expect(usageView(account({ limits: { fetchedAt: NOW.toISOString(), windows: [] } }), null)).toMatchObject({ text: "No usage limits on this plan" });
	});
});

describe("usageGroups", () => {
	const limits = { fetchedAt: NOW.toISOString(), windows: [{ id: "primary", label: "Weekly", usedPercent: 5 }] };
	const codex = (extra: Partial<AgentAccount> = {}) => account({ id: "device-codex", provider: "codex", plan: "plus", limits, ...extra });

	it("shows every agent that is signed in, by name and plan", () => {
		const groups = usageGroups([account({ plan: "pro", limits }), codex()], null);
		expect(groups.map((g) => g.name)).toEqual(["Claude Pro", "Codex Plus"]);
	});

	it("leaves out the ones that are not", () => {
		expect(usageGroups([account({ limits }), codex({ signedIn: false })], null).map((g) => g.provider)).toEqual(["claude"]);
		expect(usageGroups([account({ signedIn: false }), codex()], null).map((g) => g.provider)).toEqual(["codex"]);
	});

	it("keeps one that could not be read, and says so", () => {
		const failed = account({ signedIn: false, problem: "timed out", problemKind: "unavailable" });
		expect(usageGroups([failed, codex()], null)).toMatchObject([{ name: "Claude", view: { text: "Limits unavailable", detail: "timed out" } }, { name: "Codex Plus" }]);
		const missing = account({ signedIn: false, problem: "not found", problemKind: "cli_missing" });
		expect(usageGroups([missing, codex()], null)[0].view).toMatchObject({ text: "Claude Code is not installed" });
	});

	it("falls back to Claude's message when nobody is signed in", () => {
		expect(usageGroups([account({ signedIn: false }), codex({ signedIn: false })], null)).toMatchObject([{ name: "Claude", view: { text: "Sign in to Claude Code to see limits" } }]);
		expect(usageGroups(null, null)).toMatchObject([{ view: { kind: "loading" } }]);
	});
});

describe("fullestWindow", () => {
	it("picks the limit closest to running out, the first on a tie", () => {
		const windows = [
			{ id: "five_hour", label: "Session (5h)", usedPercent: 40 },
			{ id: "seven_day", label: "Weekly", usedPercent: 82 },
			{ id: "seven_day_opus", label: "Opus", usedPercent: 82 },
		];
		expect(fullestWindow(windows)?.id).toBe("seven_day");
		expect(fullestWindow([])).toBeNull();
	});
});
