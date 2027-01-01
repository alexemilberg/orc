import { CircleAlert, CircleCheck, CircleSlash, LoaderCircle } from "lucide-react";
import { Pressable } from "@/components/ui/pressable";
import { cn } from "@/lib/utils";
import type { ConversationSnapshot } from "../../shared/bridge";
import { useNow } from "../hooks";
import { formatDuration } from "../lib/inspector";
import { currentStep, subAgents, type SubAgent, type SubAgentState } from "../lib/sub-agents";
import { Empty } from "./RailSection";

const STATES: Record<SubAgentState, { Icon: typeof CircleCheck; className: string; label: string }> = {
	running: { Icon: LoaderCircle, className: "animate-spin text-status-working motion-reduce:animate-none", label: "Working" },
	completed: { Icon: CircleCheck, className: "text-muted-foreground", label: "Done" },
	failed: { Icon: CircleAlert, className: "text-destructive", label: "Failed" },
	stopped: { Icon: CircleSlash, className: "text-muted-foreground", label: "Stopped" },
};

export function StateIcon({ state, size = 16 }: { state: SubAgentState; size?: number }) {
	const { Icon, className } = STATES[state];
	return <Icon aria-hidden size={size} className={cn("shrink-0", className)} />;
}

/** How an agent is doing and for how long: "Working 1m 05s", "Done in 40s". */
export function Progress({ agent }: { agent: SubAgent }) {
	const running = agent.state === "running";
	const now = useNow(running);
	const { label } = STATES[agent.state];
	const end = running ? now : agent.endedAt ? Date.parse(agent.endedAt) : NaN;
	const took = end - Date.parse(agent.startedAt);
	if (Number.isNaN(took)) return label;
	return `${label} ${running ? "" : agent.state === "completed" ? "in " : "after "}${formatDuration(took)}`;
}

/** The rail's Activity view: the agents this chat's agent started. Clicking one opens its conversation in a tab. */
export function ActivityPanel({ conversation, current, onOpen }: { conversation: ConversationSnapshot | null; /** The one on show. */ current?: string; onOpen: (agent: SubAgent) => void }) {
	const agents = subAgents(conversation);
	if (agents.length === 0) {
		return (
			<div className="px-3 py-3">
				<Empty>Sub-agents this chat starts show up here.</Empty>
			</div>
		);
	}
	return (
		<ul aria-label="Sub-agents" className="m-0 flex list-none flex-col p-0 py-1">
			{agents.map((a) => (
				<li key={a.id}>
					<Pressable
						onClick={() => onOpen(a)}
						aria-current={a.id === current || undefined}
						title={a.title}
						className={cn("flex w-full items-center gap-2 px-[18px] py-1.5 hover:bg-interactive-hover focus-visible:ring-inset", a.id === current && "bg-interactive-active")}
					>
						<StateIcon state={a.state} />
						<span className="flex min-w-0 flex-1 flex-col">
							<span className="truncate text-label">{a.title}</span>
							<span className="truncate text-caption text-muted-foreground tabular-nums">
								<Progress agent={a} />
								{a.state === "running" && currentStep(a) ? ` · ${currentStep(a)}` : a.type ? ` · ${a.type}` : null}
							</span>
						</span>
					</Pressable>
				</li>
			))}
		</ul>
	);
}
