import { describe, expect, it } from "vitest";
import type { SessionPull } from "../../shared/bridge";
import { nextDue, noteStopped, type Asked } from "./pull-refresh";

const pull = (state: SessionPull["state"]): SessionPull => ({
	url: "https://github.com/acme/app/pull/7",
	number: 7,
	state,
	ci: "unknown",
	review: "none",
	mergeability: "unknown",
	updatedAt: "2026-12-22T00:00:00Z",
});
const chat = (id: string, status = "idle", prs: SessionPull[] = []) => ({ id, status, prs });
const at = (time: number, status = "idle"): Asked => ({ at: time, status, stopped: false });
const S = 1000;
const MIN = 60 * S;

describe("which chat's pull requests to ask about", () => {
	it("takes new chats first, then the one that has waited longest", () => {
		const chats = [chat("a", "idle", [pull("open")]), chat("b", "idle", [pull("open")]), chat("c")];
		const asked = new Map([["a", at(1)], ["b", at(0)]]);
		expect(nextDue(chats, asked, 10 * MIN)?.id).toBe("c");
		asked.set("c", at(10 * MIN));
		expect(nextDue(chats, asked, 10 * MIN)?.id).toBe("b");
		expect(nextDue(chats, asked, MIN)).toBeUndefined();
	});

	it("asks more often the likelier a change is", () => {
		const due = (c: ReturnType<typeof chat>, after: number) => nextDue([c], new Map([["a", at(0, c.status)]]), after) !== undefined;
		expect([due(chat("a", "working"), 59 * S), due(chat("a", "working"), MIN)]).toEqual([false, true]);
		for (const state of ["open", "draft"] as const) {
			const c = chat("a", "idle", [pull(state)]);
			expect([due(c, 119 * S), due(c, 2 * MIN)]).toEqual([false, true]);
		}
		for (const c of [chat("a"), chat("a", "idle", [pull("merged"), pull("closed")])]) {
			expect([due(c, 9 * MIN), due(c, 10 * MIN)]).toEqual([false, true]);
		}
	});

	it("asks soon after the agent stops", () => {
		const asked = new Map([["a", at(0)]]);
		noteStopped([chat("a", "working")], asked);
		expect(nextDue([chat("a", "working")], asked, 20 * S)).toBeUndefined();
		noteStopped([chat("a")], asked);
		// A later list with the same status does not take it back.
		noteStopped([chat("a")], asked);
		expect(nextDue([chat("a")], asked, 14 * S)).toBeUndefined();
		expect(nextDue([chat("a")], asked, 15 * S)?.id).toBe("a");
	});
});
