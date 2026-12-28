import { useRef } from "react";
import { Slider as SliderPrimitive } from "radix-ui";

import { cn } from "@/lib/utils";

/**
 * A slider over a few named steps, with a dot for each. `onChange` gets the
 * step while dragging, `onCommit` once it is let go (or a key moves it). With no `value` the thumb
 * rests dimmed in the middle, and a click there (or Enter) picks that step.
 */
export function StepSlider({
	steps,
	value,
	label,
	onChange,
	onCommit,
	disabled = false,
	className,
}: {
	steps: string[];
	value: number | null;
	label: string;
	onChange: (step: number) => void;
	onCommit: (step: number) => void;
	disabled?: boolean;
	className?: string;
}) {
	const last = steps.length - 1;
	// One step has nowhere to go.
	const inert = disabled || last < 1;
	const unset = value === null;
	const at = value ?? Math.floor(last / 2);
	// The pointer's part is ours: the primitive commits the step last rendered,
	// which a quick drag is ahead of, and says nothing of a press on the resting
	// thumb. `step` is where the pointer has moved it, if it has.
	const pointer = useRef<{ down: boolean; step: number | null }>({ down: false, step: null });
	return (
		<SliderPrimitive.Root
			min={0}
			// One step still needs a track to sit on.
			max={Math.max(last, 1)}
			step={1}
			value={[at]}
			disabled={inert}
			onPointerDownCapture={() => {
				pointer.current = { down: !inert, step: null };
			}}
			onKeyDownCapture={() => {
				pointer.current = { down: false, step: null };
			}}
			onValueChange={([step]) => {
				if (!pointer.current.down) return;
				pointer.current.step = step;
				onChange(step);
			}}
			onValueCommit={([step]) => {
				if (!pointer.current.down) onCommit(step);
			}}
			onPointerUp={() => {
				const { down, step } = pointer.current;
				if (inert || !down) return;
				if (step !== null || unset) onCommit(step ?? at);
			}}
			className={cn("relative flex h-6 w-full touch-none items-center select-none data-disabled:opacity-50", className)}
		>
			<SliderPrimitive.Track className="relative h-1 grow rounded-full bg-foreground/15">
				<SliderPrimitive.Range className={cn("absolute h-full rounded-full bg-primary", unset && "bg-transparent")} />
			</SliderPrimitive.Track>
			{/* Inset by half the thumb, as the primitive keeps the thumb inside the track. */}
			<span aria-hidden="true" className="pointer-events-none absolute inset-x-2 flex justify-between">
				{steps.map((step, i) => (
					<span key={step} className="flex w-0 justify-center">
						<span className={cn("size-1 shrink-0 rounded-full", !unset && i <= at ? "bg-background" : "bg-foreground/40")} />
					</span>
				))}
			</span>
			<SliderPrimitive.Thumb
				aria-label={label}
				aria-valuetext={unset ? "Default" : steps[at]}
				onKeyDown={(e) => {
					if (!inert && unset && (e.key === "Enter" || e.key === " ")) {
						e.preventDefault();
						onCommit(at);
					}
				}}
				className={cn(
					"block size-4 rounded-full border-2 border-primary bg-background outline-none focus-visible:ring-2 focus-visible:ring-ring",
					unset && "border-foreground/40",
				)}
			/>
		</SliderPrimitive.Root>
	);
}
