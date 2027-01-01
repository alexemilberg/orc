import { useLayoutEffect, useMemo, useRef } from "react";
import { ScrollArea } from "@/components/ui/scroll-area";
import type { ConversationSnapshot } from "../../shared/bridge";
import { agentConversation, subAgents } from "../lib/sub-agents";
import { buildTimeline, presentTimeline } from "../lib/timeline";
import { Progress, StateIcon } from "./ActivityPanel";
import { TimelineItem, ToolGroupRow, WorkBundle, WorkingRow } from "./ChatPage";
import { TurnFiles } from "./TurnFiles";

/**
 * A sub-agent's conversation in a tab of the chat: what the chat's agent told
 * it, its work and its answer, drawn as the chat itself is. There is nothing to
 * write in: only the chat's agent talks to it.
 */
export function AgentView({
	id,
	sessionId,
	conversation,
	agentName,
	root,
	onOpenDiff,
}: {
	id: string;
	sessionId: string;
	conversation: ConversationSnapshot | null;
	/** The chat's agent, which this one answers to. */
	agentName: string;
	root: string | undefined;
	onOpenDiff: (path: string) => void;
}) {
	const agent = useMemo(() => subAgents(conversation).find((a) => a.id === id), [conversation, id]);
	const entries = useMemo(() => {
		if (!agent || !conversation) return [];
		const own = agentConversation(agent, conversation);
		return presentTimeline(buildTimeline(own), own.turns);
	}, [agent, conversation]);

	// Follow new content only while the reader is already at the bottom.
	const scroller = useRef<HTMLDivElement>(null);
	const atBottom = useRef(true);
	useLayoutEffect(() => {
		const el = scroller.current;
		if (el && atBottom.current) el.scrollTop = el.scrollHeight;
	}, [entries]);

	if (!agent) return null;
	return (
		<>
			<div className="flex h-8 shrink-0 items-center gap-2 border-b border-border px-3 text-label text-muted-foreground">
				<StateIcon state={agent.state} size={14} />
				<span className="shrink-0 tabular-nums">
					<Progress agent={agent} />
				</span>
				{agent.type || agent.model ? <span className="min-w-0 truncate text-passive">{[agent.type, agent.model].filter(Boolean).join(" · ")}</span> : null}
				<span className="ml-auto min-w-0 truncate text-passive">Started by {agentName}, and reports back to it</span>
			</div>
			<ScrollArea
				viewportRef={scroller}
				onViewportScroll={(e) => {
					const el = e.currentTarget;
					atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
				}}
				className="min-h-0 flex-1"
			>
				<div className="mx-auto flex w-full max-w-[720px] flex-col gap-3 px-6 py-6">
					{entries.map((entry) =>
						entry.kind === "work" ? (
							<WorkBundle key={entry.key} items={entry.items} sessionId={sessionId} />
						) : entry.kind === "tools" ? (
							<ToolGroupRow key={entry.key} group={entry} sessionId={sessionId} />
						) : entry.kind === "files" ? (
							<TurnFiles key={entry.key} files={entry.files} root={root} onOpen={(file) => onOpenDiff(file.path)} />
						) : (
							<TimelineItem key={entry.key} item={entry} sessionId={sessionId} />
						),
					)}
					{agent.state === "running" ? <WorkingRow label="Working" /> : null}
				</div>
			</ScrollArea>
		</>
	);
}
