import type { ChatModel, ConversationUsage, PermissionModeChoice, TurnSettings } from "../../shared/bridge";
import type { StartSettings } from "./api";

/** Agents a chat can run, and which the Rust daemon supports so far. */
export interface Harness {
	id: string;
	name: string;
	available: boolean;
	/** Whether it can run a plain chat or a bot, which needs its coding tools taken away. */
	plainChats?: boolean;
}

export const HARNESSES: Harness[] = [
	{ id: "claude-code", name: "Claude Code", available: true, plainChats: true },
	{ id: "codex", name: "Codex", available: true, plainChats: true },
	{ id: "opencode", name: "OpenCode", available: true },
	{ id: "cursor", name: "Cursor", available: true },
	{ id: "grok", name: "Grok", available: true },
];

/** An agent's display name (its id when unknown). Chats from before harnesses were recorded are Claude Code's. */
export function harnessName(id: string | undefined): string {
	const harness = id || "claude-code";
	return HARNESSES.find((h) => h.id === harness)?.name ?? harness;
}

/** Who answers in a plain chat: "Claude" there, not the coding agent's name. */
export function plainChatName(id: string | undefined): string {
	const name = harnessName(id);
	return name === "Claude Code" ? "Claude" : name;
}

/** The permission choices to show before the agent has reported its own. */
export const FALLBACK_PERMISSION_MODES: PermissionModeChoice[] = [
	{ approvalMode: "default", planMode: false, name: "Manual", description: "Asks before edits and commands" },
	{ approvalMode: "accept-edits", planMode: false, name: "Accept Edits", description: "File edits apply without asking" },
	{ approvalMode: "default", planMode: true, name: "Plan Mode", description: "Plans without making changes" },
	{ approvalMode: "bypass-permissions", planMode: false, name: "Bypass Permissions", description: "Never asks before acting" },
];

/**
 * A permission choice's label, as the main app shows it: the agent's own
 * name, except its default ("Manual" in Claude Code), which says what it does.
 */
export function permissionLabel(choice: Pick<PermissionModeChoice, "approvalMode" | "planMode" | "name">): string {
	if (!choice.planMode && choice.approvalMode === "default") return "Ask for approval";
	return choice.name.trim() || choice.approvalMode;
}

/**
 * The permission picker's rows: the approval modes. Plan mode is not one of
 * them; as in the main app it is a switch of its own (a "Plan" pill while on).
 */
export function approvalChoices(choices: PermissionModeChoice[]): PermissionModeChoice[] {
	return choices.filter((c) => !c.planMode);
}

/** Whether the agent offers plan mode. */
export function offersPlan(choices: PermissionModeChoice[]): boolean {
	return choices.some((c) => c.planMode);
}

/** The approval mode `settings` selects (none is the agent's default). */
export function selectedApproval(settings: TurnSettings): string {
	return settings.approvalMode ?? "default";
}

/** The settings change for picking an approval mode: it leaves plan mode. */
export function approvalChange(approvalMode: string): TurnSettings {
	return { approvalMode, planMode: false };
}

/** The settings change for switching plan mode. */
export function planChange(settings: TurnSettings, on: boolean): TurnSettings {
	return { approvalMode: selectedApproval(settings), planMode: on };
}

/** Whether the row is the agent's "Default", rather than a named model it starts with (Codex). */
function isDefaultChoice(model: ChatModel | undefined): boolean {
	return model?.id === "default";
}

/**
 * The model a default choice stands for, from its description ("Opus 5.5 ·
 * Best for everyday, complex tasks" → "Opus 5.5"), if it says.
 */
export function defaultResolvesTo(model: ChatModel | undefined): string | undefined {
	if (!isDefaultChoice(model)) return undefined;
	const lead = model?.description?.split(" · ")[0]?.trim();
	return lead || undefined;
}

/** A model row's name: the default row reads "Default", the others their name. */
export function modelRowLabel(model: ChatModel): string {
	return isDefaultChoice(model) ? "Default" : model.displayName;
}

/**
 * The model picker's label: the model chosen, by name. The default shows the
 * model it stands for where the agent says ("Opus 5.5"), as the main app does.
 */
