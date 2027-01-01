import type { ConversationActivity, ConversationMessage, ConversationSnapshot, ConversationTurn } from "../../shared/bridge";

/**
 * The agents the chat's agent started, for the rail's Activity view. The
 * daemon notes each on the call that started it (`detail.agent`), and that
 * call on every step it takes (`detail.parentToolCallId`).
 */

export type SubAgentState = "running" | "completed" | "failed" | "stopped";

export interface SubAgent {
	/** The activity of the call that started it. */
	id: string;
	title: string;
	/** What kind of agent it is, as the agent names it (`Explore`, `explorer`). */
	type?: string;
	model?: string;
	state: SubAgentState;
	/** What it was told to do. */
	prompt?: string;
	/** Its last words, or why it failed. */
	report?: string;
	startedAt: string;
	endedAt?: string;
	/** What it did, said and thought, in order. */
	steps: ConversationActivity[];
}

function text(value: unknown): string | undefined {
	return typeof value === "string" && value.trim() !== "" ? value : undefined;
}

function record(value: unknown): Record<string, unknown> | undefined {
	return typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : undefined;
}

/** The call whose sub-agent took this step. */
function parentCall(activity: ConversationActivity): string | undefined {
	return text(activity.detail?.parentToolCallId);
}

/** A step a sub-agent took after the turn that started it. It has no place in the conversation: only the rail shows it. */
export function isLateStep(activity: ConversationActivity): boolean {
	return activity.turnId === undefined && parentCall(activity) !== undefined;
}

/** One in the background goes by its own state, any other by its call. Without a running agent nothing works. */
function stateOf(activity: ConversationActivity, agent: Record<string, unknown>, alive: boolean): SubAgentState {
	const state = agent.background === true ? agent.state : activity.status === "pending" ? "running" : activity.status;
	if (state === "running") return alive ? "running" : "stopped";
	return state === "completed" || state === "failed" ? state : "stopped";
}

/** The chat's sub-agents, the newest first. */
export function subAgents(conversation: ConversationSnapshot | null): SubAgent[] {
	if (!conversation) return [];
	const alive = conversation.controller === "ready" || conversation.controller === "busy";
	const ordered = [...conversation.activities].sort((a, b) => a.sequence - b.sequence);
	const steps = new Map<string, ConversationActivity[]>();
	for (const a of ordered) {
		const call = parentCall(a);
		if (call) steps.set(call, [...(steps.get(call) ?? []), a]);
	}
	const agents: SubAgent[] = [];
	for (const a of ordered) {
		const agent = record(a.detail?.agent);
		if (!agent) continue;
		const state = stateOf(a, agent, alive);
		agents.push({
			id: a.id,
			title: text(agent.name) ?? a.summary,
			type: text(agent.type),
			model: text(agent.model),
			state,
			// Codex gives the prompt as the call's text.
			prompt: text(record(a.detail?.rawInput)?.prompt) ?? (agent.background === true ? text(a.detail?.text) : undefined),
			report: text(agent.report) ?? (a.status === "failed" ? text(a.detail?.text) : undefined),
			startedAt: a.createdAt,
			endedAt: text(agent.endedAt),
			steps: steps.get(text(a.detail?.toolCallId) ?? "") ?? [],
		});
	}
	return agents.reverse();
}

/** What a working agent does right now: the newest step still running, else the newest. */
export function currentStep(agent: SubAgent): string | undefined {
	const calls = agent.steps.filter((s) => s.activityKind !== MESSAGE && s.activityKind !== "reasoning");
	return (calls.filter((s) => s.status === "running").at(-1) ?? calls.at(-1))?.summary;
}

/** The activity kind of what a sub-agent says. */
const MESSAGE = "agent_message";

/**
 * A sub-agent's work as a conversation of its own, so that it reads like any
 * chat: its task is the user's message, and all it did is one turn. The report
 * comes last, unless it is what the agent said last anyway.
 */
export function agentConversation(agent: SubAgent, conversation: ConversationSnapshot): ConversationSnapshot {
	const turnId = agent.id;
	const first = (agent.steps[0]?.sequence ?? 1) - 1;
	const last = (agent.steps.at(-1)?.sequence ?? first) + 1;
	const message = (id: string, sequence: number, role: ConversationMessage["role"], words: string, createdAt: string): ConversationMessage => ({
		kind: "message", id, sequence, revision: 1, role, origin: "provider", text: words, streaming: false, createdAt, turnId,
	});
	const messages = agent.steps.filter((s) => s.activityKind === MESSAGE).map((s) => message(s.id, s.sequence, "assistant", text(s.detail?.text) ?? "", s.createdAt));
	const said = messages.at(-1)?.text.trim();
	if (agent.report && agent.state !== "failed" && agent.report.trim() !== said) {
		messages.push(message(`${agent.id}-report`, last, "assistant", agent.report, agent.endedAt ?? agent.startedAt));
	}
	if (agent.prompt) messages.unshift(message(`${agent.id}-task`, first, "user", agent.prompt, agent.startedAt));
	const turn: ConversationTurn = {
		id: turnId,
		state: agent.state === "stopped" ? "interrupted" : agent.state,
		requestedAt: agent.startedAt,
		startedAt: agent.startedAt,
		completedAt: agent.endedAt,
		anchorSequence: first,
		errorMessage: agent.state === "failed" ? agent.report : undefined,
	};
	return {
		...conversation,
		turns: [turn],
		messages,
		// Given the turn, also those that have none in the chat.
		activities: agent.steps.filter((s) => s.activityKind !== MESSAGE).map((s) => ({ ...s, turnId })),
	};
}
