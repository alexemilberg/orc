import { useEffect, useId, useMemo, useReducer, useState, type ReactNode } from "react";
import { Bot, FileDiff, ListChecks, LoaderCircle, SquareTerminal } from "lucide-react";
import { cn } from "@/lib/utils";
import type { ConversationSnapshot, SessionView } from "../../shared/bridge";
import { runningLabel, runningWork, showsAt, type RunningWork } from "../lib/box-tabs";
import { changedFiles, formatDuration, latestPlan } from "../lib/inspector";
import { leadingPull, pullLine, pullTone, pullsKey } from "../lib/pull-requests";
import { FileRow, PlanList } from "./ChatInspector";
import { PULL_GLYPH, PULL_TONE } from "./PullIcon";
import { PullList, usePullRequests } from "./PullRequests";
import { Empty } from "./RailSection";

type BoxTab = "plan" | "files" | "pulls" | "running";

const PANEL_LABEL: Record<BoxTab, string> = { plan: "Plan", files: "Files changed", pulls: "Pull requests", running: "Running" };

/** Each chat's open tab for this run of the app, so leaving a chat and coming back keeps it. */
const openByChat = new Map<string, BoxTab>();

/**
 * The tabs on top of a chat's message box: its plan, the files it changed, its
 * pull requests and what runs now. Each is there only when it has something to
 * tell. Pressing one opens it above the tabs, so they stay under the pointer.
 * Key it by the chat.
 */
export function BoxTabs({
	session,
	conversation,
	refreshKey,
	onJump,
	onOpenFile,
}: {
	session: SessionView;
	conversation: ConversationSnapshot | null;
	/** Changes when the agent may have opened or pushed to a pull request. */
	refreshKey: string;
	onJump: (activityId: string) => void;
	onOpenFile: (path: string) => void;
}) {
	const panelId = useId();
	const [open, setOpen] = useState<BoxTab | null>(() => openByChat.get(session.id) ?? null);
	const toggle = (tab: BoxTab) => {
		const next = open === tab ? null : tab;
		if (next) openByChat.set(session.id, next);
		else openByChat.delete(session.id);
		setOpen(next);
	};

	const root = session.workspacePath ?? session.workspace?.path;
	const activities = conversation?.activities;
	const plan = useMemo(() => latestPlan(activities ?? []), [activities]);
	const files = useMemo(() => changedFiles(activities ?? [], root), [activities, root]);
	const work = useMemo(() => runningWork(conversation), [conversation]);
	const now = useClock(work, open === "running");
	const running = work.filter((w) => showsAt(w) <= now);
	const prs = session.prs ?? [];
	const pull = leadingPull(prs);

	const tabs: { id: BoxTab; mark: ReactNode; name: string; note: string; title: string }[] = [];
	if (plan) tabs.push({ id: "plan", mark: <ListChecks aria-hidden size={12} />, name: "Plan", note: `${plan.done}/${plan.total}`, title: `Plan: ${plan.done} of ${plan.total} steps done` });
	if (files.length) tabs.push({ id: "files", mark: <FileDiff aria-hidden size={12} />, name: "Files", note: String(files.length), title: `Files changed: ${files.length}` });
	if (pull) {
		const Glyph = PULL_GLYPH[pull.state];
		const one = prs.length === 1;
		tabs.push({
			id: "pulls",
			mark: <Glyph aria-hidden size={12} className={PULL_TONE[pullTone(pull)]} />,
			name: one ? "PR" : "PRs",
			note: one ? `#${pull.number}` : String(prs.length),
			title: prs.map(pullLine).join("\n"),
		});
	}
	// Last, as it comes and goes: the others stay where they are. An open one stays too, rather than close by itself.
	if (running.length || open === "running") {
		const mark = running.length ? <LoaderCircle aria-hidden size={12} className="animate-spin text-status-working motion-reduce:animate-none" /> : <SquareTerminal aria-hidden size={12} />;
		tabs.push({ id: "running", mark, name: "Running", note: String(running.length), title: runningLabel(running) });
	}
	if (tabs.length === 0) return null;

	const shown = tabs.some((t) => t.id === open) ? open : null;
	return (
		<div className="flex min-w-0 flex-col">
			{shown ? (
				<div
					key={shown}
					id={panelId}
					role="region"
					aria-label={PANEL_LABEL[shown]}
					className="max-h-[min(240px,35vh)] overflow-y-auto rounded-t-lg bg-card px-3 py-1.5 @max-[768px]:rounded-none"
				>
					{shown === "plan" && plan ? (
						<div className="py-1">
							<PlanList plan={plan} />
						</div>
					) : shown === "files" ? (
						<ul className="-mx-3 my-0 flex list-none flex-col p-0">
							{files.map((file) => (
								<FileRow key={file.path} file={file} onOpenFile={onOpenFile} />
							))}
						</ul>
					) : shown === "pulls" ? (
						<Pulls sessionId={session.id} refreshKey={pullsKey(session, refreshKey)} />
					) : running.length ? (
						<ul className="-mx-3 my-0 flex list-none flex-col p-0">
							{running.map((w) => (
								<RunningRow key={w.key} work={w} now={now} onJump={onJump} />
							))}
						</ul>
					) : (
						<div className="flex h-7 items-center">
							<Empty>Nothing is running now.</Empty>
						</div>
					)}
				</div>
			) : null}
			<div role="group" aria-label="Chat details" className="flex gap-0.5 overflow-x-auto px-2.5 [scrollbar-width:none]">
				{tabs.map((tab) => (
					<button
						key={tab.id}
						type="button"
						aria-expanded={shown === tab.id}
						aria-controls={shown === tab.id ? panelId : undefined}
						aria-label={tab.title}
						title={tab.title}
						onClick={() => toggle(tab.id)}
						className={cn(
							"flex h-[26px] shrink-0 items-center gap-1.5 rounded-t-sm px-2.5 text-caption whitespace-nowrap text-muted-foreground outline-none select-none hover:bg-card hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
							shown === tab.id ? "bg-card text-foreground" : "bg-card/50",
						)}
					>
						{tab.mark}
						<span>{tab.name}</span>
						<span className="font-mono text-muted-foreground tabular-nums">{tab.note}</span>
					</button>
				))}
			</div>
		</div>
	);
}