export function modelLabel(models: ChatModel[], selected: string | undefined): string {
	const chosen = selected ? models.find((m) => m.id === selected) : models.find((m) => m.default);
	if (!chosen) return selected ?? "Default model";
	return defaultResolvesTo(chosen) ?? chosen.displayName;
}

/** The model `settings` runs with: the one picked, else the agent's default. */
function chosenModel(models: ChatModel[], settings: TurnSettings): ChatModel | undefined {
	return settings.model ? models.find((m) => m.id === settings.model) : models.find((m) => m.default);
}

const EFFORT_NAMES: Record<string, string> = { xhigh: "Extra high" };

/** An effort level's name; one we don't know is shown as the agent names it. */
export function effortLabel(level: string): string {
	return EFFORT_NAMES[level] ?? level.charAt(0).toUpperCase() + level.slice(1);
}

/** What the effort picker shows; null when the model has no levels (or they are not known). */
export interface EffortChoices {
	/** From the least effort to the most. */
	levels: string[];
	/** The level it runs with; null for a default the agent does not name. */
	current: string | null;
	/** Whether `current` is only the default, not a level picked over it. */
	isDefault: boolean;
}

export function effortChoices(models: ChatModel[], settings: TurnSettings): EffortChoices | null {
	const model = chosenModel(models, settings);
	const efforts = model?.efforts ?? [];
	if (efforts.length === 0) return null;
	const defaultLevel = model?.defaultEffort && efforts.includes(model.defaultEffort) ? model.defaultEffort : undefined;
	const picked = efforts.find((level) => level === settings.reasoningEffort);
	const current = picked ?? defaultLevel ?? null;
	return { levels: efforts, current, isDefault: current === (defaultLevel ?? null) };
}

/** The settings change for picking a model: an effort it doesn't have goes back to its default. */
export function modelChange(model: ChatModel, settings: TurnSettings): TurnSettings {
	const { reasoningEffort } = settings;
	if (!reasoningEffort || !model.efforts || model.efforts.includes(reasoningEffort)) return { model: model.id };
	return { model: model.id, reasoningEffort: undefined };
}

/** What a new chat sends from the picker's settings (the spawn request's names). */
export function startSettings(settings: TurnSettings): StartSettings {
	const out: StartSettings = {};
	if (settings.model) out.model = settings.model;
	if (settings.reasoningEffort && settings.reasoningEffort !== "default") out.effort = settings.reasoningEffort;
	if (settings.approvalMode) out.permissionMode = settings.approvalMode;
	if (settings.planMode) out.planMode = true;
	return out;
}

/**
 * Where the context ring changes colour, as in the main app's ContextMeter:
 * from 70% a large task may not fit, from 90% the next turn is at risk.
 */
export const CONTEXT_WARN = 0.7;
export const CONTEXT_CRITICAL = 0.9;

export type ContextSeverity = "normal" | "warn" | "critical";

export interface ContextReading {
	/** 0..1, clamped: an agent reporting slightly over its window reads as full. */
	fraction: number;
	percent: number;
	severity: ContextSeverity;
}

/** How full the context is; null when there is nothing to show yet. */
export function contextReading(usage: ConversationUsage | null | undefined): ContextReading | null {
	if (!usage || usage.contextWindow <= 0) return null;
	const fraction = Math.min(1, Math.max(0, usage.contextUsed / usage.contextWindow));
	const severity: ContextSeverity = fraction >= CONTEXT_CRITICAL ? "critical" : fraction >= CONTEXT_WARN ? "warn" : "normal";
	return { fraction, percent: Math.round(fraction * 100), severity };
}

/** A token count for a glance: 950, 12k, 1.2M. */
export function formatTokens(n: number): string {
	if (n < 1000) return String(Math.max(0, Math.round(n)));
	if (n < 1_000_000) {
		const k = n / 1000;
		return `${k < 10 ? Number(k.toFixed(1)) : Math.round(k)}k`;
	}
	const m = n / 1_000_000;
	return `${m < 10 ? Number(m.toFixed(1)) : Math.round(m)}M`;
}
