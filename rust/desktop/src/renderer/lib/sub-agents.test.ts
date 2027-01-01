import { describe, expect, it } from "vitest";
import type { ConversationActivity, ConversationSnapshot } from "../../shared/bridge";
import { activityFeed } from "./inspector";
import { agentConversation, currentStep, subAgents } from "./sub-agents";
import { buildTimeline, presentTimeline } from "./timeline";

const act = (id: string, sequence: number, status: string, detail: ConversationActivity["detail"], turnId: string | undefined = "t1"): ConversationActivity => ({
	kind: "activity", id, sequence, revision: 1, activityKind: "command", status, summary: id, createdAt: "2026-12-31T10:00:00Z", turnId, detail,
});
const conv = (activities: ConversationActivity[], controller = "ready"): ConversationSnapshot => ({
	conversationId: "c", sessionId: "c", controller, title: "", latestSequence: 9, turns: [], messages: [], activities,
});

describe("subAgents", () => {
	const background = act("look", 1, "completed", { toolCallId: "a1", rawInput: { prompt: "Look around" }, agent: { type: "Explore", background: true, state: "running" } });
	const steps = [act("read", 2, "running", { parentToolCallId: "a1" }), act("list", 3, "completed", { parentToolCallId: "a1" })];

	it("lists the newest first, each with its own steps", () => {
		const agents = subAgents(conv([background, ...steps, act("fix", 4, "running", { toolCallId: "a2", agent: {} })]));
		expect(agents.map((a) => [a.title, a.state, a.steps.length])).toEqual([["fix", "running", 0], ["look", "running", 2]]);
		expect(agents[1]).toMatchObject({ type: "Explore", prompt: "Look around" });
		expect(currentStep(agents[1]!)).toBe("read");
	});

	it("goes by the call for one that is waited for, and by its own state in the background", () => {
		const of = (status: string, agent: object) => subAgents(conv([act("x", 1, status, { agent })]))[0]!.state;
		expect(of("failed", {})).toBe("failed");
		expect(of("cancelled", {})).toBe("stopped");
		expect(of("cancelled", { background: true, state: "completed" })).toBe("completed");
	});

	it("has none working when the chat's agent is not running", () => {
		expect(subAgents(conv([background], "hibernated"))[0]!.state).toBe("stopped");
	});

	it("reads as a conversation: the task, the work, the answer", () => {
		const said = (id: string, sequence: number, words: string) => ({ ...act(id, sequence, "completed", { parentToolCallId: "a1", text: words }), activityKind: "agent_message", turnId: undefined });
		const read = (report: string) => {
			const done = { ...background, detail: { ...background.detail, agent: { background: true, state: "completed", report } } };
			const conversation = conv([done, ...steps, said("m1", 4, "Found it")]);
			const own = agentConversation(subAgents(conversation)[0]!, conversation);
			return presentTimeline(buildTimeline(own), own.turns).map((e) => (e.kind === "message" ? e.message.text : e.kind));
		};
		expect(read("Found it")).toEqual(["Look around", "work", "Found it"]);
		expect(read("The report")).toEqual(["Look around", "work", "Found it", "The report"]);
		expect(currentStep(subAgents(conv([background, steps[1]!, said("m1", 4, "Hm")]))[0]!)).toBe("list");
	});

	it("keeps what it did after the turn out of the conversation", () => {
		const late = { ...act("late", 5, "completed", { parentToolCallId: "a1" }), turnId: undefined };
		const conversation = conv([background, ...steps, late]);
		expect(buildTimeline(conversation).map((i) => i.key)).toEqual(["look", "read", "list"]);
		expect(subAgents(conversation)[0]!.steps).toContain(late);
		expect(activityFeed(conversation)[0]).toMatchObject({ key: "late", activityId: undefined });
	});
});
