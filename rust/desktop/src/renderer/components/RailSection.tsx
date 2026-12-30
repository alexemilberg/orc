import { useId, type ReactNode } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";

/** A collapsible section of the chat's right rail. Its header is the whole row; row lists inside it reach the rail's edges with `-mx-3`. `action` is a small button right after the title. */
export function Section({ title, meta, action, open, onToggle, children }: { title: string; meta?: string; action?: ReactNode; open: boolean; onToggle: () => void; children: ReactNode }) {
	const id = useId();
	const Chevron = open ? ChevronDown : ChevronRight;
	return (
		<section className="flex flex-col border-b border-border">
			<div className="relative">
				<button
					type="button"
					aria-expanded={open}
					aria-controls={id}
					onClick={onToggle}
					className="flex h-8 w-full items-center gap-2 px-3 text-left text-label text-muted-foreground outline-none select-none hover:bg-interactive-hover focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
				>
					<span className="min-w-0 flex-1">{title}</span>
					{meta ? <span className="shrink-0 font-mono text-caption tabular-nums text-passive">{meta}</span> : null}
					<Chevron aria-hidden size={12} className="shrink-0 text-passive" />
				</button>
				{/* Laid over the header, which is itself a button: the hidden title keeps the action right after the shown one. */}
				{action ? (
					<div className="pointer-events-none absolute inset-y-0 left-3 flex items-center gap-1 text-label">
						<span aria-hidden className="invisible">
							{title}
						</span>
						<span className="pointer-events-auto flex">{action}</span>
					</div>
				) : null}
			</div>
			{open ? (
				<div id={id} className="min-w-0 px-3 pt-0.5 pb-3">
					{children}
				</div>
			) : null}
		</section>
	);
}

/** What a section says when it has nothing to list. */
export function Empty({ children }: { children: ReactNode }) {
	return <p className="m-0 px-1.5 text-label text-passive">{children}</p>;
}
