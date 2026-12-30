import { GitMerge, GitPullRequest, GitPullRequestClosed, GitPullRequestDraft } from "lucide-react";
import { cn } from "@/lib/utils";
import type { PullRequest, SessionPull } from "../../shared/bridge";
import { leadingPull, pullLine, pullTone, type PullTone } from "../lib/pull-requests";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "./ui/tooltip";

export const PULL_TONE: Record<PullTone, string> = {
	bad: "text-error",
	caution: "text-status-in-review",
	running: "text-status-working",
	good: "text-success",
	merged: "text-status-merged",
	neutral: "text-muted-foreground",
};

export const PULL_GLYPH: Record<PullRequest["state"], typeof GitMerge> = {
	open: GitPullRequest,
	draft: GitPullRequestDraft,
	merged: GitMerge,
	closed: GitPullRequestClosed,
};

/**
 * A chat's pull request, as an icon on its sidebar row: the shape is its
 * state, the color what most needs someone, and the tooltip says both in
 * words. With several, the icon is the one that matters most and the tooltip
 * lists them all. Nothing without one.
 */
export function PullIcon({ prs, className }: { prs: SessionPull[] | undefined; className?: string }) {
	const pr = leadingPull(prs);
	if (!prs || !pr) return null;
	const Glyph = PULL_GLYPH[pr.state];
	const lines = prs.map(pullLine);
	return (
		<TooltipProvider>
			<Tooltip>
				<TooltipTrigger asChild>
					{/* The empty title keeps the row's own native tooltip from showing over this one. */}
					<span role="img" aria-label={lines.join("; ")} title="" className={cn("inline-flex shrink-0", PULL_TONE[pullTone(pr)], className)}>
						{/* Bolder than the icons beside it: at this size its color and shape must read at a glance. */}
						<Glyph aria-hidden size={12} strokeWidth={3} />
					</span>
				</TooltipTrigger>
				<TooltipContent side="top" className="whitespace-pre-line">
					{lines.join("\n")}
				</TooltipContent>
			</Tooltip>
		</TooltipProvider>
	);
}
