// Settings the main process keeps because it acts on them: the size of the
// interface, starting at login, and whether updates download on their own.

/** In percent of the normal size. */
export const ZOOM_LEVELS = [90, 100, 110, 125, 150] as const;

/** `<userData>/app-settings.json` (userData is pinned under ~/.orc). */
export interface AppSettingsFile {
	/** Unset until chosen: the window then keeps the size Chromium remembers. */
	zoom?: number;
	autoUpdate: boolean;
}

/** What Settings shows. */
export interface AppSettings {
	zoom: number;
	autoUpdate: boolean;
	/** Null where orc cannot register itself (Linux, and a development run). */
	startAtLogin: boolean | null;
}

export type AppSettingsChange = Partial<{ zoom: number; autoUpdate: boolean; startAtLogin: boolean }>;

export const DEFAULT_APP_SETTINGS: AppSettingsFile = { autoUpdate: true };

/** The settings from the file or a change on top of `base`; anything malformed stays as in `base`. */
export function parseAppSettings(raw: unknown, base: AppSettingsFile = DEFAULT_APP_SETTINGS): AppSettingsFile {
	const value = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
	const out: AppSettingsFile = { ...base };
	if ((ZOOM_LEVELS as readonly unknown[]).includes(value.zoom)) out.zoom = value.zoom as number;
	if (typeof value.autoUpdate === "boolean") out.autoUpdate = value.autoUpdate;
	return out;
}
