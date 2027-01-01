/**
 * What a new chat starts with: its agent, that agent's model and effort, an
 * approval mode and whether plan mode is on. Set in Settings → Chats, stored in localStorage (every
 * window shares it) and applied by the new-chat composer, where a pick still
 * changes it for that one chat.
 *
 * Agents differ in what they offer (Grok has no plan mode, Auto depends on the
 * agent and account), so the default is fitted to the agent's own choices: a
 * part it does not offer falls back to the agent's default.
 */
import { useSyncExternalStore } from "react";
import type { ChatModel, ModelsResponse, PermissionModeChoice, TurnSettings } from "../../shared/bridge";
import { approvalChoices, HARNESSES, offersPlan } from "./composer-settings";

export const CHAT_DEFAULTS_KEY = "orc.chat-defaults";

export const APPROVAL_MODES = ["default", "accept-edits", "auto", "bypass-permissions"] as const;
export type ApprovalMode = (typeof APPROVAL_MODES)[number];

/** How Settings names each approval mode. */
export const APPROVAL_MODE_LABELS: Record<ApprovalMode, string> = {
	default: "Ask for approval",
	"accept-edits": "Accept edits",
	auto: "Auto",
	"bypass-permissions": "Bypass permissions",
};

export interface ChatDefaults {
	approvalMode: ApprovalMode;
	planMode: boolean;
	/** The agent offered first; Claude Code when missing. */
	harness?: string;
	/** What each agent runs with, by its id; its own default where missing. */
	agents?: Readonly<Record<string, AgentDefaults>>;
}

export interface AgentDefaults {
	model?: string;
	effort?: string;
}

const FIRST_HARNESS = "claude-code";

export const BUILT_IN_DEFAULTS: ChatDefaults = { approvalMode: "default", planMode: false };

type ReadStorage = Pick<Storage, "getItem">;

function isApprovalMode(value: unknown): value is ApprovalMode {
	return typeof value === "string" && (APPROVAL_MODES as readonly string[]).includes(value);
}

export function parseChatDefaults(raw: string | null): ChatDefaults {
	if (!raw) return BUILT_IN_DEFAULTS;
	let stored: unknown;
	try {
		stored = JSON.parse(raw);
	} catch {
		return BUILT_IN_DEFAULTS;
	}
	if (!stored || typeof stored !== "object" || Array.isArray(stored)) return BUILT_IN_DEFAULTS;
	const obj = stored as Record<string, unknown>;
	const agents = parseAgents(obj.agents);
	return {
		approvalMode: isApprovalMode(obj.approvalMode) ? obj.approvalMode : BUILT_IN_DEFAULTS.approvalMode,
		planMode: obj.planMode === true,
		...(isHarness(obj.harness) ? { harness: obj.harness } : {}),
		...(agents ? { agents } : {}),
	};
}

function isHarness(value: unknown): value is string {
	return HARNESSES.some((h) => h.id === value && h.available);
}

function parseAgents(value: unknown): Record<string, AgentDefaults> | null {
	if (!value || typeof value !== "object") return null;
	const agents: Record<string, AgentDefaults> = {};
	for (const [id, raw] of Object.entries(value)) {
		if (!isHarness(id) || !raw || typeof raw !== "object") continue;
		const { model, effort } = raw as Record<string, unknown>;
		const own: AgentDefaults = {};
		if (typeof model === "string" && model) own.model = model;
		if (typeof effort === "string" && effort) own.effort = effort;
		if (own.model || own.effort) agents[id] = own;
	}
	return Object.keys(agents).length > 0 ? agents : null;
}

/** The agent a new chat is offered first: the project's (`own`), else the default one. */
export function firstHarness(defaults: ChatDefaults, own?: string): string {
	return isHarness(own) ? own : (defaults.harness ?? FIRST_HARNESS);
}

/** The same for a plain chat or a bot, which not every agent can run. */
export function firstPlainHarness(defaults: ChatDefaults): string {
	return HARNESSES.some((h) => h.id === defaults.harness && h.plainChats) ? defaults.harness! : FIRST_HARNESS;
}

/** Sets one agent's model and effort; empty ones are its own default. */
export function setAgentDefaults(harness: string, next: AgentDefaults): void {
	setChatDefaults({ agents: { ...readChatDefaults().agents, [harness]: next } });
}

/** Whether a chat with `harness` starts as it would without any defaults set. */
export function isBuiltIn(defaults: ChatDefaults, harness?: string): boolean {
	const own = harness ? defaults.agents?.[harness] : undefined;
	return defaults.approvalMode === BUILT_IN_DEFAULTS.approvalMode && defaults.planMode === BUILT_IN_DEFAULTS.planMode && !own?.model && !own?.effort;
}

/**
 * The agent's default model and effort under what was picked. Nothing until
 * its models are known, and nothing it no longer offers: a chat must not fail
 * to start over a model that was taken away.
 */
export function withAgentDefaults(defaults: ChatDefaults, harness: string, picked: TurnSettings, models: readonly ChatModel[] | null | undefined): TurnSettings {
	const own = defaults.agents?.[harness];
	if (!own || !models) return picked;
	const out: TurnSettings = { ...picked };
	if (!("model" in picked) && models.some((m) => m.id === own.model)) out.model = own.model;
	const running = out.model ? models.find((m) => m.id === out.model) : models.find((m) => m.default);
	if (!("reasoningEffort" in picked) && own.effort && running?.efforts?.includes(own.effort)) out.reasoningEffort = own.effort;
	return out;
}

