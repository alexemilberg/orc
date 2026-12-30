import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { MarkdownDocument } from "../components/ChatMarkdown";
import { base64Size, draftState, editDraft, findAnchor, headingAnchor, isMarkdownPath, nextZoom, parseMarkdownView, resolveFromDocument, withFrontMatter, withLineEndingsOf } from "./file-view";

describe("file kinds", () => {
	it("knows markdown by its name", () => {
		expect(["README.md", "a/B.MARKDOWN", "md", "a.mdx", "a.md.txt"].map(isMarkdownPath)).toEqual([true, true, false, false, false]);
	});
	it("reads a size from base64", () => {
		expect([base64Size("AQIA"), base64Size("AQ=="), base64Size("A".repeat(4096)), base64Size("A".repeat(4 * 1024 * 1024))]).toEqual(["3 B", "1 B", "3 KB", "3.0 MB"]);
	});
});

describe("nextZoom", () => {
	it("goes to the next step from a step, between steps and at the ends", () => {
		expect([nextZoom(1, 1), nextZoom(1, -1), nextZoom(0.6, 1), nextZoom(0.6, -1), nextZoom(0.7499, 1)]).toEqual([1.5, 0.75, 0.75, 0.5, 1]);
		expect([nextZoom(16, 1), nextZoom(0.05, -1), nextZoom(0.05, 1)]).toEqual([16, 0.05, 0.1]);
	});
});

describe("resolveFromDocument", () => {
	it.each([
		["README.md", "docs/a.md", "docs/a.md"],
		["docs/guide/a.md", "./b.md", "docs/guide/b.md"],
		["docs/guide/a.md", "../img/x.png", "docs/img/x.png"],
		["docs/a.md", "/rust/README.md", "rust/README.md"],
		["docs/a.md", "../../secret", "../secret"],
		["docs/a.md", "C:\\x\\y.md", "C:/x/y.md"],
	])("%s → %s", (doc, target, path) => expect(resolveFromDocument(doc, target)).toBe(path));
});

describe("anchors", () => {
	it("match a heading as code hosts name it", () => {
		expect(headingAnchor("What's new in 1.0?")).toBe("whats-new-in-10");
		expect(findAnchor(["Setup", "Use", "Setup"], "setup-1")).toBe(2);
		expect(findAnchor(["Setup"], "nope")).toBe(-1);
	});
});

describe("editing", () => {
	it("keeps the file's line endings", () => {
		expect(withLineEndingsOf("a\nb\n", "x\r\ny\r\n")).toBe("a\r\nb\r\n");
		expect(withLineEndingsOf("a\nb\n", "x\ny\n")).toBe("a\nb\n");
		expect(withLineEndingsOf("a\nb\n", "x")).toBe("a\nb\n");
	});
	it("tells an unsaved edit from a conflict", () => {
		const draft = editDraft(null, "a\r\n", "ab\n");
		expect(draft).toEqual({ text: "ab\n", base: "a\r\n" });
		expect(draftState(draft, "a\r\n")).toBe("unsaved");
		expect(draftState(draft, "z\r\n")).toBe("conflict");
		// Typing on does not settle a conflict; the file catching up with the edit does.
		expect(draftState(editDraft(draft, "z\r\n", "abc\n"), "z\r\n")).toBe("conflict");
		expect(draftState(draft, "ab\r\n")).toBe("clean");
		expect(draftState(editDraft(draft, "ab\r\n", "abc\n"), "ab\r\n")).toBe("unsaved");
		expect(editDraft(draft, "a\r\n", "a\n")).toBeNull();
	});
	it("opens in the preview until another view is chosen", () => {
		expect([parseMarkdownView(null), parseMarkdownView("split"), parseMarkdownView("x")]).toEqual(["preview", "split", "preview"]);
	});
});

describe("MarkdownDocument", () => {
	const render = (text: string) => renderToStaticMarkup(createElement(MarkdownDocument, { text, sessionId: "s", path: "docs/a.md", onOpenFile: () => {} }));

	it("shows front matter as a block, not as a heading", () => {
		expect(withFrontMatter("# a\n---\n")).toBe("# a\n---\n");
		const html = render("---\nname: x\n---\n\n# Title\n");
		expect(html).toContain("language-yaml");
		expect(html).toContain("<h1>Title</h1>");
		expect(html).not.toContain("<h2>");
	});
	it("opens links from the document's folder", () => {
		expect(render("[b](../b.md#x)")).toContain('title="Open b.md"');
	});
	it("leaves comments out and other HTML as text", () => {
		const html = render("<!-- hidden -->\n\none <!-- too --> <b>two</b>");
		expect(html).not.toContain("hidden");
		expect(html).not.toContain("too");
		expect(html).toContain("&lt;b&gt;");
	});
	it("never loads an image from the web", () => {
		const html = render("![CI](https://example.com/badge.svg)");
		expect(html).not.toContain("<img");
		expect(html).toContain("CI");
	});
});
