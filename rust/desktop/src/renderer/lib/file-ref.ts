/** Files that replies name: links to them, and paths in inline code. */

import { languageForPath } from "./diff-highlight";

export interface FileRef {
	/** Relative to the worktree, or absolute. */
	path: string;
	/** 1-based. */
	line?: number;
}

/** `:12`, `:12:5`, `:12-20`, `#L12`, `#L12-L20` or `#L12C5` at the end of a path. */
const LINE = /(?::(\d+)(?::\d+)?(?:-\d+)?|#L(\d+)(?:C\d+)?(?:-L?\d+(?:C\d+)?)?)$/;
/** Text files without a grammar here; with `languageForPath`, the extensions inline code may have. */
const TEXT_FILE = /\.(?:astro|cfg|cmake|conf|csv|dart|editorconfig|env|ex|exs|gitattributes|gitignore|gradle|hcl|lock|log|mod|prisma|proto|sln|sum|tf|tsv|txt|zig)$/i;
/** Files that go by a bare name, for `Makefile:3`. */
const BARE_NAME = /^(?:\w*file|license|readme|changelog|copying|authors|codeowners)$/i;
/** A path that starts at a web host: `github.com/me/repo.js`. */
const HOST = /^(?:[\w-]+\.)+(?:ai|app|co|com|dev|gg|io|net|org|sh)[\\/]/i;
const DRIVE = /^[a-z]:[\\/]/i;

function decode(text: string): string {
	try {
		return decodeURIComponent(text);
	} catch {
		return text;
	}
}

function split(text: string): FileRef {
	const match = LINE.exec(text);
	if (!match) return { path: text };
	return { path: text.slice(0, match.index), line: Number(match[1] ?? match[2]) || undefined };
}

/** The file a markdown link leads to; null for a web address, an anchor or anything else. */
export function linkFileRef(href: string | undefined): FileRef | null {
	if (!href || /^(?:#|\?|\/\/|\\\\)/.test(href)) return null;
	let target = href;
	if (/^file:/i.test(target)) {
		// `file:///C:/a` and `file:///a`; one with a host is another machine's.
		const local = /^file:\/\/(?:localhost)?(\/.*)$/i.exec(target);
		if (!local) return null;
		target = local[1]!;
	}
	const { path: raw, line } = split(target);
	// The rest of a query or an anchor is not part of the file's name.
	const path = decode(raw.replace(/[?#].*$/, "")).replace(/^\/(?=[a-z]:[\\/])/i, "");
	if (!path || /^[\\/]{2}/.test(path)) return null;
	// What still has a colon is another scheme (`mailto:`), unless it is a drive.
	if (!DRIVE.test(path) && path.includes(":")) return null;
	// `tel:123` and `localhost:3000` read like a name and a line: ask for a file's name. `#L3` is only ever a line.
	if (line && !/#L[^#]*$/.test(target) && !/[\\/.]/.test(path) && !BARE_NAME.test(path)) return null;
	return { path, line };
}

/** The file inline code names. Only a path with a folder and a known kind of file counts, so `and/or`, `foo.bar` and `application/vnd.api` stay code. */
export function codeFileRef(code: string): FileRef | null {
	if (/[\s*<>|"'`$(){}]/.test(code) || code.includes("://")) return null;
	const { path, line } = split(code);
	if (/^[\\/]{2}/.test(path) || path.replace(DRIVE, "").includes(":")) return null;
	// The home folder and web hosts are never in the worktree.
	if (!/[\\/]/.test(path) || path.startsWith("~") || HOST.test(path)) return null;
	return languageForPath(path) || TEXT_FILE.test(path) ? { path, line } : null;
}
