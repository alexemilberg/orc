import { memo, useDeferredValue, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import type { ElementContent } from "hast";
import { CircleAlert, Columns2, Eye, SquarePen } from "lucide-react";
import { cn } from "@/lib/utils";
import type { WorkspaceFileText } from "../../shared/bridge";
import { api } from "../lib/api";
import type { FileTab } from "../lib/chat-tabs";
import { useCodeView } from "../lib/code-view";
import { highlightLines } from "../lib/diff-highlight";
import type { FileRef } from "../lib/file-ref";
import { draftState, drafts, editDraft, findAnchor, setMarkdownView, toLf, useMarkdownView, withLineEndingsOf, type Draft, type MarkdownView } from "../lib/file-view";
import { isSaveShortcut, saveShortcutLabel } from "../lib/shortcuts";
import { gitErrorText } from "../lib/workspace-git";
import { MarkdownDocument } from "./ChatMarkdown";
import { CopyButton } from "./CopyButton";
import { CodeText } from "./DiffLines";
import { FileHeader } from "./FileHeader";
import { Button } from "./ui/button";
import { Segmented } from "./ui/segmented";

const VIEWS = [
	{ value: "editor", label: "Editor", Icon: SquarePen },
	{ value: "split", label: "Editor and preview", Icon: Columns2 },
	{ value: "preview", label: "Preview", Icon: Eye },
] as const;

/**
 * A markdown file: its source in an editor, the rendered document, or both
 * side by side. `disk` is the file as last read. An edit is a draft until it
 * is saved; when the agent changes the file meanwhile, the user chooses which
 * of the two to keep.
 */
export function MarkdownFile({
	sessionId,
	file,
	disk,
	onSaved,
	onStale,
	onOpenFile,
}: {
	sessionId: string;
	file: FileTab["file"];
	disk: string;
	onSaved: (file: WorkspaceFileText) => void;
	/** The file is not `disk` any more: read it again. */
	onStale: () => void;
	onOpenFile: (ref: FileRef) => void;
}) {
	const key = `${sessionId}\u0000${file.display}`;
	const [draft, showDraft] = useState<Draft | null>(() => drafts.get(key) ?? null);
	const setDraft = (next: Draft | null) => {
		if (next) drafts.set(key, next);
		else drafts.delete(key);
		showDraft(next);
	};
	const state = draftState(draft, disk);
	const text = useMemo(() => (draft && state !== "clean" ? draft.text : toLf(disk)), [draft, state, disk]);
	const [saving, setSaving] = useState(false);
	const [error, setError] = useState<string | null>(null);

	const save = async (overwrite = false) => {
		if (saving || state === "clean" || (state === "conflict" && !overwrite)) return;
		setSaving(true);
		setError(null);
		const res = await api.saveWorkspaceFile(sessionId, file.path, { baseText: disk, text: withLineEndingsOf(text, disk) });
		setSaving(false);
		if (res.ok) {
			// What was typed while it saved is a new edit of what was saved.
			const now = drafts.get(key);
			setDraft(now && now.text !== text ? { text: now.text, base: res.data.text ?? "" } : null);
			onSaved(res.data);
		} else if (res.error.code === "FILE_CHANGED") onStale();
		// A server from before editing has the path, but not the method.
		else setError(res.status === 405 ? "This chat's server runs an older orc that cannot save files. Update that server to edit here." : gitErrorText(res.error));
	};

	// A line to go to is in the source: until the reader picks a view, show that.
	const preferred = useMarkdownView();
	const [picked, setPicked] = useState<FileTab["file"] | null>(null);
	const view: MarkdownView = file.line && preferred === "preview" && picked !== file ? "editor" : preferred;
	const pick = (next: MarkdownView) => {
		setPicked(file);
		setMarkdownView(next);
	};

	const editor = useRef<HTMLDivElement>(null);
	const preview = useRef<HTMLDivElement>(null);
	// Side by side, the pane in use scrolls the other to the same part of the document.
	const leading = useRef<"editor" | "preview">("editor");
	const lead = (pane: "editor" | "preview") => {
		const take = () => {
			leading.current = pane;
		};
		return {
			onPointerEnter: take,
			onWheel: take,
			onKeyDown: take,
			onScroll: () => {
				const [from, to] = pane === "editor" ? [editor.current, preview.current] : [preview.current, editor.current];
				if (view !== "split" || leading.current !== pane || !from || !to) return;
				const room = from.scrollHeight - from.clientHeight;
				to.scrollTop = room > 0 ? (from.scrollTop / room) * (to.scrollHeight - to.clientHeight) : 0;
			},
		};
	};

	const lines = text.split("\n");
	const line = file.line ? Math.min(file.line, lines.length) : undefined;
	// To the line once per open: a reload keeps the reader's place.
	useLayoutEffect(() => {
		if (line) editor.current?.querySelector(`[data-line="${line}"]`)?.scrollIntoView({ block: "center" });
	}, [file]);

	const onKeyDown = (e: KeyboardEvent) => {
		if (!isSaveShortcut(e.nativeEvent)) return;
		e.preventDefault();
		void save();
	};

	const count = text.endsWith("\n") ? lines.length - 1 : text ? lines.length : 0;
	return (
		<div onKeyDown={onKeyDown} className="@container flex min-h-0 flex-1 flex-col">
			<FileHeader path={file.display} info={`${count} ${count === 1 ? "line" : "lines"}`}>
				{state === "unsaved" ? (
					<Button variant="secondary" size="xs" disabled={saving} title={`Save (${saveShortcutLabel()})`} onClick={() => void save()}>
						{saving ? "Saving" : "Save"}
					</Button>
				) : null}
				<CopyButton text={text} label="Copy file" />
				<Segmented label="View" value={view} options={VIEWS} onChange={pick} />
			</FileHeader>
			{state === "conflict" || error ? (
				<div role="alert" className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-3 py-1.5 text-label">
					<CircleAlert aria-hidden size={14} className={cn("shrink-0", error ? "text-destructive" : "text-warning")} />
					<span className="min-w-0 flex-1">{error ?? "This file changed while you were editing it."}</span>
					{state === "conflict" ? (
						<>
							<Button variant="destructive-ghost" size="xs" disabled={saving} onClick={() => setDraft(null)}>
								Discard my edits
							</Button>
							<Button variant="secondary" size="xs" disabled={saving} onClick={() => void save(true)}>
								Save mine over it
							</Button>
						</>
					) : null}
				</div>
			) : null}
			<div className="flex min-h-0 flex-1 flex-col @2xl:flex-row">
				{/* Out of view the editor stays, with its undo history and its place. */}
				<div {...lead("editor")} className={cn("flex min-h-0 min-w-0 flex-1 flex-col", view === "preview" && "hidden")}>
					<SourceEditor ref={editor} label={`Edit ${file.display}`} text={text} line={line} onScroll={lead("editor").onScroll} onChange={(next) => setDraft(editDraft(draft, disk, next))} />
				</div>
				{view === "editor" ? null : (
					<div
						ref={preview}
						{...lead("preview")}
						tabIndex={0}
						role="region"
						aria-label="Preview"
						onClick={(e) => followAnchor(e, preview.current)}
						className={cn("min-h-0 min-w-0 flex-1 overflow-auto outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset", view === "split" && "border-t border-border @2xl:border-t-0 @2xl:border-l")}
					>
						<Preview text={text} sessionId={sessionId} path={file.display} onOpenFile={onOpenFile} />
					</div>
				)}
			</div>
		</div>
	);
}

/** The document, a moment behind the typing when it is long. */
function Preview({ text, sessionId, path, onOpenFile }: { text: string; sessionId: string; path: string; onOpenFile: (ref: FileRef) => void }) {
	const shown = useDeferredValue(text);
	if (!shown.trim()) return <p className="m-0 px-6 py-5 text-label text-muted-foreground">Nothing to preview.</p>;
	return (
		<div className="mx-auto max-w-3xl px-6 py-5">
			<MarkdownDocument text={shown} sessionId={sessionId} path={path} onOpenFile={onOpenFile} />
		</div>
	);
}

/** A link to a heading (or a footnote) scrolls there. */
function followAnchor(e: MouseEvent, root: HTMLElement | null) {
	const href = (e.target as Element).closest?.("a[href^='#']")?.getAttribute("href");
	if (!href || !root) return;
	e.preventDefault();
	let anchor = href.slice(1);
	try {
		anchor = decodeURIComponent(anchor);
	} catch {
		// Not encoded: as it is.
	}
	const headings = [...root.querySelectorAll("h1, h2, h3, h4, h5, h6")];
	const target = (anchor && root.querySelector(`#${CSS.escape(anchor)}`)) || headings[findAnchor(headings.map((h) => h.textContent ?? ""), anchor)];
	target?.scrollIntoView({ block: "start" });
}

/**
 * A plain text editor with line numbers and syntax colours: a textarea with
 * see-through text, exactly over the same text drawn in colour. Long lines
 * wrap, in both alike, and the scroller around them moves both.
 */
function SourceEditor({ ref, label, text, line, onChange, onScroll }: { ref: React.Ref<HTMLDivElement>; label: string; text: string; line?: number; onChange: (text: string) => void; onScroll: () => void }) {
	const view = useCodeView();
	const lines = useMemo(() => text.split("\n"), [text]);
	const code = useMemo(() => highlightLines(text, "markdown"), [text]);
	const layer = "[grid-area:1/1] min-w-0 pr-6 pl-[8ch] whitespace-pre-wrap wrap-anywhere";
	return (
		<div ref={ref} {...view} onScroll={onScroll} className="code-view min-h-0 flex-1 overflow-auto">
			<div className="code-highlight code-lines grid min-h-full grid-cols-[minmax(0,1fr)] pt-1 pb-6">
				<div aria-hidden className={cn(layer, "pointer-events-none")}>
					{lines.map((content, i) => (
						<SourceLine key={i} number={i + 1} text={content} nodes={code?.[i]} active={i + 1 === line} />
					))}
				</div>
				{/* Positioned, as the lines are, to stand over them and take the mouse. */}
				<textarea
					aria-label={label}
					value={text}
					onChange={(e) => onChange(e.target.value)}
					spellCheck={false}
					autoComplete="off"
					className={cn(layer, "relative m-0 block h-full w-full resize-none overflow-hidden border-0 bg-transparent py-0 text-transparent caret-(--color-text-primary) outline-none selection:bg-ring/35 selection:text-transparent")}
				/>
			</div>
		</div>
	);
}

const SourceLine = memo(function SourceLine({ number, text, nodes, active }: { number: number; text: string; nodes: ElementContent[] | undefined; active: boolean }) {
	return (
		<div data-line={number} className={cn("relative min-h-(--code-line)", active && "bg-interactive-active")}>
			<span className="absolute top-0 -left-[8ch] w-[8ch] pr-[2ch] text-right tabular-nums text-passive select-none">{number}</span>
			<CodeText nodes={nodes} text={text} />
		</div>
	);
});
