import { useEffect, useId, useState } from "react";
import { ChevronRight, CircleAlert, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import type { AgentAccountLimitWindow } from "../../shared/bridge";
import type { ClaudeUsageState } from "../hooks";
import { formatCountdown, formatResetTime, fullestWindow, limitSeverity, roundPercent, usageView, type LimitSeverity } from "../lib/usage-limits";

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
 * Claude's usage limits in the sidebar, above the daemon status: the
 * five-hour session and the week (plus any model-specific weeks the plan
 * has), each as a percent, the time until it resets and a thin bar.
 * Folded, one line stays with the percent of the limit closest to running out.
 */
export function UsageMeters({ usage }: { usage: ClaudeUsageState }) {
	const now = useNow();
	const view = usageView(usage.account, usage.error);
	const [open, toggle] = useUsageOpen();
	const bodyId = useId();
	const fullest = !open && view.kind === "limits" ? fullestWindow(view.windows) : null;
	return (
		<section aria-label="Claude usage" data-usage-meters="" className="shrink-0 border-t border-border px-3 py-1">
			<div className="flex h-7 items-center gap-1.5">
				<button
					type="button"
					aria-expanded={open}
					aria-controls={open ? bodyId : undefined}
					title={open ? "Hide usage" : "Show usage"}
					onClick={toggle}
					className="-ml-1.5 flex h-6 min-w-0 flex-1 items-center gap-1.5 rounded-md px-1.5 text-left text-muted-foreground outline-none hover:bg-interactive-hover hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
				>
					<ChevronRight aria-hidden size={12} className={cn("shrink-0 transition-[rotate] duration-150 ease-out motion-reduce:transition-none", open && "rotate-90")} />
					<span className="text-caption">Usage</span>
					{view.kind === "limits" && view.plan ? <span className="truncate text-caption text-passive">Claude {view.plan}</span> : null}
					{view.kind === "limits" && view.stale ? (
						// The limits shown are from an earlier reading; the tooltip says why.
						<span title={view.stale} className="flex shrink-0 text-status-in-review">
							<CircleAlert aria-hidden size={12} />
							<span className="sr-only">{view.stale}</span>
						</span>
					) : null}
					{fullest ? (
						<span title={`${fullest.label} used`} className={cn("ml-auto shrink-0 text-caption tabular-nums", PERCENT[limitSeverity(fullest.usedPercent)])}>
							{roundPercent(fullest.usedPercent)}%<span className="sr-only"> of {fullest.label} used</span>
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
						className="-mr-1.5"
					>
						<RefreshCw className={cn(usage.refreshing && "animate-spin motion-reduce:animate-none")} />
					</Button>
				) : null}
			</div>
			{!open ? null : view.kind === "limits" ? (
				<ul id={bodyId} className="mt-0 mb-1.5 flex list-none flex-col gap-2 p-0">
					{view.windows.map((w) => (
						<LimitRow key={w.id} window={w} now={now} />
					))}
				</ul>
			) : (
				<p id={bodyId} className="mt-0 mb-1.5 truncate text-caption text-passive" title={view.kind === "message" ? view.detail : undefined}>
					{view.kind === "message" ? view.text : "Checking limits…"}
				</p>
			)}
		</section>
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
