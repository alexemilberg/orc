import type { AgentAccount, AgentAccountLimitWindow } from "../../shared/bridge";

/** How a limit reads: amber from 75%, red once it is used up (the main app's thresholds). */
export type LimitSeverity = "normal" | "warn" | "critical";

export function limitSeverity(usedPercent: number): LimitSeverity {
	return usedPercent >= 100 ? "critical" : usedPercent >= 75 ? "warn" : "normal";
}

/** Used share as a whole percent, 0–100. A sliver above zero shows as 1%, not 0%. */
export function roundPercent(usedPercent: number): number {
	const used = Math.max(0, Math.min(100, usedPercent));
	return used > 0 && used < 1 ? 1 : Math.round(used);
}

/** Time left until `resetsAt`: "4h 46m", "1d 9h", "12m"; null once it has passed. */
export function formatCountdown(resetsAt: string | null | undefined, now: Date): string | null {
	if (!resetsAt) return null;
	const ms = new Date(resetsAt).getTime() - now.getTime();
	if (!Number.isFinite(ms) || ms <= 0) return null;
	const minutes = Math.ceil(ms / 60_000);
	const days = Math.floor(minutes / 1440);
	const hours = Math.floor((minutes % 1440) / 60);
	if (days > 0) return `${days}d ${hours}h`;
	if (hours > 0) return `${hours}h ${minutes % 60}m`;
	return `${minutes}m`;
}

/** The reset as a local day and time, for the tooltip: "Tue 19:10". */
export function formatResetTime(resetsAt: string, now: Date, locale?: string): string {
	const at = new Date(resetsAt);
	const time = at.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
	const sameDay = at.toDateString() === now.toDateString();
	return sameDay ? `today ${time}` : `${at.toLocaleDateString(locale, { weekday: "short" })} ${time}`;
}

/** A plan as people write it: "pro" → "Pro", "max" → "Max". */
export function planLabel(plan: string | undefined): string | null {
	const p = plan?.trim();
	if (!p) return null;
	return p.charAt(0).toUpperCase() + p.slice(1);
}

/** What the sidebar shows for one agent's login. */
export type UsageView =
	| { kind: "loading" }
	| { kind: "message"; text: string; detail?: string }
	| { kind: "limits"; windows: AgentAccountLimitWindow[]; plan: string | null; stale?: string };

const SESSION_FIRST = ["five_hour", "seven_day"];

/** Session first, then the week, then any model-specific weeks in the daemon's order. */
function ordered(windows: readonly AgentAccountLimitWindow[]): AgentAccountLimitWindow[] {
	const rank = (w: AgentAccountLimitWindow) => {
		const i = SESSION_FIRST.indexOf(w.id);
		return i === -1 ? SESSION_FIRST.length : i;
	};
	return windows
		.map((w, i) => ({ w, i }))
		.sort((a, b) => rank(a.w) - rank(b.w) || a.i - b.i)
		.map(({ w }) => w);
}

/** The window closest to its limit, which stands for all of them while the meters are folded. */
export function fullestWindow(windows: readonly AgentAccountLimitWindow[]): AgentAccountLimitWindow | null {
	return windows.reduce<AgentAccountLimitWindow | null>((most, w) => (most && most.usedPercent >= w.usedPercent ? most : w), null);
}

export function usageView(account: AgentAccount | null | undefined, failed: string | null): UsageView {
	if (!account) return failed ? { kind: "message", text: "Usage unavailable", detail: failed } : { kind: "loading" };
	const windows = account.limits?.windows ?? [];
	if (windows.length > 0) {
		return { kind: "limits", windows: ordered(windows), plan: planLabel(account.plan), stale: account.problem || undefined };
	}
	if (account.problemKind === "cli_missing") return { kind: "message", text: "Claude Code is not installed", detail: account.problem };
	// Before the login: a first reading that failed cannot tell whether there is one.
	if (account.problemKind === "unavailable") return { kind: "message", text: "Limits unavailable", detail: account.problem };
	if (!account.signedIn) return { kind: "message", text: "Sign in to Claude Code to see limits", detail: account.problem };
	if (account.problem) return { kind: "message", text: "Limits unavailable", detail: account.problem };
	return { kind: "message", text: "No usage limits on this plan" };
}

/** One agent's part of the usage meters. */
export interface UsageGroup {
	provider: AgentAccount["provider"];
	/** "Claude", or "Claude Pro" once the plan is known. */
	name: string;
	view: UsageView;
}

const PROVIDERS: Record<AgentAccount["provider"], string> = { claude: "Claude", codex: "Codex", agy: "Antigravity" };

/**
 * The agents to show: those signed in, and those whose login could not be
 * read (that is a problem to tell), in the daemon's order. With none,
 * Claude alone, whose view then says what is missing.
 */
export function usageGroups(accounts: readonly AgentAccount[] | null, failed: string | null): UsageGroup[] {
	const known = accounts?.filter((a) => a.signedIn || a.problemKind === "unavailable" || a.problemKind === "cli_missing") ?? [];
	const shown = known.length > 0 ? known : [accounts?.find((a) => a.provider === "claude")];
	return shown.map((account) => {
		const view = usageView(account, failed);
		const provider = account?.provider ?? "claude";
		const plan = view.kind === "limits" ? view.plan : null;
		return { provider, name: plan ? `${PROVIDERS[provider]} ${plan}` : PROVIDERS[provider], view };
	});
}
