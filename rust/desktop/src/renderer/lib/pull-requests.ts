import type { ApiErrorBody, PullRequest, SessionPull, SessionView } from "../../shared/bridge";

/** Wording and state for pull requests in the rail and the sidebar, the same for every code host. */

export type PullTone = "bad" | "caution" | "running" | "good" | "merged" | "neutral";

export interface PullFact {
	label: string;
	tone: PullTone;
}

type AnyPull = PullRequest | SessionPull;

/** What is worth knowing about a pull request, as short facts: its state when that settles it, else its checks, review and conflicts. */
export function pullFacts(pr: AnyPull): PullFact[] {
	if (pr.state === "merged") return [{ label: "Merged", tone: "merged" }];
	if (pr.state === "closed") return [{ label: "Closed", tone: "neutral" }];
	const facts: PullFact[] = [{ label: pr.state === "draft" ? "Draft" : "Open", tone: "neutral" }];
	const mergeability = typeof pr.mergeability === "string" ? pr.mergeability : pr.mergeability.state;
	if (mergeability === "conflicting") facts.push({ label: "Conflicts", tone: "bad" });
	const checks = checksFact(pr);
	if (checks) facts.push(checks);
	const decision = typeof pr.review === "string" ? pr.review : pr.review.decision;
	if (decision === "changes_requested") facts.push({ label: "Changes requested", tone: "bad" });
	else if (decision === "review_required") facts.push({ label: "Needs review", tone: "caution" });
	else if (decision === "approved") facts.push({ label: "Approved", tone: "good" });
	return facts;
}

function checksFact({ ci }: AnyPull): PullFact | null {
	const state = typeof ci === "string" ? ci : ci.state;
	if (state === "failing") {
		// In short, it is not said how many.
		if (typeof ci === "string") return { label: "Checks failed", tone: "bad" };
		const failed = ci.checks.filter((c) => c.status === "failed" || c.status === "cancelled").length;
		return { label: failed === 1 ? "1 check failed" : `${failed} checks failed`, tone: "bad" };
	}
	if (state === "pending") return { label: "Checks running", tone: "running" };
	if (state === "passing") return { label: "Checks passed", tone: "good" };
	return null;
}

/** The glyph's one color: the fact that most needs someone. A draft stays quiet unless something is wrong. */
export function pullTone(pr: AnyPull): PullTone {
	const tones = pullFacts(pr).map((f) => f.tone);
	if (tones.includes("merged")) return "merged";
	if (tones.includes("bad")) return "bad";
	if (pr.state !== "open") return "neutral";
	return (["running", "caution"] as const).find((tone) => tones.includes(tone)) ?? "good";
}

const STATE_ORDER: PullRequest["state"][] = ["open", "draft", "merged", "closed"];
const TONE_ORDER: PullTone[] = ["bad", "caution", "running", "good", "merged", "neutral"];

/** The one a chat's single icon stands for: an open one before a finished one, then the one that most needs someone, then the newest. */
export function leadingPull(prs: SessionPull[] | undefined): SessionPull | undefined {
	const rank = (pr: SessionPull) => STATE_ORDER.indexOf(pr.state) * TONE_ORDER.length + TONE_ORDER.indexOf(pullTone(pr));
	return prs?.reduce<SessionPull | undefined>((best, pr) => (best && rank(best) < rank(pr) ? best : pr), undefined);
}

/** A pull request in one line: `PR #12: Open, Checks failed`. */
export function pullLine(pr: SessionPull): string {
	return `PR #${pr.number}: ${pullFacts(pr)
		.map((f) => f.label)
		.join(", ")}`;
}

/** `#12`, or `owner/name#12` when the chat's pull requests are in several repositories. */
export function pullNames(prs: PullRequest[]): string[] {
	const several = new Set(prs.map((pr) => `${pr.host}/${pr.repo}`)).size > 1;
	return prs.map((pr) => `${several ? pr.repo : ""}#${pr.number}`);
}

/** When to read a chat's pull requests again: after the agent's work (`workKey`), and when one is attached or detached elsewhere. */
export function pullsKey(session: Pick<SessionView, "prs">, workKey: string): string {
	return [workKey, ...(session.prs ?? []).map((pr) => pr.url)].join(" ");
}

export function pullErrorText(error: ApiErrorBody): string {
	if (error.code === "ROUTE_NOT_FOUND") return "This chat's server runs an older orc that cannot show pull requests. Update it to see them.";
	return error.message;
}
