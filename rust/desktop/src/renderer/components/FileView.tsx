import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ElementContent } from "hast";
import { CircleAlert, Code2, Image as ImageIcon, LoaderCircle } from "lucide-react";
import { cn } from "@/lib/utils";
import type { WorkspaceFileText } from "../../shared/bridge";
import { api } from "../lib/api";
import type { FileTab } from "../lib/chat-tabs";
import { useCodeView } from "../lib/code-view";
import { dataUrl } from "../lib/attachments";
import { highlightLines, languageForPath } from "../lib/diff-highlight";
import type { FileRef } from "../lib/file-ref";
import { base64Size, isMarkdownPath, isSvgPath, svgUrl } from "../lib/file-view";
import { splitLines } from "../lib/line-diff";
import { gitErrorText } from "../lib/workspace-git";
import { CopyButton } from "./CopyButton";
import { CodeText, DiffNote } from "./DiffLines";
import { FileHeader } from "./FileHeader";
import { ImageView } from "./ImageView";
import { MarkdownFile } from "./MarkdownFile";
import { Segmented } from "./ui/segmented";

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
export function FilePanel(props: FileViewProps) {
	const { file, active } = props;
	// A tab kept from an earlier visit to the chat loads only when it is selected.
	const [shown, setShown] = useState(active);
	if (active && !shown) setShown(true);
	if (!active && !shown) return null;
	return (
		<div role="tabpanel" aria-label={file.display} inert={!active} className={cn("absolute inset-0 z-10 flex flex-col bg-background", !active && "invisible")}>
			<FileView {...props} />
		</div>
	);
}

interface FileViewProps {
	sessionId: string;
	file: FileTab["file"];
	active: boolean;
	refreshKey: string;
	/** The user saved an edit. */
	onSaved: () => void;
	/** A link in a document leads to another file. */
	onOpenFile: (ref: FileRef) => void;
}

const SVG_VIEWS = [
	{ value: "source", label: "Source", Icon: Code2 },
	{ value: "image", label: "Image", Icon: ImageIcon },
] as const;

/**
 * A file's tab: the whole file as it is now. An image is drawn, markdown can be
 * edited and previewed (MarkdownFile), and anything else is read-only text drawn
 * like the diffs. With a line it opens there. `refreshKey` changes when the agent may have
 * changed the file, to load it again; hidden, it waits until it is shown.
 */
function FileView({ sessionId, file, active, refreshKey, onSaved, onOpenFile }: FileViewProps) {
	const [data, setData] = useState<WorkspaceFileText | null>(null);
	const [error, setError] = useState<string | null>(null);
	const scroller = useRef<HTMLDivElement>(null);
	const view = useCodeView();

	const loadedFor = useRef<string | null>(null);
	/** Only the last read counts, and none from before a save. */
	const reads = useRef(0);
	const load = useCallback(async () => {
		const read = ++reads.current;
		const res = await api.readWorkspaceFile(sessionId, file.path);
		if (read !== reads.current) return;
		if (res.ok) {
			setData(res.data);
			loadedFor.current = refreshKey;
		}
		setError(res.ok ? null : gitErrorText(res.error));
	}, [sessionId, file.path, refreshKey]);
	useEffect(() => {
		if (!active || loadedFor.current === refreshKey) return;
		void load();
		return () => {
			reads.current++;
		};
	}, [active, refreshKey, load]);
	const saved = (next: WorkspaceFileText) => {
		reads.current++;
		setData(next);
		onSaved();
	};

	const [svgView, setSvgView] = useState<"source" | "image">(file.line ? "source" : "image");
	const text = data?.text;
	const markdown = isMarkdownPath(file.path);
	const plain = markdown ? "" : (text ?? "");
	const lines = useMemo(() => splitLines(plain), [plain]);
	const code = useMemo(() => highlightLines(plain, languageForPath(file.path)), [plain, file.path]);

	// To the line once per open: a reload keeps the reader's place.
	const scrolledFor = useRef<FileTab["file"] | null>(null);
	const ready = lines.length > 0 && !error;
	useLayoutEffect(() => {
		if (!ready || scrolledFor.current === file) return;
		scrolledFor.current = file;
		if (file.line) scroller.current?.querySelector(`[data-line="${Math.min(file.line, lines.length)}"]`)?.scrollIntoView({ block: "center", inline: "start" });
	}, [ready, file, lines.length]);

	const svgSwitch = text && isSvgPath(file.path) ? <Segmented label="View" value={svgView} options={SVG_VIEWS} onChange={setSvgView} /> : null;
	if (!error && data?.image) return <ImageView path={file.display} src={dataUrl(data.image)} size={base64Size(data.image.data)} />;
	if (!error && text && svgSwitch && svgView === "image") {
		return (
			<ImageView path={file.display} src={svgUrl(text)}>
				{svgSwitch}
			</ImageView>
		);
	}
	if (!error && markdown && text !== undefined) return <MarkdownFile sessionId={sessionId} file={file} disk={text} onSaved={saved} onStale={() => void load()} onOpenFile={onOpenFile} />;

	return (
		<div className="flex min-h-0 flex-1 flex-col">
			<FileHeader path={file.display} info={ready ? `${lines.length} ${lines.length === 1 ? "line" : "lines"}` : undefined}>
				{text && !error ? <CopyButton text={text} label="Copy file" /> : null}
				{error ? null : svgSwitch}
			</FileHeader>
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