/**
 * The settings a new chat starts with: the defaults under what was picked for
 * it, less what the agent does not offer. Only the agent's own reported modes
 * (`offered`) can say what it offers; the picker's fallback list is Claude
 * Code's and would wrongly vouch for other agents. So until they are known
 * (`null`, or an agent that reports none) the defaults are not applied and
 * picks are sent as made; once they are, a pick they lack is dropped too, so
 * a chat never starts in a mode its agent refuses.
 */
export function newChatSettings(defaults: ChatDefaults, picked: TurnSettings, offered: PermissionModeChoice[] | null | undefined): TurnSettings {
	if (!offered || offered.length === 0) return picked;
	const out: TurnSettings = { ...picked };
	if (!("approvalMode" in picked) && defaults.approvalMode !== "default") out.approvalMode = defaults.approvalMode;
	if (!("planMode" in picked) && defaults.planMode) out.planMode = true;
	// The agent's default (no approval mode) is always there to fall back on.
	if (out.approvalMode && out.approvalMode !== "default" && !approvalChoices(offered).some((c) => c.approvalMode === out.approvalMode)) delete out.approvalMode;
	if (out.planMode && !offersPlan(offered)) delete out.planMode;
	return out;
}

function storage(): Storage | null {
	try {
		return typeof window === "undefined" ? null : window.localStorage;
	} catch {
		return null;
	}
}

export function readChatDefaults(store: ReadStorage | null = storage()): ChatDefaults {
	try {
		return parseChatDefaults(store?.getItem(CHAT_DEFAULTS_KEY) ?? null);
	} catch {
		return BUILT_IN_DEFAULTS;
	}
}

let current: ChatDefaults | null = null;
const listeners = new Set<() => void>();
// Whether the last save reached storage. Once one fails, this window's memory
// holds choices storage lacks, so it is what later changes build on.
let saved = true;

function snapshot(): ChatDefaults {
	current ??= readChatDefaults();
	return current;
}

function notify(next: ChatDefaults): void {
	// Unwatched, a cache can go stale (another window may change it), so it is
	// kept only while watched, or while it holds choices storage could not take.
	current = listeners.size > 0 || !saved ? next : null;
	for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
	if (listeners.size === 0) {
		if (typeof window !== "undefined") window.addEventListener("storage", onStorage);
		// A change saved elsewhere between rendering and subscribing raised no
		// event here: read afresh now that one would (React re-reads the snapshot).
		if (saved) current = null;
	}
	listeners.add(listener);
	return () => {
		listeners.delete(listener);
		if (listeners.size > 0) return;
		if (typeof window !== "undefined") window.removeEventListener("storage", onStorage);
		if (saved) current = null;
	};
}

// A change made in another window; `key` is null when it cleared storage.
function onStorage(event: StorageEvent): void {
	if (event.key !== CHAT_DEFAULTS_KEY && event.key !== null) return;
	saved = true;
	notify(readChatDefaults());
}

export function setChatDefaults(change: Partial<ChatDefaults>): void {
	// Merged into what is stored now, not the cache, so another window's change
	// to the other field survives; into memory once storage has refused a save.
	const store = storage();
	const next = { ...(store && saved ? readChatDefaults(store) : snapshot()), ...change };
	try {
		if (store) {
			store.setItem(CHAT_DEFAULTS_KEY, JSON.stringify(next));
			saved = true;
		} else {
			saved = false;
		}
	} catch {
		// Storage is full or unavailable; the choice then lasts until the page reloads.
		saved = false;
	}
	notify(next);
}

/** The current defaults; re-renders when they change in any window. */
export function useChatDefaults(): ChatDefaults {
	return useSyncExternalStore(subscribe, snapshot);
}

/** How long a new chat waits for its agent's modes before starting without the default. */
export const MODES_WAIT_MS = 2500;

/**
 * Whether a new chat will start without the default mode because its agent's
 * modes could not be checked: the read failed, the wait ran out, or the agent
 * reported none. Only worth saying when a default is set.
 */
export function defaultSkipped(defaults: ChatDefaults, offered: PermissionModeChoice[] | null | undefined, answered: boolean, harness?: string): boolean {
	if (isBuiltIn(defaults, harness) || !answered) return false;
	return !offered || offered.length === 0;
}

/**
 * The settings for a chat started in one go (not from the composer): the
 * defaults, fitted to what the agent offers from `readCatalog`, waiting at
 * most `waitMs` for it; without it, none.
 */
export async function defaultSettingsFor(
	defaults: ChatDefaults,
	harness: string,
	readCatalog: () => Promise<Pick<ModelsResponse, "models" | "permissionModes"> | null>,
	waitMs = MODES_WAIT_MS,
): Promise<TurnSettings> {
	if (isBuiltIn(defaults, harness)) return {};
	let timer: ReturnType<typeof setTimeout> | undefined;
	const timeout = new Promise<null>((resolve) => {
		timer = setTimeout(() => resolve(null), waitMs);
	});
	try {
		const catalog = await Promise.race([readCatalog().catch(() => null), timeout]);
		return newChatSettings(defaults, withAgentDefaults(defaults, harness, {}, catalog?.models), catalog?.permissionModes);
	} finally {
		clearTimeout(timer);
	}
}
