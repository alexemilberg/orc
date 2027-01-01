import { isMac, newChatShortcutLabel, paletteShortcutLabel, saveShortcutLabel, settingsShortcutLabel, shortcutLabel } from "../lib/shortcuts";
import { newLineLabel, sendKeyLabel, useSendKey } from "../lib/send-key";
import { SettingsGroup, SettingsRow } from "./SettingsRows";

/** Settings → Shortcuts: a list to look them up in. */
export function ShortcutsSection() {
	const sendKey = useSendKey();
	const groups: { title: string; rows: [label: string, keys: string][] }[] = [
		{
			title: "Anywhere",
			rows: [
				["Find a chat or run an action", paletteShortcutLabel()],
				["New chat", newChatShortcutLabel()],
				["Settings", settingsShortcutLabel()],
				["Show or hide the sidebar", shortcutLabel("sidebar")],
				["Show or hide a chat's details", shortcutLabel("details")],
				["Make everything larger or smaller", isMac ? "⌘+ and ⌘−" : "Ctrl++ and Ctrl+−"],
			],
		},
		{
			title: "Writing",
			rows: [
				["Send a message", sendKeyLabel(sendKey)],
				["Start a new line", newLineLabel(sendKey)],
				["Save the file being edited", saveShortcutLabel()],
			],
		},
	];
	return groups.map(({ title, rows }) => (
		<SettingsGroup key={title} title={title}>
			{rows.map(([label, keys]) => (
				<SettingsRow key={label} label={label}>
					<kbd className="font-sans text-control text-settings-muted">{keys}</kbd>
				</SettingsRow>
			))}
		</SettingsGroup>
	));
}
