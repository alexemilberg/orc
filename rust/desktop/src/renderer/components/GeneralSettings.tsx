import { useEffect, useState } from "react";
import { LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { UpdateState } from "../../shared/bridge";
import type { CloseAction, CloseSettings } from "../../shared/window-close";
import { getBridge } from "../bridge";
import { useAppSettings, useUpdateState } from "../hooks";
import { SettingsError, SettingsGroup, SettingsRow } from "./SettingsRows";

const CLOSE_OPTIONS: { value: CloseAction; label: string; description: string }[] = [
	{ value: "tray", label: "Keep running in the tray", description: "Chats and schedules carry on. Open or quit orc from its tray icon." },
	{ value: "quit", label: "Quit orc", description: "Chats running on this computer stop, and schedules wait until orc is open again." },
	{ value: "ask", label: "Ask every time", description: "Choose each time you close the window." },
];

/** Settings → General: closing, starting with the computer, and updates. */
export function GeneralSection() {
	const [settings, setSettings] = useState<CloseSettings | null>(null);
	const [error, setError] = useState<string | null>(null);
	useEffect(() => {
		let live = true;
		const load = () =>
			void getBridge()
				.getCloseSettings()
				.then((next) => live && setSettings(next), () => {});
		load();
		// The close dialog's "Remember my choice" changes it from outside this page.
		window.addEventListener("focus", load);
		return () => {
			live = false;
			window.removeEventListener("focus", load);
		};
	}, []);
	const choose = async (action: CloseAction) => {
		const saved = await getBridge().setCloseAction(action).catch(() => false);
		setError(saved ? null : "The choice could not be saved, so it lasts only until orc quits.");
		setSettings((current) => current && { ...current, action });
	};
	const { settings: app, error: appError, change: changeApp } = useAppSettings();
	const noTray = settings !== null && !settings.trayAvailable;
	return (
		<>
			<SettingsGroup>
				<SettingsRow
					label="When I close the window"
					description={noTray ? "orc has no tray icon here, so closing the last window quits it." : CLOSE_OPTIONS.find((o) => o.value === settings?.action)?.description}
				>
					<Select
						label="When I close the window"
						value={noTray ? "quit" : (settings?.action ?? null)}
						placeholder="Loading…"
						disabled={settings === null || noTray}
						options={CLOSE_OPTIONS}
						onValueChange={(action) => void choose(action as CloseAction)}
					/>
				</SettingsRow>
				{app && app.startAtLogin !== null ? (
					<SettingsRow label="Start orc when I sign in" description="Schedules on this computer run only while orc does.">
						<Switch aria-label="Start orc when I sign in" checked={app.startAtLogin} onCheckedChange={(startAtLogin) => void changeApp({ startAtLogin })} />
					</SettingsRow>
				) : null}
			</SettingsGroup>
			{error ? <SettingsError>{error}</SettingsError> : null}
			<UpdatesGroup auto={app?.autoUpdate ?? null} onAutoChange={(autoUpdate) => void changeApp({ autoUpdate })} />
			{appError ? <SettingsError>{appError}</SettingsError> : null}
		</>
	);
}

function updateSummary(state: UpdateState, checked: boolean): string {
	switch (state.phase) {
		case "unsupported":
			return "This build does not update itself.";
		case "idle":
			return checked || state.checkedAt ? "Up to date." : "Checks for updates on its own.";
		case "checking":
			return "Checking for updates…";
		case "available":
			return `orc ${state.version} is out.`;
		case "downloading":
			return `Downloading orc ${state.version}: ${state.percent}%.`;
		case "ready":
			return `orc ${state.version} is ready. It installs when orc restarts.`;
		case "error":
			return `The update failed: ${state.message}`;
	}
}

function UpdatesGroup({ auto, onAutoChange }: { auto: boolean | null; onAutoChange: (on: boolean) => void }) {
	const state = useUpdateState();
	const [checked, setChecked] = useState(false);
	const [installing, setInstalling] = useState(false);
	const check = () => {
		setChecked(false);
		void getBridge()
			.checkForUpdates()
			.then(() => setChecked(true));
	};
	const install = () => {
		setInstalling(true);
		void getBridge()
			.installUpdate()
			.then((started) => {
				if (!started) setInstalling(false);
			});
	};
	return (
		<SettingsGroup title="Updates">
			<SettingsRow label={`orc ${state.current}`} description={<span role="status">{updateSummary(state, checked)}</span>}>
				{state.phase === "ready" ? (
					<Button size="sm" disabled={installing} onClick={install}>
						{installing ? <LoaderCircle className="animate-spin motion-reduce:animate-none" /> : null}
						Restart to update
					</Button>
				) : state.phase === "available" ? (
					<Button size="sm" onClick={() => void getBridge().downloadUpdate()}>
						Download
					</Button>
				) : state.phase === "unsupported" ? null : (
					<Button variant="secondary" size="sm" disabled={state.phase === "checking" || state.phase === "downloading"} onClick={check}>
						Check now
					</Button>
				)}
			</SettingsRow>
			{state.phase === "unsupported" ? null : (
				<SettingsRow label="Download updates automatically" description={auto === false ? "orc still tells you when there is a new version." : undefined}>
					<Switch aria-label="Download updates automatically" disabled={auto === null} checked={auto ?? true} onCheckedChange={onAutoChange} />
				</SettingsRow>
			)}
		</SettingsGroup>
	);
}
