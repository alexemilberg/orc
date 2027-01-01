import { useEffect, useState } from "react";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";
import type { DaemonSettings } from "../../shared/bridge";
import { useDaemons, useModelsState } from "../hooks";
import { api } from "../lib/api";
import { APPROVAL_MODES, APPROVAL_MODE_LABELS, firstHarness, setAgentDefaults, setChatDefaults, useChatDefaults, type ApprovalMode } from "../lib/chat-defaults";
import { defaultResolvesTo, effortLabel, harnessName, HARNESSES, modelRowLabel } from "../lib/composer-settings";
import { newLineLabel, sendKeyLabel, setSendKey, useSendKey, type SendKey } from "../lib/send-key";
import { AgentMark } from "./AgentMark";
import { permissionIcon } from "./ComposerSettings";
import { SettingsError, SettingsGroup, SettingsRow, SettingsScope, TextRow } from "./SettingsRows";

/** Stands for "no choice" in the selects. */
const DEFAULT = "";

export const agentOptions = () => HARNESSES.filter((h) => h.available).map((h) => ({ value: h.id, label: h.name, icon: <AgentMark agent={h.id} className="size-3.5" /> }));

/** Settings → Chats: what new chats start with, the send key, and what each daemon does with chats. */
export function ChatsSection() {
	return (
		<>
			<NewChatsGroup />
			<WritingGroup />
			<DaemonGroups />
		</>
	);
}

function NewChatsGroup() {
	const defaults = useChatDefaults();
	const daemons = useDaemons();
	const harness = firstHarness(defaults);
	const agentName = harnessName(harness);
	const own = defaults.agents?.[harness] ?? {};
	// Any computer's list will do: the agents offer the same where they are signed in alike.
	const daemonId = daemons?.find((d) => d.state.phase === "ready")?.id;
	const { catalog, settled } = useModelsState({ daemonId: daemonId ?? "", agent: harness }, daemonId ?? "", daemonId !== undefined);
	const models = catalog?.models ?? [];
	const standard = models.find((m) => m.default);
	const standardName = standard ? (defaultResolvesTo(standard) ?? standard.displayName) : null;
	const known = models.some((m) => m.id === own.model);
	const running = models.find((m) => m.id === own.model) ?? standard;
	const efforts = running?.efforts ?? [];
	return (
		<SettingsGroup title="New chats">
			<SettingsRow label="Agent" description="A project can have its own, under Projects.">
				<Select label="Agent" value={harness} options={agentOptions()} onValueChange={(id) => setChatDefaults({ harness: id })} />
			</SettingsRow>
			<SettingsRow
				label="Model"
				description={
					settled && models.length === 0
						? `The models appear once ${agentName} has started in a chat.`
						: own.model && models.length > 0 && !known
							? `${agentName} no longer offers this model, so its default is used.`
							: undefined
				}
			>
				<Select
					label="Model"
					value={own.model ?? DEFAULT}
					disabled={models.length === 0 && !own.model}
					options={[
						{ value: DEFAULT, label: standardName ? `Default (${standardName})` : "Default" },
						...(own.model && !known ? [{ value: own.model, label: own.model }] : []),
						...models.filter((m) => m.id !== "default").map((m) => ({ value: m.id, label: modelRowLabel(m) })),
					]}
					onValueChange={(model) => setAgentDefaults(harness, { ...own, model: model || undefined })}
				/>
			</SettingsRow>
			{efforts.length > 0 ? (
				<SettingsRow label="Effort" description="How hard the model thinks.">
					<Select
						label="Effort"
						value={own.effort && efforts.includes(own.effort) ? own.effort : DEFAULT}
						options={[
							{ value: DEFAULT, label: running?.defaultEffort ? `Default (${effortLabel(running.defaultEffort)})` : "Default" },
							...efforts.map((level) => ({ value: level, label: effortLabel(level) })),
						]}
						onValueChange={(effort) => setAgentDefaults(harness, { ...own, effort: effort || undefined })}
					/>
				</SettingsRow>
			) : null}
			<SettingsRow
				label="Permissions"
				description={
					defaults.approvalMode === "bypass-permissions" ? (
						<span className="text-warning">Every new chat edits files and runs commands without asking first.</span>
					) : (
						"What a new chat starts with. Where its agent doesn't offer it, the chat starts by asking for approval."
					)
				}
			>
				<Select
					label="Permissions"
					value={defaults.approvalMode}
					options={APPROVAL_MODES.map((value) => {
						const Icon = permissionIcon(value);
						return { value, label: APPROVAL_MODE_LABELS[value], icon: <Icon aria-hidden className={cn("size-3.5 shrink-0", value === "bypass-permissions" && "text-warning")} /> };
					})}
					onValueChange={(approvalMode) => setChatDefaults({ approvalMode: approvalMode as ApprovalMode })}
				/>
			</SettingsRow>
			<SettingsRow label="Start in plan mode" description="The agent plans before it changes anything. Where its agent has no plan mode, the chat starts without it.">
				<Switch aria-label="Start new chats in plan mode" checked={defaults.planMode} onCheckedChange={(planMode) => setChatDefaults({ planMode })} />
			</SettingsRow>
		</SettingsGroup>
	);
}

