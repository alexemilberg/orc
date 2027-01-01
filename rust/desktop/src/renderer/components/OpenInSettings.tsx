import { useState } from "react";
import { Select } from "@/components/ui/select";
import { preferredTarget } from "../../shared/open-in";
import { chooseOpenInDefault, chooseOpenInTerminal, loadOpenTargets, useOpenTargets } from "../lib/open-targets";
import { AppIcon } from "./OpenInButton";
import { SettingsError, SettingsGroup, SettingsRow } from "./SettingsRows";

/** Settings → Open in: the apps a chat's worktree opens in. */
export function OpenInSection() {
	const state = useOpenTargets();
	const [error, setError] = useState<string | null>(null);
	const targets = state?.targets ?? [];
	const terminalEditors = targets.filter((t) => t.inTerminal);
	const hosts = targets.filter((t) => t.runsEditors);
	const save = async (choice: Promise<string | null>) => setError(await choice);
	const refresh = () => void loadOpenTargets();

	return (
		<>
			<SettingsGroup>
				<SettingsRow label="Default app" description="What the Open in button at the top of a chat opens the worktree in.">
					<Select
						label="Default app"
						value={preferredTarget(state)?.id ?? null}
						placeholder={state ? "None found" : "Looking for apps…"}
						options={targets.map((t) => ({ value: t.id, label: t.name, icon: <AppIcon target={t} /> }))}
						onValueChange={(id) => void save(chooseOpenInDefault(id))}
						onOpenIntent={refresh}
					/>
				</SettingsRow>
				<SettingsRow
					label="Terminal for terminal editors"
					description={
						terminalEditors.length > 0
							? `${listNames(terminalEditors.map((t) => t.name))} ${terminalEditors.length === 1 ? "opens" : "open"} in this terminal.`
							: "Neovim, Vim and Helix open in this terminal once one is installed."
					}
				>
					<Select
						label="Terminal"
						value={state?.terminalId ?? null}
						placeholder={state ? "None found" : "Looking for terminals…"}
						options={hosts.map((t) => ({ value: t.id, label: t.name, icon: <AppIcon target={t} /> }))}
						onValueChange={(id) => void save(chooseOpenInTerminal(id))}
						onOpenIntent={refresh}
					/>
				</SettingsRow>
			</SettingsGroup>
			{error ? <SettingsError>{error}</SettingsError> : null}
		</>
	);
}

function listNames(names: string[]): string {
	if (names.length <= 1) return names.join("");
	return `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}
