import { useEffect, useId, useState } from "react";
import { ChevronRight, CircleAlert, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import type { AgentAccountLimitWindow } from "../../shared/bridge";
import type { UsageState } from "../hooks";
import { formatCountdown, formatResetTime, fullestWindow, limitSeverity, roundPercent, usageGroups, type LimitSeverity, type UsageView } from "../lib/usage-limits";

/** The bar and its percent share the context meter's colours: amber when low on room, red when out. */
const TONE: Record<LimitSeverity, string> = {
	normal: "text-logo-accent",
	warn: "text-status-in-review",
	critical: "text-status-exited",
};

const PERCENT: Record<LimitSeverity, string> = {
	normal: "text-foreground",
	warn: "text-status-in-review",
	critical: "text-status-exited",
};

/** The current time, moved on every 30 s so countdowns stay right. */
function useNow(): Date {
	const [now, setNow] = useState(() => new Date());
	useEffect(() => {
		const timer = window.setInterval(() => setNow(new Date()), 30_000);
		return () => window.clearInterval(timer);
	}, []);
	return now;
}

const OPEN_KEY = "orc.usage-open";

/** Whether the meters are unfolded, kept across restarts. */
function useUsageOpen(): [boolean, () => void] {
	const [open, setOpen] = useState(() => {
		try {
			return localStorage.getItem(OPEN_KEY) !== "false";
		} catch {
			return true;
		}
	});
	const toggle = () => {
		const next = !open;
		setOpen(next);
		try {
			localStorage.setItem(OPEN_KEY, String(next));
		} catch {
			// Storage can be unavailable; the choice then lasts until the sidebar closes.
		}
	};
	return [open, toggle];
}

/**
 * The agents' usage limits in the sidebar, above the daemon status: Claude's
 * five-hour session and week (plus any model-specific weeks the plan has) and
 * Codex's, each as a percent, the time until it resets and a thin bar. One
 * agent is named in the header; two each get a line above their limits.
 * Folded, one line stays with the percent of the limit closest to running out.
 */
export function UsageMeters({ usage }: { usage: UsageState }) {
	const now = useNow();
	const groups = usageGroups(usage.accounts, usage.error);
	const only = groups.length === 1 ? groups[0] : null;
	const [open, toggle] = useUsageOpen();
	const bodyId = useId();
	const fullest = open ? null : fullestWindow(groups.flatMap((g) => (g.view.kind === "limits" ? g.view.windows : [])));
	const fullestOf = groups.find((g) => g.view.kind === "limits" && fullest !== null && g.view.windows.includes(fullest));
	const fullestLabel = fullest ? (only ? fullest.label : `${fullestOf?.name} · ${fullest.label}`) : "";
	return (
		<section aria-label="Usage" data-usage-meters="" className="shrink-0 border-t border-border">
			{/* The toggle is the whole row; the refresh button lies over its right end. */}
			<div className="relative">
				<button
					type="button"
					aria-expanded={open}
					aria-controls={open ? bodyId : undefined}
					title={open ? "Hide usage" : "Show usage"}
					onClick={toggle}
					className={cn(
						"flex h-8 w-full min-w-0 items-center gap-1.5 px-3 text-left text-muted-foreground outline-none hover:bg-interactive-hover hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
						open && "pr-9",
					)}
				>
					<ChevronRight aria-hidden size={12} className={cn("shrink-0 transition-[rotate] duration-150 ease-out motion-reduce:transition-none", open && "rotate-90")} />
					<span className="text-caption">Usage</span>
					{only?.view.kind === "limits" ? <span className="truncate text-caption text-passive">{only.name}</span> : null}
					{only ? <Stale view={only.view} /> : null}
					{fullest ? (
						<span title={`${fullestLabel} used`} className={cn("ml-auto shrink-0 text-caption tabular-nums", PERCENT[limitSeverity(fullest.usedPercent)])}>
							{roundPercent(fullest.usedPercent)}%<span className="sr-only"> of {fullestLabel} used</span>
						</span>
					) : null}
				</button>
				{open ? (
					<Button
						variant="quiet"
						size="icon-xs"
						aria-label="Refresh usage"
						title="Refresh usage"
						onClick={usage.refresh}
						disabled={usage.refreshing}
						className="absolute top-1/2 right-1.5 -translate-y-1/2"
					>
						<RefreshCw className={cn(usage.refreshing && "animate-spin motion-reduce:animate-none")} />
					</Button>
				) : null}
			</div>
			{open ? (
				<div id={bodyId} className="flex flex-col gap-3 px-3 pt-1 pb-2.5">
					{groups.map((group) => (
						<div key={group.provider} data-usage-provider={group.provider}>
							{only ? null : (
								<div className="mb-1 flex items-center gap-1.5 text-caption text-passive">
									<span className="truncate">{group.name}</span>
									<Stale view={group.view} />
								</div>
							)}
							<Limits view={group.view} now={now} />
						</div>
					))}
				</div>
			) : null}
		</section>
	);
}

/** Marks limits from an earlier reading; the tooltip says why. */
function Stale({ view }: { view: UsageView }) {
	if (view.kind !== "limits" || !view.stale) return null;
	return (
		<span title={view.stale} className="flex shrink-0 text-status-in-review">
			<CircleAlert aria-hidden size={12} />
			<span className="sr-only">{view.stale}</span>
		</span>
	);
}

function Limits({ view, now }: { view: UsageView; now: Date }) {
	if (view.kind !== "limits") {
		return (
			<p className="m-0 truncate text-caption text-passive" title={view.kind === "message" ? view.detail : undefined}>
				{view.kind === "message" ? view.text : "Checking limits…"}
			</p>
		);
	}
	return (
		<ul className="m-0 flex list-none flex-col gap-2 p-0">
			{view.windows.map((w) => (
				<LimitRow key={w.id} window={w} now={now} />
			))}
		</ul>
	);
}

function LimitRow({ window: w, now }: { window: AgentAccountLimitWindow; now: Date }) {
	const percent = roundPercent(w.usedPercent);
	const severity = limitSeverity(w.usedPercent);
	const countdown = formatCountdown(w.resetsAt, now);
	const resets = w.resetsAt && countdown ? `Resets ${formatResetTime(w.resetsAt, now)}` : undefined;
	return (
		<li title={resets} data-limit-window={w.id}>
			<div className="flex items-baseline justify-between gap-2 text-caption">
				<span className="truncate text-muted-foreground">{w.label}</span>
				<span className="shrink-0 tabular-nums">
					<span className={PERCENT[severity]}>{percent}%</span>
					{countdown ? <span className="text-passive"> · {countdown}</span> : null}
				</span>
			</div>
			<div
				role="progressbar"
				aria-label={`${w.label} used`}
				aria-valuemin={0}
				aria-valuemax={100}
				aria-valuenow={percent}
				aria-valuetext={countdown ? `${percent}%, resets in ${countdown}` : `${percent}%`}
				className="mt-1 h-1 overflow-hidden rounded-full bg-foreground/10"
			>
				<div
					className={cn("h-full origin-left rounded-full bg-current transition-transform duration-slow motion-reduce:transition-none", TONE[severity])}
					style={{ transform: `scaleX(${Math.max(0, Math.min(100, w.usedPercent)) / 100})` }}
				/>
			</div>
		</li>
	);
}
