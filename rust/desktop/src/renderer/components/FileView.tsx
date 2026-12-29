import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ElementContent } from "hast";
import { CircleAlert, LoaderCircle } from "lucide-react";
import { cn } from "@/lib/utils";
import type { WorkspaceFileText } from "../../shared/bridge";
import { api } from "../lib/api";
import type { FileTab } from "../lib/chat-tabs";
import { useCodeView } from "../lib/code-view";
import { highlightLines, languageForPath } from "../lib/diff-highlight";
import { splitLines } from "../lib/line-diff";
import { gitErrorText } from "../lib/workspace-git";
import { CopyButton } from "./CopyButton";
import { CodeText, DiffNote } from "./DiffLines";
import { FilePath } from "./FilePath";

/** Lines are drawn in blocks of this many, and the browser skips the blocks out of view. */
const BLOCK = 200;

/** The widest line in `ch`, with tabs to every 8th column and wide (CJK) characters as two. */
function columns(lines: string[]): number {
	let widest = 0;
	for (const line of lines) {
		let at = 0;
		for (let i = 0; i < line.length; i++) at += line[i] === "\t" ? 8 - (at % 8) : line.charCodeAt(i) >= 0x1100 ? 2 : 1;
		if (at > widest) widest = at;
	}
	return widest;
}

/**
 * The file tab's panel. Once shown it stays mounted, hidden, while another tab
 * is selected, so the reader's place survives.
 */
export function FilePanel({ sessionId, file, active, refreshKey }: { sessionId: string; file: FileTab["file"]; active: boolean; refreshKey: string }) {
	// A tab kept from an earlier visit to the chat loads only when it is selected.
	const [shown, setShown] = useState(active);
	if (active && !shown) setShown(true);
	if (!active && !shown) return null;
	return (
		<div role="tabpanel" aria-label={file.display} inert={!active} className={cn("absolute inset-0 z-10 flex flex-col bg-background", !active && "invisible")}>
			<FileView sessionId={sessionId} file={file} active={active} refreshKey={refreshKey} />
		</div>
	);
}

/**
 * A file's tab: the whole file as it is now, read-only, drawn like the diffs.
 * With a line it opens there. `refreshKey` changes when the agent may have
 * changed the file, to load it again; hidden, it waits until it is shown.
 */
function FileView({ sessionId, file, active, refreshKey }: { sessionId: string; file: FileTab["file"]; active: boolean; refreshKey: string }) {
	const [data, setData] = useState<WorkspaceFileText | null>(null);
	const [error, setError] = useState<string | null>(null);
	const scroller = useRef<HTMLDivElement>(null);
	const view = useCodeView();

	const loadedFor = useRef<string | null>(null);
	useEffect(() => {
		if (!active || loadedFor.current === refreshKey) return;
		let current = true;
		void api.readWorkspaceFile(sessionId, file.path).then((res) => {
			if (!current) return;
			if (res.ok) {
				setData(res.data);
				loadedFor.current = refreshKey;
			}
			setError(res.ok ? null : gitErrorText(res.error));
		});
		return () => {
			current = false;
		};
	}, [sessionId, file.path, active, refreshKey]);

	const text = data?.text;
	const lines = useMemo(() => splitLines(text ?? ""), [text]);
	const code = useMemo(() => highlightLines(text ?? "", languageForPath(file.path)), [text, file.path]);

	// To the line once per open: a reload keeps the reader's place.
	const scrolledFor = useRef<FileTab["file"] | null>(null);
	const ready = lines.length > 0 && !error;
	useLayoutEffect(() => {
		if (!ready || scrolledFor.current === file) return;
		scrolledFor.current = file;
		if (file.line) scroller.current?.querySelector(`[data-line="${Math.min(file.line, lines.length)}"]`)?.scrollIntoView({ block: "center", inline: "start" });
	}, [ready, file, lines.length]);

	return (
		<div className="flex min-h-0 flex-1 flex-col">
			<div className="flex h-8 shrink-0 items-center gap-3 border-b border-border px-3 text-label text-muted-foreground" title={file.display}>
				<FilePath path={file.display} />
				{ready ? <span className="shrink-0 tabular-nums">{`${lines.length} ${lines.length === 1 ? "line" : "lines"}`}</span> : null}
				{text && !error ? <CopyButton text={text} label="Copy file" /> : null}
			</div>
			<div ref={scroller} {...view} tabIndex={0} role="region" aria-label="File contents" className="code-view min-h-0 flex-1 overflow-auto outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset">
				{error ? (
					<DiffNote>
						<span role="alert" className="flex items-center gap-2 text-destructive">
							<CircleAlert aria-hidden size={14} className="shrink-0" />
							{error}
						</span>
					</DiffNote>
				) : !data ? (
					<DiffNote>
						<span role="status" className="flex items-center gap-2">
							<LoaderCircle aria-hidden size={14} className="animate-spin motion-reduce:animate-none" />
							Loading the file
						</span>
					</DiffNote>
				) : data.omitted ? (
					<DiffNote>This file is binary or too large to show.</DiffNote>
				) : lines.length === 0 ? (
					<DiffNote>This file is empty.</DiffNote>
				) : (
					<FileLines lines={lines} code={code} line={file.line ? Math.min(file.line, lines.length) : undefined} />
				)}
			</div>
		</div>
	);
}

const FileLines = memo(function FileLines({ lines, code, line }: { lines: string[]; code: ElementContent[][] | null; line?: number }) {
	// The blocks out of view give no width, so the widest line sets it: else scrolling down would move the view sideways.
	const width = useMemo(() => columns(lines), [lines]);
	const blocks = [];
	for (let start = 0; start < lines.length; start += BLOCK) {
		const count = Math.min(BLOCK, lines.length - start);
		blocks.push(
			<div key={start} style={{ contentVisibility: "auto", containIntrinsicHeight: `calc(${count} * var(--code-line))` }}>
				{lines.slice(start, start + count).map((text, i) => {
					const number = start + i + 1;
					return (
						<div key={number} data-line={number} aria-current={number === line || undefined} className={cn("flex h-(--code-line) pr-6", number === line && "bg-interactive-active")}>
							<span className="w-[8ch] shrink-0 pr-[2ch] text-right tabular-nums text-passive select-none">{number}</span>
							<span className="whitespace-pre">
								<CodeText nodes={code?.[number - 1]} text={text} />
							</span>
						</div>
					);
				})}
			</div>,
		);
	}
	return (
		<div className="code-highlight code-lines w-max py-1 pb-6" style={{ minWidth: `max(100%, calc(${width + 8}ch + var(--spacing) * 6))` }}>
			{blocks}
		</div>
	);
});
