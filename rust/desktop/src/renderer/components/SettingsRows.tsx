import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { cn } from "@/lib/utils";

// What every section of Settings is made of: groups of rows, and fields that
// save as they are left.

export function SettingsGroup({ title, children }: { title?: string; children: ReactNode }) {
	return (
		<section className="flex flex-col gap-(--size-settings-section-inner-gap)">
			{title ? <h2 className="px-(--settings-row-inset) text-sm font-medium leading-5 text-foreground">{title}</h2> : null}
			<div className="settings-grouped-rows flex flex-col">{children}</div>
		</section>
	);
}

/** A label, an optional muted line under it, the control at the trailing edge. */
export function SettingsRow({ label, description, children }: { label: string; description?: ReactNode; children: ReactNode }) {
	return (
		// Under 24rem of pane the control drops under its label rather than squeezing it.
		<div className="settings-row-bar flex-col items-stretch gap-2 @sm/pane:flex-row @sm/pane:items-center @sm/pane:gap-(--size-settings-row-icon-gap)">
			<div className="min-w-0 flex-1">
				<div className="text-sm leading-5 text-settings-label">{label}</div>
				{description ? <div className="mt-0.5 text-pretty text-control leading-row text-settings-muted">{description}</div> : null}
			</div>
			<div className="flex max-w-full min-w-0 shrink-0 items-center @sm/pane:max-w-[60%] @sm/pane:justify-end">{children}</div>
		</div>
	);
}

/** What went wrong, under the group it happened in. */
export function SettingsError({ children }: { children: ReactNode }) {
	return (
		<p role="alert" className="-mt-3 px-(--settings-row-inset) text-control text-error">
			{children}
		</p>
	);
}

/** Saves a field's text; resolves to why it could not, or null. */
export type SaveText = (text: string) => Promise<string | null>;

/**
 * Text that saves when its field is left (also by closing Settings), or with
 * Enter. Refused text stays in the field with the reason; Escape is the
 * dialog's.
 */
function useTextSetting(value: string, save: SaveText) {
	const [draft, setDraft] = useState(value);
	const [error, setError] = useState<string | null>(null);
	const state = useRef({ draft, value, save, tried: value });
	state.current.draft = draft;
	state.current.save = save;
	// A value saved elsewhere, or as the daemon cleaned it up.
	useEffect(() => {
		state.current.value = value;
		state.current.tried = value;
		setDraft(value);
		setError(null);
	}, [value]);
	const mounted = useRef(true);
	const commit = () => {
		const now = state.current;
		// Tried already: leaving the field again must not ask again.
		if (now.draft === now.tried) return;
		now.tried = now.draft;
		void now.save(now.draft).then((problem) => {
			if (mounted.current) setError(problem);
		});
	};
	const commitRef = useRef(commit);
	commitRef.current = commit;
	useEffect(() => {
		mounted.current = true;
		return () => {
			mounted.current = false;
			commitRef.current();
		};
	}, []);
	const change = (text: string) => {
		setDraft(text);
		setError(null);
	};
	return { draft, change, commit, error };
}

interface TextRowProps {
	label: string;
	description?: ReactNode;
	value: string;
	placeholder?: string;
	disabled?: boolean;
	maxLength?: number;
	onSave: SaveText;
}

/** A row with a short text at its end. */
export function TextRow({ label, description, value, placeholder, disabled, maxLength, onSave }: TextRowProps) {
	const { draft, change, commit, error } = useTextSetting(value, onSave);
	const errorId = useId();
	return (
		<SettingsRow
			label={label}
			description={
				error ? (
					<span id={errorId} role="alert" className="text-error">
						{error}
					</span>
				) : (
					description
				)
			}
		>
			<Input
				aria-label={label}
				aria-invalid={error !== null || undefined}
				aria-describedby={error ? errorId : undefined}
				value={draft}
				placeholder={placeholder}
				disabled={disabled}
				maxLength={maxLength}
				spellCheck={false}
				autoComplete="off"
				onChange={(e) => change(e.target.value)}
				onBlur={commit}
				onKeyDown={(e) => {
					if (e.key === "Enter" && !e.nativeEvent.isComposing) commit();
				}}
				className="h-7 w-full font-mono text-control @sm/pane:w-52"
			/>
		</SettingsRow>
	);
}

/** A row with its field under the label, for text that needs the width; `lines` above 1 is a text area. */
export function WideTextRow({ label, description, value, placeholder, disabled, maxLength, onSave, lines = 1 }: TextRowProps & { lines?: number }) {
	const { draft, change, commit, error } = useTextSetting(value, onSave);
	const id = useId();
	const field = {
		id,
		value: draft,
		placeholder,
		disabled,
		maxLength,
		spellCheck: false,
		"aria-invalid": error !== null || undefined,
		"aria-describedby": error || description ? `${id}-hint` : undefined,
		onBlur: commit,
	};
	return (
		<div className="settings-row-bar flex-col items-stretch gap-1.5">
			<label htmlFor={id} className="text-sm leading-5 text-settings-label">
				{label}
			</label>
			{lines > 1 ? (
				<textarea
					{...field}
					rows={lines}
					onChange={(e) => change(e.target.value)}
					className="w-full resize-none rounded-(--radius-control) border border-transparent bg-input/50 px-3 py-1.5 font-mono text-control leading-5 text-foreground outline-none placeholder:text-muted-foreground focus-visible:bg-interactive-hover disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:border-destructive"
				/>
			) : (
				<Input
					{...field}
					autoComplete="off"
					onChange={(e) => change(e.target.value)}
					onKeyDown={(e: KeyboardEvent) => {
						if (e.key === "Enter" && !e.nativeEvent.isComposing) commit();
					}}
					className="font-mono text-control"
				/>
			)}
			{error ? (
				<p id={`${id}-hint`} role="alert" className="text-control leading-row text-error">
					{error}
				</p>
			) : description ? (
				<p id={`${id}-hint`} className="text-pretty text-control leading-row text-settings-muted">
					{description}
				</p>
			) : null}
		</div>
	);
}

/** Which of several things (a computer, a project) the groups under it are about. */
export function SettingsScope({ label, value, options, onValueChange, className }: { label: string; value: string; options: { value: string; label: string }[]; onValueChange: (value: string) => void; className?: string }) {
	return (
		<div className={cn("flex items-center justify-between gap-3 px-(--settings-row-inset)", className)}>
			<h2 className="text-sm font-medium leading-5 text-foreground">{label}</h2>
			<Select label={label} value={value} options={options} onValueChange={onValueChange} />
		</div>
	);
}
