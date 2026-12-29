/** The worktree's files as a tree, for the rail's Files view. Pure, so the rules are testable. */

export interface TreeNode {
	name: string;
	/** Relative to the worktree, with forward slashes; names the node. */
	path: string;
	/** Folders only. */
	children?: TreeNode[];
}

export interface TreeRow {
	node: TreeNode;
	/** 1 at the top. */
	level: number;
	open: boolean;
}

const names = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** Folders first, then files, each by name. */
export function buildTree(paths: readonly string[]): TreeNode[] {
	const root: TreeNode[] = [];
	const folders = new Map<string, TreeNode[]>([["", root]]);
	const childrenOf = (path: string): TreeNode[] => {
		const known = folders.get(path);
		if (known) return known;
		const cut = path.lastIndexOf("/");
		const children: TreeNode[] = [];
		folders.set(path, children);
		childrenOf(path.slice(0, Math.max(cut, 0))).push({ name: path.slice(cut + 1), path, children });
		return children;
	};
	for (const path of paths) {
		const cut = path.lastIndexOf("/");
		childrenOf(path.slice(0, Math.max(cut, 0))).push({ name: path.slice(cut + 1), path });
	}
	for (const children of folders.values()) {
		children.sort((a, b) => Number(!a.children) - Number(!b.children) || names.compare(a.name, b.name));
	}
	return root;
}

/** The rows on show, from the top: a folder's children follow it while it is open. */
export function treeRows(tree: readonly TreeNode[], open: ReadonlySet<string>, level = 1): TreeRow[] {
	return tree.flatMap((node) => {
		const isOpen = node.children !== undefined && open.has(node.path);
		const row = { node, level, open: isOpen };
		return isOpen ? [row, ...treeRows(node.children!, open, level + 1)] : [row];
	});
}

/** The folders a path is in, outermost first. */
export function parentFolders(path: string): string[] {
	const parts = path.split("/").slice(0, -1);
	return parts.map((_, i) => parts.slice(0, i + 1).join("/"));
}

/** What an arrow key does on the row at `at`: focus another row, or open or close this folder. Null when nothing. */
export function treeKey(rows: readonly TreeRow[], at: number, key: string): { focus: number } | { toggle: string } | null {
	const row = rows[at];
	if (!row) return null;
	const focus = (to: number) => (to >= 0 && to < rows.length && to !== at ? { focus: to } : null);
	switch (key) {
		case "ArrowDown":
			return focus(at + 1);
		case "ArrowUp":
			return focus(at - 1);
		case "Home":
			return focus(0);
		case "End":
			return focus(rows.length - 1);
		case "ArrowRight":
			if (!row.node.children) return null;
			return row.open ? focus(at + 1) : { toggle: row.node.path };
		case "ArrowLeft":
			if (row.open) return { toggle: row.node.path };
			for (let i = at - 1; i >= 0; i--) if (rows[i]!.level < row.level) return focus(i);
			return null;
		default:
			return null;
	}
}
