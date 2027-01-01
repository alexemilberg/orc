import { useRef, type KeyboardEvent } from "react";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { cn } from "@/lib/utils";
import { ZOOM_LEVELS } from "../../shared/app-settings";
import { useAppSettings } from "../hooks";
import { resolveMode, setThemeMode, setThemeStyle, useThemeSettings, type ResolvedMode, type ThemeMode, type ThemeStyle } from "../lib/theme";
import { THEMES, type ThemeDefinition } from "../lib/theme-palettes";
import { MODES } from "./AppearanceMenu";
import { CodeViewGroup } from "./CodeViewSettings";
import { SettingsError, SettingsGroup, SettingsRow } from "./SettingsRows";

/** Settings → Appearance: light or dark, the theme, the size, and how code looks. */
export function AppearanceSection() {
	const theme = useThemeSettings();
	const { settings, error, change } = useAppSettings();
	const zoom = settings?.zoom ?? 100;
	// Ctrl+plus can set a size that is not in the list.
	const sizes = [...new Set([...ZOOM_LEVELS, zoom])].sort((a, b) => a - b);
	return (
		<>
			<SettingsGroup>
				<SettingsRow label="Mode">
					<Segmented showLabels label="Mode" value={theme.mode} options={MODES.map(({ mode, label, Icon }) => ({ value: mode, label, Icon }))} onChange={(mode) => setThemeMode(mode as ThemeMode)} />
				</SettingsRow>
				<div className="settings-row-bar flex-col gap-2.5">
					<div className="text-sm leading-5 text-settings-label">Theme</div>
					<ThemeTiles value={theme.style} mode={resolveMode(theme.mode)} onChange={setThemeStyle} />
				</div>
				<SettingsRow label="Interface size" description="Everything in the window, text and icons.">
					<Select
						label="Interface size"
						value={String(zoom)}
						disabled={!settings}
						options={sizes.map((size) => ({ value: String(size), label: `${size}%` }))}
						onValueChange={(size) => void change({ zoom: Number(size) })}
					/>
				</SettingsRow>
			</SettingsGroup>
			{error ? <SettingsError>{error}</SettingsError> : null}
			<CodeViewGroup />
		</>
	);
}

/** Every theme as a small picture of the app in it. The arrow keys move the choice. */
function ThemeTiles({ value, mode, onChange }: { value: ThemeStyle; mode: ResolvedMode; onChange: (style: ThemeStyle) => void }) {
	const group = useRef<HTMLDivElement>(null);
	const onKeyDown = (e: KeyboardEvent) => {
		const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
		if (!step) return;
		e.preventDefault();
		const at = (THEMES.findIndex((t) => t.id === value) + step + THEMES.length) % THEMES.length;
		group.current?.querySelectorAll<HTMLButtonElement>('[role="radio"]')[at]?.focus();
		onChange(THEMES[at]!.id);
	};
	return (
		<div ref={group} role="radiogroup" aria-label="Theme" onKeyDown={onKeyDown} className="-mx-1.5 grid grid-cols-[repeat(auto-fill,minmax(6.5rem,1fr))] gap-1">
			{THEMES.map((theme) => {
				const checked = theme.id === value;
				return (
					<button
						key={theme.id}
						type="button"
						role="radio"
						aria-checked={checked}
						tabIndex={checked ? 0 : -1}
						onClick={() => onChange(theme.id)}
						className={cn(
							"flex min-w-0 flex-col gap-1.5 rounded-md p-1.5 text-left text-control text-settings-muted outline-none hover:bg-interactive-hover hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring",
							checked && "bg-interactive-active text-foreground hover:bg-interactive-active",
						)}
					>
						<ThemePicture theme={theme} mode={mode} />
						<span className="truncate px-0.5">{theme.label}</span>
					</button>
				);
			})}
		</div>
	);
}

function ThemePicture({ theme, mode }: { theme: ThemeDefinition; mode: ResolvedMode }) {
	const p = theme[mode];
	const line = (width: string, color: string, opacity = 1) => <span className="block h-1 rounded-full" style={{ width, backgroundColor: color, opacity }} />;
	return (
		<span aria-hidden className="flex h-12 w-full overflow-hidden rounded-sm border border-border" style={{ backgroundColor: p.bg }}>
			<span className="flex w-1/3 flex-col gap-1 p-1.5" style={{ backgroundColor: p.panel }}>
				{line("80%", p.muted, 0.7)}
				{line("60%", p.muted, 0.7)}
				{line("70%", p.muted, 0.7)}
			</span>
			<span className="flex flex-1 flex-col gap-1 p-1.5">
				{line("75%", p.text, 0.8)}
				{line("45%", p.muted, 0.7)}
				<span className="mt-auto flex gap-1">
					{[p.accent, p.green, p.orange].map((color) => (
						<span key={color} className="size-1.5 rounded-full" style={{ backgroundColor: color }} />
					))}
				</span>
			</span>
		</span>
	);
}
