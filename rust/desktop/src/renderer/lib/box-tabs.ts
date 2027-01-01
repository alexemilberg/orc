import type { ConversationSnapshot } from "../../shared/bridge";
import { isLateStep } from "./sub-agents";

/** What the Running tab on a chat's message box lists. */

/** A command in the chat counts only once it has run this long: most end at once, and the tab would blink. */
export const LASTS_MS = 3000;

export interface RunningWork {
	key: string;
	kind: "agent" | "command";
	name: string;
	/** Its step in the chat, to scroll to. None for what a sub-agent does after its turn, which the chat does not show. */
	activityId?: string;
	/** Epoch ms. */
	since: number;
	background: boolean;
}

/**
 * The commands and agents at work, the longest first. One started in the
 * background is a step that has ended, so the daemon lists those apart; one
 * that waits for the user's permission does not run yet.
 */
export function runningWork(conversation: ConversationSnapshot | null): RunningWork[] {
	if (!conversation) return [];
	const { activities } = conversation;
	const waiting = new Set(activities.filter((a) => a.activityKind === "approval" && a.status === "pending").map((a) => a.detail?.toolCallId));
	const work: RunningWork[] = [];
	for (const a of activities) {
		if (a.status !== "running") continue;
		const call = a.detail?.toolCallId;
		// An agent at work is kept with the reasoning, where only it is a tool call.
		const agent = a.activityKind === "reasoning" && call !== undefined;
		if (!agent && a.activityKind !== "command") continue;
		if (call !== undefined && waiting.has(call)) continue;
		work.push({ key: a.id, kind: agent ? "agent" : "command", name: a.summary, activityId: isLateStep(a) ? undefined : a.id, since: epoch(a.createdAt), background: false });
	}
	for (const task of conversation.background ?? []) {
		const step = task.toolCallId ? activities.find((a) => a.activityKind !== "approval" && a.detail?.toolCallId === task.toolCallId) : undefined;
		work.push({
			key: `background ${task.id}`,
			kind: task.kind === "agent" ? "agent" : "command",
			name: task.command ?? task.description,
			activityId: step && !isLateStep(step) ? step.id : undefined,
			since: epoch(task.startedAt),
			background: true,
		});
	}
	return work.sort((a, b) => a.since - b.since);
}

/** When it counts as running: a command in the chat after a moment, the rest at once. */
export function showsAt(work: RunningWork): number {
	return work.kind === "command" && !work.background ? work.since + LASTS_MS : work.since;
}

/** `Running: 1 agent, 2 commands`. */
export function runningLabel(work: RunningWork[]): string {
	const agents = work.filter((w) => w.kind === "agent").length;
	const parts = [count(agents, "agent"), count(work.length - agents, "command")].filter(Boolean);
	return parts.length ? `Running: ${parts.join(", ")}` : "Nothing is running now";
}

function count(n: number, what: string): string {
	return n === 0 ? "" : `${n} ${what}${n === 1 ? "" : "s"}`;
}

function epoch(iso: string): number {
	const ms = Date.parse(iso);
	return Number.isNaN(ms) ? 0 : ms;
}