/** Mounted only while its tab is open, so the hosts are left alone until then. */
function Pulls({ sessionId, refreshKey }: { sessionId: string; refreshKey: string }) {
	return <PullList pulls={usePullRequests(sessionId, true, refreshKey)} />;
}

function RunningRow({ work, now, onJump }: { work: RunningWork; now: number; onJump: (activityId: string) => void }) {
	const agent = work.kind === "agent";
	const Icon = agent ? Bot : SquareTerminal;
	const body = (
		<>
			<Icon aria-hidden size={14} className="shrink-0 text-muted-foreground" />
			<span className={cn("min-w-0 flex-1 truncate", !agent && "font-mono text-caption")}>{work.name}</span>
			{work.background ? <span className="shrink-0 text-caption text-muted-foreground">Background</span> : null}
			<span className="shrink-0 font-mono text-caption tabular-nums text-passive">{formatDuration(now - work.since)}</span>
		</>
	);
	const row = "flex h-7 w-full items-center gap-2 px-[18px] text-left text-label";
	const { activityId } = work;
	return (
		<li title={`${agent ? "Agent" : "Command"}${work.background ? " in the background" : ""}: ${work.name}`}>
			{activityId ? (
				<button type="button" onClick={() => onJump(activityId)} className={cn(row, "outline-none hover:bg-interactive-hover focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset")}>
					{body}
				</button>
			) : (
				<div className={row}>{body}</div>
			)}
		</li>
	);
}

/** The current time, drawn again when the next of `work` is to show, and each second while `ticking`. */
function useClock(work: RunningWork[], ticking: boolean): number {
	const [, tick] = useReducer((n: number) => n + 1, 0);
	const now = Date.now();
	const next = Math.min(...work.map(showsAt).filter((at) => at > now), ticking && work.length ? now + 1000 : Infinity);
	useEffect(() => {
		if (next === Infinity) return;
		const timer = window.setTimeout(tick, Math.max(0, next - Date.now()));
		return () => window.clearTimeout(timer);
	}, [next]);
	return now;
}
