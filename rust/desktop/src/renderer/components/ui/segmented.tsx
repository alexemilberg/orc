import type { KeyboardEvent } from "react";
import type { LucideIcon } from "lucide-react";
import { cn } from "../../lib/utils";

/** A choice of a few views by icon, in a toolbar; with `showLabels`, by icon and name, in a form. The arrow keys move the choice. */
export function Segmented<T extends string>({ label, value, options, onChange, showLabels = false }: { showLabels?: boolean; label: string; value: T; options: readonly { value: T; label: string; Icon: LucideIcon }[]; onChange: (value: T) => void }) {
	const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
		const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
		if (!step) return;
		e.preventDefault();
		const at = (options.findIndex((o) => o.value === value) + step + options.length) % options.length;
		e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]')[at]?.focus();
		onChange(options[at]!.value);
	};
	return (
		<div role="radiogroup" aria-label={label} onKeyDown={onKeyDown} className={cn("flex shrink-0 items-center gap-0.5 rounded-md bg-foreground/[0.05] p-0.5", showLabels ? "h-7" : "h-6")}>
			{options.map(({ value: option, label: name, Icon }) => {
				const checked = option === value;
				return (
					<button
						key={option}
						type="button"
						role="radio"
						aria-checked={checked}
						aria-label={name}
						title={showLabels ? undefined : name}
						tabIndex={checked ? 0 : -1}
						onClick={() => onChange(option)}
						className={cn(
							"flex h-full items-center justify-center rounded-[5px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring",
							showLabels ? "gap-1.5 px-2.5 text-control" : "w-7",
							checked ? "bg-interactive-active text-foreground" : "hover:text-foreground",
						)}
					>
						<Icon aria-hidden size={14} />
						{showLabels ? name : null}
					</button>
				);
			})}
		</div>
	);
}
