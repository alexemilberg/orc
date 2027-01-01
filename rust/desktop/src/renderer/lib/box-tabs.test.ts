import { describe, expect, it } from "vitest";
import type { ConversationActivity, ConversationSnapshot } from "../../shared/bridge";
import { LASTS_MS, runningLabel, runningWork, showsAt } from "./box-tabs";

const act = (id: string, activityKind: string, status: string, second: number, detail: ConversationActivity["detail"] = {}): ConversationActivity => ({
	kind: "activity",
	id,
	sequence: second,
	revision: 1,
	activityKind,
	status,
	summary: id,
	createdAt: new Date(second * 1000).toISOString(),
	detail,
});

const talk = (activities: ConversationActivity[], background?: ConversationSnapshot["background"]): ConversationSnapshot => ({
	conversationId: "c",
	sessionId: "c",
	controller: "busy",
	title: "",
	latestSequence: 0,
	turns: [],
	messages: [],
	activities,
	background,
});

describe("runningWork", () => {
	it("has no step to go to for what a sub-agent runs after its turn", () => {
		const [work] = runningWork(talk([act("ls", "command", "running", 1, { toolCallId: "s1", parentToolCallId: "t1" })]));
		expect(work).toMatchObject({ name: "ls", activityId: undefined });
	});

	it("lists commands and agents, but not what ended, thinks or waits for a yes", () => {
		const work = runningWork(
			talk([
				act("test", "command", "running", 4, { toolCallId: "t1" }),
				act("review", "reasoning", "running", 2, { toolCallId: "t2" }),
				act("thought", "reasoning", "running", 1),
				act("done", "command", "completed", 1, { toolCallId: "t3" }),
				act("risky", "command", "running", 5, { toolCallId: "t4" }),
				act("ask", "approval", "pending", 5, { toolCallId: "t4" }),
			]),
		);
		expect(work.map((w) => [w.key, w.kind])).toEqual([
			["review", "agent"],
			["test", "command"],
		]);
	});

	it("adds background work, tied to the step that started it", () => {
		const work = runningWork(
			talk(
				[act("serve", "command", "completed", 1, { toolCallId: "t1" })],
				[
					{ id: "b1", kind: "shell", description: "Serve the app", command: "npm run dev", toolCallId: "t1", startedAt: new Date(1000).toISOString() },
					{ id: "b2", kind: "agent", description: "Look around", startedAt: new Date(9000).toISOString() },
				],
			),
		);
		expect(work).toEqual([
			{ key: "background b1", kind: "command", name: "npm run dev", activityId: "serve", since: 1000, background: true },
			{ key: "background b2", kind: "agent", name: "Look around", activityId: undefined, since: 9000, background: true },
		]);
	});

	it("is empty without a conversation or from a daemon that lists no background work", () => {
		expect(runningWork(null)).toEqual([]);
		expect(runningWork(talk([]))).toEqual([]);
	});
});

it("only makes a command in the chat wait to be shown", () => {
	const work = runningWork(
		talk(
			[act("test", "command", "running", 4, { toolCallId: "t1" }), act("review", "reasoning", "running", 2, { toolCallId: "t2" })],
			[{ id: "b", kind: "shell", description: "Serve", startedAt: new Date(9000).toISOString() }],
		),
	);
	expect(work.map(showsAt)).toEqual([2000, 4000 + LASTS_MS, 9000]);
	expect(runningLabel(work)).toBe("Running: 1 agent, 2 commands");
	expect(runningLabel([])).toBe("Nothing is running now");
});
