import { useEffect, useState } from "react";
import { Select } from "@/components/ui/select";
import { CODE_SIZES, loadCodeFonts, setCodeView, useCodeView, useCodeViewSettings } from "../lib/code-view";
import { diffEdit } from "../lib/diffed-edit";
import { resolveMode, useThemeSettings } from "../lib/theme";
import { THEMES, type ThemeStyle } from "../lib/theme-palettes";
import { ThemeSwatch } from "./AppearanceMenu";
import { DiffLines } from "./DiffLines";
import { SettingsGroup, SettingsRow } from "./SettingsDialog";

/** Stands for "no choice" in the selects. */
const APP = "";

const SAMPLE = diffEdit(
	{
		activityId: "sample",
		at: "",
		status: "modified",
		oldText: '// Greets someone by name.\nfunction greet(name: string) {\n\treturn "Hello " + name;\n}\n',
		newText: '// Greets someone by name.\nfunction greet(name: string, times = 1) {\n\treturn `Hello ${name}! `.repeat(times);\n}\n',
	},
	"sample.ts",
);

/** Settings → Appearance: how the File, Diff and Commit tabs show code, with a sample. */
export function CodeViewGroup() {
	const settings = useCodeViewSettings();
	const mode = resolveMode(useThemeSettings().mode);
	const view = useCodeView();
	const [fonts, setFonts] = useState<string[] | null>(null);
	useEffect(() => {
		let live = true;
		void loadCodeFonts().then((found) => live && setFonts(found));
		return () => {
			live = false;
		};
	}, []);
	// A chosen font stays in the list when it is no longer installed.
	const missing = settings.font !== null && fonts !== null && !fonts.includes(settings.font);
	const names = [...(settings.font !== null && !fonts?.includes(settings.font) ? [settings.font] : []), ...(fonts ?? [])];

	return (
		<SettingsGroup title="Files and diffs">
			<SettingsRow label="Font" description={missing ? "This font is not installed here, so the default is shown." : "The fixed-width fonts on this computer."}>
				<Select
					label="Font"
					value={settings.font ?? APP}
					options={[{ value: APP, label: "Default" }, ...names.map((name) => ({ value: name, label: name }))]}
					onValueChange={(font) => setCodeView({ font: font === APP ? null : font })}
				/>
			</SettingsRow>
			<SettingsRow label="Font size">
				<Select label="Font size" value={String(settings.size)} options={CODE_SIZES.map((size) => ({ value: String(size), label: `${size} px` }))} onValueChange={(size) => setCodeView({ size: Number(size) })} />
			</SettingsRow>
			<SettingsRow label="Syntax theme" description="Follows light and dark mode with the rest of the app.">
				<Select
					label="Syntax theme"
					value={settings.theme ?? APP}
					options={[{ value: APP, label: "Same as the app" }, ...THEMES.map((theme) => ({ value: theme.id, label: theme.label, icon: <ThemeSwatch theme={theme} mode={mode} /> }))]}
					onValueChange={(theme) => setCodeView({ theme: theme === APP ? null : (theme as ThemeStyle) })}
				/>
			</SettingsRow>
			<div {...view} role="group" aria-label="Sample" className="code-view mx-(--settings-row-inset) my-2 overflow-x-auto rounded-md border border-border">
				<div className="code-lines w-max min-w-full">
					<DiffLines diff={SAMPLE} numbers omittedNote="" unchangedNote="" />
				</div>
			</div>
		</SettingsGroup>
	);
}