function WritingGroup() {
	const sendKey = useSendKey();
	return (
		<SettingsGroup title="Writing">
			<SettingsRow label="Send messages with" description={`${newLineLabel(sendKey)} starts a new line.`}>
				<Select
					label="Send messages with"
					value={sendKey}
					options={(["enter", "mod-enter"] as const).map((key) => ({ value: key, label: sendKeyLabel(key) }))}
					onValueChange={(key) => setSendKey(key as SendKey)}
				/>
			</SettingsRow>
		</SettingsGroup>
	);
}

const HOUR = 60;
const DAY = 24 * HOUR;
const END_AFTER = [0, HOUR, 12 * HOUR, DAY, 3 * DAY, 7 * DAY];

function waitLabel(minutes: number): string {
	if (minutes === 0) return "Right away";
	const [n, unit] = minutes >= DAY && minutes % DAY === 0 ? [minutes / DAY, "day"] : minutes % HOUR === 0 ? [minutes / HOUR, "hour"] : [minutes, "minute"];
	return `After ${n} ${unit}${n === 1 ? "" : "s"}`;
}

/** The settings a daemon keeps itself, as they hold for all its chats, whoever uses it. */
function DaemonGroups() {
	const daemons = useDaemons();
	const ready = (daemons ?? []).filter((d) => d.state.phase === "ready");
	const [picked, setPicked] = useState<string | null>(null);
	const daemon = ready.find((d) => d.id === picked) ?? ready[0];
	if (!daemon) return null;
	return (
		<>
			{ready.length > 1 ? <SettingsScope label="Chats on" value={daemon.id} options={ready.map((d) => ({ value: d.id, label: d.label }))} onValueChange={setPicked} /> : null}
			<DaemonChats key={daemon.id} daemonId={daemon.id} label={daemon.label} several={ready.length > 1} />
		</>
	);
}

function DaemonChats({ daemonId, label, several }: { daemonId: string; label: string; several: boolean }) {
	const [settings, setSettings] = useState<DaemonSettings | null>(null);
	const [error, setError] = useState<string | null>(null);
	useEffect(() => {
		let live = true;
		void api.getDaemonSettings(daemonId).then((res) => {
			if (!live) return;
			if (res.ok) setSettings(res.data.settings);
			else setError(res.status === 404 ? `orc on ${label} is too old for these settings. Update it to change them.` : res.error.message);
		});
		return () => {
			live = false;
		};
	}, [daemonId, label]);
	const save = async (change: Partial<DaemonSettings>): Promise<string | null> => {
		const res = await api.updateDaemonSettings(daemonId, change);
		if (!res.ok) return res.error.message;
		setSettings(res.data.settings);
		return null;
	};
	const choose = (change: Partial<DaemonSettings>) => void save(change).then(setError);
	if (!settings) return error ? <p className="px-(--settings-row-inset) text-control text-settings-muted">{error}</p> : null;
	const waits = [...new Set([...END_AFTER, settings.endAfterMinutes])].sort((a, b) => a - b);
	return (
		<>
			<SettingsGroup title={several ? undefined : "Work in the background"}>
				<SettingsRow label="End chats marked done" description="Ending stops the agent and removes the worktree. Until then you can undo it.">
					<Select
						label="End chats marked done"
						value={String(settings.endAfterMinutes)}
						options={waits.map((minutes) => ({ value: String(minutes), label: waitLabel(minutes) }))}
						onValueChange={(minutes) => choose({ endAfterMinutes: Number(minutes) })}
					/>
				</SettingsRow>
				<TextRow
					label="Branch prefix"
					description={
						<>
							New chats work on <span className="font-mono">{settings.branchPrefix}/</span> and the chat's id.
						</>
					}
					value={settings.branchPrefix}
					placeholder="orchestrator"
					maxLength={100}
					onSave={(branchPrefix) => save({ branchPrefix })}
				/>
				<SettingsRow label="Tasks a bot runs at once">
					<Select
						label="Tasks a bot runs at once"
						value={String(settings.maxBotTasks)}
						options={Array.from({ length: 10 }, (_, i) => ({ value: String(i + 1), label: String(i + 1) }))}
						onValueChange={(tasks) => choose({ maxBotTasks: Number(tasks) })}
					/>
				</SettingsRow>
			</SettingsGroup>
			{error ? <SettingsError>{error}</SettingsError> : null}
		</>
	);
}
