/**
 * The rules of the file tab's viewers: which files are images or markdown,
 * how a markdown document's own links resolve, and what an edited file is
 * saved as. Pure but for the reader's last choice of view.
 */

import { useSyncExternalStore } from "react";

export const isMarkdownPath = (path: string) => /\.(?:md|markdown|mdown|mkd)$/i.test(path);
export const isSvgPath = (path: string) => /\.svg$/i.test(path);

/** An SVG's source as an image. In an `<img>` its scripts and links to elsewhere do nothing. */
export const svgUrl = (source: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(source)}`;

/** `1.4 MB`, from the length of its base64. */
export function base64Size(data: string): string {
	const bytes = (data.length / 4) * 3 - (/=*$/.exec(data)?.[0].length ?? 0);
	if (bytes < 1024) return `${bytes} B`;
	return bytes < 1024 * 1024 ? `${Math.round(bytes / 1024)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

// ── Zoom ──

const ZOOM_STEPS = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8, 16];

/** The next zoom step above (or below) a scale; the scale itself at the end. */
export function nextZoom(scale: number, direction: 1 | -1): number {
	// A scale a hair off a step (a fitted 0.7499) counts as on it.
	const found = direction > 0 ? ZOOM_STEPS.find((step) => step > scale * 1.01) : ZOOM_STEPS.filter((step) => step < scale * 0.99).at(-1);
	return found ?? scale;
}

// ── Markdown documents ──

/**
 * Where a document's link or image leads, relative to the worktree: from the
 * document's own folder, or with a leading slash from the worktree, as code
 * hosts read it. A Windows drive path is left alone.
 */
export function resolveFromDocument(document: string, target: string): string {
	const path = target.replace(/\\/g, "/");
	if (/^[a-z]:\//i.test(path)) return path;
	const from = document.replace(/\\/g, "/");
	const out = path.startsWith("/") ? [] : from.split("/").slice(0, -1);
	for (const part of path.split("/")) {
		if (part === "..") {
			// Above the worktree stays visible in the path, for the daemon to refuse.
			if (out.length > 0 && out.at(-1) !== "..") out.pop();
			else out.push(part);
		} else if (part && part !== ".") out.push(part);
	}
	return out.join("/");
}

/** The document with its front matter as a YAML block; markdown alone would read it as a rule and a heading. */
export function withFrontMatter(text: string): string {
	const match = /^\uFEFF?---[ \t]*\n([\s\S]*?)\n(?:---|\.\.\.)[ \t]*(?:\n|$)/.exec(text);
	return match ? `~~~~yaml\n${match[1]}\n~~~~\n${text.slice(match[0].length)}` : text;
}

/** The anchor code hosts give a heading: `## What's new?` is `#whats-new`. */
export function headingAnchor(text: string): string {
	return text
		.trim()
		.toLowerCase()
		.replace(/[^\p{L}\p{M}\p{N}\p{Pc} -]/gu, "")
		.replace(/ /g, "-");
}

/** Which of the headings an anchor names, by index; a repeated heading is `name-1`, `name-2`. -1 for none. */
export function findAnchor(headings: readonly string[], anchor: string): number {
	const seen = new Map<string, number>();
	return headings.findIndex((heading) => {
		const base = headingAnchor(heading);
		const count = seen.get(base) ?? 0;
		seen.set(base, count + 1);
		return (count ? `${base}-${count}` : base) === anchor.toLowerCase();
	});
}

// ── Editing ──

/** The text as a textarea holds it, which knows no other line ending. */
export const toLf = (text: string) => text.replace(/\r\n?/g, "\n");

/** Edited text with the line endings its file has (the more common one when mixed). */
export function withLineEndingsOf(text: string, file: string): string {
	const crlf = file.match(/\r\n/g)?.length ?? 0;
	const all = file.match(/\n/g)?.length ?? 0;
	return crlf * 2 > all ? text.replace(/\n/g, "\r\n") : text;
}

/** An edit not saved yet. */
export interface Draft {
	text: string;
	/** The file's text when the edit began. */
	base: string;
}

/** What an edit is against the file as it is now. In a conflict both changed. */
export function draftState(draft: Draft | null, disk: string): "clean" | "unsaved" | "conflict" {
	if (!draft || draft.text === toLf(disk)) return "clean";
	return draft.base === disk ? "unsaved" : "conflict";
}

/** The draft after the user changed the text; null once it is the file's again. */
export function editDraft(draft: Draft | null, disk: string, text: string): Draft | null {
	const base = draft && draftState(draft, disk) !== "clean" ? draft.base : disk;
	return text === toLf(disk) ? null : { text, base };
}

/** Unsaved edits by chat and file, so that leaving the file or the chat keeps them while the window is open. */
export const drafts = new Map<string, Draft>();

// ── The markdown view ──

export const MARKDOWN_VIEWS = ["editor", "split", "preview"] as const;
export type MarkdownView = (typeof MARKDOWN_VIEWS)[number];

const VIEW_KEY = "orc.markdown-view";

export function parseMarkdownView(raw: string | null): MarkdownView {
	return MARKDOWN_VIEWS.find((view) => view === raw) ?? "preview";
}

let chosen: MarkdownView | null = null;
const listeners = new Set<() => void>();

function readView(): MarkdownView {
	if (chosen) return chosen;
	try {
		chosen = parseMarkdownView(localStorage.getItem(VIEW_KEY));
	} catch {
		chosen = "preview";
	}
	return chosen;
}

/** The view markdown files open in: the one last chosen. */
export function useMarkdownView(): MarkdownView {
	return useSyncExternalStore((listener) => {
		listeners.add(listener);
		return () => listeners.delete(listener);
	}, readView);
}

export function setMarkdownView(view: MarkdownView): void {
	chosen = view;
	try {
		localStorage.setItem(VIEW_KEY, view);
	} catch {
		// Storage is full or off: the choice lasts until the window closes.
	}
	for (const listener of listeners) listener();
}
