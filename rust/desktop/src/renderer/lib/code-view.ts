/**
 * How files and diffs look: font, size and syntax theme. Set in Settings →
 * Appearance, stored in localStorage (every window shares it) and applied to
 * the elements that spread `useCodeView()`. Without a choice they look like
 * the rest of the app.
 */
import { useInsertionEffect, useSyncExternalStore, type CSSProperties } from "react";
import { THEMES, isThemeStyle, type ThemeDefinition, type ThemePalette, type ThemeStyle } from "./theme-palettes";
import { deriveThemeTokens } from "./theme-tokens";

export const CODE_VIEW_KEY = "orc.code-view";

export const DEFAULT_CODE_SIZE = 12;
export const CODE_SIZES = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24] as const;

export interface CodeViewSettings {
	/** An installed font's family; null for the app's own code font. */
	font: string | null;
	/** In px. */
	size: number;
	/** null follows the app's theme. */
	theme: ThemeStyle | null;
}

export const DEFAULT_CODE_VIEW: CodeViewSettings = { font: null, size: DEFAULT_CODE_SIZE, theme: null };

/** A family name that is safe inside a quoted CSS string. */
function isFontName(value: unknown): value is string {
	return typeof value === "string" && value.trim() !== "" && value.length <= 100 && !/["\\\u0000-\u001f\u007f]/.test(value);
}

export function parseCodeView(raw: string | null): CodeViewSettings {
	let stored: unknown;
	try {
		stored = JSON.parse(raw ?? "null");
	} catch {
		return DEFAULT_CODE_VIEW;
	}
	if (!stored || typeof stored !== "object") return DEFAULT_CODE_VIEW;
	const { font, size, theme } = stored as Record<string, unknown>;
	return {
		font: isFontName(font) ? font : null,
		size: (CODE_SIZES as readonly unknown[]).includes(size) ? (size as number) : DEFAULT_CODE_SIZE,
		theme: isThemeStyle(theme) ? theme : null,
	};
}

function read(): CodeViewSettings {
	try {
		return parseCodeView(window.localStorage.getItem(CODE_VIEW_KEY));
	} catch {
		return DEFAULT_CODE_VIEW;
	}
}

let current: CodeViewSettings | null = null;
const listeners = new Set<() => void>();

function set(next: CodeViewSettings): void {
	current = next;
	for (const listener of listeners) listener();
}

// A change made in another window; `key` is null when it cleared storage. Listened to
// for as long as the window lives, so `current` never goes stale.
if (typeof window !== "undefined") {
	window.addEventListener("storage", (event) => {
		if (event.key === CODE_VIEW_KEY || event.key === null) set(read());
	});
}

export function setCodeView(change: Partial<CodeViewSettings>): void {
	const next = { ...(current ?? read()), ...change };
	try {
		window.localStorage.setItem(CODE_VIEW_KEY, JSON.stringify(next));
	} catch {
		// Storage is full or unavailable; the choice then lasts until the page reloads.
	}
	set(next);
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener);
	return () => listeners.delete(listener);
}

export function useCodeViewSettings(): CodeViewSettings {
	return useSyncExternalStore(subscribe, () => (current ??= read()));
}

/** Whole pixels, so rows meet without a seam: 20 at the default size. */
export function codeLineHeight(size: number): number {
	return Math.round(size * 1.65);
}

/**
 * What the element around a file or diff takes: its theme's colours, and the
 * font, size and line height that `.code-lines` inside it uses (styles.css).
 */
export function useCodeView(): { "data-code-theme"?: ThemeStyle; style: CSSProperties } {
	const { font, size, theme } = useCodeViewSettings();
	useInsertionEffect(() => {
		if (theme) installCodeThemes();
	}, [theme]);
	const style: Record<string, string> = { "--code-size": `${size}px`, "--code-line": `${codeLineHeight(size)}px` };
	if (font) style["--code-font"] = `"${font}", var(--font-family-mono)`;
	return { "data-code-theme": theme ?? undefined, style };
}

