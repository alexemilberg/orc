import { describe, expect, it } from "vitest";
import { buildTree, parentFolders, treeKey, treeRows } from "./file-tree";

const tree = buildTree(["README.md", "src/lib.rs", "src/parser/b10.rs", "src/parser/b2.rs", "a.txt", "docs/x.md"]);
const shown = (open: string[]) => treeRows(tree, new Set(open)).map((r) => `${r.level} ${r.node.path}`);

describe("file tree", () => {
	it("puts folders first and sorts by name, numbers in order", () => {
		expect(shown([])).toEqual(["1 docs", "1 src", "1 a.txt", "1 README.md"]);
		expect(shown(["src", "src/parser"])).toEqual(["1 docs", "1 src", "2 src/parser", "3 src/parser/b2.rs", "3 src/parser/b10.rs", "2 src/lib.rs", "1 a.txt", "1 README.md"]);
	});

	it("shows nothing of a folder inside a closed one", () => {
		expect(shown(["src/parser"])).toHaveLength(4);
	});

	it("names the folders to open for a file", () => {
		expect(parentFolders("src/parser/b2.rs")).toEqual(["src", "src/parser"]);
		expect(parentFolders("a.txt")).toEqual([]);
	});

	it("moves with the arrow keys", () => {
		const rows = treeRows(tree, new Set(["src"])); // docs, src, src/parser, src/lib.rs, a.txt, README.md
		expect(treeKey(rows, 0, "ArrowUp")).toBeNull();
		expect(treeKey(rows, 0, "ArrowRight")).toEqual({ toggle: "docs" });
		expect(treeKey(rows, 1, "ArrowRight")).toEqual({ focus: 2 });
		expect(treeKey(rows, 1, "ArrowLeft")).toEqual({ toggle: "src" });
		expect(treeKey(rows, 3, "ArrowLeft")).toEqual({ focus: 1 });
		expect(treeKey(rows, 3, "ArrowRight")).toBeNull();
		expect(treeKey(rows, 4, "ArrowLeft")).toBeNull();
		expect(treeKey(rows, 0, "End")).toEqual({ focus: 5 });
	});
});
