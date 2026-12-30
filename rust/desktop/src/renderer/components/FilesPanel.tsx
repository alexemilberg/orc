import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { CircleAlert, LoaderCircle } from "lucide-react";
import { cn } from "@/lib/utils";
import type { SessionView, WorkspaceFiles } from "../../shared/bridge";
import { useCoalescedLoader } from "../hooks";
import { api } from "../lib/api";
import { buildTree, parentFolders, treeKey, treeRows } from "../lib/file-tree";
import { gitErrorText } from "../lib/workspace-git";
import { FileIcon, FolderIcon } from "./FileIcon";
import { Empty } from "./RailSection";

/** Each chat's open folders for this run of the app, and the file they were last opened for. */
const treeByChat = new Map<string, { open: ReadonlySet<string>; revealed?: string }>();

/**
 * The rail's Files view: the worktree's files as a tree, without those git
 * ignores. The file on show across the chat is marked, and its folders open
 * once when it changes, so the reader can still close them. Read again when
 * `refreshKey` changes and when the window gets focus back.
 */
export function FilesPanel({
	session,
	active,
	refreshKey,
	current,
	onOpenFile,
}: {
	session: SessionView;
	/** False while the rail is hidden: nothing is read until it shows. */
	active: boolean;
	refreshKey: string;
	/** The file on show, relative to the worktree. */
	current?: string;
	onOpenFile: (path: string) => void;
}) {
	const [data, setData] = useState<WorkspaceFiles | null>(null);
	const [error, setError] = useState<string | null>(null);
	const refresh = useCoalescedLoader(async () => {
		const res = await api.getWorkspaceFiles(session.id);
		setData(res.ok ? res.data : null);
		setError(res.ok ? null : gitErrorText(res.error));
	}, 1000);
	const workspaceState = session.workspace?.state;
	useEffect(() => {
		if (active) refresh();
	}, [active, refresh, refreshKey, workspaceState]);
	useEffect(() => {
		if (!active) return;
		window.addEventListener("focus", refresh);
		return () => window.removeEventListener("focus", refresh);
	}, [active, refresh]);

	const [open, setOpenState] = useState<ReadonlySet<string>>(() => treeByChat.get(session.id)?.open ?? new Set());
	const setOpen = (next: ReadonlySet<string>) => {
		treeByChat.set(session.id, { ...treeByChat.get(session.id), open: next });
		setOpenState(next);
	};
	useEffect(() => {
		if (!current || treeByChat.get(session.id)?.revealed === current) return;
		const next = new Set([...(treeByChat.get(session.id)?.open ?? []), ...parentFolders(current)]);
		treeByChat.set(session.id, { open: next, revealed: current });
		setOpenState(next);
	}, [session.id, current]);

	const tree = useMemo(() => buildTree(data?.files ?? []), [data]);
	const rows = useMemo(() => treeRows(tree, open), [tree, open]);

	const list = useRef<HTMLDivElement>(null);
	const currentShown = rows.some((row) => row.node.path === current);
	useEffect(() => {
		if (currentShown) list.current?.querySelector('[aria-current="true"]')?.scrollIntoView({ block: "nearest" });
	}, [current, currentShown]);

	// One row takes Tab; the arrow keys move between them.
	const [focused, setFocused] = useState<string | null>(null);
	const tabStop = [focused, current].find((path) => rows.some((row) => row.node.path === path)) ?? rows[0]?.node.path;
	const toggle = (path: string) => {
		const next = new Set(open);
		if (!next.delete(path)) next.add(path);
		setOpen(next);
	};
	const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
		if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
		const items = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="treeitem"]')];
		const move = treeKey(rows, items.indexOf(document.activeElement as HTMLElement), e.key);
		if (!move) return;
		e.preventDefault();
		if ("focus" in move) items[move.focus]?.focus();
		else toggle(move.toggle);
	};

	if (error) {
		return (
			<p role="status" className="m-0 flex items-start gap-2 px-4 py-1.5 text-label text-muted-foreground">
				<CircleAlert aria-hidden size={14} className="mt-px shrink-0" />
				<span className="min-w-0 break-words">{error}</span>
			</p>
		);
	}
	if (!data) {
		return (
			<p role="status" className="m-0 flex items-center gap-2 px-4 py-1.5 text-label text-muted-foreground">
				<LoaderCircle aria-hidden size={14} className="animate-spin motion-reduce:animate-none" />
				Reading the files
			</p>
		);
	}
	return (
		<div className="px-1.5">
			{rows.length === 0 ? <Empty>There are no files yet.</Empty> : null}
			<div ref={list} role="tree" aria-label="Files" className="-mx-1.5" onKeyDown={onKeyDown}>
				{rows.map(({ node, level, open: isOpen }) => {
					const folder = node.children !== undefined;
					const isCurrent = node.path === current;
					return (
						<button
							key={node.path}
							type="button"
							role="treeitem"
							aria-level={level}
							aria-expanded={folder ? isOpen : undefined}
							aria-current={isCurrent || undefined}
							tabIndex={node.path === tabStop ? 0 : -1}
							title={node.path}
							onFocus={() => setFocused(node.path)}
							onClick={() => (folder ? toggle(node.path) : onOpenFile(node.path))}
							style={{ paddingLeft: 12 + (level - 1) * 12 }}
							className={cn(
								"flex h-7 w-full items-center gap-1.5 pr-3 text-left text-label outline-none hover:bg-interactive-hover focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
								isCurrent && "bg-interactive-active hover:bg-interactive-active",
							)}
						>
							{folder ? <FolderIcon open={isOpen} /> : <FileIcon path={node.path} />}
							<span className="min-w-0 truncate">{node.name}</span>
						</button>
					);
				})}
			</div>
			{data.filesTotal > data.files.length ? <p className="m-0 px-1.5 pt-1 text-label text-passive">{`and ${data.filesTotal - data.files.length} more files, not listed`}</p> : null}
		</div>
	);
}
