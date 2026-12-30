import { describe, expect, it } from "vitest";
import type { PullRequest, SessionPull } from "../../shared/bridge";
import { leadingPull, pullFacts, pullLine, pullNames, pullTone } from "./pull-requests";

function pull(changes: Partial<PullRequest> = {}): PullRequest {
	return {
		url: "https://github.com/acme/app/pull/7",
		provider: "github",
		host: "github.com",
		repo: "acme/app",
		number: 7,
		title: "feat: parse",
		state: "open",
		author: "ada",
		sourceBranch: "x",
		targetBranch: "main",
		additions: 1,
		deletions: 0,
		ci: { state: "unknown", checks: [] },
		review: { decision: "none" },
		mergeability: { state: "unknown" },
		updatedAt: "2026-12-22T00:00:00Z",
		source: "manual",
		observedAt: "2026-12-22T00:00:00Z",
		...changes,
	};
}

const labels = (changes: Partial<PullRequest>) => pullFacts(pull(changes)).map((f) => f.label);
const failing: PullRequest["ci"] = {
	state: "failing",
	checks: [
		{ name: "test", status: "failed" },
		{ name: "lint", status: "passed" },
	],
};

describe("pull requests", () => {
	it("names what stands between an open one and its merge", () => {
		expect(labels({})).toEqual(["Open"]);
		expect(labels({ ci: failing, review: { decision: "changes_requested" }, mergeability: { state: "conflicting" } })).toEqual([
			"Open",
			"Conflicts",
			"1 check failed",
			"Changes requested",
		]);
		expect(labels({ state: "draft", ci: { state: "pending", checks: [] } })).toEqual(["Draft", "Checks running"]);
	});

	it("says only how a finished one ended", () => {
		expect(labels({ state: "merged", ci: failing })).toEqual(["Merged"]);
		expect(labels({ state: "closed", ci: failing })).toEqual(["Closed"]);
	});

	it("colors the glyph by what most needs someone", () => {
		expect(pullTone(pull())).toBe("good");
		expect(pullTone(pull({ review: { decision: "review_required" } }))).toBe("caution");
		expect(pullTone(pull({ review: { decision: "review_required" }, ci: failing }))).toBe("bad");
		expect(pullTone(pull({ state: "draft" }))).toBe("neutral");
		expect(pullTone(pull({ state: "draft", ci: failing }))).toBe("bad");
		expect(pullTone(pull({ state: "merged", ci: failing }))).toBe("merged");
	});

	const short = (number: number, changes: Partial<SessionPull> = {}): SessionPull => ({
		url: `https://github.com/acme/app/pull/${number}`,
		number,
		state: "open",
		ci: "unknown",
		review: "none",
		mergeability: "unknown",
		updatedAt: "2026-12-22T00:00:00Z",
		...changes,
	});

	it("says and colors one in short like the whole one", () => {
		expect(pullLine(short(7, { ci: "failing", review: "changes_requested", mergeability: "conflicting" }))).toBe("PR #7: Open, Conflicts, Checks failed, Changes requested");
		expect(pullLine(short(7, { state: "merged", ci: "failing" }))).toBe("PR #7: Merged");
		expect(pullTone(short(7, { ci: "failing" }))).toBe("bad");
		expect(pullTone(short(7, { ci: "pending" }))).toBe("running");
		expect(pullTone(short(7, { ci: "passing", review: "approved" }))).toBe("good");
	});

	it("leads with the open one that most needs someone", () => {
		const lead = (...prs: SessionPull[]) => leadingPull(prs)?.number;
		expect(leadingPull(undefined)).toBeUndefined();
		expect(lead()).toBeUndefined();
		expect(lead(short(1, { state: "merged" }), short(2), short(3, { state: "closed" }))).toBe(2);
		expect(lead(short(1, { ci: "failing" }), short(2, { ci: "passing" }))).toBe(1);
		expect(lead(short(1, { state: "draft", ci: "failing" }), short(2))).toBe(2);
		expect(lead(short(1, { state: "merged" }), short(2, { state: "merged" }))).toBe(2);
	});

	it("names the repository only when there are several", () => {
		expect(pullNames([pull(), pull({ number: 8 })])).toEqual(["#7", "#8"]);
		expect(pullNames([pull(), pull({ number: 8, repo: "acme/lib" })])).toEqual(["acme/app#7", "acme/lib#8"]);
	});
});