/** Orchestrate's code colours are its own in tokens.css, not its palette's. */
export const ORCHESTRATE_CODE: Record<"dark" | "light", Record<string, string>> = {
	dark: { red: "#f05d5e", green: "#44c97a", yellow: "#e5c34b", blue: "#5b9cff", magenta: "#c678dd", cyan: "#56b6c2" },
	light: { red: "#a13c37", green: "#2e6b3e", yellow: "#87660f", blue: "#3b5aa6", magenta: "#7b5799", cyan: "#3d7a7a" },
};

const HUES = ["red", "green", "yellow", "blue", "magenta", "cyan"];

/**
 * The tokens a file or diff is drawn with, for one theme. Many colours are
 * aliases that tokens.css resolves on :root, so the aliases are set here too:
 * inside the element they would otherwise keep the app theme's values.
 */
export function codeThemeTokens(id: string, p: ThemePalette, mode: "dark" | "light"): Record<string, string> {
	const theme = deriveThemeTokens(p, mode);
	const wash = (amount: number) => `color-mix(in oklch, ${p.text} ${amount}%, transparent)`;
	return {
		"--color-bg-primary": p.bg,
		"--color-bg-secondary": p.panel,
		"--color-text-primary": p.text,
		"--color-text-muted": p.muted,
		"--muted-foreground": p.muted,
		"--color-text-passive": theme["--color-text-passive"]!,
		"--border": theme["--border"]!,
		"--ring": p.accent,
		"--bridge-interactive-hover": wash(4),
		"--bridge-interactive-active": wash(7),
		"--bridge-success": p.green,
		"--bridge-danger": p.red,
		"--bridge-status-in-review": theme["--color-status-in-review"]!,
		...Object.fromEntries(HUES.map((hue) => [`--color-term-${hue}`, id === "orchestrate" ? ORCHESTRATE_CODE[mode][hue]! : theme[`--color-term-${hue}`]!])),
	};
}

export function buildCodeThemes(themes: readonly ThemeDefinition[] = THEMES): string {
	const block = (selector: string, id: string, palette: ThemePalette, mode: "dark" | "light") =>
		`${selector} [data-code-theme="${id}"] {\n${Object.entries(codeThemeTokens(id, palette, mode))
			.map(([name, value]) => `\t${name}: ${value};`)
			.join("\n")}\n}`;
	return themes.flatMap(({ id, dark, light }) => [block(":root", id, dark, "dark"), block(':root[data-theme="light"]', id, light, "light")]).join("\n");
}

const STYLE_ELEMENT_ID = "orc-code-themes";

function installCodeThemes(): void {
	if (document.getElementById(STYLE_ELEMENT_ID)) return;
	const style = document.createElement("style");
	style.id = STYLE_ELEMENT_ID;
	style.textContent = buildCodeThemes();
	document.head.appendChild(style);
}

/** Tried where the browser cannot list the installed fonts. */
const COMMON_FONTS = ["Cascadia Code", "Cascadia Mono", "Consolas", "Courier New", "DejaVu Sans Mono", "Fira Code", "Hack", "IBM Plex Mono", "Iosevka", "JetBrains Mono", "Liberation Mono", "Menlo", "Monaco", "SF Mono", "Source Code Pro", "Ubuntu Mono"];

let fonts: Promise<string[]> | null = null;

/** The installed fixed-width fonts by name, looked up once per window. */
export function loadCodeFonts(): Promise<string[]> {
	return (fonts ??= findCodeFonts());
}

async function findCodeFonts(): Promise<string[]> {
	const { queryLocalFonts } = window as { queryLocalFonts?: () => Promise<{ family: string }[]> };
	const families = await Promise.resolve(queryLocalFonts?.()).then(
		(found) => (found?.length ? found.map((f) => f.family) : COMMON_FONTS),
		() => COMMON_FONTS,
	);
	const context = document.createElement("canvas").getContext("2d");
	if (!context) return [];
	// Fixed width: narrow and wide characters measure alike. A font that is not
	// installed falls back to serif, where they do not.
	const fixed = (family: string) => {
		context.font = `20px "${family}", serif`;
		const width = context.measureText("i").width;
		return width > 0 && [..."Wm0.@"].every((char) => Math.abs(context.measureText(char).width - width) < 0.01);
	};
	// "SimSun-ExtB" and its like hold only rare characters.
	return [...new Set(families)].filter((family) => isFontName(family) && !/-Ext[A-Z]$/.test(family) && fixed(family)).sort((a, b) => a.localeCompare(b));
}
